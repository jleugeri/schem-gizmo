//! Explicit spatial occupancy grid shared by:
//! 1. Non-overlapping component placement & ghost-drag legal snapping (`is_footprint_free`, `nearest_legal_pos`)
//! 2. Fast post-routing free-space label placement (`OccupancyGrid::find_free_label_offset`)
//!    avoiding component bodies, routed wires, and previously placed labels.

use std::collections::BTreeSet;

use crate::ir::{Component, GridPoint, Schematic};
use crate::router::{RoutedSchematic, WireSegmentPx};
use crate::symbols::component_center_grid;

/// Check whether placing component `kind` (footprint `(w, h)`) at `(gx, gy)` is completely free
/// of overlap with every other component in `schem` (ignoring `ignore_comp_id`).
pub fn is_footprint_free(
    schem: &Schematic,
    gx: i32,
    gy: i32,
    w: i32,
    h: i32,
    ignore_comp_id: Option<&str>,
) -> bool {
    for c in &schem.components {
        if ignore_comp_id.is_some_and(|id| id == c.id) {
            continue;
        }
        let (cw, ch) = c.footprint();
        if w > 0 && h > 0 && cw > 0 && ch > 0 {
            if gx < c.gx + cw && c.gx < gx + w && gy < c.gy + ch && c.gy < gy + h {
                return false;
            }
        } else if w == 0 && h == 0 && cw == 0 && ch == 0 {
            if gx == c.gx && gy == c.gy {
                return false;
            }
        } else if w == 0 && h == 0 && cw > 0 && ch > 0 {
            // Do not drop a 0×0 port/supply strictly inside a w×h component interior
            if gx > c.gx && gx < c.gx + cw && gy > c.gy && gy < c.gy + ch {
                return false;
            }
        } else if w > 0
            && h > 0
            && cw == 0
            && ch == 0
            && c.gx > gx
            && c.gx < gx + w
            && c.gy > gy
            && c.gy < gy + h
        {
            return false;
        }
    }
    true
}

/// Find the closest legal `(gx, gy)` to desired `(target_gx, target_gy)` for component `comp_id`.
pub fn nearest_legal_pos(
    schem: &Schematic,
    comp: &Component,
    target_gx: i32,
    target_gy: i32,
) -> (i32, i32) {
    let (w, h) = comp.footprint();
    if is_footprint_free(schem, target_gx, target_gy, w, h, Some(&comp.id)) {
        return (target_gx, target_gy);
    }
    for radius in 1i32..=8 {
        let mut best: Option<(i32, (i32, i32))> = None;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius {
                    continue;
                }
                let nx = target_gx + dx;
                let ny = target_gy + dy;
                if is_footprint_free(schem, nx, ny, w, h, Some(&comp.id)) {
                    let dist2 = dx * dx + dy * dy;
                    if best.is_none_or(|(bd, _)| dist2 < bd) {
                        best = Some((dist2, (nx, ny)));
                    }
                }
            }
        }
        if let Some((_, pt)) = best {
            return pt;
        }
    }
    (comp.gx, comp.gy)
}

/// Fine pixel-space occupancy grid (`step_px = 6.0 px`) tracking symbols, routed wires,
/// and already-placed labels so new unpinned labels snap into genuinely free space in O(1).
pub struct PixelOccupancyGrid {
    step: f32,
    comp_cells: BTreeSet<(i32, i32)>,
    wire_cells: BTreeSet<(i32, i32)>,
    label_cells: BTreeSet<(i32, i32)>,
}

impl PixelOccupancyGrid {
    pub fn from_routed(schem: &Schematic, routed: &RoutedSchematic, ox: f32, oy: f32) -> Self {
        let mut g = Self {
            step: 6.0,
            comp_cells: BTreeSet::new(),
            wire_cells: BTreeSet::new(),
            label_cells: BTreeSet::new(),
        };
        let cell_px = schem.options.cell_px;

        // 1. Mark all component bodies
        for c in &schem.components {
            let center = component_center_grid(c);
            let cx = ox + center.x as f32 * cell_px;
            let cy = oy + center.y as f32 * cell_px;
            let (w, h) = c.footprint();
            if w > 0 && h > 0 {
                let hw = (w as f32 * 0.5) * cell_px - 8.0;
                let hh = (h as f32 * 0.5) * cell_px - 8.0;
                g.mark_rect(cx - hw, cy - hh, cx + hw, cy + hh, 0);
            } else {
                g.mark_rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0, 0);
            }
        }

        // 2. Mark all routed wire segments (including merged pin leads) with small visual clearance
        for net in &routed.nets {
            for seg in &net.segments_px {
                g.mark_wire_segment(seg, 4.5);
            }
            for &[jx, jy] in &net.junctions_px {
                g.mark_rect(jx - 5.0, jy - 5.0, jx + 5.0, jy + 5.0, 1);
            }
        }
        g
    }

    fn cell_range(&self, lo: f32, hi: f32) -> (i32, i32) {
        (
            (lo / self.step).floor() as i32,
            (hi / self.step).floor() as i32,
        )
    }

    fn mark_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, layer: u8) {
        let (ix0, ix1) = self.cell_range(x0.min(x1), x0.max(x1));
        let (iy0, iy1) = self.cell_range(y0.min(y1), y0.max(y1));
        let target = match layer {
            0 => &mut self.comp_cells,
            1 => &mut self.wire_cells,
            _ => &mut self.label_cells,
        };
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                target.insert((ix, iy));
            }
        }
    }

    fn mark_wire_segment(&mut self, seg: &WireSegmentPx, pad: f32) {
        let x0 = seg.x1.min(seg.x2) - pad;
        let x1 = seg.x1.max(seg.x2) + pad;
        let y0 = seg.y1.min(seg.y2) - pad;
        let y1 = seg.y1.max(seg.y2) + pad;
        self.mark_rect(x0, y0, x1, y1, 1);
    }

    pub fn mark_label_box(&mut self, cx: f32, cy: f32, half_w: f32, half_h: f32) {
        self.mark_rect(cx - half_w, cy - half_h, cx + half_w, cy + half_h, 2);
    }

    fn score_box(&self, cx: f32, cy: f32, half_w: f32, half_h: f32, canvas: (f32, f32)) -> f32 {
        let mut penalty = 0.0f32;
        if cx - half_w < 4.0 || cx + half_w > canvas.0 - 4.0 {
            penalty += 250.0;
        }
        if cy - half_h < 4.0 || cy + half_h > canvas.1 - 4.0 {
            penalty += 250.0;
        }
        let (ix0, ix1) = self.cell_range(cx - half_w, cx + half_w);
        let (iy0, iy1) = self.cell_range(cy - half_h, cy + half_h);
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                if self.comp_cells.contains(&(ix, iy)) {
                    penalty += 24.0;
                }
                if self.wire_cells.contains(&(ix, iy)) {
                    penalty += 14.0;
                }
                if self.label_cells.contains(&(ix, iy)) {
                    penalty += 32.0;
                }
            }
        }
        penalty
    }

    /// Choose the cleanest free-space offset `[dx, dy]` around `(anchor_x, anchor_y)` for a
    /// label of size `(2*half_w, 2*half_h)`, strongly preferring `preferred` when collision-free,
    /// then trying cardinal/diagonal rings around the anchor. Marks the chosen box occupied.
    #[allow(clippy::too_many_arguments)]
    pub fn place_label(
        &mut self,
        anchor_x: f32,
        anchor_y: f32,
        preferred: [f32; 2],
        half_w: f32,
        half_h: f32,
        canvas_w: f32,
        canvas_h: f32,
    ) -> [f32; 2] {
        let base_r = preferred[0].hypot(preferred[1]).max(22.0);
        let candidates: Vec<[f32; 2]> = vec![
            preferred,
            [-preferred[0], preferred[1]],
            [preferred[0], -preferred[1]],
            [base_r, 0.0],
            [-base_r, 0.0],
            [0.0, -base_r],
            [0.0, base_r],
            [base_r * 0.9, -base_r * 0.75],
            [-base_r * 0.9, -base_r * 0.75],
            [base_r * 0.9, base_r * 0.75],
            [-base_r * 0.9, base_r * 0.75],
            [preferred[0] * 1.4, preferred[1] * 1.4],
            [-base_r * 1.35, -base_r * 0.5],
            [base_r * 1.35, -base_r * 0.5],
        ];

        let mut best_off = preferred;
        let mut best_score = f32::INFINITY;
        for (rank, cand) in candidates.into_iter().enumerate() {
            let cx = anchor_x + cand[0];
            let cy = anchor_y + cand[1];
            let dist_bias =
                rank as f32 * 0.6 + (cand[0] - preferred[0]).hypot(cand[1] - preferred[1]) * 0.04;
            let score = self.score_box(cx, cy, half_w, half_h, (canvas_w, canvas_h)) + dist_bias;
            if score < best_score {
                best_score = score;
                best_off = cand;
                if score < 0.5 {
                    break;
                }
            }
        }
        self.mark_label_box(
            anchor_x + best_off[0],
            anchor_y + best_off[1],
            half_w,
            half_h,
        );
        best_off
    }
}

/// Helper to return all grid vertices occupied by 2×2 components (excluding `ignore_id`)
/// so the browser editor's ghost drag can snap strictly to legal cells in real time.
pub fn component_footprints(schem: &Schematic) -> Vec<(String, GridPoint, i32, i32)> {
    schem
        .components
        .iter()
        .map(|c| {
            let (w, h) = c.footprint();
            (c.id.clone(), GridPoint::new(c.gx, c.gy), w, h)
        })
        .collect()
}
