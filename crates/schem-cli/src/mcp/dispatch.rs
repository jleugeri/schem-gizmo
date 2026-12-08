use std::path::Path;

use schem_layout::{
    CompactCircuitSpec, MutationOp, Schematic, apply_mutation, auto_place,
    build_schematic_from_spec, check_layout, export_spice, generate_keyframes_json, import_spice,
    import_xschem, list_symbols_json, render_svg_with_mode, route_schematic, unknown_keys,
};
use serde_json::{Value as JsonValue, json};

use super::{
    McpSession, apply_live_display_args, base64, editor_url, kf_keys_list, render_static_svg,
    resolve_out_path, session_or_arg, set_current, summary_result, svg_to_png, text_result,
    tool_error, update_values, write_file,
};

pub(super) fn handle_tool_call(
    name: &str,
    args: &JsonValue,
    root: &Path,
    session: &mut McpSession,
) -> JsonValue {
    match name {
        "list_symbols" => text_result(list_symbols_json()),
        "build_circuit" => {
            let spec: CompactCircuitSpec = match serde_json::from_value(args.clone()) {
                Ok(s) => s,
                Err(e) => return tool_error(&format!("Invalid circuit spec: {e}")),
            };
            let schem = match build_schematic_from_spec(&spec) {
                Ok(s) => s,
                Err(e) => return tool_error(&e),
            };
            set_current(session, schem.clone());
            summary_result("built", &schem, session)
        }
        "import_circuit" => {
            let format = args
                .get("format")
                .and_then(|v| v.as_str())
                .unwrap_or("spice");
            let Some(content) = args.get("content").and_then(|v| v.as_str()) else {
                return tool_error("Missing required `content` string");
            };
            let slug = args
                .get("slug")
                .and_then(|v| v.as_str())
                .unwrap_or("imported");
            let title = args.get("name").and_then(|v| v.as_str()).unwrap_or(slug);
            let res = match format {
                "xschem" => import_xschem(content, slug, title),
                "spice" => import_spice(content, slug, title),
                "json" => serde_json::from_str::<Schematic>(content)
                    .map_err(|e| format!("Invalid schematic JSON: {e}")),
                other => Err(format!(
                    "Unsupported format `{other}` (expected `xschem`, `spice` or `json`)"
                )),
            };
            let schem = match res {
                Ok(s) => s,
                Err(e) => return tool_error(&e),
            };
            set_current(session, schem.clone());
            summary_result("imported", &schem, session)
        }
        "edit_circuit" => {
            let Some(actions) = args.get("actions").and_then(|a| a.as_array()) else {
                return tool_error("Missing required `actions` array");
            };
            let mut schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let before = schem.clone();
            for (i, a) in actions.iter().enumerate() {
                let op: MutationOp = match serde_json::from_value(a.clone()) {
                    Ok(op) => op,
                    Err(e) => return tool_error(&format!("actions[{i}]: invalid operation: {e}")),
                };
                apply_mutation(&mut schem, op);
            }
            session.live.commit(before, schem.clone());
            summary_result(
                &format!("applied {} edit(s)", actions.len()),
                &schem,
                session,
            )
        }
        "autoplace_circuit" => {
            let mut schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let hold: std::collections::BTreeSet<String> = args
                .get("hold")
                .and_then(|h| serde_json::from_value(h.clone()).ok())
                .unwrap_or_default();
            let before = schem.clone();
            if hold.is_empty() {
                auto_place(&mut schem);
            } else {
                schem_layout::auto_place_holding(&mut schem, &hold);
            }
            session.live.commit(before, schem.clone());
            summary_result("auto-placed", &schem, session)
        }
        "undo" => match session.live.undo() {
            Some(prev) => summary_result("undone", &prev, session),
            None => tool_error("Nothing to undo"),
        },
        "redo" => match session.live.redo() {
            Some(next) => summary_result("redone", &next, session),
            None => tool_error("Nothing to redo"),
        },
        "get_circuit" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let mut out = json!({ "schematic": schem });
            if args
                .get("include_routing")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                out["routed"] = json!(route_schematic(&schem));
            }
            text_result(out)
        }
        "get_routes" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let routed = route_schematic(&schem);
            let only: Option<Vec<String>> = args
                .get("nets")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .unwrap_or(usize::MAX);
            let routes: Vec<_> = schem_layout::inspect::net_route_summaries(&schem, &routed)
                .into_iter()
                .filter(|r| only.as_ref().is_none_or(|o| o.contains(&r.net)))
                .take(limit)
                .collect();
            text_result(json!({ "routes": routes, "crossings_total": routed.crossings.len() }))
        }
        "inspect_point" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let (Some(gx), Some(gy)) = (
                args.get("gx").and_then(|v| v.as_i64()),
                args.get("gy").and_then(|v| v.as_i64()),
            ) else {
                return tool_error("Missing `gx`/`gy`");
            };
            let r = args
                .get("radius")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .clamp(0, 3);
            let routed = route_schematic(&schem);
            let mut points = Vec::new();
            for y in (gy - r)..=(gy + r) {
                for x in (gx - r)..=(gx + r) {
                    let info =
                        schem_layout::inspect::inspect_point(&schem, &routed, x as i32, y as i32);
                    let empty = info.bodies.is_empty()
                        && info.pins.is_empty()
                        && info.wires.is_empty()
                        && info.labels.is_empty();
                    if !empty || (x == gx && y == gy) {
                        points.push(info);
                    }
                }
            }
            text_result(json!({ "points": points }))
        }
        "get_labels" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let routed = route_schematic(&schem);
            text_result(json!({ "labels": schem_layout::inspect::label_boxes(&schem, &routed) }))
        }
        "open_editor" => {
            if let Err(e) = apply_live_display_args(session, args) {
                return tool_error(&e);
            }
            let preview = session.live.preview_mode();
            if let Some(url) = editor_url(session) {
                return text_result(json!({
                    "url": url,
                    "already_running": true,
                    "preview_mode": preview,
                    "values": session.live.values(),
                    "caption": session.live.caption(),
                }));
            }
            let want = args.get("port").and_then(|v| v.as_u64()).unwrap_or(4177) as u16;
            match crate::server::spawn_live_editor(root.to_path_buf(), want, session.live.clone()) {
                Ok(p) => {
                    *session.live.editor_port.lock().unwrap() = Some(p);
                    text_result(json!({
                        "url": editor_url(session).unwrap_or_default(),
                        "preview_mode": preview,
                        "values": session.live.values(),
                        "caption": session.live.caption(),
                        "note": "Shares this MCP session: edits, signal values, and preview mode stay synced live."
                    }))
                }
                Err(e) => tool_error(&e),
            }
        }
        "get_values" => {
            let keys: Vec<String> = session
                .live
                .current()
                .map(|schem| {
                    let routed = route_schematic(&schem);
                    kf_keys_list(&generate_keyframes_json(&schem, &routed))
                })
                .unwrap_or_default();
            text_result(json!({
                "values": session.live.values(),
                "keys": keys,
                "preview_mode": session.live.preview_mode(),
                "caption": session.live.caption(),
                "editor_url": editor_url(session),
            }))
        }
        "set_values" => {
            if let Err(e) = apply_live_display_args(session, args) {
                return tool_error(&e);
            }
            let vals = session.live.values();
            let mut keys: Vec<String> = Vec::new();
            let mut unknown: Vec<String> = Vec::new();
            if let Some(schem) = session.live.current() {
                let routed = route_schematic(&schem);
                let kf = generate_keyframes_json(&schem, &routed);
                keys = kf_keys_list(&kf);
                let net_keys: std::collections::BTreeSet<String> = schem
                    .nets
                    .iter()
                    .map(|n| format!("v({})", schem_layout::hier::net_key_name(n)))
                    .collect();
                unknown = unknown_keys(&kf, &vals)
                    .into_iter()
                    .filter(|k| !net_keys.contains(k))
                    .collect();
            }
            let mut out = json!({
                "values": vals,
                "keys": keys,
                "preview_mode": session.live.preview_mode(),
                "caption": session.live.caption(),
                "editor_url": editor_url(session),
            });
            if !unknown.is_empty() {
                out["unknown_keys"] = json!(unknown);
            }
            text_result(out)
        }
        "get_annotations" => {
            let all = args
                .get("include_resolved")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            text_result(json!({ "annotations": session.live.annotations(all) }))
        }
        "add_annotation" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .filter(|t| !t.trim().is_empty())
                .map(|t| t.trim().to_string());
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .map(String::from);
            let gx = args.get("gx").and_then(|v| v.as_i64());
            let gy = args.get("gy").and_then(|v| v.as_i64());
            let active = args.get("active").and_then(|v| v.as_bool());
            let visible = args.get("visible").and_then(|v| v.as_bool());
            if let Some(id) = args.get("id").and_then(|v| v.as_u64()) {
                let pos = match (gx, gy, &target) {
                    (Some(x), Some(y), _) => Some((x as i32, y as i32)),
                    (_, _, Some(t)) => session
                        .live
                        .current()
                        .and_then(|s| annotation_anchor(&s, t)),
                    _ => None,
                };
                return match session.live.update_annotation(
                    id,
                    pos.map(|p| p.0),
                    pos.map(|p| p.1),
                    text,
                    visible,
                    active,
                ) {
                    Some(n) => text_result(json!({ "annotation": n })),
                    None => tool_error(&format!("No note {id}")),
                };
            }
            let Some(text) = text else {
                return tool_error("Missing `text`");
            };
            let (gx, gy) = match (gx, gy, &target) {
                (Some(x), Some(y), _) => (x as i32, y as i32),
                (_, _, Some(t)) => match session
                    .live
                    .current()
                    .and_then(|s| annotation_anchor(&s, t))
                {
                    Some(p) => p,
                    None => return tool_error(&format!("Unknown target `{t}`; give gx/gy")),
                },
                _ => return tool_error("Give gx/gy or a target"),
            };
            let kind = args
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("note")
                .to_string();
            match session.live.add_annotation(crate::live::Annotation {
                id: 0,
                kind,
                gx,
                gy,
                text,
                target,
                author: "claude".into(),
                visible: visible.unwrap_or(true),
                active: active.unwrap_or(true),
                resolved: false,
                reply: None,
            }) {
                Some(note) => text_result(json!({ "annotation": note })),
                None => tool_error("No circuit loaded"),
            }
        }
        "clear_annotations" => {
            if let Some(id) = args.get("id").and_then(|v| v.as_u64()) {
                return if session.live.delete_annotation(id) {
                    text_result(json!({ "removed": 1 }))
                } else {
                    tool_error(&format!("No note {id}"))
                };
            }
            let who = args
                .get("author")
                .and_then(|v| v.as_str())
                .unwrap_or("claude");
            let n = session
                .live
                .clear_annotations(if who == "all" { None } else { Some(who) });
            text_result(json!({ "removed": n }))
        }
        "resolve_annotation" => {
            let Some(id) = args.get("id").and_then(|v| v.as_u64()) else {
                return tool_error("Missing `id`");
            };
            let reply = args.get("reply").and_then(|v| v.as_str()).map(String::from);
            if session.live.resolve_annotation(id, reply) {
                text_result(json!({ "resolved": id }))
            } else {
                tool_error(&format!("No note {id}"))
            }
        }
        "check_layout" => {
            let schem = match session_or_arg(args, session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let routed = route_schematic(&schem);
            text_result(json!({ "issues": check_layout(&schem, &routed) }))
        }
        "render_svg" | "render_png" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            if let Err(e) = update_values(session, args) {
                return tool_error(&e);
            }
            let grid = args.get("grid").and_then(|v| v.as_bool()).unwrap_or(false);
            let (svg, unknown) = render_static_svg(&schem, session, grid);
            let is_png = name == "render_png";
            let ext = if is_png { "png" } else { "svg" };
            let default_rel = format!("renders/{}.{ext}", schem.slug);
            let path_arg = args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or(&default_rel);
            let out_path = match resolve_out_path(root, path_arg) {
                Ok(p) => p,
                Err(e) => return tool_error(&e),
            };
            let mut meta = json!({
                "path": out_path.display().to_string(),
                "values": session.live.values(),
            });
            if !unknown.is_empty() {
                meta["unknown_keys"] = json!(unknown);
            }
            if !is_png {
                if let Err(e) = write_file(&out_path, svg.as_bytes()) {
                    return tool_error(&e);
                }
                if args
                    .get("inline")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    meta["svg"] = json!(svg);
                }
                return text_result(meta);
            }
            let svg_tmp = out_path.with_extension("svg.tmp");
            if let Err(e) = write_file(&svg_tmp, svg.as_bytes()) {
                return tool_error(&e);
            }
            let width = args.get("width").and_then(|v| v.as_u64()).unwrap_or(1400) as u32;
            let conv = svg_to_png(&svg_tmp, &out_path, width);
            let _ = std::fs::remove_file(&svg_tmp);
            if let Err(e) = conv {
                return tool_error(&e);
            }
            let bytes = match std::fs::read(&out_path) {
                Ok(b) => b,
                Err(e) => return tool_error(&format!("read {}: {e}", out_path.display())),
            };
            json!({
                "content": [
                    { "type": "image", "data": base64(&bytes), "mimeType": "image/png" },
                    { "type": "text", "text": serde_json::to_string(&meta).unwrap_or_default() }
                ],
                "structuredContent": meta
            })
        }
        "export_gizmo" => {
            let schem = match session_or_arg(args, session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let dir = args.get("dir").and_then(|v| v.as_str());
            let (schem_path, assets_dir) = match dir {
                Some(d) => match resolve_out_path(root, d) {
                    Ok(p) => (p.join(format!("{}.schematic.json", schem.slug)), p),
                    Err(e) => return tool_error(&e),
                },
                None => (
                    root.join("circuits")
                        .join(format!("{}.schematic.json", schem.slug)),
                    root.join("assets"),
                ),
            };
            if let Err(e) = write_file(
                &schem_path,
                (serde_json::to_string_pretty(&schem).unwrap() + "\n").as_bytes(),
            ) {
                return tool_error(&e);
            }
            let mut saved = vec![schem_path.display().to_string()];
            if args
                .get("export_assets")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
            {
                let routed = route_schematic(&schem);
                let clean_svg = render_svg_with_mode(&schem, &routed, false, false);
                let kf = generate_keyframes_json(&schem, &routed);
                let svg_p = assets_dir.join(format!("{}.svg", schem.slug));
                if let Err(e) = write_file(&svg_p, clean_svg.as_bytes()) {
                    return tool_error(&e);
                }
                saved.push(svg_p.display().to_string());
                if kf["keys"].as_object().is_some_and(|m| !m.is_empty()) {
                    let kf_p = assets_dir.join(format!("{}.keyframes.json", schem.slug));
                    if let Err(e) = write_file(
                        &kf_p,
                        (serde_json::to_string_pretty(&kf).unwrap() + "\n").as_bytes(),
                    ) {
                        return tool_error(&e);
                    }
                    saved.push(kf_p.display().to_string());
                }
            }
            text_result(json!({ "saved": saved }))
        }
        "export_spice" => {
            let schem = match session_or_arg(args, session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            let spice = export_spice(&schem);
            let mut out = json!({ "spice": spice });
            if let Some(p) = args.get("path").and_then(|v| v.as_str()) {
                let path = match resolve_out_path(root, p) {
                    Ok(p) => p,
                    Err(e) => return tool_error(&e),
                };
                if let Err(e) = write_file(&path, spice.as_bytes()) {
                    return tool_error(&e);
                }
                out["path"] = json!(path.display().to_string());
            }
            json!({ "content": [{ "type": "text", "text": spice }], "structuredContent": out })
        }
        other => tool_error(&format!("Unknown tool `{other}`")),
    }
}

/// Grid point for a note on `target`: a component's position, or the first pin of a net
/// (looked up by id, key name such as `FULL/HALF/Fb`, or plain name).
fn annotation_anchor(schem: &schem_layout::Schematic, target: &str) -> Option<(i32, i32)> {
    if let Some(c) = schem.component(target) {
        return Some((c.gx, c.gy));
    }
    let net = schem
        .nets
        .iter()
        .find(|n| n.id == target || schem_layout::hier::net_key_name(n) == target)
        .or_else(|| schem.nets.iter().find(|n| n.name == target))?;
    let pin = net.pins.first()?;
    let c = schem.component(&pin.comp)?;
    Some((c.gx, c.gy))
}
