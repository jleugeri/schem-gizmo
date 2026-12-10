mod gizmo_view;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use schem_layout::{
    CompactCircuitSpec, CrossingStyle, Schematic, auto_place, export_spice,
    generate_keyframes_json, import_spice, import_xschem, list_symbols_json, render_svg,
    route_schematic,
};

fn print_usage() {
    eprintln!(
        r#"schem — CMOS schematic grid layout engine and its CLI (agents and the editor: Gizmo Studio, `gizmo mcp`)

Usage:
  schem init-inverter [-o circuits/inverter.schematic.json]
  schem import <input.sch|input.sp> [--xschem|--spice] [--slug <slug>] [--name <title>] [-o out.schematic.json]
  schem autoplace <in.schematic.json> [-o out.schematic.json]
  schem route <in.schematic.json> [--hops]
  schem check <in.schematic.json>            (layout issues as JSON; exit 1 on errors)
  schem cut <in.schematic.json> [-o out.json] (choose which auto nets to draw in labelled parts)
  schem build <spec.json> [-o out.schematic.json] (compact spec → placed schematic)
  schem edit <in.schematic.json> '<op json or [ops]>' [-o out.json] (apply edit ops, e.g. {{"op":"straighten_ports"}})
  schem bench <dir> [--weights w.json] [--render out_dir] [--tune rounds]
                                             (auto-place textbook circuits and compare with their reference layouts)
  schem render <in.schematic.json> [-o <view-dir>] [--hops] [--grid]
  schem export-spice <in.schematic.json> [-o out.sp]
  schem symbols
"#
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let res = match args[0].as_str() {
        "init-inverter" => cmd_init_inverter(&args[1..]),
        "import" => cmd_import(&args[1..]),
        "autoplace" => cmd_autoplace(&args[1..]),
        "route" => cmd_route(&args[1..]),
        "render" => cmd_render(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "cut" => cmd_cut(&args[1..]),
        "edit" => cmd_edit(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "export-spice" => cmd_export_spice(&args[1..]),
        "symbols" => cmd_symbols(),
        other => Err(format!("Unknown subcommand `{other}` (run `schem --help`)")),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_init_inverter(args: &[String]) -> Result<(), String> {
    let mut out = PathBuf::from("circuits/inverter.schematic.json");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" if i + 1 < args.len() => {
                out = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }
    let schem = Schematic::inverter_example();
    if let Some(p) = out.parent()
        && !p.as_os_str().is_empty()
    {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(&out, serde_json::to_string_pretty(&schem).unwrap() + "\n")
        .map_err(|e| e.to_string())?;
    println!("Wrote {}", out.display());
    Ok(())
}

fn cmd_import(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<input.sch|input.sp>`".into());
    }
    let src = PathBuf::from(&args[0]);
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("circuit")
        .to_string();
    let mut slug = stem.clone();
    let mut name = stem;
    let mut out: Option<PathBuf> = None;
    let mut force_format: Option<&str> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--slug" if i + 1 < args.len() => {
                slug = args[i + 1].clone();
                i += 2;
            }
            "--name" if i + 1 < args.len() => {
                name = args[i + 1].clone();
                i += 2;
            }
            "--spice" => {
                force_format = Some("spice");
                i += 1;
            }
            "--xschem" => {
                force_format = Some("xschem");
                i += 1;
            }
            "-o" | "--out" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }

    let text = fs::read_to_string(&src).map_err(|e| format!("Read {}: {e}", src.display()))?;
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_spice = match force_format {
        Some("spice") => true,
        Some("xschem") => false,
        _ => matches!(ext.as_str(), "sp" | "cir" | "spice" | "net" | "scs"),
    };
    let schem = if is_spice {
        import_spice(&text, &slug, &name)?
    } else {
        import_xschem(&text, &slug, &name)?
    };
    let json = serde_json::to_string_pretty(&schem).unwrap() + "\n";
    if let Some(p) = out {
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&p, json).map_err(|e| e.to_string())?;
        println!("Imported {} -> {}", src.display(), p.display());
    } else {
        print!("{json}");
    }
    Ok(())
}

fn cmd_autoplace(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<in.schematic.json>`".into());
    }
    let src = PathBuf::from(&args[0]);
    let mut out = src.clone();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" if i + 1 < args.len() => {
                out = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }
    let text = fs::read_to_string(&src).map_err(|e| e.to_string())?;
    let mut schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    auto_place(&mut schem);
    fs::write(&out, serde_json::to_string_pretty(&schem).unwrap() + "\n")
        .map_err(|e| e.to_string())?;
    println!("Auto-placed {}", out.display());
    Ok(())
}

fn cmd_route(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<in.schematic.json>`".into());
    }
    let src = PathBuf::from(&args[0]);
    let hops = args.iter().any(|a| a == "--hops");
    let text = fs::read_to_string(&src).map_err(|e| e.to_string())?;
    let mut schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if hops {
        schem.options.crossing_style = CrossingStyle::Hop;
    }
    let routed = route_schematic(&schem);
    println!("{}", serde_json::to_string_pretty(&routed).unwrap());
    Ok(())
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let src = args.first().ok_or("Expected `<in.schematic.json>`")?;
    let text = fs::read_to_string(src).map_err(|e| e.to_string())?;
    let schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let issues = schem_layout::check_layout(&schem, &route_schematic(&schem));
    println!("{}", serde_json::to_string_pretty(&issues).unwrap());
    let errors = issues.iter().filter(|i| i.severity == "error").count();
    if errors > 0 {
        return Err(format!("{errors} layout error(s)"));
    }
    Ok(())
}

fn load_bench(dir: &str) -> Result<Vec<(String, CompactCircuitSpec)>, String> {
    let mut out = Vec::new();
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    for p in paths {
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let spec: CompactCircuitSpec =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let name = p.file_stem().unwrap().to_string_lossy().to_string();
        out.push((name, spec));
    }
    Ok(out)
}

fn bench_all(
    benches: &[(String, CompactCircuitSpec)],
    w: &schem_layout::PlaceWeights,
) -> Vec<schem_layout::bench::BenchResult> {
    benches
        .iter()
        .filter_map(|(n, s)| schem_layout::bench::run_bench(n, s, w).ok())
        .collect()
}

fn cmd_bench(args: &[String]) -> Result<(), String> {
    let dir = args.first().ok_or("Expected `<bench dir>`")?;
    let mut weights = schem_layout::PlaceWeights::default();
    let mut render: Option<PathBuf> = None;
    let mut tune = 0usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--weights" if i + 1 < args.len() => {
                let t = fs::read_to_string(&args[i + 1]).map_err(|e| e.to_string())?;
                weights = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                i += 1;
            }
            "--render" if i + 1 < args.len() => {
                render = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--tune" if i + 1 < args.len() => {
                tune = args[i + 1].parse().map_err(|_| "--tune takes a number")?;
                i += 1;
            }
            other => return Err(format!("Unknown argument `{other}`")),
        }
        i += 1;
    }
    let benches = load_bench(dir)?;
    if tune > 0 {
        // Coordinate search: scale each weight by a few factors, keep what raises the objective.
        let mut best = schem_layout::bench::objective(&bench_all(&benches, &weights));
        eprintln!("start objective {best:.4}");
        let factors = [0.0, 0.25, 0.5, 2.0, 4.0];
        for round in 0..tune {
            let mut improved = false;
            let keys: Vec<String> = serde_json::to_value(&weights)
                .unwrap()
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            for k in keys {
                let base = serde_json::to_value(&weights).unwrap()[&k]
                    .as_f64()
                    .unwrap();
                let cands: Vec<f64> = if base == 0.0 {
                    vec![0.5, 2.0]
                } else {
                    factors.iter().map(|f| base * f).collect()
                };
                for v in cands {
                    let mut j = serde_json::to_value(&weights).unwrap();
                    j[&k] = serde_json::json!(v);
                    let trial: schem_layout::PlaceWeights = serde_json::from_value(j).unwrap();
                    let o = schem_layout::bench::objective(&bench_all(&benches, &trial));
                    if o > best + 1e-4 {
                        eprintln!("round {round}: {k} {base} -> {v}: {best:.4} -> {o:.4}");
                        best = o;
                        weights = trial;
                        improved = true;
                    }
                }
            }
            if !improved {
                break;
            }
        }
        println!("{}", serde_json::to_string_pretty(&weights).unwrap());
    }
    let results = bench_all(&benches, &weights);
    for r in &results {
        eprintln!(
            "{:16} sim {:.2}  rel {:.2}  orient {:.2}  crossings {}  errors {}  (ref errors {})",
            r.name, r.similarity, r.relation, r.orientation, r.crossings, r.errors, r.ref_errors
        );
    }
    eprintln!("objective {:.4}", schem_layout::bench::objective(&results));
    if let Some(out) = render {
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        for (name, spec) in &benches {
            let (reference, auto) = schem_layout::bench::bench_pair(spec, &weights)?;
            for (tag, s) in [("ref", &reference), ("auto", &auto)] {
                let svg = schem_layout::render_svg(s, &route_schematic(s), false);
                fs::write(out.join(format!("{name}.{tag}.svg")), svg).map_err(|e| e.to_string())?;
                fs::write(
                    out.join(format!("{name}.{tag}.json")),
                    serde_json::to_string_pretty(s).unwrap(),
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn cmd_cut(args: &[String]) -> Result<(), String> {
    let src = args.first().ok_or("Expected `<in.schematic.json>`")?;
    let out = match args.get(1).map(String::as_str) {
        Some("-o") | Some("--out") => args.get(2).cloned().ok_or("Missing path after -o")?,
        _ => src.clone(),
    };
    let text = fs::read_to_string(src).map_err(|e| e.to_string())?;
    let mut schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let report = schem_layout::routing::cuts::optimize_cuts(&mut schem);
    fs::write(&out, serde_json::to_string_pretty(&schem).unwrap()).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}

fn cmd_build(args: &[String]) -> Result<(), String> {
    let src = args.first().ok_or("Expected `<spec.json>`")?;
    let out = match args.get(1).map(String::as_str) {
        Some("-o") | Some("--out") => args.get(2).cloned().ok_or("Missing path after -o")?,
        _ => src.replace(".json", ".schematic.json"),
    };
    let text = fs::read_to_string(src).map_err(|e| e.to_string())?;
    let spec: schem_layout::api::CompactCircuitSpec =
        serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let schem = schem_layout::api::build_schematic_from_spec(&spec)?;
    fs::write(&out, serde_json::to_string_pretty(&schem).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

fn cmd_edit(args: &[String]) -> Result<(), String> {
    let src = args
        .first()
        .ok_or("Expected `<in.schematic.json> '<op json>'`")?;
    let ops_text = args.get(1).ok_or("Expected an op as JSON")?;
    let out = match args.get(2).map(String::as_str) {
        Some("-o") | Some("--out") => args.get(3).cloned().ok_or("Missing path after -o")?,
        _ => src.clone(),
    };
    let v: serde_json::Value = serde_json::from_str(ops_text).map_err(|e| e.to_string())?;
    let ops: Vec<schem_layout::api::MutationOp> = match v {
        serde_json::Value::Array(a) => a
            .into_iter()
            .map(serde_json::from_value)
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        one => vec![serde_json::from_value(one).map_err(|e| e.to_string())?],
    };
    let text = fs::read_to_string(src).map_err(|e| e.to_string())?;
    let mut schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    for op in ops {
        schem_layout::api::apply_mutation(&mut schem, op);
    }
    fs::write(&out, serde_json::to_string_pretty(&schem).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

fn cmd_render(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<in.schematic.json>`".into());
    }
    let src = PathBuf::from(&args[0]);
    let mut out_dir: Option<PathBuf> = None;
    let mut hops = false;
    let mut grid = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" if i + 1 < args.len() => {
                out_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--hops" => {
                hops = true;
                i += 1;
            }
            "--grid" => {
                grid = true;
                i += 1;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }

    let text = fs::read_to_string(&src).map_err(|e| e.to_string())?;
    let mut schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if hops {
        schem.options.crossing_style = CrossingStyle::Hop;
    }
    let routed = route_schematic(&schem);
    let svg = render_svg(&schem, &routed, grid);
    let kf = generate_keyframes_json(&schem, &routed);

    if let Some(dir) = out_dir {
        let [svg_p, kf_p] = gizmo_view::write_view(&dir, &svg, &kf)?;
        println!("Rendered {} and {}", svg_p.display(), kf_p.display());
    } else {
        print!("{svg}");
    }
    Ok(())
}

fn cmd_export_spice(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<in.schematic.json>`".into());
    }
    let src = PathBuf::from(&args[0]);
    let mut out: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }
    let text = fs::read_to_string(&src).map_err(|e| e.to_string())?;
    let schem: Schematic = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let spice = export_spice(&schem);
    if let Some(p) = out {
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&p, spice).map_err(|e| e.to_string())?;
        println!("Exported SPICE {}", p.display());
    } else {
        print!("{spice}");
    }
    Ok(())
}

fn cmd_symbols() -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(&list_symbols_json()).unwrap()
    );
    Ok(())
}
