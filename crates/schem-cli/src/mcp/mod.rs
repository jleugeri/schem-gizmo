//! Zero-dependency stdio JSON-RPC 2.0 MCP server backed by the exact same `schem_layout::api`
//! engine used by `schem editor`.
//!
//! Tool design: every tool that changes the circuit returns a *compact* summary (counts, routing
//! stats, layout issues, available keys) instead of the full SVG/HTML payload. Pictures are
//! requested explicitly with `render_png` (returned as an image) or `render_svg` (written to a file),
//! and interactive signal walkthroughs use `open_editor(preview: true)` + `set_values`.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use schem_layout::{
    Schematic, apply_values_to_svg, check_layout, generate_keyframes_json, render_svg_with_mode,
    route_schematic, unknown_keys,
};
use serde_json::{Value as JsonValue, json};

mod dispatch;
mod schema;

use dispatch::handle_tool_call;
#[cfg_attr(not(test), allow(unused_imports))]
pub use schema::MCP_TOOL_NAMES;
pub use schema::mcp_tools_list;

pub struct McpSession {
    /// Circuit, undo history, and signal values shared with `open_editor`.
    pub live: std::sync::Arc<crate::live::LiveSession>,
}

impl McpSession {
    pub fn new() -> Self {
        Self {
            live: std::sync::Arc::new(crate::live::LiveSession::new()),
        }
    }
}

impl Default for McpSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolve an output path: absolute (or `~/…`) paths are used as-is, relative ones are
/// resolved against the workspace root (and may not climb out of it).
pub(super) fn resolve_out_path(root: &Path, p: &str) -> Result<PathBuf, String> {
    let expanded = if let Some(rest) = p.strip_prefix("~/") {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(p)
    };
    if expanded.is_absolute() {
        return Ok(expanded);
    }
    if expanded
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(format!("Invalid relative path `{p}`"));
    }
    Ok(root.join(expanded))
}

pub(super) fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    std::fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Run the stdio JSON-RPC 2.0 MCP server until EOF on stdin.
pub fn run_mcp_server(root: PathBuf) -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut session = McpSession::new();
    let _ = server_info(); // pin start/build time now, so later binary updates show as stale

    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonValue = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": JsonValue::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(out, "{err_resp}").map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())?;
                continue;
            }
        };

        if let Some(resp) = handle_mcp_request(&req, &root, &mut session) {
            writeln!(out, "{resp}").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn ok_resp(id: &JsonValue, result: JsonValue) -> JsonValue {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err_resp(id: &JsonValue, code: i64, message: &str) -> JsonValue {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub(super) fn tool_error(msg: &str) -> JsonValue {
    json!({ "isError": true, "content": [{ "type": "text", "text": msg }] })
}

pub(super) fn text_result(structured: JsonValue) -> JsonValue {
    let text = serde_json::to_string_pretty(&structured).unwrap_or_default();
    json!({ "content": [{ "type": "text", "text": text }], "structuredContent": structured })
}

/// When this process started; used to detect a newer binary on disk (restart needed).
static STARTED: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();

fn fmt_time(t: std::time::SystemTime) -> String {
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // UTC, YYYY-MM-DD HH:MM (civil-from-days, Howard Hinnant).
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Version, build time of the running binary, and whether a newer one has been installed since
/// this server started (then the MCP server needs a restart to pick it up).
fn server_info() -> JsonValue {
    let started = *STARTED.get_or_init(std::time::SystemTime::now);
    let exe_mtime = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok());
    let built = BUILT_AT.get_or_init(|| exe_mtime.unwrap_or(started));
    let stale = exe_mtime.is_some_and(|m| m > *built);
    let mut v = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "built": fmt_time(*built),
    });
    if stale {
        v["stale"] = json!("a newer schem binary is installed: restart/reconnect the MCP server");
    }
    v
}

static BUILT_AT: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();

pub(super) fn kf_keys_list(kf: &JsonValue) -> Vec<String> {
    kf.get("keys")
        .and_then(|k| k.as_object())
        .map(|m| {
            m.keys()
                .filter(|k| !k.ends_with(":phase"))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn editor_url(session: &McpSession) -> Option<String> {
    let port = *session.live.editor_port.lock().unwrap();
    let suffix = if session.live.preview_mode() {
        "?preview=1"
    } else {
        ""
    };
    port.map(|p| format!("http://localhost:{p}/{suffix}"))
}

pub(super) fn apply_live_display_args(
    session: &mut McpSession,
    args: &JsonValue,
) -> Result<(), String> {
    update_values(session, args)?;
    if let Some(p) = args
        .get("preview")
        .or_else(|| args.get("preview_mode"))
        .and_then(|v| v.as_bool())
    {
        session.live.set_preview_mode(p);
    }
    if let Some(c) = args.get("caption").and_then(|v| v.as_str()) {
        session.live.set_caption(Some(c.to_string()));
    }
    Ok(())
}

/// Compact description of a circuit state: what an LLM needs to decide the next step.
fn circuit_summary(action: &str, schem: &Schematic, session: &McpSession) -> JsonValue {
    let routed = route_schematic(schem);
    let issues = check_layout(schem, &routed);
    let kf = generate_keyframes_json(schem, &routed);
    let keys = kf_keys_list(&kf);
    let count = |sev: &str| issues.iter().filter(|i| i.severity == sev).count();
    let top: Vec<JsonValue> = issues
        .iter()
        .filter(|i| i.severity != "info")
        .take(12)
        .map(|i| json!(format!("[{}] {}", i.severity, i.message)))
        .collect();
    let locked: Vec<&str> = schem
        .components
        .iter()
        .filter(|c| c.locked)
        .map(|c| c.id.as_str())
        .collect();
    let placement: Vec<JsonValue> = schem
        .components
        .iter()
        .map(|c| {
            let mut v = format!(
                "{} {} @({},{})",
                c.id,
                serde_json::to_value(c.kind)
                    .ok()
                    .and_then(|k| k.as_str().map(String::from))
                    .unwrap_or_default(),
                c.gx,
                c.gy
            );
            if c.rot != 0 {
                v.push_str(&format!(" rot{}", c.rot));
            }
            if c.flip {
                v.push_str(" flip");
            }
            if c.kind.is_port() && c.port_side != schem_layout::PortSide::Free {
                v.push_str(&format!(" side={:?}", c.port_side).to_lowercase());
            }
            if c.kind.is_port() && !c.port_dir.is_none() {
                v.push_str(&format!(" {:?}", c.port_dir).to_lowercase());
            }
            if c.locked {
                v.push_str(" locked");
            }
            if let Some(p) = &c.nest.parent {
                v.push_str(&format!(" in={p}"));
            }
            if c.nest.expanded {
                if let Some(f) = c.nest.frame {
                    v.push_str(&format!(
                        " expanded frame=({},{})-({},{})",
                        f[0], f[1], f[2], f[3]
                    ));
                }
                let pins: Vec<String> = c
                    .nest
                    .pin_at
                    .iter()
                    .map(|(n, p)| format!("{n}({},{})", p.x, p.y))
                    .collect();
                v.push_str(&format!(" | {}", pins.join(" ")));
                return json!(v);
            }
            if c.kind == schem_layout::ComponentKind::Module && c.nest.sub.is_some() {
                v.push_str(" collapsed");
            }
            if !c.kind.is_port() && !c.kind.is_supply() {
                v.push_str(&format!(
                    " | {}",
                    schem_layout::inspect::pin_positions_text(schem, c)
                ));
            }
            json!(v)
        })
        .collect();
    json!({
        "action": action,
        "circuit": schem.name,
        "slug": schem.slug,
        "counts": { "components": schem.components.len(), "nets": schem.nets.len(), "probes": schem.probes.len() },
        "grid_bbox": [routed.min_gx, routed.min_gy, routed.max_gx, routed.max_gy],
        "routing": { "crossings": routed.crossings.len(), "overflow_edges": routed.overflow_edges },
        "net_drawing": net_drawing(schem, &routed),
        "issues": { "errors": count("error"), "warnings": count("warn"), "top": top },
        "locked": locked,
        "placement": placement,
        "keys": keys,
        "current_values": session.live.values(),
        "history": session.live.history().status_json(),
        "open_annotations": session.live.annotations(false).len(),
        "server": server_info(),
    })
}

/// Nets not drawn as one plain wire: `virtual`, locked `drawn` ones, and cut `auto` ones with
/// their parts.
fn net_drawing(schem: &Schematic, routed: &schem_layout::RoutedSchematic) -> JsonValue {
    let mut out = serde_json::Map::new();
    for rn in &routed.nets {
        let Some(n) = schem.net(&rn.net_id) else {
            continue;
        };
        let mode = n.draw_mode();
        let text = match mode {
            schem_layout::NetDraw::Virtual => "virtual (labels only)".to_string(),
            schem_layout::NetDraw::Drawn => "drawn (locked)".to_string(),
            schem_layout::NetDraw::Auto if rn.parts > 1 => {
                format!("auto, cut into {} parts", rn.parts)
            }
            _ => continue,
        };
        out.insert(n.name.clone(), json!(text));
    }
    JsonValue::Object(out)
}

pub(super) fn summary_result(action: &str, schem: &Schematic, session: &McpSession) -> JsonValue {
    text_result(circuit_summary(action, schem, session))
}

pub(super) fn update_values(session: &mut McpSession, args: &JsonValue) -> Result<(), String> {
    let reset = args
        .get("reset_values")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let vals = if let Some(v) = args.get("values") {
        schem_layout::state::parse_values(v).map_err(|e| format!("Invalid `values`: {e}"))?
    } else {
        BTreeMap::new()
    };
    if reset || !vals.is_empty() {
        session.live.set_values(vals, reset);
    }
    Ok(())
}

/// Render the circuit to an SVG string at the session's values; also report unknown keys.
pub(super) fn render_static_svg(
    schem: &Schematic,
    session: &McpSession,
    grid: bool,
) -> (String, Vec<String>) {
    let routed = route_schematic(schem);
    let svg = render_svg_with_mode(schem, &routed, grid, false);
    let kf = generate_keyframes_json(schem, &routed);
    let vals = session.live.values();
    let unknown = unknown_keys(&kf, &vals);
    (apply_values_to_svg(&svg, &kf, &vals), unknown)
}

/// Locate an SVG → PNG converter (`rsvg-convert`, `resvg`, or ImageMagick).
fn find_converter() -> Option<(PathBuf, &'static str)> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(d));
    }
    for (name, kind) in [
        ("rsvg-convert", "rsvg"),
        ("resvg", "resvg"),
        ("magick", "magick"),
    ] {
        for d in &dirs {
            let p = d.join(name);
            if p.is_file() {
                return Some((p, kind));
            }
        }
    }
    None
}

pub(super) fn svg_to_png(svg_path: &Path, png_path: &Path, width: u32) -> Result<(), String> {
    let (bin, kind) = find_converter()
        .ok_or("No SVG→PNG converter found; install librsvg (`brew install librsvg`) or resvg")?;
    let w = width.to_string();
    let mut cmd = std::process::Command::new(&bin);
    match kind {
        "rsvg" => {
            cmd.args(["-w", &w, "-b", "white", "-o"])
                .arg(png_path)
                .arg(svg_path);
        }
        "resvg" => {
            cmd.args(["-w", &w, "--background", "white"])
                .arg(svg_path)
                .arg(png_path);
        }
        _ => {
            cmd.args(["-background", "white", "-density", "192"])
                .arg(svg_path)
                .args(["-resize", &w])
                .arg(png_path);
        }
    }
    let out = cmd
        .output()
        .map_err(|e| format!("running {}: {e}", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed: {}",
            bin.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

pub(super) fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if ch.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Pure, synchronous JSON-RPC 2.0 dispatcher (public for unit and parity tests).
pub fn handle_mcp_request(
    req: &JsonValue,
    root: &Path,
    session: &mut McpSession,
) -> Option<JsonValue> {
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = req.get("id").cloned();

    // JSON-RPC notifications have no `id` and expect no reply.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap();
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => Some(ok_resp(
            &id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "schem",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(ok_resp(&id, json!({}))),
        "tools/list" => Some(ok_resp(&id, json!({ "tools": mcp_tools_list() }))),
        "resources/list" => Some(ok_resp(&id, json!({ "resources": [] }))),
        "resources/read" => {
            let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
            Some(err_resp(&id, -32602, &format!("Unknown resource `{uri}`")))
        }
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let res = handle_tool_call(name, &args, root, session);
            Some(ok_resp(&id, res))
        }
        other => Some(err_resp(
            &id,
            -32601,
            &format!("Method not found: `{other}`"),
        )),
    }
}

pub(super) fn session_or_arg(
    args: &JsonValue,
    session: &McpSession,
) -> Result<Schematic, JsonValue> {
    if let Some(sv) = args.get("schematic") {
        serde_json::from_value::<Schematic>(sv.clone())
            .map_err(|e| tool_error(&format!("Invalid `schematic`: {e}")))
    } else if let Some(cur) = session.live.current() {
        Ok(cur)
    } else {
        Err(tool_error(
            "No circuit in this session yet: call build_circuit or import_circuit first.",
        ))
    }
}

pub(super) fn set_current(session: &mut McpSession, schem: Schematic) {
    if let Some(prev) = session.live.current() {
        session.live.commit(prev, schem);
    } else {
        session.live.set_initial(schem);
    }
}
