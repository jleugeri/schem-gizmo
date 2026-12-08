//! Unified schematic API engine shared identically by the CLI, HTTP editor server, and MCP server:
//! - Deterministic `MutationOp` execution (enforcing non-overlapping moves via `OccupancyGrid`,
//!   Google-Maps-style wire waypoints, and coupled source/sink `[-1, 1]` current probing/unprobing)
//! - Undo/redo `SessionHistory`
//! - Topology-first `CompactCircuitSpec` builder for LLM/API calls
//! - Self-contained interactive HTML widget generator (zero external CDN deps, Safari-safe labels,
//!   pure-JS `keyframes.json` evaluator + signed current dash animation).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::grid::{is_footprint_free, nearest_legal_pos};
use crate::ir::{
    BlockPin, BusSpec, Component, ComponentKind, CrossingStyle, GridPoint, Net, NetDraw, PinRef,
    PortDir, PortSide, Probe, ProbeKind, RenderOptions, Schematic,
};
use crate::placer::{auto_place_holding, localize_supplies};
use crate::router::route_schematic;
use crate::svg_emit::{generate_keyframes_json, render_svg_with_mode};
use crate::symbols::{
    all_component_pins, available_component_probes, available_component_states, local_pin_offsets,
    pin_positive_current_flows_out_comp,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MutationOp {
    MoveComp {
        id: String,
        gx: i32,
        gy: i32,
    },
    RotateComp {
        id: String,
    },
    FlipComp {
        id: String,
    },
    SetPortSide {
        id: String,
        side: PortSide,
    },
    SetLabel {
        id: String,
        label_tex: String,
    },
    SetLabelOffset {
        id: String,
        offset: Option<[f32; 2]>,
    },
    AddNetWaypoint {
        net_id: String,
        gx: i32,
        gy: i32,
    },
    MoveNetWaypoint {
        net_id: String,
        index: usize,
        gx: i32,
        gy: i32,
    },
    RemoveNetWaypoint {
        net_id: String,
        index: usize,
    },
    ClearNetWaypoints {
        net_id: String,
    },
    /// Put a component's label on one side of its symbol: `left`, `right`, `above`, `below`
    /// (or `auto` to clear a pinned offset).
    SetLabelSide {
        id: String,
        side: String,
    },
    SetNetLabelOnly {
        net_id: String,
        label_only: bool,
    },
    /// `auto` (optimizer may cut), `drawn` (always wired) or `virtual` (labels only).
    SetNetDraw {
        net_id: String,
        draw: NetDraw,
    },
    /// Change cut-optimizer weights (omitted fields keep their value).
    SetCutWeights {
        #[serde(default)]
        auto_cut: Option<bool>,
        #[serde(default)]
        crossing: Option<f32>,
        #[serde(default)]
        cut: Option<f32>,
        #[serde(default)]
        length: Option<f32>,
        #[serde(default)]
        bend: Option<f32>,
        #[serde(default)]
        min_gain: Option<f32>,
    },
    /// Re-run the cut optimizer on every `auto` net.
    OptimizeCuts,
    /// Slide unlocked ports along their side so their first wire runs straight.
    StraightenPorts,
    /// Show a module's contents in place, inside a dashed frame (parts nearby move aside).
    ExpandModule {
        id: String,
    },
    /// Fold an expanded module back into a box (its contents are kept).
    CollapseModule {
        id: String,
    },
    /// Shrink-wrap an expanded module's frame around its contents.
    FitModule {
        id: String,
    },
    /// Auto-place a module's contents on their own (ports stay on their sides) and expand it.
    AutoplaceModule {
        id: String,
    },
    /// Set auto-placement penalties by name (`crossing`, `pmos_above`, `pair_gap`, ... see
    /// `PlaceWeights`); unknown names and negative values are ignored. `reset` restores the
    /// defaults first.
    SetPlaceWeights {
        #[serde(default)]
        weights: std::collections::BTreeMap<String, f32>,
        #[serde(default)]
        reset: bool,
    },
    /// Mark a port as `input` (pentagon), `output` (diamond) or `none` (circle).
    SetPortDir {
        id: String,
        dir: PortDir,
    },
    ToggleBusNet {
        net_id: String,
        #[serde(default)]
        width: Option<u32>,
    },
    SetCrossingStyle {
        style: CrossingStyle,
    },
    SetAlignSupplies {
        align: bool,
    },
    /// Draw input/output ports with their pentagon/diamond symbols (`false`: all plain circles).
    SetPortSymbols {
        enabled: bool,
    },
    AddProbe {
        kind: ProbeKind,
        #[serde(default)]
        label_tex: Option<String>,
    },
    RemoveProbe {
        id: String,
    },
    UpdateProbe {
        id: String,
        #[serde(default)]
        show_path_effect: Option<bool>,
        #[serde(default)]
        show_label: Option<bool>,
        #[serde(default)]
        label_tex: Option<String>,
        #[serde(default)]
        label_offset: Option<[f32; 2]>,
        #[serde(default)]
        reset_label_offset: bool,
    },
    AddComp {
        #[serde(default)]
        id: Option<String>,
        kind: ComponentKind,
        gx: i32,
        gy: i32,
        #[serde(default)]
        rot: u8,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        label_tex: Option<String>,
        #[serde(default)]
        port_side: PortSide,
        #[serde(default)]
        port_dir: PortDir,
        #[serde(default)]
        block_pins: Vec<BlockPin>,
        #[serde(default)]
        locked: bool,
    },
    RemoveComp {
        id: String,
    },
    RenameComp {
        id: String,
        new_id: String,
    },
    ConnectPins {
        from: PinRef,
        to: PinRef,
    },
    ConnectPinToNet {
        pin: PinRef,
        net_id: String,
    },
    DisconnectPin {
        pin: PinRef,
    },
    RenameNet {
        net_id: String,
        name: String,
    },
    SetCompParam {
        id: String,
        key: String,
        #[serde(default)]
        value: Option<String>,
    },
    #[serde(alias = "set_block_pins")]
    SetModulePins {
        id: String,
        pins: Vec<BlockPin>,
    },
    /// Lock/unlock a component so auto-placement keeps its position, rotation and flip.
    SetLocked {
        id: String,
        locked: bool,
    },
    Reroute,
}

impl MutationOp {
    /// Canonical list of all supported mutation op names (used by HTTP/MCP parity tests & schemas).
    pub const ALL_OP_NAMES: &'static [&'static str] = &[
        "move_comp",
        "rotate_comp",
        "flip_comp",
        "set_port_side",
        "set_label",
        "set_label_offset",
        "add_net_waypoint",
        "move_net_waypoint",
        "remove_net_waypoint",
        "clear_net_waypoints",
        "toggle_bus_net",
        "set_crossing_style",
        "set_align_supplies",
        "set_port_symbols",
        "add_probe",
        "remove_probe",
        "update_probe",
        "add_comp",
        "remove_comp",
        "rename_comp",
        "connect_pins",
        "connect_pin_to_net",
        "disconnect_pin",
        "rename_net",
        "set_comp_param",
        "set_module_pins",
        "set_locked",
        "set_net_label_only",
        "set_net_draw",
        "set_cut_weights",
        "set_place_weights",
        "straighten_ports",
        "expand_module",
        "collapse_module",
        "fit_module",
        "autoplace_module",
        "optimize_cuts",
        "set_label_side",
        "set_port_dir",
        "reroute",
    ];
}

fn push_single_probe(schem: &mut Schematic, kind: ProbeKind, label_tex: Option<String>) {
    if schem.probes.iter().any(|p| p.kind == kind) {
        return;
    }
    let (base_id, default_tex, default_show_label) = match &kind {
        ProbeKind::Voltage { net_id } => {
            let nname = schem
                .net(net_id)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| net_id.clone());
            (format!("v_{nname}"), format!("V_{{{nname}}}"), true)
        }
        ProbeKind::Current { comp_id, pin } => {
            let c_tex = schem
                .component(comp_id)
                .map(|c| c.label_tex.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| comp_id.clone());
            let id = if pin == "thru" {
                format!("i_{comp_id}").to_ascii_lowercase()
            } else {
                format!("i_{comp_id}_{pin}").to_ascii_lowercase()
            };
            (id, format!("I_{{{c_tex}}}"), true)
        }
        ProbeKind::ComponentState { comp_id, state_id } => {
            let default_show_label = schem
                .component(comp_id)
                .and_then(|c| {
                    available_component_states(c.kind)
                        .into_iter()
                        .find(|s| s.state_id == *state_id)
                })
                .is_some_and(|s| s.default_show_label);
            let default_tex = if default_show_label {
                let c_tex = schem
                    .component(comp_id)
                    .map(|c| c.label_tex.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| comp_id.clone());
                format!("V_{{{c_tex}}}")
            } else {
                String::new()
            };
            (
                format!("{state_id}_{comp_id}").to_ascii_lowercase(),
                default_tex,
                default_show_label,
            )
        }
    };
    let mut id = base_id.clone();
    let mut idx = 2usize;
    while schem.probes.iter().any(|p| p.id == id) {
        id = format!("{base_id}_{idx}");
        idx += 1;
    }
    schem.probes.push(Probe {
        id,
        kind,
        label_tex: label_tex.unwrap_or(default_tex),
        show_path_effect: true,
        show_label: default_show_label,
        label_offset: None,
    });
}

fn pin_is_source_on(schem: &Schematic, comp_id: &str, pin: &str) -> bool {
    schem
        .component(comp_id)
        .is_some_and(|c| pin_positive_current_flows_out_comp(c, pin))
}

/// Apply any [`MutationOp`] deterministically to `schem`, enforcing:
/// - Non-overlapping component placement via [`nearest_legal_pos`]
/// - Coupled source/sink current probing & unprobing
/// - Google-Maps-style wire waypoints
pub fn apply_mutation(schem: &mut Schematic, op: MutationOp) {
    apply_mutation_inner(schem, op);
    crate::hier::prune_orphan_pins(schem);
    crate::hier::sync(schem);
}

fn apply_mutation_inner(schem: &mut Schematic, op: MutationOp) {
    match op {
        MutationOp::ExpandModule { id } => {
            if crate::hier::expand(schem, &id) {
                crate::hier::align_modules(schem);
                // Parts moved aside: line their ports up again.
                let held: std::collections::BTreeSet<String> = schem
                    .components
                    .iter()
                    .filter(|c| !c.kind.is_port() || c.nest.parent.is_some())
                    .map(|c| c.id.clone())
                    .collect();
                crate::placer::straighten_ports(schem, &held);
            }
        }
        MutationOp::CollapseModule { id } => {
            crate::hier::collapse(schem, &id);
        }
        MutationOp::FitModule { id } => {
            crate::hier::fit_frame(schem, &id);
        }
        MutationOp::AutoplaceModule { id } => {
            crate::hier::autoplace_module(schem, &id);
        }
        MutationOp::MoveComp { id, gx, gy }
            if schem
                .component(&id)
                .is_some_and(crate::hier::is_boundary_port) =>
        {
            // Dragging a boundary port moves it to the nearest frame side, where it then stays.
            let m = schem
                .component(&id)
                .and_then(|c| c.nest.parent.clone())
                .unwrap_or_default();
            let Some(f) = schem.component(&m).and_then(|c| c.nest.frame) else {
                return;
            };
            let side = crate::hier::side_towards(f, gx as f32, gy as f32);
            if let Some(c) = schem.component_mut(&id) {
                c.gx = gx.clamp(f[0], f[2]);
                c.gy = gy.clamp(f[1], f[3]);
                c.port_side = side;
                c.locked = true;
            }
        }
        MutationOp::MoveComp { id, gx, gy }
            if schem
                .component(&id)
                .is_some_and(crate::hier::is_expanded_module) =>
        {
            // Moving a frame moves everything in it.
            let f = schem
                .component(&id)
                .and_then(|c| c.nest.frame)
                .unwrap_or_default();
            crate::hier::shift_subtree(schem, &id, gx - f[0], gy - f[1]);
        }
        MutationOp::RemoveComp { id }
            if schem.component(&id).is_some_and(|c| {
                c.kind == ComponentKind::Module || crate::hier::is_boundary_port(c)
            }) =>
        {
            let c = schem.component(&id).cloned().unwrap();
            if crate::hier::is_boundary_port(&c) {
                // Removing a boundary port removes that module pin.
                let m = c.nest.parent.unwrap_or_default();
                let pin = crate::hier::pin_of_port(&m, &id);
                if let Some(mc) = schem.component_mut(&m) {
                    mc.block_pins.retain(|b| b.name != pin);
                    mc.nest.pin_at.remove(&pin);
                }
            } else {
                for d in crate::hier::descendants(schem, &id) {
                    remove_comp(schem, &d);
                }
            }
            remove_comp(schem, &id);
        }
        MutationOp::MoveComp { id, gx, gy } => {
            let Some(comp_clone) = schem.component(&id).cloned() else {
                return;
            };
            let (w, h) = comp_clone.footprint();
            let (final_x, final_y) = if is_footprint_free(schem, gx, gy, w, h, Some(&id)) {
                (gx, gy)
            } else {
                nearest_legal_pos(schem, &comp_clone, gx, gy)
            };
            if let Some(c) = schem.component_mut(&id) {
                c.gx = final_x;
                c.gy = final_y;
            }
            let mut moved_supply_ids: Vec<String> = Vec::new();
            if schem.options.align_local_supplies && comp_clone.kind.is_supply() {
                let kind = comp_clone.kind;
                for c in &mut schem.components {
                    if c.kind == kind {
                        c.gy = final_y;
                        if c.id != id {
                            moved_supply_ids.push(c.id.clone());
                        }
                    }
                }
            }
            auto_connect_overlapping_pins(schem, &id);
            for sid in moved_supply_ids {
                auto_connect_overlapping_pins(schem, &sid);
            }
        }
        MutationOp::RotateComp { id } => {
            if let Some(c) = schem.component_mut(&id) {
                c.rot = (c.rot + 1) % 4;
            }
            auto_connect_overlapping_pins(schem, &id);
        }
        MutationOp::FlipComp { id } => {
            if let Some(c) = schem.component_mut(&id) {
                c.flip = !c.flip;
            }
            auto_connect_overlapping_pins(schem, &id);
        }
        MutationOp::SetPortSide { id, side } => {
            // Only this port moves; everything else stays where it is.
            crate::placer::move_port_to_side(schem, &id, side);
        }
        MutationOp::SetLabel { id, label_tex } => {
            if let Some(c) = schem.component_mut(&id) {
                c.label_tex = label_tex;
            }
        }
        MutationOp::SetLabelOffset { id, offset } => {
            if let Some(c) = schem.component_mut(&id) {
                c.label_offset = offset;
            }
        }
        MutationOp::AddNetWaypoint { net_id, gx, gy } => {
            let pt = GridPoint::new(gx, gy);
            if let Some(n) = schem.net_mut(&net_id) {
                n.pinned_route = None;
                if !n.waypoints.contains(&pt) {
                    n.waypoints.push(pt);
                }
            }
        }
        MutationOp::MoveNetWaypoint {
            net_id,
            index,
            gx,
            gy,
        } => {
            if let Some(n) = schem.net_mut(&net_id)
                && index < n.waypoints.len()
            {
                n.pinned_route = None;
                n.waypoints[index] = GridPoint::new(gx, gy);
            }
        }
        MutationOp::RemoveNetWaypoint { net_id, index } => {
            if let Some(n) = schem.net_mut(&net_id)
                && index < n.waypoints.len()
            {
                n.waypoints.remove(index);
            }
        }
        MutationOp::ClearNetWaypoints { net_id } => {
            if let Some(n) = schem.net_mut(&net_id) {
                n.waypoints.clear();
                n.pinned_route = None;
            }
        }
        MutationOp::SetLabelSide { id, side } => {
            if let Some(c) = schem.component(&id).cloned() {
                let cell = schem.options.cell_px;
                let plain = crate::texsvg::tex_to_plain(&c.label_tex);
                let (hw, hh) = crate::svg_emit::comp_label_half_size(&plain);
                let (w, h) = c.footprint();
                let (bw, bh) = if w > 0 && h > 0 {
                    (w as f32 * 0.5 * cell - 8.0, h as f32 * 0.5 * cell - 8.0)
                } else {
                    (6.0, 6.0)
                };
                let off = match side.as_str() {
                    "left" => Some([-(bw + hw + 4.0), 0.0]),
                    "right" => Some([bw + hw + 4.0, 0.0]),
                    "above" | "top" => Some([0.0, -(bh + hh + 4.0)]),
                    "below" | "bottom" => Some([0.0, bh + hh + 4.0]),
                    _ => None,
                };
                if let Some(cm) = schem.component_mut(&id) {
                    cm.label_offset = off;
                }
            }
        }
        MutationOp::SetPortDir { id, dir } => {
            if let Some(c) = schem.component_mut(&id) {
                c.port_dir = dir;
            }
        }
        MutationOp::SetNetLabelOnly { net_id, label_only } => {
            if let Some(n) = schem.net_mut(&net_id) {
                n.label_only = false;
                n.draw = if label_only {
                    NetDraw::Virtual
                } else {
                    NetDraw::Auto
                };
                n.cuts.clear();
            }
        }
        MutationOp::SetNetDraw { net_id, draw } => {
            if let Some(n) = schem.net_mut(&net_id) {
                n.label_only = false;
                n.draw = draw;
                n.cuts.clear();
            }
        }
        MutationOp::SetCutWeights {
            auto_cut,
            crossing,
            cut,
            length,
            bend,
            min_gain,
        } => {
            let w = &mut schem.options.cut_weights;
            if let Some(v) = auto_cut {
                w.auto_cut = v;
            }
            for (slot, v) in [
                (&mut w.crossing, crossing),
                (&mut w.cut, cut),
                (&mut w.length, length),
                (&mut w.bend, bend),
                (&mut w.min_gain, min_gain),
            ] {
                if let Some(v) = v.filter(|v| v.is_finite() && *v >= 0.0) {
                    *slot = v;
                }
            }
        }
        MutationOp::SetPlaceWeights { weights, reset } => {
            if reset {
                schem.options.place_weights = Default::default();
            }
            let mut v = serde_json::to_value(&schem.options.place_weights)
                .unwrap_or(serde_json::Value::Null);
            if let Some(obj) = v.as_object_mut() {
                for (k, w) in weights {
                    if obj.contains_key(&k) && w.is_finite() && w >= 0.0 {
                        obj.insert(k, serde_json::json!(w));
                    }
                }
            }
            if let Ok(w) = serde_json::from_value(v) {
                schem.options.place_weights = w;
            }
        }
        MutationOp::StraightenPorts => {
            crate::placer::straighten_ports(schem, &Default::default());
        }
        MutationOp::OptimizeCuts => {
            crate::routing::cuts::optimize_cuts(schem);
        }
        MutationOp::ToggleBusNet { net_id, width } => {
            if let Some(n) = schem.net_mut(&net_id) {
                if n.bus.is_some() && width.is_none() {
                    n.bus = None;
                } else {
                    let origin: Option<PinRef> = n.pins.first().cloned();
                    n.bus = Some(BusSpec { width, origin });
                }
            }
        }
        MutationOp::SetCrossingStyle { style } => {
            schem.options.crossing_style = style;
        }
        MutationOp::SetPortSymbols { enabled } => {
            schem.options.port_dir_symbols = enabled;
        }
        MutationOp::SetAlignSupplies { align } => {
            schem.options.align_local_supplies = align;
            if align {
                schem.apply_supply_alignment();
            }
        }
        MutationOp::AddProbe { kind, label_tex } => {
            match &kind {
                ProbeKind::Current { comp_id, pin } if pin != "thru" => {
                    let comp_id = comp_id.clone();
                    let pin = pin.clone();
                    push_single_probe(schem, kind, label_tex);
                    // Coupled source/sink rule:
                    // - probing a source pin also probes all sink pins on that net
                    // - probing a sink pin also probes all source pins on that net
                    if let Some(net) = schem.net_for_pin(&comp_id, &pin).cloned() {
                        let probed_is_source = pin_is_source_on(schem, &comp_id, &pin);
                        for pr in &net.pins {
                            if pr.comp == comp_id && pr.pin == pin {
                                continue;
                            }
                            let is_src = pin_is_source_on(schem, &pr.comp, &pr.pin);
                            if probed_is_source != is_src {
                                push_single_probe(
                                    schem,
                                    ProbeKind::Current {
                                        comp_id: pr.comp.clone(),
                                        pin: pr.pin.clone(),
                                    },
                                    None,
                                );
                            }
                        }
                    }
                }
                _ => {
                    push_single_probe(schem, kind, label_tex);
                }
            }
        }
        MutationOp::RemoveProbe { id } => {
            let removed = schem.probes.iter().find(|p| p.id == id).cloned();
            schem.probes.retain(|p| p.id != id);

            // Coupled source/sink unprobing rule:
            // removing a source or sink pin only removes that probe UNLESS it was the
            // last probed source or last probed sink on that wire, in which case all
            // remaining current probes on that wire are removed too.
            if let Some(Probe {
                kind: ProbeKind::Current { comp_id, pin },
                ..
            }) = removed
                && pin != "thru"
                && let Some(net) = schem.net_for_pin(&comp_id, &pin).cloned()
            {
                let mut rem_sources = 0usize;
                let mut rem_sinks = 0usize;
                for p in &schem.probes {
                    if let ProbeKind::Current {
                        comp_id: pc,
                        pin: pp,
                    } = &p.kind
                        && pp != "thru"
                        && net.pins.iter().any(|pr| &pr.comp == pc && &pr.pin == pp)
                    {
                        if pin_is_source_on(schem, pc, pp) {
                            rem_sources += 1;
                        } else {
                            rem_sinks += 1;
                        }
                    }
                }
                if rem_sources == 0 || rem_sinks == 0 {
                    schem.probes.retain(|p| match &p.kind {
                        ProbeKind::Current {
                            comp_id: pc,
                            pin: pp,
                        } if pp != "thru" => {
                            !net.pins.iter().any(|pr| &pr.comp == pc && &pr.pin == pp)
                        }
                        _ => true,
                    });
                }
            }
        }
        MutationOp::UpdateProbe {
            id,
            show_path_effect,
            show_label,
            label_tex,
            label_offset,
            reset_label_offset,
        } => {
            if let Some(p) = schem.probe_mut(&id) {
                if let Some(v) = show_path_effect {
                    p.show_path_effect = v;
                }
                if let Some(v) = show_label {
                    p.show_label = v;
                }
                if let Some(t) = label_tex {
                    p.label_tex = t;
                }
                if reset_label_offset {
                    p.label_offset = None;
                } else if let Some(off) = label_offset {
                    p.label_offset = Some(off);
                }
            }
        }
        MutationOp::AddComp {
            id,
            kind,
            gx,
            gy,
            rot,
            flip,
            label_tex,
            port_side,
            port_dir,
            block_pins,
            locked,
        } => {
            let cid = match id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                Some(explicit) if schem.component(&explicit).is_none() => explicit,
                _ => next_unique_comp_id(schem, kind),
            };
            let pins_for_block = if kind == ComponentKind::Module && block_pins.is_empty() {
                vec![
                    BlockPin {
                        name: "in".into(),
                        side: PortSide::Left,
                    },
                    BlockPin {
                        name: "out".into(),
                        side: PortSide::Right,
                    },
                ]
            } else {
                block_pins
            };
            let default_label = match kind {
                ComponentKind::Vdd => r"V_{\mathrm{DD}}".into(),
                ComponentKind::Gnd => String::new(),
                _ => cid.clone(),
            };
            let mut comp = Component {
                id: cid.clone(),
                kind,
                gx,
                gy,
                rot: rot % 4,
                flip,
                label_tex: label_tex.unwrap_or(default_label),
                label_offset: None,
                port_side,
                port_dir,
                params: BTreeMap::new(),
                block_pins: pins_for_block,
                locked,
                nest: Default::default(),
            };
            let (w, h) = comp.footprint();
            if !is_footprint_free(schem, comp.gx, comp.gy, w, h, None) {
                let (nx, ny) = nearest_legal_pos(schem, &comp, comp.gx, comp.gy);
                comp.gx = nx;
                comp.gy = ny;
            }
            schem.components.push(comp);
            auto_connect_overlapping_pins(schem, &cid);
        }
        MutationOp::RemoveComp { id } => remove_comp(schem, &id),
        MutationOp::RenameComp { id, new_id } => {
            let new_id = new_id.trim().to_string();
            if new_id.is_empty() || new_id == id || schem.component(&new_id).is_some() {
                return;
            }
            if let Some(c) = schem.component_mut(&id) {
                c.id = new_id.clone();
            } else {
                return;
            }
            for net in &mut schem.nets {
                for pr in &mut net.pins {
                    if pr.comp == id {
                        pr.comp = new_id.clone();
                    }
                }
                if let Some(bus) = &mut net.bus
                    && let Some(orig) = &mut bus.origin
                    && orig.comp == id
                {
                    orig.comp = new_id.clone();
                }
            }
            for probe in &mut schem.probes {
                match &mut probe.kind {
                    ProbeKind::Current { comp_id, .. }
                    | ProbeKind::ComponentState { comp_id, .. }
                        if *comp_id == id =>
                    {
                        *comp_id = new_id.clone();
                    }
                    _ => {}
                }
            }
            if schem
                .component(&new_id)
                .is_some_and(|c| c.kind == ComponentKind::Module)
            {
                crate::hier::rename_module(schem, &id, &new_id);
            }
        }
        MutationOp::ConnectPins { from, to } => {
            connect_pins_pair(schem, from, to);
        }
        MutationOp::ConnectPinToNet { pin, net_id } => {
            let cur_net = schem.net_for_pin(&pin.comp, &pin.pin).map(|n| n.id.clone());
            if cur_net.as_deref() == Some(net_id.as_str()) {
                return;
            }
            if let Some(old_id) = cur_net {
                if schem.net(&net_id).is_some() {
                    merge_nets(schem, &net_id, &old_id);
                }
            } else if let Some(n) = schem.net_mut(&net_id)
                && !n.pins.contains(&pin)
            {
                n.pins.push(pin);
            }
        }
        MutationOp::DisconnectPin { pin } => {
            for net in &mut schem.nets {
                net.pins.retain(|pr| pr != &pin);
            }
            let valid_nets = prune_small_nets(schem);
            schem.probes.retain(|p| match &p.kind {
                ProbeKind::Voltage { net_id } => valid_nets.contains(net_id),
                ProbeKind::Current { comp_id, pin: pp } => {
                    !(comp_id == &pin.comp && pp == &pin.pin)
                }
                ProbeKind::ComponentState { .. } => true,
            });
        }
        MutationOp::RenameNet { net_id, name } => {
            let trimmed = name.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            if let Some(n) = schem.net_mut(&net_id) {
                n.name = trimmed.clone();
                n.label_tex = Some(trimmed);
            }
        }
        MutationOp::SetCompParam { id, key, value } => {
            let k = key.trim().to_string();
            if k.is_empty() {
                return;
            }
            if let Some(c) = schem.component_mut(&id) {
                match value
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                {
                    Some(v) => {
                        c.params.insert(k, v);
                    }
                    None => {
                        c.params.remove(&k);
                    }
                }
            }
        }
        MutationOp::SetModulePins { id, pins } => {
            let mut clean_pins = Vec::new();
            for mut bp in pins {
                let n = bp.name.trim().to_string();
                if n.is_empty() || clean_pins.iter().any(|x: &BlockPin| x.name == n) {
                    continue;
                }
                bp.name = n;
                clean_pins.push(bp);
            }
            if let Some(c) = schem.component_mut(&id)
                && c.kind == ComponentKind::Module
            {
                c.block_pins = clean_pins.clone();
            } else {
                return;
            }
            for net in &mut schem.nets {
                net.pins
                    .retain(|pr| pr.comp != id || clean_pins.iter().any(|bp| bp.name == pr.pin));
            }
            let valid_nets = prune_small_nets(schem);
            schem.probes.retain(|p| match &p.kind {
                ProbeKind::Voltage { net_id } => valid_nets.contains(net_id),
                ProbeKind::Current { comp_id, pin } if comp_id == &id && pin != "thru" => {
                    clean_pins.iter().any(|bp| &bp.name == pin)
                }
                _ => true,
            });
            auto_connect_overlapping_pins(schem, &id);
        }
        MutationOp::SetLocked { id, locked } => {
            if let Some(c) = schem.component_mut(&id) {
                c.locked = locked;
            }
        }
        MutationOp::Reroute => {}
    }
}

fn connect_pins_pair(schem: &mut Schematic, from: PinRef, to: PinRef) {
    if from == to {
        return;
    }
    let net_from = schem
        .net_for_pin(&from.comp, &from.pin)
        .map(|n| n.id.clone());
    let net_to = schem.net_for_pin(&to.comp, &to.pin).map(|n| n.id.clone());
    match (net_from, net_to) {
        (Some(a), Some(b)) if a == b => {}
        (Some(keep_id), Some(drop_id)) => {
            merge_nets(schem, &keep_id, &drop_id);
        }
        (Some(nid), None) => {
            if let Some(n) = schem.net_mut(&nid)
                && !n.pins.contains(&to)
            {
                n.pins.push(to);
            }
        }
        (None, Some(nid)) => {
            if let Some(n) = schem.net_mut(&nid)
                && !n.pins.contains(&from)
            {
                n.pins.push(from);
            }
        }
        (None, None) => {
            let (id, name) = next_unique_net_id_and_name(schem);
            schem.nets.push(Net {
                id,
                name: name.clone(),
                label_tex: Some(name),
                pins: vec![from, to],
                bus: None,
                waypoints: Vec::new(),
                pinned_route: None,
                label_only: false,
                draw: Default::default(),
                cuts: Vec::new(),
            });
        }
    }
}

fn remove_comp(schem: &mut Schematic, id: &str) {
    schem.components.retain(|c| c.id != id);
    for net in &mut schem.nets {
        net.pins.retain(|pr| pr.comp != id);
    }
    let valid_nets = prune_small_nets(schem);
    schem.probes.retain(|p| match &p.kind {
        ProbeKind::Voltage { net_id } => valid_nets.contains(net_id),
        ProbeKind::Current { comp_id, .. } | ProbeKind::ComponentState { comp_id, .. } => {
            comp_id != id
        }
    });
}

fn auto_connect_overlapping_pins(schem: &mut Schematic, comp_id: &str) {
    let Some(comp) = schem.component(comp_id).cloned() else {
        return;
    };
    let my_pins = all_component_pins(&comp);
    let mut pairs = Vec::new();
    for other in &schem.components {
        if other.id == comp_id {
            continue;
        }
        for (other_pin, other_pos) in all_component_pins(other) {
            for (my_pin, my_pos) in &my_pins {
                if *my_pos == other_pos {
                    pairs.push((
                        PinRef::new(comp_id, my_pin.clone()),
                        PinRef::new(&other.id, other_pin.clone()),
                    ));
                }
            }
        }
    }
    for (a, b) in pairs {
        if crate::hier::is_boundary_pair(schem, &a, &b) {
            continue;
        }
        connect_pins_pair(schem, a, b);
    }
}

fn next_unique_comp_id(schem: &Schematic, kind: ComponentKind) -> String {
    let prefix = match kind {
        ComponentKind::Nmos | ComponentKind::Nmos4 => "Mn",
        ComponentKind::Pmos | ComponentKind::Pmos4 => "Mp",
        ComponentKind::Npn | ComponentKind::Pnp => "Q",
        ComponentKind::Resistor => "R",
        ComponentKind::Capacitor => "C",
        ComponentKind::Inductor => "L",
        ComponentKind::Diode
        | ComponentKind::Zener
        | ComponentKind::Schottky
        | ComponentKind::Led => "D",
        ComponentKind::VSource
        | ComponentKind::SinVSource
        | ComponentKind::PulseVSource
        | ComponentKind::Battery
        | ComponentKind::DepVSource => "V",
        ComponentKind::ISource | ComponentKind::DepISource => "I",
        ComponentKind::Switch | ComponentKind::TransmissionGate => "S",
        ComponentKind::Module => "B",
        ComponentKind::Vdd => "vdd",
        ComponentKind::Gnd => "gnd",
        ComponentKind::Port => "port",
        _ => "U",
    };
    let mut idx = 1usize;
    loop {
        let cand = format!("{prefix}{idx}");
        if schem.component(&cand).is_none() {
            return cand;
        }
        idx += 1;
    }
}

fn next_unique_net_id_and_name(schem: &Schematic) -> (String, String) {
    let mut idx = 1usize;
    loop {
        let name = format!("net{idx}");
        let id = format!("n_{name}");
        if schem.net(&id).is_none() && !schem.nets.iter().any(|n| n.name == name) {
            return (id, name);
        }
        idx += 1;
    }
}

fn prune_small_nets(schem: &mut Schematic) -> std::collections::BTreeSet<String> {
    schem.nets.retain(|n| n.pins.len() >= 2);
    schem.nets.iter().map(|n| n.id.clone()).collect()
}

fn merge_nets(schem: &mut Schematic, keep_id: &str, drop_id: &str) {
    if keep_id == drop_id {
        return;
    }
    let Some(drop_pos) = schem.nets.iter().position(|n| n.id == drop_id) else {
        return;
    };
    let dropped = schem.nets.remove(drop_pos);
    if let Some(keep) = schem.net_mut(keep_id) {
        for p in dropped.pins {
            if !keep.pins.contains(&p) {
                keep.pins.push(p);
            }
        }
        for wp in dropped.waypoints {
            if !keep.waypoints.contains(&wp) {
                keep.waypoints.push(wp);
            }
        }
    }
    for probe in &mut schem.probes {
        if let ProbeKind::Voltage { net_id } = &mut probe.kind
            && net_id == drop_id
        {
            *net_id = keep_id.to_string();
        }
    }
}

/// Server/session Undo & Redo history stack shared by HTTP API and MCP.
#[derive(Clone, Debug, Default)]
pub struct SessionHistory {
    pub current: Option<Schematic>,
    pub undo_stack: Vec<Schematic>,
    pub redo_stack: Vec<Schematic>,
    pub max_depth: usize,
}

impl SessionHistory {
    pub fn new(max_depth: usize) -> Self {
        Self {
            current: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_depth: max_depth.max(10),
        }
    }

    pub fn set_initial(&mut self, schem: Schematic) {
        self.current = Some(schem);
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn record_before_change(&mut self, before: Schematic, after: Schematic) {
        self.undo_stack.push(before);
        if self.undo_stack.len() > self.max_depth {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.current = Some(after);
    }

    pub fn undo(&mut self) -> Option<Schematic> {
        let prev = self.undo_stack.pop()?;
        if let Some(cur) = self.current.take() {
            self.redo_stack.push(cur);
        }
        self.current = Some(prev.clone());
        Some(prev)
    }

    pub fn redo(&mut self) -> Option<Schematic> {
        let next = self.redo_stack.pop()?;
        if let Some(cur) = self.current.take() {
            self.undo_stack.push(cur);
        }
        self.current = Some(next.clone());
        Some(next)
    }

    pub fn status_json(&self) -> JsonValue {
        serde_json::json!({
            "can_undo": !self.undo_stack.is_empty(),
            "can_redo": !self.redo_stack.is_empty(),
            "undo_depth": self.undo_stack.len(),
            "redo_depth": self.redo_stack.len(),
        })
    }
}

/// Complete rendered payload shared across HTTP endpoints and MCP tool results.
pub fn build_render_payload(
    schem: &Schematic,
    show_grid: bool,
    editor_mode: bool,
    history: Option<&SessionHistory>,
) -> JsonValue {
    let routed = route_schematic(schem);
    build_render_payload_from_routed(schem, &routed, show_grid, editor_mode, history)
}

/// Complete rendered payload from an already-computed [`RoutedSchematic`].
pub fn build_render_payload_from_routed(
    schem: &Schematic,
    routed: &crate::router::RoutedSchematic,
    show_grid: bool,
    editor_mode: bool,
    history: Option<&SessionHistory>,
) -> JsonValue {
    let svg = render_svg_with_mode(schem, routed, show_grid, editor_mode);
    let keyframes = generate_keyframes_json(schem, routed);
    let mut component_states = BTreeMap::new();
    let mut component_probes = BTreeMap::new();
    let mut component_pins = BTreeMap::new();
    for c in &schem.components {
        component_states.insert(c.id.clone(), available_component_states(c.kind));
        component_probes.insert(c.id.clone(), available_component_probes(schem, c));
        let pins: Vec<String> = all_component_pins(c)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        component_pins.insert(c.id.clone(), pins);
    }
    let mut out = serde_json::json!({
        "schematic": schem,
        "routed": routed,
        "svg": svg,
        "keyframes": keyframes,
        "component_states": component_states,
        "component_probes": component_probes,
        "component_pins": component_pins,
    });
    if let (Some(h), Some(obj)) = (history, out.as_object_mut()) {
        obj.insert("history".into(), h.status_json());
    }
    out
}

/// Return full metadata for all supported symbols, pins, and built-in states.
pub fn list_symbols_json() -> JsonValue {
    let items: Vec<JsonValue> = ComponentKind::ALL
        .iter()
        .map(|&kind| {
            let kind_str = serde_json::to_value(kind)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_else(|| format!("{kind:?}").to_ascii_lowercase());
            let pins: Vec<&str> = if kind == ComponentKind::Module {
                vec!["in", "out"]
            } else {
                local_pin_offsets(kind)
                    .into_iter()
                    .map(|(p, _)| p)
                    .collect()
            };
            let states = available_component_states(kind);
            if kind == ComponentKind::Module {
                return serde_json::json!({
                    "kind": kind_str,
                    "footprint": "grows with pin count",
                    "pins": "user-defined: `pins: {left: [...], right: [...], top: [...], bottom: [...]}` (default left [in], right [out])",
                    "states": states,
                });
            }
            serde_json::json!({
                "kind": kind_str,
                "footprint": kind.footprint(),
                "pins": pins,
                "states": states,
            })
        })
        .collect();
    serde_json::json!({
        "symbols": items,
        "mutation_ops": MutationOp::ALL_OP_NAMES,
    })
}

// ---------------------------------------------------------------------------
// Compact Topology-First Circuit Spec (LLM / MCP / API Friendly)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactCompSpec {
    pub id: String,
    pub kind: ComponentKind,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub gx: Option<i32>,
    #[serde(default)]
    pub gy: Option<i32>,
    #[serde(default)]
    pub rot: u8,
    #[serde(default)]
    pub flip: bool,
    #[serde(default)]
    pub port_side: PortSide,
    /// Ports: `input`/`in`, `output`/`out` or `none` (default).
    #[serde(default)]
    pub dir: PortDir,
    /// Pin names per side for `module` components.
    #[serde(default)]
    pub pins: Option<ModulePinsSpec>,
    /// Keep this component fixed during every later auto-placement.
    #[serde(default)]
    pub locked: bool,
    /// `module` only: the circuit inside. Its ports become the module pins (port id = pin name,
    /// `port_side`/`dir` give side and direction); outer nets use `Module.pin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<Box<CompactCircuitSpec>>,
    /// `module` only: show the contents in place (dashed frame) instead of a box.
    #[serde(default)]
    pub expanded: bool,
}

/// Named pins on each side of a `module` box, listed top-to-bottom (left/right)
/// or left-to-right (top/bottom).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ModulePinsSpec {
    #[serde(default)]
    pub left: Vec<String>,
    #[serde(default)]
    pub right: Vec<String>,
    #[serde(default)]
    pub top: Vec<String>,
    #[serde(default)]
    pub bottom: Vec<String>,
}

impl ModulePinsSpec {
    pub fn to_block_pins(&self) -> Vec<BlockPin> {
        let mut out = Vec::new();
        for (names, side) in [
            (&self.left, PortSide::Left),
            (&self.right, PortSide::Right),
            (&self.top, PortSide::Top),
            (&self.bottom, PortSide::Bottom),
        ] {
            for n in names {
                out.push(BlockPin {
                    name: n.clone(),
                    side,
                });
            }
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactNetSpec {
    pub name: String,
    /// Pin strings in `"CompId.pin"` format (e.g. `["Vin.p", "Mp.g", "Mn.g"]`).
    pub pins: Vec<String>,
    #[serde(default)]
    pub bus: Option<u32>,
    /// Display label (TeX); defaults to the name.
    #[serde(default)]
    pub label: Option<String>,
    /// Same as `draw: virtual`.
    #[serde(default)]
    pub label_only: bool,
    /// `auto` (default; the optimizer may cut it), `drawn` or `virtual` (labels only).
    #[serde(default)]
    pub draw: NetDraw,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactProbeSpec {
    /// `"voltage"` (target = net name), `"current"` (target = `"Comp.pin"` or `"ISrc"`), or state id (`"switch"`, `"voltage"`, `"logic"` with target = `"Comp"`).
    pub kind: String,
    pub target: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactCircuitSpec {
    #[serde(default = "default_circuit_name")]
    pub name: String,
    #[serde(default = "default_circuit_slug")]
    pub slug: String,
    pub components: Vec<CompactCompSpec>,
    pub nets: Vec<CompactNetSpec>,
    #[serde(default)]
    pub probes: Vec<CompactProbeSpec>,
    #[serde(default)]
    pub hops: bool,
    /// Split VDD/GND symbols shared by several pins into one local symbol per pin
    /// (only for supplies without an explicit position). Default `true`.
    #[serde(default = "default_true")]
    pub local_supplies: bool,
    /// Draw input/output ports as pentagon/diamond (default `true`).
    #[serde(default = "default_true")]
    pub port_symbols: bool,
}

fn default_true() -> bool {
    true
}

fn default_circuit_name() -> String {
    "Circuit".into()
}
fn default_circuit_slug() -> String {
    "circuit".into()
}

/// Build and auto-place a [`Schematic`] from a compact topology-first [`CompactCircuitSpec`].
/// Components given an explicit `gx`/`gy` stay where they are; all others are auto-placed around them.
pub fn build_schematic_from_spec(spec: &CompactCircuitSpec) -> Result<Schematic, String> {
    let mut unplaced: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for c in &spec.components {
        if !seen.insert(c.id.as_str()) {
            return Err(format!("Duplicate component id `{}`", c.id));
        }
        if c.kind != ComponentKind::Module && (c.contents.is_some() || c.expanded) {
            return Err(format!(
                "Component `{}`: `contents`/`expanded` are only valid for kind `module`",
                c.id
            ));
        }
        if c.kind != ComponentKind::Module && c.pins.is_some() {
            return Err(format!(
                "Component `{}`: `pins` is only valid for kind `module`",
                c.id
            ));
        }
    }
    let components: Vec<Component> = spec
        .components
        .iter()
        .map(|c| {
            if c.gx.is_none() || c.gy.is_none() {
                unplaced.insert(c.id.clone());
            }
            let block_pins = match (&c.pins, c.kind) {
                (Some(p), _) => p.to_block_pins(),
                (None, ComponentKind::Module) => ModulePinsSpec {
                    left: vec!["in".into()],
                    right: vec!["out".into()],
                    ..Default::default()
                }
                .to_block_pins(),
                _ => Vec::new(),
            };
            Component {
                id: c.id.clone(),
                kind: c.kind,
                gx: c.gx.unwrap_or(0),
                gy: c.gy.unwrap_or(0),
                rot: c.rot % 4,
                flip: c.flip,
                label_tex: c.label.clone().unwrap_or_else(|| {
                    if c.kind.is_supply() {
                        if c.kind == ComponentKind::Vdd {
                            r"V_{\mathrm{DD}}".into()
                        } else {
                            String::new()
                        }
                    } else {
                        c.id.clone()
                    }
                }),
                label_offset: None,
                port_side: c.port_side,
                port_dir: c.dir,
                params: BTreeMap::new(),
                block_pins,
                locked: c.locked,
                nest: Default::default(),
            }
        })
        .collect();

    let mut components = components;
    for cs in &spec.components {
        let Some(contents) = &cs.contents else {
            continue;
        };
        let sub =
            build_schematic_from_spec(contents).map_err(|e| format!("Module `{}`: {e}", cs.id))?;
        let (pins, sub) = module_contents(&cs.id, sub);
        if let Some(c) = components.iter_mut().find(|c| c.id == cs.id) {
            c.block_pins = pins;
            c.nest.sub = Some(Box::new(sub));
        }
    }

    let mut nets = Vec::with_capacity(spec.nets.len());
    for n in &spec.nets {
        let mut pins = Vec::new();
        for pstr in &n.pins {
            let (cid, pin) = pstr
                .split_once('.')
                .or_else(|| pstr.split_once(':'))
                .ok_or_else(|| format!("Invalid pin `{pstr}` (expected `Comp.pin`)"))?;
            pins.push(PinRef::new(cid.trim(), pin.trim()));
        }
        let bus = n.bus.map(|w| BusSpec {
            width: if w > 0 { Some(w) } else { None },
            origin: pins.first().cloned(),
        });
        nets.push(Net {
            id: format!("n_{}", n.name),
            name: n.name.clone(),
            label_tex: Some(n.label.clone().unwrap_or_else(|| n.name.clone())),
            pins,
            bus,
            waypoints: Vec::new(),
            pinned_route: None,
            label_only: false,
            draw: if n.label_only {
                NetDraw::Virtual
            } else {
                n.draw
            },
            cuts: Vec::new(),
        });
    }

    let mut schem = Schematic {
        name: spec.name.clone(),
        slug: spec.slug.clone(),
        components,
        nets,
        probes: Vec::new(),
        options: RenderOptions {
            crossing_style: if spec.hops {
                CrossingStyle::Hop
            } else {
                CrossingStyle::Straight
            },
            port_dir_symbols: spec.port_symbols,
            ..RenderOptions::default()
        },
    };

    // Validate pin references before placement so typos fail loudly.
    for n in &schem.nets {
        for pr in &n.pins {
            let Some(c) = schem.component(&pr.comp) else {
                return Err(format!("Net `{}`: unknown component `{}`", n.name, pr.comp));
            };
            let valid: Vec<String> = crate::symbols::all_component_pins(c)
                .into_iter()
                .map(|(p, _)| p)
                .collect();
            if !valid.iter().any(|p| p == &pr.pin) {
                return Err(format!(
                    "Net `{}`: `{}` has no pin `{}` (pins: {})",
                    n.name,
                    pr.comp,
                    pr.pin,
                    valid.join(", ")
                ));
            }
        }
    }

    if !unplaced.is_empty() {
        if spec.local_supplies {
            let before = schem.components.len();
            localize_supplies(&mut schem, &unplaced);
            if schem.components.len() != before {
                // Local rails sit right above/below their pin; a shared row would add long drops.
                schem.options.align_local_supplies = false;
            }
        }
        let held: std::collections::BTreeSet<String> = schem
            .components
            .iter()
            .filter(|c| spec.components.iter().any(|s| s.id == c.id) && !unplaced.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        auto_place_holding(&mut schem, &held);
    }

    let mut expanded_any = false;
    for cs in spec.components.iter().filter(|c| c.expanded) {
        expanded_any |= crate::hier::expand(&mut schem, &cs.id);
    }
    if expanded_any {
        crate::hier::align_modules(&mut schem);
        // Frames moved things around: line the outer ports up again.
        let held: std::collections::BTreeSet<String> = schem
            .components
            .iter()
            .filter(|c| c.nest.parent.is_some() || !unplaced.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        crate::placer::straighten_ports(&mut schem, &held);
        crate::hier::sync(&mut schem);
    }

    for pr in &spec.probes {
        let kind_l = pr.kind.to_ascii_lowercase();
        let pk = match kind_l.as_str() {
            "voltage" | "v" => {
                let net_id = schem
                    .nets
                    .iter()
                    .find(|n| n.name == pr.target || n.id == pr.target)
                    .map(|n| n.id.clone())
                    .unwrap_or_else(|| format!("n_{}", pr.target));
                ProbeKind::Voltage { net_id }
            }
            "current" | "i" => {
                if let Some((cid, pin)) = pr
                    .target
                    .split_once('.')
                    .or_else(|| pr.target.split_once(':'))
                {
                    ProbeKind::Current {
                        comp_id: cid.trim().into(),
                        pin: pin.trim().into(),
                    }
                } else {
                    ProbeKind::Current {
                        comp_id: pr.target.clone(),
                        pin: "thru".into(),
                    }
                }
            }
            state_id => ProbeKind::ComponentState {
                comp_id: pr.target.clone(),
                state_id: state_id.to_string(),
            },
        };
        apply_mutation(
            &mut schem,
            MutationOp::AddProbe {
                kind: pk,
                label_tex: pr.label.clone(),
            },
        );
    }

    Ok(schem)
}

/// Turn a built circuit into the stored contents of module `m`: ids get the `m/` prefix, its
/// ports become the module pins (named by their original ids), and coordinates start at the frame
/// margin.
fn module_contents(m: &str, sub: Schematic) -> (Vec<BlockPin>, crate::ir::SubCircuit) {
    let pid = |id: &str| crate::hier::port_id(m, id);
    let mut pins = Vec::new();
    let mut comps = sub.components;
    for c in comps.iter_mut() {
        if c.kind == ComponentKind::Port && c.nest.parent.is_none() {
            let side = match (c.port_side, c.port_dir) {
                (PortSide::Free, PortDir::Output) => PortSide::Right,
                (PortSide::Free, _) => PortSide::Left,
                (s, _) => s,
            };
            c.port_side = side;
            pins.push(BlockPin {
                name: c.id.clone(),
                side,
            });
        }
        c.id = pid(&c.id);
        if let Some(p) = c.nest.parent.as_mut() {
            *p = pid(p);
        }
    }
    let mut nets = sub.nets;
    for n in nets.iter_mut() {
        n.id = pid(&n.id);
        for p in n.pins.iter_mut() {
            p.comp = pid(&p.comp);
        }
    }
    let m0 = crate::hier::FRAME_MARGIN;
    let (mut x0, mut y0) = (i32::MAX, i32::MAX);
    for c in comps.iter().filter(|c| c.kind != ComponentKind::Port) {
        x0 = x0.min(c.gx);
        y0 = y0.min(c.gy);
    }
    if x0 == i32::MAX {
        (x0, y0) = (0, 0);
    }
    for c in comps.iter_mut() {
        c.gx += m0 + 1 - x0;
        c.gy += m0 - y0;
    }
    (
        pins,
        crate::ir::SubCircuit {
            components: comps,
            nets,
            size: [0, 0],
        },
    )
}

/// Render a self-contained, CSP-safe interactive HTML widget (zero external CDNs, theme-aware,
/// pure-JS `keyframes.json` evaluator + signed current dash animation + Safari-safe HTML labels)
/// suitable for Antigravity `<agent-embed>`, Claude Artifacts, and MCP App inline iframes.
pub fn render_inline_widget_html(schem: &Schematic, values: &BTreeMap<String, f32>) -> String {
    let routed = route_schematic(schem);
    let svg = render_svg_with_mode(schem, &routed, false, false);
    let keyframes = generate_keyframes_json(schem, &routed);
    let kf_json = serde_json::to_string(&keyframes).unwrap_or_else(|_| "{}".into());
    let values_json = serde_json::to_string(values).unwrap_or_else(|_| "{}".into());
    let title = schem
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title}</title>
<style>
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 8px 0; background: transparent; color: var(--foreground, #0f172a); font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; font-size: 13px; }}
  .bar {{ display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 0 4px 8px; border-bottom: 1px solid var(--card-border, #e2e8f0); }}
  .bar button {{ padding: 4px 9px; border-radius: 6px; border: 1px solid var(--border, #cbd5e1); background: var(--card, #fff); color: inherit; font: inherit; font-size: 12px; cursor: pointer; }}
  .bar button.active {{ background: var(--primary, #2563eb); border-color: var(--primary, #2563eb); color: var(--primary-foreground, #fff); }}
  .stage {{ display: flex; justify-content: center; padding: 10px 4px 4px; overflow-x: auto; }}
  .wrap {{ display: block; width: 100%; background: #ffffff; border-radius: 8px; padding: 8px; border: 1px solid var(--card-border, #e2e8f0); }}
  .svg-box {{ position: relative; width: 100%; line-height: 0; }}
  .svg-box > svg {{ display: block; width: 100%; height: auto; }}
  .overlay {{ position: absolute; inset: 0; pointer-events: none; overflow: visible; }}
  .lbl {{ position: absolute; transform: translate(-50%, -50%); display: inline-flex; align-items: center; gap: calc(4px * var(--lbl-scale, 1)); white-space: nowrap; font-size: calc(13px * var(--lbl-scale, 1)); color: #0f172a; line-height: 1.2; font-family: Georgia, "Times New Roman", serif; font-style: italic; }}
  .lbl .val {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-style: normal; font-size: calc(11px * var(--lbl-scale, 1)); color: #334155; }}
</style>
</head>
<body>
  <div class="bar" id="bar"></div>
  <div class="stage"><div class="wrap" id="wrap"><div class="svg-box" id="svgBox">{svg}<div class="overlay" id="overlay"></div></div></div></div>
<script>
const KF = {kf_json};
const INITIAL = {values_json};
const svg = document.querySelector('#wrap svg');
const overlay = document.getElementById('overlay');
const mirrors = new Map();

function texHtml(t) {{
  return String(t || '').replace(/\\mathrm\{{([^}}]*)\}}/g, '<span style="font-style:normal">$1</span>')
    .replace(/_\{{\s*([^}}]*)\s*\}}/g, '<sub>$1</sub>').replace(/_([A-Za-z0-9]+)/g, '<sub>$1</sub>')
    .replace(/\^\{{\s*([^}}]*)\s*\}}/g, '<sup>$1</sup>').replace(/\^([A-Za-z0-9+-]+)/g, '<sup>$1</sup>');
}}
(function mountLabels() {{
  const vb = (svg.getAttribute('viewBox') || '0 0 1 1').trim().split(/\s+/).map(Number);
  const vbW = vb[2] || 480;
  const vbH = vb[3] || 360;
  const wrap = document.getElementById('wrap');
  if (wrap) {{
    wrap.style.maxWidth = `${{Math.round(Math.min(vbW, 720 * (vbW / vbH)) + 16)}}px`;
  }}
  svg.querySelectorAll('#labels-layer [data-tex]').forEach((a) => {{
    const lx = parseFloat(a.getAttribute('data-label-x') || '0');
    const ly = parseFloat(a.getAttribute('data-label-y') || '0');
    const d = document.createElement('div');
    d.className = 'lbl';
    d.style.left = `${{((lx - vb[0]) / vb[2]) * 100}}%`;
    d.style.top = `${{((ly - vb[1]) / vb[3]) * 100}}%`;
    const sp = document.createElement('span');
    sp.innerHTML = a.getAttribute('data-html') ?? texHtml(a.getAttribute('data-tex'));
    d.appendChild(sp);
    const r = a.querySelector('[id$="-val"]');
    if (r) {{
      const vs = document.createElement('span');
      vs.className = 'val';
      vs.textContent = r.textContent || '';
      d.appendChild(vs);
      mirrors.set(r.id, vs);
    }}
    overlay.appendChild(d);
  }});
  svg.classList.add('has-html-labels');
  // Labels live in an HTML overlay: scale them with the drawing (rendered px per viewBox unit)
  // so they keep the same proportions as in the SVG/PNG at any size.
  const fitLabels = () => {{
    const w = svg.getBoundingClientRect().width;
    if (w > 0) overlay.style.setProperty('--lbl-scale', String(w / vbW));
  }};
  fitLabels();
  if (window.ResizeObserver) new ResizeObserver(fitLabels).observe(svg);
}})();

function lerpVal(a, b, t) {{
  if (typeof a === 'number' && typeof b === 'number') return a + (b - a) * t;
  if (Array.isArray(a) && Array.isArray(b)) return a.map((x, i) => x + (b[i] - x) * t);
  if (a && b && typeof a === 'object') {{
    const out = {{}};
    for (const k of Object.keys(a)) out[k] = a[k] + (b[k] - a[k]) * t;
    return out;
  }}
  return b;
}}
function evalKey(stops, c) {{
  if (!stops || !stops.length) return {{}};
  if (c <= stops[0].coord) return stops[0].values;
  if (c >= stops[stops.length - 1].coord) return stops[stops.length - 1].values;
  for (let i = 0; i < stops.length - 1; i++) {{
    const s0 = stops[i], s1 = stops[i + 1];
    if (c >= s0.coord && c <= s1.coord) {{
      const t = (c - s0.coord) / Math.max(1e-6, s1.coord - s0.coord);
      const out = {{}};
      for (const k of Object.keys(s0.values)) out[k] = lerpVal(s0.values[k], s1.values[k], t);
      return out;
    }}
  }}
  return stops[0].values;
}}
const stateVals = {{}};
function applyState() {{
  const merged = Object.assign({{}}, KF.base || {{}});
  for (const [k, stops] of Object.entries(KF.keys || {{}})) {{
    if (k in stateVals) Object.assign(merged, evalKey(stops, stateVals[k]));
  }}
  for (const [attrKey, val] of Object.entries(merged)) {{
    const dot = attrKey.lastIndexOf('.');
    const id = attrKey.slice(0, dot), attr = attrKey.slice(dot + 1);
    const el = svg.querySelector('#' + CSS.escape(id));
    if (!el) continue;
    if (attr === 'text') {{
      const s = typeof val === 'number' ? val.toFixed(2) : String(val);
      el.textContent = s;
      if (mirrors.has(id)) mirrors.get(id).textContent = s;
    }} else if (attr === 'transform' && val && typeof val === 'object') {{
      el.setAttribute('transform', `rotate(${{val.rot.toFixed(2)}},${{val.px.toFixed(2)}},${{val.py.toFixed(2)}})`);
    }} else if ((attr === 'stroke' || attr === 'fill') && Array.isArray(val)) {{
      el.setAttribute(attr, `rgba(${{Math.round(val[0]*255)}},${{Math.round(val[1]*255)}},${{Math.round(val[2]*255)}},${{(val[3]??1).toFixed(3)}})`);
    }} else {{
      el.setAttribute(attr, String(val));
    }}
  }}
}}
const bar = document.getElementById('bar');
{{
  const keys = Object.keys(KF.keys || {{}}).filter((k) => !k.endsWith(':phase'));
  if (!keys.length) bar.style.display = 'none';
  keys.forEach((k) => {{
    const stops = KF.keys[k];
    const lo = stops[0].coord, hi = stops[stops.length - 1].coord;
    const v0 = (k in INITIAL) ? INITIAL[k] : 0;
    const lbl = document.createElement('label');
    lbl.style.cssText = 'display:inline-flex;align-items:center;gap:5px;font-size:12px;font-family:ui-monospace,monospace';
    lbl.innerHTML = `<span>${{k}}</span><input type="range" min="${{lo}}" max="${{hi}}" step="0.02" value="${{v0}}">`;
    const inp = lbl.querySelector('input');
    stateVals[k] = v0;
    inp.addEventListener('input', () => {{ stateVals[k] = parseFloat(inp.value); applyState(); }});
    bar.appendChild(lbl);
  }});
  applyState();
}}
// Continuous animation loop for signed current `:phase` keys
let lastT = performance.now();
function tick(now) {{
  const dt = Math.min(0.05, (now - lastT) / 1000);
  lastT = now;
  let dirty = false;
  for (const k of Object.keys(KF.keys || {{}})) {{
    if (k.endsWith(':phase')) {{
      const baseK = k.slice(0, -6);
      const cur = stateVals[baseK] || 0;
      if (Math.abs(cur) > 0.01) {{
        let ph = ((stateVals[k] || 0) + cur * dt * 2.0) % 1.0;
        if (ph < -1.0) ph += 2.0;
        if (ph > 1.0) ph -= 2.0;
        stateVals[k] = ph;
        dirty = true;
      }}
    }}
  }}
  if (dirty) applyState();
  requestAnimationFrame(tick);
}}
requestAnimationFrame(tick);
</script>
</body>
</html>"##
    )
}

#[cfg(test)]
mod place_weight_tests {
    use super::*;

    #[test]
    fn set_place_weights_merges_known_names_and_resets() {
        let mut s = crate::ir::Schematic::inverter_example();
        let op = |json: &str| serde_json::from_str::<MutationOp>(json).unwrap();
        apply_mutation(
            &mut s,
            op(r#"{"op":"set_place_weights","weights":{"crossing":3,"bogus":1,"pair_gap":-2}}"#),
        );
        let d = crate::ir::PlaceWeights::default();
        assert_eq!(s.options.place_weights.crossing, 3.0);
        assert_eq!(s.options.place_weights.pair_gap, d.pair_gap);
        apply_mutation(&mut s, op(r#"{"op":"set_place_weights","reset":true}"#));
        assert_eq!(s.options.place_weights, d);
    }

    #[test]
    fn input_port_is_straightened_and_wired_only_from_its_tip() {
        let mut s = crate::ir::Schematic::inverter_example();
        let i = s.components.iter().position(|c| c.id == "port_x").unwrap();
        s.components[i].port_dir = crate::ir::PortDir::Input;
        s.components[i].port_side = crate::ir::PortSide::Left;
        // Push the port off the gate row and well to the left.
        s.components[i].gx -= 3;
        s.components[i].gy += 2;
        apply_mutation(&mut s, MutationOp::StraightenPorts);
        let port = s.components[i].clone();
        let routed = crate::router::route_schematic(&s);
        let net = s.net_for_pin("port_x", "p").unwrap().id.clone();
        let rn = routed.nets.iter().find(|n| n.net_id == net).unwrap();
        let at = crate::ir::GridPoint::new(port.gx, port.gy);
        let leaving: Vec<_> = rn
            .route
            .segments
            .iter()
            .filter_map(|sg| {
                if sg.a == at {
                    Some(sg.b)
                } else if sg.b == at {
                    Some(sg.a)
                } else {
                    None
                }
            })
            .collect();
        assert!(!leaving.is_empty());
        assert!(
            leaving.iter().all(|q| q.y == at.y && q.x > at.x),
            "{leaving:?}"
        );
        let gate_rows: Vec<i32> = ["Mp", "Mn"]
            .iter()
            .filter_map(|id| s.component(id))
            .flat_map(crate::symbols::all_component_pins)
            .filter(|(p, _)| p == "g")
            .map(|(_, q)| q.y)
            .collect();
        assert!(gate_rows.contains(&port.gy), "{gate_rows:?} vs {}", port.gy);
    }
}
