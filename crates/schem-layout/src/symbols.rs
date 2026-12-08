//! CircuiTikZ vector symbol loader (extracted directly from `symbols/circuitikz_common.svg`),
//! separated pin lead segments (merged into connected nets), exact half-cell pin transforms,
//! per-cell routing capacity rules, and generalized per-component state keyframes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Serialize;
use serde_json::{Map, Value as JsonValue};

use crate::ir::{Component, ComponentKind, GridPoint, ProbeKind, Schematic};

const CIRCUITIKZ_SVG: &str = include_str!("../../../symbols/circuitikz_common.svg");

/// Clean SVG vector body extracted from `circuitikz_common.svg` (stripped of invisible
/// Inkscape bounding `<rect>`s, `<text>` nodes, AND outer pin lead stubs so connected leads
/// can be merged directly into their net's wire path).
fn symbol_body_map() -> &'static BTreeMap<String, String> {
    static CACHE: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    CACHE.get_or_init(|| parse_circuitikz_symbols(CIRCUITIKZ_SVG))
}

fn parse_circuitikz_symbols(svg: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<symbol ") {
        rest = &rest[start..];
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let open_tag = &rest[..tag_end + 1];
        let Some(close) = rest.find("</symbol>") else {
            break;
        };
        let inner = &rest[tag_end + 1..close];
        if let Some(id) = extract_attr(open_tag, "id") {
            let cleaned = strip_non_vector_and_outer_leads(id, inner);
            out.insert(id.to_string(), cleaned);
        }
        rest = &rest[close + "</symbol>".len()..];
    }
    out
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let pos = tag.find(&pat)?;
    let val = &tag[pos + pat.len()..];
    let end = val.find('"')?;
    Some(&val[..end])
}

/// Remove `<title>`, `<text>`, invisible Inkscape bounding `<rect>`, and the exact outer lead
/// `<path>` stubs for symbols whose pin leads are emitted separately (and merged into nets).
fn strip_non_vector_and_outer_leads(sym_id: &str, inner: &str) -> String {
    let mut s = inner.to_string();
    while let (Some(a), Some(b)) = (s.find("<title>"), s.find("</title>")) {
        if b > a {
            s.replace_range(a..b + "</title>".len(), "");
        } else {
            break;
        }
    }
    while let Some(a) = s.find("<text") {
        if let Some(rel_b) = s[a..].find("</text>") {
            s.replace_range(a..a + rel_b + "</text>".len(), "");
        } else {
            break;
        }
    }
    while let Some(a) = s.find("<rect ") {
        if let Some(rel_end) = s[a..].find("/>") {
            let seg = &s[a..a + rel_end + 2];
            if seg.contains("fill:none;stroke:none") {
                s.replace_range(a..a + rel_end + 2, "");
                continue;
            }
        }
        break;
    }

    // Strip exact outer pin lead paths from CircuiTikZ symbols so connected pin leads are owned
    // by the net (receiving full voltage glow/color and current dashed flow) without double-drawing!
    let strip_exact: &[&str] = match sym_id {
        "voltage_source" | "sinusoidal_voltage_source" | "square_wave_voltage_source" => {
            &[r#"<path d="M0 0V12.37683M0 30.30228V42.67912" fill="none"/>"#]
        }
        "battery" => &[r#"<path d="M0 0V16.8582M0 25.8209V42.67912" fill="none"/>"#],
        "dependent_voltage_source" => {
            &[r#"<path d="M0 0V10.8832M0 31.79591V42.67912" fill="none"/>"#]
        }
        "current_source" => &[r#"<path d="M0 0V12.37695M0 30.30215V42.67912" fill="none"/>"#],
        "dependent_current_source" => {
            &[r#"<path d="M0 0V10.88316M0 31.79596V42.67912" fill="none"/>"#]
        }
        "resistor" | "inductor_loops" => {
            &[r#"<path d="M0 0V9.38933M0 33.28978V42.67912" fill="none"/>"#]
        }
        "capacitor" => &[r#"<path d="M0 0V18.35207M0 24.32704V42.67912" fill="none"/>"#],
        "diode" | "zener_diode" | "schottky_diode" | "led" => {
            &[r#"<path d="M0 0V15.36456M0 27.31454V42.67912" fill="none"/>"#]
        }
        "switch" => &[r#"<path d="M0 0V16.11127M0 26.56784V42.67912" fill="none"/>"#],
        "transmission_gate" => &[
            r#"<path d="M-14.48857 0H-22.85321M0 0V-8.36464M0 3.96544V8.36464" fill="none"/>"#,
            r#"<path d="M14.48857 0H22.85321" fill="none"/>"#,
            r#"<path d="M-22.85321 0H-24.18483" fill="none"/>"#,
            r#"<path d="M22.85321 0H24.18483" fill="none"/>"#,
            r#"<path d="M0-8.36464V-8.53581" fill="none"/>"#,
            r#"<path d="M0 8.36464V8.53581" fill="none"/>"#,
        ],
        "npn" | "pnp" => &[
            r#"<path d="M-8.96272 0H-18.17546" fill="none"/>"#,
            r#"<path d="M-17.92546 0H-18.49428" fill="none"/>"#,
            r#"<path d="M0 16.4316V17.07164" fill="none"/>"#,
            r#"<path d="M0-16.4316V-17.07164" fill="none"/>"#,
        ],
        "fully_differential_op_amp" => &[
            r#"<path d="M-25.91255 9.95856H-18.1387M-25.91255-11.3811H-18.1387" fill="none"/>"#,
            r#"<path d="M-25.91255-11.3811L-27.0301-11.38109" fill="none"/>"#,
            r#"<path d="M-25.91255 9.95856L-27.0301 9.95854" fill="none"/>"#,
            r#"<path d="M18.1387 9.95856L18.49428 9.95854" fill="none"/>"#,
            r#"<path d="M18.1387-11.3811L18.49428-11.38109" fill="none"/>"#,
        ],
        "ground" => &[r#"<path d="M0 0V-7.11317" fill="none"/>"#],
        "supply_bar_vdd" => &[r#"<path d="M0 0V7.11317" fill="none"/>"#],
        "nmos_arrow" | "nmos" => &[
            r#"<path d="M-12.96579 0H-21.16273" fill="none"/>"#,
            r#"<path d="M-20.91273 0H-21.33955" fill="none"/>"#,
            r#"<path d="M0 16.4316V17.07164" fill="none"/>"#,
            r#"<path d="M0-16.4316V-17.07164" fill="none"/>"#,
        ],
        "pmos_arrow" | "pmos" => &[
            r#"<path d="M-12.96579 0H-21.16273" fill="none"/>"#,
            r#"<path d="M-20.91273 0H-21.33955" fill="none"/>"#,
            r#"<path d="M0-16.4316V-17.07164" fill="none"/>"#,
            r#"<path d="M0 16.4316V17.07164" fill="none"/>"#,
        ],
        "nmos_with_bulk" | "pmos_with_bulk" => &[
            r#"<path d="M-12.96579 0H-21.16273" fill="none"/>"#,
            r#"<path d="M-20.91273 0H-21.33955" fill="none"/>"#,
            r#"<path d="M0 16.4316V17.07164" fill="none"/>"#,
            r#"<path d="M0-16.4316V-17.07164" fill="none"/>"#,
        ],
        "op_amp" => &[
            r#"<path d="M-24.18477 9.95831H-16.92924M-24.18477-9.95847H-16.92924M24.18477-.00008H16.92924" fill="none"/>"#,
        ],
        "not_gate" | "buffer_gate" | "schmitt_trigger" => &[
            r#"<path d="M-14.93773 0H-10.45636M14.93773 0H10.45636" fill="none"/>"#,
            r#"<path d="M-14.93773 0H-15.649" fill="none"/>"#,
            r#"<path d="M14.93773 0H15.649" fill="none"/>"#,
        ],
        "and_gate" | "nand_gate" => &[
            r#"<path d="M-28.16837 5.69055H-23.4736M-28.16837-5.69055H-23.4736M3.12976 0H-1.565" fill="none"/>"#,
            r#"<path d="M-28.16837 5.69055L-28.45274 5.69054" fill="none"/>"#,
            r#"<path d="M-28.16837-5.69055L-28.45274-5.69054" fill="none"/>"#,
            r#"<path d="M3.12976 0H4.2679" fill="none"/>"#,
        ],
        "or_gate" | "nor_gate" => &[
            r#"<path d="M-28.16837 5.69055H-19.61551M-28.16837-5.69055H-19.61551M3.12976 0H-1.565" fill="none"/>"#,
            r#"<path d="M-28.16837 5.69055L-28.45274 5.69054" fill="none"/>"#,
            r#"<path d="M-28.16837-5.69055L-28.45274-5.69054" fill="none"/>"#,
            r#"<path d="M3.12976 0H4.2679" fill="none"/>"#,
        ],
        "xor_gate" => &[
            r#"<path d="M-28.16837 5.69055H-22.16061M-28.16837-5.69055H-22.16061M3.12976 0H-1.565" fill="none"/>"#,
            r#"<path d="M-28.16837 5.69055L-28.45274 5.69054" fill="none"/>"#,
            r#"<path d="M-28.16837-5.69055L-28.45274-5.69054" fill="none"/>"#,
            r#"<path d="M3.12976 0H4.2679" fill="none"/>"#,
        ],
        _ => &[],
    };
    for pat in strip_exact {
        s = s.replace(pat, "");
    }

    // For MOSFETs, strip the ENTIRE L-shaped drain/source/bulk lead paths from the symbol body
    // so both the vertical stalk AND the horizontal inner leg connecting to the channel bar are
    // owned by the connected net (and drawn as floating leads if unconnected)!
    if matches!(
        sym_id,
        "nmos_arrow" | "pmos_arrow" | "nmos" | "pmos" | "nmos_with_bulk" | "pmos_with_bulk"
    ) {
        s = s.replace(
            r#"<path d="M0 16.6816V5.75114H-10.45636M-10.45636-5.75114H0V-16.6816" fill="none"/>"#,
            "",
        );
        s = s.replace(
            r#"<path d="M0 16.6816V5.75114H-10.45636" fill="none"/>"#,
            "",
        );
        s = s.replace(
            r#"<path d="M-10.45636-5.75114H0V-16.6816" fill="none"/>"#,
            "",
        );
        s = s.replace(r#"<path d="M-10.45636 0H.25" fill="none"/>"#, "");
    }
    if matches!(sym_id, "npn" | "pnp") {
        s = s.replace(
            r#"<path d="M0 16.6816V6.57253L-8.96272 2.46463" fill="none"/>"#,
            r#"<path d="M0 6.57253L-8.96272 2.46463" fill="none"/>"#,
        );
        s = s.replace(
            r#"<path d="M-8.96272-2.46463L0-6.57253V-16.6816" fill="none"/>"#,
            r#"<path d="M-8.96272-2.46463L0-6.57253" fill="none"/>"#,
        );
    }

    // Normalize CircuiTikZ thin lead strokes (`0.5` -> `0.85`) so inner strokes match `1.20px` routed wires
    s = s.replace("stroke-width=\"0.5\"", "stroke-width=\"0.85\"");
    s
}

/// Map a `ComponentKind` to the canonical `<symbol id="...">` inside `circuitikz_common.svg`.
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

fn transform_px(dx: f32, dy: f32, rot: u8, flip: bool) -> (f32, f32) {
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

fn block_unrotated_dims(c: &Component) -> (i32, i32) {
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
/// circuit, away from the port's side. Output ports: a diamond centred on the pin.
fn port_dir_art(c: &Component, cell_px: f32) -> String {
    const STYLE: &str =
        r##"fill="#ffffff" stroke="#0f172a" stroke-width="1.2" stroke-linejoin="round""##;
    match c.port_dir {
        crate::ir::PortDir::Output => {
            let r = (cell_px * 0.16).max(4.0);
            format!(
                r##"<path class="port-output" d="M 0,{n:.2} L {r:.2},0 L 0,{r:.2} L {n:.2},0 Z" {STYLE}/>"##,
                n = -r
            )
        }
        _ => {
            let (len, hh, tip) = (cell_px * PORT_INPUT_LEN, cell_px * 0.17, cell_px * 0.17);
            let lead = cell_px * PORT_INPUT_LEAD;
            let ang = port_pointing_deg(c);
            // A short lead from the pin back to the pentagon's tip, like a MOS gate lead.
            format!(
                r##"<g class="port-input" transform="rotate({ang})"><line x1="0" y1="0" x2="{l:.2}" y2="0" stroke="#0f172a" stroke-width="1.6" stroke-linecap="round"/><path d="M {l:.2},0 L {a:.2},{hh:.2} L {b:.2},{hh:.2} L {b:.2},{n:.2} L {a:.2},{n:.2} Z" {STYLE}/></g>"##,
                l = -lead,
                a = -lead - tip,
                b = -lead - len,
                n = -hh,
            )
        }
    }
}

/// How far an input port's pentagon reaches back from its pin, in px (0 for other symbols).
pub fn port_symbol_reach(c: &Component, opts: &crate::ir::RenderOptions) -> f32 {
    if c.kind == ComponentKind::Port
        && opts.port_dir_symbols
        && c.port_dir == crate::ir::PortDir::Input
        && c.nest.parent.is_none()
    {
        opts.cell_px * (PORT_INPUT_LEN + PORT_INPUT_LEAD)
    } else {
        0.0
    }
}

const PORT_INPUT_LEN: f32 = 0.62;
/// Lead between an input port's pin and its pentagon, in cells.
const PORT_INPUT_LEAD: f32 = 0.3;

/// Unit step an input port's wire must leave its pin by (the way its arrow points), when the
/// port is drawn with direction symbols.
pub fn port_exit_dir(c: &Component, opts: &crate::ir::RenderOptions) -> Option<(i32, i32)> {
    if port_symbol_reach(c, opts) <= 0.0 {
        return None;
    }
    Some(match port_pointing_deg(c) {
        90 => (0, 1),
        180 => (-1, 0),
        270 => (0, -1),
        _ => (1, 0),
    })
}

/// Edge rules that let wires reach an input port's pin only from the side its arrow points to.
pub fn port_entry_policies(
    components: &[Component],
    opts: &crate::ir::RenderOptions,
    policies: &mut BTreeMap<(GridPoint, GridPoint), EdgePolicy>,
) {
    for c in components.iter().filter(|c| c.kind == ComponentKind::Port) {
        let Some(exit) = port_exit_dir(c, opts) else {
            continue;
        };
        let Some((_, pin)) = all_component_pins(c).into_iter().next() else {
            continue;
        };
        for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            if d != exit {
                let q = GridPoint::new(pin.x + d.0, pin.y + d.1);
                policies.insert(canonical_unit_edge(pin, q), EdgePolicy::Blocked);
            }
        }
    }
}

/// Direction an input port's arrow points (degrees, 0 = +x): away from the side it sits on.
fn port_pointing_deg(c: &Component) -> i32 {
    match c.port_side {
        crate::ir::PortSide::Right => 180,
        crate::ir::PortSide::Top => 90,
        crate::ir::PortSide::Bottom => 270,
        _ => 0,
    }
}

/// Upright padlock glyph shown at a component's top-right corner in editor mode (visible on hover,
/// faintly always when locked). Counter-transformed so it stays upright inside the rotated group.
fn lock_glyph_svg(c: &Component, cell_px: f32) -> String {
    let (w, h) = c.footprint();
    let (wx, wy) = if w > 0 && h > 0 {
        (
            w as f32 * 0.5 * cell_px - 3.0,
            -(h as f32) * 0.5 * cell_px + 3.0,
        )
    } else {
        (12.0, -12.0)
    };
    let rot_deg = (c.rot % 4) as i32 * 90;
    let flip_x = if c.flip { -1 } else { 1 };
    let (cls, shackle, title) = if c.locked {
        (
            "schem-lock locked",
            "M -3,-1 V -4 A 3,3 0 0 1 3,-4 V -1",
            "Locked: auto-place keeps this component in place (click to unlock)",
        )
    } else {
        (
            "schem-lock",
            "M -3,-1 V -4 A 3,3 0 0 1 3,-4 V -5.5",
            "Unlocked (click to lock in place)",
        )
    };
    format!(
        r##"<g class="{cls}" data-comp="{id}" data-locked="{locked}" transform="scale({flip_x},1) rotate({neg}) translate({wx:.1},{wy:.1})"><title>{title}</title><rect x="-8" y="-10" width="16" height="17" rx="3" fill="#ffffff" fill-opacity="0.9" stroke="none"/><path d="{shackle}" fill="none" stroke="#475569" stroke-width="1.5" stroke-linecap="round"/><rect x="-4.5" y="-1" width="9" height="7" rx="1.2" fill="#475569"/></g>"##,
        id = c.id,
        locked = c.locked,
        neg = -rot_deg,
    )
}

/// Render a component's CircuiTikZ vector body SVG at pixel center `(cx, cy)`.
/// Connected pin leads are merged into their Net's wire path; any pin NOT in `connected_pins`
/// draws its floating lead stub directly inside this component group.
pub fn render_symbol_svg(
    c: &Component,
    cx: f32,
    cy: f32,
    cell_px: f32,
    connected_pins: &BTreeSet<String>,
    editor_mode: bool,
) -> String {
    let sym_id = circuitikz_symbol_id(c.kind);
    let inner = symbol_body_map()
        .get(sym_id)
        .map(String::as_str)
        .unwrap_or("");

    let scale = match c.kind {
        ComponentKind::OpAmp | ComponentKind::Comparator => cell_px / 9.2,
        ComponentKind::DiffOpAmp => cell_px / 9.5,
        ComponentKind::TransmissionGate => cell_px / 9.0,
        _ => cell_px / 7.5,
    };
    let rot_deg = (c.rot % 4) as i32 * 90;
    let flip_x = if c.flip { -1 } else { 1 };

    let pre_translate = match c.kind {
        ComponentKind::Resistor
        | ComponentKind::Capacitor
        | ComponentKind::Inductor
        | ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led
        | ComponentKind::VSource
        | ComponentKind::SinVSource
        | ComponentKind::PulseVSource
        | ComponentKind::Battery
        | ComponentKind::DepVSource
        | ComponentKind::ISource
        | ComponentKind::DepISource
        | ComponentKind::Switch => "translate(0,7.5)",
        ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => "translate(4.400,0)",
        _ => "",
    };

    let inner_transform = if pre_translate.is_empty() {
        format!("scale({scale:.4})")
    } else {
        format!("scale({scale:.4}) {pre_translate}")
    };

    // Draw floating pin leads for any unconnected pins on this symbol
    let mut floating_leads = String::new();
    for lead in component_local_pin_leads(c, cell_px) {
        if !connected_pins.contains(&lead.pin) && lead.points.len() >= 2 {
            let mut d = format!("M {:.2},{:.2}", lead.points[0].0, lead.points[0].1);
            for &(px, py) in &lead.points[1..] {
                d.push_str(&format!(" L {px:.2},{py:.2}"));
            }
            floating_leads.push_str(&format!(
                r##"<path class="schem-floating-lead" d="{d}" fill="none" stroke="#0f172a" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"##
            ));
        }
    }

    if c.nest.expanded {
        // A dashed frame around the contents; (cx, cy) is its top-left corner.
        let f = c.nest.frame.unwrap_or([c.gx, c.gy, c.gx + 8, c.gy + 6]);
        let (w, h) = (
            (f[2] - f[0]) as f32 * cell_px,
            (f[3] - f[1]) as f32 * cell_px,
        );
        let (fx, fy) = (
            (f[0] - c.gx) as f32 * cell_px,
            (f[1] - c.gy) as f32 * cell_px,
        );
        let (hit, lock) = if editor_mode {
            (
                format!(
                    r##"<rect class="schem-comp-hit schem-frame-hit" x="{fx:.1}" y="{fy:.1}" width="{w:.1}" height="{h:.1}" fill="none" stroke="transparent" stroke-width="10" pointer-events="stroke"/><rect class="schem-comp-sel-ring" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="6" fill="none"/>"##,
                    fx - 4.0,
                    fy - 4.0,
                    w + 8.0,
                    h + 8.0
                ),
                lock_glyph_svg(c, cell_px),
            )
        } else {
            (String::new(), String::new())
        };
        return format!(
            r##"<g id="{id}" class="schem-comp schem-module-frame" data-comp="{id}" data-kind="{kind:?}" data-expanded="true" transform="translate({cx:.2},{cy:.2})">
  {hit}
  <rect x="{fx:.1}" y="{fy:.1}" width="{w:.1}" height="{h:.1}" rx="6" fill="none" stroke="#64748b" stroke-width="1.2" stroke-dasharray="6 4"/>
  {lock}
</g>"##,
            id = c.id,
            kind = c.kind,
        );
    }
    if c.kind == ComponentKind::Port && c.nest.parent.is_some() {
        // Boundary port of an expanded module: a small square on the frame.
        let hit = if editor_mode {
            r##"<circle class="schem-comp-hit" cx="0" cy="0" r="7" fill="transparent" stroke="none"/><circle class="schem-comp-sel-ring" cx="0" cy="0" r="9"/>"##
        } else {
            ""
        };
        return format!(
            r##"<g id="{id}" class="schem-comp schem-boundary-port" data-comp="{id}" data-kind="{kind:?}" transform="translate({cx:.2},{cy:.2})">
  {hit}
  <rect x="-3.5" y="-3.5" width="7" height="7" fill="#ffffff" stroke="#475569" stroke-width="1.2"/>
</g>"##,
            id = c.id,
            kind = c.kind,
        );
    }
    if c.kind == ComponentKind::Module {
        let (bw, bh) = block_unrotated_dims(c);
        let box_hw = (bw as f32 / 2.0) * cell_px - 10.0;
        let box_hh = (bh as f32 / 2.0) * cell_px - 10.0;
        let mut pin_labels = String::new();
        for (pname, (dx, dy)) in component_local_pin_offsets(c) {
            let ox_p = dx as f32 * cell_px;
            let oy_p = dy as f32 * cell_px;
            let (lx, ly, anchor) = if dx.abs() * bh >= dy.abs() * bw {
                let s = dx.signum() as f32;
                (
                    s * (box_hw - 4.0),
                    oy_p,
                    if s < 0.0 { "start" } else { "end" },
                )
            } else {
                let s = dy.signum() as f32;
                (ox_p, s * (box_hh - 7.0), "middle")
            };
            let _ = std::fmt::Write::write_fmt(
                &mut pin_labels,
                format_args!(
                    r##"<text x="{lx:.1}" y="{ly:.1}" text-anchor="{anchor}" dominant-baseline="central" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="9.5" fill="#475569" pointer-events="none">{}</text>"##,
                    pname.replace('&', "&amp;").replace('<', "&lt;")
                ),
            );
        }
        let (hit_rect, sel_ring) = if !editor_mode {
            (String::new(), String::new())
        } else {
            (
                format!(
                    r##"<rect class="schem-comp-hit" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="transparent" stroke="none"/>"##,
                    -box_hw,
                    -box_hh,
                    box_hw * 2.0,
                    box_hh * 2.0
                ),
                format!(
                    r##"<rect class="schem-comp-sel-ring" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="6"/>"##,
                    -box_hw - 4.0,
                    -box_hh - 4.0,
                    box_hw * 2.0 + 8.0,
                    box_hh * 2.0 + 8.0
                ),
            )
        };
        let lock = if editor_mode {
            lock_glyph_svg(c, cell_px)
        } else {
            String::new()
        };
        return format!(
            r##"<g id="{id}" class="schem-comp" data-comp="{id}" data-kind="{kind:?}" transform="translate({cx:.2},{cy:.2}) rotate({rot_deg}) scale({flip_x},1)">
  {hit_rect}
  {sel_ring}
  {floating_leads}
  <rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="4" fill="#f8fafc" stroke="#0f172a" stroke-width="1.4"/>
  {pin_labels}
  {lock}
</g>"##,
            -box_hw,
            -box_hh,
            box_hw * 2.0,
            box_hh * 2.0,
            id = c.id,
            kind = c.kind,
        );
    }

    // Invisible interactive hit box + dotted selection circle in editor mode only (omitted from clean exports)
    let (hit_rect, sel_ring) = if !editor_mode {
        (String::new(), String::new())
    } else if c.footprint().0 > 0 {
        let r = cell_px * 0.72;
        let ring_r = cell_px * 0.88;
        (
            format!(
                r##"<rect class="schem-comp-hit" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="transparent" stroke="none"/>"##,
                -r,
                -r,
                r * 2.0,
                r * 2.0
            ),
            format!(r##"<circle class="schem-comp-sel-ring" cx="0" cy="0" r="{ring_r:.1}"/>"##),
        )
    } else {
        (
            r##"<circle class="schem-comp-hit" cx="0" cy="0" r="10" fill="transparent" stroke="none"/>"##
                .to_string(),
            r##"<circle class="schem-comp-sel-ring" cx="0" cy="0" r="13.5"/>"##.to_string(),
        )
    };

    let lock = if editor_mode {
        lock_glyph_svg(c, cell_px)
    } else {
        String::new()
    };
    if c.kind == ComponentKind::Port && !c.port_dir.is_none() {
        let art = port_dir_art(c, cell_px);
        return format!(
            r##"<g id="{id}" class="schem-comp" data-comp="{id}" data-kind="{kind:?}" data-port-dir="{dir}" transform="translate({cx:.2},{cy:.2}) rotate({rot_deg}) scale({flip_x},1)">
  {hit_rect}
  {sel_ring}
  {art}
  {lock}
</g>"##,
            id = c.id,
            kind = c.kind,
            dir = if c.port_dir == crate::ir::PortDir::Input {
                "input"
            } else {
                "output"
            },
        );
    }
    format!(
        r##"<g id="{id}" class="schem-comp" data-comp="{id}" data-kind="{kind:?}" transform="translate({cx:.2},{cy:.2}) rotate({rot_deg}) scale({flip_x},1)">
  {hit_rect}
  {sel_ring}
  {floating_leads}
  <g class="ctikz-art" transform="{inner_transform}" color="#0f172a" stroke="#0f172a" fill="#0f172a">
    {inner}
  </g>
  {lock}
</g>"##,
        id = c.id,
        kind = c.kind,
    )
}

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
