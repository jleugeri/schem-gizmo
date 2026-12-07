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
        if w > 0 && h > 0 && rects_overlap((x, y, sw, sh), (c.gx, c.gy, w, h)) {
            return true;
        }
    }
    false
}

/// Pins that carry a signal *into* a device (gates, logic inputs, enables).
fn is_input_pin(kind: ComponentKind, pin: &str) -> bool {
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
fn is_output_pin(kind: ComponentKind, pin: &str) -> bool {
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
            });
        }
    }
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
fn placement_cost(schem: &Schematic) -> f32 {
    let mut hpwl = 0.0f32;
    let mut net_boxes: Vec<(i32, i32, i32, i32)> = Vec::new();

    for net in &schem.nets {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for pr in &net.pins {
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
                stack_penalty += (px - nx).abs() as f32 * 2.5;
                if py + 2 > ny {
                    stack_penalty += 12.0; // PMOS should sit above NMOS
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
            stack_penalty += dx * 3.0 + (dy - 1.0).max(0.0) * 1.5;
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

    hpwl * 1.4 + cross_est * 9.0 + stack_penalty + area * 0.08
}

/// Automatically place components on the staggered `2×2` grid based on circuit topology,
/// minimizing wirelength and crossings while respecting port sides and local supply alignment.
pub fn auto_place(schem: &mut Schematic) {
    auto_place_holding(schem, &BTreeSet::new());
}

/// Like [`auto_place`], but additionally keeps every component whose id is in `hold`
/// (as well as every `locked` component) exactly where it is.
pub fn auto_place_holding(schem: &mut Schematic, hold: &BTreeSet<String>) {
    let held: BTreeSet<String> = schem
        .components
        .iter()
        .filter(|c| c.locked || hold.contains(&c.id))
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
        let mut cur_cost = placement_cost(schem);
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
                // Horizontal mirror (helps current mirrors, differential pairs, gates, BJTs)
                let k = schem.components[idx].kind;
                if k.is_mos()
                    || k.is_bjt()
                    || k.is_digital()
                    || matches!(k, ComponentKind::OpAmp | ComponentKind::DiffOpAmp)
                {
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
            let next_cost = placement_cost(schem);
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
