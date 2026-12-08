//! Nested modules. A `module` component either hides its contents (`nest.sub`, drawn as a box
//! with pins) or is **expanded**: its parts then live in the top-level lists like any other part,
//! tagged with `nest.parent` and in absolute coordinates, inside a dashed frame (`nest.frame`).
//!
//! While expanded, each module pin is a *boundary port*: a child `port` component with id
//! `"{module}/{pin}"` sitting on the frame, at the same grid point as the module pin
//! (`nest.pin_at`). The outer net ends on `module.pin`, the inner net on the port, and the two
//! wires meet on the frame.
//!
//! [`sync`] runs after every edit and keeps this consistent:
//! - a part belongs to the innermost expanded frame its centre lies in, so moving or adding parts
//!   into or out of a frame moves them into or out of that module;
//! - a net with pins both inside and outside a module is split at the frame: the inside keeps a
//!   net of its own that ends on a boundary port (created on the side facing the outside pins),
//!   the outside connects to the matching module pin;
//! - boundary ports slide along their side of the frame to line up with what they connect to.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{
    BlockPin, Component, ComponentKind, GridPoint, Net, NetDraw, PinRef, PortDir, PortSide,
    Schematic, SubCircuit,
};

/// Free cells kept between a module's contents and its frame.
pub const FRAME_MARGIN: i32 = 2;

/// Id of the boundary port that stands for pin `pin` of module `module`.
pub fn port_id(module: &str, pin: &str) -> String {
    format!("{module}/{pin}")
}

/// Module pin a boundary port stands for (`"M/a"` → `"a"`).
pub fn pin_of_port(module: &str, port: &str) -> String {
    port.strip_prefix(&format!("{module}/"))
        .unwrap_or(port)
        .to_string()
}

/// A port drawn on the frame of an expanded module.
pub fn is_boundary_port(c: &Component) -> bool {
    c.kind == ComponentKind::Port && c.nest.parent.is_some()
}

pub fn is_expanded_module(c: &Component) -> bool {
    c.kind == ComponentKind::Module && c.nest.expanded
}

/// Expanded modules `id` sits inside, innermost first.
pub fn ancestors(schem: &Schematic, id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = schem.component(id).and_then(|c| c.nest.parent.clone());
    while let Some(p) = cur {
        if out.contains(&p) || out.len() > 32 {
            break;
        }
        cur = schem.component(&p).and_then(|c| c.nest.parent.clone());
        out.push(p);
    }
    out
}

/// Ids of every part drawn inside module `m` (at any depth).
pub fn descendants(schem: &Schematic, m: &str) -> BTreeSet<String> {
    schem
        .components
        .iter()
        .filter(|c| c.id != m && ancestors(schem, &c.id).iter().any(|a| a == m))
        .map(|c| c.id.clone())
        .collect()
}

/// Does the pin of a boundary port and the module pin it stands for form a pair (same point, two
/// nets on purpose)?
pub fn is_boundary_pair(schem: &Schematic, a: &PinRef, b: &PinRef) -> bool {
    let one = |m: &PinRef, p: &PinRef| {
        schem.component(&m.comp).is_some_and(is_expanded_module)
            && p.comp == port_id(&m.comp, &m.pin)
    };
    one(a, b) || one(b, a)
}

fn shift_component(c: &mut Component, dx: i32, dy: i32) {
    c.gx += dx;
    c.gy += dy;
    if let Some(f) = &mut c.nest.frame {
        f[0] += dx;
        f[2] += dx;
        f[1] += dy;
        f[3] += dy;
    }
    for p in c.nest.pin_at.values_mut() {
        p.x += dx;
        p.y += dy;
    }
}

/// Move `m` and everything drawn inside it, with the waypoints of nets that live entirely inside.
pub fn shift_subtree(schem: &mut Schematic, m: &str, dx: i32, dy: i32) {
    if dx == 0 && dy == 0 {
        return;
    }
    let mut ids = descendants(schem, m);
    ids.insert(m.to_string());
    for c in schem.components.iter_mut().filter(|c| ids.contains(&c.id)) {
        shift_component(c, dx, dy);
    }
    for n in schem.nets.iter_mut() {
        if !n.pins.is_empty() && n.pins.iter().all(|p| ids.contains(&p.comp)) {
            for w in n.waypoints.iter_mut() {
                w.x += dx;
                w.y += dy;
            }
            n.pinned_route = None;
        }
    }
}

/// Rectangle `[x0, y0, x1, y1]` a part covers (frames for expanded modules, the pin point for
/// markers).
pub fn rect_of(c: &Component) -> [i32; 4] {
    if let Some(f) = c.nest.frame.filter(|_| c.nest.expanded) {
        return f;
    }
    let (w, h) = c.footprint();
    [c.gx, c.gy, c.gx + w, c.gy + h]
}

/// Point that decides which frame a part belongs to.
fn anchor(c: &Component) -> (f32, f32) {
    let r = rect_of(c);
    ((r[0] + r[2]) as f32 * 0.5, (r[1] + r[3]) as f32 * 0.5)
}

/// Shrink-wrap the frame of expanded module `m` around its contents (plus [`FRAME_MARGIN`]).
pub fn fit_frame(schem: &mut Schematic, m: &str) {
    let ids = descendants(schem, m);
    let mut bb: Option<[i32; 4]> = None;
    for c in schem.components.iter().filter(|c| ids.contains(&c.id)) {
        if is_boundary_port(c) && c.nest.parent.as_deref() == Some(m) {
            continue;
        }
        let r = rect_of(c);
        bb = Some(match bb {
            None => r,
            Some(b) => [
                b[0].min(r[0]),
                b[1].min(r[1]),
                b[2].max(r[2]),
                b[3].max(r[3]),
            ],
        });
    }
    let Some(c) = schem.component_mut(m) else {
        return;
    };
    let f = match bb {
        Some(b) => [
            b[0] - FRAME_MARGIN,
            b[1] - FRAME_MARGIN,
            (b[2] + FRAME_MARGIN).max(b[0] - FRAME_MARGIN + 6),
            (b[3] + FRAME_MARGIN).max(b[1] - FRAME_MARGIN + 4),
        ],
        None => c.nest.frame.unwrap_or([c.gx, c.gy, c.gx + 8, c.gy + 6]),
    };
    c.nest.frame = Some(f);
    c.gx = f[0];
    c.gy = f[1];
    sync(schem);
}

/// Expand module `id` in place: its contents appear inside a dashed frame at the module's
/// position, and parts to the right of / below it move aside to make room.
pub fn expand(schem: &mut Schematic, id: &str) -> bool {
    let Some(idx) = schem.components.iter().position(|c| c.id == id) else {
        return false;
    };
    if schem.components[idx].kind != ComponentKind::Module || schem.components[idx].nest.expanded {
        return false;
    }
    let (w0, h0) = schem.components[idx].footprint();
    let (ox, oy) = (schem.components[idx].gx, schem.components[idx].gy);
    let sub = schem.components[idx]
        .nest
        .sub
        .take()
        .map(|b| *b)
        .unwrap_or_default();

    // Frame size: stored, else around the contents, else a small empty box.
    let (mut w, mut h) = (sub.size[0], sub.size[1]);
    if w <= 0 || h <= 0 {
        let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for c in sub
            .components
            .iter()
            .filter(|c| c.kind != ComponentKind::Port)
        {
            let r = rect_of(c);
            bb = [
                bb[0].min(r[0]),
                bb[1].min(r[1]),
                bb[2].max(r[2]),
                bb[3].max(r[3]),
            ];
        }
        if bb[0] == i32::MAX {
            (w, h) = (w0.max(8), h0.max(6));
        } else {
            (w, h) = (bb[2] + FRAME_MARGIN, bb[3] + FRAME_MARGIN);
        }
    }
    let _ = (w0, h0);
    make_room(schem, id, [ox, oy, ox + w, oy + h]);

    let c = &mut schem.components[idx];
    c.nest.expanded = true;
    c.nest.frame = Some([ox, oy, ox + w, oy + h]);
    let ids: BTreeSet<String> = schem.components.iter().map(|c| c.id.clone()).collect();
    for mut sc in sub.components {
        if ids.contains(&sc.id) {
            continue;
        }
        shift_component(&mut sc, ox, oy);
        if sc.nest.parent.is_none() {
            sc.nest.parent = Some(id.to_string());
        }
        schem.components.push(sc);
    }
    for mut n in sub.nets {
        for wp in n.waypoints.iter_mut() {
            wp.x += ox;
            wp.y += oy;
        }
        n.pinned_route = None;
        if schem.net(&n.id).is_some() {
            n.id = unique_net_id(schem, &format!("{id}/{}", n.id));
        }
        schem.nets.push(n);
    }
    ensure_ports(schem, id);
    sync(schem);
    true
}

/// Push parts that the frame `f` of module `m` now covers out of the way (right, then down), and
/// grow enclosing frames to fit, level by level up the hierarchy.
fn make_room(schem: &mut Schematic, m: &str, f: [i32; 4]) {
    let overlaps = |r: [i32; 4], f: [i32; 4]| {
        r[0] <= f[2] + 1 && r[2] >= f[0] - 1 && r[1] <= f[3] + 1 && r[3] >= f[1] - 1
    };
    let mut item = m.to_string();
    let mut f = f;
    for _ in 0..32 {
        let level = schem.component(&item).and_then(|c| c.nest.parent.clone());
        let mut skip = descendants(schem, &item);
        skip.insert(item.clone());
        skip.insert(m.to_string());
        let units = |schem: &Schematic| -> Vec<(String, [i32; 4])> {
            schem
                .components
                .iter()
                .filter(|c| c.nest.parent == level && !skip.contains(&c.id) && !is_boundary_port(c))
                .map(|c| (c.id.clone(), rect_of(c)))
                .collect()
        };
        // Right: everything from the leftmost overlapping part to the right of the frame origin.
        let hit: Vec<[i32; 4]> = units(schem)
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| overlaps(*r, f) && r[0] > f[0])
            .collect();
        if let Some(x_from) = hit.iter().map(|r| r[0]).min() {
            let dx = hit
                .iter()
                .map(|r| f[2] + 2 - r[0])
                .max()
                .unwrap_or(0)
                .max(0);
            for (id, r) in units(schem) {
                if r[0] >= x_from {
                    shift_subtree(schem, &id, dx, 0);
                }
            }
        }
        // Down: what still overlaps.
        let hit: Vec<[i32; 4]> = units(schem)
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| overlaps(*r, f))
            .collect();
        if let Some(y_from) = hit.iter().map(|r| r[1]).min() {
            let dy = hit
                .iter()
                .map(|r| f[3] + 2 - r[1])
                .max()
                .unwrap_or(0)
                .max(0);
            for (id, r) in units(schem) {
                if r[1] >= y_from {
                    shift_subtree(schem, &id, 0, dy);
                }
            }
        }
        // The enclosing frame grows to hold the (possibly larger) contents.
        let Some(parent) = level else {
            break;
        };
        let Some(pf) = schem.component(&parent).and_then(|c| c.nest.frame) else {
            break;
        };
        let mut bb = pf;
        for c in schem
            .components
            .iter()
            .filter(|c| c.nest.parent.as_deref() == Some(&parent))
        {
            if is_boundary_port(c) {
                continue;
            }
            let r = rect_of(c);
            bb = [
                bb[0].min(r[0] - FRAME_MARGIN),
                bb[1].min(r[1] - FRAME_MARGIN),
                bb[2].max(r[2] + FRAME_MARGIN),
                bb[3].max(r[3] + FRAME_MARGIN),
            ];
        }
        if bb == pf {
            break;
        }
        if let Some(c) = schem.component_mut(&parent) {
            c.nest.frame = Some(bb);
            c.gx = bb[0];
            c.gy = bb[1];
        }
        item = parent;
        f = bb;
    }
}

/// Re-point everything that names module `old` to `new` (children, boundary ports, stored
/// contents). Call after the module component itself was renamed.
pub fn rename_module(schem: &mut Schematic, old: &str, new: &str) {
    let prefix = format!("{old}/");
    let rename =
        |id: &str| -> Option<String> { id.strip_prefix(&prefix).map(|rest| port_id(new, rest)) };
    for c in schem.components.iter_mut() {
        if c.nest.parent.as_deref() == Some(old) {
            c.nest.parent = Some(new.to_string());
        }
        // Parts named after the module (`old/…`) follow the new name.
        if let Some(n) = rename(&c.id) {
            c.id = n;
        }
        if let Some(n) = c.nest.parent.as_deref().and_then(&rename) {
            c.nest.parent = Some(n);
        }
        if c.id == new
            && let Some(sub) = c.nest.sub.as_mut()
        {
            {
                for sc in sub.components.iter_mut() {
                    if let Some(n) = rename(&sc.id) {
                        sc.id = n;
                    }
                }
                for n in sub.nets.iter_mut() {
                    for p in n.pins.iter_mut() {
                        if let Some(r) = rename(&p.comp) {
                            p.comp = r;
                        }
                    }
                }
            }
        }
    }
    for n in schem.nets.iter_mut() {
        for p in n.pins.iter_mut() {
            if let Some(r) = rename(&p.comp) {
                p.comp = r;
            }
        }
    }
    for p in schem.probes.iter_mut() {
        match &mut p.kind {
            crate::ir::ProbeKind::Current { comp_id, .. }
            | crate::ir::ProbeKind::ComponentState { comp_id, .. } => {
                if let Some(r) = rename(comp_id) {
                    *comp_id = r;
                }
            }
            crate::ir::ProbeKind::Voltage { .. } => {}
        }
    }
}

/// Auto-place the contents of module `id` on their own (its ports stay on their sides), then
/// show it expanded with a frame fitted to the result.
pub fn autoplace_module(schem: &mut Schematic, id: &str) -> bool {
    if schem
        .component(id)
        .is_none_or(|c| c.kind != ComponentKind::Module)
    {
        return false;
    }
    if schem.component(id).is_some_and(is_expanded_module) {
        collapse(schem, id);
    }
    let Some(sub) = schem.component_mut(id).and_then(|c| c.nest.sub.take()) else {
        return false;
    };
    let mut inner = Schematic {
        name: id.to_string(),
        slug: id.to_string(),
        components: sub.components,
        nets: sub.nets,
        probes: Vec::new(),
        annotations: Vec::new(),
        options: schem.options.clone(),
    };
    for c in inner.components.iter_mut() {
        if c.kind == ComponentKind::Port && c.port_side == PortSide::Free {
            c.port_side = PortSide::Left;
        }
    }
    crate::placer::auto_place(&mut inner);
    // Contents start at the frame margin; ports are put back on the frame by `sync`.
    let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for c in inner
        .components
        .iter()
        .filter(|c| c.kind != ComponentKind::Port)
    {
        let r = rect_of(c);
        bb = [
            bb[0].min(r[0]),
            bb[1].min(r[1]),
            bb[2].max(r[2]),
            bb[3].max(r[3]),
        ];
    }
    if bb[0] == i32::MAX {
        bb = [0, 0, 4, 2];
    }
    let (dx, dy) = (FRAME_MARGIN + 1 - bb[0], FRAME_MARGIN - bb[1]);
    for c in inner.components.iter_mut() {
        shift_component(c, dx, dy);
    }
    for n in inner.nets.iter_mut() {
        for w in n.waypoints.iter_mut() {
            w.x += dx;
            w.y += dy;
        }
    }
    let size = [
        bb[2] - bb[0] + 2 * FRAME_MARGIN + 2,
        bb[3] - bb[1] + 2 * FRAME_MARGIN,
    ];
    if let Some(c) = schem.component_mut(id) {
        c.nest.sub = Some(Box::new(SubCircuit {
            components: inner.components,
            nets: inner.nets,
            size,
        }));
    }
    expand(schem, id)
}

/// Collapse expanded module `id` back into a box; its contents are kept in `nest.sub`.
pub fn collapse(schem: &mut Schematic, id: &str) -> bool {
    let Some(m) = schem.component(id).cloned() else {
        return false;
    };
    if !is_expanded_module(&m) {
        return false;
    }
    let f = m.nest.frame.unwrap_or([m.gx, m.gy, m.gx + 8, m.gy + 6]);
    let ids = descendants(schem, id);

    // Keep the pin order of the frame on the collapsed box.
    let mut pins = m.block_pins.clone();
    pins.sort_by_key(|p| {
        let at = m
            .nest
            .pin_at
            .get(&p.name)
            .copied()
            .unwrap_or(GridPoint::new(0, 0));
        let side = match p.side {
            PortSide::Left | PortSide::Free => 0,
            PortSide::Right => 1,
            PortSide::Top => 2,
            PortSide::Bottom => 3,
        };
        (
            side,
            if matches!(p.side, PortSide::Top | PortSide::Bottom) {
                at.x
            } else {
                at.y
            },
        )
    });

    let mut sub = SubCircuit {
        size: [f[2] - f[0], f[3] - f[1]],
        ..Default::default()
    };
    let mut keep = Vec::new();
    for mut c in std::mem::take(&mut schem.components) {
        if ids.contains(&c.id) {
            shift_component(&mut c, -f[0], -f[1]);
            if c.nest.parent.as_deref() == Some(id) {
                c.nest.parent = None;
            }
            sub.components.push(c);
        } else {
            keep.push(c);
        }
    }
    schem.components = keep;
    let mut keep = Vec::new();
    for mut n in std::mem::take(&mut schem.nets) {
        if !n.pins.is_empty() && n.pins.iter().all(|p| ids.contains(&p.comp)) {
            for w in n.waypoints.iter_mut() {
                w.x -= f[0];
                w.y -= f[1];
            }
            n.pinned_route = None;
            sub.nets.push(n);
        } else {
            n.pins.retain(|p| !ids.contains(&p.comp));
            keep.push(n);
        }
    }
    schem.nets = keep;
    // Probes on hidden parts or nets would dangle.
    let probes = std::mem::take(&mut schem.probes);
    schem.probes = probes
        .into_iter()
        .filter(|p| match &p.kind {
            crate::ir::ProbeKind::Voltage { net_id } => schem.net(net_id).is_some(),
            crate::ir::ProbeKind::Current { comp_id, .. }
            | crate::ir::ProbeKind::ComponentState { comp_id, .. } => !ids.contains(comp_id),
        })
        .collect();
    if let Some(c) = schem.component_mut(id) {
        c.gx = f[0];
        c.gy = f[1];
        c.block_pins = pins;
        c.nest.expanded = false;
        c.nest.frame = None;
        c.nest.pin_at.clear();
        c.nest.sub = Some(Box::new(sub));
    }
    sync(schem);
    true
}

fn unique_net_id(schem: &Schematic, base: &str) -> String {
    if schem.net(base).is_none() {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base}_{i}"))
        .find(|c| schem.net(c).is_none())
        .unwrap()
}

/// Side of `frame` nearest to point `(x, y)` (from outside: the side facing it).
pub fn side_towards(frame: [i32; 4], x: f32, y: f32) -> PortSide {
    let [x0, y0, x1, y1] = frame.map(|v| v as f32);
    let d = [
        (x0 - x, PortSide::Left),
        (x - x1, PortSide::Right),
        (y0 - y, PortSide::Top),
        (y - y1, PortSide::Bottom),
    ];
    // Outside: the side it lies furthest beyond; inside: the closest edge (least negative).
    d.iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, s)| *s)
        .unwrap()
}

/// Every module pin has a boundary port and every boundary port a module pin.
fn ensure_ports(schem: &mut Schematic, m: &str) {
    let Some(mc) = schem.component(m).cloned() else {
        return;
    };
    let f = mc
        .nest
        .frame
        .unwrap_or([mc.gx, mc.gy, mc.gx + 8, mc.gy + 6]);
    for bp in &mc.block_pins {
        let pid = port_id(m, &bp.name);
        if schem.component(&pid).is_none() {
            let side = if bp.side == PortSide::Free {
                PortSide::Left
            } else {
                bp.side
            };
            let (gx, gy) = match side {
                PortSide::Right => (f[2], f[1] + 1),
                PortSide::Top => (f[0] + 1, f[1]),
                PortSide::Bottom => (f[0] + 1, f[3]),
                _ => (f[0], f[1] + 1),
            };
            schem
                .components
                .push(boundary_port(m, &bp.name, side, PortDir::None, gx, gy));
        }
    }
    let have: BTreeSet<String> = mc.block_pins.iter().map(|p| p.name.clone()).collect();
    let extra: Vec<(String, PortSide)> = schem
        .components
        .iter()
        .filter(|c| c.kind == ComponentKind::Port && c.nest.parent.as_deref() == Some(m))
        .map(|c| (pin_of_port(m, &c.id), c.port_side, c.gx, c.gy))
        .filter(|(n, ..)| !have.contains(n))
        .map(|(n, s, x, y)| {
            let s = if s == PortSide::Free {
                side_towards(f, x as f32, y as f32)
            } else {
                s
            };
            (n, s)
        })
        .collect();
    if let Some(c) = schem.component_mut(m) {
        for (name, side) in extra {
            c.block_pins.push(BlockPin { name, side });
        }
    }
}

fn boundary_port(m: &str, pin: &str, side: PortSide, dir: PortDir, gx: i32, gy: i32) -> Component {
    Component {
        id: port_id(m, pin),
        kind: ComponentKind::Port,
        gx,
        gy,
        rot: 0,
        flip: false,
        label_tex: pin_label_tex(pin),
        label_offset: None,
        port_side: side,
        port_dir: dir,
        params: BTreeMap::new(),
        block_pins: Vec::new(),
        locked: false,
        nest: crate::ir::Nesting {
            parent: Some(m.to_string()),
            ..Default::default()
        },
    }
}

fn pin_label_tex(pin: &str) -> String {
    if pin.chars().all(|c| c.is_ascii_alphanumeric()) {
        pin.to_string()
    } else {
        format!("\\mathrm{{{}}}", pin.replace('_', "\\_"))
    }
}

fn sanitize_pin(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() { "p".into() } else { s }
}

/// Does `pr` drive its net (an output pin or an input port)?
fn drives(schem: &Schematic, pr: &PinRef) -> bool {
    let Some(c) = schem.component(&pr.comp) else {
        return false;
    };
    if c.kind == ComponentKind::Port {
        return c.port_dir == PortDir::Input;
    }
    if c.kind.is_vsource_like() {
        return true;
    }
    crate::placer::is_output_pin(c.kind, &pr.pin)
}

/// Keep the hierarchy consistent after an edit (see the module docs).
pub fn sync(schem: &mut Schematic) {
    // Parts whose module no longer exists (or was collapsed) are top-level again.
    let expanded: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| is_expanded_module(c))
        .map(|c| c.id.clone())
        .collect();
    for c in schem.components.iter_mut() {
        if c.nest
            .parent
            .as_ref()
            .is_some_and(|p| !expanded.contains(p))
        {
            c.nest.parent = None;
        }
    }
    if expanded.is_empty() {
        return;
    }
    assign_parents(schem);
    for m in &expanded {
        ensure_ports(schem, m);
    }
    split_crossing_nets(schem);
    // Innermost first: outer boundary ports line up with inner ones that are already placed.
    let mut order: Vec<&String> = expanded.iter().collect();
    order.sort_by_key(|m| std::cmp::Reverse(ancestors(schem, m).len()));
    for m in order {
        ensure_ports(schem, m);
        place_ports(schem, m);
    }
    schem.nets.retain(|n| !n.pins.is_empty());
}

/// Each part belongs to the innermost expanded frame its centre lies strictly inside.
fn assign_parents(schem: &mut Schematic) {
    let frames: Vec<(String, [i32; 4])> = schem
        .components
        .iter()
        .filter(|c| is_expanded_module(c))
        .filter_map(|c| c.nest.frame.map(|f| (c.id.clone(), f)))
        .collect();
    let mut new_parent: Vec<(usize, Option<String>)> = Vec::new();
    for (i, c) in schem.components.iter().enumerate() {
        if is_boundary_port(c) {
            continue;
        }
        let (ax, ay) = anchor(c);
        let inner = descendants(schem, &c.id);
        let best = frames
            .iter()
            .filter(|(id, _)| *id != c.id && !inner.contains(id))
            .filter(|(_, f)| {
                f[0] as f32 <= ax - 0.5
                    && ax + 0.5 <= f[2] as f32
                    && f[1] as f32 <= ay - 0.5
                    && ay + 0.5 <= f[3] as f32
            })
            .min_by_key(|(_, f)| (f[2] - f[0]) * (f[3] - f[1]))
            .map(|(id, _)| id.clone());
        if best != c.nest.parent {
            new_parent.push((i, best));
        }
    }
    for (i, p) in new_parent {
        schem.components[i].nest.parent = p;
    }
}

/// Split every net that has pins on both sides of an expanded module's frame.
fn split_crossing_nets(schem: &mut Schematic) {
    for _ in 0..64 {
        // Deepest module a net crosses.
        let mut found: Option<(usize, String)> = None;
        'nets: for (ni, n) in schem.nets.iter().enumerate() {
            let scopes: Vec<Vec<String>> =
                n.pins.iter().map(|p| ancestors(schem, &p.comp)).collect();
            let mut mods: Vec<&String> = scopes.iter().flatten().collect();
            mods.sort_by_key(|m| std::cmp::Reverse(ancestors(schem, m).len()));
            mods.dedup();
            for m in mods {
                let inside = scopes.iter().filter(|s| s.contains(m)).count();
                if inside > 0 && inside < n.pins.len() {
                    found = Some((ni, m.clone()));
                    break 'nets;
                }
            }
        }
        let Some((ni, m)) = found else {
            return;
        };
        split_net(schem, ni, &m);
    }
}

fn split_net(schem: &mut Schematic, ni: usize, m: &str) {
    let net = schem.nets[ni].clone();
    let (inside, outside): (Vec<PinRef>, Vec<PinRef>) = net
        .pins
        .iter()
        .cloned()
        .partition(|p| ancestors(schem, &p.comp).iter().any(|a| a == m));
    if split_supply_net(schem, ni, &inside, &outside) {
        return;
    }
    let Some(mc) = schem.component(m).cloned() else {
        return;
    };
    let f = mc
        .nest
        .frame
        .unwrap_or([mc.gx, mc.gy, mc.gx + 8, mc.gy + 6]);

    // The boundary port to cross at: one already on the net, else a new one.
    let existing = inside.iter().find(|p| {
        schem
            .component(&p.comp)
            .is_some_and(|c| c.kind == ComponentKind::Port && c.nest.parent.as_deref() == Some(m))
    });
    let mut inside = inside.clone();
    let pin = match existing {
        Some(p) => pin_of_port(m, &p.comp),
        None => {
            let base = sanitize_pin(&net.name);
            let taken = |n: &str| {
                mc.block_pins.iter().any(|b| b.name == n)
                    || schem.component(&port_id(m, n)).is_some()
            };
            let name = if taken(&base) {
                (2..)
                    .map(|i| format!("{base}_{i}"))
                    .find(|n| !taken(n))
                    .unwrap()
            } else {
                base
            };
            let pts: Vec<GridPoint> = outside
                .iter()
                .filter_map(|p| {
                    schem
                        .component(&p.comp)
                        .and_then(|c| crate::symbols::pin_grid_pos(c, &p.pin))
                })
                .collect();
            let (cx, cy) = if pts.is_empty() {
                (f[0] as f32 - 1.0, (f[1] + f[3]) as f32 * 0.5)
            } else {
                (
                    pts.iter().map(|p| p.x as f32).sum::<f32>() / pts.len() as f32,
                    pts.iter().map(|p| p.y as f32).sum::<f32>() / pts.len() as f32,
                )
            };
            let side = side_towards(f, cx, cy);
            let dir = if outside.iter().any(|p| drives(schem, p)) {
                PortDir::Input
            } else if inside.iter().any(|p| drives(schem, p)) {
                PortDir::Output
            } else {
                PortDir::None
            };
            let (gx, gy) = match side {
                PortSide::Right => (f[2], cy.round() as i32),
                PortSide::Top => (cx.round() as i32, f[1]),
                PortSide::Bottom => (cx.round() as i32, f[3]),
                _ => (f[0], cy.round() as i32),
            };
            schem
                .components
                .push(boundary_port(m, &name, side, dir, gx, gy));
            if let Some(c) = schem.component_mut(m) {
                c.block_pins.push(BlockPin {
                    name: name.clone(),
                    side,
                });
                c.nest.pin_at.insert(name.clone(), GridPoint::new(gx, gy));
            }
            inside.push(PinRef {
                comp: port_id(m, &name),
                pin: "p".into(),
            });
            name
        }
    };
    let mpin = PinRef {
        comp: m.to_string(),
        pin: pin.clone(),
    };
    let other = schem
        .nets
        .iter()
        .position(|n| n.id != net.id && n.pins.contains(&mpin));
    match other {
        Some(oi) => {
            // The module pin already has an outer net: the outside pins join it.
            for p in outside {
                if !schem.nets[oi].pins.contains(&p) {
                    schem.nets[oi].pins.push(p);
                }
            }
            schem.nets[ni].pins = inside;
            schem.nets[ni].cuts.clear();
        }
        None => {
            let mut outer = outside;
            if !outer.contains(&mpin) {
                outer.push(mpin);
            }
            schem.nets[ni].pins = outer;
            schem.nets[ni].cuts.clear();
            let id = unique_net_id(schem, &format!("{m}/{}", net.name));
            schem.nets.push(Net {
                id,
                name: pin,
                label_tex: None,
                pins: inside,
                bus: None,
                waypoints: Vec::new(),
                pinned_route: None,
                label_only: false,
                draw: NetDraw::Auto,
                cuts: Vec::new(),
            });
        }
    }
}

/// Put the boundary ports of `m` on its frame: each on its side, lined up with the nearest pin it
/// connects to, at least two cells apart.
fn place_ports(schem: &mut Schematic, m: &str) {
    let Some(mc) = schem.component(m).cloned() else {
        return;
    };
    let Some(f) = mc.nest.frame else {
        return;
    };
    let ports: Vec<Component> = schem
        .components
        .iter()
        .filter(|c| c.kind == ComponentKind::Port && c.nest.parent.as_deref() == Some(m))
        .cloned()
        .collect();
    // (port id, side, wanted position along the side)
    let mut want: Vec<(String, PortSide, i32)> = Vec::new();
    for p in &ports {
        let side = match p.port_side {
            PortSide::Free => side_towards(f, p.gx as f32, p.gy as f32),
            s => s,
        };
        let horizontal_side = matches!(side, PortSide::Top | PortSide::Bottom);
        let along = |q: GridPoint| if horizontal_side { q.x } else { q.y };
        let cur = along(GridPoint::new(p.gx, p.gy));
        let pin = pin_of_port(m, &p.id);
        let mpin = PinRef {
            comp: m.to_string(),
            pin,
        };
        let pref = PinRef {
            comp: p.id.clone(),
            pin: "p".into(),
        };
        // Inner partner first, then outer.
        let partner = |net_pin: &PinRef| -> Option<i32> {
            let net = schem.nets.iter().find(|n| n.pins.contains(net_pin))?;
            net.pins
                .iter()
                .filter(|q| *q != net_pin && !is_boundary_pair(schem, q, net_pin))
                .filter_map(|q| {
                    let c = schem.component(&q.comp)?;
                    if c.kind.is_supply() || is_boundary_port(c) && q.comp == pref.comp {
                        return None;
                    }
                    crate::symbols::pin_grid_pos(c, &q.pin)
                })
                .min_by_key(|q| (along(*q) - cur).abs())
                .map(along)
        };
        // A port the user put somewhere (locked) stays there; others line up with their wires.
        let w = if p.locked {
            cur
        } else {
            partner(&pref).or_else(|| partner(&mpin)).unwrap_or(cur)
        };
        want.push((p.id.clone(), side, w));
    }
    let mut placed: BTreeMap<String, GridPoint> = BTreeMap::new();
    for side in [
        PortSide::Left,
        PortSide::Right,
        PortSide::Top,
        PortSide::Bottom,
    ] {
        let mut on: Vec<(String, i32)> = want
            .iter()
            .filter(|(_, s, _)| *s == side)
            .map(|(id, _, w)| (id.clone(), *w))
            .collect();
        if on.is_empty() {
            continue;
        }
        let (lo, hi) = if matches!(side, PortSide::Top | PortSide::Bottom) {
            (f[0] + 1, f[2] - 1)
        } else {
            (f[1] + 1, f[3] - 1)
        };
        on.sort_by_key(|(id, w)| (*w, id.clone()));
        let mut pos: Vec<i32> = Vec::with_capacity(on.len());
        for (i, (_, w)) in on.iter().enumerate() {
            let mut v = (*w).clamp(lo, hi);
            if i > 0 {
                v = v.max(pos[i - 1] + 2);
            }
            pos.push(v);
        }
        for i in (0..pos.len()).rev() {
            let cap = if i + 1 < pos.len() {
                pos[i + 1] - 2
            } else {
                hi
            };
            pos[i] = pos[i].min(cap);
        }
        for ((id, _), v) in on.into_iter().zip(pos) {
            let pt = match side {
                PortSide::Left => GridPoint::new(f[0], v),
                PortSide::Right => GridPoint::new(f[2], v),
                PortSide::Top => GridPoint::new(v, f[1]),
                _ => GridPoint::new(v, f[3]),
            };
            placed.insert(id, pt);
        }
    }
    let sides: BTreeMap<String, PortSide> =
        want.iter().map(|(id, s, _)| (id.clone(), *s)).collect();
    for c in schem.components.iter_mut() {
        if let Some(pt) = placed.get(&c.id) {
            c.gx = pt.x;
            c.gy = pt.y;
            c.port_side = sides[&c.id];
        }
    }
    if let Some(c) = schem.component_mut(m) {
        c.gx = f[0];
        c.gy = f[1];
        c.nest.pin_at.clear();
        for (id, pt) in &placed {
            c.nest.pin_at.insert(pin_of_port(m, id), *pt);
        }
        for bp in c.block_pins.iter_mut() {
            if let Some(s) = sides.get(&port_id(m, &bp.name)) {
                bp.side = *s;
            }
        }
        let have: BTreeSet<String> = placed.keys().map(|id| pin_of_port(m, id)).collect();
        c.block_pins.retain(|b| have.contains(&b.name));
    }
}

/// Module pins whose boundary port is gone lose their outer connections too.
pub fn prune_orphan_pins(schem: &mut Schematic) {
    let mut drop: Vec<PinRef> = Vec::new();
    for c in schem
        .components
        .iter()
        .filter(|c| c.kind == ComponentKind::Module)
    {
        let have: BTreeSet<&str> = c.block_pins.iter().map(|b| b.name.as_str()).collect();
        for n in &schem.nets {
            for p in &n.pins {
                if p.comp == c.id && !have.contains(p.pin.as_str()) {
                    drop.push(p.clone());
                }
            }
        }
    }
    for n in schem.nets.iter_mut() {
        n.pins.retain(|p| !drop.contains(p));
    }
}

/// Edge rules for frames: no wire runs along a frame or crosses it, except at a boundary port,
/// where the outer net may arrive from outside and the inner net leave inwards.
pub fn frame_policies(
    schem: &Schematic,
    policies: &mut BTreeMap<(GridPoint, GridPoint), crate::symbols::EdgePolicy>,
) {
    use crate::symbols::{EdgePolicy, canonical_unit_edge};
    let net_of = |comp: &str, pin: &str| schem.net_for_pin(comp, pin).map(|n| n.id.clone());
    for m in schem.components.iter().filter(|c| is_expanded_module(c)) {
        let Some(f) = m.nest.frame else {
            continue;
        };
        let ports: BTreeMap<GridPoint, (Option<String>, Option<String>)> = m
            .nest
            .pin_at
            .iter()
            .map(|(pin, pt)| (*pt, (net_of(&m.id, pin), net_of(&port_id(&m.id, pin), "p"))))
            .collect();
        let mut ring: Vec<(GridPoint, (i32, i32))> = Vec::new();
        for x in f[0]..=f[2] {
            ring.push((GridPoint::new(x, f[1]), (0, 1)));
            ring.push((GridPoint::new(x, f[3]), (0, -1)));
        }
        for y in f[1]..=f[3] {
            ring.push((GridPoint::new(f[0], y), (1, 0)));
            ring.push((GridPoint::new(f[2], y), (-1, 0)));
        }
        for (p, inward) in ring {
            let corner = (p.x == f[0] || p.x == f[2]) && (p.y == f[1] || p.y == f[3]);
            // Along the frame.
            let along = (inward.1, inward.0);
            for d in [along, (-along.0, -along.1)] {
                let q = GridPoint::new(p.x + d.0, p.y + d.1);
                if q.x >= f[0] && q.x <= f[2] && q.y >= f[1] && q.y <= f[3] {
                    policies.insert(canonical_unit_edge(p, q), EdgePolicy::Blocked);
                }
            }
            if corner {
                continue;
            }
            let qin = GridPoint::new(p.x + inward.0, p.y + inward.1);
            let qout = GridPoint::new(p.x - inward.0, p.y - inward.1);
            match ports.get(&p) {
                Some((outer, inner)) => {
                    let rule = |n: &Option<String>| match n {
                        Some(n) => EdgePolicy::ConditionalNet(n.clone()),
                        None => EdgePolicy::Blocked,
                    };
                    policies.insert(canonical_unit_edge(p, qin), rule(inner));
                    policies.insert(canonical_unit_edge(p, qout), rule(outer));
                }
                None => {
                    policies.insert(canonical_unit_edge(p, qin), EdgePolicy::Blocked);
                }
            }
        }
    }
}

/// Supplies are global: a VDD/GND net crossing a frame is split into one net per side, each with
/// its own supply symbol, instead of getting a module pin.
fn split_supply_net(
    schem: &mut Schematic,
    ni: usize,
    inside: &[PinRef],
    outside: &[PinRef],
) -> bool {
    fn supply_of(schem: &Schematic, pins: &[PinRef]) -> Option<ComponentKind> {
        pins.iter()
            .filter_map(|p| schem.component(&p.comp))
            .find(|c| c.kind.is_supply())
            .map(|c| c.kind)
    }
    let Some(kind) = supply_of(schem, inside).or_else(|| supply_of(schem, outside)) else {
        return false;
    };
    let net = schem.nets[ni].clone();
    let mut parts = [inside.to_vec(), outside.to_vec()];
    for part in parts.iter_mut() {
        if supply_of(schem, part).is_some() || part.is_empty() {
            continue;
        }
        // A local supply symbol right above (VDD) / below (GND) the first pin.
        let Some(at) = part.iter().find_map(|p| {
            schem
                .component(&p.comp)
                .and_then(|c| crate::symbols::pin_grid_pos(c, &p.pin))
        }) else {
            continue;
        };
        let parent = schem
            .component(&part[0].comp)
            .and_then(|c| c.nest.parent.clone());
        let base = if kind == ComponentKind::Vdd {
            "VDD"
        } else {
            "GND"
        };
        let id = (1..)
            .map(|i| format!("{base}_{i}"))
            .find(|id| schem.component(id).is_none())
            .unwrap();
        let dy = if kind == ComponentKind::Vdd { -1 } else { 1 };
        let mut c = boundary_port("", "", PortSide::Free, PortDir::None, at.x, at.y + dy);
        c.id = id.clone();
        c.kind = kind;
        c.label_tex = if kind == ComponentKind::Vdd {
            r"V_{\mathrm{DD}}".into()
        } else {
            String::new()
        };
        c.nest.parent = parent;
        schem.components.push(c);
        part.push(PinRef {
            comp: id,
            pin: "p".into(),
        });
    }
    // A side left with nothing but supply symbols drops them.
    for part in parts.iter_mut() {
        let only_markers = part
            .iter()
            .all(|p| schem.component(&p.comp).is_some_and(|c| c.kind.is_supply()));
        if only_markers {
            let ids: Vec<String> = part.iter().map(|p| p.comp.clone()).collect();
            schem.components.retain(|c| !ids.contains(&c.id));
            part.clear();
        }
    }
    let [ins, outs] = [parts[0].clone(), parts[1].clone()];
    schem.nets[ni].pins = outs;
    schem.nets[ni].cuts.clear();
    let id = unique_net_id(schem, &format!("{}_in", net.id));
    let mut inner = net;
    inner.id = id;
    inner.pins = ins;
    inner.cuts.clear();
    inner.waypoints.clear();
    inner.pinned_route = None;
    schem.nets.push(inner);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{MutationOp, apply_mutation, build_schematic_from_spec};

    fn chain(expanded: bool) -> Schematic {
        let inv = r#"{"components":[
            {"id":"a","kind":"port","dir":"input"},{"id":"y","kind":"port","dir":"output"},
            {"id":"Mp","kind":"pmos"},{"id":"Mn","kind":"nmos"},
            {"id":"VDD","kind":"vdd"},{"id":"GND","kind":"gnd"}],
          "nets":[{"name":"a","pins":["a.p","Mp.g","Mn.g"]},{"name":"y","pins":["y.p","Mp.d","Mn.d"]},
                  {"name":"vdd","pins":["VDD.p","Mp.s"]},{"name":"gnd","pins":["GND.p","Mn.s"]}]}"#;
        let spec = format!(
            r#"{{"components":[
              {{"id":"IN","kind":"port","dir":"input","port_side":"left"}},
              {{"id":"OUT","kind":"port","dir":"output","port_side":"right"}},
              {{"id":"U1","kind":"module","expanded":{expanded},"contents":{inv}}}],
             "nets":[{{"name":"in","pins":["IN.p","U1.a"]}},{{"name":"out","pins":["U1.y","OUT.p"]}}]}}"#
        );
        build_schematic_from_spec(&serde_json::from_str(&spec).unwrap()).unwrap()
    }

    fn net_with(s: &Schematic, comp: &str, pin: &str) -> Vec<String> {
        let mut v: Vec<String> = s
            .net_for_pin(comp, pin)
            .map(|n| {
                n.pins
                    .iter()
                    .map(|p| format!("{}.{}", p.comp, p.pin))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn expand_and_collapse_round_trip() {
        let mut s = chain(false);
        assert_eq!(s.components.len(), 3);
        apply_mutation(&mut s, MutationOp::ExpandModule { id: "U1".into() });
        let m = s.component("U1").unwrap().clone();
        assert!(m.nest.expanded);
        let f = m.nest.frame.unwrap();
        // Contents are drawn inside the frame, ports on it, coinciding with the module pins.
        for c in s
            .components
            .iter()
            .filter(|c| c.nest.parent.as_deref() == Some("U1"))
        {
            assert!(
                c.gx >= f[0] && c.gx <= f[2] && c.gy >= f[1] && c.gy <= f[3],
                "{}",
                c.id
            );
        }
        let port = s.component("U1/a").unwrap();
        assert_eq!(m.nest.pin_at["a"], GridPoint::new(port.gx, port.gy));
        assert_eq!(port.gx, f[0]);
        // IN sits left of the frame and is still wired to the module pin.
        assert!(s.component("IN").unwrap().gx < f[0]);
        assert_eq!(net_with(&s, "IN", "p"), vec!["IN.p", "U1.a"]);
        let issues = crate::lint::check_layout(&s, &crate::router::route_schematic(&s));
        assert!(issues.iter().all(|i| i.severity != "error"), "{issues:?}");

        apply_mutation(&mut s, MutationOp::CollapseModule { id: "U1".into() });
        assert_eq!(s.components.len(), 3);
        assert_eq!(
            s.component("U1")
                .unwrap()
                .nest
                .sub
                .as_ref()
                .unwrap()
                .components
                .len(),
            6
        );
        assert_eq!(net_with(&s, "IN", "p"), vec!["IN.p", "U1.a"]);
        apply_mutation(&mut s, MutationOp::ExpandModule { id: "U1".into() });
        assert_eq!(
            net_with(&s, "U1/Mn", "g"),
            vec!["U1/Mn.g", "U1/Mp.g", "U1/a.p"]
        );
    }

    #[test]
    fn moving_a_part_out_of_the_frame_rewires_it_through_the_module_pins() {
        let mut s = chain(true);
        let f = s.component("U1").unwrap().nest.frame.unwrap();
        apply_mutation(
            &mut s,
            MutationOp::MoveComp {
                id: "U1/Mn".into(),
                gx: f[2] + 6,
                gy: f[3] + 4,
            },
        );
        assert_eq!(s.component("U1/Mn").unwrap().nest.parent, None);
        // Its gate now hangs on the outer net of pin `a`, its drain on that of `y`.
        assert_eq!(net_with(&s, "U1/Mn", "g"), vec!["IN.p", "U1.a", "U1/Mn.g"]);
        assert_eq!(net_with(&s, "U1/Mn", "d"), vec!["OUT.p", "U1.y", "U1/Mn.d"]);
        // Ground is global: the moved part gets its own ground symbol, no new module pin.
        assert_eq!(s.component("U1").unwrap().block_pins.len(), 2);
        let gnd = net_with(&s, "U1/Mn", "s");
        assert!(gnd.iter().any(|p| p.starts_with("GND_")), "{gnd:?}");
    }

    #[test]
    fn wiring_into_a_frame_adds_a_module_pin_on_the_facing_side() {
        let mut s = chain(true);
        let f = s.component("U1").unwrap().nest.frame.unwrap();
        apply_mutation(
            &mut s,
            MutationOp::AddComp {
                id: Some("EN".into()),
                kind: ComponentKind::Port,
                gx: (f[0] + f[2]) / 2,
                gy: f[1] - 4,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Free,
                port_dir: PortDir::Input,
                block_pins: Vec::new(),
                locked: false,
            },
        );
        apply_mutation(
            &mut s,
            MutationOp::ConnectPins {
                from: PinRef::new("EN", "p"),
                to: PinRef::new("U1/Mp", "b"),
            },
        );
        let m = s.component("U1").unwrap();
        let new_pin = m.block_pins.iter().find(|b| b.name != "a" && b.name != "y");
        let new_pin = new_pin.expect("a module pin for the new wire");
        assert_eq!(new_pin.side, PortSide::Top);
        let port = s.component(&port_id("U1", &new_pin.name)).unwrap();
        assert_eq!(port.gy, f[1]);
        assert_eq!(port.port_dir, PortDir::Input);
        assert_eq!(
            net_with(&s, "EN", "p"),
            vec!["EN.p".to_string(), format!("U1.{}", new_pin.name)]
        );
    }

    #[test]
    fn renaming_and_removing_a_module_keeps_ids_consistent() {
        let mut s = chain(true);
        apply_mutation(
            &mut s,
            MutationOp::RenameComp {
                id: "U1".into(),
                new_id: "INV".into(),
            },
        );
        assert!(s.component("INV/a").is_some());
        assert_eq!(
            s.component("INV/Mn").unwrap().nest.parent.as_deref(),
            Some("INV")
        );
        assert_eq!(
            net_with(&s, "INV/Mn", "g"),
            vec!["INV/Mn.g", "INV/Mp.g", "INV/a.p"]
        );
        assert_eq!(net_with(&s, "IN", "p"), vec!["IN.p", "INV.a"]);
        apply_mutation(&mut s, MutationOp::RemoveComp { id: "INV".into() });
        assert_eq!(s.components.len(), 2);
    }
}

/// Line up expanded sibling modules whose pins are wired to each other across facing sides
/// (right → left, bottom → top), so the wire between them runs straight. Modules are visited
/// left to right / top to bottom; the first of each connected group stays, the others slide
/// along the axis of the shared side when the frame lands on free space (and inside the parent's
/// frame). `locked` modules never move. Returns how many modules moved.
pub fn align_modules(schem: &mut Schematic) -> usize {
    let mods: Vec<(String, Option<String>, [i32; 4])> = {
        let mut v: Vec<_> = schem
            .components
            .iter()
            .filter(|c| is_expanded_module(c))
            .filter_map(|c| {
                c.nest
                    .frame
                    .map(|f| (c.id.clone(), c.nest.parent.clone(), f))
            })
            .collect();
        v.sort_by_key(|(id, _, f)| (f[0], f[1], id.clone()));
        v
    };
    let is_mod = |id: &str| mods.iter().any(|(m, _, _)| m == id);
    // (module, pin) pairs joined by an outer net.
    let mut links: Vec<(PinRef, PinRef)> = Vec::new();
    for n in &schem.nets {
        let mp: Vec<&PinRef> = n.pins.iter().filter(|p| is_mod(&p.comp)).collect();
        for (i, a) in mp.iter().enumerate() {
            for b in &mp[i + 1..] {
                if a.comp != b.comp {
                    links.push(((*a).clone(), (*b).clone()));
                }
            }
        }
    }
    let pin_info =
        |schem: &Schematic, pr: &PinRef| -> Option<(PortSide, GridPoint, Option<String>)> {
            let c = schem.component(&pr.comp)?;
            let side = c.block_pins.iter().find(|b| b.name == pr.pin)?.side;
            Some((side, *c.nest.pin_at.get(&pr.pin)?, c.nest.parent.clone()))
        };
    let mut fixed: BTreeSet<String> = BTreeSet::new();
    let mut moved = 0;
    for (root, _, _) in &mods {
        if fixed.contains(root) {
            continue;
        }
        fixed.insert(root.clone());
        let mut queue = vec![root.clone()];
        while let Some(a) = queue.pop() {
            for (p, q) in &links {
                let (from, to) = if p.comp == a {
                    (p, q)
                } else if q.comp == a {
                    (q, p)
                } else {
                    continue;
                };
                if fixed.contains(&to.comp) {
                    continue;
                }
                let (Some((sa, pa, par_a)), Some((sb, pb, par_b))) =
                    (pin_info(schem, from), pin_info(schem, to))
                else {
                    continue;
                };
                if par_a != par_b {
                    continue;
                }
                // Facing sides, `to` on the far side of `from`.
                let (dx, dy) = match (sa, sb) {
                    (PortSide::Right, PortSide::Left) if pa.x < pb.x => (0, pa.y - pb.y),
                    (PortSide::Left, PortSide::Right) if pb.x < pa.x => (0, pa.y - pb.y),
                    (PortSide::Bottom, PortSide::Top) if pa.y < pb.y => (pa.x - pb.x, 0),
                    (PortSide::Top, PortSide::Bottom) if pb.y < pa.y => (pa.x - pb.x, 0),
                    _ => continue,
                };
                fixed.insert(to.comp.clone());
                queue.push(to.comp.clone());
                if (dx, dy) == (0, 0) || schem.component(&to.comp).is_none_or(|c| c.locked) {
                    continue;
                }
                if shift_fits(schem, &to.comp, dx, dy) {
                    shift_subtree(schem, &to.comp, dx, dy);
                    moved += 1;
                }
            }
        }
    }
    if moved > 0 {
        sync(schem);
    }
    moved
}

/// Would module `m`, shifted by (dx, dy), stay clear of its siblings and inside its parent?
fn shift_fits(schem: &Schematic, m: &str, dx: i32, dy: i32) -> bool {
    let Some(mc) = schem.component(m) else {
        return false;
    };
    let r = rect_of(mc);
    let r = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
    if let Some(pf) = mc
        .nest
        .parent
        .as_deref()
        .and_then(|p| schem.component(p))
        .and_then(|c| c.nest.frame)
        && (r[0] <= pf[0] || r[1] <= pf[1] || r[2] >= pf[2] || r[3] >= pf[3])
    {
        return false;
    }
    let inner = descendants(schem, m);
    !schem.components.iter().any(|c| {
        c.id != m
            && !inner.contains(&c.id)
            && c.nest.parent == mc.nest.parent
            && !is_boundary_port(c)
            && {
                let o = rect_of(c);
                o[0] <= r[2] && o[2] >= r[0] && o[1] <= r[3] && o[3] >= r[1]
            }
    })
}

/// After auto-placement: top-level parts that landed on or inside a top-level frame move out to
/// the nearer side (`keep` stays put). Returns how many moved.
pub fn evict_from_frames(schem: &mut Schematic, keep: &BTreeSet<String>) -> usize {
    let frames: Vec<[i32; 4]> = schem
        .components
        .iter()
        .filter(|c| is_expanded_module(c) && c.nest.parent.is_none())
        .filter_map(|c| c.nest.frame)
        .collect();
    let mut moved = 0;
    for i in 0..schem.components.len() {
        let c = &schem.components[i];
        if c.nest.parent.is_some() || is_expanded_module(c) || keep.contains(&c.id) {
            continue;
        }
        for f in &frames {
            let r = rect_of(&schem.components[i]);
            let hit = r[0] <= f[2] && r[2] >= f[0] && r[1] <= f[3] && r[3] >= f[1];
            if !hit {
                continue;
            }
            let cx = (r[0] + r[2]) as f32 * 0.5;
            let dx = if cx < (f[0] + f[2]) as f32 * 0.5 {
                f[0] - 2 - r[2]
            } else {
                f[2] + 2 - r[0]
            };
            shift_component(&mut schem.components[i], dx, 0);
            moved += 1;
        }
    }
    moved
}

#[cfg(test)]
mod autoplace_tests {
    use super::*;

    #[test]
    fn auto_place_keeps_outer_parts_off_expanded_frames() {
        let spec = r#"{"components":[
            {"id":"IN","kind":"port","dir":"input"},{"id":"OUT","kind":"port","dir":"output"},
            {"id":"U1","kind":"module","expanded":true,"contents":{"components":[
                {"id":"a","kind":"port","dir":"input"},{"id":"y","kind":"port","dir":"output"},
                {"id":"N","kind":"not"}],
              "nets":[{"name":"a","pins":["a.p","N.in"]},{"name":"y","pins":["N.out","y.p"]}]}}],
          "nets":[{"name":"in","pins":["IN.p","U1.a"]},{"name":"out","pins":["U1.y","OUT.p"]}]}"#;
        let mut s =
            crate::api::build_schematic_from_spec(&serde_json::from_str(spec).unwrap()).unwrap();
        crate::placer::auto_place(&mut s);
        assert_eq!(s.component("IN").unwrap().nest.parent, None);
        assert_eq!(s.component("OUT").unwrap().nest.parent, None);
        assert_eq!(
            s.components.iter().filter(|c| is_boundary_port(c)).count(),
            2
        );
        let issues = crate::lint::check_layout(&s, &crate::router::route_schematic(&s));
        assert!(issues.iter().all(|i| i.severity != "error"), "{issues:?}");
    }
}

#[cfg(test)]
mod align_tests {
    use crate::ir::PortSide;

    fn inv(id: &str) -> String {
        format!(
            r#"{{"id":"{id}","kind":"module","expanded":true,"contents":{{"components":[
                {{"id":"a","kind":"port","dir":"input","port_side":"left"}},
                {{"id":"y","kind":"port","dir":"output","port_side":"right"}},
                {{"id":"Mp","kind":"pmos"}},{{"id":"Mn","kind":"nmos"}},
                {{"id":"VDD","kind":"vdd"}},{{"id":"GND","kind":"gnd"}}],
              "nets":[{{"name":"a","pins":["a.p","Mp.g","Mn.g"]}},
                      {{"name":"y","pins":["y.p","Mp.d","Mn.d"]}},
                      {{"name":"vdd","pins":["VDD.p","Mp.s"]}},
                      {{"name":"gnd","pins":["GND.p","Mn.s"]}}]}}}}"#
        )
    }

    #[test]
    fn setting_a_port_side_moves_only_that_port() {
        let spec = format!(
            r#"{{"components":[{{"id":"IN","kind":"port","dir":"input"}},
                {{"id":"OUT","kind":"port","dir":"output"}},{},{}],
              "nets":[{{"name":"in","pins":["IN.p","U1.a"]}},{{"name":"mid","pins":["U1.y","U2.a"]}},
                      {{"name":"out","pins":["U2.y","OUT.p"]}}]}}"#,
            inv("U1"),
            inv("U2")
        );
        let mut s =
            crate::api::build_schematic_from_spec(&serde_json::from_str(&spec).unwrap()).unwrap();
        let before: Vec<(String, i32, i32)> = s
            .components
            .iter()
            .map(|c| (c.id.clone(), c.gx, c.gy))
            .collect();
        crate::api::apply_mutation(
            &mut s,
            crate::api::MutationOp::SetPortSide {
                id: "IN".into(),
                side: PortSide::Top,
            },
        );
        for (id, x, y) in before.iter().filter(|(id, _, _)| id != "IN") {
            let c = s.component(id).unwrap();
            assert_eq!((c.gx, c.gy), (*x, *y), "{id} moved");
        }
        let f = s.component("U1").unwrap().nest.frame.unwrap();
        let p = s.component("IN").unwrap();
        assert_eq!(p.port_side, PortSide::Top);
        assert!(
            p.gy < f[1] && p.nest.parent.is_none(),
            "IN at {},{}",
            p.gx,
            p.gy
        );
        let issues = crate::lint::check_layout(&s, &crate::router::route_schematic(&s));
        assert!(issues.iter().all(|i| i.severity != "error"), "{issues:?}");
    }

    #[test]
    fn chained_expanded_modules_line_up() {
        let spec = format!(
            r#"{{"components":[{{"id":"IN","kind":"port","dir":"input"}},
                {{"id":"OUT","kind":"port","dir":"output"}},{},{}],
              "nets":[{{"name":"in","pins":["IN.p","U1.a"]}},{{"name":"mid","pins":["U1.y","U2.a"]}},
                      {{"name":"out","pins":["U2.y","OUT.p"]}}]}}"#,
            inv("U1"),
            inv("U2")
        );
        let s =
            crate::api::build_schematic_from_spec(&serde_json::from_str(&spec).unwrap()).unwrap();
        let y = s.component("U1").unwrap().nest.pin_at["y"];
        let a = s.component("U2").unwrap().nest.pin_at["a"];
        assert_eq!(y.y, a.y, "U1.y {y:?} vs U2.a {a:?}");
        let routes = crate::router::route_schematic(&s);
        let issues = crate::lint::check_layout(&s, &routes);
        assert!(issues.iter().all(|i| i.severity != "error"), "{issues:?}");
    }
}

/// Module path of a net id: `"FULL/HALF/"` for `"FULL/HALF/n_F"`, `""` at top level.
pub fn net_prefix(net_id: &str) -> &str {
    match net_id.rfind('/') {
        Some(i) => &net_id[..=i],
        None => "",
    }
}

/// The name a net is addressed by in value / probe keys: its module path plus its local
/// name (`F` at top level, `FULL/HALF/Fb` inside nested modules).
pub fn net_key_name(net: &crate::ir::Net) -> String {
    format!("{}{}", net_prefix(&net.id), net.name)
}

/// Nets that are one electrical node across module boundaries: an outer net holding
/// module pin `M.p` is joined with the inner net holding boundary port `M/p`. Returns
/// groups of net ids, outermost net first; nets without such links form their own group.
pub fn net_alias_groups(schem: &Schematic) -> Vec<Vec<String>> {
    let idx: BTreeMap<&str, usize> = schem
        .nets
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    // pin owner lookup: "comp.pin" -> net index
    let mut pin_net: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (i, n) in schem.nets.iter().enumerate() {
        for p in &n.pins {
            pin_net.insert((p.comp.clone(), p.pin.clone()), i);
        }
    }
    let mut parent: Vec<usize> = (0..schem.nets.len()).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        let mut c = x;
        while p[c] != r {
            let n = p[c];
            p[c] = r;
            c = n;
        }
        r
    }
    for c in &schem.components {
        if c.kind != crate::ir::ComponentKind::Module {
            continue;
        }
        for ((comp, pin), &outer) in pin_net.range((c.id.clone(), String::new())..) {
            if comp != &c.id {
                break;
            }
            let port_id = format!("{}/{}", c.id, pin);
            if let Some(&inner) = pin_net.get(&(port_id, "p".to_string())) {
                let (a, b) = (find(&mut parent, outer), find(&mut parent, inner));
                if a != b {
                    parent[b] = a;
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for i in 0..schem.nets.len() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(schem.nets[i].id.clone());
    }
    let mut out: Vec<Vec<String>> = groups.into_values().collect();
    for g in &mut out {
        g.sort_by_key(|id| (id.matches('/').count(), idx.get(id.as_str()).copied()));
    }
    out
}

#[cfg(test)]
mod alias_tests {
    fn spec() -> crate::api::CompactCircuitSpec {
        serde_json::from_str(
            r#"{"components":[{"id":"IN","kind":"port","dir":"input"},
                {"id":"M","kind":"module","expanded":true,"contents":{"components":[
                  {"id":"a","kind":"port","dir":"input","port_side":"left"},
                  {"id":"y","kind":"port","dir":"output","port_side":"right"},
                  {"id":"N","kind":"module","expanded":true,"contents":{"components":[
                    {"id":"a","kind":"port","dir":"input","port_side":"left"},
                    {"id":"Mn","kind":"nmos"},{"id":"GND","kind":"gnd"}],
                    "nets":[{"name":"a","pins":["a.p","Mn.g"]},{"name":"x","pins":["Mn.d"]},
                            {"name":"gnd","pins":["GND.p","Mn.s"]}]}},
                  {"id":"I","kind":"not"}],
                  "nets":[{"name":"a","pins":["a.p","N.a","I.in"]},{"name":"y","pins":["I.out","y.p"]}]}},
                {"id":"OUT","kind":"port","dir":"output"}],
              "nets":[{"name":"in","pins":["IN.p","M.a"]},{"name":"out","pins":["M.y","OUT.p"]}],
              "probes":[{"kind":"voltage","target":"M/N/x"}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn nets_joined_through_module_pins_form_one_group() {
        let s = crate::api::build_schematic_from_spec(&spec()).unwrap();
        let groups = super::net_alias_groups(&s);
        let key_names = |g: &Vec<String>| -> Vec<String> {
            g.iter()
                .map(|id| super::net_key_name(s.net(id).unwrap()))
                .collect()
        };
        let named: Vec<Vec<String>> = groups.iter().map(key_names).collect();
        assert!(
            named.contains(&vec!["in".to_string(), "M/a".into(), "M/N/a".into()]),
            "{named:?}"
        );
        assert!(
            named.contains(&vec!["out".to_string(), "M/y".into()]),
            "{named:?}"
        );
        assert!(named.contains(&vec!["M/N/x".to_string()]), "{named:?}");
    }

    #[test]
    fn probe_on_nested_net_gets_its_path_key() {
        let s = crate::api::build_schematic_from_spec(&spec()).unwrap();
        let routed = crate::route_schematic(&s);
        let kf = crate::generate_keyframes_json(&s, &routed);
        let keys = kf.get("keys").and_then(|k| k.as_object()).unwrap();
        assert!(
            keys.contains_key("v(M/N/x)"),
            "{:?}",
            keys.keys().collect::<Vec<_>>()
        );
    }
}
