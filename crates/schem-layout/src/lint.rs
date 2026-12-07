//! Layout checker: finds readability problems in a placed + routed schematic so a caller
//! (human or LLM) can fix them without having to inspect the picture.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::ir::Schematic;
use crate::router::{RoutedSchematic, WireSegmentPx};
use crate::svg_emit::{PlacedLabel, place_labels};
use crate::symbols::{all_component_pins, component_center_grid, pin_grid_pos};

#[derive(Clone, Debug, Serialize)]
pub struct LayoutIssue {
    /// `error` (wrong / unreadable), `warn` (hurts readability), or `info`.
    pub severity: &'static str,
    /// Machine-readable category, e.g. `label_overlaps_wire`.
    pub kind: &'static str,
    pub message: String,
    /// Component, net or probe ids involved.
    pub ids: Vec<String>,
    /// Approximate location in SVG pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f32; 2]>,
}

#[derive(Clone, Copy)]
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Rect {
    fn intersects(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
    fn hits_segment(&self, s: &WireSegmentPx) -> bool {
        let seg = Rect {
            x0: s.x1.min(s.x2) - 0.5,
            y0: s.y1.min(s.y2) - 0.5,
            x1: s.x1.max(s.x2) + 0.5,
            y1: s.y1.max(s.y2) + 0.5,
        };
        self.intersects(&seg)
    }
}

fn label_rect(l: &PlacedLabel) -> Rect {
    Rect {
        x0: l.cx - l.half_w,
        y0: l.cy - l.half_h,
        x1: l.cx + l.half_w,
        y1: l.cy + l.half_h,
    }
}

fn label_name(l: &PlacedLabel) -> String {
    if l.is_probe {
        format!("probe label `{}` ({})", l.text, l.owner)
    } else {
        format!("label `{}` of {}", l.text, l.owner)
    }
}

/// Check placement, routing and label layout. Issues are sorted errors → warnings → info.
pub fn check_layout(schem: &Schematic, routed: &RoutedSchematic) -> Vec<LayoutIssue> {
    let mut issues = Vec::new();
    let cell_px = schem.options.cell_px;
    let cols = (routed.max_gx - routed.min_gx).max(6);
    let rows = (routed.max_gy - routed.min_gy).max(6);
    let (width, height) = (cols as f32 * cell_px, rows as f32 * cell_px);
    let ox = -(routed.min_gx) as f32 * cell_px;
    let oy = -(routed.min_gy) as f32 * cell_px;

    // --- routing -----------------------------------------------------------------------------
    if routed.overflow_edges > 0 {
        issues.push(LayoutIssue {
            severity: "error",
            kind: "routing_overflow",
            message: format!(
                "{} wire edges exceed channel capacity (wires drawn on top of each other); spread components apart",
                routed.overflow_edges
            ),
            ids: vec![],
            at: None,
        });
    }
    for n in &routed.nets {
        if n.detached {
            issues.push(LayoutIssue {
                severity: "error",
                kind: "net_unrouted",
                message: format!("net `{}` could not be fully routed", n.name),
                ids: vec![n.net_id.clone()],
                at: None,
            });
        }
    }

    // Every pin of a routed net must actually be touched by that net's wires.
    for n in &schem.nets {
        if n.pins.len() < 2 {
            continue;
        }
        let Some(rn) = routed.nets.iter().find(|r| r.net_id == n.id) else {
            continue;
        };
        let pts: Vec<_> = n
            .pins
            .iter()
            .map(|pr| {
                schem
                    .component(&pr.comp)
                    .and_then(|c| pin_grid_pos(c, &pr.pin))
            })
            .collect();
        for (i, pr) in n.pins.iter().enumerate() {
            let Some(pt) = pts[i] else {
                continue;
            };
            // Pins that abut another pin of the same net (series stack, cap on GND) need no wire.
            let abuts = pts
                .iter()
                .enumerate()
                .any(|(j, q)| j != i && q.is_some_and(|q| q.x == pt.x && q.y == pt.y));
            let reached = abuts
                || rn.route.segments.iter().any(|sg| {
                    let (x0, x1) = (sg.a.x.min(sg.b.x), sg.a.x.max(sg.b.x));
                    let (y0, y1) = (sg.a.y.min(sg.b.y), sg.a.y.max(sg.b.y));
                    pt.x >= x0 && pt.x <= x1 && pt.y >= y0 && pt.y <= y1
                });
            if !reached {
                issues.push(LayoutIssue {
                    severity: "error",
                    kind: "pin_not_wired",
                    message: format!(
                        "pin {}.{} has no wire although it is on net `{}` (router could not reach it; move parts apart)",
                        pr.comp, pr.pin, n.name
                    ),
                    ids: vec![pr.comp.clone(), n.id.clone()],
                    at: Some([ox + pt.x as f32 * cell_px, oy + pt.y as f32 * cell_px]),
                });
            }
        }
    }

    // --- connectivity ------------------------------------------------------------------------
    for n in &schem.nets {
        if n.pins.len() < 2 {
            issues.push(LayoutIssue {
                severity: "warn",
                kind: "single_pin_net",
                message: format!("net `{}` connects only one pin", n.name),
                ids: vec![n.id.clone()],
                at: None,
            });
        }
    }
    let connected: BTreeSet<(String, String)> = schem
        .nets
        .iter()
        .flat_map(|n| n.pins.iter().map(|p| (p.comp.clone(), p.pin.clone())))
        .collect();
    for c in &schem.components {
        for (pin, _) in all_component_pins(c) {
            if (c.kind.is_mos() && pin == "b") || connected.contains(&(c.id.clone(), pin.clone())) {
                continue;
            }
            issues.push(LayoutIssue {
                severity: "info",
                kind: "unconnected_pin",
                message: format!("pin {}.{} is not connected", c.id, pin),
                ids: vec![c.id.clone()],
                at: None,
            });
        }
    }

    // --- component overlap --------------------------------------------------------------------
    let bodies: Vec<(String, Rect)> = schem
        .components
        .iter()
        .filter(|c| c.footprint().0 > 0)
        .map(|c| {
            let (w, h) = c.footprint();
            let center = component_center_grid(c);
            let (cx, cy) = (
                ox + center.x as f32 * cell_px,
                oy + center.y as f32 * cell_px,
            );
            let (hw, hh) = (
                w as f32 * 0.5 * cell_px - 8.0,
                h as f32 * 0.5 * cell_px - 8.0,
            );
            (
                c.id.clone(),
                Rect {
                    x0: cx - hw,
                    y0: cy - hh,
                    x1: cx + hw,
                    y1: cy + hh,
                },
            )
        })
        .collect();
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            if bodies[i].1.intersects(&bodies[j].1) {
                issues.push(LayoutIssue {
                    severity: "error",
                    kind: "components_overlap",
                    message: format!("{} and {} overlap", bodies[i].0, bodies[j].0),
                    ids: vec![bodies[i].0.clone(), bodies[j].0.clone()],
                    at: Some([bodies[i].1.x0, bodies[i].1.y0]),
                });
            }
        }
    }

    // --- supply / port markers ------------------------------------------------------------------
    // Markers have no footprint, so the body check above misses them. Each marker's pin must not
    // share a vertex with another marker, sit on a pin of a different net, or sit inside a body.
    let net_of: std::collections::BTreeMap<(String, String), String> = schem
        .nets
        .iter()
        .flat_map(|n| {
            n.pins
                .iter()
                .map(move |p| ((p.comp.clone(), p.pin.clone()), n.name.clone()))
        })
        .collect();
    let is_marker = |c: &crate::ir::Component| c.kind.is_supply() || c.kind.is_port();
    let px = |x: i32, y: i32| [ox + x as f32 * cell_px, oy + y as f32 * cell_px];
    let markers: Vec<(&crate::ir::Component, i32, i32)> = schem
        .components
        .iter()
        .filter(|c| is_marker(c))
        .filter_map(|c| {
            let pin = all_component_pins(c).into_iter().next()?.0;
            let pt = pin_grid_pos(c, &pin)?;
            Some((c, pt.x, pt.y))
        })
        .collect();
    for (i, &(a, ax, ay)) in markers.iter().enumerate() {
        for &(b, bx, by) in markers.iter().skip(i + 1) {
            if (ax, ay) == (bx, by) {
                issues.push(LayoutIssue {
                    severity: "error",
                    kind: "markers_overlap",
                    message: format!(
                        "{} and {} sit on the same grid point ({ax},{ay})",
                        a.id, b.id
                    ),
                    ids: vec![a.id.clone(), b.id.clone()],
                    at: Some(px(ax, ay)),
                });
            }
        }
        let a_pin = all_component_pins(a)
            .into_iter()
            .next()
            .map(|p| p.0)
            .unwrap_or_default();
        let a_net = net_of.get(&(a.id.clone(), a_pin));
        for c in schem.components.iter().filter(|c| !is_marker(c)) {
            let (w, h) = c.footprint();
            if w > 0 && h > 0 && ax > c.gx && ax < c.gx + w && ay > c.gy && ay < c.gy + h {
                issues.push(LayoutIssue {
                    severity: "error",
                    kind: "marker_in_symbol",
                    message: format!("{} ({ax},{ay}) sits inside symbol {}", a.id, c.id),
                    ids: vec![a.id.clone(), c.id.clone()],
                    at: Some(px(ax, ay)),
                });
                continue;
            }
            for (pin, _) in all_component_pins(c) {
                let Some(pt) = pin_grid_pos(c, &pin) else {
                    continue;
                };
                if (pt.x, pt.y) != (ax, ay) {
                    continue;
                }
                let other = net_of.get(&(c.id.clone(), pin.clone()));
                if a_net.is_none() || other != a_net {
                    issues.push(LayoutIssue {
                        severity: "error",
                        kind: "marker_on_pin",
                        message: format!(
                            "{} sits on pin {}.{} of another net (`{}`)",
                            a.id,
                            c.id,
                            pin,
                            other.map(String::as_str).unwrap_or("unconnected")
                        ),
                        ids: vec![a.id.clone(), c.id.clone()],
                        at: Some(px(ax, ay)),
                    });
                }
            }
        }
    }

    // --- labels -------------------------------------------------------------------------------
    let labels = place_labels(schem, routed, ox, oy, width, height);
    for (i, l) in labels.iter().enumerate() {
        let r = label_rect(l);
        if r.x0 < 0.0 || r.y0 < 0.0 || r.x1 > width || r.y1 > height {
            issues.push(LayoutIssue {
                severity: "warn",
                kind: "label_clipped",
                message: format!("{} extends past the drawing edge", label_name(l)),
                ids: vec![l.owner.clone()],
                at: Some([l.cx, l.cy]),
            });
        }
        for m in labels.iter().skip(i + 1) {
            if r.intersects(&label_rect(m)) {
                issues.push(LayoutIssue {
                    severity: "warn",
                    kind: "labels_overlap",
                    message: format!("{} overlaps {}", label_name(l), label_name(m)),
                    ids: vec![l.owner.clone(), m.owner.clone()],
                    at: Some([l.cx, l.cy]),
                });
            }
        }
        let mut hit_nets: Vec<String> = Vec::new();
        for n in &routed.nets {
            if n.segments_px.iter().any(|s| r.hits_segment(s)) {
                hit_nets.push(n.name.clone());
            }
        }
        if !hit_nets.is_empty() {
            issues.push(LayoutIssue {
                severity: "warn",
                kind: "label_overlaps_wire",
                message: format!(
                    "{} sits on wire(s) of net {}",
                    label_name(l),
                    hit_nets.join(", ")
                ),
                ids: std::iter::once(l.owner.clone()).chain(hit_nets).collect(),
                at: Some([l.cx, l.cy]),
            });
        }
        for (cid, body) in &bodies {
            if r.intersects(body) {
                issues.push(LayoutIssue {
                    severity: "warn",
                    kind: "label_overlaps_symbol",
                    message: format!("{} overlaps symbol {}", label_name(l), cid),
                    ids: vec![l.owner.clone(), cid.clone()],
                    at: Some([l.cx, l.cy]),
                });
            }
        }
    }

    // --- near-coincident parallel wires of different nets ---------------------------------------
    let near = schem.options.track_pitch_px * 1.6;
    let min_run = cell_px;
    let mut reported: BTreeSet<(String, String)> = BTreeSet::new();
    for (ai, a) in routed.nets.iter().enumerate() {
        for b in routed.nets.iter().skip(ai + 1) {
            let key = (a.name.clone(), b.name.clone());
            if reported.contains(&key) {
                continue;
            }
            'outer: for sa in &a.segments_px {
                for sb in &b.segments_px {
                    if sa.is_horizontal != sb.is_horizontal {
                        continue;
                    }
                    let (gap, lo, hi) = if sa.is_horizontal {
                        (
                            (sa.y1 - sb.y1).abs(),
                            sa.x1.min(sa.x2).max(sb.x1.min(sb.x2)),
                            sa.x1.max(sa.x2).min(sb.x1.max(sb.x2)),
                        )
                    } else {
                        (
                            (sa.x1 - sb.x1).abs(),
                            sa.y1.min(sa.y2).max(sb.y1.min(sb.y2)),
                            sa.y1.max(sa.y2).min(sb.y1.max(sb.y2)),
                        )
                    };
                    if gap > 0.1 && gap < near && hi - lo >= min_run {
                        let at = if sa.is_horizontal {
                            [(lo + hi) / 2.0, sa.y1]
                        } else {
                            [sa.x1, (lo + hi) / 2.0]
                        };
                        issues.push(LayoutIssue {
                            severity: "warn",
                            kind: "parallel_wires_close",
                            message: format!(
                                "nets `{}` and `{}` run {:.1} px apart for {:.0} px (easy to confuse)",
                                a.name,
                                b.name,
                                gap,
                                hi - lo
                            ),
                            ids: vec![a.net_id.clone(), b.net_id.clone()],
                            at: Some(at),
                        });
                        reported.insert(key);
                        break 'outer;
                    }
                }
            }
        }
    }

    if !routed.crossings.is_empty() {
        issues.push(LayoutIssue {
            severity: "info",
            kind: "crossings",
            message: format!("{} wire crossings", routed.crossings.len()),
            ids: vec![],
            at: None,
        });
    }

    let rank = |s: &str| match s {
        "error" => 0,
        "warn" => 1,
        _ => 2,
    };
    issues.sort_by_key(|i| rank(i.severity));
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{CompactCircuitSpec, build_schematic_from_spec};
    use crate::router::route_schematic;

    fn kinds(spec: serde_json::Value) -> Vec<&'static str> {
        let spec: CompactCircuitSpec = serde_json::from_value(spec).unwrap();
        let schem = build_schematic_from_spec(&spec).unwrap();
        check_layout(&schem, &route_schematic(&schem))
            .into_iter()
            .map(|i| i.kind)
            .collect()
    }

    #[test]
    fn markers_on_same_point_or_foreign_pin_are_errors() {
        let base = |port_at: [i32; 2]| {
            serde_json::json!({
                "components": [
                    {"id": "M", "kind": "nmos", "gx": 4, "gy": 4},
                    {"id": "G", "kind": "gnd", "gx": 5, "gy": 8},
                    {"id": "P", "kind": "port", "gx": port_at[0], "gy": port_at[1]},
                    {"id": "A", "kind": "port", "gx": 1, "gy": 5}
                ],
                "nets": [
                    {"name": "GND", "pins": ["G.p", "M.s"]},
                    {"name": "D", "pins": ["P.p", "M.d"]},
                    {"name": "IN", "pins": ["A.p", "M.g"]}
                ]
            })
        };
        assert!(!kinds(base([9, 4])).iter().any(|k| k.starts_with("marker")));
        assert!(kinds(base([5, 8])).contains(&"markers_overlap"));
        assert!(kinds(base([5, 5])).contains(&"marker_in_symbol"));
        // Port of net D placed on M's gate (net IN): foreign pin.
        let spec: CompactCircuitSpec = serde_json::from_value(base([9, 4])).unwrap();
        let schem = build_schematic_from_spec(&spec).unwrap();
        let g = pin_grid_pos(schem.component("M").unwrap(), "g").unwrap();
        assert!(kinds(base([g.x, g.y])).contains(&"marker_on_pin"));
        // ...while sitting on a pin of its own net is fine.
        let d = pin_grid_pos(schem.component("M").unwrap(), "d").unwrap();
        assert!(!kinds(base([d.x, d.y])).contains(&"marker_on_pin"));
    }
}
