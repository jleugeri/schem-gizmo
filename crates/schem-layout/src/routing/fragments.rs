//! Which pins of a net are wired together. A net is drawn whole, cut into parts (each wired on its
//! own and labelled with the net name), or `virtual` (every device pin gets a labelled stub).

use std::collections::BTreeMap;

use crate::ir::{GridPoint, Net, NetDraw, PinRef, PortSide, Schematic};
use crate::symbols::pin_grid_pos;

/// One separately wired part of a net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    pub pins: Vec<PinRef>,
    /// Gets a net-name label. Parts that contain a port or supply symbol are already named by it.
    pub labelled: bool,
}

fn is_marker(schem: &Schematic, pr: &PinRef) -> bool {
    schem
        .component(&pr.comp)
        .is_some_and(|c| c.kind.is_port() || c.kind.is_supply())
}

fn pos(schem: &Schematic, pr: &PinRef) -> Option<GridPoint> {
    schem
        .component(&pr.comp)
        .and_then(|c| pin_grid_pos(c, &pr.pin))
}

fn make(schem: &Schematic, groups: Vec<Vec<PinRef>>) -> Vec<Fragment> {
    let groups: Vec<Vec<PinRef>> = groups.into_iter().filter(|g| !g.is_empty()).collect();
    if groups.len() <= 1 {
        return groups
            .into_iter()
            .map(|pins| Fragment {
                pins,
                labelled: false,
            })
            .collect();
    }
    groups
        .into_iter()
        .map(|pins| Fragment {
            labelled: !pins.iter().any(|p| is_marker(schem, p)),
            pins,
        })
        .collect()
}

/// A net that cannot be cut (buses, user waypoints, locked routes).
pub fn is_uncuttable(net: &Net) -> bool {
    net.bus.is_some() || !net.waypoints.is_empty() || net.pinned_route.is_some()
}

/// The parts `net` is drawn as.
pub fn net_fragments(schem: &Schematic, net: &Net) -> Vec<Fragment> {
    if is_uncuttable(net) {
        return make(schem, vec![net.pins.clone()]);
    }
    match net.draw_mode() {
        NetDraw::Drawn => make(schem, vec![net.pins.clone()]),
        NetDraw::Auto if net.cuts.is_empty() => make(schem, vec![net.pins.clone()]),
        NetDraw::Auto => {
            // Stored groups, cleaned up against the current pin list; pins in no group stand alone.
            let mut groups: Vec<Vec<PinRef>> = Vec::new();
            let mut seen: Vec<&PinRef> = Vec::new();
            for g in &net.cuts {
                let keep: Vec<PinRef> = g
                    .iter()
                    .filter(|p| net.pins.contains(p) && !seen.contains(p))
                    .cloned()
                    .collect();
                seen.extend(g.iter().filter(|p| net.pins.contains(p)));
                groups.push(keep);
            }
            for p in &net.pins {
                if !seen.contains(&p) {
                    groups.push(vec![p.clone()]);
                }
            }
            make(schem, groups)
        }
        NetDraw::Virtual => {
            // Free ports join their nearest device pin; edge ports, supplies and device pins stand
            // alone.
            let devices: Vec<&PinRef> = net.pins.iter().filter(|p| !is_marker(schem, p)).collect();
            let mut joined: BTreeMap<usize, Vec<PinRef>> = BTreeMap::new();
            let mut groups: Vec<Vec<PinRef>> = Vec::new();
            for p in net.pins.iter().filter(|p| is_marker(schem, p)) {
                let free_port = schem
                    .component(&p.comp)
                    .is_some_and(|c| c.kind.is_port() && c.port_side == PortSide::Free);
                let nearest = free_port.then(|| pos(schem, p)).flatten().and_then(|pp| {
                    devices
                        .iter()
                        .enumerate()
                        .filter_map(|(i, d)| {
                            pos(schem, d).map(|q| ((q.x - pp.x).abs() + (q.y - pp.y).abs(), i))
                        })
                        .min()
                });
                match nearest {
                    Some((_, i)) => joined.entry(i).or_default().push(p.clone()),
                    None => groups.push(vec![p.clone()]),
                }
            }
            for (i, d) in devices.iter().enumerate() {
                let mut g = vec![(*d).clone()];
                g.extend(joined.remove(&i).unwrap_or_default());
                groups.push(g);
            }
            let mut frags = make(schem, groups);
            if frags.len() == 1 {
                frags[0].labelled = !frags[0].pins.iter().any(|p| is_marker(schem, p));
            }
            frags
        }
    }
}

/// Minimum spanning tree over `pts` (Manhattan), as `(i, j, length)` edges.
pub fn mst(pts: &[GridPoint]) -> Vec<(usize, usize, i32)> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let d = |a: usize, b: usize| (pts[a].x - pts[b].x).abs() + (pts[a].y - pts[b].y).abs();
    let mut in_tree = vec![false; n];
    let mut best: Vec<(i32, usize)> = (0..n).map(|j| (d(0, j), 0)).collect();
    in_tree[0] = true;
    let mut out = Vec::with_capacity(n - 1);
    for _ in 1..n {
        let (j, &(len, from)) = best
            .iter()
            .enumerate()
            .filter(|(j, _)| !in_tree[*j])
            .min_by_key(|(j, (l, _))| (*l, *j))
            .unwrap();
        in_tree[j] = true;
        out.push((from, j, len));
        for k in 0..n {
            if !in_tree[k] && d(j, k) < best[k].0 {
                best[k] = (d(j, k), j);
            }
        }
    }
    out
}

/// Split `net`'s pins into groups by removing the `k` longest edges of their spanning tree
/// (`k >= pins - 1` cuts every pin apart).
pub fn cut_by_spanning_tree(schem: &Schematic, net: &Net, k: usize) -> Vec<Vec<PinRef>> {
    let placed: Vec<(PinRef, GridPoint)> = net
        .pins
        .iter()
        .filter_map(|p| pos(schem, p).map(|q| (p.clone(), q)))
        .collect();
    let pts: Vec<GridPoint> = placed.iter().map(|(_, q)| *q).collect();
    let mut tree = mst(&pts);
    tree.sort_by_key(|&(i, j, l)| (std::cmp::Reverse(l), i, j));
    let kept = &tree[k.min(tree.len())..];
    // Union-find over the kept edges.
    let mut parent: Vec<usize> = (0..pts.len()).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        p[x] = r;
        r
    }
    for &(i, j, _) in kept {
        let (a, b) = (find(&mut parent, i), find(&mut parent, j));
        parent[a] = b;
    }
    let mut groups: BTreeMap<usize, Vec<PinRef>> = BTreeMap::new();
    for (i, (p, _)) in placed.iter().enumerate() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(p.clone());
    }
    let mut out: Vec<Vec<PinRef>> = groups.into_values().collect();
    // Unplaced pins ride along with the first group.
    let unplaced: Vec<PinRef> = net
        .pins
        .iter()
        .filter(|p| !placed.iter().any(|(q, _)| q == *p))
        .cloned()
        .collect();
    if let Some(first) = out.first_mut() {
        first.extend(unplaced);
    }
    out
}
