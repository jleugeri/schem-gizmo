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
    PortDir, PortSide, Probe, ProbeKind, Schematic,
};
use crate::router::route_schematic;
use crate::svg_emit::{generate_keyframes_json, render_svg_with_mode};
use crate::symbols::{
    all_component_pins, available_component_probes, available_component_states, local_pin_offsets,
    pin_positive_current_flows_out_comp,
};

mod spec;

pub use spec::*;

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
    /// The supply voltage (V), what a voltage probe spans unless it has a range.
    SetSupply {
        volts: f32,
    },
    /// A note the user pins to the drawing (for an agent to read: schem-gizmo's `get_notes`).
    AddNote {
        gx: i32,
        gy: i32,
        text: String,
        #[serde(default)]
        target: Option<String>,
    },
    MoveNote {
        id: u64,
        gx: i32,
        gy: i32,
    },
    DeleteNote {
        id: u64,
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
        /// The values its drawing spans (V or A); `reset_range` goes back to the default.
        #[serde(default)]
        range: Option<[f32; 2]>,
        #[serde(default)]
        reset_range: bool,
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
        "set_supply",
        "add_note",
        "move_note",
        "delete_note",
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
        range: None,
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
        // A component's label, else a probe's (`get_labels` lists both).
        MutationOp::SetLabel { id, label_tex } => {
            if let Some(c) = schem.component_mut(&id) {
                c.label_tex = label_tex;
            } else if let Some(p) = schem.probe_mut(&id) {
                p.label_tex = label_tex;
            }
        }
        MutationOp::SetLabelOffset { id, offset } => {
            if let Some(c) = schem.component_mut(&id) {
                c.label_offset = offset;
            } else if let Some(p) = schem.probe_mut(&id) {
                p.label_offset = offset;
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
        MutationOp::SetSupply { volts } => {
            if volts.is_finite() && volts > 0.0 {
                schem.options.supply_v = volts;
            }
        }
        MutationOp::AddNote {
            gx,
            gy,
            text,
            target,
        } => {
            let text = text.trim().to_string();
            if !text.is_empty() {
                let id = schem.next_annotation_id();
                schem.annotations.push(crate::ir::Annotation {
                    id,
                    kind: "note".into(),
                    gx,
                    gy,
                    text,
                    target,
                    author: "user".into(),
                    visible: true,
                    active: true,
                    resolved: false,
                    reply: None,
                });
            }
        }
        MutationOp::MoveNote { id, gx, gy } => {
            if let Some(n) = schem.annotation_mut(id) {
                (n.gx, n.gy) = (gx, gy);
            }
        }
        MutationOp::DeleteNote { id } => {
            schem.annotations.retain(|n| n.id != id);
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
            range,
            reset_range,
        } => {
            if let Some(p) = schem.probe_mut(&id) {
                if reset_range {
                    p.range = None;
                } else if let Some([lo, hi]) = range
                    && lo.is_finite()
                    && hi.is_finite()
                    && lo < hi
                {
                    p.range = Some([lo, hi]);
                }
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
            let touched = strip_pins(schem, |pr| pr == &pin);
            let valid_nets = prune_small_nets(schem, &touched);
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
            let touched = strip_pins(schem, |pr| {
                pr.comp == id && !clean_pins.iter().any(|bp| bp.name == pr.pin)
            });
            let valid_nets = prune_small_nets(schem, &touched);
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
    let touched = strip_pins(schem, |pr| pr.comp == id);
    let valid_nets = prune_small_nets(schem, &touched);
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

/// Remove pins matching `drop` from every net and return the ids of the nets that lost one.
fn strip_pins(
    schem: &mut Schematic,
    drop: impl Fn(&PinRef) -> bool,
) -> std::collections::BTreeSet<String> {
    let mut touched = std::collections::BTreeSet::new();
    for net in &mut schem.nets {
        let before = net.pins.len();
        net.pins.retain(|pr| !drop(pr));
        if net.pins.len() != before {
            touched.insert(net.id.clone());
        }
    }
    touched
}

/// Drop nets left without a meaningful connection by an edit, and return the ids that remain.
/// Only nets in `touched` (the ones that just lost a pin) are candidates: a net drops when it is
/// empty, or when it fell below two pins and is not a virtual (label-only) net, whose single pin
/// still carries a label. Untouched single-pin nets, e.g. a control label like SMP on one gate,
/// are left alone.
fn prune_small_nets(
    schem: &mut Schematic,
    touched: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeSet<String> {
    schem.nets.retain(|n| {
        !touched.contains(&n.id)
            || n.pins.len() >= 2
            || (n.pins.len() == 1 && n.draw_mode() == NetDraw::Virtual)
    });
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

#[cfg(test)]
mod place_weight_tests {
    use super::*;

    #[test]
    fn label_ops_reach_probe_labels_too() {
        let mut s = crate::ir::Schematic::inverter_example();
        s.probes.push(
            serde_json::from_str(
                r#"{"id":"v_y","kind":{"type":"voltage","net_id":"n_y"},"label_tex":"V_y","show_path_effect":true,"show_label":true}"#,
            )
            .unwrap(),
        );
        let id = "v_y".to_string();
        let op = |json: String| serde_json::from_str::<MutationOp>(&json).unwrap();
        apply_mutation(
            &mut s,
            op(format!(
                r#"{{"op":"set_label_offset","id":"{id}","offset":[12,-8]}}"#
            )),
        );
        apply_mutation(
            &mut s,
            op(format!(
                r#"{{"op":"set_label","id":"{id}","label_tex":"V_a"}}"#
            )),
        );
        let p = s.probes.iter().find(|p| p.id == id).unwrap();
        assert_eq!(p.label_offset, Some([12.0, -8.0]));
        assert_eq!(p.label_tex, "V_a");
    }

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

#[cfg(test)]
mod prune_tests {
    use super::*;

    fn spec_circuit() -> Schematic {
        // Two inverters' worth of parts: a drawn 2-pin net, a virtual net on two gates and
        // virtual single-pin control labels, like SMP or RST̄ on one gate each.
        let spec = r#"{
          "components": [
            {"id":"M1","kind":"nmos","gx":2,"gy":2},
            {"id":"M2","kind":"nmos","gx":8,"gy":2},
            {"id":"M3","kind":"nmos","gx":14,"gy":2}
          ],
          "nets": [
            {"name":"a","pins":["M1.d","M2.d"]},
            {"name":"ACK","draw":"virtual","pins":["M1.g","M2.g"]},
            {"name":"SMP","draw":"virtual","pins":["M3.g"]},
            {"name":"lone","pins":["M3.d"]}
          ]
        }"#;
        let spec: spec::CompactCircuitSpec = serde_json::from_str(spec).expect("spec parses");
        spec::build_schematic_from_spec(&spec).expect("spec builds")
    }

    fn names(s: &Schematic) -> Vec<String> {
        let mut v: Vec<_> = s.nets.iter().map(|n| n.name.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn disconnecting_a_pin_keeps_untouched_single_pin_nets() {
        let mut s = spec_circuit();
        assert!(names(&s).contains(&"SMP".to_string()));
        assert!(names(&s).contains(&"lone".to_string()));
        let pin = PinRef {
            comp: "M2".into(),
            pin: "d".into(),
        };
        apply_mutation(&mut s, MutationOp::DisconnectPin { pin });
        let n = names(&s);
        // The drawn net that fell to one pin goes; nets the edit did not touch stay.
        assert!(!n.contains(&"a".to_string()), "{n:?}");
        assert!(n.contains(&"SMP".to_string()), "{n:?}");
        assert!(n.contains(&"lone".to_string()), "{n:?}");
    }

    #[test]
    fn a_virtual_net_left_with_one_pin_is_kept() {
        let mut s = spec_circuit();
        let pin = PinRef {
            comp: "M2".into(),
            pin: "g".into(),
        };
        apply_mutation(&mut s, MutationOp::DisconnectPin { pin });
        assert!(names(&s).contains(&"ACK".to_string()));
        // Removing the last gate empties it, and then it goes.
        apply_mutation(&mut s, MutationOp::RemoveComp { id: "M1".into() });
        assert!(!names(&s).contains(&"ACK".to_string()));
        assert!(names(&s).contains(&"SMP".to_string()));
    }
}

#[cfg(test)]
mod note_tests {
    use super::*;

    #[test]
    fn notes_are_added_moved_and_deleted_in_the_schematic() {
        let mut s = Schematic::blank(String::from("n"), "N");
        let op = |j: serde_json::Value| serde_json::from_value::<MutationOp>(j).unwrap();
        apply_mutation(
            &mut s,
            op(serde_json::json!({ "op": "add_note", "gx": 2, "gy": 3, "text": " look here " })),
        );
        assert_eq!(
            (
                s.annotations.len(),
                s.annotations[0].author.as_str(),
                s.annotations[0].text.as_str()
            ),
            (1, "user", "look here")
        );
        apply_mutation(
            &mut s,
            op(serde_json::json!({ "op": "move_note", "id": 1, "gx": 5, "gy": 6 })),
        );
        assert_eq!((s.annotations[0].gx, s.annotations[0].gy), (5, 6));
        apply_mutation(
            &mut s,
            op(serde_json::json!({ "op": "delete_note", "id": 1 })),
        );
        assert!(s.annotations.is_empty());
    }
}
