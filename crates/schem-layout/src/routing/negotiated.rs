//! The default wire router: negotiated-congestion A* building a rectilinear Steiner tree per task.
//!
//! Each task is grown from one terminal by repeatedly connecting the nearest remaining terminal to
//! the tree with A*, against edge capacities (per-cell channel rules) and the usage of tasks routed
//! so far. Overused edges accumulate a history cost and everything is re-routed, up to
//! `max_iters` passes (PathFinder-style negotiation).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use super::{Edge, EdgePolicy, RoutingProblem, RoutingSolution, WireRouter};
use crate::ir::GridPoint;
use crate::symbols::canonical_unit_edge;

/// Negotiated-congestion A* router (the default engine).
#[derive(Clone, Debug)]
pub struct NegotiatedAStar {
    /// Maximum rip-up-and-reroute passes.
    pub max_iters: usize,
}

impl Default for NegotiatedAStar {
    fn default() -> Self {
        Self { max_iters: 10 }
    }
}

impl WireRouter for NegotiatedAStar {
    fn route(&self, p: &RoutingProblem) -> RoutingSolution {
        let mut out: BTreeMap<String, BTreeSet<Edge>> = BTreeMap::new();
        let mut pinned_usage: BTreeMap<Edge, usize> = BTreeMap::new();
        for t in &p.tasks {
            if let Some(fixed) = &t.fixed {
                for &e in fixed {
                    *pinned_usage.entry(e).or_default() += 1;
                }
                out.insert(t.id.clone(), fixed.clone());
            }
        }
        // Shorter tasks first (bounding-box half perimeter).
        let mut free: Vec<usize> = (0..p.tasks.len())
            .filter(|&i| p.tasks[i].fixed.is_none())
            .collect();
        free.sort_by_key(|&i| {
            let pts = &p.tasks[i].terminals;
            if pts.len() < 2 {
                return 0;
            }
            let x0 = pts.iter().map(|q| q.x).min().unwrap();
            let x1 = pts.iter().map(|q| q.x).max().unwrap();
            let y0 = pts.iter().map(|q| q.y).min().unwrap();
            let y1 = pts.iter().map(|q| q.y).max().unwrap();
            (x1 - x0) + (y1 - y0)
        });
        // Terminals of every other task are off limits (unless they are also our own terminal).
        let blocked: Vec<BTreeSet<GridPoint>> = (0..p.tasks.len())
            .map(|i| {
                let own: BTreeSet<GridPoint> = p.tasks[i].terminals.iter().copied().collect();
                p.tasks
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .flat_map(|(_, t)| t.terminals.iter().copied())
                    .filter(|q| !own.contains(q))
                    .collect()
            })
            .collect();

        let mut hist_cost: BTreeMap<Edge, f32> = BTreeMap::new();
        let mut overflow_edges = 0usize;
        for iter in 0..self.max_iters.max(1) {
            let mut usage = pinned_usage.clone();
            let mut vertex_nets: BTreeMap<GridPoint, usize> = BTreeMap::new();
            for t in p.tasks.iter().filter(|t| t.fixed.is_some()) {
                let vs: BTreeSet<GridPoint> =
                    out[&t.id].iter().flat_map(|&(a, b)| [a, b]).collect();
                for v in vs {
                    *vertex_nets.entry(v).or_default() += 1;
                }
            }
            for &i in &free {
                let t = &p.tasks[i];
                let edges = route_single_net(
                    &t.net_id,
                    &t.waypoints,
                    &t.terminals,
                    p.bounds,
                    p.policies,
                    p.default_cap,
                    &blocked[i],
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
                out.insert(t.id.clone(), edges);
            }
            overflow_edges = 0;
            for (&edge, &u) in &usage {
                let cap = match p.policies.get(&edge) {
                    Some(EdgePolicy::Blocked) => 0,
                    Some(EdgePolicy::ConditionalNet(_)) => 1,
                    Some(EdgePolicy::Open(c)) => *c,
                    None => p.default_cap,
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
        RoutingSolution {
            edges: out,
            overflow_edges,
        }
    }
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

/// Route a single multi-pin task as a late-splitting heuristic rectilinear Steiner tree
/// using A* against current congestion and historical costs.
/// When the net has user-dragged waypoints, routes the nearest pin pair *through* the
/// waypoint chain first so each waypoint is a clean pass-through vertex (never a dangling stub).
#[allow(clippy::too_many_arguments)]
fn route_single_net(
    net_id: &str,
    waypoints: &[GridPoint],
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
    if unique_pins.len() < 2 && waypoints.is_empty() {
        return tree_edges;
    }

    let mut tree_verts: BTreeSet<GridPoint> = BTreeSet::new();
    let mut remaining: Vec<GridPoint> = Vec::new();

    if !waypoints.is_empty() && unique_pins.len() >= 2 {
        let wp_first = waypoints[0];
        let wp_last = *waypoints.last().unwrap();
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

        let mut chain: Vec<GridPoint> = Vec::with_capacity(waypoints.len() + 2);
        chain.push(unique_pins[first_idx]);
        for &wp in waypoints {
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
                net_id,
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
            net_id,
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
