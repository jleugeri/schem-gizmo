//! schem as a gizmo **component** (gizmos' `docs/packages.md`): a schematic
//! (`schem/schematic@1`, schem's `.schematic.json`) that draws a view of a gizmo.
//!
//! [`SchemDrawing::new("schema")`](SchemDrawing) adds an optional block `/schematics/schema` and
//! the adaptor `schem/keyed-svg@1`, which fills the view's drawing (`/views/schema`, a
//! `gizmo/keyed-svg@1`) from it, exactly as schem's `export_gizmo` writes it. The keyframes are
//! SPICE-keyed (`v(x)`, `i(Mp:d)`, …), so the drawing follows whatever the engine sets under those
//! names. An instance either holds its drawing or has it generated:
//!
//! ```json
//! "schematics": { "schema": { …schem/schematic@1… } },
//! "views": { "schema": { "adapted": { "by": "schem/keyed-svg@1", "from": "/schematics/schema" } } }
//! ```
//!
//! The block's editor is schem's web editor, an in-page module (`web/editor/schem.js`). With feature
//! `editor` it comes with this crate ([`EDITOR`]): a Studio built with it serves the editor
//! itself, and the editor's layout session (schem-wasm's `SchemSession`) is part of Studio's
//! module.

use std::sync::Arc;

use gizmo_package::{Adaptor, Block, Component, Editor, Instance, Issue, TypeRef};
use schem_layout::gizmo_view;
use serde_json::{Value, json};

/// The type of a schematic block.
pub const SCHEMATIC: &str = "schem/schematic@1";

/// The type the adaptor makes (gizmos' `gizmo/keyed-svg@1`: `{ svg, keyframes }`).
pub const KEYED_SVG: &str = "gizmo/keyed-svg@1";

/// schem's web editor (offered with feature `editor`): an in-page module (`web/editor/schem.js`)
/// whose views are the canvas and the sidebar's sections ([`VIEWS`]). Its files are `web/`, which
/// a Studio's build copies (`package.metadata.gizmo` in Cargo.toml).
pub const EDITOR: Editor = Editor {
    id: "schem",
    label: "Schematic (schem)",
    types: &[SCHEMATIC],
    module: "editor/schem.js",
};

/// The editor's views (`web/editor/schem.js`): `canvas`, the drawing with its toolbar, and the
/// sidebar's sections: the selection's inspector, probes, nets and components.
pub const VIEWS: [&str; 5] = ["canvas", "selection", "probes", "nets", "components"];

/// The editor's layout session, exported by the WASM module that includes this crate.
#[cfg(feature = "editor")]
pub use schem_wasm::SchemSession;
#[cfg(feature = "tools")]
pub mod tools;
/// The schematic (the block type `schem/schematic@1`), for those who build one.
pub use schem_layout::Schematic;

/// The drawing of a schematic: `(svg, keyframes)`.
pub fn drawing(schem: &Schematic) -> (String, Value) {
    let (svg, kf) = gizmo_view(schem);
    (svg, serde_json::to_value(kf).expect("keyframes serialize"))
}

/// `schem/keyed-svg@1`: a schematic → its keyed SVG drawing.
pub struct ToKeyedSvg;

impl Adaptor for ToKeyedSvg {
    fn id(&self) -> String {
        "schem/keyed-svg@1".into()
    }
    fn from(&self) -> TypeRef {
        TypeRef::new(SCHEMATIC)
    }
    fn to(&self) -> TypeRef {
        TypeRef::new(KEYED_SVG)
    }
    fn adapt(&self, source: &Value, _inst: &Instance) -> Result<Value, Vec<Issue>> {
        let schem: Schematic = serde_json::from_value(source.clone())
            .map_err(|e| vec![Issue::error("", format!("not a schematic: {e}"))])?;
        let (svg, keyframes) = drawing(&schem);
        Ok(json!({ "svg": svg, "keyframes": keyframes }))
    }
}

/// A schematic that can draw view `slot`: the block `/schematics/<slot>` and the adaptor from it
/// to `/views/<slot>`.
pub struct SchemDrawing {
    slot: String,
    required: bool,
}

impl SchemDrawing {
    pub fn new(slot: &str) -> Self {
        Self {
            slot: slot.into(),
            required: false,
        }
    }

    /// Every instance has a schematic (a package that draws its view from one).
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// The schematic block's pointer.
    pub fn at(&self) -> String {
        format!("/schematics/{}", self.slot)
    }
}

impl Component for SchemDrawing {
    fn blocks(&self) -> Vec<Block> {
        // A required schematic starts blank; one a drawing is generated from starts as the
        // example (an inverter), so the drawing shows something from the start.
        let start = if self.required {
            Schematic::blank(self.slot.clone(), "Untitled")
        } else {
            Schematic {
                slug: self.slot.clone(),
                ..Schematic::inverter_example()
            }
        };
        let b = Block::opaque(&self.at(), SCHEMATIC, "Schematic")
            .main()
            .default_value(serde_json::to_value(start).expect("schematic serializes"));
        vec![if self.required { b } else { b.optional() }]
    }

    fn editors(&self) -> Vec<Editor> {
        if cfg!(feature = "editor") {
            vec![EDITOR]
        } else {
            Vec::new()
        }
    }

    #[cfg(feature = "tools")]
    fn tools(&self) -> Vec<gizmo_package::Tool> {
        tools::tools()
    }

    fn adaptors(&self) -> Vec<(String, String, Arc<dyn Adaptor>)> {
        vec![(
            format!("/views/{}", self.slot),
            self.at(),
            Arc::new(ToKeyedSvg),
        )]
    }
}

#[cfg(test)]
mod tests {
    use gizmo_package::{GizmoPackage, Package};

    use super::*;

    const INVERTER: &str = include_str!("../../../circuits/inverter.schematic.json");

    fn package() -> Package {
        Package::new("drawn", "Drawn", "0.1.0")
            .block(Block::opaque("/views/schema", KEYED_SVG, "Drawing").main())
            .component(SchemDrawing::new("schema"))
    }

    fn instance(schematic: Value) -> Instance {
        gizmo_package::instance_from(
            &json!({
                "gizmo": "drawn@0.1.0",
                "schematics": { "schema": schematic },
                "views": { "schema": { "adapted": { "by": "schem/keyed-svg@1", "from": "/schematics/schema" } } }
            })
            .to_string(),
            Default::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_schematic_draws_the_view() {
        let p = package();
        let m = p.manifest();
        let view = m.block("/views/schema").unwrap();
        assert_eq!(view.adaptors[0].id, "schem/keyed-svg@1");
        assert_eq!(view.adaptors[0].from, "/schematics/schema");

        let inst = instance(serde_json::from_str(INVERTER).unwrap());
        let issues = p.validate(&inst);
        assert!(issues.iter().all(|i| !i.is_error()), "{issues:?}");
        let resolved = p.resolve(&inst).unwrap();
        let drawn = resolved.get("/views/schema").unwrap();
        assert!(drawn["svg"].as_str().unwrap().starts_with("<svg"));
        assert!(drawn["keyframes"]["keys"].is_object());
    }

    #[test]
    fn a_bad_schematic_is_an_issue_at_its_block() {
        let p = package();
        let issues = p.validate(&instance(json!({ "elements": 3 })));
        assert!(
            issues
                .iter()
                .any(|i| i.is_error() && i.at.starts_with("/schematics/schema")),
            "{issues:?}"
        );
    }

    #[test]
    fn the_default_schematic_draws() {
        let p = package();
        let inst = instance(serde_json::to_value(Schematic::blank("s", "S")).unwrap());
        assert!(p.resolve(&inst).is_ok());
    }
}
