//! A gizmo view folder: `view.svg` + `keyframes.json`, the layout `gizmo` projects and Gizmo
//! Studio use for an svg view (`instances/<slug>/views/<slot>/`).

use std::path::{Path, PathBuf};

use serde_json::Value as JsonValue;

/// Write the drawing and its keyframes (always, even with no probe keys) into `dir`.
pub fn write_view(dir: &Path, svg: &str, keyframes: &JsonValue) -> Result<[PathBuf; 2], String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let svg_p = dir.join("view.svg");
    let kf_p = dir.join("keyframes.json");
    std::fs::write(&svg_p, svg).map_err(|e| format!("{}: {e}", svg_p.display()))?;
    std::fs::write(
        &kf_p,
        serde_json::to_string_pretty(keyframes).unwrap() + "\n",
    )
    .map_err(|e| format!("{}: {e}", kf_p.display()))?;
    Ok([svg_p, kf_p])
}
