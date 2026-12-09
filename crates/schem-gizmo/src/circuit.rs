//! Packages built on schematics (feature `packages`).

use gizmo_package::Package;
use serde_json::json;

use crate::SchemDrawing;

/// The package id of [`circuit_fsm`].
pub const CIRCUIT_FSM: &str = "circuit-fsm";

const INVERTER: &str = include_str!("../../../circuits/inverter.schematic.json");

/// `circuit-fsm`: a circuit schematic, drawn as an SVG with SPICE-keyed keyframes, driven by a
/// state machine (gizmos' `fsm` engine), with a control bar. The drawing is always generated from
/// the schematic.
pub fn circuit_fsm() -> Package {
    let demo = json!({
        "caption": "Raise and lower the inverter's input.",
        "schematics": { "schema": serde_json::from_str::<serde_json::Value>(INVERTER).expect("inverter parses") },
        "views": { "schema": { "adapted": { "by": "schem/keyed-svg@1", "from": "/schematics/schema" } } },
        "engine": gizmo_player::package::inverter_machine(),
    });
    gizmo_player::package::state_machine(Package::new(
        CIRCUIT_FSM,
        "Circuit state machine",
        env!("CARGO_PKG_VERSION"),
    ))
    .component(SchemDrawing::new("schema").required())
    .with_demo(&demo.to_string())
}

#[cfg(test)]
mod tests {
    use gizmo_package::GizmoPackage;

    use super::*;

    #[test]
    fn the_demo_runs() {
        let p = circuit_fsm();
        let demo = p.demo().unwrap();
        let issues = p.validate(&demo);
        assert!(issues.iter().all(|i| !i.is_error()), "{issues:?}");
        let generated = p.generate(&demo).expect("generates");
        assert!(generated.files.contains_key("views/schema/view.svg"));
        let mut g = p.create(&demo).expect("runs");
        g.action("raise_x");
        g.step(1.0);
    }
}
