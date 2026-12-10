//! schem's circuit tools for agents (`gizmo mcp`), on any schematic block of an instance: build,
//! import, edit and auto-place a circuit, read its routes, labels and lint, render it, export
//! SPICE, and the notes pinned to it. Undo, the live page and saving are `gizmo mcp`'s.

use std::collections::BTreeSet;

use gizmo_package::{Tool, ToolResult};
use schem_layout::{
    CompactCircuitSpec, MutationOp, Schematic, apply_mutation, auto_place,
    build_schematic_from_spec, check_layout, export_spice, generate_keyframes_json, import_spice,
    import_xschem, list_symbols_json, render_svg_with_mode, route_schematic,
};
use serde_json::{Value, json};

use crate::SCHEMATIC;

mod schema;

/// What each tool is called here (schem's own names where they still fit).
const NAMES: &[(&str, &str)] = &[
    ("list_symbols", "list_symbols"),
    ("build_circuit", "build_circuit"),
    ("import_circuit", "import_circuit"),
    ("edit_circuit", "edit_circuit"),
    ("autoplace_circuit", "autoplace_circuit"),
    ("get_circuit", "get_circuit"),
    ("check_layout", "check_layout"),
    ("get_routes", "get_routes"),
    ("inspect_point", "inspect_point"),
    ("get_labels", "get_labels"),
    ("render_png", "render_schematic"),
    ("export_spice", "export_spice"),
    ("get_annotations", "get_notes"),
    ("add_annotation", "add_note"),
    ("resolve_annotation", "resolve_note"),
    ("clear_annotations", "clear_notes"),
];

/// The tools, for [`crate::SchemDrawing`]'s blocks.
pub fn tools() -> Vec<Tool> {
    let all = schema::mcp_tools_list();
    NAMES
        .iter()
        .filter_map(|(old, name)| {
            let t = all.iter().find(|t| t["name"] == *old)?;
            let desc = t["description"]
                .as_str()?
                .replace("the session circuit", "the schematic")
                .replace("session circuit", "schematic")
                .replace("the session's current key values", "`values`")
                .replace(" Also writes the file.", "")
                .replace(
                    "; returns the text and optionally writes it",
                    "; returns the text",
                );
            let mut schema = t["inputSchema"].clone();
            if let Some(p) = schema["properties"].as_object_mut() {
                for k in [
                    "schematic",
                    "path",
                    "reset_values",
                    "inline",
                    "export_assets",
                    "dir",
                ] {
                    p.remove(k);
                }
            }
            schema.as_object_mut()?.remove("additionalProperties");
            let name = name.to_string();
            let run = name.clone();
            Some(Tool::new(
                &name,
                SCHEMATIC,
                &desc,
                schema,
                move |v, args| call(&run, v, args),
            ))
        })
        .collect()
}

fn read(v: Value) -> Result<ToolResult, String> {
    Ok(ToolResult::read(v))
}

fn schematic(v: &Value) -> Result<Schematic, String> {
    if v.is_null() {
        return Err("this schematic block is empty: build_circuit or import_circuit first".into());
    }
    serde_json::from_value(v.clone()).map_err(|e| format!("not a schematic: {e}"))
}

fn put(v: &mut Value, s: &Schematic, action: &str) -> Result<ToolResult, String> {
    *v = serde_json::to_value(s).map_err(|e| e.to_string())?;
    Ok(ToolResult::changed(summary(action, s)))
}

fn call(name: &str, v: &mut Value, args: &Value) -> Result<ToolResult, String> {
    match name {
        "list_symbols" => read(list_symbols_json()),
        "build_circuit" => {
            let spec: CompactCircuitSpec = serde_json::from_value(args.clone())
                .map_err(|e| format!("invalid circuit spec: {e}"))?;
            put(v, &build_schematic_from_spec(&spec)?, "built")
        }
        "import_circuit" => {
            let format = args
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("spice");
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .ok_or("`content`")?;
            let slug = args
                .get("slug")
                .and_then(Value::as_str)
                .unwrap_or("imported");
            let title = args.get("name").and_then(Value::as_str).unwrap_or(slug);
            let s = match format {
                "xschem" => import_xschem(content, slug, title)?,
                "spice" => import_spice(content, slug, title)?,
                "json" => serde_json::from_str::<Schematic>(content)
                    .map_err(|e| format!("invalid schematic JSON: {e}"))?,
                other => return Err(format!("format `{other}`? (xschem, spice or json)")),
            };
            put(v, &s, "imported")
        }
        "edit_circuit" => {
            let actions = args
                .get("actions")
                .and_then(Value::as_array)
                .ok_or("`actions`")?;
            let mut s = schematic(v)?;
            for (i, a) in actions.iter().enumerate() {
                let op: MutationOp =
                    serde_json::from_value(a.clone()).map_err(|e| format!("actions[{i}]: {e}"))?;
                apply_mutation(&mut s, op);
            }
            put(v, &s, &format!("applied {} edit(s)", actions.len()))
        }
        "autoplace_circuit" => {
            let mut s = schematic(v)?;
            let hold: BTreeSet<String> = args
                .get("hold")
                .and_then(|h| serde_json::from_value(h.clone()).ok())
                .unwrap_or_default();
            if hold.is_empty() {
                auto_place(&mut s);
            } else {
                schem_layout::auto_place_holding(&mut s, &hold);
            }
            put(v, &s, "auto-placed")
        }
        "get_circuit" => {
            let s = schematic(v)?;
            let mut out = json!({ "schematic": s });
            if args
                .get("include_routing")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                out["routed"] = json!(route_schematic(&s));
            }
            read(out)
        }
        "check_layout" => {
            let s = schematic(v)?;
            read(json!({ "issues": check_layout(&s, &route_schematic(&s)) }))
        }
        "get_routes" => {
            let s = schematic(v)?;
            let routed = route_schematic(&s);
            let only: Option<Vec<String>> = args
                .get("nets")
                .and_then(|n| serde_json::from_value(n.clone()).ok());
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(usize::MAX);
            let routes: Vec<_> = schem_layout::inspect::net_route_summaries(&s, &routed)
                .into_iter()
                .filter(|r| only.as_ref().is_none_or(|o| o.contains(&r.net)))
                .take(limit)
                .collect();
            read(json!({ "routes": routes, "crossings_total": routed.crossings.len() }))
        }
        "inspect_point" => {
            let s = schematic(v)?;
            let (gx, gy) = (
                args.get("gx").and_then(Value::as_i64).ok_or("`gx`")?,
                args.get("gy").and_then(Value::as_i64).ok_or("`gy`")?,
            );
            let r = args
                .get("radius")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 3);
            let routed = route_schematic(&s);
            let mut points = Vec::new();
            for y in (gy - r)..=(gy + r) {
                for x in (gx - r)..=(gx + r) {
                    let info =
                        schem_layout::inspect::inspect_point(&s, &routed, x as i32, y as i32);
                    let empty = info.bodies.is_empty()
                        && info.pins.is_empty()
                        && info.wires.is_empty()
                        && info.labels.is_empty();
                    if !empty || (x == gx && y == gy) {
                        points.push(info);
                    }
                }
            }
            read(json!({ "points": points }))
        }
        "get_labels" => {
            let s = schematic(v)?;
            read(json!({ "labels": schem_layout::inspect::label_boxes(&s, &route_schematic(&s)) }))
        }
        "render_schematic" => {
            let s = schematic(v)?;
            let routed = route_schematic(&s);
            let grid = args.get("grid").and_then(Value::as_bool).unwrap_or(false);
            let svg = render_svg_with_mode(&s, &routed, grid, false);
            let kf = generate_keyframes_json(&s, &routed);
            let values = args.get("values").cloned().unwrap_or(json!({}));
            let known = kf.get("keys").and_then(Value::as_object);
            let unknown: Vec<&String> = values
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, _)| k)
                .filter(|k| !known.is_some_and(|m| m.contains_key(*k)))
                .collect();
            let mut out = json!({ "keys": keys_of(&kf) });
            if !unknown.is_empty() {
                out["unknown_keys"] = json!(unknown);
            }
            let svg = gizmo_components::render_frame(&svg, &kf, &values)?;
            Ok(ToolResult {
                summary: out,
                changed: false,
                svg: Some(svg),
            })
        }
        "export_spice" => {
            let s = schematic(v)?;
            read(json!({ "spice": export_spice(&s) }))
        }
        "get_notes" => {
            let s = schematic(v)?;
            let all = args
                .get("include_resolved")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let notes: Vec<_> = s
                .annotations
                .iter()
                .filter(|n| all || !n.resolved)
                .collect();
            read(json!({ "notes": notes }))
        }
        "add_note" => {
            let mut s = schematic(v)?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(String::from);
            let target = args.get("target").and_then(Value::as_str).map(String::from);
            let at = match (
                args.get("gx").and_then(Value::as_i64),
                args.get("gy").and_then(Value::as_i64),
                &target,
            ) {
                (Some(x), Some(y), _) => Some((x as i32, y as i32)),
                (_, _, Some(t)) => anchor(&s, t),
                _ => None,
            };
            let visible = args.get("visible").and_then(Value::as_bool);
            let active = args.get("active").and_then(Value::as_bool);
            let note = if let Some(id) = args.get("id").and_then(Value::as_u64) {
                let n = s.annotation_mut(id).ok_or(format!("no note {id}"))?;
                if let Some((x, y)) = at {
                    (n.gx, n.gy) = (x, y);
                }
                if let Some(t) = text {
                    n.text = t;
                }
                if let Some(b) = visible {
                    n.visible = b;
                }
                if let Some(b) = active {
                    n.active = b;
                }
                n.clone()
            } else {
                let (gx, gy) = at.ok_or("give gx/gy or a target the schematic has")?;
                let n = schem_layout::Annotation {
                    id: s.next_annotation_id(),
                    kind: args
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("note")
                        .into(),
                    gx,
                    gy,
                    text: text.ok_or("`text`")?,
                    target,
                    author: "claude".into(),
                    visible: visible.unwrap_or(true),
                    active: active.unwrap_or(true),
                    resolved: false,
                    reply: None,
                };
                s.annotations.push(n.clone());
                n
            };
            *v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
            Ok(ToolResult::changed(json!({ "note": note })))
        }
        "resolve_note" => {
            let mut s = schematic(v)?;
            let id = args.get("id").and_then(Value::as_u64).ok_or("`id`")?;
            let n = s.annotation_mut(id).ok_or(format!("no note {id}"))?;
            n.resolved = true;
            n.reply = args.get("reply").and_then(Value::as_str).map(String::from);
            *v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
            Ok(ToolResult::changed(json!({ "resolved": id })))
        }
        "clear_notes" => {
            let mut s = schematic(v)?;
            let before = s.annotations.len();
            if let Some(id) = args.get("id").and_then(Value::as_u64) {
                s.annotations.retain(|n| n.id != id);
            } else {
                let who = args
                    .get("author")
                    .and_then(Value::as_str)
                    .unwrap_or("claude");
                s.annotations.retain(|n| who != "all" && n.author != who);
            }
            let removed = before - s.annotations.len();
            *v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
            Ok(ToolResult::changed(json!({ "removed": removed })))
        }
        other => Err(format!("no schem tool `{other}`")),
    }
}

/// Which way a positive value of each current key runs. Transistor pins follow ngspice's device
/// currents (`@mp[id]` > 0 while a PMOS drain drives its net); sources and supplies count the
/// current they deliver, where SPICE's `i(Vx)` counts it into `+` (so a recorded `i(Vx)` needs a
/// minus sign).
fn current_directions(s: &Schematic) -> Value {
    let mut out = serde_json::Map::new();
    for p in &s.probes {
        let schem_layout::ir::ProbeKind::Current { comp_id, pin } = &p.kind else {
            continue;
        };
        let Some(c) = s.component(comp_id) else {
            continue;
        };
        if pin == "thru" {
            out.insert(
                format!("i({comp_id})"),
                Value::String(format!("through {comp_id}, from its n to its p")),
            );
            continue;
        }
        let text = {
            let net = s
                .net_for_pin(comp_id, pin)
                .map_or("its net", |n| n.name.as_str());
            if schem_layout::symbols::pin_positive_current_flows_out_comp(c, pin) {
                format!("out of {comp_id}.{pin} into {net}")
            } else {
                format!("from {net} into {comp_id}.{pin}")
            }
        };
        out.insert(format!("i({comp_id}:{pin})"), Value::String(text));
    }
    Value::Object(out)
}

fn keys_of(kf: &Value) -> Vec<String> {
    kf.get("keys")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

/// Grid point for a note on `target`: a component's position, or the first pin of a net.
fn anchor(s: &Schematic, target: &str) -> Option<(i32, i32)> {
    if let Some(c) = s.components.iter().find(|c| c.id == target) {
        return Some((c.gx, c.gy));
    }
    let net = s.nets.iter().find(|n| {
        n.id == target || n.name == target || schem_layout::hier::net_key_name(n) == target
    })?;
    let pin = net.pins.first()?;
    let c = s.components.iter().find(|c| c.id == pin.comp)?;
    Some((c.gx, c.gy))
}

/// What an agent needs after a change: counts, routing, lint, placement, keys.
fn summary(action: &str, s: &Schematic) -> Value {
    let routed = route_schematic(s);
    let issues = check_layout(s, &routed);
    let count = |sev: &str| issues.iter().filter(|i| i.severity == sev).count();
    let top: Vec<String> = issues
        .iter()
        .filter(|i| i.severity != "info")
        .take(12)
        .map(|i| format!("[{}] {}", i.severity, i.message))
        .collect();
    let placement: Vec<String> = s
        .components
        .iter()
        .map(|c| {
            let kind = serde_json::to_value(c.kind)
                .ok()
                .and_then(|k| k.as_str().map(String::from))
                .unwrap_or_default();
            let mut line = format!("{} {kind} @({},{})", c.id, c.gx, c.gy);
            if c.rot != 0 {
                line.push_str(&format!(" rot{}", c.rot));
            }
            if c.flip {
                line.push_str(" flip");
            }
            if c.locked {
                line.push_str(" locked");
            }
            if let Some(p) = &c.nest.parent {
                line.push_str(&format!(" in={p}"));
            }
            if !c.kind.is_port() && !c.kind.is_supply() {
                line.push_str(&format!(
                    " | {}",
                    schem_layout::inspect::pin_positions_text(s, c)
                ));
            }
            line
        })
        .collect();
    json!({
        "action": action,
        "circuit": s.name,
        "counts": { "components": s.components.len(), "nets": s.nets.len(), "probes": s.probes.len() },
        "grid_bbox": [routed.min_gx, routed.min_gy, routed.max_gx, routed.max_gy],
        "routing": { "crossings": routed.crossings.len(), "overflow_edges": routed.overflow_edges },
        "issues": { "errors": count("error"), "warnings": count("warn"), "top": top },
        "placement": placement,
        "keys": keys_of(&generate_keyframes_json(s, &routed)),
        "currents": current_directions(s),
        "open_notes": s.annotations.iter().filter(|n| !n.resolved).count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str, v: &mut Value, args: Value) -> ToolResult {
        let t = tools().into_iter().find(|t| t.name == name).unwrap();
        (t.run)(v, &args).unwrap()
    }

    #[test]
    fn the_summary_says_which_way_each_current_runs() {
        let mut v = Value::Null;
        let r = run(
            "build_circuit",
            &mut v,
            json!({
                "components": [{ "id": "Mp", "kind": "pmos" }, { "id": "Mn", "kind": "nmos" }],
                "nets": [{ "name": "out", "pins": ["Mp.d", "Mn.d"] }],
                "probes": [{ "kind": "current", "target": "Mp.d" }, { "kind": "current", "target": "Mn.d" }]
            }),
        );
        let c = &r.summary["currents"];
        assert_eq!(c["i(Mp:d)"], "out of Mp.d into out", "{c}");
        assert_eq!(c["i(Mn:d)"], "from out into Mn.d", "{c}");
    }

    #[test]
    fn tools_build_edit_render_and_note_a_block() {
        let names: Vec<String> = tools().into_iter().map(|t| t.name).collect();
        assert!(
            names.contains(&"render_schematic".into()) && !names.contains(&"undo".into()),
            "{names:?}"
        );
        let mut v = Value::Null;
        let built = run(
            "build_circuit",
            &mut v,
            json!({
                "name": "Inverter",
                "components": [
                    { "id": "Mp", "kind": "pmos" }, { "id": "Mn", "kind": "nmos" },
                    { "id": "VDD", "kind": "vdd" }, { "id": "GND", "kind": "gnd" },
                    { "id": "A", "kind": "port" }, { "id": "Y", "kind": "port" }
                ],
                "nets": [
                    { "name": "a", "pins": ["A.p", "Mp.g", "Mn.g"] },
                    { "name": "y", "pins": ["Y.p", "Mp.d", "Mn.d"] },
                    { "name": "vdd", "pins": ["VDD.p", "Mp.s"] },
                    { "name": "gnd", "pins": ["GND.p", "Mn.s"] }
                ]
            }),
        );
        assert!(
            built.changed && built.summary["counts"]["components"] == 6,
            "{}",
            built.summary
        );
        let s: Schematic = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(s.components.len(), 6);
        let pic = run(
            "render_schematic",
            &mut v,
            json!({ "values": { "v(a)": 1 } }),
        );
        assert!(!pic.changed && pic.svg.unwrap().starts_with("<svg"));
        let note = run(
            "add_note",
            &mut v,
            json!({ "text": "check this", "target": "Mp" }),
        );
        assert!(note.changed);
        assert_eq!(
            run("get_notes", &mut v, json!({})).summary["notes"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        run("resolve_note", &mut v, json!({ "id": 1, "reply": "done" }));
        assert_eq!(
            run("get_notes", &mut v, json!({})).summary["notes"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn a_floating_net_renders_as_z_and_volts_with_two_decimals() {
        let mut v = Value::Null;
        let text = include_str!("../../../../circuits/inverter.schematic.json");
        run(
            "import_circuit",
            &mut v,
            json!({ "format": "json", "content": text }),
        );
        let key = run("render_schematic", &mut v, json!({})).summary["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|k| k.as_str().filter(|k| k.starts_with("v(")).map(String::from))
            .unwrap();
        let z = run(
            "render_schematic",
            &mut v,
            json!({ "values": { &key: "Z" } }),
        )
        .svg
        .unwrap();
        assert!(z.contains(r#"id="probe-v_x-val">Z<"#), "floating label");
        assert!(
            z.contains(r#"stroke-dasharray="5 4""#),
            "floating wires are dashed"
        );
        let one = run(
            "render_schematic",
            &mut v,
            json!({ "values": { &key: 0.7 } }),
        )
        .svg
        .unwrap();
        assert!(
            one.contains(r#"id="probe-v_x-val">0.70<"#),
            "volts with two decimals"
        );
        assert!(!one.contains(r#"stroke-dasharray="5 4""#));
    }
}
