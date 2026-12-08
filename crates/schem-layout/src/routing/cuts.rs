//! Net-cut optimizer: decides which `auto` nets to draw in labelled parts instead of as one wire.
//!
//! Heuristic. A routed drawing scores
//! `S = w_x·crossings + w_l·wire length + w_b·bends + w_c·breaks` ([`CutWeights`]), where a net
//! drawn in k labelled parts has k-1 breaks.
//! Candidate cuts of a net come from the spanning tree of its pins: dropping its `k` longest edges
//! (k = 1..3) splits the pins into nearby groups, and `k = pins-1` cuts every pin apart. Each
//! candidate is re-routed and scored; the best one is applied if it lowers `S` by more than
//! `min_gain`, and the search repeats until nothing helps. With `w_c > w_x` a cut has to remove
//! more crossings than the breaks it adds (long detours count through length and bends).
//! Only nets in trouble are tried (with crossings, or long or bendy wires), worst first.

use crate::inspect::net_route_summaries;
use crate::ir::{CutWeights, NetDraw, PinRef, Schematic};
use crate::router::{RoutedSchematic, route_schematic};
use crate::routing::fragments::{cut_by_spanning_tree, is_uncuttable, net_fragments};

/// Score of a routed drawing (lower is better).
pub fn drawing_score(schem: &Schematic, routed: &RoutedSchematic) -> f32 {
    let w: &CutWeights = &schem.options.cut_weights;
    let summaries = net_route_summaries(schem, routed);
    let length: i32 = summaries.iter().map(|s| s.length).sum();
    let bends: usize = summaries.iter().map(|s| s.bends).sum();
    // Discontinuities: a net drawn in k parts has k-1 breaks.
    let breaks: usize = schem
        .nets
        .iter()
        .map(|n| net_fragments(schem, n).len().saturating_sub(1))
        .sum();
    w.crossing * routed.crossings.len() as f32
        + w.length * length as f32
        + w.bend * bends as f32
        + w.cut * breaks as f32
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct CutReport {
    /// `net: parts` for every net drawn in parts after optimizing.
    pub cut: Vec<String>,
    pub score_before: f32,
    pub score_after: f32,
    pub crossings_before: usize,
    pub crossings_after: usize,
}

fn eligible(schem: &Schematic, net_id: &str) -> bool {
    let Some(n) = schem.net(net_id) else {
        return false;
    };
    n.draw_mode() == NetDraw::Auto
        && !is_uncuttable(n)
        && n.pins.len() >= 2
        && !n
            .pins
            .iter()
            .any(|p| schem.component(&p.comp).is_some_and(|c| c.kind.is_supply()))
}

/// Clear the cuts of all `auto` nets, then greedily cut nets while that improves the score.
pub fn optimize_cuts(schem: &mut Schematic) -> CutReport {
    for n in schem.nets.iter_mut() {
        if n.draw_mode() == NetDraw::Auto {
            n.cuts.clear();
        }
    }
    let mut routed = route_schematic(schem);
    let mut score = drawing_score(schem, &routed);
    let mut report = CutReport {
        score_before: score,
        crossings_before: routed.crossings.len(),
        ..Default::default()
    };
    let w = schem.options.cut_weights.clone();
    for _round in 0..8 {
        // Worst nets first: crossings, then length.
        let mut troubled: Vec<(usize, i32, String)> = net_route_summaries(schem, &routed)
            .into_iter()
            .filter_map(|s| {
                let id = schem.nets.iter().find(|n| n.name == s.net)?.id.clone();
                (eligible(schem, &id) && (s.crossings > 0 || s.length >= 16 || s.bends >= 5))
                    .then_some((s.crossings, s.length, id))
            })
            .collect();
        troubled.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        troubled.truncate(8);

        let mut best: Option<(f32, String, Vec<Vec<PinRef>>, RoutedSchematic)> = None;
        for (_, _, id) in &troubled {
            let net = schem.net(id).unwrap().clone();
            let mut candidates: Vec<Vec<Vec<PinRef>>> = Vec::new();
            if !net.cuts.is_empty() {
                candidates.push(Vec::new()); // uncut again
            }
            let n_pins = net.pins.len();
            for k in [1, 2, 3, n_pins - 1] {
                if k == 0 || k > n_pins - 1 {
                    continue;
                }
                let groups = cut_by_spanning_tree(schem, &net, k);
                if groups.len() > 1 && !candidates.contains(&groups) && groups != net.cuts {
                    candidates.push(groups);
                }
            }
            for groups in candidates {
                let mut trial = schem.clone();
                trial.net_mut(id).unwrap().cuts = groups.clone();
                let r = route_schematic(&trial);
                let s = drawing_score(&trial, &r);
                if std::env::var_os("SCHEM_CUT_DEBUG").is_some() {
                    eprintln!(
                        "  {} into {} parts: score {s:.2} (now {score:.2}), crossings {}",
                        net.name,
                        groups.len().max(1),
                        r.crossings.len()
                    );
                }
                if best.as_ref().is_none_or(|(b, ..)| s < *b) {
                    best = Some((s, id.clone(), groups, r));
                }
            }
        }
        match best {
            Some((s, id, groups, r)) if s < score - w.min_gain => {
                schem.net_mut(&id).unwrap().cuts = groups;
                score = s;
                routed = r;
            }
            _ => break,
        }
    }
    report.score_after = score;
    report.crossings_after = routed.crossings.len();
    report.cut = schem
        .nets
        .iter()
        .filter(|n| n.draw_mode() == NetDraw::Auto && !n.cuts.is_empty())
        .map(|n| format!("{}: {} parts", n.name, net_fragments(schem, n).len()))
        .collect();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{CompactCircuitSpec, build_schematic_from_spec};
    use crate::ir::PinRef;
    use crate::lint::check_layout;

    fn chain() -> Schematic {
        let spec: CompactCircuitSpec = serde_json::from_value(serde_json::json!({
            "components": [
                {"id": "A", "kind": "not", "gx": 2, "gy": 2},
                {"id": "B", "kind": "not", "gx": 8, "gy": 2},
                {"id": "C", "kind": "not", "gx": 2, "gy": 10},
                {"id": "D", "kind": "not", "gx": 8, "gy": 10}
            ],
            "nets": [
                {"name": "x", "pins": ["A.out", "B.in", "C.in", "D.in"]},
                {"name": "y", "pins": ["B.out", "C.out"]}
            ]
        }))
        .unwrap();
        build_schematic_from_spec(&spec).unwrap()
    }

    #[test]
    fn every_part_of_a_cut_net_is_labelled_and_wired() {
        let mut s = chain();
        s.net_mut("n_x").unwrap().cuts = vec![
            vec![PinRef::new("A", "out"), PinRef::new("B", "in")],
            vec![PinRef::new("C", "in"), PinRef::new("D", "in")],
        ];
        let routed = route_schematic(&s);
        let x = routed.nets.iter().find(|n| n.name == "x").unwrap();
        assert_eq!(x.parts, 2);
        assert_eq!(x.labels.len(), 2, "one label per part");
        let svg = crate::svg_emit::render_svg(&s, &routed, false);
        assert_eq!(svg.matches("class=\"schem-net-label\"").count(), 2);
        let issues = check_layout(&s, &routed);
        assert!(
            !issues.iter().any(|i| i.kind == "pin_not_wired"),
            "{issues:?}"
        );
        // Locking the net as drawn ignores the cuts.
        s.net_mut("n_x").unwrap().draw = NetDraw::Drawn;
        assert_eq!(route_schematic(&s).nets[0].parts, 1);
    }

    #[test]
    fn optimizer_never_makes_the_drawing_worse() {
        let mut s = chain();
        let report = optimize_cuts(&mut s);
        assert!(
            report.score_after <= report.score_before + 1e-4,
            "{report:?}"
        );
        // With a huge break penalty nothing is cut.
        let mut s = chain();
        s.options.cut_weights.cut = 100.0;
        assert!(optimize_cuts(&mut s).cut.is_empty());
    }
}
