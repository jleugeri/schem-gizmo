//! Grid channel router implementing:
//! - Fixed per-cell directional routing capacities + net-conditional MOSFET gate pass-through
//! - Negotiated-congestion iterative A* heuristic rectilinear Steiner tree (late/rare splitting)
//! - Pinned-net preservation when components move
//! - Multi-track parallel spacing within shared cell channels
//! - Branching junction `<circle>` detection (same-net degree >= 3)
//! - Orthogonal crossing detection (`Straight` vs `Hop` arc bridge)
//! - Bus marker placement between bus start and first corner or split

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::ir::{CrossingStyle, GridPoint, GridSegment, NetRoute, Schematic};
use crate::routing::fragments::{Fragment, net_fragments};
use crate::routing::{RouteTask, RoutingProblem, WireRouter, default_router};
use crate::symbols::{
    all_component_pins, build_edge_policies, canonical_unit_edge, component_center_grid,
    pin_grid_pos, pin_leads_world,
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
    /// Where this net's name labels go (labelled parts of cut / virtual nets).
    pub labels: Vec<NetLabelAnchor>,
    /// Number of separately drawn parts (1 = drawn whole).
    pub parts: usize,
}

/// A net-name label position: the label sits next to `(x, y)` on the side `dir` points to.
#[derive(Clone, Debug, Serialize)]
pub struct NetLabelAnchor {
    pub x: f32,
    pub y: f32,
    pub dir: [f32; 2],
}

fn fragment_task_id(net_id: &str, k: usize, parts: usize) -> String {
    if parts <= 1 {
        net_id.to_string()
    } else {
        format!("{net_id}#{k}")
    }
}

/// Midpoint of the longest straight run of `edges`, with the label side: above a horizontal run,
/// right of a vertical one.
fn longest_run_anchor(
    edges: &BTreeSet<(GridPoint, GridPoint)>,
    to_px: &impl Fn(GridPoint) -> (f32, f32),
) -> Option<(f32, f32, [f32; 2])> {
    let mut best: Option<(i32, bool, GridPoint, GridPoint)> = None;
    for horizontal in [true, false] {
        let mut lines: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
        for &(a, b) in edges {
            if horizontal && a.y == b.y {
                lines.entry(a.y).or_default().push(a.x.min(b.x));
            } else if !horizontal && a.x == b.x {
                lines.entry(a.x).or_default().push(a.y.min(b.y));
            }
        }
        for (line, mut starts) in lines {
            starts.sort();
            let mut i = 0;
            while i < starts.len() {
                let s0 = starts[i];
                let mut end = s0 + 1;
                while i + 1 < starts.len() && starts[i + 1] == end {
                    i += 1;
                    end += 1;
                }
                let len = end - s0;
                // Prefer horizontal runs: a vertical one must be clearly longer.
                let score = if horizontal { len * 2 } else { len };
                if best.is_none_or(|(b, ..)| score > b) {
                    let (a, b) = if horizontal {
                        (GridPoint::new(s0, line), GridPoint::new(end, line))
                    } else {
                        (GridPoint::new(line, s0), GridPoint::new(line, end))
                    };
                    best = Some((score, horizontal, a, b));
                }
                i += 1;
            }
        }
    }
    let (_, horizontal, a, b) = best?;
    let (ax, ay) = to_px(a);
    let (bx, by) = to_px(b);
    let dir = if horizontal { [0.0, -1.0] } else { [1.0, 0.0] };
    Some(((ax + bx) * 0.5, (ay + by) * 0.5, dir))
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

/// Length of a labelled pin stub (single-pin part of a cut or virtual net), in grid cells.
pub const NET_LABEL_STUB_CELLS: f32 = 0.45;

/// Route all nets of `schem` (whole, or per part when cut) with the default [`WireRouter`], then
/// assign parallel track offsets and compute stubs, label anchors, junction dots, crossings and
/// bus markers.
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
        if let Some(f) = c.nest.frame.filter(|_| c.nest.expanded) {
            min_gx = min_gx.min(f[0]);
            min_gy = min_gy.min(f[1]);
            max_gx = max_gx.max(f[2]);
            max_gy = max_gy.max(f[3]);
        }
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
    // One more cell on a side where an edge input port's pentagon pushes its label outward.
    let extra = |side: crate::ir::PortSide| {
        i32::from(schem.components.iter().any(|c| {
            c.port_side == side && crate::symbols::port_symbol_reach(c, &schem.options) > 0.0
        }))
    };
    let bounds = (
        min_gx - 2 - extra(crate::ir::PortSide::Left),
        min_gy - 2 - extra(crate::ir::PortSide::Top),
        max_gx + 2 + extra(crate::ir::PortSide::Right),
        max_gy + 2 + extra(crate::ir::PortSide::Bottom),
    );

    let mut policies = build_edge_policies(&schem.components, &pin_to_net);
    crate::symbols::port_entry_policies(&schem.components, &schem.options, &mut policies);
    crate::hier::frame_policies(schem, &mut policies);
    let default_cap = schem.options.default_channel_cap.max(1);

    // One routing task per drawn part of each net.
    let fragments: BTreeMap<String, Vec<Fragment>> = schem
        .nets
        .iter()
        .map(|n| (n.id.clone(), net_fragments(schem, n)))
        .collect();
    let mut tasks = Vec::new();
    for net in &schem.nets {
        if let Some(pinned) = &net.pinned_route {
            tasks.push(RouteTask {
                id: net.id.clone(),
                net_id: net.id.clone(),
                terminals: net_pin_pts[&net.id].clone(),
                waypoints: Vec::new(),
                fixed: Some(route_to_unit_edges(pinned)),
            });
            continue;
        }
        let frags = &fragments[&net.id];
        for (k, f) in frags.iter().enumerate() {
            let mut terminals: Vec<GridPoint> = Vec::new();
            for pr in &f.pins {
                if let Some(pt) = schem
                    .component(&pr.comp)
                    .and_then(|c| pin_grid_pos(c, &pr.pin))
                    && !terminals.contains(&pt)
                {
                    terminals.push(pt);
                }
            }
            let whole = frags.len() == 1;
            if terminals.len() < 2 && !(whole && !net.waypoints.is_empty()) {
                continue;
            }
            tasks.push(RouteTask {
                id: fragment_task_id(&net.id, k, frags.len()),
                net_id: net.id.clone(),
                terminals,
                waypoints: if whole {
                    net.waypoints.clone()
                } else {
                    Vec::new()
                },
                fixed: None,
            });
        }
    }
    let solution = default_router().route(&RoutingProblem {
        bounds,
        policies: &policies,
        default_cap,
        tasks: tasks.clone(),
    });
    let overflow_edges = solution.overflow_edges;
    let mut net_edges: BTreeMap<String, BTreeSet<(GridPoint, GridPoint)>> = BTreeMap::new();
    for t in &tasks {
        if let Some(es) = solution.edges.get(&t.id) {
            net_edges
                .entry(t.net_id.clone())
                .or_default()
                .extend(es.iter().copied());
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
    let ox = -bounds.0 as f32 * cell_px;
    let oy = -bounds.1 as f32 * cell_px;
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
        // Labelled parts of cut / virtual nets: a single device pin gets a short outward stub with
        // the label at its end; a wired part carries the label on its longest straight run.
        let mut labels = Vec::new();
        let frags = &fragments[&net.id];
        for (k, f) in frags.iter().enumerate().filter(|(_, f)| f.labelled) {
            let task_edges = solution
                .edges
                .get(&fragment_task_id(&net.id, k, frags.len()))
                .filter(|es| !es.is_empty());
            if let Some(es) = task_edges {
                if let Some((x, y, dir)) = longest_run_anchor(es, &to_px) {
                    labels.push(NetLabelAnchor { x, y, dir });
                }
                continue;
            }
            let Some(pr) = f.pins.first() else { continue };
            let Some(comp) = schem.component(&pr.comp) else {
                continue;
            };
            let (cx, cy) = to_px(component_center_grid(comp));
            if let Some((a, b)) = crate::symbols::pin_stub_world(
                comp,
                &pr.pin,
                cx,
                cy,
                cell_px,
                NET_LABEL_STUB_CELLS * cell_px,
            ) {
                segments_px.push(WireSegmentPx {
                    x1: a.0,
                    y1: a.1,
                    x2: b.0,
                    y2: b.1,
                    is_horizontal: (a.1 - b.1).abs() < 0.5,
                });
                labels.push(NetLabelAnchor {
                    x: b.0,
                    y: b.1,
                    dir: [(b.0 - a.0).signum(), (b.1 - a.1).signum()],
                });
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
            labels,
            parts: frags.len(),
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
