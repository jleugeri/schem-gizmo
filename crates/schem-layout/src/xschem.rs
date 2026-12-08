//! Minimal, self-contained `xschem` `.sch` importer:
//! parses `C` component instances and `N` wire segments, extracts electrical nets via
//! geometric union-find (endpoints + T-junctions + net labels), converts global supplies
//! into local `VDD`/`GND` symbols, and quantizes components onto the staggered `2×2` grid.

use std::collections::BTreeMap;

use crate::ir::{Component, ComponentKind, Net, PinRef, PortSide, RenderOptions, Schematic};

#[derive(Clone, Debug)]
struct RawInst {
    sym: String,
    x: f32,
    y: f32,
    rot: u8,
    flip: bool,
    props: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
struct RawWire {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    lab: Option<String>,
}

fn parse_braced_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if let Some(after) = s.strip_prefix('{') {
        let mut depth = 1usize;
        for (i, ch) in after.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((&after[..i], &after[i + 1..]));
                    }
                }
                _ => {}
            }
        }
        Some((after, ""))
    } else {
        let end = s.find(char::is_whitespace).unwrap_or(s.len());
        Some((&s[..end], &s[end..]))
    }
}

fn parse_props(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for tok in raw.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    map
}

fn classify_xschem_sym(sym: &str) -> Option<ComponentKind> {
    let lower = sym
        .rsplit('/')
        .next()
        .unwrap_or(sym)
        .trim_end_matches(".sym")
        .to_ascii_lowercase();
    if lower.starts_with("nmos4") || lower.contains("nfet") {
        Some(ComponentKind::Nmos4)
    } else if lower.starts_with("pmos4") || lower.contains("pfet") {
        Some(ComponentKind::Pmos4)
    } else if lower.starts_with("nmos") {
        Some(ComponentKind::Nmos)
    } else if lower.starts_with("pmos") {
        Some(ComponentKind::Pmos)
    } else if lower.starts_with("res") {
        Some(ComponentKind::Resistor)
    } else if lower.starts_with("cap") {
        Some(ComponentKind::Capacitor)
    } else if lower.starts_with("npn") {
        Some(ComponentKind::Npn)
    } else if lower.starts_with("pnp") {
        Some(ComponentKind::Pnp)
    } else if lower.starts_with("ind") {
        Some(ComponentKind::Inductor)
    } else if lower.starts_with("zener") {
        Some(ComponentKind::Zener)
    } else if lower.starts_with("schottky") {
        Some(ComponentKind::Schottky)
    } else if lower.starts_with("led") {
        Some(ComponentKind::Led)
    } else if lower.starts_with("diode") {
        Some(ComponentKind::Diode)
    } else if lower.starts_with("tgate") || lower.contains("transmission") {
        Some(ComponentKind::TransmissionGate)
    } else if lower.starts_with("sw") {
        Some(ComponentKind::Switch)
    } else if lower.starts_with("vsource") || lower == "vdc" {
        Some(ComponentKind::VSource)
    } else if lower.starts_with("isource") || lower == "idc" {
        Some(ComponentKind::ISource)
    } else if lower.contains("comp") {
        Some(ComponentKind::Comparator)
    } else if lower.contains("diff") && lower.contains("amp") {
        Some(ComponentKind::DiffOpAmp)
    } else if lower.contains("opamp") {
        Some(ComponentKind::OpAmp)
    } else if lower.starts_with("nand") {
        Some(ComponentKind::Nand)
    } else if lower.starts_with("nor") {
        Some(ComponentKind::Nor)
    } else if lower.starts_with("xor") {
        Some(ComponentKind::Xor)
    } else if lower.starts_with("and") {
        Some(ComponentKind::And)
    } else if lower.starts_with("or") {
        Some(ComponentKind::Or)
    } else if lower.starts_with("schmitt") {
        Some(ComponentKind::Schmitt)
    } else if lower.starts_with("not") || lower.starts_with("inv") {
        Some(ComponentKind::Not)
    } else if lower.starts_with("buf") {
        Some(ComponentKind::Buffer)
    } else if lower == "vdd" {
        Some(ComponentKind::Vdd)
    } else if lower == "gnd" || lower == "vss" {
        Some(ComponentKind::Gnd)
    } else if lower == "ipin" || lower == "opin" || lower == "iopin" || lower == "lab_pin" {
        Some(ComponentKind::Port)
    } else {
        None
    }
}

fn port_side_for_xschem_sym(sym: &str) -> PortSide {
    let lower = sym
        .rsplit('/')
        .next()
        .unwrap_or(sym)
        .trim_end_matches(".sym")
        .to_ascii_lowercase();
    match lower.as_str() {
        "ipin" => PortSide::Left,
        "opin" => PortSide::Right,
        _ => PortSide::Free,
    }
}

/// Standard xschem `devices/*.sym` pin offsets in xschem schematic units (where 1 grid step = 20).
fn xschem_pin_offsets(kind: ComponentKind) -> Vec<(&'static str, (f32, f32))> {
    match kind {
        ComponentKind::Nmos => vec![
            ("g", (-20.0, 0.0)),
            ("d", (20.0, -30.0)),
            ("s", (20.0, 30.0)),
        ],
        ComponentKind::Pmos => vec![
            ("g", (-20.0, 0.0)),
            ("s", (20.0, -30.0)),
            ("d", (20.0, 30.0)),
        ],
        ComponentKind::Nmos4 => vec![
            ("g", (-20.0, 0.0)),
            ("d", (20.0, -30.0)),
            ("s", (20.0, 30.0)),
            ("b", (20.0, 0.0)),
        ],
        ComponentKind::Pmos4 => vec![
            ("g", (-20.0, 0.0)),
            ("s", (20.0, -30.0)),
            ("d", (20.0, 30.0)),
            ("b", (20.0, 0.0)),
        ],
        ComponentKind::Npn => vec![
            ("b", (-20.0, 0.0)),
            ("c", (20.0, -30.0)),
            ("e", (20.0, 30.0)),
        ],
        ComponentKind::Pnp => vec![
            ("b", (-20.0, 0.0)),
            ("e", (20.0, -30.0)),
            ("c", (20.0, 30.0)),
        ],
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
        | ComponentKind::Switch => vec![("p", (0.0, -30.0)), ("n", (0.0, 30.0))],
        ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led => vec![("a", (0.0, -30.0)), ("k", (0.0, 30.0))],
        ComponentKind::TransmissionGate => vec![
            ("a", (-30.0, 0.0)),
            ("b", (30.0, 0.0)),
            ("enb", (0.0, -20.0)),
            ("en", (0.0, 20.0)),
        ],
        ComponentKind::OpAmp | ComponentKind::Comparator => vec![
            ("in_n", (-40.0, -20.0)),
            ("in_p", (-40.0, 20.0)),
            ("out", (40.0, 0.0)),
        ],
        ComponentKind::DiffOpAmp => vec![
            ("in_n", (-40.0, -20.0)),
            ("in_p", (-40.0, 20.0)),
            ("out_p", (40.0, -20.0)),
            ("out_n", (40.0, 20.0)),
        ],
        ComponentKind::Not | ComponentKind::Buffer | ComponentKind::Schmitt => {
            vec![("in", (-30.0, 0.0)), ("out", (30.0, 0.0))]
        }
        ComponentKind::And
        | ComponentKind::Nand
        | ComponentKind::Or
        | ComponentKind::Nor
        | ComponentKind::Xor => vec![
            ("a", (-30.0, -20.0)),
            ("b", (-30.0, 20.0)),
            ("y", (30.0, 0.0)),
        ],
        ComponentKind::Vdd | ComponentKind::Gnd | ComponentKind::Port => vec![("p", (0.0, 0.0))],
        ComponentKind::Module => vec![("in", (-40.0, 0.0)), ("out", (40.0, 0.0))],
    }
}

fn xform_xschem(dx: f32, dy: f32, rot: u8, flip: bool) -> (f32, f32) {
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

fn point_on_segment(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> bool {
    let eps = 1.5;
    if (x1 - x2).abs() < eps {
        (px - x1).abs() < eps && py >= y1.min(y2) - eps && py <= y1.max(y2) + eps
    } else if (y1 - y2).abs() < eps {
        (py - y1).abs() < eps && px >= x1.min(x2) - eps && px <= x1.max(x2) + eps
    } else {
        false
    }
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

fn default_tex_for_name(kind: ComponentKind, name: &str) -> String {
    match kind {
        ComponentKind::Gnd => String::new(),
        ComponentKind::Vdd => r"V_{\mathrm{DD}}".to_string(),
        ComponentKind::Port => name.to_string(),
        _ => {
            // Convert `Mp` -> `M_p`, `Vin` -> `V_{\mathrm{in}}`, `M1` -> `M_1`
            let mut chars = name.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let rest: String = chars.collect();
            if rest.is_empty() {
                first.to_string()
            } else if rest.len() == 1 {
                format!("{first}_{rest}")
            } else {
                format!("{first}_{{\\mathrm{{{rest}}}}}")
            }
        }
    }
}

/// Parse an `xschem` `.sch` string into a canonical staggered `2×2` grid [`Schematic`].
pub fn import_xschem(sch_text: &str, slug: &str, name: &str) -> Result<Schematic, String> {
    let mut insts: Vec<RawInst> = Vec::new();
    let mut wires: Vec<RawWire> = Vec::new();

    for raw_line in sch_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("C ") {
            let Some((sym, rest)) = parse_braced_token(rest) else {
                continue;
            };
            let mut rest = rest.trim_start();
            let mut nums = Vec::new();
            for _ in 0..4 {
                let Some((tok, next)) = parse_braced_token(rest) else {
                    break;
                };
                if let Ok(v) = tok.parse::<f32>() {
                    nums.push(v);
                }
                rest = next.trim_start();
            }
            if nums.len() < 4 {
                continue;
            }
            let props = parse_braced_token(rest)
                .map(|(p, _)| parse_props(p))
                .unwrap_or_default();
            insts.push(RawInst {
                sym: sym.to_string(),
                x: nums[0],
                y: nums[1],
                rot: (nums[2] as i32).rem_euclid(4) as u8,
                flip: nums[3] as i32 != 0,
                props,
            });
        } else if let Some(rest) = line.strip_prefix("N ") {
            let mut rest = rest.trim_start();
            let mut nums = Vec::new();
            for _ in 0..4 {
                let Some((tok, next)) = parse_braced_token(rest) else {
                    break;
                };
                if let Ok(v) = tok.parse::<f32>() {
                    nums.push(v);
                }
                rest = next.trim_start();
            }
            if nums.len() < 4 {
                continue;
            }
            let props = parse_braced_token(rest)
                .map(|(p, _)| parse_props(p))
                .unwrap_or_default();
            wires.push(RawWire {
                x1: nums[0],
                y1: nums[1],
                x2: nums[2],
                y2: nums[3],
                lab: props.get("lab").cloned(),
            });
        }
    }

    if insts.is_empty() {
        return Err("No `C` component instances found in xschem schematic".to_string());
    }

    // Build components and collect exact world-space pin coordinates for geometric net extraction
    let mut components: Vec<Component> = Vec::new();
    let mut pin_coords: Vec<(PinRef, f32, f32, Option<String>)> = Vec::new();

    // Determine normalization origin from xschem coordinates (1 half-cell ≈ 40 xschem units)
    let min_x = insts.iter().map(|i| i.x).fold(f32::INFINITY, f32::min);
    let min_y = insts.iter().map(|i| i.y).fold(f32::INFINITY, f32::min);

    let mut auto_idx = 0usize;
    for inst in &insts {
        let Some(kind) = classify_xschem_sym(&inst.sym) else {
            continue;
        };
        auto_idx += 1;
        let id = inst
            .props
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("u{auto_idx}"));
        let lab_prop = inst.props.get("lab").cloned();
        let label_tex = if kind == ComponentKind::Port {
            lab_prop.clone().unwrap_or_else(|| id.clone())
        } else {
            default_tex_for_name(kind, &id)
        };

        // Quantize onto half-cell grid with generous padding so components don't overlap
        let gx = ((inst.x - min_x) / 40.0).round() as i32 + 2;
        let gy = ((inst.y - min_y) / 40.0).round() as i32 + 2;

        let mut params = inst.props.clone();
        params.remove("name");

        components.push(Component {
            id: id.clone(),
            kind,
            gx,
            gy,
            rot: inst.rot,
            flip: inst.flip,
            label_tex,
            label_offset: None,
            port_side: port_side_for_xschem_sym(&inst.sym),
            port_dir: Default::default(),
            params,
            block_pins: Vec::new(),
            locked: false,
            nest: Default::default(),
        });

        for (pname, (dx, dy)) in xschem_pin_offsets(kind) {
            let (tx, ty) = xform_xschem(dx, dy, inst.rot, inst.flip);
            let explicit_lab = if kind.is_port() {
                lab_prop.clone()
            } else {
                None
            };
            pin_coords.push((
                PinRef::new(&id, pname),
                inst.x + tx,
                inst.y + ty,
                explicit_lab,
            ));
        }
    }

    // Union-Find over [wires..., pins...]
    let n_wires = wires.len();
    let total = n_wires + pin_coords.len();
    let mut uf = UnionFind::new(total);

    // Connect touching wires (endpoints + T-junctions; skip pure interior X-crossings!)
    for i in 0..n_wires {
        for j in (i + 1)..n_wires {
            let a = &wires[i];
            let b = &wires[j];
            let touches = point_on_segment(a.x1, a.y1, b.x1, b.y1, b.x2, b.y2)
                || point_on_segment(a.x2, a.y2, b.x1, b.y1, b.x2, b.y2)
                || point_on_segment(b.x1, b.y1, a.x1, a.y1, a.x2, a.y2)
                || point_on_segment(b.x2, b.y2, a.x1, a.y1, a.x2, a.y2);
            if touches {
                uf.union(i, j);
            }
        }
    }

    // Connect pins touching wires or other pins directly
    for (pi, (_, px, py, _)) in pin_coords.iter().enumerate() {
        let p_node = n_wires + pi;
        for (wi, w) in wires.iter().enumerate() {
            if point_on_segment(*px, *py, w.x1, w.y1, w.x2, w.y2) {
                uf.union(p_node, wi);
            }
        }
        for (pj, (_, qx, qy, _)) in pin_coords.iter().enumerate().skip(pi + 1) {
            if (*px - *qx).abs() < 1.5 && (*py - *qy).abs() < 1.5 {
                uf.union(p_node, n_wires + pj);
            }
        }
    }

    // Group pins by connected component root (keeping local supply nets separate per local supply symbol!)
    let mut groups: BTreeMap<usize, (Option<String>, Vec<PinRef>)> = BTreeMap::new();
    for (wi, w) in wires.iter().enumerate() {
        if let Some(lab) = &w.lab {
            let r = uf.find(wi);
            groups.entry(r).or_insert_with(|| (None, Vec::new())).0 = Some(lab.clone());
        }
    }
    for (pi, (pref, _, _, lab)) in pin_coords.iter().enumerate() {
        let r = uf.find(n_wires + pi);
        let entry = groups.entry(r).or_insert_with(|| (None, Vec::new()));
        if entry.0.is_none() && lab.is_some() {
            entry.0 = lab.clone();
        }
        entry.1.push(pref.clone());
    }

    // Convert into Nets (skip degenerate single-pin floating groups)
    let mut nets = Vec::new();
    let mut net_idx = 0usize;
    for (_, (opt_name, pins)) in groups {
        if pins.len() < 2 {
            continue;
        }
        net_idx += 1;
        let base_name = opt_name
            .unwrap_or_else(|| format!("net{net_idx}"))
            .to_ascii_lowercase();
        let id = format!("n_{base_name}_{net_idx}");
        let is_supply = base_name == "vdd" || base_name == "gnd" || base_name == "vss";
        nets.push(Net {
            id,
            name: base_name.clone(),
            label_tex: if is_supply { None } else { Some(base_name) },
            pins,
            bus: None,
            waypoints: Vec::new(),
            pinned_route: None,
            label_only: false,
            draw: Default::default(),
            cuts: Vec::new(),
        });
    }

    let mut schem = Schematic {
        name: name.to_string(),
        slug: slug.to_string(),
        components,
        nets,
        probes: Vec::new(),
        annotations: Vec::new(),
        options: RenderOptions::default(),
    };
    schem.apply_supply_alignment();
    Ok(schem)
}
