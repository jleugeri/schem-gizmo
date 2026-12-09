//! schem as a gizmo **instance editor** (see gizmos' `docs/plugins.md`): an instance keeps its
//! circuit as `views/<slot>/view.schematic.json`, and the drawing of that svg view
//! (`view.svg` + `keyframes.json`) is generated from it, exactly as schem's `export_gizmo` writes
//! it. Any engine works: the keyframes are SPICE-keyed (`v(x)`, `i(Mp:d)`, …), so the drawing
//! follows whatever the engine sets under those names.
//!
//! ```json
//! "sources": [{ "editor": "schem", "file": "views/schema/view.schematic.json",
//!               "roles": { "drawing": "schema" },
//!               "generates": ["views/schema/keyframes.json", "views/schema/view.svg"] }]
//! ```

use gizmo_plugin::{
    ChannelReq, GenerateCtx, GeneratedFile, GizmoType, Issue, Plugin, Role, SourceSpec, ViewReq,
};
use schem_layout::{Schematic, gizmo_view};

/// The `schem` instance editor.
pub struct Schem;

impl Schem {
    /// The view files for a schematic source: `(view.svg, keyframes.json)`.
    pub fn view_files(source: &str) -> Result<(String, String), String> {
        let schem: Schematic =
            serde_json::from_str(source).map_err(|e| format!("Invalid schematic JSON: {e}"))?;
        let (svg, kf) = gizmo_view(&schem);
        Ok((svg, serde_json::to_string_pretty(&kf).unwrap() + "\n"))
    }
}

impl Plugin for Schem {
    fn id(&self) -> &str {
        "schem"
    }

    fn label(&self) -> &str {
        "Schematic (schem)"
    }

    fn roles(&self) -> Vec<Role> {
        vec![Role::InstanceEditor {
            works_on: GizmoType {
                engines: Vec::new(),
                views: vec![ViewReq {
                    role: "drawing".into(),
                    kind: "svg".into(),
                }],
                channels: ChannelReq::Any,
            },
            source: SourceSpec::new(".schematic.json", "views/{drawing}/view.schematic.json"),
        }]
    }

    fn generate(&self, source: &[u8], ctx: &GenerateCtx) -> Result<Vec<GeneratedFile>, Vec<Issue>> {
        let slot = ctx
            .roles
            .get("drawing")
            .ok_or_else(|| vec![Issue::new("no view attached to `drawing`")])?;
        let text = std::str::from_utf8(source)
            .map_err(|e| vec![Issue::new(format!("schematic is not UTF-8: {e}"))])?;
        let (svg, kf) = Self::view_files(text).map_err(|e| vec![Issue::new(e)])?;
        Ok(vec![
            (format!("views/{slot}/view.svg"), svg.into_bytes()),
            (format!("views/{slot}/keyframes.json"), kf.into_bytes()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gizmo_plugin::Registry;

    use super::*;

    const INVERTER: &str = include_str!("../../../circuits/inverter.schematic.json");

    #[test]
    fn generates_the_attached_view() {
        let mut reg = Registry::new();
        reg.register(Schem);
        let roles = serde_json::json!({ "roles": { "drawing": "schema" } });
        let out = reg
            .generate_json("schem", &roles, INVERTER.as_bytes())
            .unwrap();
        let files = out["files"].as_object().unwrap();
        let names: Vec<&str> = files.keys().map(|k| k.as_str()).collect();
        assert_eq!(
            names,
            ["views/schema/keyframes.json", "views/schema/view.svg"]
        );
        assert!(
            files["views/schema/view.svg"]
                .as_str()
                .unwrap()
                .starts_with("<svg")
        );
        let kf: serde_json::Value =
            serde_json::from_str(files["views/schema/keyframes.json"].as_str().unwrap()).unwrap();
        assert!(kf["keys"].is_object());
    }

    #[test]
    fn source_path_follows_the_slot() {
        let Role::InstanceEditor { source, .. } = &Schem.roles()[0] else {
            panic!()
        };
        let roles = BTreeMap::from([("drawing".to_string(), "schema".to_string())]);
        assert_eq!(source.path_for(&roles), "views/schema/view.schematic.json");
    }

    #[test]
    fn bad_source_is_an_issue() {
        let roles = BTreeMap::from([("drawing".to_string(), "s".to_string())]);
        let err = Schem
            .generate(b"{", &GenerateCtx { roles: &roles })
            .unwrap_err();
        assert!(err[0].message.contains("Invalid schematic JSON"));
    }
}
