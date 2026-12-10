//! CircuiTikZ vector symbol loader (extracted directly from `symbols/circuitikz_common.svg`),
//! separated pin lead segments (merged into connected nets), exact half-cell pin transforms,
//! per-cell routing capacity rules, and generalized per-component state keyframes.

use std::collections::BTreeMap;

use crate::ir::{Component, ComponentKind, GridPoint};

mod probes;
mod render;

pub use probes::*;
pub use render::*;

pub fn circuitikz_symbol_id(kind: ComponentKind) -> &'static str {
    match kind {
        ComponentKind::Nmos => "nmos_arrow",
        ComponentKind::Pmos => "pmos_arrow",
        ComponentKind::Nmos4 => "nmos_with_bulk",
        ComponentKind::Pmos4 => "pmos_with_bulk",
        ComponentKind::Npn => "npn",
        ComponentKind::Pnp => "pnp",
        ComponentKind::Resistor => "resistor",
        ComponentKind::Capacitor => "capacitor",
        ComponentKind::Inductor => "inductor_loops",
        ComponentKind::Diode => "diode",
        ComponentKind::Zener => "zener_diode",
        ComponentKind::Schottky => "schottky_diode",
        ComponentKind::Led => "led",
        ComponentKind::VSource => "voltage_source",
        ComponentKind::SinVSource => "sinusoidal_voltage_source",
        ComponentKind::PulseVSource => "square_wave_voltage_source",
        ComponentKind::Battery => "battery",
        ComponentKind::ISource => "current_source",
        ComponentKind::DepVSource => "dependent_voltage_source",
        ComponentKind::DepISource => "dependent_current_source",
        ComponentKind::Switch => "switch",
        ComponentKind::TransmissionGate => "transmission_gate",
        ComponentKind::OpAmp | ComponentKind::Comparator => "op_amp",
        ComponentKind::DiffOpAmp => "fully_differential_op_amp",
        ComponentKind::Not => "not_gate",
        ComponentKind::Buffer => "buffer_gate",
        ComponentKind::Schmitt => "schmitt_trigger",
        ComponentKind::And => "and_gate",
        ComponentKind::Nand => "nand_gate",
        ComponentKind::Or => "or_gate",
        ComponentKind::Nor => "nor_gate",
        ComponentKind::Xor => "xor_gate",
        ComponentKind::Vdd => "supply_bar_vdd",
        ComponentKind::Gnd => "ground",
        ComponentKind::Port => "open_terminal",
        ComponentKind::Module => "",
    }
}

/// Local pin offset relative to the component's center (in half-cell units) before `rot`/`flip`.
pub fn local_pin_offsets(kind: ComponentKind) -> Vec<(&'static str, (i32, i32))> {
    match kind {
        ComponentKind::Nmos => vec![("g", (-1, 0)), ("d", (0, -1)), ("s", (0, 1))],
        ComponentKind::Pmos => vec![("g", (-1, 0)), ("s", (0, -1)), ("d", (0, 1))],
        ComponentKind::Nmos4 => vec![("g", (-1, 0)), ("d", (0, -1)), ("s", (0, 1)), ("b", (1, 0))],
        ComponentKind::Pmos4 => vec![("g", (-1, 0)), ("s", (0, -1)), ("d", (0, 1)), ("b", (1, 0))],
        ComponentKind::Npn => vec![("b", (-1, 0)), ("c", (0, -1)), ("e", (0, 1))],
        ComponentKind::Pnp => vec![("b", (-1, 0)), ("e", (0, -1)), ("c", (0, 1))],
        ComponentKind::Resistor
        | ComponentKind::Capacitor
        | ComponentKind::Inductor
        | ComponentKind::VSource
        | ComponentKind::SinVSource
        | ComponentKind::PulseVSource
        | ComponentKind::Battery
        | ComponentKind::ISource
        | ComponentKind::DepVSource
        | ComponentKind::DepISource
        | ComponentKind::Switch => vec![("p", (0, -1)), ("n", (0, 1))],
        ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led => vec![("a", (0, -1)), ("k", (0, 1))],
        ComponentKind::TransmissionGate => {
            vec![
                ("a", (-1, 0)),
                ("b", (1, 0)),
                ("enb", (0, -1)),
                ("en", (0, 1)),
            ]
        }
        ComponentKind::OpAmp | ComponentKind::Comparator => {
            vec![("in_n", (-1, -1)), ("in_p", (-1, 1)), ("out", (1, 0))]
        }
        ComponentKind::DiffOpAmp => vec![
            ("in_n", (-1, -1)),
            ("in_p", (-1, 1)),
            ("out_p", (1, -1)),
            ("out_n", (1, 1)),
        ],
        ComponentKind::Not | ComponentKind::Buffer | ComponentKind::Schmitt => {
            vec![("in", (-1, 0)), ("out", (1, 0))]
        }
        ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => vec![("a", (-1, -1)), ("b", (-1, 1)), ("y", (1, 0))],
        ComponentKind::Vdd | ComponentKind::Gnd | ComponentKind::Port => vec![("p", (0, 0))],
        ComponentKind::Module => vec![("in", (-2, 0)), ("out", (2, 0))],
    }
}

fn transform_offset(dx: i32, dy: i32, rot: u8, flip: bool) -> (i32, i32) {
    let mut x = if flip { -dx } else { dx };
    let mut y = dy;
    for _ in 0..(rot % 4) {
        let nx = -y;
        let ny = x;
        x = nx;
        y = ny;
    }
    (x, y)
}

pub(super) fn transform_px(dx: f32, dy: f32, rot: u8, flip: bool) -> (f32, f32) {
    let mut x = if flip { -dx } else { dx };
    let mut y = dy;
    for _ in 0..(rot % 4) {
        let nx = -y;
        let ny = x;
        x = nx;
        y = ny;
    }
    (x, y)
}

/// A pin's complete internal lead polyline ordered from its **inner body endpoint**
/// (`points[0]`) through any corner(s) to its **outer grid connection vertex** (`points.last()`).
#[derive(Clone, Debug)]
pub struct PinLead {
    pub pin: String,
    pub points: Vec<(f32, f32)>,
}

/// Exact pin lead polylines in local pixel space (relative to component center `(0, 0)`),
/// running from the symbol body (e.g. MOSFET channel bar) out to the outer grid pin vertex.
/// Connected leads are merged straight into their attached Net; unconnected leads render on the symbol.
pub fn local_pin_leads(kind: ComponentKind, cell_px: f32) -> Vec<PinLead> {
    let scale = cell_px / 7.5;
    let tikz = 0.351_459_8 * scale; // TikZ pt -> SVG px at uniform scale
    match kind {
        ComponentKind::Nmos | ComponentKind::Nmos4 => {
            let g_in = -12.96579 * tikz;
            let ch_x = -10.45636 * tikz;
            let ds_in = 5.75114 * tikz;
            let mut v = vec![
                PinLead {
                    pin: "g".into(),
                    points: vec![(g_in, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "d".into(),
                    points: vec![(ch_x, -ds_in), (0.0, -ds_in), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "s".into(),
                    points: vec![(ch_x, ds_in), (0.0, ds_in), (0.0, cell_px)],
                },
            ];
            if kind == ComponentKind::Nmos4 {
                v.push(PinLead {
                    pin: "b".into(),
                    points: vec![(ch_x, 0.0), (cell_px, 0.0)],
                });
            }
            v
        }
        ComponentKind::Pmos | ComponentKind::Pmos4 => {
            let g_in = -12.96579 * tikz;
            let ch_x = -10.45636 * tikz;
            let ds_in = 5.75114 * tikz;
            let mut v = vec![
                PinLead {
                    pin: "g".into(),
                    points: vec![(g_in, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "s".into(),
                    points: vec![(ch_x, -ds_in), (0.0, -ds_in), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "d".into(),
                    points: vec![(ch_x, ds_in), (0.0, ds_in), (0.0, cell_px)],
                },
            ];
            if kind == ComponentKind::Pmos4 {
                v.push(PinLead {
                    pin: "b".into(),
                    points: vec![(ch_x, 0.0), (cell_px, 0.0)],
                });
            }
            v
        }
        ComponentKind::Npn => {
            let b_in = -8.96272 * tikz;
            let ce_in = 6.57253 * tikz;
            vec![
                PinLead {
                    pin: "b".into(),
                    points: vec![(b_in, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "c".into(),
                    points: vec![(0.0, -ce_in), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "e".into(),
                    points: vec![(0.0, ce_in), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Pnp => {
            let b_in = -8.96272 * tikz;
            let ce_in = 6.57253 * tikz;
            vec![
                PinLead {
                    pin: "b".into(),
                    points: vec![(b_in, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "e".into(),
                    points: vec![(0.0, -ce_in), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "c".into(),
                    points: vec![(0.0, ce_in), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::VSource
        | ComponentKind::SinVSource
        | ComponentKind::PulseVSource
        | ComponentKind::ISource => {
            let r = 8.96272 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -r), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, r), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Battery => {
            let half = 4.48135 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::DepVSource | ComponentKind::DepISource => {
            let half = 10.45636 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Resistor | ComponentKind::Inductor => {
            let half = 11.95022 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Capacitor => {
            let half = 2.98749 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led => {
            let half = 5.97499 * tikz;
            vec![
                PinLead {
                    pin: "a".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "k".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::Switch => {
            let half = 5.22828 * tikz;
            vec![
                PinLead {
                    pin: "p".into(),
                    points: vec![(0.0, -half), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "n".into(),
                    points: vec![(0.0, half), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::TransmissionGate => {
            let t = 0.351_459_8 * (cell_px / 9.0);
            let x_side = 14.48857 * t;
            let y_top = -3.96544 * t;
            vec![
                PinLead {
                    pin: "a".into(),
                    points: vec![(-x_side, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "b".into(),
                    points: vec![(x_side, 0.0), (cell_px, 0.0)],
                },
                PinLead {
                    pin: "enb".into(),
                    points: vec![(0.0, y_top), (0.0, -cell_px)],
                },
                PinLead {
                    pin: "en".into(),
                    points: vec![(0.0, 0.0), (0.0, cell_px)],
                },
            ]
        }
        ComponentKind::OpAmp | ComponentKind::Comparator => {
            let t = 0.351_459_8 * (cell_px / 9.2);
            let x_in = -16.92924 * t;
            let x_out = 16.92928 * t;
            let y_in = 9.95839 * t;
            vec![
                PinLead {
                    pin: "in_n".into(),
                    points: vec![(x_in, -y_in), (-cell_px, -y_in), (-cell_px, -cell_px)],
                },
                PinLead {
                    pin: "in_p".into(),
                    points: vec![(x_in, y_in), (-cell_px, y_in), (-cell_px, cell_px)],
                },
                PinLead {
                    pin: "out".into(),
                    points: vec![(x_out, 0.0), (cell_px, 0.0)],
                },
            ]
        }
        ComponentKind::DiffOpAmp => {
            let t = 0.351_459_8 * (cell_px / 9.5);
            let x_in = -18.1387 * t;
            let x_out = 18.13872 * t;
            let y_top = -9.95856 * t;
            let y_bot = 11.3811 * t;
            vec![
                PinLead {
                    pin: "in_n".into(),
                    points: vec![(x_in, y_top), (-cell_px, y_top), (-cell_px, -cell_px)],
                },
                PinLead {
                    pin: "in_p".into(),
                    points: vec![(x_in, y_bot), (-cell_px, y_bot), (-cell_px, cell_px)],
                },
                PinLead {
                    pin: "out_p".into(),
                    points: vec![(x_out, y_top), (cell_px, y_top), (cell_px, -cell_px)],
                },
                PinLead {
                    pin: "out_n".into(),
                    points: vec![(x_out, y_bot), (cell_px, y_bot), (cell_px, cell_px)],
                },
            ]
        }
        ComponentKind::Not | ComponentKind::Buffer | ComponentKind::Schmitt => {
            let edge = 10.45636 * tikz;
            vec![
                PinLead {
                    pin: "in".into(),
                    points: vec![(-edge, 0.0), (-cell_px, 0.0)],
                },
                PinLead {
                    pin: "out".into(),
                    points: vec![(edge, 0.0), (cell_px, 0.0)],
                },
            ]
        }
        ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => {
            let shift = 12.5193;
            let in_pt = match kind {
                ComponentKind::Or | ComponentKind::Nor => -19.61551 + shift,
                ComponentKind::Xor => -22.16061 + shift,
                _ => -23.4736 + shift,
            };
            let out_pt = -1.565 + shift;
            let x_in = in_pt * tikz;
            let x_out = out_pt * tikz;
            let y_in = 5.69055 * tikz;
            vec![
                PinLead {
                    pin: "a".into(),
                    points: vec![(x_in, -y_in), (-cell_px, -y_in), (-cell_px, -cell_px)],
                },
                PinLead {
                    pin: "b".into(),
                    points: vec![(x_in, y_in), (-cell_px, y_in), (-cell_px, cell_px)],
                },
                PinLead {
                    pin: "y".into(),
                    points: vec![(x_out, 0.0), (cell_px, 0.0)],
                },
            ]
        }
        ComponentKind::Vdd => {
            let bar_y = -7.11317 * tikz;
            vec![PinLead {
                pin: "p".into(),
                points: vec![(0.0, bar_y), (0.0, 0.0)],
            }]
        }
        ComponentKind::Gnd => {
            let bar_y = 7.11317 * tikz;
            vec![PinLead {
                pin: "p".into(),
                points: vec![(0.0, bar_y), (0.0, 0.0)],
            }]
        }
        ComponentKind::Port | ComponentKind::Module => Vec::new(),
    }
}

pub(super) fn block_unrotated_dims(c: &Component) -> (i32, i32) {
    let mut n_l = 0i32;
    let mut n_r = 0i32;
    let mut n_t = 0i32;
    let mut n_b = 0i32;
    for p in &c.block_pins {
        match p.side {
            crate::ir::PortSide::Left | crate::ir::PortSide::Free => n_l += 1,
            crate::ir::PortSide::Right => n_r += 1,
            crate::ir::PortSide::Top => n_t += 1,
            crate::ir::PortSide::Bottom => n_b += 1,
        }
    }
    let bw = (n_t.max(n_b).max(1) * 2).max(4);
    let bh = (n_l.max(n_r).max(1) * 2).max(2);
    (bw, bh)
}

/// Component-aware local pin offsets relative to the component's center (in half-cell units)
/// before `rot`/`flip`. Handles both fixed CircuiTikZ symbols and dynamic [`ComponentKind::Module`].
pub fn component_local_pin_offsets(c: &Component) -> Vec<(String, (i32, i32))> {
    if c.kind != ComponentKind::Module {
        return local_pin_offsets(c.kind)
            .into_iter()
            .map(|(n, pt)| (n.to_string(), pt))
            .collect();
    }
    if c.block_pins.is_empty() {
        return vec![("in".into(), (-2, 0)), ("out".into(), (2, 0))];
    }
    let (bw, bh) = block_unrotated_dims(c);
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for p in &c.block_pins {
        match p.side {
            crate::ir::PortSide::Left | crate::ir::PortSide::Free => left.push(p.name.clone()),
            crate::ir::PortSide::Right => right.push(p.name.clone()),
            crate::ir::PortSide::Top => top.push(p.name.clone()),
            crate::ir::PortSide::Bottom => bottom.push(p.name.clone()),
        }
    }
    let mut out = Vec::with_capacity(c.block_pins.len());
    let nl = left.len() as i32;
    for (i, name) in left.into_iter().enumerate() {
        let dy = -(nl - 1) + 2 * (i as i32);
        out.push((name, (-bw / 2, dy)));
    }
    let nr = right.len() as i32;
    for (i, name) in right.into_iter().enumerate() {
        let dy = -(nr - 1) + 2 * (i as i32);
        out.push((name, (bw / 2, dy)));
    }
    let nt = top.len() as i32;
    for (i, name) in top.into_iter().enumerate() {
        let dx = -(nt - 1) + 2 * (i as i32);
        out.push((name, (dx, -bh / 2)));
    }
    let nb = bottom.len() as i32;
    for (i, name) in bottom.into_iter().enumerate() {
        let dx = -(nb - 1) + 2 * (i as i32);
        out.push((name, (dx, bh / 2)));
    }
    out
}

/// Component-aware local pin leads in local pixel space (relative to component center `(0, 0)`).
pub fn component_local_pin_leads(c: &Component, cell_px: f32) -> Vec<PinLead> {
    if c.nest.expanded {
        return Vec::new();
    }
    if c.kind != ComponentKind::Module {
        return local_pin_leads(c.kind, cell_px);
    }
    let (bw, bh) = block_unrotated_dims(c);
    let box_hw = (bw as f32 / 2.0) * cell_px - 10.0;
    let box_hh = (bh as f32 / 2.0) * cell_px - 10.0;
    component_local_pin_offsets(c)
        .into_iter()
        .map(|(name, (dx, dy))| {
            let ox = dx as f32 * cell_px;
            let oy = dy as f32 * cell_px;
            let (ix, iy) = if dx.abs() * bh >= dy.abs() * bw {
                (dx.signum() as f32 * box_hw, oy)
            } else {
                (ox, dy.signum() as f32 * box_hh)
            };
            PinLead {
                pin: name,
                points: vec![(ix, iy), (ox, oy)],
            }
        })
        .collect()
}

/// Transform a component's pin lead polylines into exact world SVG pixel coordinates
/// (each ordered from inner body endpoint -> outer grid pin vertex).
pub fn pin_leads_world(c: &Component, cx: f32, cy: f32, cell_px: f32) -> Vec<PinLead> {
    component_local_pin_leads(c, cell_px)
        .into_iter()
        .map(|lead| PinLead {
            pin: lead.pin,
            points: lead
                .points
                .into_iter()
                .map(|(x, y)| {
                    let (tx, ty) = transform_px(x, y, c.rot, c.flip);
                    (cx + tx, cy + ty)
                })
                .collect(),
        })
        .collect()
}

/// World pixel coordinate of a pin's innermost body endpoint (or its grid vertex if it has no lead).
pub fn pin_body_endpoint_world(
    c: &Component,
    pin: &str,
    ox: f32,
    oy: f32,
    cell_px: f32,
) -> Option<(f32, f32)> {
    let center = component_center_grid(c);
    let cx = ox + center.x as f32 * cell_px;
    let cy = oy + center.y as f32 * cell_px;
    if let Some(lead) = pin_leads_world(c, cx, cy, cell_px)
        .into_iter()
        .find(|l| l.pin == pin)
        && let Some(&pt) = lead.points.first()
    {
        return Some(pt);
    }
    let pt = pin_grid_pos(c, pin)?;
    Some((ox + pt.x as f32 * cell_px, oy + pt.y as f32 * cell_px))
}

/// Conventional positive current direction at a pin:
/// `true` => positive current flows **out of** the component into the connecting net
/// (e.g. PMOS drain `Mp.d`, NMOS source `Mn.s`, `Vdd.p`, `VSource.p`),
/// `false` => positive current flows **into** the component from the net
/// (e.g. NMOS drain `Mn.d`, PMOS source `Mp.s`, `Gnd.p`, `Resistor.p`).
pub fn pin_positive_current_flows_out(kind: ComponentKind, pin: &str) -> bool {
    matches!(
        (kind, pin),
        (ComponentKind::Pmos | ComponentKind::Pmos4, "d")
            | (ComponentKind::Nmos | ComponentKind::Nmos4, "s")
            | (ComponentKind::Pnp, "c")
            | (ComponentKind::Npn, "e")
            | (ComponentKind::Vdd, "p")
            | (
                ComponentKind::VSource
                    | ComponentKind::SinVSource
                    | ComponentKind::PulseVSource
                    | ComponentKind::Battery
                    | ComponentKind::DepVSource
                    | ComponentKind::ISource
                    | ComponentKind::DepISource,
                "p"
            )
            | (
                ComponentKind::Resistor
                    | ComponentKind::Capacitor
                    | ComponentKind::Inductor
                    | ComponentKind::Switch,
                "n"
            )
            | (
                ComponentKind::Diode
                    | ComponentKind::Zener
                    | ComponentKind::Schottky
                    | ComponentKind::Led,
                "k"
            )
            | (ComponentKind::TransmissionGate, "b")
            | (
                ComponentKind::OpAmp
                    | ComponentKind::Comparator
                    | ComponentKind::Not
                    | ComponentKind::Buffer
                    | ComponentKind::Schmitt,
                "out"
            )
            | (ComponentKind::DiffOpAmp, "out_p" | "out_n")
            | (
                ComponentKind::And
                    | ComponentKind::Nand
                    | ComponentKind::Or
                    | ComponentKind::Nor
                    | ComponentKind::Xor,
                "y"
            )
    )
}

/// Component-aware conventional positive current direction at a pin:
/// `true` => positive current flows **out of** the component into the connecting net,
/// `false` => positive current flows **into** the component from the net.
/// For [`ComponentKind::Port`], left-side input ports source current (`true`) while
/// right-side output and free ports sink current (`false`).
pub fn pin_positive_current_flows_out_comp(c: &Component, pin: &str) -> bool {
    if c.kind == ComponentKind::Port && pin == "p" {
        return match c.port_dir {
            crate::ir::PortDir::Input => true,
            crate::ir::PortDir::Output => false,
            crate::ir::PortDir::None => matches!(c.port_side, crate::ir::PortSide::Left),
        };
    }
    if c.kind == ComponentKind::Module {
        return c
            .block_pins
            .iter()
            .find(|bp| bp.name == pin)
            .is_some_and(|bp| bp.side == crate::ir::PortSide::Right);
    }
    pin_positive_current_flows_out(c.kind, pin)
}

/// Grid vertex of the component's anchor/center.
pub fn component_center_grid(c: &Component) -> GridPoint {
    let (w, h) = c.footprint();
    GridPoint::new(c.gx + w / 2, c.gy + h / 2)
}

/// One symbol drawn alone, as the schematic draws it (a palette icon, the faint component that
/// follows the mouse while placing): its SVG group, drawn as if placed at grid `(0, 0)`, and its
/// footprint in grid units. `spec` is a component without an id: `{ "kind": "nmos" }`, plus
/// `port_side`, `rot`, … as in a schematic.
pub fn symbol_preview_svg(
    spec: &serde_json::Value,
    cell_px: f32,
) -> Result<(String, (i32, i32)), String> {
    let mut v = spec.clone();
    let obj = v.as_object_mut().ok_or("a symbol is an object")?;
    obj.insert("id".into(), "preview".into());
    obj.entry("gx").or_insert(0.into());
    obj.entry("gy").or_insert(0.into());
    let c: Component = serde_json::from_value(v).map_err(|e| format!("not a symbol: {e}"))?;
    let center = component_center_grid(&c);
    let svg = render_symbol_svg(
        &c,
        center.x as f32 * cell_px,
        center.y as f32 * cell_px,
        cell_px,
        &std::collections::BTreeSet::new(),
        false,
    );
    Ok((svg, c.footprint()))
}

/// Exact integer half-cell grid vertex for a component's named pin.
pub fn pin_grid_pos(c: &Component, pin: &str) -> Option<GridPoint> {
    if c.nest.expanded {
        return c.nest.pin_at.get(pin).copied();
    }
    let center = component_center_grid(c);
    let (_, (dx, dy)) = component_local_pin_offsets(c)
        .into_iter()
        .find(|(name, _)| name == pin)?;
    let (tx, ty) = transform_offset(dx, dy, c.rot, c.flip);
    Some(GridPoint::new(center.x + tx, center.y + ty))
}

/// Return all pins of a component with their grid positions.
pub fn all_component_pins(c: &Component) -> Vec<(String, GridPoint)> {
    if c.nest.expanded {
        return c.nest.pin_at.iter().map(|(n, p)| (n.clone(), *p)).collect();
    }
    let center = component_center_grid(c);
    component_local_pin_offsets(c)
        .into_iter()
        .map(|(name, (dx, dy))| {
            let (tx, ty) = transform_offset(dx, dy, c.rot, c.flip);
            (name, GridPoint::new(center.x + tx, center.y + ty))
        })
        .collect()
}

/// Default KaTeX label offset `[dx, dy]` in SVG pixels relative to the component center.
pub fn default_label_offset(c: &Component, cell_px: f32) -> [f32; 2] {
    match c.kind {
        ComponentKind::Nmos
        | ComponentKind::Pmos
        | ComponentKind::Nmos4
        | ComponentKind::Pmos4
        | ComponentKind::Npn
        | ComponentKind::Pnp => {
            let side = if c.flip { -1.0 } else { 1.0 };
            [side * (cell_px * 0.85), 0.0]
        }
        ComponentKind::VSource
        | ComponentKind::SinVSource
        | ComponentKind::PulseVSource
        | ComponentKind::Battery
        | ComponentKind::DepVSource
        | ComponentKind::ISource
        | ComponentKind::DepISource
        | ComponentKind::Resistor
        | ComponentKind::Capacitor
        | ComponentKind::Inductor
        | ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led
        | ComponentKind::Switch => [-cell_px * 1.15, 0.0],
        ComponentKind::OpAmp
        | ComponentKind::DiffOpAmp
        | ComponentKind::Comparator
        | ComponentKind::TransmissionGate
        | ComponentKind::Not
        | ComponentKind::Buffer
        | ComponentKind::Schmitt
        | ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => [0.0, -cell_px * 0.95],
        ComponentKind::Vdd => [0.0, -cell_px * 0.85],
        ComponentKind::Gnd => [0.0, cell_px * 0.85],
        ComponentKind::Port => match c.port_side {
            crate::ir::PortSide::Left => [-cell_px * 0.75, 0.0],
            crate::ir::PortSide::Right => [cell_px * 0.75, 0.0],
            crate::ir::PortSide::Top => [0.0, -cell_px * 0.75],
            crate::ir::PortSide::Bottom => [0.0, cell_px * 0.75],
            crate::ir::PortSide::Free => [0.0, cell_px * 0.65],
        },
        ComponentKind::Module => [0.0, 0.0],
    }
}

/// Input ports: a pentagon (box ending in a point) whose tip sits on the pin and points into the

// ---------------------------------------------------------------------------
// Per-Cell Routing Capacity Rules
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EdgePolicy {
    Open(usize),
    ConditionalNet(String),
    Blocked,
}

pub fn canonical_unit_edge(a: GridPoint, b: GridPoint) -> (GridPoint, GridPoint) {
    if (a.x, a.y) <= (b.x, b.y) {
        (a, b)
    } else {
        (b, a)
    }
}

pub fn build_edge_policies(
    components: &[Component],
    pin_to_net: &BTreeMap<(String, String), String>,
) -> BTreeMap<(GridPoint, GridPoint), EdgePolicy> {
    let mut policies = BTreeMap::new();

    for c in components {
        let (w, h) = c.footprint();
        if w == 0 || h == 0 {
            continue;
        }
        let center = component_center_grid(c);

        if c.kind.is_mos() {
            let gate_net = pin_to_net.get(&(c.id.clone(), "g".to_string())).cloned();
            let p_top = GridPoint::new(center.x, center.y - 1);
            let p_bot = GridPoint::new(center.x, center.y + 1);
            let p_left = GridPoint::new(center.x - 1, center.y);
            let p_right = GridPoint::new(center.x + 1, center.y);

            let (ch_a, ch_b, gate_a, gate_b) = if c.rot % 2 == 0 {
                (p_top, p_bot, p_left, p_right)
            } else {
                (p_left, p_right, p_top, p_bot)
            };

            policies.insert(canonical_unit_edge(ch_a, center), EdgePolicy::Blocked);
            policies.insert(canonical_unit_edge(center, ch_b), EdgePolicy::Blocked);

            // No wire may cross the body at gate level either, not even the gate's own net: a wire
            // through the channel reads as a connection to it.
            let _ = gate_net;
            policies.insert(canonical_unit_edge(gate_a, center), EdgePolicy::Blocked);
            policies.insert(canonical_unit_edge(center, gate_b), EdgePolicy::Blocked);
        } else {
            // Block all interior edges inside [c.gx, c.gx + w] × [c.gy, c.gy + h]
            // while keeping boundary perimeter edges open for pin routing.
            for y in (c.gy + 1)..(c.gy + h) {
                for x in c.gx..(c.gx + w) {
                    policies.insert(
                        canonical_unit_edge(GridPoint::new(x, y), GridPoint::new(x + 1, y)),
                        EdgePolicy::Blocked,
                    );
                }
            }
            for x in (c.gx + 1)..(c.gx + w) {
                for y in c.gy..(c.gy + h) {
                    policies.insert(
                        canonical_unit_edge(GridPoint::new(x, y), GridPoint::new(x, y + 1)),
                        EdgePolicy::Blocked,
                    );
                }
            }
        }
    }

    policies
}

/// Outward stub for a net-label pin: from the pin vertex `len` px away from the body, along the
/// pin lead's direction (or away from the component center when the pin has no lead).
pub fn pin_stub_world(
    c: &Component,
    pin: &str,
    cx: f32,
    cy: f32,
    cell_px: f32,
    len: f32,
) -> Option<((f32, f32), (f32, f32))> {
    let lead = pin_leads_world(c, cx, cy, cell_px)
        .into_iter()
        .find(|l| l.pin == pin)?;
    let end = *lead.points.last()?;
    let from = if lead.points.len() >= 2 {
        lead.points[lead.points.len() - 2]
    } else {
        (cx, cy)
    };
    let (mut dx, mut dy) = (end.0 - from.0, end.1 - from.1);
    // Logic gates bend their input leads to the footprint corner; their pins still face sideways.
    if c.kind.is_digital() && (end.0 - cx).abs() > 0.5 {
        (dx, dy) = (end.0 - cx, 0.0);
    }
    // Snap to the dominant axis so stubs stay orthogonal.
    let dir = if dx.abs() >= dy.abs() {
        (dx.signum(), 0.0)
    } else {
        (0.0, dy.signum())
    };
    if dir == (0.0, 0.0) {
        return None;
    }
    Some((end, (end.0 + dir.0 * len, end.1 + dir.1 * len)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_draws_alone() {
        for kind in ComponentKind::ALL {
            let spec = serde_json::json!({ "kind": kind });
            let (svg, _) = symbol_preview_svg(&spec, 24.0).expect("draws");
            assert!(svg.starts_with("<g"), "{kind:?}: {svg}");
        }
        let (_, fp) = symbol_preview_svg(&serde_json::json!({ "kind": "nmos" }), 24.0).unwrap();
        assert!(fp.0 > 0 && fp.1 > 0);
        assert!(symbol_preview_svg(&serde_json::json!({ "kind": "warp_drive" }), 24.0).is_err());
    }
}
