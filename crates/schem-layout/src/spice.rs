//! Lightweight SPICE netlist importer (`.sp`, `.cir`, `.spice`):
//! parses standard SPICE elements (`M`, `Q`, `R`, `C`, `L`, `D`, `V`, `I`, `E`, `G`, `S`, `X`),
//! handles `+` line continuations and `.subckt`/`.ends` port lists, converts global `0`/`gnd`/`vss`
//! and `vdd` nets into local supply symbols, and auto-places the circuit on the staggered `2×2` grid.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{Component, ComponentKind, Net, PinRef, PortSide, RenderOptions, Schematic};
use crate::placer::auto_place;

fn is_gnd_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    matches!(
        l.as_str(),
        "0" | "gnd" | "gnd!" | "vss" | "vss!" | "agnd" | "dgnd"
    )
}

fn is_vdd_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    matches!(
        l.as_str(),
        "vdd" | "vdd!" | "avdd" | "dvdd" | "vcc" | "vcc!"
    )
}

fn tex_for_inst(id: &str) -> String {
    if id.len() >= 2 {
        let mut chars = id.chars();
        let first = chars.next().unwrap();
        let rest: String = chars.collect();
        if first.is_ascii_alphabetic() && rest.chars().all(|c| c.is_ascii_alphanumeric()) {
            return format!("{first}_{{{rest}}}");
        }
    }
    id.to_string()
}

/// Join `+` SPICE continuation lines and strip full-line `*` / inline `;` comments.
fn preprocess_spice_lines(text: &str) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with(';') {
            continue;
        }
        // Strip inline `;` or `$ ` comments
        let clean = trimmed.split(';').next().unwrap_or(trimmed).trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(cont) = clean.strip_prefix('+') {
            if let Some(last) = joined.last_mut() {
                last.push(' ');
                last.push_str(cont.trim());
            }
        } else {
            joined.push(clean.to_string());
        }
    }
    joined
}

fn parse_kv_params(tokens: &[&str]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for &tok in tokens {
        if let Some((k, v)) = tok.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

/// Import a SPICE netlist into a placed [`Schematic`].
pub fn import_spice(text: &str, slug: &str, name: &str) -> Result<Schematic, String> {
    let lines = preprocess_spice_lines(text);
    if lines.is_empty() {
        return Err("Empty SPICE netlist".into());
    }

    let mut components: Vec<Component> = Vec::new();
    let mut raw_nets: BTreeMap<String, Vec<PinRef>> = BTreeMap::new();
    let mut subckt_ports: Vec<String> = Vec::new();
    let mut supply_counter = 0usize;

    // Helper: attach a pin to a net, splitting global VDD/GND into local supply symbols
    let mut attach_pin = |comp_id: &str,
                          pin_name: &str,
                          net_name: &str,
                          components: &mut Vec<Component>,
                          raw_nets: &mut BTreeMap<String, Vec<PinRef>>| {
        if is_gnd_name(net_name) {
            supply_counter += 1;
            let sid = format!("gnd_{supply_counter}");
            let nid = format!("gnd_{supply_counter}");
            components.push(Component {
                id: sid.clone(),
                kind: ComponentKind::Gnd,
                gx: 0,
                gy: 0,
                rot: 0,
                flip: false,
                label_tex: String::new(),
                label_offset: None,
                port_side: PortSide::Free,
                port_dir: Default::default(),
                params: BTreeMap::new(),
                block_pins: Vec::new(),
                locked: false,
                nest: Default::default(),
            });
            raw_nets.insert(
                nid,
                vec![PinRef::new(comp_id, pin_name), PinRef::new(sid, "p")],
            );
        } else if is_vdd_name(net_name) {
            supply_counter += 1;
            let sid = format!("vdd_{supply_counter}");
            let nid = format!("vdd_{supply_counter}");
            components.push(Component {
                id: sid.clone(),
                kind: ComponentKind::Vdd,
                gx: 0,
                gy: 0,
                rot: 0,
                flip: false,
                label_tex: r"V_{\mathrm{DD}}".into(),
                label_offset: None,
                port_side: PortSide::Free,
                port_dir: Default::default(),
                params: BTreeMap::new(),
                block_pins: Vec::new(),
                locked: false,
                nest: Default::default(),
            });
            raw_nets.insert(
                nid,
                vec![PinRef::new(comp_id, pin_name), PinRef::new(sid, "p")],
            );
        } else {
            raw_nets
                .entry(net_name.to_string())
                .or_default()
                .push(PinRef::new(comp_id, pin_name));
        }
    };

    for (line_idx, line) in lines.iter().enumerate() {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let head = toks[0];
        let head_lower = head.to_ascii_lowercase();

        if head_lower == ".subckt" && toks.len() >= 3 {
            for &p in &toks[2..] {
                if !p.contains('=') && !is_gnd_name(p) && !is_vdd_name(p) {
                    subckt_ports.push(p.to_string());
                }
            }
            continue;
        }
        if head.starts_with('.') {
            continue;
        }
        // Skip SPICE title line if line 0 doesn't look like a valid element (e.g. "CMOS Inverter Test")
        let first_ch = head.chars().next().unwrap_or(' ').to_ascii_uppercase();
        if line_idx == 0
            && !matches!(
                first_ch,
                'M' | 'Q' | 'R' | 'C' | 'L' | 'D' | 'V' | 'I' | 'E' | 'G' | 'S' | 'X'
            )
        {
            continue;
        }

        let id = head.to_string();
        match first_ch {
            'M' if toks.len() >= 6 => {
                // M<id> drain gate source bulk model [params...]
                let (nd, ng, ns, nb, model) = (toks[1], toks[2], toks[3], toks[4], toks[5]);
                let ml = model.to_ascii_lowercase();
                let is_pmos = ml.contains('p') && !ml.contains("npn");
                let explicit_bulk = !is_gnd_name(nb) && !is_vdd_name(nb) && nb != ns;
                let kind = match (is_pmos, explicit_bulk) {
                    (true, true) => ComponentKind::Pmos4,
                    (true, false) => ComponentKind::Pmos,
                    (false, true) => ComponentKind::Nmos4,
                    (false, false) => ComponentKind::Nmos,
                };
                let mut params = parse_kv_params(&toks[6..]);
                params.insert("model".into(), model.to_string());
                components.push(Component {
                    id: id.clone(),
                    kind,
                    gx: 0,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: tex_for_inst(&id),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params,
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                });
                attach_pin(&id, "d", nd, &mut components, &mut raw_nets);
                attach_pin(&id, "g", ng, &mut components, &mut raw_nets);
                attach_pin(&id, "s", ns, &mut components, &mut raw_nets);
                if explicit_bulk {
                    attach_pin(&id, "b", nb, &mut components, &mut raw_nets);
                }
            }
            'Q' if toks.len() >= 5 => {
                // Q<id> collector base emitter model
                let (nc, nb, ne, model) = (toks[1], toks[2], toks[3], toks[4]);
                let kind = if model.to_ascii_lowercase().contains("pnp") {
                    ComponentKind::Pnp
                } else {
                    ComponentKind::Npn
                };
                components.push(Component {
                    id: id.clone(),
                    kind,
                    gx: 0,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: tex_for_inst(&id),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: parse_kv_params(&toks[5..]),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                });
                attach_pin(&id, "c", nc, &mut components, &mut raw_nets);
                attach_pin(&id, "b", nb, &mut components, &mut raw_nets);
                attach_pin(&id, "e", ne, &mut components, &mut raw_nets);
            }
            'R' | 'C' | 'L' | 'V' | 'I' | 'S' if toks.len() >= 3 => {
                let (np, nn) = (toks[1], toks[2]);
                let rest_joined = toks[3..].join(" ").to_ascii_lowercase();
                let kind = match first_ch {
                    'R' => ComponentKind::Resistor,
                    'C' => ComponentKind::Capacitor,
                    'L' => ComponentKind::Inductor,
                    'I' => ComponentKind::ISource,
                    'S' => ComponentKind::Switch,
                    _ => {
                        if rest_joined.contains("sin(") {
                            ComponentKind::SinVSource
                        } else if rest_joined.contains("pulse(") {
                            ComponentKind::PulseVSource
                        } else {
                            ComponentKind::VSource
                        }
                    }
                };
                let mut params = parse_kv_params(&toks[3..]);
                if let Some(&val) = toks.get(3)
                    && !val.contains('=')
                {
                    params.insert("value".into(), val.to_string());
                }
                components.push(Component {
                    id: id.clone(),
                    kind,
                    gx: 0,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: tex_for_inst(&id),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params,
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                });
                attach_pin(&id, "p", np, &mut components, &mut raw_nets);
                attach_pin(&id, "n", nn, &mut components, &mut raw_nets);
            }
            'D' if toks.len() >= 3 => {
                let (na, nk) = (toks[1], toks[2]);
                let model = toks.get(3).copied().unwrap_or("").to_ascii_lowercase();
                let kind = if model.contains("zener") {
                    ComponentKind::Zener
                } else if model.contains("schottky") {
                    ComponentKind::Schottky
                } else if model.contains("led") {
                    ComponentKind::Led
                } else {
                    ComponentKind::Diode
                };
                components.push(Component {
                    id: id.clone(),
                    kind,
                    gx: 0,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: tex_for_inst(&id),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                });
                attach_pin(&id, "a", na, &mut components, &mut raw_nets);
                attach_pin(&id, "k", nk, &mut components, &mut raw_nets);
            }
            'E' | 'G' if toks.len() >= 3 => {
                let (np, nn) = (toks[1], toks[2]);
                let kind = if first_ch == 'E' {
                    ComponentKind::DepVSource
                } else {
                    ComponentKind::DepISource
                };
                components.push(Component {
                    id: id.clone(),
                    kind,
                    gx: 0,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: tex_for_inst(&id),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                });
                attach_pin(&id, "p", np, &mut components, &mut raw_nets);
                attach_pin(&id, "n", nn, &mut components, &mut raw_nets);
            }
            'X' if toks.len() >= 4 => {
                // X<id> n1 n2 ... subckt_name [params...]
                let non_kv: Vec<&str> = toks[1..]
                    .iter()
                    .copied()
                    .take_while(|t| !t.contains('='))
                    .collect();
                if non_kv.len() >= 3 {
                    let subckt = non_kv.last().unwrap().to_ascii_lowercase();
                    let pin_nets = &non_kv[..non_kv.len() - 1];
                    let (kind, pin_names): (ComponentKind, &[&str]) = if subckt.contains("comp") {
                        (ComponentKind::Comparator, &["in_p", "in_n", "out"])
                    } else if subckt.contains("opamp") {
                        (ComponentKind::OpAmp, &["in_p", "in_n", "out"])
                    } else if subckt.contains("nand") {
                        (ComponentKind::Nand, &["a", "b", "y"])
                    } else if subckt.contains("nor") {
                        (ComponentKind::Nor, &["a", "b", "y"])
                    } else if subckt.contains("xor") {
                        (ComponentKind::Xor, &["a", "b", "y"])
                    } else if subckt.contains("and") {
                        (ComponentKind::And, &["a", "b", "y"])
                    } else if subckt.contains("or") {
                        (ComponentKind::Or, &["a", "b", "y"])
                    } else if subckt.contains("schmitt") {
                        (ComponentKind::Schmitt, &["in", "out"])
                    } else if subckt.contains("inv") || subckt.contains("not") {
                        (ComponentKind::Not, &["in", "out"])
                    } else if subckt.contains("buf") {
                        (ComponentKind::Buffer, &["in", "out"])
                    } else {
                        continue;
                    };
                    components.push(Component {
                        id: id.clone(),
                        kind,
                        gx: 0,
                        gy: 0,
                        rot: 0,
                        flip: false,
                        label_tex: tex_for_inst(&id),
                        label_offset: None,
                        port_side: PortSide::Free,
                        port_dir: Default::default(),
                        params: BTreeMap::new(),
                        block_pins: Vec::new(),
                        locked: false,
                        nest: Default::default(),
                    });
                    for (pn, net_name) in pin_names.iter().zip(pin_nets.iter()) {
                        attach_pin(&id, pn, net_name, &mut components, &mut raw_nets);
                    }
                }
            }
            _ => {}
        }
    }

    if components.is_empty() {
        return Err("No recognized SPICE components found in netlist".into());
    }

    // Create Port symbols for explicit `.subckt` ports (or dangling single-pin signal nets)
    let mut added_ports: BTreeSet<String> = BTreeSet::new();
    for (idx, pname) in subckt_ports.iter().enumerate() {
        if raw_nets.contains_key(pname) && added_ports.insert(pname.clone()) {
            let pid = format!("port_{pname}");
            let side = if idx == 0 {
                PortSide::Left
            } else if idx + 1 == subckt_ports.len() {
                PortSide::Right
            } else {
                PortSide::Free
            };
            components.push(Component {
                id: pid.clone(),
                kind: ComponentKind::Port,
                gx: 0,
                gy: 0,
                rot: 0,
                flip: false,
                label_tex: pname.clone(),
                label_offset: None,
                port_side: side,
                port_dir: Default::default(),
                params: BTreeMap::new(),
                block_pins: Vec::new(),
                locked: false,
                nest: Default::default(),
            });
            raw_nets
                .entry(pname.clone())
                .or_default()
                .push(PinRef::new(pid, "p"));
        }
    }

    // Deduplicate single-pin non-supply nets by attaching a Port marker so they stay visible
    let single_nets: Vec<String> = raw_nets
        .iter()
        .filter(|(n, pins)| {
            pins.len() == 1
                && !n.starts_with("gnd_")
                && !n.starts_with("vdd_")
                && !added_ports.contains(*n)
        })
        .map(|(n, _)| n.clone())
        .collect();
    for nname in single_nets {
        let pid = format!("port_{nname}");
        components.push(Component {
            id: pid.clone(),
            kind: ComponentKind::Port,
            gx: 0,
            gy: 0,
            rot: 0,
            flip: false,
            label_tex: nname.clone(),
            label_offset: None,
            port_side: PortSide::Free,
            port_dir: Default::default(),
            params: BTreeMap::new(),
            block_pins: Vec::new(),
            locked: false,
            nest: Default::default(),
        });
        raw_nets
            .entry(nname)
            .or_default()
            .push(PinRef::new(pid, "p"));
    }

    let nets: Vec<Net> = raw_nets
        .into_iter()
        .filter(|(_, pins)| pins.len() >= 2)
        .map(|(nname, pins)| Net {
            id: format!("n_{nname}"),
            name: nname.clone(),
            label_tex: if nname.starts_with("gnd_") || nname.starts_with("vdd_") {
                None
            } else {
                Some(nname)
            },
            pins,
            bus: None,
            waypoints: Vec::new(),
            pinned_route: None,
            label_only: false,
            draw: Default::default(),
            cuts: Vec::new(),
        })
        .collect();

    let mut schem = Schematic {
        name: name.to_string(),
        slug: slug.to_string(),
        components,
        nets,
        probes: Vec::new(),
        annotations: Vec::new(),
        options: RenderOptions::default(),
    };
    auto_place(&mut schem);
    Ok(schem)
}

fn sanitize_spice_ident(raw: &str, fallback: &str) -> String {
    let s: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

fn spice_inst_name(id: &str, prefix: char) -> String {
    let clean = sanitize_spice_ident(id, "1");
    if clean
        .chars()
        .next()
        .is_some_and(|ch| ch.eq_ignore_ascii_case(&prefix))
    {
        clean
    } else {
        format!("{prefix}{clean}")
    }
}

/// Export a [`Schematic`] to a standard SPICE netlist (`.sp` / `.cir`), suitable for simulation
/// in ngspice/xyce and lossless round-tripping back through [`import_spice`].
pub fn export_spice(schem: &Schematic) -> String {
    use std::fmt::Write as _;
    // Expanded modules are exported like collapsed ones: one `.subckt` per module with contents.
    let mut flat = schem.clone();
    let mut expanded: Vec<(usize, String)> = flat
        .components
        .iter()
        .filter(|c| c.nest.expanded)
        .map(|c| (crate::hier::ancestors(&flat, &c.id).len(), c.id.clone()))
        .collect();
    expanded.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (_, id) in expanded {
        crate::hier::collapse(&mut flat, &id);
    }
    let mut out = String::new();
    let _ = writeln!(out, "* {} (exported by schem)", schem.name);
    let mut defs = String::new();
    let mut seen = std::collections::BTreeSet::new();
    subckt_defs(&flat, &mut defs, &mut seen);
    out.push_str(&defs);
    netlist_lines(&flat, &mut out);
    out.push_str(".end\n");
    out
}

/// Name of the `.subckt` a module instantiates.
fn subckt_name(c: &crate::ir::Component) -> String {
    c.params
        .get("subckt")
        .or_else(|| c.params.get("model"))
        .cloned()
        .unwrap_or_else(|| {
            if c.nest.sub.is_some() {
                sanitize_spice_ident(&c.id, "sub")
            } else {
                format!("{:?}", c.kind).to_ascii_lowercase()
            }
        })
}

/// `.subckt` definitions for every module with stored contents (nested ones first).
fn subckt_defs(schem: &Schematic, out: &mut String, seen: &mut std::collections::BTreeSet<String>) {
    use std::fmt::Write as _;
    for c in &schem.components {
        let Some(sub) = &c.nest.sub else {
            continue;
        };
        let name = subckt_name(c);
        if !seen.insert(name.clone()) {
            continue;
        }
        let mut inner = Schematic {
            name: name.clone(),
            slug: name.clone(),
            components: sub.components.clone(),
            nets: sub.nets.clone(),
            probes: Vec::new(),
            annotations: Vec::new(),
            options: schem.options.clone(),
        };
        // Nets on a boundary port are named after the module pin.
        let pins: Vec<String> = crate::symbols::component_local_pin_offsets(c)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        for n in inner.nets.iter_mut() {
            if let Some(p) = n.pins.iter().find_map(|pr| {
                pins.iter()
                    .find(|p| pr.comp == crate::hier::port_id(&c.id, p) || pr.comp == **p)
                    .cloned()
            }) {
                n.name = p;
            }
        }
        subckt_defs(&inner, out, seen);
        let ports: Vec<String> = pins.iter().map(|p| sanitize_spice_ident(p, "p")).collect();
        let _ = writeln!(out, ".subckt {name} {}", ports.join(" "));
        netlist_lines(&inner, out);
        let _ = writeln!(out, ".ends {name}");
    }
}

/// Device lines of one netlist level (no header / `.end`).
fn netlist_lines(schem: &Schematic, out: &mut String) {
    use std::fmt::Write as _;

    let mut net_node: BTreeMap<String, String> = BTreeMap::new();
    for net in &schem.nets {
        let has_gnd = net.pins.iter().any(|pr| {
            schem
                .component(&pr.comp)
                .is_some_and(|c| c.kind == ComponentKind::Gnd)
        });
        let has_vdd = net.pins.iter().any(|pr| {
            schem
                .component(&pr.comp)
                .is_some_and(|c| c.kind == ComponentKind::Vdd)
        });
        let node = if has_gnd {
            "0".to_string()
        } else if has_vdd {
            "vdd".to_string()
        } else {
            sanitize_spice_ident(&net.name, &net.id)
        };
        net_node.insert(net.id.clone(), node);
    }

    let node_for = |comp: &str, pin: &str| -> String {
        schem
            .net_for_pin(comp, pin)
            .and_then(|n| net_node.get(&n.id))
            .cloned()
            .unwrap_or_else(|| format!("nc_{comp}_{pin}"))
    };

    let ports: Vec<String> = schem
        .components
        .iter()
        .filter(|c| c.kind == ComponentKind::Port)
        .map(|c| node_for(&c.id, "p"))
        .collect();
    if !ports.is_empty() {
        let _ = writeln!(out, "* Ports: {}", ports.join(" "));
    }

    for c in &schem.components {
        if c.kind.is_supply() || c.kind.is_port() {
            continue;
        }
        let extra_params = |keys_skip: &[&str]| -> String {
            let mut parts = Vec::new();
            for (k, v) in &c.params {
                if !keys_skip.iter().any(|s| s.eq_ignore_ascii_case(k)) {
                    parts.push(format!("{k}={v}"));
                }
            }
            if parts.is_empty() {
                String::new()
            } else {
                format!(" {}", parts.join(" "))
            }
        };

        match c.kind {
            ComponentKind::Nmos
            | ComponentKind::Nmos4
            | ComponentKind::Pmos
            | ComponentKind::Pmos4 => {
                let is_pmos = matches!(c.kind, ComponentKind::Pmos | ComponentKind::Pmos4);
                let name = spice_inst_name(&c.id, 'M');
                let d = node_for(&c.id, "d");
                let g = node_for(&c.id, "g");
                let s = node_for(&c.id, "s");
                let b = if matches!(c.kind, ComponentKind::Nmos4 | ComponentKind::Pmos4) {
                    node_for(&c.id, "b")
                } else if is_pmos {
                    "vdd".to_string()
                } else {
                    "0".to_string()
                };
                let model = c
                    .params
                    .get("model")
                    .cloned()
                    .unwrap_or_else(|| if is_pmos { "pmos" } else { "nmos" }.to_string());
                let w = c
                    .params
                    .get("W")
                    .or_else(|| c.params.get("w"))
                    .map(|v| format!(" W={v}"))
                    .unwrap_or_default();
                let l = c
                    .params
                    .get("L")
                    .or_else(|| c.params.get("l"))
                    .map(|v| format!(" L={v}"))
                    .unwrap_or_default();
                let rest = extra_params(&["model", "W", "w", "L", "l"]);
                let _ = writeln!(out, "{name} {d} {g} {s} {b} {model}{w}{l}{rest}");
            }
            ComponentKind::Npn | ComponentKind::Pnp => {
                let name = spice_inst_name(&c.id, 'Q');
                let model = c.params.get("model").cloned().unwrap_or_else(|| {
                    if c.kind == ComponentKind::Pnp {
                        "pnp"
                    } else {
                        "npn"
                    }
                    .into()
                });
                let _ = writeln!(
                    out,
                    "{name} {} {} {} {model}{}",
                    node_for(&c.id, "c"),
                    node_for(&c.id, "b"),
                    node_for(&c.id, "e"),
                    extra_params(&["model"]),
                );
            }
            ComponentKind::Resistor => {
                let name = spice_inst_name(&c.id, 'R');
                let val = c
                    .params
                    .get("value")
                    .cloned()
                    .unwrap_or_else(|| "1k".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} {val}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["value"]),
                );
            }
            ComponentKind::Capacitor => {
                let name = spice_inst_name(&c.id, 'C');
                let val = c
                    .params
                    .get("value")
                    .cloned()
                    .unwrap_or_else(|| "1p".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} {val}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["value"]),
                );
            }
            ComponentKind::Inductor => {
                let name = spice_inst_name(&c.id, 'L');
                let val = c
                    .params
                    .get("value")
                    .cloned()
                    .unwrap_or_else(|| "1n".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} {val}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["value"]),
                );
            }
            ComponentKind::Diode
            | ComponentKind::Zener
            | ComponentKind::Schottky
            | ComponentKind::Led => {
                let name = spice_inst_name(&c.id, 'D');
                let model = c
                    .params
                    .get("model")
                    .cloned()
                    .unwrap_or_else(|| format!("{:?}", c.kind).to_ascii_lowercase());
                let _ = writeln!(
                    out,
                    "{name} {} {} {model}{}",
                    node_for(&c.id, "a"),
                    node_for(&c.id, "k"),
                    extra_params(&["model"]),
                );
            }
            k if k.is_vsource_like() => {
                let name = spice_inst_name(&c.id, 'V');
                let val = c
                    .params
                    .get("value")
                    .cloned()
                    .unwrap_or_else(|| "0.9".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} {val}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["value"]),
                );
            }
            k if k.is_isource_like() => {
                let name = spice_inst_name(&c.id, 'I');
                let val = c
                    .params
                    .get("value")
                    .cloned()
                    .unwrap_or_else(|| "10u".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} {val}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["value"]),
                );
            }
            ComponentKind::Switch => {
                let name = spice_inst_name(&c.id, 'S');
                let model = c
                    .params
                    .get("model")
                    .cloned()
                    .unwrap_or_else(|| "sw".into());
                let _ = writeln!(
                    out,
                    "{name} {} {} nc_ctrl 0 {model}{}",
                    node_for(&c.id, "p"),
                    node_for(&c.id, "n"),
                    extra_params(&["model"]),
                );
            }
            _ => {
                let name = spice_inst_name(&c.id, 'X');
                let pins = crate::symbols::component_local_pin_offsets(c);
                let nodes: Vec<String> = pins
                    .iter()
                    .map(|(pname, _)| node_for(&c.id, pname))
                    .collect();
                let subckt = subckt_name(c);
                let _ = writeln!(
                    out,
                    "{name} {} {subckt}{}",
                    nodes.join(" "),
                    extra_params(&["subckt", "model"]),
                );
            }
        }
    }
}
