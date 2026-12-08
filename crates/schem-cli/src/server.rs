//! Zero-dependency localhost HTTP/1.1 API + thin browser editor server for `schem editor`,
//! backed by the exact same `schem_layout::api` engine used by `schem mcp`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::thread;

use schem_layout::{
    CompactCircuitSpec, MutationOp, Schematic, apply_mutation, auto_place, build_render_payload,
    build_render_payload_from_routed, build_schematic_from_spec, check_layout, export_spice,
    generate_keyframes_json, import_spice, import_xschem, list_symbols_json,
    render_inline_widget_html, render_svg_with_mode, route_schematic,
};
use serde::Deserialize;
use serde_json::Value as JsonValue;

use crate::live::LiveSession;

const EMBEDDED_EDITOR_HTML: &str = include_str!("../../../web/schem-editor.html");
const EMBEDDED_KEYFRAME_RUNTIME_JS: &str = include_str!("../../../web/keyframe-runtime.js");
const EMBEDDED_ANNOTATION_LAYER_JS: &str = include_str!("../../../web/annotation-layer.js");
const EMBEDDED_EDITOR_CSS: &str = include_str!("../../../web/editor/editor.css");
const EMBEDDED_APP_JS: &str = include_str!("../../../web/editor/app.js");
const EMBEDDED_CANVAS_JS: &str = include_str!("../../../web/editor/canvas.js");
const EMBEDDED_SIDEBAR_JS: &str = include_str!("../../../web/editor/sidebar.js");
const EMBEDDED_LIVE_JS: &str = include_str!("../../../web/editor/live.js");

/// Canonical list of HTTP API routes exposed by `schem editor` (checked by API-parity tests).
#[cfg_attr(not(test), allow(dead_code))]
pub const HTTP_API_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/workspace"),
    ("GET", "/api/symbols"),
    ("POST", "/api/import-xschem"),
    ("POST", "/api/import-spice"),
    ("POST", "/api/new-schematic"),
    ("POST", "/api/export-spice"),
    ("POST", "/api/render-spec"),
    ("POST", "/api/mutate"),
    ("POST", "/api/autoplace"),
    ("POST", "/api/undo"),
    ("POST", "/api/redo"),
    ("POST", "/api/save"),
    ("GET", "/api/live"),
    ("GET", "/api/values"),
    ("POST", "/api/values"),
    ("GET", "/api/annotations"),
    ("POST", "/api/annotations"),
    ("POST", "/api/annotations/resolve"),
    ("POST", "/api/annotations/clear"),
    ("POST", "/api/annotations/delete"),
    ("POST", "/api/annotations/move"),
];

pub fn run_editor_server(root: PathBuf, port: u16) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).map_err(|e| format!("Failed to bind `{addr}`: {e}"))?;
    println!("Schematic editor running at http://{addr}/");
    println!("Workspace: {}", root.display());
    println!("Press Ctrl+C to stop.");
    serve(
        listener,
        Arc::new(root),
        Arc::new(LiveSession::new()),
        false,
    );
    Ok(())
}

/// Start an editor on `port` (0 = any free port) in a background thread, sharing `live` with the
/// caller (the MCP server). Returns the bound port.
pub fn spawn_live_editor(root: PathBuf, port: u16, live: Arc<LiveSession>) -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("Failed to bind 127.0.0.1:{port}: {e}"))?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
    let root = Arc::new(root);
    thread::spawn(move || serve(listener, root, live, true));
    Ok(bound)
}

fn serve(listener: TcpListener, root: Arc<PathBuf>, live: Arc<LiveSession>, hosted: bool) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };
        let root = Arc::clone(&root);
        let live = Arc::clone(&live);
        thread::spawn(move || {
            let _ = handle_connection(stream, &root, &live, hosted);
        });
    }
}

/// Render payload plus live-session info (version, hosted flag) and layout issues.
fn payload(live: &LiveSession, schem: &Schematic, show_grid: bool, hosted: bool) -> JsonValue {
    let routed = route_schematic(schem);
    let mut p =
        build_render_payload_from_routed(schem, &routed, show_grid, true, Some(&*live.history()));
    if let Some(obj) = p.as_object_mut() {
        obj.insert("version".into(), serde_json::json!(live.version()));
        obj.insert(
            "values_version".into(),
            serde_json::json!(live.values_version()),
        );
        obj.insert("values".into(), serde_json::json!(live.values()));
        obj.insert(
            "preview_mode".into(),
            serde_json::json!(live.preview_mode()),
        );
        obj.insert("caption".into(), serde_json::json!(live.caption()));
        obj.insert("live".into(), serde_json::json!(hosted));
        obj.insert(
            "issues".into(),
            serde_json::json!(check_layout(schem, &routed)),
        );
        obj.insert(
            "grid_origin".into(),
            serde_json::json!({
                "min_gx": routed.min_gx,
                "min_gy": routed.min_gy,
                "cell_px": schem.options.cell_px
            }),
        );
    }
    p
}

fn values_status_json(live: &LiveSession) -> JsonValue {
    serde_json::json!({
        "values": live.values(),
        "values_version": live.values_version(),
        "preview_mode": live.preview_mode(),
        "caption": live.caption(),
    })
}

struct HttpRequest {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn read_request(stream: &mut TcpStream) -> Result<Option<HttpRequest>, String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
        return Ok(None);
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(None);
    }
    let method = parts[0].to_string();
    let (raw_path, raw_query) = parts[1].split_once('?').unwrap_or((parts[1], ""));
    let path = percent_decode(raw_path);
    let query = parse_query(raw_query);

    let mut content_len = 0usize;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).map_err(|e| e.to_string())?;
        let trimmed = h.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            content_len = v.trim().parse().unwrap_or(0);
        }
    }
    if content_len > 20 * 1024 * 1024 {
        return Err("Request body too large".into());
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    }
    Ok(Some(HttpRequest {
        method,
        path,
        query,
        body,
    }))
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    let hdr = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())
}

fn send_json(stream: &mut TcpStream, status: u16, val: &JsonValue) -> Result<(), String> {
    let reason = if status == 200 { "OK" } else { "Bad Request" };
    let bytes = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &bytes,
    )
}

fn send_error(stream: &mut TcpStream, status: u16, msg: &str) -> Result<(), String> {
    send_json(stream, status, &serde_json::json!({ "error": msg }))
}

fn discover_schematics(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for dir in [root.to_path_buf(), root.join("circuits")] {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path();
                let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if fname.ends_with(".schematic.json")
                    && let Ok(rel) = p.strip_prefix(root)
                    && let Some(s) = rel.to_str()
                {
                    let norm = s.replace('\\', "/");
                    if !found.contains(&norm) {
                        found.push(norm);
                    }
                }
            }
        }
    }
    found.sort();
    found
}

#[derive(Deserialize)]
struct ImportTextReq {
    #[serde(alias = "sch", alias = "spice", alias = "text")]
    content: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct AutoplaceReq {
    schematic: Schematic,
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct MutateReq {
    schematic: Schematic,
    action: MutationOp,
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct HistoryReq {
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct NewSchematicReq {
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct ExportSpiceReq {
    schematic: Schematic,
}

#[derive(Deserialize)]
struct SaveReq {
    #[serde(default)]
    path: Option<String>,
    schematic: Schematic,
    #[serde(default)]
    export_assets: bool,
}

#[derive(Deserialize)]
struct AnnotationReq {
    #[serde(default)]
    kind: Option<String>,
    gx: i32,
    gy: i32,
    #[serde(default)]
    target: Option<String>,
    text: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    active: Option<bool>,
}

#[derive(Deserialize)]
struct ClearAnnotationsReq {
    #[serde(default)]
    author: Option<String>,
}

#[derive(Deserialize)]
struct ResolveReq {
    id: u64,
    #[serde(default)]
    reply: Option<String>,
}

#[derive(Deserialize)]
struct ValuesReq {
    #[serde(default, deserialize_with = "de_values")]
    values: BTreeMap<String, f32>,
    #[serde(default)]
    reset_values: bool,
    #[serde(default)]
    preview_mode: Option<bool>,
    #[serde(default)]
    caption: Option<String>,
}

fn de_values<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, f32>, D::Error> {
    let v = JsonValue::deserialize(d)?;
    schem_layout::state::parse_values(&v).map_err(serde::de::Error::custom)
}

fn default_true() -> bool {
    true
}

fn safe_rel_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!("Invalid relative path `{rel}`"));
    }
    Ok(root.join(p))
}

fn handle_connection(
    mut stream: TcpStream,
    root: &Path,
    live: &LiveSession,
    hosted: bool,
) -> Result<(), String> {
    let Some(req) = read_request(&mut stream)? else {
        return Ok(());
    };

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/schem-editor.html") => write_response(
            &mut stream,
            200,
            "OK",
            "text/html; charset=utf-8",
            EMBEDDED_EDITOR_HTML.as_bytes(),
        ),
        ("GET", "/keyframe-runtime.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_KEYFRAME_RUNTIME_JS.as_bytes(),
        ),
        ("GET", "/annotation-layer.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_ANNOTATION_LAYER_JS.as_bytes(),
        ),
        ("GET", "/editor/editor.css") => write_response(
            &mut stream,
            200,
            "OK",
            "text/css; charset=utf-8",
            EMBEDDED_EDITOR_CSS.as_bytes(),
        ),
        ("GET", "/editor/app.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_APP_JS.as_bytes(),
        ),
        ("GET", "/editor/canvas.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_CANVAS_JS.as_bytes(),
        ),
        ("GET", "/editor/sidebar.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_SIDEBAR_JS.as_bytes(),
        ),
        ("GET", "/editor/live.js") => write_response(
            &mut stream,
            200,
            "OK",
            "application/javascript; charset=utf-8",
            EMBEDDED_LIVE_JS.as_bytes(),
        ),
        ("GET", "/api/symbols") => send_json(&mut stream, 200, &list_symbols_json()),
        ("GET", "/api/workspace") => {
            let files = discover_schematics(root);
            let active_path = req
                .query
                .get("file")
                .cloned()
                .or_else(|| files.first().cloned());
            let show_grid = req
                .query
                .get("grid")
                .map(|v| v != "0" && v != "false")
                .unwrap_or(true);

            // Hosted by MCP: show the live circuit unless a file is explicitly requested.
            let live_current = if hosted && !req.query.contains_key("file") {
                live.current()
            } else {
                None
            };
            let schem = if let Some(cur) = live_current {
                cur
            } else {
                let s = if let Some(rel) = &active_path
                    && let Ok(p) = safe_rel_path(root, rel)
                    && let Ok(txt) = std::fs::read_to_string(&p)
                    && let Ok(parsed) = serde_json::from_str::<Schematic>(&txt)
                {
                    parsed
                } else {
                    Schematic::inverter_example()
                };
                live.set_initial(s.clone());
                s
            };
            let mut payload = payload(live, &schem, show_grid, hosted);
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("root".into(), serde_json::json!(root.display().to_string()));
                obj.insert("files".into(), serde_json::json!(files));
                obj.insert("active_file".into(), serde_json::json!(active_path));
            }
            send_json(&mut stream, 200, &payload)
        }
        ("POST", "/api/import-xschem") => {
            let body: ImportTextReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let slug = body.slug.unwrap_or_else(|| "imported".into());
            let name = body.name.unwrap_or_else(|| slug.clone());
            match import_xschem(&body.content, &slug, &name) {
                Ok(schem) => {
                    if let Some(prev) = live.current() {
                        live.commit(prev, schem.clone());
                    } else {
                        live.set_initial(schem.clone());
                    }
                    send_json(
                        &mut stream,
                        200,
                        &payload(live, &schem, body.show_grid, hosted),
                    )
                }
                Err(e) => send_error(&mut stream, 400, &e),
            }
        }
        ("POST", "/api/import-spice") => {
            let body: ImportTextReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let slug = body.slug.unwrap_or_else(|| "spice-circuit".into());
            let name = body.name.unwrap_or_else(|| slug.clone());
            match import_spice(&body.content, &slug, &name) {
                Ok(schem) => {
                    if let Some(prev) = live.current() {
                        live.commit(prev, schem.clone());
                    } else {
                        live.set_initial(schem.clone());
                    }
                    send_json(
                        &mut stream,
                        200,
                        &payload(live, &schem, body.show_grid, hosted),
                    )
                }
                Err(e) => send_error(&mut stream, 400, &e),
            }
        }
        ("POST", "/api/new-schematic") => {
            let body: NewSchematicReq =
                serde_json::from_slice(&req.body).unwrap_or(NewSchematicReq {
                    slug: None,
                    name: None,
                    show_grid: true,
                });
            let slug = body
                .slug
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "untitled".into());
            let name = body
                .name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Untitled Schematic".into());
            let schem = Schematic::blank(slug, name);
            if let Some(prev) = live.current() {
                live.commit(prev, schem.clone());
            } else {
                live.set_initial(schem.clone());
            }
            send_json(
                &mut stream,
                200,
                &payload(live, &schem, body.show_grid, hosted),
            )
        }
        ("POST", "/api/export-spice") => {
            let body: ExportSpiceReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let spice = export_spice(&body.schematic);
            let filename = format!("{}.sp", body.schematic.slug);
            send_json(
                &mut stream,
                200,
                &serde_json::json!({ "spice": spice, "filename": filename }),
            )
        }
        ("POST", "/api/render-spec") => {
            let spec: CompactCircuitSpec = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid spec JSON: {e}")),
            };
            match build_schematic_from_spec(&spec) {
                Ok(schem) => {
                    let mut payload = build_render_payload(&schem, false, false, None);
                    let widget = render_inline_widget_html(&schem, &Default::default());
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("widget_html".into(), serde_json::json!(widget));
                    }
                    send_json(&mut stream, 200, &payload)
                }
                Err(e) => send_error(&mut stream, 400, &e),
            }
        }
        ("POST", "/api/mutate") => {
            let mut body: MutateReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let is_noop = matches!(body.action, MutationOp::Reroute);
            let before = body.schematic.clone();
            apply_mutation(&mut body.schematic, body.action);
            if !is_noop {
                live.commit(before, body.schematic.clone());
            } else {
                live.replace(body.schematic.clone());
            }
            send_json(
                &mut stream,
                200,
                &payload(live, &body.schematic, body.show_grid, hosted),
            )
        }
        ("POST", "/api/autoplace") => {
            let mut body: AutoplaceReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let before = body.schematic.clone();
            auto_place(&mut body.schematic);
            live.commit(before, body.schematic.clone());
            send_json(
                &mut stream,
                200,
                &payload(live, &body.schematic, body.show_grid, hosted),
            )
        }
        ("POST", "/api/undo") => {
            let body: HistoryReq =
                serde_json::from_slice(&req.body).unwrap_or(HistoryReq { show_grid: true });
            let Some(prev) = live.undo() else {
                return send_error(&mut stream, 400, "Nothing to undo");
            };
            send_json(
                &mut stream,
                200,
                &payload(live, &prev, body.show_grid, hosted),
            )
        }
        ("POST", "/api/redo") => {
            let body: HistoryReq =
                serde_json::from_slice(&req.body).unwrap_or(HistoryReq { show_grid: true });
            let Some(next) = live.redo() else {
                return send_error(&mut stream, 400, "Nothing to redo");
            };
            send_json(
                &mut stream,
                200,
                &payload(live, &next, body.show_grid, hosted),
            )
        }
        ("POST", "/api/save") => {
            let body: SaveReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            let rel = body
                .path
                .unwrap_or_else(|| format!("circuits/{}.schematic.json", body.schematic.slug));
            let dest = match safe_rel_path(root, &rel) {
                Ok(p) => p,
                Err(e) => return send_error(&mut stream, 400, &e),
            };
            if let Some(p) = dest.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            if let Err(e) = std::fs::write(
                &dest,
                serde_json::to_string_pretty(&body.schematic).unwrap() + "\n",
            ) {
                return send_error(&mut stream, 400, &format!("Write schematic: {e}"));
            }
            let mut saved = vec![rel];
            if body.export_assets {
                let routed = route_schematic(&body.schematic);
                let clean_svg = render_svg_with_mode(&body.schematic, &routed, false, false);
                let kf = generate_keyframes_json(&body.schematic, &routed);
                let assets_dir = root.join("assets");
                let _ = std::fs::create_dir_all(&assets_dir);
                let svg_rel = format!("assets/{}.svg", body.schematic.slug);
                let _ = std::fs::write(root.join(&svg_rel), clean_svg);
                saved.push(svg_rel);
                if kf["keys"].as_object().is_some_and(|m| !m.is_empty()) {
                    let kf_rel = format!("assets/{}.keyframes.json", body.schematic.slug);
                    let _ = std::fs::write(
                        root.join(&kf_rel),
                        serde_json::to_string_pretty(&kf).unwrap() + "\n",
                    );
                    saved.push(kf_rel);
                }
            }
            send_json(&mut stream, 200, &serde_json::json!({ "saved": saved }))
        }
        ("GET", "/api/live") => {
            let mut v = values_status_json(live);
            if let Some(obj) = v.as_object_mut() {
                obj.insert("version".into(), serde_json::json!(live.version()));
                obj.insert("live".into(), serde_json::json!(hosted));
            }
            send_json(&mut stream, 200, &v)
        }
        ("GET", "/api/values") => send_json(&mut stream, 200, &values_status_json(live)),
        ("POST", "/api/values") => {
            let body: ValuesReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            if body.reset_values || !body.values.is_empty() {
                live.set_values(body.values, body.reset_values);
            }
            if let Some(p) = body.preview_mode {
                live.set_preview_mode(p);
            }
            if let Some(c) = body.caption {
                live.set_caption(Some(c));
            }
            send_json(&mut stream, 200, &values_status_json(live))
        }
        ("GET", "/api/annotations") => send_json(
            &mut stream,
            200,
            &serde_json::json!({ "annotations": live.annotations(true) }),
        ),
        ("POST", "/api/annotations") => {
            let body: AnnotationReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            if body.text.trim().is_empty() {
                return send_error(&mut stream, 400, "Empty note");
            }
            let author = body.author.as_deref().unwrap_or("user");
            let active = body.active.unwrap_or(author == "claude");
            let visible = body.visible.unwrap_or(true);
            match live.add_annotation(crate::live::Annotation {
                id: 0,
                kind: body.kind.unwrap_or_else(|| "note".into()),
                gx: body.gx,
                gy: body.gy,
                text: body.text,
                target: body.target,
                author: author.into(),
                visible,
                active,
                resolved: false,
                reply: None,
            }) {
                Some(note) => {
                    send_json(&mut stream, 200, &serde_json::json!({ "annotation": note }))
                }
                None => send_error(&mut stream, 409, "No circuit loaded"),
            }
        }
        ("POST", "/api/annotations/move") => {
            let v: JsonValue = serde_json::from_slice(&req.body).unwrap_or(JsonValue::Null);
            let Some(id) = v.get("id").and_then(|i| i.as_u64()) else {
                return send_error(&mut stream, 400, "Missing `id`");
            };
            let gi = |k: &str| v.get(k).and_then(|x| x.as_i64()).map(|x| x as i32);
            let text = v.get("text").and_then(|t| t.as_str()).map(String::from);
            let gb = |k: &str| v.get(k).and_then(|a| a.as_bool());
            match live.update_annotation(id, gi("gx"), gi("gy"), text, gb("visible"), gb("active"))
            {
                Some(n) => send_json(&mut stream, 200, &serde_json::json!({ "annotation": n })),
                None => send_error(&mut stream, 404, &format!("No note {id}")),
            }
        }
        ("POST", "/api/annotations/delete") => {
            let id = serde_json::from_slice::<JsonValue>(&req.body)
                .ok()
                .and_then(|v| v.get("id").and_then(|i| i.as_u64()));
            match id {
                Some(id) if live.delete_annotation(id) => {
                    send_json(&mut stream, 200, &serde_json::json!({ "deleted": id }))
                }
                Some(id) => send_error(&mut stream, 404, &format!("No note {id}")),
                None => send_error(&mut stream, 400, "Missing `id`"),
            }
        }
        ("POST", "/api/annotations/clear") => {
            let body: ClearAnnotationsReq =
                serde_json::from_slice(&req.body).unwrap_or(ClearAnnotationsReq { author: None });
            let n = live.clear_annotations(body.author.as_deref());
            send_json(&mut stream, 200, &serde_json::json!({ "removed": n }))
        }
        ("POST", "/api/annotations/resolve") => {
            let body: ResolveReq = match serde_json::from_slice(&req.body) {
                Ok(b) => b,
                Err(e) => return send_error(&mut stream, 400, &format!("Invalid JSON: {e}")),
            };
            if !live.resolve_annotation(body.id, body.reply) {
                return send_error(&mut stream, 404, "No such note");
            }
            send_json(&mut stream, 200, &serde_json::json!({ "ok": true }))
        }
        ("GET", p) if p.starts_with("/katex/") => {
            let rel = p.trim_start_matches("/katex/");
            // The workspace may be any folder; fall back to the KaTeX copy in the source tree.
            let mut dir = root.join("web/katex");
            if !dir.is_dir() {
                dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/katex");
            }
            let Ok(sub) = safe_rel_path(&dir, rel) else {
                return send_error(&mut stream, 400, "Invalid path");
            };
            match std::fs::read(&sub) {
                Ok(bytes) => {
                    let mime = match sub.extension().and_then(|e| e.to_str()).unwrap_or("") {
                        "css" => "text/css; charset=utf-8",
                        "js" => "application/javascript; charset=utf-8",
                        "woff2" => "font/woff2",
                        "woff" => "font/woff",
                        "ttf" => "font/ttf",
                        _ => "application/octet-stream",
                    };
                    write_response(&mut stream, 200, "OK", mime, &bytes)
                }
                Err(_) => send_error(&mut stream, 404, "Not found"),
            }
        }
        _ => send_error(&mut stream, 404, "Not found"),
    }
}
