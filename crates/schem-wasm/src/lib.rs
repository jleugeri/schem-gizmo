use schem_layout::{
    MutationOp, Schematic, SessionHistory, apply_mutation, auto_place, build_render_payload,
    export_spice, import_spice, import_xschem, list_symbols_json,
};
use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
struct MutateReq {
    schematic: Schematic,
    action: MutationOp,
    #[serde(default = "default_true")]
    show_grid: bool,
}

#[derive(Deserialize)]
struct AutoplaceReq {
    schematic: Schematic,
    #[serde(default = "default_true")]
    show_grid: bool,
}

fn default_true() -> bool {
    true
}

#[wasm_bindgen]
pub struct SchemSession {
    current: Schematic,
    history: SessionHistory,
}

impl Default for SchemSession {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl SchemSession {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        let init = Schematic::blank("untitled", "Untitled");
        let mut history = SessionHistory::new(50);
        history.set_initial(init.clone());
        Self {
            current: init,
            history,
        }
    }

    /// One symbol drawn alone (`schem_layout::symbol_preview_svg`): `{ svg, footprint: [w, h] }`
    /// as JSON, `spec` a component without an id (`{ "kind": "nmos" }`).
    pub fn symbol_svg(&self, spec_json: &str, cell_px: f32) -> Result<String, JsValue> {
        let spec: serde_json::Value =
            serde_json::from_str(spec_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let (svg, (w, h)) =
            schem_layout::symbol_preview_svg(&spec, cell_px).map_err(|e| JsValue::from_str(&e))?;
        Ok(serde_json::json!({ "svg": svg, "footprint": [w, h] }).to_string())
    }

    pub fn list_symbols(&self) -> String {
        serde_json::to_string(&list_symbols_json()).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn current_payload(&self, show_grid: bool) -> String {
        let mut val = build_render_payload(&self.current, show_grid, true, Some(&self.history));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("live".into(), serde_json::json!(false));
            obj.insert("version".into(), serde_json::json!(0));
        }
        serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn load_schematic_json(&mut self, json: &str, show_grid: bool) -> Result<String, JsValue> {
        let schem: Schematic = serde_json::from_str(json)
            .map_err(|e| JsValue::from_str(&format!("Invalid schematic JSON: {e}")))?;
        self.history.set_initial(schem.clone());
        self.current = schem;
        Ok(self.current_payload(show_grid))
    }

    pub fn new_schematic(&mut self, slug: &str, name: &str, show_grid: bool) -> String {
        let prev = self.current.clone();
        let next = Schematic::blank(
            if slug.trim().is_empty() {
                "untitled"
            } else {
                slug
            },
            if name.trim().is_empty() {
                "Untitled Schematic"
            } else {
                name
            },
        );
        self.history.record_before_change(prev, next.clone());
        self.current = next;
        self.current_payload(show_grid)
    }

    pub fn mutate(&mut self, req_json: &str) -> Result<String, JsValue> {
        let mut req: MutateReq = serde_json::from_str(req_json)
            .map_err(|e| JsValue::from_str(&format!("Invalid JSON: {e}")))?;
        let is_noop = matches!(req.action, MutationOp::Reroute);
        let before = req.schematic.clone();
        apply_mutation(&mut req.schematic, req.action);
        if !is_noop {
            self.history
                .record_before_change(before, req.schematic.clone());
        } else {
            self.history.current = Some(req.schematic.clone());
        }
        self.current = req.schematic;
        Ok(self.current_payload(req.show_grid))
    }

    pub fn autoplace(&mut self, req_json: &str) -> Result<String, JsValue> {
        let mut req: AutoplaceReq = serde_json::from_str(req_json)
            .map_err(|e| JsValue::from_str(&format!("Invalid JSON: {e}")))?;
        let before = req.schematic.clone();
        auto_place(&mut req.schematic);
        self.history
            .record_before_change(before, req.schematic.clone());
        self.current = req.schematic;
        Ok(self.current_payload(req.show_grid))
    }

    pub fn undo(&mut self, show_grid: bool) -> Result<String, JsValue> {
        let prev = self
            .history
            .undo()
            .ok_or_else(|| JsValue::from_str("Nothing to undo"))?;
        self.current = prev;
        Ok(self.current_payload(show_grid))
    }

    pub fn redo(&mut self, show_grid: bool) -> Result<String, JsValue> {
        let next = self
            .history
            .redo()
            .ok_or_else(|| JsValue::from_str("Nothing to redo"))?;
        self.current = next;
        Ok(self.current_payload(show_grid))
    }

    pub fn import_xschem(
        &mut self,
        content: &str,
        slug: &str,
        name: &str,
        show_grid: bool,
    ) -> Result<String, JsValue> {
        let schem = import_xschem(content, slug, name).map_err(|e| JsValue::from_str(&e))?;
        self.history
            .record_before_change(self.current.clone(), schem.clone());
        self.current = schem;
        Ok(self.current_payload(show_grid))
    }

    pub fn import_spice(
        &mut self,
        content: &str,
        slug: &str,
        name: &str,
        show_grid: bool,
    ) -> Result<String, JsValue> {
        let schem = import_spice(content, slug, name).map_err(|e| JsValue::from_str(&e))?;
        self.history
            .record_before_change(self.current.clone(), schem.clone());
        self.current = schem;
        Ok(self.current_payload(show_grid))
    }

    pub fn export_spice(&self, schematic_json: &str) -> Result<String, JsValue> {
        let schem: Schematic = if schematic_json.trim().is_empty() {
            self.current.clone()
        } else {
            serde_json::from_str(schematic_json)
                .map_err(|e| JsValue::from_str(&format!("Invalid schematic JSON: {e}")))?
        };
        let spice = export_spice(&schem);
        let filename = format!("{}.sp", schem.slug);
        Ok(serde_json::json!({ "spice": spice, "filename": filename }).to_string())
    }

    pub fn export_assets(&self, schematic_json: &str) -> Result<String, JsValue> {
        let schem: Schematic = if schematic_json.trim().is_empty() {
            self.current.clone()
        } else {
            serde_json::from_str(schematic_json)
                .map_err(|e| JsValue::from_str(&format!("Invalid schematic JSON: {e}")))?
        };
        let (svg, keyframes) = schem_layout::gizmo_view(&schem);
        let schematic_pretty = serde_json::to_string_pretty(&schem).unwrap_or_default() + "\n";
        Ok(serde_json::json!({
            "slug": schem.slug,
            "svg": svg,
            "keyframes": keyframes,
            "schematic_json": schematic_pretty,
        })
        .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_mutates_undoes_redoes_and_exports_assets() {
        let mut sess = SchemSession::new();
        assert!(sess.current.components.is_empty(), "a new session is empty");
        let inverter = serde_json::to_string(&Schematic::inverter_example()).unwrap();
        sess.load_schematic_json(&inverter, true).unwrap();
        assert!(sess.current_payload(true).contains("cmos-inverter"));
        let sym: serde_json::Value =
            serde_json::from_str(&sess.symbol_svg(r#"{"kind":"nmos"}"#, 24.0).unwrap()).unwrap();
        assert!(sym["svg"].as_str().unwrap().starts_with("<g"));

        let auto_req = serde_json::json!({
            "schematic": sess.current,
            "show_grid": true,
        })
        .to_string();
        let after = sess.autoplace(&auto_req).unwrap();
        let after_val: serde_json::Value = serde_json::from_str(&after).unwrap();
        assert_eq!(after_val["history"]["can_undo"], true);

        let undone = sess.undo(true).unwrap();
        let undone_val: serde_json::Value = serde_json::from_str(&undone).unwrap();
        assert_eq!(undone_val["history"]["can_redo"], true);

        let redone = sess.redo(true).unwrap();
        assert!(redone.contains("cmos-inverter"));

        let assets: serde_json::Value =
            serde_json::from_str(&sess.export_assets("").unwrap()).unwrap();
        assert!(assets["svg"].as_str().unwrap().contains("<svg"));
        assert!(assets["keyframes"]["keys"].is_object());
        assert!(sess.export_spice("").unwrap().contains("spice"));
    }
}
