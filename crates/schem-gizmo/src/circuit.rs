//! Packages built on schematics (feature `packages`).

use gizmo_package::{Package, Panel};
use serde_json::json;

use crate::SchemDrawing;

/// The package id of [`circuit_fsm`].
pub const CIRCUIT_FSM: &str = "circuit-fsm";

/// The schematic's block.
const SCHEMA: &str = "/schematics/schema";

const INVERTER: &str = include_str!("../../../circuits/inverter.schematic.json");

/// `circuit-fsm`: a circuit schematic, drawn as an SVG with SPICE-keyed keyframes, driven by a
/// state machine (gizmos' `fsm` engine), with a control bar. The drawing is always generated from
/// the schematic, and the control bar follows the machine, so neither has an editor: Studio shows
/// the schematic's canvas and the machine in the main pane, and the schematic editor's sections in
/// the sidebar.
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
    )
    .description("A circuit drawn from its schematic and driven by a state machine, e.g. an inverter switching as its input goes high and low."))
    .component(SchemDrawing::new("schema").required())
    .panel(Panel::new("schem", "canvas", SCHEMA).main().labelled("Schematic"))
    .panel(Panel::new("schem", "selection", SCHEMA))
    .panel(Panel::new("schem", "probes", SCHEMA))
    .panel(Panel::new("schem", "nets", SCHEMA))
    .panel(Panel::new("schem", "components", SCHEMA))
    .hide("/views/schema")
    .hide("/views/nav")
    .with_demo(&demo.to_string())
}

#[cfg(test)]
mod tests {
    use gizmo_package::{GizmoPackage, Place};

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

    #[test]
    fn its_panels_are_schem_views_of_its_schematic() {
        let m = circuit_fsm().manifest();
        assert_eq!(m.panels.len(), 5);
        for p in &m.panels {
            assert_eq!((p.editor.as_str(), p.block.as_str()), ("schem", SCHEMA));
            assert!(crate::VIEWS.contains(&p.view.as_str()), "{}", p.view);
        }
        assert_eq!(m.block(SCHEMA).unwrap().ty.to_string(), crate::SCHEMATIC);
        for hidden in ["/views/schema", "/views/nav"] {
            assert_eq!(m.block(hidden).unwrap().place, Place::Hidden);
        }
    }
}
