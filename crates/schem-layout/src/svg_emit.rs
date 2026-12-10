//! Deterministic layered SVG + selective probe-driven `gizmo-core` `*.keyframes.json` emitter:
//! 1. `#wires-layer`: base schematic wires (with connected symbol pin leads merged in!),
//!    junction `<circle>` markers, bus slashes, `Straight`/`Hop` crossings.
//! 2. `#probes-path-layer`: optional signal-path COPIES for active probes:
//!    - Voltage probes: glow + colored overlay path spanning normalized `< 0`, `0..1`, and `> 1`.
//!    - Current probes: a dashed flow overlay path that runs by itself (an SVG `<animate>` on its
//!      dash offset); the current only sets how far it runs per second (speed and direction),
//!      its width and opacity. No key is integrated over time.
//! 3. `#symbols-layer`: authentic CircuiTikZ vector bodies + floating pin stubs + clickable pin hit targets.
//! 4. `#probes-overlay-layer`: generalized component-owned state overlays (e.g. rotating MOSFET switch arm).
//! 5. `#labels-layer`: post-routing movable KaTeX `<foreignObject>` labels using direct absolute `x`/`y`
//!    (cross-browser Safari/Chrome/Firefox safe), borderless & fill-less at rest, opaque pill on hover.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use serde_json::{Map, Value as JsonValue};

use crate::grid::PixelOccupancyGrid;
use crate::ir::{ComponentKind, CrossingStyle, Probe, ProbeKind, Schematic};
use crate::router::{RoutedNet, RoutedSchematic, WireSegmentPx};
use crate::symbols::{
    all_component_pins, component_center_grid, component_output_pin, component_state_keyframes,
    default_label_offset, isource_through_segment_world, pin_body_endpoint_world, pin_grid_pos,
    pin_positive_current_flows_out_comp, render_component_state_overlay_svg, render_symbol_svg,
};

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn tex_to_plain_svg_label(tex: &str) -> String {
    crate::texsvg::tex_to_plain(tex)
}

type PtKey = (i32, i32);
type WireGraph = (BTreeMap<PtKey, (f32, f32)>, Vec<(PtKey, PtKey)>);
type NetBranches = (BTreeMap<PtKey, (f32, f32)>, Vec<WireBranch>);

fn pt_key(x: f32, y: f32) -> PtKey {
    ((x * 10.0).round() as i32, (y * 10.0).round() as i32)
}

/// Split orthogonal segments at any interior T-junction where another segment's endpoint lies
/// strictly inside a segment, returning atomic graph edges `(a_key, b_key)` + coordinate lookup.
fn split_segments_at_junctions(segments: &[WireSegmentPx]) -> WireGraph {
    let mut coords: BTreeMap<PtKey, (f32, f32)> = BTreeMap::new();
    let mut all_pts: Vec<(f32, f32)> = Vec::new();
    for s in segments {
        let ka = pt_key(s.x1, s.y1);
        let kb = pt_key(s.x2, s.y2);
        coords.entry(ka).or_insert((s.x1, s.y1));
        coords.entry(kb).or_insert((s.x2, s.y2));
        all_pts.push((s.x1, s.y1));
        all_pts.push((s.x2, s.y2));
    }

    let mut seen: BTreeSet<(PtKey, PtKey)> = BTreeSet::new();
    let mut edges: Vec<(PtKey, PtKey)> = Vec::new();

    for s in segments {
        if s.is_horizontal {
            let y = s.y1;
            let lo = s.x1.min(s.x2);
            let hi = s.x1.max(s.x2);
            let mut xs = vec![lo, hi];
            for &(px, py) in &all_pts {
                if (py - y).abs() < 0.25 && px > lo + 0.15 && px < hi - 0.15 {
                    xs.push(px);
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for w in xs.windows(2) {
                if w[1] - w[0] < 0.05 {
                    continue;
                }
                let ka = pt_key(w[0], y);
                let kb = pt_key(w[1], y);
                if ka == kb {
                    continue;
                }
                coords.entry(ka).or_insert((w[0], y));
                coords.entry(kb).or_insert((w[1], y));
                let canon = if ka <= kb { (ka, kb) } else { (kb, ka) };
                if seen.insert(canon) {
                    edges.push(canon);
                }
            }
        } else if (s.x1 - s.x2).abs() < 0.5 {
            let x = s.x1;
            let lo = s.y1.min(s.y2);
            let hi = s.y1.max(s.y2);
            let mut ys = vec![lo, hi];
            for &(px, py) in &all_pts {
                if (px - x).abs() < 0.25 && py > lo + 0.15 && py < hi - 0.15 {
                    ys.push(py);
                }
            }
            ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for w in ys.windows(2) {
                if w[1] - w[0] < 0.05 {
                    continue;
                }
                let ka = pt_key(x, w[0]);
                let kb = pt_key(x, w[1]);
                if ka == kb {
                    continue;
                }
                coords.entry(ka).or_insert((x, w[0]));
                coords.entry(kb).or_insert((x, w[1]));
                let canon = if ka <= kb { (ka, kb) } else { (kb, ka) };
                if seen.insert(canon) {
                    edges.push(canon);
                }
            }
        } else {
            let ka = pt_key(s.x1, s.y1);
            let kb = pt_key(s.x2, s.y2);
            if ka != kb {
                let canon = if ka <= kb { (ka, kb) } else { (kb, ka) };
                if seen.insert(canon) {
                    edges.push(canon);
                }
            }
        }
    }

    (coords, edges)
}

/// Append a directed step `a -> b` onto an already-started SVG path `d` (which ends at `a`),
/// inserting upward curved bridge arcs for any crossing hops along horizontal steps.
fn append_oriented_step(
    d: &mut String,
    a: (f32, f32),
    b: (f32, f32),
    net_hops: Option<&Vec<(f32, f32)>>,
    hop_r: f32,
) {
    let is_h = (a.1 - b.1).abs() < 0.5;
    if !is_h || net_hops.is_none() {
        let _ = write!(d, " L {:.2},{:.2}", b.0, b.1);
        return;
    }

    let y = a.1;
    let left = a.0.min(b.0);
    let right = a.0.max(b.0);
    let forward = b.0 >= a.0;

    let mut hop_xs: Vec<f32> = net_hops
        .unwrap()
        .iter()
        .filter(|&&(hx, hy)| {
            (hy - y).abs() < 1.5 && hx > left + hop_r + 1.0 && hx < right - hop_r - 1.0
        })
        .map(|&(hx, _)| hx)
        .collect();
    if hop_xs.is_empty() {
        let _ = write!(d, " L {:.2},{:.2}", b.0, b.1);
        return;
    }

    if forward {
        hop_xs.sort_by(|u, v| u.partial_cmp(v).unwrap_or(std::cmp::Ordering::Equal));
        let mut cur_x = a.0;
        for xc in hop_xs {
            let p_before = (xc - hop_r).max(cur_x);
            let p_after = (xc + hop_r).min(b.0);
            if p_after <= p_before + 0.5 {
                continue;
            }
            let r = (p_after - p_before) * 0.5;
            let _ = write!(
                d,
                " L {p_before:.2},{y:.2} A {r:.2},{r:.2} 0 0 1 {p_after:.2},{y:.2}"
            );
            cur_x = p_after;
        }
        if cur_x < b.0 - 0.1 {
            let _ = write!(d, " L {:.2},{:.2}", b.0, y);
        }
    } else {
        hop_xs.sort_by(|u, v| v.partial_cmp(u).unwrap_or(std::cmp::Ordering::Equal));
        let mut cur_x = a.0;
        for xc in hop_xs {
            let p_before = (xc + hop_r).min(cur_x);
            let p_after = (xc - hop_r).max(b.0);
            if p_before <= p_after + 0.5 {
                continue;
            }
            let r = (p_before - p_after) * 0.5;
            // Right-to-left: sweep=0 arches upward identically to left-to-right sweep=1
            let _ = write!(
                d,
                " L {p_before:.2},{y:.2} A {r:.2},{r:.2} 0 0 0 {p_after:.2},{y:.2}"
            );
            cur_x = p_after;
        }
        if cur_x > b.0 + 0.1 {
            let _ = write!(d, " L {:.2},{:.2}", b.0, y);
        }
    }
}

/// Decompose a set of directed edges `(u -> v)` into minimal continuous polylines (`M ... L ...`)
/// so corners share crisp SVG `stroke-linejoin: round` and dashed animations march smoothly.
fn emit_directed_polylines(
    coords: &BTreeMap<PtKey, (f32, f32)>,
    directed_edges: &[(PtKey, PtKey)],
    net_hops: Option<&Vec<(f32, f32)>>,
    hop_r: f32,
) -> String {
    if directed_edges.is_empty() {
        return String::new();
    }
    let mut out_adj: BTreeMap<PtKey, Vec<usize>> = BTreeMap::new();
    let mut in_deg: BTreeMap<PtKey, usize> = BTreeMap::new();
    for (idx, &(u, v)) in directed_edges.iter().enumerate() {
        out_adj.entry(u).or_default().push(idx);
        *in_deg.entry(v).or_default() += 1;
        in_deg.entry(u).or_default();
    }

    let mut used = vec![false; directed_edges.len()];
    let mut start_nodes: Vec<PtKey> = out_adj
        .keys()
        .copied()
        .filter(|k| in_deg.get(k).copied().unwrap_or(0) == 0)
        .collect();
    for &k in out_adj.keys() {
        if !start_nodes.contains(&k) {
            start_nodes.push(k);
        }
    }

    let mut path_d = String::new();
    for start in start_nodes {
        while let Some(first_edge) = out_adj
            .get(&start)
            .and_then(|list| list.iter().copied().find(|&ei| !used[ei]))
        {
            used[first_edge] = true;
            let (u0, mut cur) = directed_edges[first_edge];
            let p0 = coords[&u0];
            let p1 = coords[&cur];
            if !path_d.is_empty() {
                path_d.push(' ');
            }
            let _ = write!(path_d, "M {:.2},{:.2}", p0.0, p0.1);
            append_oriented_step(&mut path_d, p0, p1, net_hops, hop_r);
            let mut prev_dir = (p1.0 - p0.0, p1.1 - p0.1);

            loop {
                // Prefer straight continuation when continuing through a node
                let next_edge = out_adj.get(&cur).and_then(|list| {
                    let avail: Vec<usize> = list.iter().copied().filter(|&ei| !used[ei]).collect();
                    if avail.is_empty() {
                        return None;
                    }
                    let pa = coords[&cur];
                    avail
                        .iter()
                        .copied()
                        .find(|&ei| {
                            let pb = coords[&directed_edges[ei].1];
                            let dx = pb.0 - pa.0;
                            let dy = pb.1 - pa.1;
                            (prev_dir.0.abs() > 0.1 && dx.abs() > 0.1)
                                || (prev_dir.1.abs() > 0.1 && dy.abs() > 0.1)
                        })
                        .or_else(|| avail.first().copied())
                });
                let Some(ei) = next_edge else {
                    break;
                };
                used[ei] = true;
                let pa = coords[&cur];
                let nxt = directed_edges[ei].1;
                let pb = coords[&nxt];
                append_oriented_step(&mut path_d, pa, pb, net_hops, hop_r);
                prev_dir = (pb.0 - pa.0, pb.1 - pa.1);
                cur = nxt;
            }
        }
    }
    path_d
}

/// Orient all edges of a net away from (or into) a starting world coordinate using BFS from the
/// closest graph vertex (e.g. a probed pin's inner body endpoint).
fn build_oriented_net_path_d(
    rnet: &RoutedNet,
    root_pt: Option<(f32, f32)>,
    flow_outward: bool,
    hops_by_net: &BTreeMap<&str, Vec<(f32, f32)>>,
    hop_r: f32,
) -> String {
    let (coords, edges) = split_segments_at_junctions(&rnet.segments_px);
    if edges.is_empty() {
        return String::new();
    }

    let mut adj: BTreeMap<PtKey, Vec<(PtKey, usize)>> = BTreeMap::new();
    for (ei, &(a, b)) in edges.iter().enumerate() {
        adj.entry(a).or_default().push((b, ei));
        adj.entry(b).or_default().push((a, ei));
    }

    let mut edge_seen = vec![false; edges.len()];
    let mut directed: Vec<(PtKey, PtKey)> = Vec::with_capacity(edges.len());

    // Pick initial root closest to `root_pt` (or smallest leaf vertex if no root provided)
    let first_root = if let Some((rx, ry)) = root_pt {
        coords
            .iter()
            .min_by(|(_, a), (_, b)| {
                let da = (a.0 - rx).powi(2) + (a.1 - ry).powi(2);
                let db = (b.0 - rx).powi(2) + (b.1 - ry).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(&k, _)| k)
    } else {
        adj.iter()
            .find(|(_, nbs)| nbs.len() == 1)
            .or_else(|| adj.iter().next())
            .map(|(&k, _)| k)
    };

    let run_bfs = |start: PtKey, edge_seen: &mut [bool], directed: &mut Vec<(PtKey, PtKey)>| {
        let mut q = VecDeque::new();
        let mut visited_nodes = BTreeSet::new();
        visited_nodes.insert(start);
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            if let Some(nbs) = adj.get(&u) {
                for &(v, ei) in nbs {
                    if !edge_seen[ei] {
                        edge_seen[ei] = true;
                        if flow_outward {
                            directed.push((u, v));
                        } else {
                            directed.push((v, u));
                        }
                        if visited_nodes.insert(v) {
                            q.push_back(v);
                        }
                    }
                }
            }
        }
    };

    if let Some(r) = first_root {
        run_bfs(r, &mut edge_seen, &mut directed);
    }
    // Cover any remaining disconnected component (e.g. detached pinned net)
    for (ei, &(a, _)) in edges.iter().enumerate() {
        if !edge_seen[ei] {
            run_bfs(a, &mut edge_seen, &mut directed);
        }
    }

    let net_hops = hops_by_net.get(rnet.net_id.as_str());
    emit_directed_polylines(&coords, &directed, net_hops, hop_r)
}

#[derive(Clone, Debug)]
struct WireBranch {
    d: String,
    start: PtKey,
    end: PtKey,
    ends_at_branch: bool,
}

/// Decompose a net into source -> branch -> sink directed polylines.
/// Each branch runs from the net's primary source (or a degree >= 3 branch point)
/// strictly to the next branch point or sink/leaf; the first incoming branch to any
/// branch point is marked `ends_at_branch = true` so the junction circle is drawn
/// as `marker-end="url(#schem-branch-dot)"`.
#[allow(clippy::too_many_arguments)]
fn decompose_net_branches(
    schem: &Schematic,
    rnet: &RoutedNet,
    ox: f32,
    oy: f32,
    cell_px: f32,
    hops_by_net: &BTreeMap<&str, Vec<(f32, f32)>>,
    hop_r: f32,
) -> (BTreeMap<PtKey, (f32, f32)>, Vec<WireBranch>) {
    let (coords, edges) = split_segments_at_junctions(&rnet.segments_px);
    if edges.is_empty() {
        return (coords, Vec::new());
    }

    let mut adj: BTreeMap<PtKey, Vec<(PtKey, usize)>> = BTreeMap::new();
    for (ei, &(a, b)) in edges.iter().enumerate() {
        adj.entry(a).or_default().push((b, ei));
        adj.entry(b).or_default().push((a, ei));
    }

    // Choose source root: first current-source pin on this net (fallback: first pin / leaf)
    let source_pt = schem.net(&rnet.net_id).and_then(|net| {
        net.pins
            .iter()
            .find_map(|pr| {
                let c = schem.component(&pr.comp)?;
                if pin_positive_current_flows_out_comp(c, &pr.pin) {
                    pin_body_endpoint_world(c, &pr.pin, ox, oy, cell_px)
                } else {
                    None
                }
            })
            .or_else(|| {
                net.pins.first().and_then(|pr| {
                    let c = schem.component(&pr.comp)?;
                    pin_body_endpoint_world(c, &pr.pin, ox, oy, cell_px)
                })
            })
    });

    let first_root = if let Some((rx, ry)) = source_pt {
        coords
            .iter()
            .min_by(|(_, a), (_, b)| {
                let da = (a.0 - rx).powi(2) + (a.1 - ry).powi(2);
                let db = (b.0 - rx).powi(2) + (b.1 - ry).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(&k, _)| k)
    } else {
        adj.iter()
            .find(|(_, nbs)| nbs.len() == 1)
            .or_else(|| adj.iter().next())
            .map(|(&k, _)| k)
    };

    // BFS orient every edge away from source root
    let mut edge_seen = vec![false; edges.len()];
    let mut directed: Vec<(PtKey, PtKey)> = Vec::with_capacity(edges.len());
    let run_bfs = |start: PtKey, edge_seen: &mut [bool], directed: &mut Vec<(PtKey, PtKey)>| {
        let mut q = VecDeque::new();
        let mut vis = BTreeSet::new();
        vis.insert(start);
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            if let Some(nbs) = adj.get(&u) {
                for &(v, ei) in nbs {
                    if !edge_seen[ei] {
                        edge_seen[ei] = true;
                        directed.push((u, v));
                        if vis.insert(v) {
                            q.push_back(v);
                        }
                    }
                }
            }
        }
    };
    if let Some(r) = first_root {
        run_bfs(r, &mut edge_seen, &mut directed);
    }
    for (ei, &(a, _)) in edges.iter().enumerate() {
        if !edge_seen[ei] {
            run_bfs(a, &mut edge_seen, &mut directed);
        }
    }

    let branch_nodes: BTreeSet<PtKey> = adj
        .iter()
        .filter(|(_, nbs)| nbs.len() >= 3)
        .map(|(&k, _)| k)
        .collect();

    let mut out_adj: BTreeMap<PtKey, Vec<usize>> = BTreeMap::new();
    let mut in_deg: BTreeMap<PtKey, usize> = BTreeMap::new();
    for (idx, &(u, v)) in directed.iter().enumerate() {
        out_adj.entry(u).or_default().push(idx);
        *in_deg.entry(v).or_default() += 1;
        in_deg.entry(u).or_default();
    }

    let mut start_nodes: Vec<PtKey> = Vec::new();
    if let Some(r) = first_root {
        start_nodes.push(r);
    }
    for &k in out_adj.keys() {
        if (in_deg.get(&k).copied().unwrap_or(0) == 0 || branch_nodes.contains(&k))
            && !start_nodes.contains(&k)
        {
            start_nodes.push(k);
        }
    }
    for &k in out_adj.keys() {
        if !start_nodes.contains(&k) {
            start_nodes.push(k);
        }
    }

    let net_hops = hops_by_net.get(rnet.net_id.as_str());
    let mut used = vec![false; directed.len()];
    let mut marked_branches: BTreeSet<PtKey> = BTreeSet::new();
    let mut branches = Vec::new();

    for start in start_nodes {
        while let Some(first_edge) = out_adj
            .get(&start)
            .and_then(|list| list.iter().copied().find(|&ei| !used[ei]))
        {
            used[first_edge] = true;
            let (u0, mut cur) = directed[first_edge];
            let p0 = coords[&u0];
            let p1 = coords[&cur];
            let mut d = format!("M {:.2},{:.2}", p0.0, p0.1);
            append_oriented_step(&mut d, p0, p1, net_hops, hop_r);

            while !branch_nodes.contains(&cur) {
                let next_edge = out_adj
                    .get(&cur)
                    .and_then(|list| list.iter().copied().find(|&ei| !used[ei]));
                let Some(ei) = next_edge else {
                    break;
                };
                used[ei] = true;
                let pa = coords[&cur];
                let nxt = directed[ei].1;
                let pb = coords[&nxt];
                append_oriented_step(&mut d, pa, pb, net_hops, hop_r);
                cur = nxt;
            }

            let ends_at_branch = branch_nodes.contains(&cur) && marked_branches.insert(cur);
            branches.push(WireBranch {
                d,
                start: u0,
                end: cur,
                ends_at_branch,
            });
        }
    }

    (coords, branches)
}

/// Find the specific branch path `d` corresponding to a probed source or sink pin on `rnet`.
/// Every branch is already oriented source -> sink, so positive current flows source -> sink.
fn branch_path_for_pin(
    coords: &BTreeMap<PtKey, (f32, f32)>,
    branches: &[WireBranch],
    pin_body_pt: (f32, f32),
    is_source: bool,
) -> String {
    if branches.is_empty() {
        return String::new();
    }
    if branches.len() == 1 {
        return branches[0].d.clone();
    }
    let dist2 = |k: PtKey| -> f32 {
        coords
            .get(&k)
            .map(|&(x, y)| (x - pin_body_pt.0).powi(2) + (y - pin_body_pt.1).powi(2))
            .unwrap_or(f32::INFINITY)
    };
    let best = branches
        .iter()
        .min_by(|a, b| {
            let da = if is_source {
                dist2(a.start).min(dist2(a.end) + 1e4)
            } else {
                dist2(a.end).min(dist2(a.start) + 1e4)
            };
            let db = if is_source {
                dist2(b.start).min(dist2(b.end) + 1e4)
            } else {
                dist2(b.end).min(dist2(b.start) + 1e4)
            };
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap();
    best.d.clone()
}

fn build_net_path_d(
    rnet: &RoutedNet,
    hops_by_net: &BTreeMap<&str, Vec<(f32, f32)>>,
    hop_r: f32,
) -> String {
    build_oriented_net_path_d(rnet, None, true, hops_by_net, hop_r)
}

fn probe_anchor_px(
    schem: &Schematic,
    routed: &RoutedSchematic,
    probe: &Probe,
    ox: f32,
    oy: f32,
    cell_px: f32,
) -> Option<(f32, f32)> {
    match &probe.kind {
        ProbeKind::Voltage { net_id } => {
            let rnet = routed.nets.iter().find(|n| &n.net_id == net_id)?;
            if let Some(j) = rnet.junctions_px.first() {
                return Some((j[0], j[1]));
            }
            let seg = rnet.segments_px.first()?;
            Some(((seg.x1 + seg.x2) * 0.5, (seg.y1 + seg.y2) * 0.5))
        }
        ProbeKind::Current { comp_id, pin } => {
            let c = schem.component(comp_id)?;
            if pin == "thru" {
                let center = component_center_grid(c);
                return Some((
                    ox + center.x as f32 * cell_px,
                    oy + center.y as f32 * cell_px,
                ));
            }
            let pt = pin_grid_pos(c, pin)?;
            Some((ox + pt.x as f32 * cell_px, oy + pt.y as f32 * cell_px))
        }
        ProbeKind::ComponentState { comp_id, .. } => {
            let c = schem.component(comp_id)?;
            let center = component_center_grid(c);
            Some((
                ox + center.x as f32 * cell_px,
                oy + center.y as f32 * cell_px,
            ))
        }
    }
}

fn default_probe_label_offset(probe: &Probe) -> [f32; 2] {
    match &probe.kind {
        ProbeKind::Voltage { .. } => [0.0, -20.0],
        ProbeKind::Current { .. } => [34.0, 0.0],
        ProbeKind::ComponentState { .. } => [34.0, 0.0],
    }
}

/// Data attributes describing which net/component/pin a probe is attached to,
/// used by the editor's "Probes: Selected / All" visibility mode.
fn probe_target_attrs(schem: &Schematic, probe: &Probe) -> String {
    match &probe.kind {
        ProbeKind::Voltage { net_id } => {
            // List any MOSFET whose gate connects to this net AND any component whose output pin
            // (e.g. VSource.p, Comparator.out, logic gate y/out, Port.p) connects to this net!
            let linked_comps: Vec<&str> = schem
                .net(net_id)
                .map(|n| {
                    n.pins
                        .iter()
                        .filter(|pr| {
                            pr.pin == "g"
                                || schem
                                    .component(&pr.comp)
                                    .and_then(|c| component_output_pin(c.kind))
                                    .is_some_and(|op| op == pr.pin)
                        })
                        .map(|pr| pr.comp.as_str())
                        .collect()
                })
                .unwrap_or_default();
            format!(
                r##"data-probe-net="{}" data-probe-comps="{}""##,
                escape_xml(net_id),
                escape_xml(&linked_comps.join(",")),
            )
        }
        ProbeKind::Current { comp_id, pin } => {
            if pin == "thru" {
                let mut nets: Vec<&str> = Vec::new();
                for p in ["n", "p"] {
                    if let Some(n) = schem.net_for_pin(comp_id, p)
                        && !nets.contains(&n.id.as_str())
                    {
                        nets.push(n.id.as_str());
                    }
                }
                let primary_net = nets.first().copied().unwrap_or("");
                format!(
                    r##"data-probe-comp="{}" data-probe-net="{}" data-probe-nets="{}""##,
                    escape_xml(comp_id),
                    escape_xml(primary_net),
                    escape_xml(&nets.join(",")),
                )
            } else {
                let net_id = schem
                    .net_for_pin(comp_id, pin)
                    .map(|n| n.id.as_str())
                    .unwrap_or("");
                format!(
                    r##"data-probe-comp="{}" data-probe-pin="{}.{}" data-probe-net="{}""##,
                    escape_xml(comp_id),
                    escape_xml(comp_id),
                    escape_xml(pin),
                    escape_xml(net_id),
                )
            }
        }
        ProbeKind::ComponentState { comp_id, .. } => {
            format!(r##"data-probe-comp="{}""##, escape_xml(comp_id))
        }
    }
}

/// A gizmo svg view of `schem`: the clean drawing and its keyframes (what a gizmo instance's
/// `views/<slot>/view.svg` and `keyframes.json` hold). Used by `export_gizmo`, the editor's
/// Studio hand-off and the `schem` gizmo instance editor, so they all write the same files.
pub fn gizmo_view(schem: &Schematic) -> (String, JsonValue) {
    let routed = crate::router::route_schematic(schem);
    (
        render_svg_with_mode(schem, &routed, false, false),
        generate_keyframes_json(schem, &routed),
    )
}

/// Render a routed [`Schematic`] into a clean, self-contained inline SVG string.
/// When `show_grid` is `false`, renders a clean final gizmo SVG (no grid, no editor hit targets or hover cursors).
pub fn render_svg(schem: &Schematic, routed: &RoutedSchematic, show_grid: bool) -> String {
    render_svg_with_mode(schem, routed, show_grid, show_grid)
}

/// Render a routed [`Schematic`] with independent `show_grid` and `editor_mode` flags
/// (used by the interactive editor so toggling the grid keeps pin/wire/component hit targets active).
pub fn render_svg_with_mode(
    schem: &Schematic,
    routed: &RoutedSchematic,
    show_grid: bool,
    editor_mode: bool,
) -> String {
    let cell_px = schem.options.cell_px;
    let cols = (routed.max_gx - routed.min_gx).max(6);
    let rows = (routed.max_gy - routed.min_gy).max(6);
    let width = cols as f32 * cell_px;
    let height = rows as f32 * cell_px;
    let ox = -(routed.min_gx) as f32 * cell_px;
    let oy = -(routed.min_gy) as f32 * cell_px;

    let has_v_glow = schem
        .probes
        .iter()
        .any(|p| matches!(p.kind, ProbeKind::Voltage { .. }) && p.show_path_effect);

    // Track which pins on each component are connected to a net
    let mut connected_by_comp: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for net in &schem.nets {
        for pr in &net.pins {
            connected_by_comp
                .entry(pr.comp.clone())
                .or_default()
                .insert(pr.pin.clone());
        }
    }

    let mut svg = String::with_capacity(20_480);
    let _ = writeln!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.1}" height="{height:.1}" viewBox="0 0 {width:.1} {height:.1}" data-origin-x="{ox:.2}" data-origin-y="{oy:.2}" data-cell-px="{cell_px:.2}" role="img" aria-label="{title}">"##,
        title = escape_xml(&schem.name),
    );

    svg.push_str("  <defs>\n");
    svg.push_str(
        r##"    <marker id="schem-branch-dot" viewBox="-4 -4 8 8" refX="0" refY="0" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse">
      <circle cx="0" cy="0" r="2.8" fill="#0f172a"/>
    </marker>
"##,
    );
    if has_v_glow {
        // User-space region: a percentage region of a straight wire's zero-height bbox is
        // empty, which would hide the glow on every perfectly horizontal/vertical net.
        let _ = writeln!(
            svg,
            r##"    <filter id="schem-v-glow" filterUnits="userSpaceOnUse" x="0" y="0" width="{width:.1}" height="{height:.1}">
      <feGaussianBlur stdDeviation="2.8" result="blur"/>
    </filter>"##
        );
    }
    svg.push_str("  </defs>\n");

    svg.push_str(
        r##"  <style>
    .schem-wire { fill: none; stroke: #0f172a; stroke-width: 1.2; stroke-linecap: round; stroke-linejoin: round; }
    .schem-wire.bus { stroke-width: 2.6; }
    .schem-junction { fill: #0f172a; stroke: none; }
    .schem-bus-tick { stroke: #0f172a; stroke-width: 1.5; stroke-linecap: round; }
    .probe-v-glow { fill: none; stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
    .probe-v-tint { fill: none; stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
    .probe-i-flow { fill: none; stroke-dasharray: 5 5; stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
    svg.has-html-labels #labels-layer { display: none; }
"##,
    );
    if editor_mode {
        svg.push_str(
            r##"    .schem-wire-hit { fill: none; stroke: transparent; stroke-width: 12; cursor: pointer; }
    .schem-net.pinned .schem-wire { stroke: #1d4ed8; }
    .schem-net.detached .schem-wire { stroke: #dc2626; stroke-dasharray: 4 3; }
    .schem-net:hover .schem-wire { stroke: #2563eb; }
    .schem-net.pinned .schem-junction { fill: #1d4ed8; }
    .schem-pin-hit { fill: transparent; stroke: transparent; stroke-width: 1.4; cursor: crosshair; transition: fill 0.1s, stroke 0.1s; }
    .schem-pin-hit:hover { fill: rgba(37, 99, 235, 0.22); stroke: #2563eb; }
    .schem-pin-hit.selected-pin { fill: rgba(37, 99, 235, 0.35); stroke: #1d4ed8; }
    .schem-pin-hit.multi-selected-pin { fill: rgba(217, 119, 6, 0.35); stroke: #d97706; stroke-width: 1.8; }
    .schem-comp.multi-parent-comp .schem-comp-sel-ring { opacity: 0.75; stroke: #d97706; fill: rgba(217, 119, 6, 0.06); }
    .schem-pin-hit.hover-focus { fill: rgba(37, 99, 235, 0.55) !important; stroke: #1d4ed8 !important; stroke-width: 2.2 !important; }
    .schem-comp.hover-focus .schem-comp-sel-ring { opacity: 1 !important; stroke: #1d4ed8 !important; stroke-width: 2.2 !important; fill: rgba(37, 99, 235, 0.14) !important; }
    .schem-net.hover-focus .schem-wire { stroke: #1d4ed8 !important; stroke-width: 3.2 !important; }
    .schem-waypoint { fill: #ffffff; stroke: #2563eb; stroke-width: 1.8; cursor: grab; }
    .schem-waypoint:hover { fill: #dbeafe; stroke: #1d4ed8; r: 5.5; }
    svg.probes-selected-only .probe-item:not(.probe-visible) { display: none; }
    .schem-comp { cursor: grab; }
    .schem-comp:active { cursor: grabbing; }
    .schem-comp-sel-ring { fill: rgba(37, 99, 235, 0.05); stroke: #2563eb; stroke-width: 1.5; stroke-dasharray: 2 3.5; stroke-linecap: round; pointer-events: none; opacity: 0; transition: opacity 0.12s ease; }
    .schem-comp.selected-comp .schem-comp-sel-ring { opacity: 1; }
    .schem-label, .schem-probe-label { cursor: move; user-select: none; }
    .schem-lock { opacity: 0; cursor: pointer; transition: opacity 0.12s ease; }
    .schem-lock.locked { opacity: 0.5; }
    .schem-comp:hover .schem-lock { opacity: 0.95; }
"##,
        );
    }
    svg.push_str("  </style>\n");

    // Background + optional editor grid
    let _ = writeln!(
        svg,
        r##"  <rect id="svg-bg" x="0" y="0" width="{width:.1}" height="{height:.1}" fill="#ffffff"/>"##
    );
    if show_grid {
        svg.push_str("  <g id=\"grid-layer\" pointer-events=\"none\">\n");
        for gx in routed.min_gx..=routed.max_gx {
            let x = ox + gx as f32 * cell_px;
            let major = gx.rem_euclid(2) == 0;
            let stroke = if major { "#e2e8f0" } else { "#f1f5f9" };
            let _ = writeln!(
                svg,
                r##"    <line x1="{x:.1}" y1="0" x2="{x:.1}" y2="{height:.1}" stroke="{stroke}" stroke-width="0.8"/>"##
            );
        }
        for gy in routed.min_gy..=routed.max_gy {
            let y = oy + gy as f32 * cell_px;
            let major = gy.rem_euclid(2) == 0;
            let stroke = if major { "#e2e8f0" } else { "#f1f5f9" };
            let _ = writeln!(
                svg,
                r##"    <line x1="0" y1="{y:.1}" x2="{width:.1}" y2="{y:.1}" stroke="{stroke}" stroke-width="0.8"/>"##
            );
        }
        // Grid coordinates along the top (gx) and left (gy) edges, so positions can be read off.
        let axis =
            r##"font-family="ui-monospace, Menlo, monospace" font-size="7.5" fill="#94a3b8""##;
        for gx in (routed.min_gx + 1)..=routed.max_gx {
            let x = ox + gx as f32 * cell_px;
            let _ = writeln!(
                svg,
                r##"    <text class="grid-axis" x="{x:.1}" y="8" text-anchor="middle" {axis}>{gx}</text>"##
            );
        }
        for gy in (routed.min_gy + 1)..=routed.max_gy {
            let y = oy + gy as f32 * cell_px;
            let _ = writeln!(
                svg,
                r##"    <text class="grid-axis" x="2" y="{y:.1}" dominant-baseline="central" {axis}>{gy}</text>"##
            );
        }
        svg.push_str("  </g>\n");
    }

    let mut hops_by_net: BTreeMap<&str, Vec<(f32, f32)>> = BTreeMap::new();
    if schem.options.crossing_style == CrossingStyle::Hop {
        for cr in &routed.crossings {
            hops_by_net
                .entry(cr.horiz_net_id.as_str())
                .or_default()
                .push((cr.x, cr.y));
        }
    }

    let mut net_paths: BTreeMap<String, String> = BTreeMap::new();
    let mut net_branches: BTreeMap<String, NetBranches> = BTreeMap::new();
    for rnet in &routed.nets {
        let (coords, branches) = decompose_net_branches(
            schem,
            rnet,
            ox,
            oy,
            cell_px,
            &hops_by_net,
            schem.options.hop_radius_px,
        );
        let full_d = if branches.is_empty() {
            build_net_path_d(rnet, &hops_by_net, schem.options.hop_radius_px)
        } else {
            branches
                .iter()
                .map(|b| b.d.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        net_paths.insert(rnet.net_id.clone(), full_d);
        net_branches.insert(rnet.net_id.clone(), (coords, branches));
    }

    // 1. Base Wires layer (source -> branch -> sink segments with branch end-marker dots!)
    svg.push_str("  <g id=\"wires-layer\">\n");
    for rnet in &routed.nets {
        let path_d = net_paths
            .get(&rnet.net_id)
            .map(String::as_str)
            .unwrap_or("");
        let branches = net_branches
            .get(&rnet.net_id)
            .map(|(_, bs)| bs.as_slice())
            .unwrap_or(&[]);
        emit_routed_net(&mut svg, rnet, path_d, branches, editor_mode);
    }
    svg.push_str("  </g>\n");

    // 2. Probe Copy-Paths layer
    svg.push_str("  <g id=\"probes-path-layer\">\n");
    // A voltage probe colours its whole electrical net, i.e. every wire of the nets joined to
    // it through module ports (`F` outside, `FULL/F` and `FULL/HALF/F` inside).
    let alias_groups = crate::hier::net_alias_groups(schem);
    let group_path = |net_id: &str| -> String {
        let members: Vec<&str> = alias_groups
            .iter()
            .find(|g| g.iter().any(|m| m == net_id))
            .map(|g| g.iter().map(String::as_str).collect())
            .unwrap_or_else(|| vec![net_id]);
        members
            .iter()
            .filter_map(|m| net_paths.get(*m))
            .filter(|d| !d.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    for probe in &schem.probes {
        if !probe.show_path_effect {
            continue;
        }
        let pid = escape_xml(&probe.id);
        let t_attrs = probe_target_attrs(schem, probe);
        match &probe.kind {
            ProbeKind::Voltage { net_id } => {
                let d = group_path(net_id);
                if !d.is_empty() {
                    let _ = writeln!(
                        svg,
                        r##"    <g id="probe-{pid}-vpath" class="probe-item" data-probe="{pid}" {t_attrs}>
      <path id="probe-{pid}-glow" class="probe-v-glow" stroke="#2563eb" stroke-width="6.5" opacity="0.45" filter="url(#schem-v-glow)" d="{d}"/>
      <path id="probe-{pid}-tint" class="probe-v-tint" stroke="#2563eb" stroke-width="2.1" opacity="0.9" d="{d}"/>
    </g>"##
                    );
                }
            }
            ProbeKind::Current { comp_id, pin } => {
                let d = if pin == "thru" {
                    // Current flowing straight through a current source: `n` net (inward) -> source bridge -> `p` net (outward)
                    let mut parts: Vec<String> = Vec::new();
                    if let Some(c) = schem.component(comp_id) {
                        if let Some(n_net) = schem.net_for_pin(comp_id, "n")
                            && let Some(rnet) = routed.nets.iter().find(|n| n.net_id == n_net.id)
                        {
                            let root = pin_body_endpoint_world(c, "n", ox, oy, cell_px);
                            let sub = build_oriented_net_path_d(
                                rnet,
                                root,
                                false,
                                &hops_by_net,
                                schem.options.hop_radius_px,
                            );
                            if !sub.is_empty() {
                                parts.push(sub);
                            }
                        }
                        if let Some(((nx, ny), (px, py))) =
                            isource_through_segment_world(c, ox, oy, cell_px)
                        {
                            parts.push(format!("M {nx:.2},{ny:.2} L {px:.2},{py:.2}"));
                        }
                        if let Some(p_net) = schem.net_for_pin(comp_id, "p")
                            && let Some(rnet) = routed.nets.iter().find(|n| n.net_id == p_net.id)
                        {
                            let root = pin_body_endpoint_world(c, "p", ox, oy, cell_px);
                            let sub = build_oriented_net_path_d(
                                rnet,
                                root,
                                true,
                                &hops_by_net,
                                schem.options.hop_radius_px,
                            );
                            if !sub.is_empty() {
                                parts.push(sub);
                            }
                        }
                    }
                    parts.join(" ")
                } else if let Some(net) = schem.net_for_pin(comp_id, pin)
                    && let Some((coords, branches)) = net_branches.get(&net.id)
                    && let Some(c) = schem.component(comp_id)
                    && let Some(body_pt) = pin_body_endpoint_world(c, pin, ox, oy, cell_px)
                {
                    let is_source = pin_positive_current_flows_out_comp(c, pin);
                    branch_path_for_pin(coords, branches, body_pt, is_source)
                } else {
                    String::new()
                };
                if !d.is_empty() {
                    // While editing, the flow runs forward until values say otherwise.
                    let run = if editor_mode { -20 } else { 0 };
                    let _ = writeln!(
                        svg,
                        r##"    <path id="probe-{pid}-flow" class="probe-item probe-i-flow" data-probe="{pid}" {t_attrs} stroke="#059669" stroke-width="2.4" opacity="0.85" d="{d}"><animate id="probe-{pid}-flow-run" attributeName="stroke-dashoffset" from="0" to="{run}" dur="1s" repeatCount="indefinite"/></path>"##
                    );
                }
            }
            ProbeKind::ComponentState { .. } => {}
        }
    }
    svg.push_str("  </g>\n");

    // 3. Symbols layer (CircuiTikZ bodies + floating leads + clickable pin targets)
    let empty_set = BTreeSet::new();
    svg.push_str("  <g id=\"symbols-layer\">\n");
    for c in &schem.components {
        let center = component_center_grid(c);
        let cx = ox + center.x as f32 * cell_px;
        let cy = oy + center.y as f32 * cell_px;
        let conn = connected_by_comp.get(&c.id).unwrap_or(&empty_set);
        svg.push_str("    ");
        if c.kind.is_port() && !schem.options.port_dir_symbols && !c.port_dir.is_none() {
            let mut plain = c.clone();
            plain.port_dir = crate::ir::PortDir::None;
            svg.push_str(&render_symbol_svg(
                &plain,
                cx,
                cy,
                cell_px,
                conn,
                editor_mode,
            ));
        } else {
            svg.push_str(&render_symbol_svg(c, cx, cy, cell_px, conn, editor_mode));
        }
        svg.push('\n');
    }
    // Emit clickable pin hit targets above symbols in editor mode only
    if editor_mode {
        svg.push_str("    <g id=\"pins-hit-layer\">\n");
        for c in &schem.components {
            let extra_attr = if c.kind.is_port() {
                r#" data-port="1""#
            } else if c.kind.is_supply() {
                r#" data-supply="1""#
            } else {
                ""
            };
            for (pname, pt) in all_component_pins(c) {
                let px = ox + pt.x as f32 * cell_px;
                let py = oy + pt.y as f32 * cell_px;
                let _ = writeln!(
                    svg,
                    r##"      <circle class="schem-pin-hit" data-comp="{cid}" data-pin="{pname}"{extra_attr} cx="{px:.2}" cy="{py:.2}" r="6.5"><title>{cid}.{pname}</title></circle>"##,
                    cid = escape_xml(&c.id),
                );
            }
        }
        svg.push_str("    </g>\n");
    }
    svg.push_str("  </g>\n");

    // 4. Component-owned State Overlays layer (e.g. rotating MOSFET switch arm)
    svg.push_str("  <g id=\"probes-overlay-layer\">\n");
    for probe in &schem.probes {
        if let ProbeKind::ComponentState { comp_id, state_id } = &probe.kind
            && let Some(c) = schem.component(comp_id)
        {
            let center = component_center_grid(c);
            let cx = ox + center.x as f32 * cell_px;
            let cy = oy + center.y as f32 * cell_px;
            if let Some(overlay) =
                render_component_state_overlay_svg(&probe.id, c, state_id, cx, cy, cell_px)
            {
                svg.push_str("    ");
                svg.push_str(&overlay);
                svg.push('\n');
            }
        }
    }
    svg.push_str("  </g>\n");

    // 5. Post-routing labels layer: positions come from `place_labels` (shared with the layout
    //    checker) so every unpinned label lands in free space sized to its actual text.
    let placed = place_labels(schem, routed, ox, oy, width, height);
    svg.push_str("  <g id=\"labels-layer\">\n");
    for c in &schem.components {
        if c.label_tex.trim().is_empty() {
            continue;
        }
        let center = component_center_grid(c);
        let cx = ox + center.x as f32 * cell_px;
        let cy = oy + center.y as f32 * cell_px;
        let offset = placed
            .iter()
            .find(|l| !l.is_probe && l.owner == c.id)
            .map(|l| l.offset)
            .unwrap_or([0.0, 0.0]);
        let lx = cx + offset[0];
        let ly = cy + offset[1];
        let (plain, _) = crate::texsvg::tex_to_svg_tspans(&c.label_tex, 13.0);
        let _ = writeln!(
            svg,
            r##"    <g id="{id}-label-group" class="schem-label" data-comp="{id}" data-anchor-x="{cx:.2}" data-anchor-y="{cy:.2}" data-offset-x="{ox_l:.2}" data-offset-y="{oy_l:.2}" data-label-x="{lx:.2}" data-label-y="{ly:.2}" data-tex="{tex}" data-html="{html}">
      <text x="{lx:.2}" y="{ly:.2}" text-anchor="middle" dominant-baseline="central" font-family="Georgia, 'Times New Roman', serif" font-style="italic" font-size="13" fill="#0f172a">{plain}</text>
    </g>"##,
            id = c.id,
            ox_l = offset[0],
            oy_l = offset[1],
            tex = escape_xml(&c.label_tex),
            html = escape_xml(&crate::texsvg::tex_to_html(&c.label_tex)),
        );
    }

    for (k, l) in placed.iter().filter(|l| l.is_net).enumerate() {
        let (markup, _) = crate::texsvg::tex_to_svg_tspans(&l.tex, 13.0);
        let _ = writeln!(
            svg,
            r##"    <g id="netlabel-{k}" class="schem-net-label" data-net="{net}" data-label-x="{x:.2}" data-label-y="{y:.2}" data-tex="{tex}" data-html="{html}">
      <text x="{x:.2}" y="{y:.2}" text-anchor="middle" dominant-baseline="central" font-family="Georgia, 'Times New Roman', serif" font-style="italic" font-size="13" fill="#0f172a">{markup}</text>
    </g>"##,
            net = escape_xml(&l.owner),
            x = l.cx,
            y = l.cy,
            tex = escape_xml(&l.tex),
            html = escape_xml(&crate::texsvg::tex_to_html(&l.tex)),
        );
    }

    for probe in &schem.probes {
        if !probe.show_label {
            continue;
        }
        let Some((ax, ay)) = probe_anchor_px(schem, routed, probe, ox, oy, cell_px) else {
            continue;
        };
        let offset = placed
            .iter()
            .find(|l| l.is_probe && l.owner == probe.id)
            .map(|l| l.offset)
            .unwrap_or([0.0, 0.0]);
        let lx = ax + offset[0];
        let ly = ay + offset[1];
        let pid = escape_xml(&probe.id);
        let tex = escape_xml(&probe.label_tex);
        let html = escape_xml(&crate::texsvg::tex_to_html(&probe.label_tex));
        let (plain, residual) = crate::texsvg::tex_to_svg_tspans(&probe.label_tex, 11.0);
        let val_dy = if residual.abs() > 0.01 {
            format!(" dy=\"{:.2}\"", -residual)
        } else {
            String::new()
        };
        let t_attrs = probe_target_attrs(schem, probe);
        let is_current = matches!(probe.kind, ProbeKind::Current { .. });
        let kind_cls = if is_current { " current" } else { " voltage" };
        let kind_str = if is_current { "current" } else { "voltage" };
        let default_readout = "0.00";
        let arrow_prefix = if is_current { "→ " } else { "" };
        let unit = if is_current { " A" } else { " V" };

        let _ = writeln!(
            svg,
            r##"    <g id="probe-{pid}-label-group" class="probe-item schem-probe-label{kind_cls}" data-probe="{pid}" data-probe-kind="{kind_str}" {t_attrs} data-anchor-x="{ax:.2}" data-anchor-y="{ay:.2}" data-offset-x="{ox_l:.2}" data-offset-y="{oy_l:.2}" data-label-x="{lx:.2}" data-label-y="{ly:.2}" data-tex="{tex}" data-html="{html}" data-readout="{default_readout}">
      <text x="{lx:.2}" y="{ly:.2}" text-anchor="middle" dominant-baseline="central" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="11" fill="#334155"><tspan>{arrow_prefix}</tspan>{plain}<tspan{val_dy}> = </tspan><tspan id="probe-{pid}-val">{default_readout}</tspan><tspan>{unit}</tspan></text>
    </g>"##,
            ox_l = offset[0],
            oy_l = offset[1],
        );
    }
    svg.push_str("  </g>\n");

    svg.push_str("</svg>\n");
    svg
}

fn emit_routed_net(
    svg: &mut String,
    rnet: &RoutedNet,
    path_d: &str,
    branches: &[WireBranch],
    editor_mode: bool,
) {
    let mut cls = String::from("schem-net");
    if editor_mode {
        if rnet.pinned {
            cls.push_str(" pinned");
        }
        if rnet.detached {
            cls.push_str(" detached");
        }
    }
    let wire_cls = if rnet.is_bus {
        "schem-wire bus"
    } else {
        "schem-wire"
    };

    let _ = writeln!(
        svg,
        r##"    <g id="net-{id}" class="{cls}" data-net="{id}" data-net-name="{name}">"##,
        id = escape_xml(&rnet.net_id),
        name = escape_xml(&rnet.name),
    );
    if !path_d.is_empty() && editor_mode {
        let _ = writeln!(
            svg,
            r##"      <path id="net-{id}-hit" class="schem-wire-hit" d="{path_d}"/>"##,
            id = escape_xml(&rnet.net_id),
        );
    }
    if !branches.is_empty() {
        for (idx, b) in branches.iter().enumerate() {
            let marker = if b.ends_at_branch {
                r##" marker-end="url(#schem-branch-dot)""##
            } else {
                ""
            };
            let _ = writeln!(
                svg,
                r##"      <path id="net-{id}-wire{sfx}" class="{wire_cls}" d="{d}"{marker}/>"##,
                id = escape_xml(&rnet.net_id),
                sfx = if idx == 0 {
                    String::new()
                } else {
                    format!("-b{idx}")
                },
                d = b.d,
            );
        }
    } else if !path_d.is_empty() {
        let _ = writeln!(
            svg,
            r##"      <path id="net-{id}-wire" class="{wire_cls}" d="{path_d}"/>"##,
            id = escape_xml(&rnet.net_id),
        );
    }

    // Draggable Google-Maps-style waypoint handles in editor mode only
    if editor_mode {
        for (idx, &[wx, wy]) in rnet.waypoints_px.iter().enumerate() {
            let _ = writeln!(
                svg,
                r##"      <circle class="schem-waypoint" data-net="{id}" data-wp-idx="{idx}" cx="{wx:.2}" cy="{wy:.2}" r="4.5"><title>Drag waypoint · Double-click to remove</title></circle>"##,
                id = escape_xml(&rnet.net_id),
            );
        }
    }

    if let Some(bm) = &rnet.bus_marker {
        let sx = (bm.dx - bm.dy) * 5.2;
        let sy = (bm.dx + bm.dy) * 5.2;
        let _ = writeln!(
            svg,
            r##"      <line id="net-{id}-bus-slash" class="schem-bus-tick" x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}"/>"##,
            bm.x - sx,
            bm.y - sy,
            bm.x + sx,
            bm.y + sy,
            id = escape_xml(&rnet.net_id),
        );
        if let Some(w) = bm.width {
            let lx = bm.x - bm.dy * 12.0;
            let ly = bm.y + bm.dx * 12.0;
            let _ = writeln!(
                svg,
                r##"      <text x="{lx:.1}" y="{ly:.1}" text-anchor="middle" dominant-baseline="central" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="10" fill="#334155" pointer-events="none">{w}</text>"##,
            );
        }
    }

    svg.push_str("    </g>\n");
}

/// A probe's name for people: its label (TeX, as written), else what it measures.
fn probe_label(probe: &crate::ir::Probe, fallback: &str) -> String {
    if probe.label_tex.is_empty() {
        fallback.to_string()
    } else {
        probe.label_tex.clone()
    }
}

/// Generate a selective `gizmo-core` `*.keyframes.json` emitting keys ONLY for active probes
/// What a floating (high-impedance) net looks like: grey, dashed, readout "Z".
const FLOAT_RGBA: [f64; 4] = [0.62, 0.64, 0.68, 1.0];
const FLOAT_DASH: &str = "5 4";
const FLOAT_TEXT: &str = "Z";

/// (combining net/pin probe keys with the selected subset of component-owned state keyframes).
pub fn generate_keyframes_json(schem: &Schematic, routed: &RoutedSchematic) -> JsonValue {
    let mut base = Map::new();
    let mut keys = Map::new();
    let mut format_map = Map::new();
    // What each quantity key is: its unit, the values its drawing spans, a label. Keys take
    // values in volts and amperes, as a simulation (or a state machine) gives them.
    let mut quantities = Map::new();
    // What a key shows when its net floats (`null` / "Z"): grey dashed wires, label "Z".
    let mut floating = Map::new();

    for probe in &schem.probes {
        let pid = &probe.id;
        match &probe.kind {
            ProbeKind::Voltage { net_id } => {
                let [lo, hi] = probe.range.unwrap_or([0.0, schem.options.supply_v]);
                let at = |c: f32| lo + c * (hi - lo);
                let alias_groups = crate::hier::net_alias_groups(schem);
                let group: Vec<&String> = alias_groups
                    .iter()
                    .find(|g| g.contains(net_id))
                    .map(|g| g.iter().collect())
                    .unwrap_or_else(|| vec![net_id]);
                let net_has_path = routed
                    .nets
                    .iter()
                    .any(|n| group.contains(&&n.net_id) && !n.segments_px.is_empty());

                let mut stops_vals: [Map<String, JsonValue>; 5] = Default::default();
                let colors = [
                    serde_json::json!([0.263, 0.220, 0.792, 1.0]),
                    serde_json::json!([0.145, 0.388, 0.922, 1.0]),
                    serde_json::json!([0.545, 0.361, 0.965, 1.0]),
                    serde_json::json!([0.918, 0.345, 0.047, 1.0]),
                    serde_json::json!([0.725, 0.071, 0.102, 1.0]),
                ];
                let glow_ops = [0.75, 0.55, 0.45, 0.55, 0.75];
                let coords = [-0.25f32, 0.0, 0.5, 1.0, 1.25];
                let names = ["under", "low", "mid", "high", "over"];

                if probe.show_path_effect && net_has_path {
                    let glow_s = format!("probe-{pid}-glow.stroke");
                    let glow_o = format!("probe-{pid}-glow.opacity");
                    let tint_s = format!("probe-{pid}-tint.stroke");
                    base.insert(glow_s.clone(), colors[1].clone());
                    base.insert(glow_o.clone(), serde_json::json!(glow_ops[1]));
                    base.insert(tint_s.clone(), colors[1].clone());
                    for i in 0..5 {
                        stops_vals[i].insert(glow_s.clone(), colors[i].clone());
                        stops_vals[i].insert(glow_o.clone(), serde_json::json!(glow_ops[i]));
                        stops_vals[i].insert(tint_s.clone(), colors[i].clone());
                    }
                }

                if probe.show_label
                    && probe_anchor_px(schem, routed, probe, 0.0, 0.0, 30.0).is_some()
                {
                    let val_t = format!("probe-{pid}-val.text");
                    base.insert(val_t.clone(), serde_json::json!(lo));
                    format_map.insert(val_t.clone(), serde_json::json!("{:.2}"));
                    for i in 0..5 {
                        stops_vals[i].insert(val_t.clone(), serde_json::json!(at(coords[i])));
                    }
                }

                if !stops_vals[0].is_empty() {
                    let stops: Vec<JsonValue> = (0..5)
                        .map(|i| {
                            serde_json::json!({
                                "name": names[i],
                                "coord": at(coords[i]),
                                "values": JsonValue::Object(stops_vals[i].clone()),
                            })
                        })
                        .collect();
                    let net_name = schem
                        .net(net_id)
                        .map(crate::hier::net_key_name)
                        .unwrap_or_else(|| net_id.clone());
                    let key = format!("v({net_name})");
                    let mut fl = Map::new();
                    for attr_key in stops_vals[0].keys() {
                        let Some((id, attr)) = attr_key.rsplit_once('.') else {
                            continue;
                        };
                        match attr {
                            "stroke" => {
                                fl.insert(attr_key.clone(), serde_json::json!(FLOAT_RGBA));
                                let dash = format!("{id}.stroke-dasharray");
                                fl.insert(dash.clone(), serde_json::json!(FLOAT_DASH));
                                base.insert(dash, serde_json::json!("none"));
                            }
                            "fill" => {
                                fl.insert(attr_key.clone(), serde_json::json!(FLOAT_RGBA));
                            }
                            "text" => {
                                fl.insert(attr_key.clone(), serde_json::json!(FLOAT_TEXT));
                            }
                            "opacity" => {
                                fl.insert(attr_key.clone(), serde_json::json!(0.25));
                            }
                            _ => {}
                        }
                    }
                    floating.insert(key.clone(), JsonValue::Object(fl));
                    quantities.insert(
                        key.clone(),
                        serde_json::json!({ "unit": "V", "range": [lo, hi], "label": probe_label(probe, &net_name) }),
                    );
                    keys.insert(key, JsonValue::Array(stops));
                }
            }

            ProbeKind::Current { comp_id, pin } => {
                let net_has_path = if pin == "thru" {
                    schem.component(comp_id).is_some()
                } else {
                    schem
                        .net_for_pin(comp_id, pin)
                        .and_then(|net| routed.nets.iter().find(|n| n.net_id == net.id))
                        .is_some_and(|n| !n.segments_px.is_empty())
                };

                let spice_key = if pin == "thru" {
                    format!("i({comp_id})")
                } else {
                    format!("i({comp_id}:{pin})")
                };
                let [lo, hi] = probe.range.unwrap_or([-1.0, 1.0]);

                let mut mag_neg = Map::new();
                let mut mag_zero = Map::new();
                let mut mag_pos = Map::new();

                if probe.show_path_effect && net_has_path {
                    let flow_o = format!("probe-{pid}-flow.opacity");
                    let flow_w = format!("probe-{pid}-flow.stroke-width");
                    // The dashes run by themselves: the current sets how far they run in a
                    // second (the dash pattern repeats every 10 px), so speed follows it.
                    let flow_run = format!("probe-{pid}-flow-run.to");

                    base.insert(flow_o.clone(), serde_json::json!(0.0));
                    base.insert(flow_w.clone(), serde_json::json!(1.6));
                    base.insert(flow_run.clone(), serde_json::json!(0.0));

                    mag_neg.insert(flow_o.clone(), serde_json::json!(0.95));
                    mag_neg.insert(flow_w.clone(), serde_json::json!(3.0));
                    mag_neg.insert(flow_run.clone(), serde_json::json!(20.0));
                    mag_zero.insert(flow_o.clone(), serde_json::json!(0.0));
                    mag_zero.insert(flow_w.clone(), serde_json::json!(1.6));
                    mag_zero.insert(flow_run.clone(), serde_json::json!(0.0));
                    mag_pos.insert(flow_o, serde_json::json!(0.95));
                    mag_pos.insert(flow_w, serde_json::json!(3.0));
                    mag_pos.insert(flow_run, serde_json::json!(-20.0));
                }

                if probe.show_label
                    && probe_anchor_px(schem, routed, probe, 0.0, 0.0, 30.0).is_some()
                {
                    let val_t = format!("probe-{pid}-val.text");
                    base.insert(val_t.clone(), serde_json::json!(0.0));
                    format_map.insert(val_t.clone(), serde_json::json!("{:.2}"));
                    mag_neg.insert(val_t.clone(), serde_json::json!(lo));
                    mag_zero.insert(val_t.clone(), serde_json::json!(0.0));
                    mag_pos.insert(val_t, serde_json::json!(hi));
                }

                if !mag_zero.is_empty() {
                    quantities.insert(
                        spice_key.clone(),
                        serde_json::json!({ "unit": "A", "range": [lo, hi], "label": probe_label(probe, comp_id) }),
                    );
                    keys.insert(
                        spice_key,
                        serde_json::json!([
                            { "name": "neg_max", "coord": lo, "values": JsonValue::Object(mag_neg) },
                            { "name": "zero",    "coord": 0.0, "values": JsonValue::Object(mag_zero) },
                            { "name": "pos_max", "coord": hi, "values": JsonValue::Object(mag_pos) },
                        ]),
                    );
                }
            }

            ProbeKind::ComponentState { comp_id, state_id } => {
                if let Some(c) = schem.component(comp_id)
                    && let Some((key_name, comp_base, comp_stops, comp_fmt)) =
                        component_state_keyframes(
                            pid,
                            c,
                            state_id,
                            schem.options.cell_px,
                            probe.show_label,
                        )
                {
                    for (k, v) in comp_base {
                        base.insert(k, v);
                    }
                    for (k, v) in comp_fmt {
                        format_map.insert(k, v);
                    }
                    keys.insert(key_name, JsonValue::Array(comp_stops));
                }
            }
        }
    }

    // Annotations (notes etc.) are drawn by the viewer's overlay, not baked into the SVG:
    // `ann(<id>)` shows / hides one, `ann(<id>):active` opens a note's bubble.
    let cell_px = schem.options.cell_px;
    let ox = -(routed.min_gx) as f32 * cell_px;
    let oy = -(routed.min_gy) as f32 * cell_px;
    let mut annotations = Vec::new();
    for a in schem.annotations.iter().filter(|a| !a.resolved) {
        let id = a.id;
        let vis = if a.visible { 1.0 } else { 0.0 };
        let on = if a.active { 1.0 } else { 0.0 };
        let target = |p: &str| format!("@ann:{id}.{p}");
        base.insert(target("visible"), serde_json::json!(vis));
        let flip = |p: &str, lo: &str, hi: &str| {
            serde_json::json!([
                { "coord": 0.0, "name": lo, "values": { target(p): 0.0 } },
                { "coord": 1.0, "name": hi, "values": { target(p): 1.0 } },
            ])
        };
        keys.insert(format!("ann({id})"), flip("visible", "hidden", "shown"));
        if a.kind == "note" {
            base.insert(target("active"), serde_json::json!(on));
            keys.insert(
                format!("ann({id}):active"),
                flip("active", "closed", "open"),
            );
        }
        let mut obj = serde_json::json!({
            "id": id.to_string(),
            "kind": a.kind,
            "at": [ox + a.gx as f32 * cell_px, oy + a.gy as f32 * cell_px],
            "text": a.text,
            "visible": a.visible,
            "author": a.author,
        });
        if a.kind == "note" {
            obj["active"] = serde_json::json!(a.active);
        }
        if let Some(t) = &a.target {
            obj["target"] = serde_json::json!(t);
        }
        annotations.push(obj);
    }

    let mut root = Map::new();
    root.insert("base".into(), JsonValue::Object(base));
    if !format_map.is_empty() {
        root.insert("format".into(), JsonValue::Object(format_map));
    }
    root.insert("keys".into(), JsonValue::Object(keys));
    if !quantities.is_empty() {
        root.insert("quantities".into(), JsonValue::Object(quantities));
    }
    if !floating.is_empty() {
        root.insert("floating".into(), JsonValue::Object(floating));
    }
    if !annotations.is_empty() {
        root.insert("annotations".into(), JsonValue::Array(annotations));
    }
    JsonValue::Object(root)
}

/// A placed component or probe label: owner id, offset from its anchor, and its box in SVG px.
#[derive(Clone, Debug)]
pub struct PlacedLabel {
    pub owner: String,
    pub is_probe: bool,
    /// Net label at a label-only net's pin stub (`owner` is the net id; `tex` its TeX source).
    pub is_net: bool,
    pub tex: String,
    pub text: String,
    pub offset: [f32; 2],
    pub cx: f32,
    pub cy: f32,
    pub half_w: f32,
    pub half_h: f32,
}

/// Approximate half-extents of a component label (13 px italic serif).
pub fn comp_label_half_size(plain: &str) -> (f32, f32) {
    let n = plain.chars().count() as f32;
    ((n * 3.4 + 3.0).max(9.0), 8.0)
}

/// Approximate half-extents of a probe label `"→ name 0.00"` (11 px monospace).
pub fn probe_label_half_size(plain: &str, is_current: bool) -> (f32, f32) {
    let n = plain.chars().count() as f32 + 5.0 + if is_current { 2.0 } else { 0.0 };
    ((n * 3.35 + 3.0).max(12.0), 7.5)
}

/// Place every component and probe label (pinned offsets first, then free-space search),
/// exactly as the SVG renderer does.
pub fn place_labels(
    schem: &Schematic,
    routed: &RoutedSchematic,
    ox: f32,
    oy: f32,
    width: f32,
    height: f32,
) -> Vec<PlacedLabel> {
    let cell_px = schem.options.cell_px;
    let mut occ = PixelOccupancyGrid::from_routed(schem, routed, ox, oy);
    let comp_anchor = |c: &crate::ir::Component| {
        let center = component_center_grid(c);
        (
            ox + center.x as f32 * cell_px,
            oy + center.y as f32 * cell_px,
        )
    };
    // Reserve pinned offsets first so free labels avoid them.
    for c in &schem.components {
        if !c.label_tex.trim().is_empty()
            && let Some(off) = c.label_offset
        {
            let (cx, cy) = comp_anchor(c);
            let (hw, hh) = comp_label_half_size(&tex_to_plain_svg_label(&c.label_tex));
            occ.mark_label_box(cx + off[0], cy + off[1], hw, hh);
        }
    }
    for probe in &schem.probes {
        if probe.show_label
            && let Some(off) = probe.label_offset
            && let Some((ax, ay)) = probe_anchor_px(schem, routed, probe, ox, oy, cell_px)
        {
            let is_cur = matches!(probe.kind, ProbeKind::Current { .. });
            let (hw, hh) = probe_label_half_size(&tex_to_plain_svg_label(&probe.label_tex), is_cur);
            occ.mark_label_box(ax + off[0], ay + off[1], hw, hh);
        }
    }

    // Net labels of cut / virtual nets at the router's anchors, reserved before others.
    let mut out = Vec::new();
    for rn in &routed.nets {
        let Some(n) = schem.net(&rn.net_id) else {
            continue;
        };
        // Without its own label, a net is named like the external port on it.
        let tex = n.label_tex.clone().unwrap_or_else(|| {
            n.pins
                .iter()
                .filter_map(|p| schem.component(&p.comp))
                .find(|c| c.kind.is_port() && !c.label_tex.is_empty())
                .map(|c| c.label_tex.clone())
                .unwrap_or_else(|| n.name.clone())
        });
        let plain = tex_to_plain_svg_label(&tex);
        let (hw, hh) = comp_label_half_size(&plain);
        for a in &rn.labels {
            let [dx, dy] = a.dir;
            let (lx, ly) = if dx != 0.0 {
                (a.x + dx * (hw + 3.0), a.y)
            } else {
                (a.x, a.y + dy * (hh + 1.0))
            };
            occ.mark_label_box(lx, ly, hw, hh);
            out.push(PlacedLabel {
                owner: n.id.clone(),
                is_probe: false,
                is_net: true,
                tex: tex.clone(),
                text: plain.clone(),
                offset: [lx - a.x, ly - a.y],
                cx: lx,
                cy: ly,
                half_w: hw,
                half_h: hh,
            });
        }
    }
    for c in &schem.components {
        if c.label_tex.trim().is_empty() {
            continue;
        }
        let (cx, cy) = comp_anchor(c);
        let plain = tex_to_plain_svg_label(&c.label_tex);
        let (hw, hh) = comp_label_half_size(&plain);
        let offset = match c.label_offset {
            Some(pinned) => pinned,
            // Expanded module: its name inside the frame's top-left corner.
            None if c.nest.expanded => {
                let off = [hw + 8.0, hh + 6.0];
                occ.mark_label_box(cx + off[0], cy + off[1], hw, hh);
                off
            }
            None if c.kind == ComponentKind::Module => [0.0, 0.0],
            // Boundary port: pin name just inside the frame, beside the wire.
            None if crate::hier::is_boundary_port(c) => {
                let off = match c.port_side {
                    crate::ir::PortSide::Right => [-(hw + 6.0), -(hh + 2.0)],
                    crate::ir::PortSide::Top => [hw + 5.0, hh + 5.0],
                    crate::ir::PortSide::Bottom => [hw + 5.0, -(hh + 5.0)],
                    _ => [hw + 6.0, -(hh + 2.0)],
                };
                occ.mark_label_box(cx + off[0], cy + off[1], hw, hh);
                off
            }
            None if c.kind.is_port() && c.port_side != crate::ir::PortSide::Free => {
                // Edge ports: label sits just outside the pin, on the drawing's edge side (beyond
                // the input pentagon, whose body points that way).
                let gap = 9.0 + crate::symbols::port_symbol_reach(c, &schem.options);
                let off = match c.port_side {
                    crate::ir::PortSide::Left => [-(hw + gap), 0.0],
                    crate::ir::PortSide::Right => [hw + gap, 0.0],
                    crate::ir::PortSide::Top => [0.0, -(hh + gap)],
                    _ => [0.0, hh + gap],
                };
                occ.mark_label_box(cx + off[0], cy + off[1], hw, hh);
                off
            }
            None => {
                let mut pref = default_label_offset(c, cell_px);
                // Push the preferred spot out until the label box clears its own symbol body.
                let (w, h) = c.footprint();
                let (body_hw, body_hh) = if w > 0 && h > 0 {
                    (
                        w as f32 * 0.5 * cell_px - 8.0,
                        h as f32 * 0.5 * cell_px - 8.0,
                    )
                } else {
                    (8.0, 8.0)
                };
                if pref[0] != 0.0 {
                    pref[0] = pref[0].signum() * pref[0].abs().max(body_hw + hw + 2.0);
                }
                if pref[1] != 0.0 {
                    pref[1] = pref[1].signum() * pref[1].abs().max(body_hh + hh + 2.0);
                }
                if c.kind.is_port() {
                    // Centre a free input port's label over its pentagon body.
                    pref[0] -= crate::symbols::port_symbol_reach(c, &schem.options) * 0.5;
                }
                occ.place_label(cx, cy, pref, hw, hh, width, height)
            }
        };
        out.push(PlacedLabel {
            owner: c.id.clone(),
            is_probe: false,
            is_net: false,
            tex: c.label_tex.clone(),
            text: plain,
            offset,
            cx: cx + offset[0],
            cy: cy + offset[1],
            half_w: hw,
            half_h: hh,
        });
    }
    for probe in &schem.probes {
        if !probe.show_label {
            continue;
        }
        let Some((ax, ay)) = probe_anchor_px(schem, routed, probe, ox, oy, cell_px) else {
            continue;
        };
        let plain = tex_to_plain_svg_label(&probe.label_tex);
        let is_cur = matches!(probe.kind, ProbeKind::Current { .. });
        let (hw, hh) = probe_label_half_size(&plain, is_cur);
        let offset = match probe.label_offset {
            Some(pinned) => pinned,
            None => {
                let pref = default_probe_label_offset(probe);
                occ.place_label(ax, ay, pref, hw, hh, width, height)
            }
        };
        out.push(PlacedLabel {
            owner: probe.id.clone(),
            is_probe: true,
            is_net: false,
            tex: probe.label_tex.clone(),
            text: plain,
            offset,
            cx: ax + offset[0],
            cy: ay + offset[1],
            half_w: hw,
            half_h: hh,
        });
    }
    out
}

#[cfg(test)]
mod annotation_tests {
    use super::*;
    use crate::{Annotation, route_schematic};

    fn ann(id: u64, visible: bool, active: bool) -> Annotation {
        Annotation {
            id,
            kind: "note".into(),
            gx: 3,
            gy: 2,
            text: "$M_{kp}$ keeps F high".into(),
            target: None,
            author: "claude".into(),
            visible,
            active,
            resolved: false,
            reply: None,
        }
    }

    #[test]
    fn annotations_are_overlay_data_driven_by_keys() {
        let mut s = Schematic::inverter_example();
        s.annotations = vec![ann(1, true, true), ann(2, false, false)];
        let routed = route_schematic(&s);
        let svg = render_svg(&s, &routed, false);
        assert!(!svg.contains("keeps F high"), "not baked into the SVG");

        let kf = generate_keyframes_json(&s, &routed);
        let list = kf["annotations"].as_array().expect("annotations");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["id"], "1");
        assert_eq!(list[0]["kind"], "note");
        let cell = s.options.cell_px;
        let x = list[0]["at"][0].as_f64().unwrap() as f32;
        assert_eq!(x, -(routed.min_gx as f32) * cell + 3.0 * cell);
        assert_eq!(kf["keys"]["ann(2)"][1]["values"]["@ann:2.visible"], 1.0);
        assert_eq!(
            kf["keys"]["ann(2):active"][1]["values"]["@ann:2.active"],
            1.0
        );
        assert_eq!(kf["base"]["@ann:1.active"], 1.0);
        assert_eq!(kf["base"]["@ann:2.visible"], 0.0);
    }
}

#[cfg(test)]
mod quantity_tests {
    use super::*;
    use crate::route_schematic;

    #[test]
    fn probe_keys_take_volts_and_amperes() {
        let mut s: Schematic =
            serde_json::from_str(include_str!("../../../circuits/inverter.schematic.json"))
                .unwrap();
        s.options.supply_v = 1.8;
        let i = s
            .probes
            .iter()
            .position(|p| matches!(p.kind, ProbeKind::Current { .. }))
            .unwrap();
        s.probes[i].range = Some([-2e-4, 2e-4]);
        let routed = route_schematic(&s);
        let kf = generate_keyframes_json(&s, &routed);
        let v = &kf["keys"]["v(x)"];
        let coords: Vec<f64> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["coord"].as_f64().unwrap())
            .collect();
        assert!(
            (coords[1] - 0.0).abs() < 1e-6 && (coords[3] - 1.8).abs() < 1e-5,
            "{coords:?}"
        );
        assert_eq!(kf["quantities"]["v(x)"]["unit"], "V");
        assert_eq!(kf["quantities"]["v(x)"]["label"], "V_{x}");
        let i = &kf["keys"]["i(Mp:d)"];
        assert!((i[2]["coord"].as_f64().unwrap() - 2e-4).abs() < 1e-9);
        assert_eq!(kf["quantities"]["i(Mp:d)"]["unit"], "A");
        assert!(render_svg(&s, &routed, false).contains("<tspan> V</tspan>"));
    }
}
