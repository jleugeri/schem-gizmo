//! Topology-aware auto-placer for CMOS schematics on the staggered `2×2` grid:
//! 1. Seeds vertical ranks from supply hierarchy (`VDD` top -> PMOS -> sources/ports -> NMOS -> `GND` bottom)
//!    and horizontal ranks by signal flow from inputs/sources.
//! 2. Refines placement via deterministic Simulated Annealing minimizing wirelength + crossings
//!    while enforcing non-overlapping `2×2` footprints, port-side constraints, and optional horizontal
//!    alignment of local supply symbols.
//! 3. Components with `locked == true` (or listed in an explicit hold set) are never moved,
//!    rotated or flipped; everything else is placed around them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::ir::{Component, ComponentKind, Net, PinRef, PortSide, Schematic};
use crate::symbols::{component_output_pin, pin_grid_pos};

struct Lcg(u64);

impl Lcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn next_f32(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u32() as usize % (hi - lo) as usize) as i32
    }
}

/// Axis-aligned footprint overlap (touching edges is allowed).
fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
}

fn any_overlap(schem: &Schematic, skip_idx: usize, x: i32, y: i32) -> bool {
    let (sw, sh) = schem.components[skip_idx].footprint();
    for (i, c) in schem.components.iter().enumerate() {
        if i == skip_idx {
            continue;
        }
        let (w, h) = c.footprint();
        // Side by side, bodies keep one free column between them; stacked ones may touch.
        if w > 0 && h > 0 && rects_overlap((x, y, sw + 1, sh), (c.gx, c.gy, w + 1, h)) {
            return true;
        }
        // Expanded modules: nothing else may land on their frame.
        if let Some(f) = c.nest.frame.filter(|_| c.nest.expanded)
            && rects_overlap(
                (x - 1, y - 1, sw + 2, sh + 2),
                (f[0], f[1], f[2] - f[0], f[3] - f[1]),
            )
        {
            return true;
        }
    }
    false
}

/// Pins that carry a signal *into* a device (gates, logic inputs, enables).
pub fn is_input_pin(kind: ComponentKind, pin: &str) -> bool {
    if kind.is_mos() {
        return pin == "g";
    }
    if kind.is_bjt() {
        return pin == "b";
    }
    if kind.is_digital() || matches!(kind, ComponentKind::OpAmp | ComponentKind::DiffOpAmp) {
        return component_output_pin(kind) != Some(pin);
    }
    matches!(kind, ComponentKind::TransmissionGate) && (pin == "en" || pin == "enb")
}

/// Pins that drive a node (drains, collectors, logic/op-amp outputs).
pub fn is_output_pin(kind: ComponentKind, pin: &str) -> bool {
    if kind.is_mos() {
        return pin == "d";
    }
    if kind.is_bjt() {
        return pin == "c";
    }
    if kind.is_digital() || matches!(kind, ComponentKind::OpAmp | ComponentKind::DiffOpAmp) {
        return component_output_pin(kind) == Some(pin);
    }
    false
}

/// Side a free port should sit on: `Right` if its net is driven by any device output,
/// `Left` if it only feeds device inputs, otherwise `Free` (internal node label).
pub fn infer_port_side(schem: &Schematic, port: &Component) -> PortSide {
    if port.port_side != PortSide::Free {
        return port.port_side;
    }
    match port.port_dir {
        crate::ir::PortDir::Input => return PortSide::Left,
        crate::ir::PortDir::Output => return PortSide::Right,
        crate::ir::PortDir::None => {}
    }
    let Some(net) = schem.net_for_pin(&port.id, "p") else {
        return PortSide::Free;
    };
    let mut n_in = 0;
    let mut n_out = 0;
    for pr in &net.pins {
        if pr.comp == port.id {
            continue;
        }
        if let Some(c) = schem.component(&pr.comp) {
            if is_output_pin(c.kind, &pr.pin) {
                n_out += 1;
            } else if is_input_pin(c.kind, &pr.pin) {
                n_in += 1;
            }
        }
    }
    if n_out > 0 {
        PortSide::Right
    } else if n_in > 0 {
        PortSide::Left
    } else {
        PortSide::Free
    }
}

/// Give every `VDD`/`GND` symbol in `only` that is shared by several device pins its own local
/// copy per pin (each on its own net), so supplies are drawn as local rails instead of long wires.
/// Electrically unchanged: SPICE export maps every net carrying a GND symbol to `0` and every
/// net carrying a VDD symbol to `vdd`.
pub fn localize_supplies(schem: &mut Schematic, only: &BTreeSet<String>) {
    let supply_ids: Vec<String> = schem
        .components
        .iter()
        .filter(|c| c.kind.is_supply() && only.contains(&c.id))
        .map(|c| c.id.clone())
        .collect();
    for sid in supply_ids {
        let Some(net_idx) = schem
            .nets
            .iter()
            .position(|n| n.pins.iter().any(|p| p.comp == sid))
        else {
            continue;
        };
        let template = schem.component(&sid).cloned().unwrap();
        let net = schem.nets[net_idx].clone();
        let device_pins: Vec<PinRef> = net
            .pins
            .iter()
            .filter(|p| {
                schem
                    .component(&p.comp)
                    .is_some_and(|c| !c.kind.is_supply() && !c.kind.is_port())
            })
            .cloned()
            .collect();
        if device_pins.len() < 2 {
            continue;
        }
        // Keep the first device pin (plus any ports / other supplies) on the original net.
        let moved: Vec<PinRef> = device_pins[1..].to_vec();
        schem.nets[net_idx].pins.retain(|p| !moved.contains(p));
        for (i, pr) in moved.into_iter().enumerate() {
            let mut k = i + 2;
            let new_id = loop {
                let cand = format!("{sid}_{k}");
                if schem.component(&cand).is_none() {
                    break cand;
                }
                k += 1;
            };
            let mut comp = template.clone();
            comp.id = new_id.clone();
            schem.components.push(comp);
            let net_name = format!("{}_{}", net.name, k);
            schem.nets.push(Net {
                id: format!("n_{net_name}"),
                name: net_name,
                label_tex: None,
                pins: vec![PinRef::new(new_id, "p"), pr],
                bus: None,
                waypoints: Vec::new(),
                pinned_route: None,
                label_only: false,
                draw: Default::default(),
                cuts: Vec::new(),
            });
        }
    }
}

/// Put port `id` on `side` of the drawing without touching anything else: it keeps its position
/// along that side (clamped to the drawing, at least two cells from other ports there), sits in
/// the same row/column as ports already on that side (else two cells outside the outermost part
/// or frame), then slides so its wire runs straight if it can. `Free` only clears the side.
pub fn move_port_to_side(schem: &mut Schematic, id: &str, side: PortSide) {
    let Some(port) = schem.component(id).cloned() else {
        return;
    };
    if !port.kind.is_port() {
        return;
    }
    if side == PortSide::Free || crate::hier::is_boundary_port(&port) {
        if let Some(c) = schem.component_mut(id) {
            c.port_side = side;
        }
        return;
    }
    // Extent of the drawing at the port's level (frames count as one block).
    let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for c in &schem.components {
        if c.id == id || c.kind.is_port() || c.nest.parent != port.nest.parent {
            continue;
        }
        let r = crate::hier::rect_of(c);
        if r[2] <= r[0] && r[3] <= r[1] {
            continue;
        }
        bb = [
            bb[0].min(r[0]),
            bb[1].min(r[1]),
            bb[2].max(r[2]),
            bb[3].max(r[3]),
        ];
    }
    if bb[0] == i32::MAX {
        if let Some(c) = schem.component_mut(id) {
            c.port_side = side;
        }
        return;
    }
    let horizontal_edge = matches!(side, PortSide::Top | PortSide::Bottom);
    // Ports already on that side fix the edge row/column and the taken slots.
    let others: Vec<(i32, i32)> = schem
        .components
        .iter()
        .filter(|c| {
            c.id != id
                && c.kind.is_port()
                && c.port_side == side
                && c.nest.parent == port.nest.parent
        })
        .map(|c| {
            if horizontal_edge {
                (c.gy, c.gx)
            } else {
                (c.gx, c.gy)
            }
        })
        .collect();
    let edge = match side {
        PortSide::Left => others
            .iter()
            .map(|o| o.0)
            .min()
            .unwrap_or(bb[0] - 2)
            .min(bb[0] - 2),
        PortSide::Right => others
            .iter()
            .map(|o| o.0)
            .max()
            .unwrap_or(bb[2] + 2)
            .max(bb[2] + 2),
        PortSide::Top => others
            .iter()
            .map(|o| o.0)
            .min()
            .unwrap_or(bb[1] - 2)
            .min(bb[1] - 2),
        _ => others
            .iter()
            .map(|o| o.0)
            .max()
            .unwrap_or(bb[3] + 2)
            .max(bb[3] + 2),
    };
    // Allow the band just outside the drawing too, where corner ports usually sit.
    let (lo, hi) = if horizontal_edge {
        (bb[0] - 3, bb[2] + 3)
    } else {
        (bb[1] - 3, bb[3] + 3)
    };
    let mut along = if horizontal_edge { port.gx } else { port.gy }.clamp(lo, hi);
    for step in 0..(hi - lo + 4) {
        // Search outward: along, along+1, along-1, …
        let cand = along
            + if step % 2 == 0 {
                step / 2
            } else {
                -(step / 2 + 1)
            };
        if others.iter().all(|o| (o.1 - cand).abs() >= 2) {
            along = cand;
            break;
        }
    }
    if let Some(c) = schem.component_mut(id) {
        c.port_side = side;
        // The label follows to its default spot for the new side (outside the symbol).
        c.label_offset = None;
        if horizontal_edge {
            c.gx = along;
            c.gy = edge;
        } else {
            c.gx = edge;
            c.gy = along;
        }
    }
    let held: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| c.id != id)
        .map(|c| c.id.clone())
        .collect();
    straighten_ports(schem, &held);
}

/// Snap local `VDD`/`GND` symbols directly above/below their attached device pin
/// (and align horizontally on shared top/bottom rows when `options.align_local_supplies` is true),
/// and snap boundary-assigned ports (`Top`/`Right`/`Bottom`/`Left`) onto the perimeter.
pub fn snap_supplies_and_ports(schem: &mut Schematic) {
    snap_supplies_and_ports_holding(schem, &BTreeSet::new());
}

fn snap_supplies_and_ports_holding(schem: &mut Schematic, held: &BTreeSet<String>) {
    // Map supply component ID -> connected non-supply pin position
    let mut supply_target: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let mut port_target: BTreeMap<String, (i32, i32)> = BTreeMap::new();

    for net in &schem.nets {
        let mut device_pts = Vec::new();
        for pr in &net.pins {
            if let Some(c) = schem.component(&pr.comp)
                && !c.kind.is_supply()
                && !c.kind.is_port()
                && let Some(pt) = pin_grid_pos(c, &pr.pin)
            {
                device_pts.push(pt);
            }
        }
        if device_pts.is_empty() {
            continue;
        }
        let avg_x = (device_pts.iter().map(|p| p.x as f32).sum::<f32>() / device_pts.len() as f32)
            .round() as i32;
        let avg_y = (device_pts.iter().map(|p| p.y as f32).sum::<f32>() / device_pts.len() as f32)
            .round() as i32;

        for pr in &net.pins {
            if let Some(c) = schem.component(&pr.comp) {
                if c.kind.is_supply() {
                    // Prefer exact column of the first connected device pin
                    supply_target.insert(c.id.clone(), (device_pts[0].x, device_pts[0].y));
                } else if c.kind.is_port() {
                    port_target.insert(c.id.clone(), (avg_x, avg_y));
                }
            }
        }
    }

    // Bounding box of 2×2 core devices
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for c in &schem.components {
        let (w, h) = c.footprint();
        if w > 0 && h > 0 {
            min_x = min_x.min(c.gx);
            max_x = max_x.max(c.gx + w);
            min_y = min_y.min(c.gy);
            max_y = max_y.max(c.gy + h);
        }
    }
    if min_x == i32::MAX {
        return;
    }

    // Grid vertices a supply marker must not sit on: device bodies (closed footprint rects).
    let mut blocked: BTreeSet<(i32, i32)> = BTreeSet::new();
    for c in &schem.components {
        let (w, h) = c.footprint();
        if w > 0 && h > 0 {
            for x in c.gx..=c.gx + w {
                for y in c.gy..=c.gy + h {
                    blocked.insert((x, y));
                }
            }
        }
    }
    // Every pin of every non-marker component is taken too (pins may stick out of a footprint).
    for c in &schem.components {
        if c.kind.is_supply() || c.kind.is_port() {
            continue;
        }
        for (pin, _) in crate::symbols::all_component_pins(c) {
            if let Some(pt) = crate::symbols::pin_grid_pos(c, &pin) {
                blocked.insert((pt.x, pt.y));
            }
        }
    }
    // Markers that stay put still occupy their vertex.
    for c in &schem.components {
        if (c.kind.is_supply() || c.kind.is_port()) && (c.locked || held.contains(&c.id)) {
            blocked.insert((c.gx, c.gy));
        }
    }

    // Edge ports: spread ports on the same side so they never share a row/column.
    let mut side_slots: BTreeMap<(i32, i32), i32> = BTreeMap::new(); // (side, coord) taken
    let mut port_order: Vec<(usize, i32)> = schem
        .components
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.kind.is_port() && c.port_side != PortSide::Free && !(c.locked || held.contains(&c.id))
        })
        .map(|(i, c)| {
            let (tx, ty) = port_target.get(&c.id).copied().unwrap_or((c.gx, c.gy));
            let along = match c.port_side {
                PortSide::Left | PortSide::Right => ty,
                _ => tx,
            };
            (i, along)
        })
        .collect();
    port_order.sort_by_key(|&(i, along)| (schem.components[i].port_side as u8, along, i));
    for (i, along) in port_order {
        let side = schem.components[i].port_side;
        let key_side = side as u8 as i32;
        let mut a = along;
        while side_slots
            .keys()
            .any(|&(s, v)| s == key_side && (v - a).abs() < 2)
        {
            a += 1;
        }
        side_slots.insert((key_side, a), 1);
        let c = &mut schem.components[i];
        match side {
            PortSide::Left => {
                c.gx = min_x - 2;
                c.gy = a;
            }
            PortSide::Right => {
                c.gx = max_x + 2;
                c.gy = a;
            }
            PortSide::Top => {
                c.gx = a;
                c.gy = min_y - 2;
            }
            _ => {
                c.gx = a;
                c.gy = max_y + 2;
            }
        }
        blocked.insert((c.gx, c.gy));
    }

    for c in &mut schem.components {
        if c.locked || held.contains(&c.id) {
            continue;
        }
        match c.kind {
            ComponentKind::Vdd | ComponentKind::Gnd => {
                if let Some(&(tx, ty)) = supply_target.get(&c.id) {
                    // First free vertex next to the pin, preferring up for VDD and down for GND.
                    let dir = if c.kind == ComponentKind::Vdd { -1 } else { 1 };
                    let cands = [
                        (0, dir),
                        (0, 2 * dir),
                        (1, 0),
                        (-1, 0),
                        (1, dir),
                        (-1, dir),
                        (0, -dir),
                        (2, 0),
                        (-2, 0),
                    ];
                    // The marker vertex, the vertex its glyph extends into, and the straight/L wire
                    // back to the pin (excluding the pin itself) must all be free.
                    let clear = |dx: i32, dy: i32| {
                        let (px, py) = (tx + dx, ty + dy);
                        if blocked.contains(&(px, py)) || blocked.contains(&(px, py + dir)) {
                            return false;
                        }
                        let mut path = Vec::new();
                        for k in 1..=dy.abs() {
                            path.push((tx, ty + k * dy.signum()));
                        }
                        for k in 1..=dx.abs() {
                            path.push((tx + k * dx.signum(), ty + dy));
                        }
                        path.iter().all(|v| !blocked.contains(v))
                    };
                    let pick = cands
                        .iter()
                        .find(|&&(dx, dy)| clear(dx, dy))
                        .map(|&(dx, dy)| (tx + dx, ty + dy))
                        .unwrap_or((tx, ty + dir));
                    c.gx = pick.0;
                    c.gy = pick.1;
                    blocked.insert(pick);
                }
            }
            ComponentKind::Port if c.port_side == PortSide::Free => {
                if let Some(&(tx, ty)) = port_target.get(&c.id) {
                    c.gx = tx;
                    c.gy = ty;
                }
            }
            _ => {}
        }
    }

    // Avoid overlapping free ports with 2×2 device footprints
    let core_boxes: Vec<(i32, i32)> = schem
        .components
        .iter()
        .filter(|c| c.footprint().0 > 0)
        .map(|c| (c.gx, c.gy))
        .collect();
    // NOTE: free ports are nudged left until they clear every 2×2 device box.
    for c in &mut schem.components {
        if c.locked || held.contains(&c.id) {
            continue;
        }
        if c.kind == ComponentKind::Port && c.port_side == PortSide::Free {
            while core_boxes
                .iter()
                .any(|&(bx, by)| c.gx >= bx && c.gx <= bx + 2 && c.gy >= by && c.gy <= by + 2)
            {
                c.gx -= 1;
            }
        }
    }

    schem.apply_supply_alignment();
}

/// Evaluate placement quality: wirelength (HPWL) + estimated net crossings + compactness.
fn placement_cost(schem: &Schematic, topo: &Topo) -> f32 {
    let w = &schem.options.place_weights;
    let mut hpwl = 0.0f32;
    let mut net_boxes: Vec<(i32, i32, i32, i32)> = Vec::new();

    let parts: Vec<Vec<crate::ir::PinRef>> = schem
        .nets
        .iter()
        .flat_map(|n| crate::routing::fragments::net_fragments(schem, n))
        .map(|f| f.pins)
        .collect();
    for pins in &parts {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for pr in pins {
            if let Some(c) = schem.component(&pr.comp)
                && let Some(pt) = pin_grid_pos(c, &pr.pin)
            {
                xs.push(pt.x);
                ys.push(pt.y);
            }
        }
        if xs.len() < 2 {
            continue;
        }
        let x0 = *xs.iter().min().unwrap();
        let x1 = *xs.iter().max().unwrap();
        let y0 = *ys.iter().min().unwrap();
        let y1 = *ys.iter().max().unwrap();
        hpwl += ((x1 - x0) + (y1 - y0)) as f32;
        net_boxes.push((x0, y0, x1, y1));
    }

    // Crossing proxy: pairs of nets whose bounding boxes cross orthogonally
    let mut cross_est = 0.0f32;
    for i in 0..net_boxes.len() {
        for j in (i + 1)..net_boxes.len() {
            let (ax0, ay0, ax1, ay1) = net_boxes[i];
            let (bx0, by0, bx1, by1) = net_boxes[j];
            let h_cross_v = ax0 < bx0 && ax1 > bx1 && by0 < ay0 && by1 > ay1;
            let v_cross_h = bx0 < ax0 && bx1 > ax1 && ay0 < by0 && ay1 > by1;
            if h_cross_v || v_cross_h {
                cross_est += 1.0;
            }
        }
    }

    // Bonus for CMOS vertical alignment (PMOS above NMOS sharing drain/output net!)
    let mut stack_penalty = 0.0f32;
    for net in &schem.nets {
        let mut pmos_pos = Vec::new();
        let mut nmos_pos = Vec::new();
        for pr in &net.pins {
            if let Some(c) = schem.component(&pr.comp) {
                if matches!(c.kind, ComponentKind::Pmos | ComponentKind::Pmos4) && pr.pin == "d" {
                    pmos_pos.push((c.gx, c.gy));
                }
                if matches!(c.kind, ComponentKind::Nmos | ComponentKind::Nmos4) && pr.pin == "d" {
                    nmos_pos.push((c.gx, c.gy));
                }
            }
        }
        for &(px, py) in &pmos_pos {
            for &(nx, ny) in &nmos_pos {
                stack_penalty += (px - nx).abs() as f32 * w.drain_align;
                if py + 2 > ny {
                    stack_penalty += w.pmos_above; // PMOS should sit above NMOS
                }
            }
        }
    }

    // Series stacks: a net joining exactly two channel terminals (MOS `d`/`s`, BJT `c`/`e`)
    // should be a short vertical link, so stacks like Mclr1–Mclr2–Mclr3 read top to bottom.
    for net in &schem.nets {
        if net.pins.len() != 2 {
            continue;
        }
        let ends: Vec<_> = net
            .pins
            .iter()
            .filter_map(|pr| {
                let c = schem.component(&pr.comp)?;
                let channel = (c.kind.is_mos() && (pr.pin == "d" || pr.pin == "s"))
                    || (c.kind.is_bjt() && (pr.pin == "c" || pr.pin == "e"));
                if channel {
                    pin_grid_pos(c, &pr.pin)
                } else {
                    None
                }
            })
            .collect();
        if ends.len() == 2 {
            let dx = (ends[0].x - ends[1].x).abs() as f32;
            let dy = (ends[0].y - ends[1].y).abs() as f32;
            stack_penalty += dx * w.series_dx + (dy - 1.0).max(0.0) * w.series_dy;
        }
    }

    // Compactness
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for c in &schem.components {
        let (w, h) = c.footprint();
        if w > 0 {
            min_x = min_x.min(c.gx);
            max_x = max_x.max(c.gx + w);
            min_y = min_y.min(c.gy);
            max_y = max_y.max(c.gy + h);
        }
    }
    let area = if min_x < max_x && min_y < max_y {
        ((max_x - min_x) * (max_y - min_y)) as f32
    } else {
        0.0
    };

    hpwl * w.wirelength + cross_est * w.crossing + stack_penalty + area * w.area + topo.cost(schem)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PairKind {
    /// Shared gate and source, one device diode-connected: gates should face each other.
    Mirror,
    /// Shared (non-supply) source, different gates: gates face outward.
    Diff,
    /// Shared source and drain, different gates (NAND pull-up, NOR pull-down): side by side, same
    /// orientation.
    Parallel,
}

/// Matched-device structure found once per placement run (indices into `schem.components`).
#[derive(Clone, Debug, Default)]
struct Topo {
    pairs: Vec<(usize, usize, PairKind)>,
    /// Stacked pairs: `(p, q, a_links_to_left)` where device `pairs[p].0` shares a channel net with
    /// device `pairs[q].0` (so they belong on the same side).
    links: Vec<(usize, usize)>,
    /// `(device, pair)`: device whose drain feeds a differential pair's common source.
    tails: Vec<(usize, usize)>,
    /// Devices tied to VDD (belong in the top row) and to ground (bottom row).
    top: Vec<usize>,
    bottom: Vec<usize>,
    /// `(comp, pin, net key)` of every device pin, for the pin-clash check.
    pins: Vec<(usize, String, Option<String>)>,
}

fn pin_net_key(schem: &Schematic, comp: &str, pin: &str) -> Option<String> {
    let net = schem.net_for_pin(comp, pin)?;
    for pr in &net.pins {
        if let Some(c) = schem.component(&pr.comp) {
            match c.kind {
                ComponentKind::Vdd => return Some("<vdd>".into()),
                ComponentKind::Gnd => return Some("<gnd>".into()),
                _ => {}
            }
        }
    }
    Some(net.id.clone())
}

impl Topo {
    fn find(schem: &Schematic) -> Topo {
        let mos: Vec<usize> = (0..schem.components.len())
            .filter(|&i| schem.components[i].kind.is_mos())
            .collect();
        let key = |i: usize, pin: &str| pin_net_key(schem, &schem.components[i].id, pin);
        let is_p = |i: usize| {
            matches!(
                schem.components[i].kind,
                ComponentKind::Pmos | ComponentKind::Pmos4
            )
        };
        let mut topo = Topo::default();
        for (n, &a) in mos.iter().enumerate() {
            for &b in &mos[n + 1..] {
                if is_p(a) != is_p(b) {
                    continue;
                }
                let (ga, gb) = (key(a, "g"), key(b, "g"));
                let (sa, sb) = (key(a, "s"), key(b, "s"));
                let (da, db) = (key(a, "d"), key(b, "d"));
                if sa.is_none() || sa != sb {
                    continue;
                }
                if da == db {
                    if da.is_some() && ga != gb {
                        topo.pairs.push((a, b, PairKind::Parallel));
                    }
                    continue;
                }
                let diode = |i: usize, g: &Option<String>| g.is_some() && *g == key(i, "d");
                if ga.is_some() && ga == gb && (diode(a, &ga) || diode(b, &gb)) {
                    topo.pairs.push((a, b, PairKind::Mirror));
                } else if ga != gb && !sa.as_deref().unwrap_or("").starts_with('<') {
                    topo.pairs.push((a, b, PairKind::Diff));
                }
            }
        }
        // Stacked pairs share channel nets device by device.
        let chan = |i: usize| [key(i, "d"), key(i, "s")];
        let shares = |i: usize, j: usize| {
            chan(i)
                .iter()
                .flatten()
                .any(|k| !k.starts_with('<') && chan(j).iter().flatten().any(|q| q == k))
        };
        for p in 0..topo.pairs.len() {
            for q in p + 1..topo.pairs.len() {
                let (a, b, _) = topo.pairs[p];
                let (c, d, _) = topo.pairs[q];
                if (shares(a, c) && shares(b, d)) || (shares(a, d) && shares(b, c)) {
                    let (c, d) = if shares(a, c) { (c, d) } else { (d, c) };
                    topo.pairs[q] = (c, d, topo.pairs[q].2);
                    topo.links.push((p, q));
                }
            }
        }
        for (i, c) in schem.components.iter().enumerate() {
            if c.footprint().0 == 0 {
                continue;
            }
            let pins = crate::symbols::all_component_pins(c);
            let keys: Vec<Option<String>> = pins.iter().map(|(p, _)| key(i, p)).collect();
            let on = |k: &str| keys.iter().any(|x| x.as_deref() == Some(k));
            match (on("<vdd>"), on("<gnd>")) {
                (true, false) => topo.top.push(i),
                (false, true) => topo.bottom.push(i),
                _ => {}
            }
            for ((p, _), k) in pins.into_iter().zip(keys) {
                topo.pins.push((i, p, k));
            }
        }
        for (p, &(a, b, kind)) in topo.pairs.iter().enumerate() {
            if kind != PairKind::Diff {
                continue;
            }
            let src = key(a, "s");
            for &t in &mos {
                if t != a && t != b && key(t, "d") == src {
                    topo.tails.push((t, p));
                }
            }
        }
        topo
    }

    fn cost(&self, schem: &Schematic) -> f32 {
        let w = &schem.options.place_weights;
        let c = &schem.components;
        let chan_x = |i: usize| c[i].gx as f32 + 1.0;
        let axis = |p: usize| {
            let (a, b, _) = self.pairs[p];
            (chan_x(a) + chan_x(b)) * 0.5
        };
        let mut cost = 0.0;
        for &(a, b, kind) in &self.pairs {
            cost += (c[a].gy - c[b].gy).abs() as f32 * w.pair_row;
            cost += ((c[a].gx - c[b].gx).abs() - 3).abs() as f32 * w.pair_gap;
            let (l, r) = if c[a].gx <= c[b].gx { (a, b) } else { (b, a) };
            let wrong = match kind {
                PairKind::Mirror => u8::from(!c[l].flip) + u8::from(c[r].flip),
                PairKind::Diff => u8::from(c[l].flip) + u8::from(!c[r].flip),
                PairKind::Parallel => u8::from(c[l].flip != c[r].flip),
            };
            cost += wrong as f32 * w.pair_orient;
        }
        for &(p, q) in &self.links {
            cost += (axis(p) - axis(q)).abs() * w.pair_axis;
            let (a, b, _) = self.pairs[p];
            let (cq, dq, _) = self.pairs[q];
            if (c[a].gx < c[b].gx) != (c[cq].gx < c[dq].gx) {
                cost += w.pair_cross;
            }
        }
        for &(t, p) in &self.tails {
            cost += (chan_x(t) - axis(p)).abs() * w.tail_center;
        }
        // Supply rails: VDD-tied parts share the top row, ground-tied parts the bottom row.
        if let Some(top) = self.top.iter().map(|&i| c[i].gy).min() {
            cost += self
                .top
                .iter()
                .map(|&i| (c[i].gy - top) as f32)
                .sum::<f32>()
                * w.supply_row;
        }
        if let Some(bot) = self
            .bottom
            .iter()
            .map(|&i| c[i].gy + c[i].footprint().1)
            .max()
        {
            cost += self
                .bottom
                .iter()
                .map(|&i| (bot - c[i].gy - c[i].footprint().1) as f32)
                .sum::<f32>()
                * w.supply_row;
        }
        // Pins of different nets on one point look connected.
        let mut at: BTreeMap<(i32, i32), &Option<String>> = BTreeMap::new();
        for (i, pin, k) in &self.pins {
            if let Some(pt) = pin_grid_pos(&c[*i], pin) {
                match at.get(&(pt.x, pt.y)) {
                    Some(other) if k.is_none() || *other != k => cost += w.pin_clash,
                    _ => {
                        at.insert((pt.x, pt.y), k);
                    }
                }
            }
        }
        cost
    }
}

/// Automatically place components on the staggered `2×2` grid based on circuit topology,
/// minimizing wirelength and crossings while respecting port sides and local supply alignment.
pub fn auto_place(schem: &mut Schematic) {
    auto_place_holding(schem, &BTreeSet::new());
}

/// Like [`auto_place`], but additionally keeps every component whose id is in `hold`
/// (as well as every `locked` component) exactly where it is.
pub fn auto_place_holding(schem: &mut Schematic, hold: &BTreeSet<String>) {
    // Earlier cuts were chosen for the old placement.
    for n in schem.nets.iter_mut() {
        n.cuts.clear();
    }
    place_parts(schem, hold);
    crate::hier::align_modules(schem);
    let keep: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| c.locked || hold.contains(&c.id))
        .map(|c| c.id.clone())
        .collect();
    crate::hier::evict_from_frames(schem, &keep);
    let held: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| c.locked || hold.contains(&c.id) || c.nest.parent.is_some())
        .map(|c| c.id.clone())
        .collect();
    straighten_ports(schem, &held);
    crate::hier::sync(schem);
    if schem.options.cut_weights.auto_cut {
        crate::routing::cuts::optimize_cuts(schem);
    }
}

fn place_parts(schem: &mut Schematic, hold: &BTreeSet<String>) {
    // Expanded modules keep their contents where they are (`autoplace_module` places those).
    let held: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| c.locked || hold.contains(&c.id) || c.nest.parent.is_some() || c.nest.expanded)
        .map(|c| c.id.clone())
        .collect();

    // Free external ports get an explicit side from their connectivity (inputs left, outputs right).
    let inferred: Vec<(usize, PortSide)> = schem
        .components
        .iter()
        .enumerate()
        .filter(|(_, c)| c.kind.is_port() && c.port_side == PortSide::Free && !held.contains(&c.id))
        .map(|(i, c)| (i, infer_port_side(schem, c)))
        .collect();
    for (i, side) in inferred {
        schem.components[i].port_side = side;
    }

    // Build component adjacency graph (ignoring supply nets)
    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for net in &schem.nets {
        let has_supply = net.pins.iter().any(|pr| {
            schem
                .component(&pr.comp)
                .is_some_and(|c| c.kind.is_supply())
        });
        if has_supply {
            continue;
        }
        for a in &net.pins {
            for b in &net.pins {
                if a.comp != b.comp {
                    adj.entry(a.comp.clone())
                        .or_default()
                        .insert(b.comp.clone());
                }
            }
        }
    }

    // BFS topological rank from voltage/current sources and Left ports
    let mut rank: BTreeMap<String, i32> = BTreeMap::new();
    let mut q = VecDeque::new();
    for c in &schem.components {
        if matches!(c.kind, ComponentKind::VSource | ComponentKind::ISource)
            || (c.kind == ComponentKind::Port && c.port_side == PortSide::Left)
        {
            rank.insert(c.id.clone(), 0);
            q.push_back(c.id.clone());
        }
    }
    while let Some(u) = q.pop_front() {
        let r = rank[&u];
        if let Some(nbs) = adj.get(&u) {
            for v in nbs {
                if !rank.contains_key(v) {
                    rank.insert(v.clone(), r + 1);
                    q.push_back(v.clone());
                }
            }
        }
    }

    // 1. Seed initial non-overlapping grid placement by (horizontal rank, vertical supply band)
    let mut used_slots: Vec<(i32, i32, i32, i32)> = schem
        .components
        .iter()
        .filter(|c| held.contains(&c.id) && c.footprint().0 > 0)
        .map(|c| {
            let (w, h) = c.footprint();
            (c.gx, c.gy, w, h)
        })
        .collect();
    for c in &mut schem.components {
        if c.footprint().0 == 0 || held.contains(&c.id) {
            continue;
        }
        let (cw, ch) = c.footprint();
        let col = rank.get(&c.id).copied().unwrap_or(1);
        let base_x = 2 + col * 4;
        let base_y = match c.kind {
            ComponentKind::Pmos | ComponentKind::Pmos4 => 2,
            ComponentKind::Nmos | ComponentKind::Nmos4 => 6,
            ComponentKind::VSource | ComponentKind::ISource => 4,
            ComponentKind::Resistor | ComponentKind::Capacitor => 4,
            _ => 4,
        };
        let mut x = base_x;
        let mut y = base_y;
        while used_slots
            .iter()
            .any(|&u| rects_overlap((x, y, cw + 1, ch + 1), (u.0, u.1, u.2 + 1, u.3 + 1)))
        {
            x += 3;
            if x > base_x + 12 {
                x = base_x;
                y += 3;
            }
        }
        c.gx = x;
        c.gy = y;
        c.rot = 0;
        used_slots.push((x, y, cw, ch));
    }
    snap_supplies_and_ports_holding(schem, &held);

    // 2. Deterministic Simulated Annealing on 2×2 devices (move, flip/mirror, rotate, and swap)
    let movable: Vec<usize> = schem
        .components
        .iter()
        .enumerate()
        .filter(|(_, c)| c.footprint().0 > 0 && !held.contains(&c.id))
        .map(|(i, _)| i)
        .collect();
    let n_dev = schem
        .components
        .iter()
        .filter(|c| c.footprint().0 > 0)
        .count() as i32;
    // Search area and effort grow with circuit size (fixed bounds used to cramp >10 devices).
    let max_gx = 28.max(n_dev * 4);
    let max_gy = 18.max(n_dev * 3);

    if !movable.is_empty() && (movable.len() >= 2 || !held.is_empty()) {
        let mut rng = Lcg(0xC0DE_5C4E_1234_5678);
        let topo = Topo::find(schem);
        let mut cur_cost = placement_cost(schem, &topo);
        let mut best_state: Vec<(i32, i32, u8, bool)> = schem
            .components
            .iter()
            .map(|c| (c.gx, c.gy, c.rot, c.flip))
            .collect();
        let mut best_cost = cur_cost;

        let iters = 2400usize.max(movable.len() * 400);
        for step in 0..iters {
            let temp = 8.0 * (1.0 - step as f32 / iters as f32).powi(2) + 0.05;
            let idx = movable[rng.range(0, movable.len() as i32) as usize];
            let old_x = schem.components[idx].gx;
            let old_y = schem.components[idx].gy;
            let old_rot = schem.components[idx].rot;
            let old_flip = schem.components[idx].flip;
            let mut swap_idx: Option<usize> = None;

            let move_kind = rng.range(0, 12);
            if move_kind < 7 {
                // Translate 2×2 component to a free cell
                let dx = rng.range(-2, 3);
                let dy = rng.range(-2, 3);
                let nx = (old_x + dx).clamp(1, max_gx);
                let ny = (old_y + dy).clamp(2, max_gy);
                if (nx == old_x && ny == old_y) || any_overlap(schem, idx, nx, ny) {
                    continue;
                }
                schem.components[idx].gx = nx;
                schem.components[idx].gy = ny;
            } else if move_kind < 9 {
                // Horizontal mirror (current mirrors, differential pairs, BJTs). Logic gates and
                // amplifiers keep signal flow left to right.
                let k = schem.components[idx].kind;
                if k.is_mos() || k.is_bjt() {
                    schem.components[idx].flip = !old_flip;
                } else {
                    continue;
                }
            } else if move_kind < 11 {
                // 90° rotation (especially useful for horizontal resistors, capacitors, inductors, switches, diodes)
                let k = schem.components[idx].kind;
                if matches!(
                    k,
                    ComponentKind::Resistor
                        | ComponentKind::Capacitor
                        | ComponentKind::Inductor
                        | ComponentKind::Switch
                        | ComponentKind::TransmissionGate
                ) || k.is_diode_like()
                {
                    let delta_rot = if rng.range(0, 2) == 0 { 1 } else { 3 };
                    schem.components[idx].rot = (old_rot + delta_rot) % 4;
                } else {
                    continue;
                }
            } else {
                // Swap positions of two 2×2 components
                let other = movable[rng.range(0, movable.len() as i32) as usize];
                if other == idx
                    || schem.components[other].footprint() != schem.components[idx].footprint()
                {
                    continue;
                }
                let ox = schem.components[other].gx;
                let oy = schem.components[other].gy;
                schem.components[idx].gx = ox;
                schem.components[idx].gy = oy;
                schem.components[other].gx = old_x;
                schem.components[other].gy = old_y;
                swap_idx = Some(other);
            }

            snap_supplies_and_ports_holding(schem, &held);
            let next_cost = placement_cost(schem, &topo);
            let delta = next_cost - cur_cost;
            if delta <= 0.0 || rng.next_f32() < (-delta / temp).exp() {
                cur_cost = next_cost;
                if next_cost < best_cost {
                    best_cost = next_cost;
                    best_state = schem
                        .components
                        .iter()
                        .map(|c| (c.gx, c.gy, c.rot, c.flip))
                        .collect();
                }
            } else {
                if let Some(other) = swap_idx {
                    let ox = schem.components[idx].gx;
                    let oy = schem.components[idx].gy;
                    schem.components[other].gx = ox;
                    schem.components[other].gy = oy;
                }
                schem.components[idx].gx = old_x;
                schem.components[idx].gy = old_y;
                schem.components[idx].rot = old_rot;
                schem.components[idx].flip = old_flip;
                snap_supplies_and_ports_holding(schem, &held);
            }
        }

        for (c, (bx, by, br, bf)) in schem.components.iter_mut().zip(best_state) {
            c.gx = bx;
            c.gy = by;
            c.rot = br;
            c.flip = bf;
        }
        snap_supplies_and_ports_holding(schem, &held);
    } else {
        snap_supplies_and_ports_holding(schem, &held);
    }

    // Normalize top-left coordinates to start cleanly at (2, 1) — unless something is held in place.
    if !held.is_empty() {
        return;
    }
    let min_x = schem.components.iter().map(|c| c.gx).min().unwrap_or(0);
    let min_y = schem.components.iter().map(|c| c.gy).min().unwrap_or(0);
    let sx = 2 - min_x;
    let sy = 1 - min_y;
    for c in &mut schem.components {
        c.gx += sx;
        c.gy += sy;
    }
}

/// Slide ports along their side so the wire to the nearest device pin on their net runs straight
/// (no bend), where the new spot is free and the straight run crosses no other part. Ports in
/// `held` or locked stay. Returns how many ports moved.
pub fn straighten_ports(schem: &mut Schematic, held: &BTreeSet<String>) -> usize {
    use crate::ir::GridPoint;
    use crate::symbols::all_component_pins;
    const MAX_SHIFT: i32 = 16;
    let mut moved = 0;
    let ports: Vec<usize> = (0..schem.components.len())
        .filter(|&i| {
            let c = &schem.components[i];
            c.kind.is_port() && !c.locked && !held.contains(&c.id)
        })
        .collect();
    for i in ports {
        let port = schem.components[i].clone();
        let side = infer_port_side(schem, &port);
        // `vertical`: the port sits on the top/bottom edge, so its wire runs vertically.
        let vertical = matches!(side, PortSide::Top | PortSide::Bottom);
        // Axis along the wire (a) and across it (b).
        let ab = |p: GridPoint| if vertical { (p.y, p.x) } else { (p.x, p.y) };
        let Some(net) = schem.net_for_pin(&port.id, "p").cloned() else {
            continue;
        };
        if net.draw_mode() == crate::ir::NetDraw::Virtual || !net.waypoints.is_empty() {
            continue;
        }
        let (pa, pb) = ab(GridPoint::new(port.gx, port.gy));
        let mut targets: Vec<(String, GridPoint)> = Vec::new();
        for pr in &net.pins {
            let Some(c) = schem.component(&pr.comp) else {
                continue;
            };
            if c.id == port.id || c.kind.is_port() || c.kind.is_supply() {
                continue;
            }
            if let Some((_, p)) = all_component_pins(c)
                .into_iter()
                .find(|(n, _)| *n == pr.pin)
            {
                targets.push((c.id.clone(), p));
            }
        }
        if targets.iter().any(|(_, t)| ab(*t).1 == pb) {
            continue; // already straight
        }
        targets.sort_by_key(|(_, t)| {
            let (ta, tb) = ab(*t);
            (ta - pa).abs() + (tb - pb).abs()
        });
        // The wire must leave the port towards the circuit.
        let inward = match side {
            PortSide::Right | PortSide::Bottom => -1,
            _ => 1,
        };
        let ok = |nb: i32, ta: i32| -> bool {
            if (ta - pa).signum() != inward || (nb - pb).abs() > MAX_SHIFT {
                return false;
            }
            let (lo, hi) = (pa.min(ta), pa.max(ta));
            for c in &schem.components {
                if c.id == port.id {
                    continue;
                }
                // Other ports keep a row free between their labels.
                if c.kind.is_port() {
                    let (ca, cb) = ab(GridPoint::new(c.gx, c.gy));
                    if ca == pa && (cb - nb).abs() < 2 {
                        return false;
                    }
                }
                let (w, h) = c.footprint();
                if w > 0 && h > 0 {
                    let (a0, b0, a1, b1) = if vertical {
                        (c.gy, c.gx, c.gy + h, c.gx + w)
                    } else {
                        (c.gx, c.gy, c.gx + w, c.gy + h)
                    };
                    // Body on the port's spot, or across the straight run.
                    if (pa >= a0 && pa <= a1 && nb >= b0 && nb <= b1)
                        || (nb >= b0 && nb <= b1 && a0 < hi && a1 > lo)
                    {
                        return false;
                    }
                }
                // Any other pin on the run (or on the port's new spot) would look connected.
                for (_, p) in all_component_pins(c) {
                    let (qa, qb) = ab(p);
                    if qb == nb && qa >= lo && qa <= hi && qa != ta {
                        return false;
                    }
                }
            }
            true
        };
        let pick = targets
            .iter()
            .map(|(_, t)| ab(*t))
            .find(|&(ta, tb)| ok(tb, ta));
        if let Some((_, nb)) = pick {
            let c = &mut schem.components[i];
            if vertical {
                c.gx = nb;
            } else {
                c.gy = nb;
            }
            moved += 1;
        }
    }
    moved
}
