use schem_layout::MutationOp;
use serde_json::{Value as JsonValue, json};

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
    "export_gizmo",
    "export_spice",
    "open_editor",
    "get_values",
    "set_values",
    "get_annotations",
    "resolve_annotation",
    "add_annotation",
    "clear_annotations",
];

fn values_schema() -> JsonValue {
    json!({
        "type": "object",
        "additionalProperties": { "type": ["number", "string", "null"] },
        "description": "Key values to show, merged into the session's current values (e.g. {\"v(F)\": 1, \"state(Mset:switch)\": 0.5}). Voltages/states in [0,1], currents in [-1,1]. A voltage of null or \"Z\" marks the net floating (grey dashed wire, label Z). Nets inside modules are addressed by path, e.g. v(FULL/HALF/Fb); a value on any net joined through module pins colours all of them. Keys are listed in every summary."
    })
}

/// Build the full `tools/list` schema array.
pub fn mcp_tools_list() -> Vec<JsonValue> {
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
            "description": "Start the browser editor inside this server, sharing this session: the user's edits, signal values, and undo history stay synced live (~400 ms). Pass preview:true for a clean Pure Preview window with live signal coloring and sliders/toggles. Returns the URL; tell the user to open it.",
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
            "name": "get_annotations",
            "description": "Annotations on the circuit: review notes the user left in the editor (Annotate tool) and your own. Each has id, kind, grid point, element under the click, text, visible / active. Unresolved only unless include_resolved.",
            "inputSchema": { "type": "object", "properties": {
                "include_resolved": { "type": "boolean" }
            } }
        }),
        json!({
            "name": "resolve_annotation",
            "description": "Mark an annotation (e.g. a user review note) as handled, with an optional short reply shown to the user in the editor.",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "integer" }, "reply": { "type": "string" }
            }, "required": ["id"] }
        }),
        json!({
            "name": "add_annotation",
            "description": "Pin an annotation to the circuit (saved with it, part of undo history, exported as overlay data in the gizmo keyframes). Kind `note` (default): an active note shows a pulsing marker and its text bubble, an inactive one a small \"?!\" marker. Text may use inline $...$ TeX. Keyframe keys: `ann(<id>)` (0 hidden, 1 shown) and, for notes, `ann(<id>):active` (0 closed, 1 open), so set_values or gizmo stepper steps can make annotations appear and open them as an explanation proceeds. Place it at a grid point (gx, gy) or on a component / net (`target`: component id, or net key such as F or FULL/HALF/Fb). Remove with clear_annotations or resolve_annotation. Pass `id` to move an existing annotation, change its text or default `visible` / `active` state.",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "integer", "description": "Existing annotation to move / edit instead of adding one." },
                "kind": { "type": "string", "enum": ["note", "label"], "description": "Overlay kind (default note). A label is plain TeX/text at the point." },
                "visible": { "type": "boolean", "description": "Default visibility (default true). Signal `ann(<id>)` = 0/1 overrides it, so an annotation can appear only in some steps." },
                "active": { "type": "boolean", "description": "Default open state: bubble + pulsing marker (new annotations default to true), else a small \"?!\" marker. Signal `ann(<id>):active` = 0/1 overrides it." },
                "text": { "type": "string" },
                "target": { "type": "string", "description": "Component id or net key to attach to (sets the position when gx/gy are omitted)." },
                "gx": { "type": "integer" }, "gy": { "type": "integer" }
            } }
        }),
        json!({
            "name": "clear_annotations",
            "description": "Delete annotations: one by `id`, or by author \"claude\" (default: your annotations), \"user\", or \"all\".",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "integer" },
                "author": { "type": "string", "enum": ["claude", "user", "all"] }
            } }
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
            "name": "export_gizmo",
            "description": "Write <slug>.schematic.json and a gizmo view folder: view.svg (the clean drawing) + keyframes.json (SPICE-keyed), ready to drop into a gizmo instance as views/<slot>/.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dir": { "type": "string", "description": "View folder to write (absolute, ~/…, or relative to the workspace), e.g. a gizmo project's instances/<slug>/views/<slot>; the schematic goes there too. Default: circuits/<slug>.schematic.json and assets/<slug>/." },
                    "export_assets": { "type": "boolean", "description": "Also write view.svg and keyframes.json (default true)." },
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
