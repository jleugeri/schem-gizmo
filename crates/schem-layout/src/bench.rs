//! Placement benchmark: textbook circuits with hand-drawn reference layouts. Auto-placement is run
//! on each (positions and orientations wiped) and compared with the reference by how parts sit
//! relative to each other and which way they face, so absolute offsets do not matter.

use serde::Serialize;

use crate::api::{CompactCircuitSpec, build_schematic_from_spec};
use crate::ir::{PlaceWeights, Schematic};
use crate::lint::check_layout;
use crate::placer::auto_place;
use crate::router::route_schematic;

#[derive(Clone, Debug, Serialize)]
pub struct BenchResult {
    pub name: String,
    /// `0.75·relation + 0.25·orientation`, in `[0, 1]`.
    pub similarity: f32,
    /// Share of device pairs with the same left/level/right and above/level/below relation.
    pub relation: f32,
    /// Share of devices facing the same way (flip) as in the reference.
    pub orientation: f32,
    pub crossings: usize,
    pub errors: usize,
    /// Layout errors in the reference itself (should be 0).
    pub ref_errors: usize,
}

fn rel(d: i32) -> i8 {
    if d < -1 {
        -1
    } else if d > 1 {
        1
    } else {
        0
    }
}

/// Compare device placement of `auto` with `reference` (same component ids).
pub fn similarity(reference: &Schematic, auto: &Schematic) -> (f32, f32) {
    let devs: Vec<&str> = reference
        .components
        .iter()
        .filter(|c| c.footprint().0 > 0)
        .map(|c| c.id.as_str())
        .collect();
    let pos = |s: &Schematic, id: &str| s.component(id).map(|c| (c.gx, c.gy, c.flip));
    let (mut same, mut pairs) = (0usize, 0usize);
    for (i, a) in devs.iter().enumerate() {
        for b in &devs[i + 1..] {
            let (Some(ra), Some(rb), Some(xa), Some(xb)) = (
                pos(reference, a),
                pos(reference, b),
                pos(auto, a),
                pos(auto, b),
            ) else {
                continue;
            };
            pairs += 1;
            if rel(rb.0 - ra.0) == rel(xb.0 - xa.0) && rel(rb.1 - ra.1) == rel(xb.1 - xa.1) {
                same += 1;
            }
        }
    }
    let flips = devs
        .iter()
        .filter(
            |id| matches!((pos(reference, id), pos(auto, id)), (Some(r), Some(x)) if r.2 == x.2),
        )
        .count();
    let relation = if pairs == 0 {
        1.0
    } else {
        same as f32 / pairs as f32
    };
    let orientation = if devs.is_empty() {
        1.0
    } else {
        flips as f32 / devs.len() as f32
    };
    (relation, orientation)
}

/// The reference schematic of a benchmark spec, and its auto-placed twin.
pub fn bench_pair(
    spec: &CompactCircuitSpec,
    weights: &PlaceWeights,
) -> Result<(Schematic, Schematic), String> {
    let mut reference = build_schematic_from_spec(spec)?;
    reference.options.place_weights = weights.clone();
    let mut auto = reference.clone();
    for c in auto.components.iter_mut() {
        c.flip = false;
        c.rot = 0;
        c.locked = false;
    }
    for n in auto.nets.iter_mut() {
        n.cuts.clear();
    }
    auto_place(&mut auto);
    Ok((reference, auto))
}

pub fn run_bench(
    name: &str,
    spec: &CompactCircuitSpec,
    weights: &PlaceWeights,
) -> Result<BenchResult, String> {
    let (reference, auto) = bench_pair(spec, weights)?;
    let (relation, orientation) = similarity(&reference, &auto);
    let routed = route_schematic(&auto);
    let errors = check_layout(&auto, &routed)
        .iter()
        .filter(|i| i.severity == "error")
        .count();
    let ref_errors = check_layout(&reference, &route_schematic(&reference))
        .iter()
        .filter(|i| i.severity == "error")
        .count();
    Ok(BenchResult {
        ref_errors,
        name: name.to_string(),
        similarity: 0.75 * relation + 0.25 * orientation,
        relation,
        orientation,
        crossings: routed.crossings.len(),
        errors,
    })
}

/// Objective for tuning (higher is better): mean similarity, minus small charges for crossings
/// and layout errors.
pub fn objective(results: &[BenchResult]) -> f32 {
    if results.is_empty() {
        return 0.0;
    }
    let n = results.len() as f32;
    results
        .iter()
        .map(|r| r.similarity - 0.02 * r.crossings as f32 - 0.1 * r.errors as f32)
        .sum::<f32>()
        / n
}
