//! Wire routing, separated from the rest of the app so routers can be improved or swapped
//! without touching placement, rendering or the editor.
//!
//! - [`WireRouter`] is the engine interface: it gets a [`RoutingProblem`] (grid bounds, per-edge
//!   capacity rules, one [`RouteTask`] per set of terminals to connect) and returns grid edges per
//!   task. [`NegotiatedAStar`] is the default engine.
//! - [`fragments`] decides what gets routed at all: a net is drawn whole, cut into labelled parts,
//!   or drawn as labels only (virtual).
//! - [`cuts`] is the optimizer that chooses where to cut `auto` nets.
//!
//! `crate::router::route_schematic` turns a schematic into tasks, calls the engine and assembles
//! the pixel geometry (track offsets, stubs, junctions, crossings, label anchors).

pub mod cuts;
pub mod fragments;
mod negotiated;

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::GridPoint;
pub use crate::symbols::EdgePolicy;
pub use negotiated::NegotiatedAStar;

/// A canonical unit grid edge (`a < b`, `|dx| + |dy| == 1`).
pub type Edge = (GridPoint, GridPoint);

/// One connected piece of wiring to build: a whole net, or one fragment of a cut net.
#[derive(Clone, Debug)]
pub struct RouteTask {
    /// Unique task id (`net_id`, or `net_id#k` for fragment `k`).
    pub id: String,
    /// Owning net (edge rules like gate pass-through are per net).
    pub net_id: String,
    /// Grid points to connect.
    pub terminals: Vec<GridPoint>,
    /// User waypoints the wire must pass through, in order.
    pub waypoints: Vec<GridPoint>,
    /// Pre-routed edges to keep as they are (locked routes).
    pub fixed: Option<BTreeSet<Edge>>,
}

pub struct RoutingProblem<'a> {
    /// Inclusive grid bounds `(min_x, min_y, max_x, max_y)` the wires must stay in.
    pub bounds: (i32, i32, i32, i32),
    /// Per-edge capacity rules from symbol bodies; edges not listed have `default_cap`.
    pub policies: &'a BTreeMap<Edge, EdgePolicy>,
    pub default_cap: usize,
    pub tasks: Vec<RouteTask>,
}

#[derive(Clone, Debug, Default)]
pub struct RoutingSolution {
    /// Routed unit edges per task id.
    pub edges: BTreeMap<String, BTreeSet<Edge>>,
    /// Edges still used beyond capacity after routing.
    pub overflow_edges: usize,
}

/// A wire routing engine.
pub trait WireRouter {
    fn route(&self, problem: &RoutingProblem) -> RoutingSolution;
}

/// The engine `route_schematic` uses.
pub fn default_router() -> NegotiatedAStar {
    NegotiatedAStar::default()
}
