//! Text-first views of a placed + routed schematic, so a caller (human or LLM) can reason about
//! geometry without looking at a picture: pin positions, per-net routes in grid coordinates,
//! "what is at this point", and label boxes.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::ir::{Component, GridPoint, Schematic};
use crate::router::RoutedSchematic;
use crate::svg_emit::place_labels;
use crate::symbols::all_component_pins;

/// Pixel origin used by the SVG emitter for a routed schematic (grid `(0,0)` maps here).
pub fn grid_origin_px(schem: &Schematic, routed: &RoutedSchematic) -> (f32, f32) {
    let cell = schem.options.cell_px;
    (
        -(routed.min_gx) as f32 * cell,
        -(routed.min_gy) as f32 * cell,
    )
}

fn kind_name(c: &Component) -> String {
    serde_json::to_value(c.kind)
        .ok()
        .and_then(|k| k.as_str().map(String::from))
        .unwrap_or_default()
}

/// Map `(comp, pin)` → net name.
fn pin_nets(schem: &Schematic) -> BTreeMap<(String, String), String> {
    schem
        .nets
        .iter()
        .flat_map(|n| {
            n.pins
                .iter()
                .map(move |p| ((p.comp.clone(), p.pin.clone()), n.name.clone()))
        })
        .collect()
}

/// `"d(6,12) g(5,13) s(6,14)"`: grid positions of a component's pins (unconnected MOS bulk omitted).
pub fn pin_positions_text(schem: &Schematic, c: &Component) -> String {
    let nets = pin_nets(schem);
    all_component_pins(c)
        .into_iter()
        .filter(|(pin, _)| {
            !(c.kind.is_mos() && pin == "b" && !nets.contains_key(&(c.id.clone(), pin.clone())))
        })
        .map(|(pin, p)| format!("{pin}({},{})", p.x, p.y))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, Serialize)]
pub struct NetRouteSummary {
    pub net: String,
    /// Wire polylines in grid coordinates, e.g. `"(23,8)-(23,12)-(25,12)"`.
    pub paths: Vec<String>,
    /// Total wire length in grid cells.
    pub length: i32,
    pub bends: usize,
    pub crossings: usize,
    pub pins: usize,
    /// `auto`, `drawn` or `virtual`.
    pub draw: &'static str,
    /// Separately drawn parts (cut nets); 1 = drawn whole.
    pub parts: usize,
}

/// Join unit/orthogonal grid segments into maximal polylines (split at branch points).
fn polylines(segs: &[(GridPoint, GridPoint)]) -> Vec<Vec<GridPoint>> {
    let mut adj: BTreeMap<(i32, i32), Vec<(i32, i32)>> = BTreeMap::new();
    let key = |p: GridPoint| (p.x, p.y);
    for &(a, b) in segs {
        // Expand to unit steps so T-junctions in the middle of a segment are found.
        let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
        let mut p = a;
        while p != b {
            let q = GridPoint::new(p.x + dx, p.y + dy);
            adj.entry(key(p)).or_default().push(key(q));
            adj.entry(key(q)).or_default().push(key(p));
            p = q;
        }
    }
    for v in adj.values_mut() {
        v.sort();
        v.dedup();
    }
    let mut used: std::collections::BTreeSet<((i32, i32), (i32, i32))> = Default::default();
    let canon = |a: (i32, i32), b: (i32, i32)| if a <= b { (a, b) } else { (b, a) };
    let mut out = Vec::new();
    // Start walks at endpoints/branch points first, then any remaining cycles.
    let mut starts: Vec<(i32, i32)> = adj
        .iter()
        .filter(|(_, n)| n.len() != 2)
        .map(|(k, _)| *k)
        .collect();
    starts.extend(adj.keys().copied());
    for s in starts {
        for &n0 in adj.get(&s).cloned().unwrap_or_default().iter() {
            if used.contains(&canon(s, n0)) {
                continue;
            }
            let mut line = vec![s];
            let (mut prev, mut cur) = (s, n0);
            used.insert(canon(prev, cur));
            loop {
                line.push(cur);
                let nb = &adj[&cur];
                if nb.len() != 2 {
                    break;
                }
                let next = if nb[0] == prev { nb[1] } else { nb[0] };
                if used.contains(&canon(cur, next)) {
                    break;
                }
                used.insert(canon(cur, next));
                prev = cur;
                cur = next;
            }
            // Keep only corners.
            let mut pts: Vec<(i32, i32)> = Vec::new();
            for (i, &p) in line.iter().enumerate() {
                if i == 0 || i == line.len() - 1 {
                    pts.push(p);
                    continue;
                }
                let (a, c) = (line[i - 1], line[i + 1]);
                if (a.0 == p.0) != (p.0 == c.0) {
                    pts.push(p);
                }
            }
            out.push(pts.into_iter().map(|(x, y)| GridPoint::new(x, y)).collect());
        }
    }
    out
}

/// Per-net route summaries, worst first (crossings, then length).
pub fn net_route_summaries(schem: &Schematic, routed: &RoutedSchematic) -> Vec<NetRouteSummary> {
    let mut out: Vec<NetRouteSummary> = routed
        .nets
        .iter()
        .map(|rn| {
            let segs: Vec<(GridPoint, GridPoint)> =
                rn.route.segments.iter().map(|s| (s.a, s.b)).collect();
            let lines = polylines(&segs);
            let length = segs
                .iter()
                .map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs())
                .sum();
            let bends = lines.iter().map(|l| l.len().saturating_sub(2)).sum();
            let crossings = routed
                .crossings
                .iter()
                .filter(|c| c.horiz_net_id == rn.net_id || c.vert_net_id == rn.net_id)
                .count();
            let net = schem.net(&rn.net_id);
            NetRouteSummary {
                net: rn.name.clone(),
                paths: lines
                    .iter()
                    .map(|l| {
                        l.iter()
                            .map(|p| format!("({},{})", p.x, p.y))
                            .collect::<Vec<_>>()
                            .join("-")
                    })
                    .collect(),
                length,
                bends,
                crossings,
                pins: net.map(|n| n.pins.len()).unwrap_or(0),
                draw: net.map(|n| n.draw_mode().as_str()).unwrap_or("auto"),
                parts: rn.parts,
            }
        })
        .collect();
    out.sort_by(|a, b| b.crossings.cmp(&a.crossings).then(b.length.cmp(&a.length)));
    out
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct PointInfo {
    pub gx: i32,
    pub gy: i32,
    /// Components whose body covers the point (`id kind`, plus `edge` when on the outline).
    pub bodies: Vec<String>,
    /// Pins exactly at the point: `Comp.pin (net)`.
    pub pins: Vec<String>,
    /// Nets whose wires pass through the point.
    pub wires: Vec<String>,
    /// Labels whose box covers the point.
    pub labels: Vec<String>,
}

/// Everything at grid point `(gx, gy)`.
pub fn inspect_point(schem: &Schematic, routed: &RoutedSchematic, gx: i32, gy: i32) -> PointInfo {
    let nets = pin_nets(schem);
    let mut info = PointInfo {
        gx,
        gy,
        ..Default::default()
    };
    for c in &schem.components {
        let (w, h) = c.footprint();
        if w > 0 && h > 0 && gx >= c.gx && gx <= c.gx + w && gy >= c.gy && gy <= c.gy + h {
            let edge = gx == c.gx || gx == c.gx + w || gy == c.gy || gy == c.gy + h;
            info.bodies.push(format!(
                "{} {}{}",
                c.id,
                kind_name(c),
                if edge { " (outline)" } else { "" }
            ));
        }
        for (pin, p) in all_component_pins(c) {
            if p.x == gx && p.y == gy {
                let net = nets
                    .get(&(c.id.clone(), pin.clone()))
                    .cloned()
                    .unwrap_or_else(|| "unconnected".into());
                info.pins.push(format!("{}.{pin} ({net})", c.id));
            }
        }
    }
    for rn in &routed.nets {
        let hit = rn.route.segments.iter().any(|s| {
            let (x0, x1) = (s.a.x.min(s.b.x), s.a.x.max(s.b.x));
            let (y0, y1) = (s.a.y.min(s.b.y), s.a.y.max(s.b.y));
            gx >= x0 && gx <= x1 && gy >= y0 && gy <= y1
        });
        if hit {
            info.wires.push(rn.name.clone());
        }
    }
    let cell = schem.options.cell_px;
    let (ox, oy) = grid_origin_px(schem, routed);
    let (px, py) = (ox + gx as f32 * cell, oy + gy as f32 * cell);
    for l in label_boxes_px(schem, routed) {
        if (px - l.cx).abs() <= l.half_w + cell * 0.5 && (py - l.cy).abs() <= l.half_h + cell * 0.5
        {
            info.labels.push(format!("`{}` of {}", l.text, l.owner));
        }
    }
    info
}

#[derive(Clone, Debug, Serialize)]
pub struct LabelBox {
    pub owner: String,
    /// `component`, `probe` or `net`.
    pub kind: &'static str,
    pub text: String,
    /// Label centre and half-size in grid units (fractional).
    pub at: [f32; 2],
    pub half: [f32; 2],
    /// Offset from its anchor in px (what `set_label_offset` takes).
    pub offset: [f32; 2],
}

fn label_boxes_px(
    schem: &Schematic,
    routed: &RoutedSchematic,
) -> Vec<crate::svg_emit::PlacedLabel> {
    let cell = schem.options.cell_px;
    let cols = (routed.max_gx - routed.min_gx).max(6);
    let rows = (routed.max_gy - routed.min_gy).max(6);
    let (ox, oy) = grid_origin_px(schem, routed);
    place_labels(
        schem,
        routed,
        ox,
        oy,
        cols as f32 * cell,
        rows as f32 * cell,
    )
}

/// All placed labels with their boxes in grid units.
pub fn label_boxes(schem: &Schematic, routed: &RoutedSchematic) -> Vec<LabelBox> {
    let cell = schem.options.cell_px;
    let (ox, oy) = grid_origin_px(schem, routed);
    let r = |v: f32| (v * 100.0).round() / 100.0;
    label_boxes_px(schem, routed)
        .into_iter()
        .map(|l| LabelBox {
            kind: if l.is_net {
                "net"
            } else if l.is_probe {
                "probe"
            } else {
                "component"
            },
            owner: l.owner,
            text: l.text,
            at: [r((l.cx - ox) / cell), r((l.cy - oy) / cell)],
            half: [r(l.half_w / cell), r(l.half_h / cell)],
            offset: [r(l.offset[0]), r(l.offset[1])],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polylines_keep_corners_and_split_branches() {
        let p = |x, y| GridPoint::new(x, y);
        // An L plus a branch at the corner.
        let lines = polylines(&[(p(0, 0), p(3, 0)), (p(3, 0), p(3, 2)), (p(3, 0), p(5, 0))]);
        let text: Vec<String> = lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|q| format!("({},{})", q.x, q.y))
                    .collect::<Vec<_>>()
                    .join("-")
            })
            .collect();
        assert_eq!(lines.len(), 3, "{text:?}");
        assert!(text.contains(&"(0,0)-(3,0)".to_string()), "{text:?}");
    }
}
