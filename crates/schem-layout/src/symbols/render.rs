use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use crate::ir::{Component, ComponentKind, GridPoint};

use super::{
    EdgePolicy, all_component_pins, block_unrotated_dims, canonical_unit_edge,
    circuitikz_symbol_id, component_local_pin_leads, component_local_pin_offsets,
};

const CIRCUITIKZ_SVG: &str = include_str!("../../../../symbols/circuitikz_common.svg");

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
