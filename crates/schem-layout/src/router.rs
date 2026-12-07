//! Grid channel router implementing:
//! - Fixed per-cell directional routing capacities + net-conditional MOSFET gate pass-through
//! - Negotiated-congestion iterative A* heuristic rectilinear Steiner tree (late/rare splitting)
//! - Pinned-net preservation when components move
//! - Multi-track parallel spacing within shared cell channels
//! - Branching junction `<circle>` detection (same-net degree >= 3)
//! - Orthogonal crossing detection (`Straight` vs `Hop` arc bridge)
//! - Bus marker placement between bus start and first corner or split

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::Serialize;

use crate::ir::{CrossingStyle, GridPoint, GridSegment, Net, NetRoute, Schematic};
use crate::symbols::{
    EdgePolicy, all_component_pins, build_edge_policies, canonical_unit_edge,
    component_center_grid, pin_grid_pos, pin_leads_world,
};

#[derive(Clone, Debug, Serialize)]
pub struct WireSegmentPx {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub is_horizontal: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct BusMarkerPx {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub width: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoutedNet {
    pub net_id: String,
    pub name: String,
    pub pinned: bool,
    pub detached: bool,
    pub is_bus: bool,
    pub bus_width: Option<u32>,
    pub route: NetRoute,
    pub segments_px: Vec<WireSegmentPx>,
    pub junctions_px: Vec<[f32; 2]>,
    pub waypoints_px: Vec<[f32; 2]>,
    pub bus_marker: Option<BusMarkerPx>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CrossingPx {
    pub x: f32,
    pub y: f32,
    pub horiz_net_id: String,
    pub vert_net_id: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoutedSchematic {
    pub min_gx: i32,
    pub min_gy: i32,
    pub max_gx: i32,
    pub max_gy: i32,
    pub nets: Vec<RoutedNet>,
    pub crossings: Vec<CrossingPx>,
    pub overflow_edges: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct HeapState {
    cost: f32,
    pos: GridPoint,
    dir: u8, // 0 = none, 1 = H, 2 = V
}

impl Eq for HeapState {}

impl Ord for HeapState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .partial_cmp(&self.cost)
            .unwrap_or(Ordering::Equal)
            .then_with(|| (self.pos.x, self.pos.y).cmp(&(other.pos.x, other.pos.y)))
    }
}

impl PartialOrd for HeapState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Decompose a `NetRoute` into canonical unit edges `(|dx| + |dy| == 1)`.
pub fn route_to_unit_edges(route: &NetRoute) -> BTreeSet<(GridPoint, GridPoint)> {
    let mut edges = BTreeSet::new();
    for seg in &route.segments {
        if seg.a.y == seg.b.y {
            let y = seg.a.y;
            let (x0, x1) = if seg.a.x <= seg.b.x {
                (seg.a.x, seg.b.x)
            } else {
                (seg.b.x, seg.a.x)
            };
            for x in x0..x1 {
                edges.insert(canonical_unit_edge(
                    GridPoint::new(x, y),
                    GridPoint::new(x + 1, y),
                ));
            }
        } else if seg.a.x == seg.b.x {
            let x = seg.a.x;
            let (y0, y1) = if seg.a.y <= seg.b.y {
                (seg.a.y, seg.b.y)
            } else {
                (seg.b.y, seg.a.y)
            };
            for y in y0..y1 {
                edges.insert(canonical_unit_edge(
                    GridPoint::new(x, y),
                    GridPoint::new(x, y + 1),
                ));
            }
        }
    }
    edges
}

/// Merge unit edges into maximal collinear segments for compact `NetRoute` serialization.
pub fn unit_edges_to_route(edges: &BTreeSet<(GridPoint, GridPoint)>) -> NetRoute {
    let mut h_by_y: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    let mut v_by_x: BTreeMap<i32, Vec<i32>> = BTreeMap::new();

    for &(a, b) in edges {
        if a.y == b.y {
            h_by_y.entry(a.y).or_default().push(a.x.min(b.x));
        } else if a.x == b.x {
            v_by_x.entry(a.x).or_default().push(a.y.min(b.y));
        }
    }

    let mut segments = Vec::new();
    for (y, mut xs) in h_by_y {
        xs.sort();
        xs.dedup();
        let mut i = 0;
        while i < xs.len() {
            let start = xs[i];
            let mut end = start + 1;
            while i + 1 < xs.len() && xs[i + 1] == end {
                i += 1;
                end += 1;
            }
            segments.push(GridSegment::new(
                GridPoint::new(start, y),
                GridPoint::new(end, y),
            ));
            i += 1;
        }
    }
    for (x, mut ys) in v_by_x {
        ys.sort();
        ys.dedup();
        let mut i = 0;
        while i < ys.len() {
            let start = ys[i];
            let mut end = start + 1;
            while i + 1 < ys.len() && ys[i + 1] == end {
                i += 1;
                end += 1;
            }
            segments.push(GridSegment::new(
                GridPoint::new(x, start),
                GridPoint::new(x, end),
            ));
            i += 1;
        }
    }

    NetRoute { segments }
}

fn edge_capacity(
    edge: (GridPoint, GridPoint),
    net_id: &str,
    policies: &BTreeMap<(GridPoint, GridPoint), EdgePolicy>,
    default_cap: usize,
) -> usize {
    match policies.get(&edge) {
        Some(EdgePolicy::Blocked) => 0,
        Some(EdgePolicy::ConditionalNet(allowed)) => usize::from(allowed == net_id),
        Some(EdgePolicy::Open(c)) => *c,
        None => default_cap,
    }
}

/// A* helper connecting `start` to any vertex in `targets`.
#[allow(clippy::too_many_arguments)]
fn astar_connect(
    net_id: &str,
    start: GridPoint,
    targets: &BTreeSet<GridPoint>,
    bounds: (i32, i32, i32, i32),
    policies: &BTreeMap<(GridPoint, GridPoint), EdgePolicy>,
    default_cap: usize,
    other_net_pins: &BTreeSet<GridPoint>,
    usage: &BTreeMap<(GridPoint, GridPoint), usize>,
    hist_cost: &BTreeMap<(GridPoint, GridPoint), f32>,
    vertex_other_nets: &BTreeMap<GridPoint, usize>,
    tree_edges: &mut BTreeSet<(GridPoint, GridPoint)>,
    tree_verts: &mut BTreeSet<GridPoint>,
    discourage_reuse: bool,
) {
    if targets.is_empty() || targets.contains(&start) {
        tree_verts.insert(start);
        return;
    }

    let mut vert_deg: BTreeMap<GridPoint, usize> = BTreeMap::new();
    for &(a, b) in tree_edges.iter() {
        *vert_deg.entry(a).or_default() += 1;
        *vert_deg.entry(b).or_default() += 1;
    }

    let mut heap = BinaryHeap::new();
    let mut dist: BTreeMap<(GridPoint, u8), f32> = BTreeMap::new();
    let mut prev: BTreeMap<(GridPoint, u8), (GridPoint, u8)> = BTreeMap::new();

    let start_key = (start, 0u8);
    dist.insert(start_key, 0.0);
    heap.push(HeapState {
        cost: 0.0,
        pos: start,
        dir: 0,
    });

    let (min_x, min_y, max_x, max_y) = bounds;
    let mut reached: Option<(GridPoint, u8)> = None;

    while let Some(HeapState { cost: _, pos, dir }) = heap.pop() {
        let cur_g = *dist.get(&(pos, dir)).unwrap_or(&f32::INFINITY);
        if targets.contains(&pos) {
            reached = Some((pos, dir));
            break;
        }

        for (dx, dy, next_dir) in [(-1, 0, 1u8), (1, 0, 1u8), (0, -1, 2u8), (0, 1, 2u8)] {
            let nb = GridPoint::new(pos.x + dx, pos.y + dy);
            if nb.x < min_x || nb.x > max_x || nb.y < min_y || nb.y > max_y {
                continue;
            }
            let e = canonical_unit_edge(pos, nb);
            let cap = edge_capacity(e, net_id, policies, default_cap);
            if cap == 0 {
                continue;
            }

            if other_net_pins.contains(&nb) && !targets.contains(&nb) {
                continue;
            }

            let already_mine = tree_edges.contains(&e);
            let mut step_cost = if already_mine {
                if discourage_reuse { 8.0 } else { 0.05 }
            } else {
                let u = *usage.get(&e).unwrap_or(&0);
                let h = *hist_cost.get(&e).unwrap_or(&0.0);
                let congestion = if u >= cap {
                    25.0 + 15.0 * (u - cap + 1) as f32 + h
                } else if u > 0 {
                    0.6 * u as f32 + h * 0.25
                } else {
                    h * 0.1
                };
                1.0 + congestion
            };

            if dir != 0 && dir != next_dir {
                step_cost += 1.4;
            }

            if !tree_verts.contains(&nb) && vertex_other_nets.get(&nb).copied().unwrap_or(0) > 0 {
                step_cost += 4.5;
            }

            if targets.contains(&nb) && !already_mine {
                let d = vert_deg.get(&nb).copied().unwrap_or(0);
                if d >= 2 {
                    step_cost += 1.1;
                }
            }

            let new_g = cur_g + step_cost;
            let key = (nb, next_dir);
            if new_g + 1e-5 < *dist.get(&key).unwrap_or(&f32::INFINITY) {
                dist.insert(key, new_g);
                prev.insert(key, (pos, dir));
                let h_rem = targets
                    .iter()
                    .map(|tv| ((nb.x - tv.x).abs() + (nb.y - tv.y).abs()) as f32)
                    .fold(f32::INFINITY, f32::min);
                heap.push(HeapState {
                    cost: new_g + h_rem * 0.95,
                    pos: nb,
                    dir: next_dir,
                });
            }
        }
    }

    if let Some(mut cur) = reached {
        while let Some(&p) = prev.get(&cur) {
            let e = canonical_unit_edge(cur.0, p.0);
            tree_edges.insert(e);
            tree_verts.insert(cur.0);
            tree_verts.insert(p.0);
            cur = p;
        }
    }
}

/// Route a single multi-pin net as a late-splitting heuristic rectilinear Steiner tree
/// using A* against current congestion and historical costs.
/// When the net has user-dragged waypoints, routes the nearest pin pair *through* the
/// waypoint chain first so each waypoint is a clean pass-through vertex (never a dangling stub).
#[allow(clippy::too_many_arguments)]
fn route_single_net(
    net: &Net,
    pin_pts: &[GridPoint],
    bounds: (i32, i32, i32, i32),
    policies: &BTreeMap<(GridPoint, GridPoint), EdgePolicy>,
    default_cap: usize,
    other_net_pins: &BTreeSet<GridPoint>,
    usage: &BTreeMap<(GridPoint, GridPoint), usize>,
    hist_cost: &BTreeMap<(GridPoint, GridPoint), f32>,
    vertex_other_nets: &BTreeMap<GridPoint, usize>,
) -> BTreeSet<(GridPoint, GridPoint)> {
    let mut tree_edges: BTreeSet<(GridPoint, GridPoint)> = BTreeSet::new();
    let mut unique_pins: Vec<GridPoint> = Vec::new();
    for &p in pin_pts {
        if !unique_pins.contains(&p) {
            unique_pins.push(p);
        }
    }
    if unique_pins.len() < 2 && net.waypoints.is_empty() {
        return tree_edges;
    }

    let mut tree_verts: BTreeSet<GridPoint> = BTreeSet::new();
    let mut remaining: Vec<GridPoint> = Vec::new();

    if !net.waypoints.is_empty() && unique_pins.len() >= 2 {
        let wp_first = net.waypoints[0];
        let wp_last = *net.waypoints.last().unwrap();
        let first_idx = unique_pins
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| (p.x - wp_first.x).abs() + (p.y - wp_first.y).abs())
            .map(|(i, _)| i)
            .unwrap();
        let last_idx = unique_pins
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != first_idx)
            .min_by_key(|(_, p)| (p.x - wp_last.x).abs() + (p.y - wp_last.y).abs())
            .map(|(i, _)| i)
            .unwrap();

        let mut chain: Vec<GridPoint> = Vec::with_capacity(net.waypoints.len() + 2);
        chain.push(unique_pins[first_idx]);
        for &wp in &net.waypoints {
            if chain.last() != Some(&wp) {
                chain.push(wp);
            }
        }
        if chain.last() != Some(&unique_pins[last_idx]) {
            chain.push(unique_pins[last_idx]);
        }

        tree_verts.insert(chain[0]);
        for pair in chain.windows(2) {
            let mut single_target = BTreeSet::new();
            single_target.insert(pair[1]);
            astar_connect(
                &net.id,
                pair[0],
                &single_target,
                bounds,
                policies,
                default_cap,
                other_net_pins,
                usage,
                hist_cost,
                vertex_other_nets,
                &mut tree_edges,
                &mut tree_verts,
                true,
            );
        }

        for (i, &p) in unique_pins.iter().enumerate() {
            if i != first_idx && i != last_idx && !tree_verts.contains(&p) {
                remaining.push(p);
            }
        }
    } else {
        tree_verts.insert(unique_pins[0]);
        remaining.extend_from_slice(&unique_pins[1..]);
    }

    while !remaining.is_empty() {
        let (best_idx, _) = remaining
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let d = tree_verts
                    .iter()
                    .map(|tv| (p.x - tv.x).abs() + (p.y - tv.y).abs())
                    .min()
                    .unwrap_or(0);
                (idx, d)
            })
            .min_by_key(|&(_, d)| d)
            .unwrap();
        let target = remaining.remove(best_idx);
        let snap_targets = tree_verts.clone();
        astar_connect(
            &net.id,
            target,
            &snap_targets,
            bounds,
            policies,
            default_cap,
            other_net_pins,
            usage,
            hist_cost,
            vertex_other_nets,
            &mut tree_edges,
            &mut tree_verts,
            false,
        );
    }

    tree_edges
}

/// Route all unpinned nets of `schem` while keeping pinned nets locked, assign parallel track
/// offsets, compute junction dots, crossings, and bus markers.
pub fn route_schematic(schem: &Schematic) -> RoutedSchematic {
    // Map every component pin to its owning net (used for conditional MOSFET gate pass-through!)
    let mut pin_to_net: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut net_pin_pts: BTreeMap<String, Vec<GridPoint>> = BTreeMap::new();

    for net in &schem.nets {
        let mut pts = Vec::new();
        for pr in &net.pins {
            pin_to_net.insert((pr.comp.clone(), pr.pin.clone()), net.id.clone());
            if let Some(comp) = schem.component(&pr.comp)
                && let Some(pt) = pin_grid_pos(comp, &pr.pin)
            {
                pts.push(pt);
            }
        }
        // Keep real component pins separate from waypoints; waypoints are routed as pass-through bends
        net_pin_pts.insert(net.id.clone(), pts);
    }

    // Bounding grid box with comfortable 2-cell routing margin
    let mut min_gx = i32::MAX;
    let mut min_gy = i32::MAX;
    let mut max_gx = i32::MIN;
    let mut max_gy = i32::MIN;
    for c in &schem.components {
        let (w, h) = c.footprint();
        min_gx = min_gx.min(c.gx);
        min_gy = min_gy.min(c.gy);
        max_gx = max_gx.max(c.gx + w);
        max_gy = max_gy.max(c.gy + h);
        for (_, pt) in all_component_pins(c) {
            min_gx = min_gx.min(pt.x);
            min_gy = min_gy.min(pt.y);
            max_gx = max_gx.max(pt.x);
            max_gy = max_gy.max(pt.y);
        }
    }
    for net in &schem.nets {
        for &wp in &net.waypoints {
            min_gx = min_gx.min(wp.x);
            min_gy = min_gy.min(wp.y);
            max_gx = max_gx.max(wp.x);
            max_gy = max_gy.max(wp.y);
        }
    }
    if min_gx == i32::MAX {
        min_gx = 0;
        min_gy = 0;
        max_gx = 10;
        max_gy = 10;
    }
    let bounds = (min_gx - 2, min_gy - 2, max_gx + 2, max_gy + 2);

    let policies = build_edge_policies(&schem.components, &pin_to_net);
    let default_cap = schem.options.default_channel_cap.max(1);

    // Collect all pin coordinates per net for exclusion
    let mut all_pins_by_net: BTreeMap<String, BTreeSet<GridPoint>> = BTreeMap::new();
    for (nid, pts) in &net_pin_pts {
        all_pins_by_net.insert(nid.clone(), pts.iter().copied().collect());
    }

    // Current routed unit edges per net
    let mut net_edges: BTreeMap<String, BTreeSet<(GridPoint, GridPoint)>> = BTreeMap::new();
    let mut pinned_usage: BTreeMap<(GridPoint, GridPoint), usize> = BTreeMap::new();

    for net in &schem.nets {
        if let Some(pinned) = &net.pinned_route {
            let edges = route_to_unit_edges(pinned);
            for &e in &edges {
                *pinned_usage.entry(e).or_default() += 1;
            }
            net_edges.insert(net.id.clone(), edges);
        }
    }

    // Negotiated-congestion iterative routing for unpinned nets
    let mut hist_cost: BTreeMap<(GridPoint, GridPoint), f32> = BTreeMap::new();
    let mut overflow_edges = 0usize;

    for iter in 0..10 {
        let mut usage = pinned_usage.clone();
        let mut vertex_nets: BTreeMap<GridPoint, usize> = BTreeMap::new();

        // Populate usage from previous iteration for unpinned nets (for iter > 0)
        for net in &schem.nets {
            if net.pinned_route.is_some()
                && let Some(es) = net_edges.get(&net.id)
            {
                let mut vs = BTreeSet::new();
                for &(a, b) in es {
                    vs.insert(a);
                    vs.insert(b);
                }
                for v in vs {
                    *vertex_nets.entry(v).or_default() += 1;
                }
            }
        }

        // Route shorter nets first in iter 0, then all unpinned nets in subsequent passes
        let mut unpinned_indices: Vec<usize> = schem
            .nets
            .iter()
            .enumerate()
            .filter(|(_, n)| n.pinned_route.is_none())
            .map(|(i, _)| i)
            .collect();
        unpinned_indices.sort_by_key(|&i| {
            let pts = &net_pin_pts[&schem.nets[i].id];
            if pts.len() < 2 {
                return 0;
            }
            let x0 = pts.iter().map(|p| p.x).min().unwrap();
            let x1 = pts.iter().map(|p| p.x).max().unwrap();
            let y0 = pts.iter().map(|p| p.y).min().unwrap();
            let y1 = pts.iter().map(|p| p.y).max().unwrap();
            (x1 - x0) + (y1 - y0)
        });

        for &idx in &unpinned_indices {
            let net = &schem.nets[idx];
            let pts = net_pin_pts.get(&net.id).cloned().unwrap_or_default();
            let mut other_pins = BTreeSet::new();
            for (oid, oset) in &all_pins_by_net {
                if oid != &net.id {
                    other_pins.extend(oset.iter().copied());
                }
            }
            let edges = route_single_net(
                net,
                &pts,
                bounds,
                &policies,
                default_cap,
                &other_pins,
                &usage,
                &hist_cost,
                &vertex_nets,
            );
            let mut vs = BTreeSet::new();
            for &e in &edges {
                *usage.entry(e).or_default() += 1;
                vs.insert(e.0);
                vs.insert(e.1);
            }
            for v in vs {
                *vertex_nets.entry(v).or_default() += 1;
            }
            net_edges.insert(net.id.clone(), edges);
        }

        // Check channel capacity overflows
        overflow_edges = 0;
        for (&edge, &u) in &usage {
            let cap = match policies.get(&edge) {
                Some(EdgePolicy::Blocked) => 0,
                Some(EdgePolicy::ConditionalNet(_)) => 1,
                Some(EdgePolicy::Open(c)) => *c,
                None => default_cap,
            };
            if u > cap {
                overflow_edges += 1;
                *hist_cost.entry(edge).or_default() += 6.0 * (u - cap) as f32;
            }
        }
        if overflow_edges == 0 && iter >= 1 {
            break;
        }
    }

    // Assign symmetric parallel track offsets to distinct nets sharing any unit edge
    let mut edge_owners: BTreeMap<(GridPoint, GridPoint), Vec<String>> = BTreeMap::new();
    for net in &schem.nets {
        if let Some(es) = net_edges.get(&net.id) {
            for &e in es {
                edge_owners.entry(e).or_default().push(net.id.clone());
            }
        }
    }
    for owners in edge_owners.values_mut() {
        owners.sort();
    }

    let cell_px = schem.options.cell_px;
    let pitch = schem.options.track_pitch_px;
    let ox = -(min_gx - 2) as f32 * cell_px;
    let oy = -(min_gy - 2) as f32 * cell_px;
    let to_px = |p: GridPoint| (ox + p.x as f32 * cell_px, oy + p.y as f32 * cell_px);

    let mut routed_nets = Vec::with_capacity(schem.nets.len());

    for net in &schem.nets {
        let edges = net_edges.get(&net.id).cloned().unwrap_or_default();
        let route = unit_edges_to_route(&edges);

        // Check if any pin of a pinned net is detached from its locked route
        let mut verts = BTreeSet::new();
        let mut deg: BTreeMap<GridPoint, usize> = BTreeMap::new();
        for &(a, b) in &edges {
            verts.insert(a);
            verts.insert(b);
            *deg.entry(a).or_default() += 1;
            *deg.entry(b).or_default() += 1;
        }
        let pin_pts = net_pin_pts.get(&net.id).cloned().unwrap_or_default();
        let detached = net.pinned_route.is_some()
            && pin_pts.len() >= 2
            && pin_pts.iter().any(|p| !verts.contains(p));

        // Compute per-edge perpendicular offset for parallel track spacing
        let edge_offset = |e: (GridPoint, GridPoint)| -> f32 {
            let Some(owners) = edge_owners.get(&e) else {
                return 0.0;
            };
            let k = owners.len();
            if k <= 1 {
                return 0.0;
            }
            let idx = owners.iter().position(|id| id == &net.id).unwrap_or(0);
            (idx as f32 - (k as f32 - 1.0) * 0.5) * pitch
        };

        // Emit pixel segments (merging collinear edges that share the same offset!)
        let mut raw_h: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new(); // (y, offset_q) -> xs
        let mut raw_v: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new(); // (x, offset_q) -> ys

        for &e in &edges {
            let off_q = (edge_offset(e) * 100.0).round() as i32;
            if e.0.y == e.1.y {
                raw_h
                    .entry((e.0.y, off_q))
                    .or_default()
                    .push(e.0.x.min(e.1.x));
            } else if e.0.x == e.1.x {
                raw_v
                    .entry((e.0.x, off_q))
                    .or_default()
                    .push(e.0.y.min(e.1.y));
            }
        }

        let mut segments_px = Vec::new();
        for ((y, off_q), mut xs) in raw_h {
            xs.sort();
            xs.dedup();
            let dy = off_q as f32 / 100.0;
            let mut i = 0;
            while i < xs.len() {
                let start = xs[i];
                let mut end = start + 1;
                while i + 1 < xs.len() && xs[i + 1] == end {
                    i += 1;
                    end += 1;
                }
                let (x1, y1) = to_px(GridPoint::new(start, y));
                let (x2, _) = to_px(GridPoint::new(end, y));
                segments_px.push(WireSegmentPx {
                    x1,
                    y1: y1 + dy,
                    x2,
                    y2: y1 + dy,
                    is_horizontal: true,
                });
                i += 1;
            }
        }
        for ((x, off_q), mut ys) in raw_v {
            ys.sort();
            ys.dedup();
            let dx = off_q as f32 / 100.0;
            let mut i = 0;
            while i < ys.len() {
                let start = ys[i];
                let mut end = start + 1;
                while i + 1 < ys.len() && ys[i + 1] == end {
                    i += 1;
                    end += 1;
                }
                let (x1, y1) = to_px(GridPoint::new(x, start));
                let (_, y2) = to_px(GridPoint::new(x, end));
                segments_px.push(WireSegmentPx {
                    x1: x1 + dx,
                    y1,
                    x2: x1 + dx,
                    y2,
                    is_horizontal: false,
                });
                i += 1;
            }
        }

        // Add tiny stub connectors where an offset track meets a pin vertex or perpendicular corner
        for &p in &pin_pts {
            let (px, py) = to_px(p);
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let nb = GridPoint::new(p.x + dx, p.y + dy);
                let e = canonical_unit_edge(p, nb);
                if edges.contains(&e) {
                    let off = edge_offset(e);
                    if off.abs() > 0.1 {
                        if dy == 0 {
                            segments_px.push(WireSegmentPx {
                                x1: px,
                                y1: py,
                                x2: px,
                                y2: py + off,
                                is_horizontal: false,
                            });
                        } else {
                            segments_px.push(WireSegmentPx {
                                x1: px,
                                y1: py,
                                x2: px + off,
                                y2: py,
                                is_horizontal: true,
                            });
                        }
                    }
                }
            }
        }

        // Merge every connected symbol pin's complete lead polyline (including MOSFET horizontal legs!)
        // directly into this net's segments, then coalesce collinear touching segments so connected
        // pin leads and routed wires become a single seamless wire geometry!
        for pr in &net.pins {
            if let Some(comp) = schem.component(&pr.comp) {
                let (cx, cy) = to_px(component_center_grid(comp));
                for lead in pin_leads_world(comp, cx, cy, cell_px) {
                    if lead.pin == pr.pin {
                        for pair in lead.points.windows(2) {
                            let (lx1, ly1) = pair[0];
                            let (lx2, ly2) = pair[1];
                            let is_h = (ly1 - ly2).abs() < 0.5;
                            segments_px.push(WireSegmentPx {
                                x1: lx1,
                                y1: ly1,
                                x2: lx2,
                                y2: ly2,
                                is_horizontal: is_h,
                            });
                        }
                    }
                }
            }
        }
        segments_px = coalesce_collinear_segments(segments_px);

        // Junction dots: any vertex where THIS net has degree >= 3
        let mut junctions_px = Vec::new();
        for (&v, &d) in &deg {
            if d >= 3 {
                let (px, py) = to_px(v);
                // Adjust by average H/V offset at this vertex
                let mut h_off = 0.0f32;
                let mut v_off = 0.0f32;
                for dx in [-1, 1] {
                    let e = canonical_unit_edge(v, GridPoint::new(v.x + dx, v.y));
                    if edges.contains(&e) {
                        h_off = edge_offset(e);
                    }
                }
                for dy in [-1, 1] {
                    let e = canonical_unit_edge(v, GridPoint::new(v.x, v.y + dy));
                    if edges.contains(&e) {
                        v_off = edge_offset(e);
                    }
                }
                junctions_px.push([px + v_off, py + h_off]);
            }
        }

        // Bus marker: midpoint of first straight run from bus origin to first 90° corner or degree >= 3 split
        let bus_marker = net.bus.as_ref().and_then(|bspec| {
            let origin_pt = bspec
                .origin
                .as_ref()
                .and_then(|pr| {
                    schem
                        .component(&pr.comp)
                        .and_then(|c| pin_grid_pos(c, &pr.pin))
                })
                .or_else(|| pin_pts.first().copied())?;
            compute_bus_marker(origin_pt, &edges, &deg, to_px, bspec.width)
        });

        let waypoints_px: Vec<[f32; 2]> = net
            .waypoints
            .iter()
            .map(|&wp| {
                let (wx, wy) = to_px(wp);
                [wx, wy]
            })
            .collect();

        routed_nets.push(RoutedNet {
            net_id: net.id.clone(),
            name: net.name.clone(),
            pinned: !net.waypoints.is_empty() || net.pinned_route.is_some(),
            detached,
            is_bus: net.bus.is_some(),
            bus_width: net.bus.as_ref().and_then(|b| b.width),
            route,
            segments_px,
            junctions_px,
            waypoints_px,
            bus_marker,
        });
    }

    // Compute orthogonal crossings between distinct nets
    let mut crossings = Vec::new();
    for i in 0..routed_nets.len() {
        for j in 0..routed_nets.len() {
            if i == j {
                continue;
            }
            for sh in &routed_nets[i].segments_px {
                if !sh.is_horizontal {
                    continue;
                }
                let hx0 = sh.x1.min(sh.x2);
                let hx1 = sh.x1.max(sh.x2);
                let hy = sh.y1;
                for sv in &routed_nets[j].segments_px {
                    if sv.is_horizontal {
                        continue;
                    }
                    let vx = sv.x1;
                    let vy0 = sv.y1.min(sv.y2);
                    let vy1 = sv.y1.max(sv.y2);
                    let eps = 2.0;
                    if vx > hx0 + eps && vx < hx1 - eps && hy > vy0 + eps && hy < vy1 - eps {
                        crossings.push(CrossingPx {
                            x: vx,
                            y: hy,
                            horiz_net_id: routed_nets[i].net_id.clone(),
                            vert_net_id: routed_nets[j].net_id.clone(),
                        });
                    }
                }
            }
        }
    }

    let _ = CrossingStyle::Straight;
    RoutedSchematic {
        min_gx: bounds.0,
        min_gy: bounds.1,
        max_gx: bounds.2,
        max_gy: bounds.3,
        nets: routed_nets,
        crossings,
        overflow_edges,
    }
}

fn compute_bus_marker<F>(
    origin: GridPoint,
    edges: &BTreeSet<(GridPoint, GridPoint)>,
    deg: &BTreeMap<GridPoint, usize>,
    to_px: F,
    width: Option<u32>,
) -> Option<BusMarkerPx>
where
    F: Fn(GridPoint) -> (f32, f32),
{
    // Find first neighbor leaving `origin`
    let mut adj: BTreeMap<GridPoint, Vec<GridPoint>> = BTreeMap::new();
    for &(a, b) in edges {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let first_nbs = adj.get(&origin)?;
    let next = *first_nbs.first()?;
    let dx = next.x - origin.x;
    let dy = next.y - origin.y;

    // Walk straight from `origin` until first 90° corner or first branching point (deg >= 3)
    let mut cur = next;
    let mut prev = origin;
    loop {
        if deg.get(&cur).copied().unwrap_or(0) >= 3 {
            break;
        }
        let Some(nbs) = adj.get(&cur) else {
            break;
        };
        let forward = nbs
            .iter()
            .copied()
            .find(|&p| p != prev && p.x - cur.x == dx && p.y - cur.y == dy);
        match forward {
            Some(f) => {
                prev = cur;
                cur = f;
            }
            None => break,
        }
    }

    let (x1, y1) = to_px(origin);
    let (x2, y2) = to_px(cur);
    let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt().max(1.0);
    Some(BusMarkerPx {
        x: (x1 + x2) * 0.5,
        y: (y1 + y2) * 0.5,
        dx: (x2 - x1) / len,
        dy: (y2 - y1) / len,
        width,
    })
}

/// Merge touching or overlapping collinear orthogonal segments on the same net so
/// connected symbol pin leads and routed wire segments form a single continuous run.
fn coalesce_collinear_segments(segments: Vec<WireSegmentPx>) -> Vec<WireSegmentPx> {
    let mut horiz: BTreeMap<i32, Vec<(f32, f32, f32)>> = BTreeMap::new();
    let mut vert: BTreeMap<i32, Vec<(f32, f32, f32)>> = BTreeMap::new();
    let mut diag = Vec::new();

    for seg in segments {
        if seg.is_horizontal {
            let a = seg.x1.min(seg.x2);
            let b = seg.x1.max(seg.x2);
            if b - a < 0.05 {
                continue;
            }
            let key = (seg.y1 * 20.0).round() as i32;
            horiz.entry(key).or_default().push((a, b, seg.y1));
        } else if (seg.x1 - seg.x2).abs() < 0.5 {
            let a = seg.y1.min(seg.y2);
            let b = seg.y1.max(seg.y2);
            if b - a < 0.05 {
                continue;
            }
            let key = (seg.x1 * 20.0).round() as i32;
            vert.entry(key).or_default().push((a, b, seg.x1));
        } else {
            diag.push(seg);
        }
    }

    let mut out = Vec::new();
    for mut spans in horiz.into_values() {
        spans.sort_by(|u, v| u.0.partial_cmp(&v.0).unwrap_or(Ordering::Equal));
        let mut cur_a = spans[0].0;
        let mut cur_b = spans[0].1;
        let cur_y = spans[0].2;
        for (a, b, _) in spans.into_iter().skip(1) {
            if a <= cur_b + 0.12 {
                cur_b = cur_b.max(b);
            } else {
                out.push(WireSegmentPx {
                    x1: cur_a,
                    y1: cur_y,
                    x2: cur_b,
                    y2: cur_y,
                    is_horizontal: true,
                });
                cur_a = a;
                cur_b = b;
            }
        }
        out.push(WireSegmentPx {
            x1: cur_a,
            y1: cur_y,
            x2: cur_b,
            y2: cur_y,
            is_horizontal: true,
        });
    }

    for mut spans in vert.into_values() {
        spans.sort_by(|u, v| u.0.partial_cmp(&v.0).unwrap_or(Ordering::Equal));
        let mut cur_a = spans[0].0;
        let mut cur_b = spans[0].1;
        let cur_x = spans[0].2;
        for (a, b, _) in spans.into_iter().skip(1) {
            if a <= cur_b + 0.12 {
                cur_b = cur_b.max(b);
            } else {
                out.push(WireSegmentPx {
                    x1: cur_x,
                    y1: cur_a,
                    x2: cur_x,
                    y2: cur_b,
                    is_horizontal: false,
                });
                cur_a = a;
                cur_b = b;
            }
        }
        out.push(WireSegmentPx {
            x1: cur_x,
            y1: cur_a,
            x2: cur_x,
            y2: cur_b,
            is_horizontal: false,
        });
    }

    out.extend(diag);
    out
}
