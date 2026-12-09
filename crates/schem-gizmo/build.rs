//! With feature `editor`: embed schem's web editor (`web/`, without the built `pkg/`) as a list
//! of `(path, bytes)` for `gizmo_package::Editor`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn walk(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        let rel = p.strip_prefix(root).unwrap();
        let name = rel.to_string_lossy();
        if name == "pkg"
            || name == "index.html"
            || p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        {
            continue;
        }
        if p.is_dir() {
            walk(&p, root, out);
        } else {
            out.push(p);
        }
    }
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("editor_files.rs");
    let web = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../web");
    println!("cargo:rerun-if-changed={}", web.display());
    let mut code = String::from("&[\n");
    if env::var_os("CARGO_FEATURE_EDITOR").is_some() {
        let mut files = Vec::new();
        walk(&web, &web, &mut files);
        for f in files {
            let rel = f
                .strip_prefix(&web)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let abs = fs::canonicalize(&f).unwrap();
            writeln!(
                code,
                "    ({rel:?}, include_bytes!({:?})),",
                abs.to_string_lossy()
            )
            .unwrap();
        }
    }
    code.push(']');
    fs::write(out, code).unwrap();
}
