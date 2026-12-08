use serde::Serialize;
use serde_json::{Map, Value as JsonValue};

use crate::ir::{Component, ComponentKind, ProbeKind, Schematic};

use super::{component_center_grid, transform_px};

// ---------------------------------------------------------------------------
// Generalized Per-Component Visual States & Built-In Keyframes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct ComponentStateInfo {
    pub state_id: String,
    pub label: String,
    pub description: String,
    pub default_show_label: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ComponentProbeOption {
    pub label: String,
    pub description: String,
    pub kind: ProbeKind,
    pub disabled: bool,
}

/// Output pin name for components whose primary voltage probe targets their output node.
pub fn component_output_pin(kind: ComponentKind) -> Option<&'static str> {
    match kind {
        k if k.is_vsource_like() => Some("p"),
        ComponentKind::Port | ComponentKind::Vdd | ComponentKind::Gnd => Some("p"),
        ComponentKind::OpAmp
        | ComponentKind::Comparator
        | ComponentKind::Not
        | ComponentKind::Buffer
        | ComponentKind::Schmitt => Some("out"),
        ComponentKind::DiffOpAmp => Some("out_p"),
        ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => Some("y"),
        _ => None,
    }
}

/// World-space bridge segment running straight through a current source body from its
/// negative (`n`) side to its positive (`p`) side (following the internal arrow direction).
pub fn isource_through_segment_world(
    c: &Component,
    ox: f32,
    oy: f32,
    cell_px: f32,
) -> Option<((f32, f32), (f32, f32))> {
    if !c.kind.is_isource_like() {
        return None;
    }
    let center = component_center_grid(c);
    let cx = ox + center.x as f32 * cell_px;
    let cy = oy + center.y as f32 * cell_px;
    let tikz = 0.351_459_8 * (cell_px / 7.5);
    let r = if c.kind == ComponentKind::DepISource {
        10.45636 * tikz
    } else {
        8.96272 * tikz
    };
    let (nx, ny) = transform_px(0.0, r, c.rot, c.flip);
    let (px, py) = transform_px(0.0, -r, c.rot, c.flip);
    Some(((cx + nx, cy + ny), (cx + px, cy + py)))
}

/// Declarative list of probe actions offered when inspecting component `c`:
/// - MOSFET: Gate Voltage (net on `g`), Current Across (`d`), Open/Closed Switch overlay
/// - Voltage source: Output Voltage (net on `p`)
/// - Current source: Current Through (dashed wire through source & its `n`/`p` nets)
/// - Capacitor: Voltage Across (`V_C` plate highlight + movable voltage readout)
/// - Comparator & Digital Logic Gates: discrete `0`/`1` Logic Output overlay + Output Voltage
/// - Resistor: Current Through (`p`)
/// - Port / Supplies: Node Voltage
pub fn available_component_probes(schem: &Schematic, c: &Component) -> Vec<ComponentProbeOption> {
    let mut opts = Vec::new();
    match c.kind {
        ComponentKind::Nmos | ComponentKind::Pmos | ComponentKind::Nmos4 | ComponentKind::Pmos4 => {
            let gate_net = schem.net_for_pin(&c.id, "g");
            opts.push(ComponentProbeOption {
                label: "+ Gate Voltage".into(),
                description: "Probe voltage of the gate net".into(),
                kind: ProbeKind::Voltage {
                    net_id: gate_net.map(|n| n.id.clone()).unwrap_or_default(),
                },
                disabled: gate_net.is_none(),
            });
            opts.push(ComponentProbeOption {
                label: "+ Current Across".into(),
                description: "Probe drain-source current flow".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "d".into(),
                },
                disabled: schem.net_for_pin(&c.id, "d").is_none(),
            });
        }
        ComponentKind::Npn | ComponentKind::Pnp => {
            let base_net = schem.net_for_pin(&c.id, "b");
            opts.push(ComponentProbeOption {
                label: "+ Base Voltage".into(),
                description: "Probe voltage of the base net".into(),
                kind: ProbeKind::Voltage {
                    net_id: base_net.map(|n| n.id.clone()).unwrap_or_default(),
                },
                disabled: base_net.is_none(),
            });
            opts.push(ComponentProbeOption {
                label: "+ Collector Current".into(),
                description: "Probe collector-emitter current flow".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "c".into(),
                },
                disabled: schem.net_for_pin(&c.id, "c").is_none(),
            });
        }
        k if k.is_vsource_like() => {
            let out_net = schem.net_for_pin(&c.id, "p");
            opts.push(ComponentProbeOption {
                label: "+ Output Voltage".into(),
                description: "Probe voltage of the node on the output (+) pin".into(),
                kind: ProbeKind::Voltage {
                    net_id: out_net.map(|n| n.id.clone()).unwrap_or_default(),
                },
                disabled: out_net.is_none(),
            });
        }
        k if k.is_isource_like() => {
            let has_conn =
                schem.net_for_pin(&c.id, "p").is_some() || schem.net_for_pin(&c.id, "n").is_some();
            opts.push(ComponentProbeOption {
                label: "+ Current Through".into(),
                description: "Probe current flowing through the current source and its wires"
                    .into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "thru".into(),
                },
                disabled: !has_conn,
            });
        }
        ComponentKind::Resistor | ComponentKind::Inductor | ComponentKind::Switch => {
            opts.push(ComponentProbeOption {
                label: "+ Current Through".into(),
                description: "Probe current through this element".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "p".into(),
                },
                disabled: schem.net_for_pin(&c.id, "p").is_none(),
            });
        }
        k if k.is_diode_like() => {
            opts.push(ComponentProbeOption {
                label: "+ Forward Current".into(),
                description: "Probe anode-to-cathode current flow".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "a".into(),
                },
                disabled: schem.net_for_pin(&c.id, "a").is_none(),
            });
        }
        ComponentKind::TransmissionGate => {
            opts.push(ComponentProbeOption {
                label: "+ Pass Current".into(),
                description: "Probe current passing from a to b".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "a".into(),
                },
                disabled: schem.net_for_pin(&c.id, "a").is_none(),
            });
        }
        ComponentKind::OpAmp | ComponentKind::DiffOpAmp => {
            if let Some(out_pin) = component_output_pin(c.kind) {
                let out_net = schem.net_for_pin(&c.id, out_pin);
                opts.push(ComponentProbeOption {
                    label: "+ Output Voltage".into(),
                    description: "Probe voltage of the output node".into(),
                    kind: ProbeKind::Voltage {
                        net_id: out_net.map(|n| n.id.clone()).unwrap_or_default(),
                    },
                    disabled: out_net.is_none(),
                });
            }
        }
        ComponentKind::Capacitor => {}
        ComponentKind::Port => {
            let p_net = schem.net_for_pin(&c.id, "p");
            opts.push(ComponentProbeOption {
                label: "+ Pin Current".into(),
                description: "Probe current flowing through this port pin".into(),
                kind: ProbeKind::Current {
                    comp_id: c.id.clone(),
                    pin: "p".into(),
                },
                disabled: p_net.is_none(),
            });
            opts.push(ComponentProbeOption {
                label: "+ Node Voltage".into(),
                description: "Probe voltage of this node".into(),
                kind: ProbeKind::Voltage {
                    net_id: p_net.map(|n| n.id.clone()).unwrap_or_default(),
                },
                disabled: p_net.is_none(),
            });
        }
        ComponentKind::Module => {
            if let Some(out_bp) = c
                .block_pins
                .iter()
                .find(|bp| bp.side == crate::ir::PortSide::Right)
                .or_else(|| c.block_pins.last())
            {
                let out_net = schem.net_for_pin(&c.id, &out_bp.name);
                opts.push(ComponentProbeOption {
                    label: "+ Output Voltage".into(),
                    description: format!("Probe voltage of output pin `{}`", out_bp.name),
                    kind: ProbeKind::Voltage {
                        net_id: out_net.map(|n| n.id.clone()).unwrap_or_default(),
                    },
                    disabled: out_net.is_none(),
                });
            }
        }
        ComponentKind::Vdd | ComponentKind::Gnd => {
            let p_net = schem.net_for_pin(&c.id, "p");
            opts.push(ComponentProbeOption {
                label: "+ Node Voltage".into(),
                description: "Probe voltage of this node".into(),
                kind: ProbeKind::Voltage {
                    net_id: p_net.map(|n| n.id.clone()).unwrap_or_default(),
                },
                disabled: p_net.is_none(),
            });
        }
        kind if kind.is_digital() => {
            if let Some(out_pin) = component_output_pin(kind) {
                let out_net = schem.net_for_pin(&c.id, out_pin);
                opts.push(ComponentProbeOption {
                    label: "+ Output Voltage".into(),
                    description: "Probe voltage of the output node".into(),
                    kind: ProbeKind::Voltage {
                        net_id: out_net.map(|n| n.id.clone()).unwrap_or_default(),
                    },
                    disabled: out_net.is_none(),
                });
            }
        }
        _ => {}
    }

    // Append every built-in component-owned visual state (switch, capacitor voltage across, digital 0/1)
    for st in available_component_states(c.kind) {
        opts.push(ComponentProbeOption {
            label: format!("+ {}", st.label),
            description: st.description,
            kind: ProbeKind::ComponentState {
                comp_id: c.id.clone(),
                state_id: st.state_id,
            },
            disabled: false,
        });
    }
    opts
}

/// List all built-in visual probe states supported by a given `ComponentKind`.
/// Each component comes with its own reusable SVG state overlay + `gizmo-core` keyframes,
/// and circuit probes select which subset to export into the circuit's SVG & `keyframes.json`.
pub fn available_component_states(kind: ComponentKind) -> Vec<ComponentStateInfo> {
    match kind {
        ComponentKind::Nmos
        | ComponentKind::Pmos
        | ComponentKind::Nmos4
        | ComponentKind::Pmos4
        | ComponentKind::Npn
        | ComponentKind::Pnp
        | ComponentKind::Switch
        | ComponentKind::TransmissionGate => vec![ComponentStateInfo {
            state_id: "switch".into(),
            label: "Open / Closed Switch".into(),
            description: "Pivoting switch arm animated smoothly from open (0) to closed (1)".into(),
            default_show_label: false,
        }],
        ComponentKind::Capacitor => vec![ComponentStateInfo {
            state_id: "voltage".into(),
            label: "Voltage Across".into(),
            description: "Probes normalized signed voltage across capacitor plates (-1 to +1)"
                .into(),
            default_show_label: true,
        }],
        k if k.is_digital() => vec![ComponentStateInfo {
            state_id: "logic".into(),
            label: "Logic Output (0 / 1)".into(),
            description: "Discrete binary 0/1 state overlay on top of the gate or comparator"
                .into(),
            default_show_label: false,
        }],
        _ => Vec::new(),
    }
}

/// Render the SVG overlay elements for a component's built-in state probe (positioned on top of the component).
pub fn render_component_state_overlay_svg(
    probe_id: &str,
    c: &Component,
    state_id: &str,
    cx: f32,
    cy: f32,
    cell_px: f32,
) -> Option<String> {
    let rot_deg = (c.rot % 4) as i32 * 90;
    let flip_x = if c.flip { -1 } else { 1 };

    match (c.kind, state_id) {
        (
            ComponentKind::Nmos
            | ComponentKind::Pmos
            | ComponentKind::Nmos4
            | ComponentKind::Pmos4
            | ComponentKind::Npn
            | ComponentKind::Pnp
            | ComponentKind::Switch
            | ComponentKind::TransmissionGate,
            "switch",
        ) => {
            let y_top = -cell_px * 0.44;
            let y_bot = cell_px * 0.44;
            Some(format!(
                r##"<g id="probe-{pid}-state" class="probe-item probe-state" data-probe="{pid}" data-probe-comp="{cid}" transform="translate({cx:.2},{cy:.2}) rotate({rot_deg}) scale({flip_x},1)" pointer-events="none">
      <rect x="-14" y="-17" width="20" height="34" rx="5" fill="rgba(255,255,255,0.88)" stroke="rgba(148,163,184,0.45)" stroke-width="0.9"/>
      <line id="probe-{pid}-arm" x1="0" y1="{y_bot:.2}" x2="0" y2="{y_top:.2}" stroke="#d97706" stroke-width="2.3" stroke-linecap="round" transform="rotate(-32.00,0.00,{y_bot:.2})"/>
      <circle id="probe-{pid}-top-dot" cx="0" cy="{y_top:.2}" r="2.5" fill="#ffffff" stroke="#d97706" stroke-width="1.5"/>
      <circle id="probe-{pid}-bot-dot" cx="0" cy="{y_bot:.2}" r="2.5" fill="#ffffff" stroke="#d97706" stroke-width="1.5"/>
    </g>"##,
                pid = probe_id,
                cid = c.id,
            ))
        }
        (ComponentKind::Capacitor, "voltage" | "charge") => {
            let plate_y = cell_px * 0.16;
            Some(format!(
                r##"<g id="probe-{pid}-state" class="probe-item probe-state" data-probe="{pid}" data-probe-comp="{cid}" transform="translate({cx:.2},{cy:.2}) rotate({rot_deg}) scale({flip_x},1)" pointer-events="none">
      <rect id="probe-{pid}-gap" x="-11" y="{:.2}" width="22" height="{:.2}" rx="1.5" fill="#f97316" opacity="0.18"/>
      <rect id="probe-{pid}-plate-p" x="-12" y="{:.2}" width="24" height="4.2" rx="1.5" fill="#ea580c" opacity="0.85"/>
      <rect id="probe-{pid}-plate-n" x="-12" y="{:.2}" width="24" height="4.2" rx="1.5" fill="#2563eb" opacity="0.85"/>
    </g>"##,
                -plate_y,
                plate_y * 2.0,
                -plate_y - 4.2,
                plate_y,
                pid = probe_id,
                cid = c.id,
            ))
        }
        (k, "logic") if k.is_digital() => {
            // Upright discrete 0/1 badge centered on the comparator or digital gate body
            Some(format!(
                r##"<g id="probe-{pid}-state" class="probe-item probe-state probe-logic" data-probe="{pid}" data-probe-comp="{cid}" transform="translate({cx:.2},{cy:.2})" pointer-events="none">
      <rect id="probe-{pid}-bg" x="-11" y="-11" width="22" height="22" rx="6" fill="#e2e8f0" stroke="#475569" stroke-width="1.4"/>
      <text id="probe-{pid}-lo" x="0" y="0.5" text-anchor="middle" dominant-baseline="central" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="13" font-weight="700" fill="#1e293b" opacity="1">0</text>
      <text id="probe-{pid}-hi" x="0" y="0.5" text-anchor="middle" dominant-baseline="central" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="13" font-weight="700" fill="#ffffff" opacity="0">1</text>
    </g>"##,
                pid = probe_id,
                cid = c.id,
            ))
        }
        _ => None,
    }
}

/// `(key_name, base_entries, stops_array, format_entries)` emitted for a component state probe.
pub type StateKeyframes = (
    String,
    Map<String, JsonValue>,
    Vec<JsonValue>,
    Map<String, JsonValue>,
);

/// Emit the built-in `gizmo-core` keyframes `(key_name, base_entries, stops_array, format_entries)`
/// for a component-owned state probe (all coordinates dimensionless; runtime gizmo sets physical units).
pub fn component_state_keyframes(
    probe_id: &str,
    c: &Component,
    state_id: &str,
    cell_px: f32,
    show_label: bool,
) -> Option<StateKeyframes> {
    let format_map = Map::new();
    match (c.kind, state_id) {
        (
            ComponentKind::Nmos
            | ComponentKind::Pmos
            | ComponentKind::Nmos4
            | ComponentKind::Pmos4
            | ComponentKind::Npn
            | ComponentKind::Pnp
            | ComponentKind::Switch
            | ComponentKind::TransmissionGate,
            "switch",
        ) => {
            let y_bot = cell_px * 0.44;
            let arm_tf = format!("probe-{probe_id}-arm.transform");
            let arm_st = format!("probe-{probe_id}-arm.stroke");
            let top_st = format!("probe-{probe_id}-top-dot.stroke");
            let top_fl = format!("probe-{probe_id}-top-dot.fill");
            let bot_st = format!("probe-{probe_id}-bot-dot.stroke");
            let bot_fl = format!("probe-{probe_id}-bot-dot.fill");

            let open_tf = serde_json::json!({
                "tx": 0.0, "ty": 0.0, "rot": -32.0, "sx": 1.0, "sy": 1.0, "px": 0.0, "py": y_bot
            });
            let closed_tf = serde_json::json!({
                "tx": 0.0, "ty": 0.0, "rot": 0.0, "sx": 1.0, "sy": 1.0, "px": 0.0, "py": y_bot
            });
            let amber = serde_json::json!([0.851, 0.467, 0.024, 1.0]);
            let green = serde_json::json!([0.086, 0.639, 0.290, 1.0]);
            let white = serde_json::json!([1.0, 1.0, 1.0, 1.0]);

            let mut base = Map::new();
            base.insert(arm_tf.clone(), open_tf.clone());
            base.insert(arm_st.clone(), amber.clone());
            base.insert(top_st.clone(), amber.clone());
            base.insert(top_fl.clone(), white.clone());
            base.insert(bot_st.clone(), amber.clone());
            base.insert(bot_fl.clone(), white.clone());

            let stops = vec![
                serde_json::json!({
                    "name": "open",
                    "coord": 0.0,
                    "values": {
                        &arm_tf: open_tf,
                        &arm_st: amber,
                        &top_st: amber,
                        &top_fl: white,
                        &bot_st: amber,
                        &bot_fl: white,
                    }
                }),
                serde_json::json!({
                    "name": "closed",
                    "coord": 1.0,
                    "values": {
                        &arm_tf: closed_tf,
                        &arm_st: green,
                        &top_st: green,
                        &top_fl: green,
                        &bot_st: green,
                        &bot_fl: green,
                    }
                }),
            ];
            Some((format!("state({}:switch)", c.id), base, stops, format_map))
        }
        (ComponentKind::Capacitor, "voltage" | "charge") => {
            let pp_o = format!("probe-{probe_id}-plate-p.opacity");
            let pp_f = format!("probe-{probe_id}-plate-p.fill");
            let pn_o = format!("probe-{probe_id}-plate-n.opacity");
            let pn_f = format!("probe-{probe_id}-plate-n.fill");
            let gap_o = format!("probe-{probe_id}-gap.opacity");
            let warm = serde_json::json!([0.918, 0.345, 0.047, 1.0]);
            let cool = serde_json::json!([0.145, 0.388, 0.922, 1.0]);
            let neutral = serde_json::json!([0.580, 0.639, 0.722, 1.0]);

            let mut base = Map::new();
            base.insert(pp_o.clone(), serde_json::json!(0.0));
            base.insert(pp_f.clone(), neutral.clone());
            base.insert(pn_o.clone(), serde_json::json!(0.0));
            base.insert(pn_f.clone(), neutral.clone());
            base.insert(gap_o.clone(), serde_json::json!(0.0));

            let mut neg_vals = Map::new();
            neg_vals.insert(pp_o.clone(), serde_json::json!(0.9));
            neg_vals.insert(pp_f.clone(), cool.clone());
            neg_vals.insert(pn_o.clone(), serde_json::json!(0.9));
            neg_vals.insert(pn_f.clone(), warm.clone());
            neg_vals.insert(gap_o.clone(), serde_json::json!(0.22));

            let mut zero_vals = Map::new();
            zero_vals.insert(pp_o.clone(), serde_json::json!(0.0));
            zero_vals.insert(pp_f.clone(), neutral.clone());
            zero_vals.insert(pn_o.clone(), serde_json::json!(0.0));
            zero_vals.insert(pn_f.clone(), neutral);
            zero_vals.insert(gap_o.clone(), serde_json::json!(0.0));

            let mut pos_vals = Map::new();
            pos_vals.insert(pp_o, serde_json::json!(0.9));
            pos_vals.insert(pp_f, warm);
            pos_vals.insert(pn_o, serde_json::json!(0.9));
            pos_vals.insert(pn_f, cool);
            pos_vals.insert(gap_o, serde_json::json!(0.22));

            if show_label {
                let val_t = format!("probe-{probe_id}-val.text");
                base.insert(val_t.clone(), serde_json::json!(0.0));
                neg_vals.insert(val_t.clone(), serde_json::json!(-1.0));
                zero_vals.insert(val_t.clone(), serde_json::json!(0.0));
                pos_vals.insert(val_t, serde_json::json!(1.0));
            }

            let stops = vec![
                serde_json::json!({ "name": "neg",  "coord": -1.0, "values": JsonValue::Object(neg_vals) }),
                serde_json::json!({ "name": "zero", "coord": 0.0,  "values": JsonValue::Object(zero_vals) }),
                serde_json::json!({ "name": "pos",  "coord": 1.0,  "values": JsonValue::Object(pos_vals) }),
            ];
            Some((format!("v({})", c.id), base, stops, format_map))
        }
        (k, "logic") if k.is_digital() => {
            let bg_f = format!("probe-{probe_id}-bg.fill");
            let bg_s = format!("probe-{probe_id}-bg.stroke");
            let lo_o = format!("probe-{probe_id}-lo.opacity");
            let hi_o = format!("probe-{probe_id}-hi.opacity");

            let lo_fill = serde_json::json!([0.886, 0.910, 0.941, 1.0]);
            let lo_stroke = serde_json::json!([0.278, 0.333, 0.412, 1.0]);
            let hi_fill = serde_json::json!([0.086, 0.639, 0.290, 1.0]);
            let hi_stroke = serde_json::json!([0.055, 0.467, 0.212, 1.0]);

            let mut base = Map::new();
            base.insert(bg_f.clone(), lo_fill.clone());
            base.insert(bg_s.clone(), lo_stroke.clone());
            base.insert(lo_o.clone(), serde_json::json!(1.0));
            base.insert(hi_o.clone(), serde_json::json!(0.0));

            let stops = vec![
                serde_json::json!({
                    "name": "low",
                    "coord": 0.0,
                    "values": {
                        &bg_f: lo_fill,
                        &bg_s: lo_stroke,
                        &lo_o: 1.0,
                        &hi_o: 0.0,
                    }
                }),
                serde_json::json!({
                    "name": "high",
                    "coord": 1.0,
                    "values": {
                        &bg_f: hi_fill,
                        &bg_s: hi_stroke,
                        &lo_o: 0.0,
                        &hi_o: 1.0,
                    }
                }),
            ];
            Some((format!("logic({})", c.id), base, stops, format_map))
        }
        _ => None,
    }
}
