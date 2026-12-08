//! Zero-dependency stdio JSON-RPC 2.0 MCP server + SEP-1865 MCP App (`ui://schem/viewer.html`)
//! backed by the exact same `schem_layout::api` engine used by `schem editor`.
//!
//! Tool design: every tool that changes the circuit returns a *compact* summary (counts, routing
//! stats, layout issues, available keys) instead of the full SVG/HTML payload. Pictures are
//! requested explicitly with `render_png` (returned as an image), `render_svg` (written to a file)
//! or `show_circuit` (interactive MCP App view).

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use schem_layout::{
    CompactCircuitSpec, MutationOp, Schematic, apply_mutation, apply_values_to_svg, auto_place,
    build_render_payload, build_schematic_from_spec, check_layout, export_spice,
    generate_keyframes_json, import_spice, import_xschem, list_symbols_json,
    render_inline_widget_html, render_svg_with_mode, route_schematic, unknown_keys,
};
use serde_json::{Value as JsonValue, json};

pub const MCP_APP_RESOURCE_URI: &str = "ui://schem/viewer.html";
pub const MCP_APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

/// Canonical list of MCP tools exposed by `schem mcp` (verified by automated API-parity tests).
#[cfg_attr(not(test), allow(dead_code))]
pub const MCP_TOOL_NAMES: &[&str] = &[
    "list_symbols",
    "build_circuit",
    "import_circuit",
    "edit_circuit",
    "autoplace_circuit",
    "undo",
    "redo",
    "get_circuit",
    "check_layout",
    "get_routes",
    "inspect_point",
    "get_labels",
    "render_png",
    "render_svg",
    "show_circuit",
    "export_gizmo",
    "export_spice",
    "open_editor",
    "get_values",
    "set_values",
    "get_notes",
    "resolve_note",
];

/// Per-connection MCP state: circuit, undo history, and current key values (`v(x)`,
/// `state(M1:switch)`, …) shared with the browser editor this process can host (`open_editor`).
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
fn resolve_out_path(root: &Path, p: &str) -> Result<PathBuf, String> {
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

fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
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

fn values_schema() -> JsonValue {
    json!({
        "type": "object",
        "additionalProperties": { "type": "number" },
        "description": "Key values to show, merged into the session's current values (e.g. {\"v(F)\": 1, \"state(Mset:switch)\": 0.5}). Voltages/states in [0,1], currents in [-1,1]. Keys are listed in every summary."
    })
}

/// Build the full `tools/list` schema array.
pub fn mcp_tools_list() -> Vec<JsonValue> {
    let ui_meta = json!({
        "ui": { "resourceUri": MCP_APP_RESOURCE_URI },
        "ui/resourceUri": MCP_APP_RESOURCE_URI,
    });
    let op_enum: Vec<JsonValue> = MutationOp::ALL_OP_NAMES.iter().map(|s| json!(s)).collect();
    let schematic_arg = json!({ "type": "object", "description": "Optional explicit Schematic JSON (as returned by get_circuit); defaults to the session circuit." });
    let side_enum = json!(["free", "left", "right", "top", "bottom"]);

    vec![
        json!({
            "name": "list_symbols",
            "description": "List component kinds with their pins and built-in state overlays, plus all edit_circuit operations.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "build_circuit",
            "description": "Create the session circuit from a topology-first spec and lay it out. Components with gx/gy stay exactly there; the rest are auto-placed around them (ports facing inputs go left, outputs right; shared VDD/GND are split into local symbols). Returns a compact summary with routing stats, layout issues and the probe keys; call render_png to see it. Grid: gx right, gy down, most symbols are 2x2, PMOS source on top, NMOS drain on top.",
            "inputSchema": {
                "type": "object",
                "required": ["components", "nets"],
                "properties": {
                    "name": { "type": "string", "description": "Display title." },
                    "slug": { "type": "string", "description": "File-name slug for exports." },
                    "components": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["id", "kind"],
                            "properties": {
                                "id": { "type": "string" },
                                "kind": { "type": "string", "description": "See list_symbols (e.g. nmos, pmos, nand, transmission_gate, capacitor, port, vdd, gnd, module)." },
                                "label": { "type": "string", "description": "Label (TeX allowed); defaults to the id." },
                                "gx": { "type": "integer" },
                                "gy": { "type": "integer" },
                                "rot": { "type": "integer", "description": "Quarter turns clockwise (0-3)." },
                                "flip": { "type": "boolean", "description": "Mirror horizontally." },
                                "port_side": { "type": "string", "enum": side_enum, "description": "For ports: pin to a drawing edge. 'free' ports are given a side automatically when auto-placed (inputs left, outputs right; from `dir` or from what drives the net). On a label_only net an edge port is not wired: its symbol and name at the edge stand in, like the pin labels." },
                                "dir": { "type": "string", "enum": ["none", "input", "output"], "description": "For ports: input = pentagon pointing into the circuit, output = diamond, none = circle (default)." },
                                "pins": {
                                    "type": "object",
                                    "description": "For kind 'module': pin names per side, in order. Example {\"left\":[\"D\",\"CLK\"],\"right\":[\"Q\"]}.",
                                    "properties": {
                                        "left": { "type": "array", "items": { "type": "string" } },
                                        "right": { "type": "array", "items": { "type": "string" } },
                                        "top": { "type": "array", "items": { "type": "string" } },
                                        "bottom": { "type": "array", "items": { "type": "string" } }
                                    }
                                },
                                "locked": { "type": "boolean", "description": "Keep fixed during all later auto-placement." },
                                "contents": { "type": "object", "description": "For kind 'module': the circuit inside, same shape as this spec ({components, nets}). Its ports become the module pins (port id = pin name; port_side/dir set side and direction); outer nets use \"Module.pin\". Inner ids get the prefix \"Module/\" (e.g. U1/Mn). Exported to SPICE as a .subckt." },
                                "expanded": { "type": "boolean", "description": "For kind 'module' with contents: draw the contents in place inside a dashed frame (module pins become boundary ports on the frame) instead of a box." }
                            }
                        }
                    },
                    "nets": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["name", "pins"],
                            "properties": {
                                "name": { "type": "string" },
                                "pins": { "type": "array", "items": { "type": "string" }, "description": "\"Comp.pin\" strings." },
                                "bus": { "type": "integer", "description": "Draw as a bus of this width." },
                                "label": { "type": "string", "description": "Display label (TeX), e.g. \\overline{\\mathrm{CLK}}; defaults to the name." },
                                "label_only": { "type": "boolean", "description": "Same as draw: virtual." },
                                "draw": { "type": "string", "enum": ["auto", "drawn", "virtual"], "description": "auto (default): auto-placement may cut the net into labelled parts when that removes crossings or long detours; drawn: always one wire; virtual: no wires, a labelled stub per pin (clocks, enables)." }
                            }
                        }
                    },
                    "probes": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["kind", "target"],
                            "properties": {
                                "kind": { "type": "string", "description": "voltage | current | a component state id (switch, voltage, logic)." },
                                "target": { "type": "string", "description": "Net name (voltage), Comp.pin (current), or component id (state)." },
                                "label": { "type": "string" }
                            }
                        }
                    },
                    "hops": { "type": "boolean", "description": "Draw jump arcs at wire crossings." },
                    "local_supplies": { "type": "boolean", "description": "Split VDD/GND symbols without a position into one local symbol per pin (default true)." },
                    "port_symbols": { "type": "boolean", "description": "Draw ports with dir input/output as a pentagon pointing into the circuit / a diamond (default true; false = every port a plain circle)." }
                }
            }
        }),
        json!({
            "name": "import_circuit",
            "description": "Create the session circuit from an xschem (.sch) schematic or SPICE netlist, auto-placed. Returns a compact summary.",
            "inputSchema": {
                "type": "object",
                "required": ["format", "content"],
                "properties": {
                    "format": { "type": "string", "enum": ["xschem", "spice", "json"], "description": "json = a saved .schematic.json" },
                    "content": { "type": "string", "description": "Raw xschem or SPICE text." },
                    "slug": { "type": "string" },
                    "name": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "edit_circuit",
            "description": "Apply one or more edit operations in order, as a single undo step (e.g. move_comp {id,gx,gy}, set_locked {id,locked}, set_port_side {id,side}, set_port_dir {id,dir: input|output|none}, set_port_symbols {enabled}, set_net_draw {net_id,draw: auto|drawn|virtual}, optimize_cuts {}, expand_module {id} / collapse_module {id} (show a module's contents in place inside a dashed frame, or fold back to a box; moving parts into/out of a frame moves them into/out of the module, and wires crossing a frame become module pins on that side), fit_module {id} (shrink the frame to its contents), autoplace_module {id} (place a module's contents on their own), straighten_ports {} (slide unlocked ports so their first wire is straight), set_cut_weights {auto_cut?,crossing?,cut?,length?,bend?,min_gain?}, set_place_weights {weights:{name:value},reset?} (auto-placement penalties: wirelength, crossing, pmos_above, drain_align, series_dx, series_dy, area, pair_row, pair_orient, pair_gap, pair_axis, pair_cross, tail_center, supply_row, pin_clash), set_label_side {id,side}, add_net_waypoint {net_id,gx,gy}, set_label_offset {id,offset:[dx,dy]}). Returns a compact summary.",
            "inputSchema": {
                "type": "object",
                "required": ["actions"],
                "properties": {
                    "actions": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["op"],
                            "properties": { "op": { "type": "string", "enum": op_enum } }
                        }
                    }
                }
            }
        }),
        json!({
            "name": "autoplace_circuit",
            "description": "Re-run auto-placement on the session circuit. Locked components (and any listed in `hold`) stay put. Afterwards `auto` nets may be cut into labelled parts where that removes crossings (see `net_drawing` in the summary; weights via set_cut_weights, off with auto_cut:false). Returns a compact summary.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hold": { "type": "array", "items": { "type": "string" }, "description": "Extra component ids to keep fixed for this run only." }
                }
            }
        }),
        json!({
            "name": "undo",
            "description": "Undo the last change to the session circuit.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "redo",
            "description": "Redo the last undone change.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_circuit",
            "description": "Return the session circuit as Schematic JSON (components with positions, nets, probes), optionally with the routed wire geometry.",
            "inputSchema": {
                "type": "object",
                "properties": { "include_routing": { "type": "boolean" } }
            }
        }),
        json!({
            "name": "check_layout",
            "description": "List all layout issues: routing overflow, overlapping parts, labels on wires/symbols/each other, different nets running close in parallel, unconnected pins.",
            "inputSchema": { "type": "object", "properties": { "schematic": schematic_arg } }
        }),
        json!({
            "name": "get_routes",
            "description": "Per-net wires in grid coordinates (polylines like \"(23,8)-(23,12)-(25,12)\"), with length, bends and crossings, worst nets first. Use to judge readability and to pick nets to reroute or make label_only.",
            "inputSchema": { "type": "object", "properties": {
                "nets": { "type": "array", "items": { "type": "string" }, "description": "Only these net names (default all)." },
                "limit": { "type": "integer", "description": "At most this many nets (default all)." }
            } }
        }),
        json!({
            "name": "inspect_point",
            "description": "What is at grid point (gx, gy): symbol bodies, pins (with their nets), wires passing through, labels covering it. Use instead of reading pixels.",
            "inputSchema": { "type": "object", "properties": {
                "gx": { "type": "integer" }, "gy": { "type": "integer" },
                "radius": { "type": "integer", "description": "Also report points within this Chebyshev radius (default 0)." }
            }, "required": ["gx", "gy"] }
        }),
        json!({
            "name": "get_labels",
            "description": "All placed labels (component, probe, net) with centre and half-size in grid units and their px offset from the anchor (what set_label_offset takes). set_label_side {id, side: left|right|above|below} places a component label without pixel maths.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "open_editor",
            "description": "Start the browser editor inside this server, sharing this session: the user's edits, signal values, and undo history stay synced live (~400 ms). Pass preview:true for a clean Pure Preview window with live signal coloring and sliders/toggles (recommended when show_circuit exceeds tool-result size limits). Returns the URL; tell the user to open it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": { "type": "integer", "description": "Port (default 4177; 0 = any free port)." },
                    "preview": { "type": "boolean", "description": "Open in Pure Preview mode (hides editing chrome, shows clean schematic + signal controls)." },
                    "values": values_schema(),
                    "reset_values": { "type": "boolean", "description": "Clear existing signal values first." },
                    "caption": { "type": "string", "description": "Optional short walkthrough step caption shown in the preview header." }
                }
            }
        }),
        json!({
            "name": "get_values",
            "description": "Read the current shared signal values (`v(net)`, `state(...)`, `i(...)`), available keys, preview mode, and caption (includes changes the user made with sliders/toggles in the browser).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "set_values",
            "description": "Set live signal/probe values (and optional preview mode / walkthrough caption) in the shared session without re-sending SVG/HTML. The browser editor updates live within ~400 ms, colouring probed and unprobed `v(<net>)` wires by level. Ideal for step-by-step circuit walkthroughs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "values": values_schema(),
                    "reset_values": { "type": "boolean", "description": "Clear all values before applying `values`." },
                    "preview": { "type": "boolean", "description": "Toggle Pure Preview mode in the open editor." },
                    "caption": { "type": "string", "description": "Optional walkthrough caption shown in the preview header (pass empty string to clear)." }
                }
            }
        }),
        json!({
            "name": "get_notes",
            "description": "Review notes the user left in the editor (Note tool): id, grid point, element under the click, text. Unresolved only unless include_resolved.",
            "inputSchema": { "type": "object", "properties": {
                "include_resolved": { "type": "boolean" }
            } }
        }),
        json!({
            "name": "resolve_note",
            "description": "Mark a review note as handled, with an optional short reply shown to the user in the editor.",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "integer" }, "reply": { "type": "string" }
            }, "required": ["id"] }
        }),
        json!({
            "name": "render_png",
            "description": "Render the session circuit (at the session's current key values) to a PNG and return it as an image. Also writes the file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "values": values_schema(),
                    "reset_values": { "type": "boolean", "description": "Clear the session values first (all keys back to their base state)." },
                    "width": { "type": "integer", "description": "Pixel width (default 1400)." },
                    "grid": { "type": "boolean", "description": "Draw the placement grid (useful for choosing gx/gy)." },
                    "path": { "type": "string", "description": "Output file (absolute, ~/…, or relative to the workspace). Default renders/<slug>.png." }
                }
            }
        }),
        json!({
            "name": "render_svg",
            "description": "Render the session circuit (at the session's current key values) to an SVG file and return its path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "values": values_schema(),
                    "reset_values": { "type": "boolean" },
                    "grid": { "type": "boolean" },
                    "path": { "type": "string", "description": "Output file. Default renders/<slug>.svg." },
                    "inline": { "type": "boolean", "description": "Also return the SVG text (large)." }
                }
            }
        }),
        json!({
            "name": "show_circuit",
            "description": "Show the session circuit as an interactive view with a slider per key, starting at the session's current values. Note: returns full SVG + HTML; clients with small tool-result limits should prefer open_editor(preview:true) + set_values.",
            "_meta": ui_meta,
            "inputSchema": {
                "type": "object",
                "properties": { "values": values_schema(), "reset_values": { "type": "boolean" } }
            }
        }),
        json!({
            "name": "export_gizmo",
            "description": "Write <slug>.schematic.json, the clean gizmo SVG and <slug>.keyframes.json (SPICE-keyed) for driving the view from data.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dir": { "type": "string", "description": "Output folder (absolute, ~/…, or relative to the workspace). Default: circuits/ for the schematic and assets/ for SVG + keyframes." },
                    "export_assets": { "type": "boolean", "description": "Also write the SVG and keyframes (default true)." },
                    "schematic": schematic_arg
                }
            }
        }),
        json!({
            "name": "export_spice",
            "description": "Export the session circuit as a SPICE netlist; returns the text and optionally writes it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Optional output file." },
                    "schematic": schematic_arg
                }
            }
        }),
    ]
}

fn ok_resp(id: &JsonValue, result: JsonValue) -> JsonValue {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err_resp(id: &JsonValue, code: i64, message: &str) -> JsonValue {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_error(msg: &str) -> JsonValue {
    json!({ "isError": true, "content": [{ "type": "text", "text": msg }] })
}

fn text_result(structured: JsonValue) -> JsonValue {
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

fn kf_keys_list(kf: &JsonValue) -> Vec<String> {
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

fn editor_url(session: &McpSession) -> Option<String> {
    let port = *session.live.editor_port.lock().unwrap();
    let suffix = if session.live.preview_mode() {
        "?preview=1"
    } else {
        ""
    };
    port.map(|p| format!("http://localhost:{p}/{suffix}"))
}

fn apply_live_display_args(session: &mut McpSession, args: &JsonValue) -> Result<(), String> {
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
        "open_notes": session.live.notes(false).len(),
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

fn summary_result(action: &str, schem: &Schematic, session: &McpSession) -> JsonValue {
    text_result(circuit_summary(action, schem, session))
}

fn update_values(session: &mut McpSession, args: &JsonValue) -> Result<(), String> {
    let reset = args
        .get("reset_values")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let vals = if let Some(v) = args.get("values") {
        serde_json::from_value::<BTreeMap<String, f32>>(v.clone())
            .map_err(|e| format!("Invalid `values` (expected key -> number): {e}"))?
    } else {
        BTreeMap::new()
    };
    if reset || !vals.is_empty() {
        session.live.set_values(vals, reset);
    }
    Ok(())
}

/// Render the circuit to an SVG string at the session's values; also report unknown keys.
fn render_static_svg(schem: &Schematic, session: &McpSession, grid: bool) -> (String, Vec<String>) {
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

fn svg_to_png(svg_path: &Path, png_path: &Path, width: u32) -> Result<(), String> {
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

fn base64(data: &[u8]) -> String {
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
                    "tools": {},
                    "resources": {}
                },
                "serverInfo": {
                    "name": "schem",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(ok_resp(&id, json!({}))),
        "tools/list" => Some(ok_resp(&id, json!({ "tools": mcp_tools_list() }))),
        "resources/list" => Some(ok_resp(
            &id,
            json!({
                "resources": [{
                    "uri": MCP_APP_RESOURCE_URI,
                    "name": "Interactive Schematic Viewer",
                    "description": "CSP-safe SEP-1865 MCP App that renders interactive SVG circuits with SPICE-named keyframes and animated signed currents.",
                    "mimeType": MCP_APP_MIME_TYPE,
                    "_meta": {
                        "ui": { "prefersBorder": false }
                    }
                }]
            }),
        )),
        "resources/read" => {
            let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
            if uri == MCP_APP_RESOURCE_URI {
                Some(ok_resp(
                    &id,
                    json!({
                        "contents": [{
                            "uri": MCP_APP_RESOURCE_URI,
                            "mimeType": MCP_APP_MIME_TYPE,
                            "text": MCP_APP_VIEWER_HTML,
                            "_meta": {
                                "ui": { "prefersBorder": false }
                            }
                        }]
                    }),
                ))
            } else {
                Some(err_resp(&id, -32602, &format!("Unknown resource `{uri}`")))
            }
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

fn session_or_arg(args: &JsonValue, session: &McpSession) -> Result<Schematic, JsonValue> {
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

fn set_current(session: &mut McpSession, schem: Schematic) {
    if let Some(prev) = session.live.current() {
        session.live.commit(prev, schem);
    } else {
        session.live.set_initial(schem);
    }
}

fn handle_tool_call(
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
                    .map(|n| format!("v({})", n.name))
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
        "get_notes" => {
            let all = args
                .get("include_resolved")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            text_result(json!({ "notes": session.live.notes(all) }))
        }
        "resolve_note" => {
            let Some(id) = args.get("id").and_then(|v| v.as_u64()) else {
                return tool_error("Missing `id`");
            };
            let reply = args.get("reply").and_then(|v| v.as_str()).map(String::from);
            if session.live.resolve_note(id, reply) {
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
        "show_circuit" => {
            let schem = match session_or_arg(&json!({}), session) {
                Ok(s) => s,
                Err(e) => return e,
            };
            if let Err(e) = update_values(session, args) {
                return tool_error(&e);
            }
            let mut structured =
                build_render_payload(&schem, false, false, Some(&*session.live.history()));
            let vals = session.live.values();
            let widget = render_inline_widget_html(&schem, &vals);
            if let Some(obj) = structured.as_object_mut() {
                obj.insert("values".into(), json!(vals));
                obj.insert("widget_html".into(), json!(widget));
            }
            json!({
                "content": [{ "type": "text", "text": format!("Showing `{}` interactively ({} keys).", schem.name, structured["keyframes"]["keys"].as_object().map(|m| m.len()).unwrap_or(0)) }],
                "structuredContent": structured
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
                let kf_p = assets_dir.join(format!("{}.keyframes.json", schem.slug));
                if let Err(e) = write_file(&svg_p, clean_svg.as_bytes()) {
                    return tool_error(&e);
                }
                if let Err(e) = write_file(
                    &kf_p,
                    (serde_json::to_string_pretty(&kf).unwrap() + "\n").as_bytes(),
                ) {
                    return tool_error(&e);
                }
                saved.push(svg_p.display().to_string());
                saved.push(kf_p.display().to_string());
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

/// Self-contained, zero-CDN SEP-1865 MCP App HTML resource (`ui://schem/viewer.html`).
/// Communicates with MCP App hosts (Antigravity, Claude, etc.) over standard `postMessage` JSON-RPC 2.0.
pub const MCP_APP_VIEWER_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Interactive Schematic Viewer</title>
<style>
  * { box-sizing: border-box; }
  html, body { margin: 0; padding: 0; background: transparent; color: var(--color-text-primary, #0f172a); font-family: var(--font-sans, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif); font-size: 13px; }
  :root[data-theme="dark"] body { color: #e2e8f0; }
  .shell { padding: 8px 4px; }
  .bar { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 0 4px 8px; border-bottom: 1px solid var(--color-border-primary, #e2e8f0); }
  .bar button { padding: 4px 9px; border-radius: 6px; border: 1px solid var(--color-border-primary, #cbd5e1); background: var(--color-background-secondary, #fff); color: inherit; font: inherit; font-size: 12px; cursor: pointer; }
  .bar button.active { background: #2563eb; border-color: #2563eb; color: #fff; }
  .slider-chip { display: inline-flex; align-items: center; gap: 5px; font-size: 12px; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
  .stage { display: flex; justify-content: center; padding: 10px 4px 4px; overflow-x: auto; }
  .wrap { display: block; width: 100%; background: #ffffff; border-radius: 8px; padding: 8px; border: 1px solid var(--color-border-primary, #e2e8f0); }
  .svg-box { position: relative; width: 100%; line-height: 0; }
  .svg-box > svg { display: block; width: 100%; height: auto; }
  .overlay { position: absolute; inset: 0; pointer-events: none; overflow: visible; }
  .lbl { position: absolute; transform: translate(-50%, -50%); display: inline-flex; align-items: center; gap: calc(4px * var(--lbl-scale, 1)); white-space: nowrap; font-size: calc(13px * var(--lbl-scale, 1)); color: #0f172a; line-height: 1.2; font-family: Georgia, "Times New Roman", serif; font-style: italic; }
  .lbl .val { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-style: normal; font-size: calc(11px * var(--lbl-scale, 1)); color: #334155; }
  .empty { color: #64748b; padding: 18px 12px; text-align: center; font-size: 12px; }
</style>
</head>
<body>
<div class="shell" id="shell">
  <div class="bar" id="bar" style="display:none"></div>
  <div class="stage" id="stage"><div class="empty">Waiting for circuit data…</div></div>
</div>
<script>
let KF = null;
let VALUES = {};
let svg = null;
const mirrors = new Map();
const stateVals = {};

function postRpc(msg) {
  if (window.parent && window.parent !== window) {
    window.parent.postMessage(msg, '*');
  }
}

function reportSize() {
  const h = Math.ceil(document.getElementById('shell').getBoundingClientRect().height) + 8;
  postRpc({ jsonrpc: '2.0', method: 'ui/notifications/size-changed', params: { height: h } });
}

function texHtml(t) {
  return String(t || '')
    .replace(/\\mathrm\{([^}]*)\}/g, '<span style="font-style:normal">$1</span>')
    .replace(/_\{\s*([^}]*)\s*\}/g, '<sub>$1</sub>').replace(/_([A-Za-z0-9]+)/g, '<sub>$1</sub>')
    .replace(/\^\{\s*([^}]*)\s*\}/g, '<sup>$1</sup>').replace(/\^([A-Za-z0-9+-]+)/g, '<sup>$1</sup>');
}

function lerpVal(a, b, t) {
  if (typeof a === 'number' && typeof b === 'number') return a + (b - a) * t;
  if (Array.isArray(a) && Array.isArray(b)) return a.map((x, i) => x + (b[i] - x) * t);
  if (a && b && typeof a === 'object') {
    const out = {};
    for (const k of Object.keys(a)) out[k] = a[k] + (b[k] - a[k]) * t;
    return out;
  }
  return b;
}

function evalKey(stops, c) {
  if (!stops || !stops.length) return {};
  if (c <= stops[0].coord) return stops[0].values;
  if (c >= stops[stops.length - 1].coord) return stops[stops.length - 1].values;
  for (let i = 0; i < stops.length - 1; i++) {
    const s0 = stops[i], s1 = stops[i + 1];
    if (c >= s0.coord && c <= s1.coord) {
      const t = (c - s0.coord) / Math.max(1e-6, s1.coord - s0.coord);
      const out = {};
      for (const k of Object.keys(s0.values)) out[k] = lerpVal(s0.values[k], s1.values[k], t);
      return out;
    }
  }
  return stops[0].values;
}

function applyState() {
  if (!svg || !KF) return;
  const merged = Object.assign({}, KF.base || {});
  for (const [k, stops] of Object.entries(KF.keys || {})) {
    if (k in stateVals) Object.assign(merged, evalKey(stops, stateVals[k]));
  }
  for (const [attrKey, val] of Object.entries(merged)) {
    const dot = attrKey.lastIndexOf('.');
    const id = attrKey.slice(0, dot), attr = attrKey.slice(dot + 1);
    const el = svg.querySelector('#' + CSS.escape(id));
    if (!el) continue;
    if (attr === 'text') {
      const s = typeof val === 'number' ? val.toFixed(2) : String(val);
      el.textContent = s;
      if (mirrors.has(id)) mirrors.get(id).textContent = s;
    } else if (attr === 'transform' && val && typeof val === 'object') {
      el.setAttribute('transform', `rotate(${val.rot.toFixed(2)},${val.px.toFixed(2)},${val.py.toFixed(2)})`);
    } else if ((attr === 'stroke' || attr === 'fill') && Array.isArray(val)) {
      el.setAttribute(attr, `rgba(${Math.round(val[0]*255)},${Math.round(val[1]*255)},${Math.round(val[2]*255)},${(val[3]??1).toFixed(3)})`);
    } else {
      el.setAttribute(attr, String(val));
    }
  }
}

function renderPayload(data) {
  if (!data || !data.svg) return;
  KF = data.keyframes || { base: {}, keys: {} };
  VALUES = (data.values && typeof data.values === 'object') ? data.values : {};
  for (const k of Object.keys(stateVals)) delete stateVals[k];
  mirrors.clear();

  const stage = document.getElementById('stage');
  stage.innerHTML = `<div class="wrap" id="wrap"><div class="svg-box" id="svgBox">${data.svg}<div class="overlay" id="overlay"></div></div></div>`;
  svg = stage.querySelector('#wrap svg');
  const overlay = stage.querySelector('#overlay');

  const vb = (svg.getAttribute('viewBox') || '0 0 1 1').trim().split(/\s+/).map(Number);
  const vbW = vb[2] || 480;
  const vbH = vb[3] || 360;
  const wrap = document.getElementById('wrap');
  if (wrap) {
    wrap.style.maxWidth = `${Math.round(Math.min(vbW, 720 * (vbW / vbH)) + 16)}px`;
  }
  svg.querySelectorAll('#labels-layer [data-tex]').forEach((a) => {
    const lx = parseFloat(a.getAttribute('data-label-x') || '0');
    const ly = parseFloat(a.getAttribute('data-label-y') || '0');
    const d = document.createElement('div');
    d.className = 'lbl';
    d.style.left = `${((lx - vb[0]) / vb[2]) * 100}%`;
    d.style.top = `${((ly - vb[1]) / vb[3]) * 100}%`;
    const sp = document.createElement('span');
    sp.innerHTML = a.getAttribute('data-html') ?? texHtml(a.getAttribute('data-tex'));
    d.appendChild(sp);
    const r = a.querySelector('[id$="-val"]');
    if (r) {
      const vs = document.createElement('span');
      vs.className = 'val';
      vs.textContent = r.textContent || '';
      d.appendChild(vs);
      mirrors.set(r.id, vs);
    }
    overlay.appendChild(d);
  });
  svg.classList.add('has-html-labels');
  // Labels live in an HTML overlay: scale them with the drawing (rendered px per viewBox unit)
  // so they keep the same proportions as in the SVG/PNG at any size.
  const fitLabels = () => {
    const w = svg.getBoundingClientRect().width;
    if (w > 0) overlay.style.setProperty('--lbl-scale', String(w / vbW));
  };
  fitLabels();
  if (window.ResizeObserver) new ResizeObserver(fitLabels).observe(svg);

  const bar = document.getElementById('bar');
  bar.innerHTML = '';
  {
    const keys = Object.keys(KF.keys || {}).filter((k) => !k.endsWith(':phase'));
    bar.style.display = keys.length ? 'flex' : 'none';
    keys.forEach((k) => {
      const stops = KF.keys[k];
      const lo = stops[0].coord, hi = stops[stops.length - 1].coord;
      const lbl = document.createElement('label');
      lbl.className = 'slider-chip';
      const v0 = (k in VALUES) ? VALUES[k] : 0;
      lbl.innerHTML = `<span>${k}</span><input type="range" min="${lo}" max="${hi}" step="0.02" value="${v0}">`;
      const inp = lbl.querySelector('input');
      stateVals[k] = v0;
      inp.addEventListener('input', () => { stateVals[k] = parseFloat(inp.value); applyState(); });
      bar.appendChild(lbl);
    });
    applyState();
  }
  requestAnimationFrame(reportSize);
}

function applyHostVars(ctx) {
  if (!ctx) return;
  if (ctx.theme) document.documentElement.dataset.theme = ctx.theme;
  const vars = ctx.styles && ctx.styles.variables;
  if (vars && typeof vars === 'object') {
    for (const [k, v] of Object.entries(vars)) {
      if (v != null) document.documentElement.style.setProperty(k, String(v));
    }
  }
}

window.addEventListener('message', (ev) => {
  const msg = ev.data;
  if (!msg || typeof msg !== 'object') return;
  if (msg.id === 1 && msg.result) {
    applyHostVars(msg.result.hostContext);
    postRpc({ jsonrpc: '2.0', method: 'ui/notifications/initialized', params: {} });
    reportSize();
    return;
  }
  if (msg.method === 'ui/notifications/host-context-changed') {
    applyHostVars(msg.params);
    return;
  }
  if (msg.method === 'ui/notifications/tool-result' && msg.params) {
    const sc = msg.params.structuredContent || (msg.params.result && msg.params.result.structuredContent);
    if (sc && sc.svg) renderPayload(sc);
  }
});

let lastT = performance.now();
function tick(now) {
  const dt = Math.min(0.05, (now - lastT) / 1000);
  lastT = now;
  if (KF && KF.keys) {
    let dirty = false;
    for (const k of Object.keys(KF.keys)) {
      if (k.endsWith(':phase')) {
        const baseK = k.slice(0, -6);
        const cur = stateVals[baseK] || 0;
        if (Math.abs(cur) > 0.01) {
          let ph = ((stateVals[k] || 0) + cur * dt * 2.0) % 1.0;
          if (ph < -1.0) ph += 2.0;
          if (ph > 1.0) ph -= 2.0;
          stateVals[k] = ph;
          dirty = true;
        }
      }
    }
    if (dirty) applyState();
  }
  requestAnimationFrame(tick);
}
requestAnimationFrame(tick);

postRpc({
  jsonrpc: '2.0',
  id: 1,
  method: 'ui/initialize',
  params: {
    appInfo: { name: 'schem-viewer', version: '0.1.0' },
    appCapabilities: {},
    protocolVersion: '2026-01-26'
  }
});
</script>
</body>
</html>
"##;
