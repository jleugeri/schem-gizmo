mod live;
mod mcp;
mod server;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use schem_layout::{
    CompactCircuitSpec, CrossingStyle, Schematic, auto_place, build_schematic_from_spec,
    export_spice, generate_keyframes_json, import_spice, import_xschem, list_symbols_json,
    render_inline_widget_html, render_svg, route_schematic,
};

fn print_usage() {
    eprintln!(
        r#"schem — CMOS schematic grid layout engine, CLI, MCP server, and thin browser editor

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
  schem render <in.schematic.json> -o <output-prefix> [--hops] [--grid]
  schem export-spice <in.schematic.json> [-o out.sp]
  schem render-widget <spec-or-schematic.json> [-o out.html]
  schem symbols
  schem editor [workspace-dir] [--port 4176]
  schem mcp [workspace-dir]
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
        "render-widget" => cmd_render_widget(&args[1..]),
        "symbols" => cmd_symbols(),
        "editor" => cmd_editor(&args[1..]),
        "mcp" => cmd_mcp(&args[1..]),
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
    let mut out_prefix: Option<PathBuf> = None;
    let mut hops = false;
    let mut grid = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" if i + 1 < args.len() => {
                out_prefix = Some(PathBuf::from(&args[i + 1]));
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

    if let Some(prefix) = out_prefix {
        let svg_p = PathBuf::from(format!("{}.svg", prefix.display()));
        let kf_p = PathBuf::from(format!("{}.keyframes.json", prefix.display()));
        if let Some(p) = svg_p.parent()
            && !p.as_os_str().is_empty()
        {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::write(&svg_p, svg).map_err(|e| e.to_string())?;
        fs::write(&kf_p, serde_json::to_string_pretty(&kf).unwrap() + "\n")
            .map_err(|e| e.to_string())?;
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

fn cmd_render_widget(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Expected `<spec-or-schematic.json>`".into());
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
    let html = if let Ok(schem) = serde_json::from_str::<Schematic>(&text) {
        render_inline_widget_html(&schem, &Default::default())
    } else if let Ok(spec) = serde_json::from_str::<CompactCircuitSpec>(&text) {
        let schem = build_schematic_from_spec(&spec)?;
        render_inline_widget_html(&schem, &Default::default())
    } else {
        return Err("Input JSON is neither a valid Schematic nor a CompactCircuitSpec".into());
    };
    if let Some(p) = out {
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&p, html).map_err(|e| e.to_string())?;
        println!("Wrote widget {}", p.display());
    } else {
        print!("{html}");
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

fn cmd_editor(args: &[String]) -> Result<(), String> {
    let mut dir = env::current_dir().map_err(|e| e.to_string())?;
    let mut port = 4176u16;
    let mut i = 0;
    if !args.is_empty() && !args[0].starts_with('-') {
        dir = PathBuf::from(&args[0]);
        i = 1;
    }
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" if i + 1 < args.len() => {
                port = args[i + 1]
                    .parse()
                    .map_err(|_| "Invalid port".to_string())?;
                i += 2;
            }
            other => return Err(format!("Unknown arg `{other}`")),
        }
    }
    server::run_editor_server(dir, port)
}

fn cmd_mcp(args: &[String]) -> Result<(), String> {
    let dir = if !args.is_empty() && !args[0].starts_with('-') {
        PathBuf::from(&args[0])
    } else {
        env::current_dir().map_err(|e| e.to_string())?
    };
    mcp::run_mcp_server(dir)
}

#[cfg(test)]
mod parity_tests {
    use std::collections::BTreeSet;

    use schem_layout::{ComponentKind, MutationOp};
    use serde_json::{Value, json};

    use crate::mcp::{
        MCP_APP_MIME_TYPE, MCP_APP_RESOURCE_URI, MCP_TOOL_NAMES, McpSession, handle_mcp_request,
        mcp_tools_list,
    };
    use crate::server::HTTP_API_ROUTES;

    fn call(session: &mut McpSession, root: &std::path::Path, name: &str, args: Value) -> Value {
        let resp = handle_mcp_request(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                     "params": { "name": name, "arguments": args } }),
            root,
            session,
        )
        .unwrap();
        resp["result"].clone()
    }

    fn inverter_spec() -> Value {
        json!({
            "name": "MCP Inverter",
            "slug": "mcp-inv",
            "components": [
                { "id": "VDD", "kind": "vdd" },
                { "id": "GND", "kind": "gnd" },
                { "id": "Mp", "kind": "pmos" },
                { "id": "Mn", "kind": "nmos" },
                { "id": "Vin", "kind": "port" },
                { "id": "Vout", "kind": "port" }
            ],
            "nets": [
                { "name": "vdd", "pins": ["VDD.p", "Mp.s"] },
                { "name": "gnd", "pins": ["GND.p", "Mn.s"] },
                { "name": "x", "pins": ["Vin.p", "Mp.g", "Mn.g"] },
                { "name": "y", "pins": ["Mp.d", "Mn.d", "Vout.p"] }
            ],
            "probes": [ { "kind": "voltage", "target": "x" }, { "kind": "switch", "target": "Mn" } ]
        })
    }

    #[test]
    fn mcp_tools_stay_in_strict_parity_with_http_api_and_mutation_ops() {
        let tools = mcp_tools_list();
        let listed_names: BTreeSet<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(|v| v.as_str()))
            .collect();
        let expected_names: BTreeSet<&str> = MCP_TOOL_NAMES.iter().copied().collect();
        assert_eq!(listed_names, expected_names);

        for &(method, route) in HTTP_API_ROUTES {
            let mapped_tool = match (method, route) {
                ("GET", "/api/workspace") => None,
                ("GET", "/api/symbols") => Some("list_symbols"),
                ("POST", "/api/import-xschem") | ("POST", "/api/import-spice") => {
                    Some("import_circuit")
                }
                ("POST", "/api/new-schematic") | ("POST", "/api/render-spec") => {
                    Some("build_circuit")
                }
                ("POST", "/api/export-spice") => Some("export_spice"),
                ("POST", "/api/mutate") => Some("edit_circuit"),
                ("POST", "/api/autoplace") => Some("autoplace_circuit"),
                ("POST", "/api/undo") => Some("undo"),
                ("POST", "/api/redo") => Some("redo"),
                ("POST", "/api/save") => Some("export_gizmo"),
                ("GET", "/api/live") => None,
                ("GET", "/api/values") => Some("get_values"),
                ("POST", "/api/values") => Some("set_values"),
                ("GET", "/api/notes") => Some("get_notes"),
                ("POST", "/api/notes") => None,
                ("POST", "/api/notes/resolve") => Some("resolve_note"),
                (m, r) => panic!("Unmapped HTTP API route `{m} {r}`"),
            };
            if let Some(tool) = mapped_tool {
                assert!(listed_names.contains(tool), "missing MCP tool `{tool}`");
            }
        }

        let edit = tools.iter().find(|t| t["name"] == "edit_circuit").unwrap();
        let schema_ops: BTreeSet<&str> =
            edit["inputSchema"]["properties"]["actions"]["items"]["properties"]["op"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
        let all_ops: BTreeSet<&str> = MutationOp::ALL_OP_NAMES.iter().copied().collect();
        assert_eq!(schema_ops, all_ops);

        let show = tools.iter().find(|t| t["name"] == "show_circuit").unwrap();
        assert_eq!(show["_meta"]["ui"]["resourceUri"], MCP_APP_RESOURCE_URI);
    }

    #[test]
    fn mcp_jsonrpc_protocol_and_session_roundtrip() {
        let root = std::env::temp_dir().join("schem_mcp_parity_test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut s = McpSession::new();

        let init = handle_mcp_request(
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            &root,
            &mut s,
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "schem");
        let rlist = handle_mcp_request(
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }),
            &root,
            &mut s,
        )
        .unwrap();
        assert_eq!(
            rlist["result"]["resources"][0]["mimeType"],
            MCP_APP_MIME_TYPE
        );

        let syms = call(&mut s, &root, "list_symbols", json!({}));
        assert_eq!(
            syms["structuredContent"]["symbols"]
                .as_array()
                .unwrap()
                .len(),
            ComponentKind::ALL.len()
        );

        // build_circuit returns a compact summary (no SVG), with keys and inferred port sides
        let built = call(&mut s, &root, "build_circuit", inverter_spec());
        let sc = &built["structuredContent"];
        assert!(sc.get("svg").is_none());
        let keys: Vec<&str> = sc["keys"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|k| k.as_str())
            .collect();
        assert!(keys.contains(&"v(x)") && keys.contains(&"state(Mn:switch)"));
        let placement = sc["placement"].to_string();
        assert!(placement.contains("Vin port") && placement.contains("side=left"));
        assert!(placement.contains("Vout port") && placement.contains("side=right"));

        // edit_circuit: several actions are one undo step
        let edited = call(
            &mut s,
            &root,
            "edit_circuit",
            json!({ "actions": [
                { "op": "add_probe", "kind": { "type": "current", "comp_id": "Mp", "pin": "d" } },
                { "op": "set_locked", "id": "Mp", "locked": true }
            ] }),
        );
        let keys = edited["structuredContent"]["keys"].to_string();
        assert!(keys.contains("i(Mp:d)"));
        assert_eq!(edited["structuredContent"]["locked"], json!(["Mp"]));
        let undone = call(&mut s, &root, "undo", json!({}));
        assert!(
            !undone["structuredContent"]["keys"]
                .to_string()
                .contains("i(Mp:d)")
        );
        let redone = call(&mut s, &root, "redo", json!({}));
        assert!(
            redone["structuredContent"]["keys"]
                .to_string()
                .contains("i(Mp:d)")
        );

        // locked components survive auto-placement
        let cur = call(&mut s, &root, "get_circuit", json!({}));
        let mp = |v: &Value| {
            v["structuredContent"]["schematic"]["components"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == "Mp")
                .map(|c| (c["gx"].clone(), c["gy"].clone()))
                .unwrap()
        };
        let before = mp(&cur);
        call(&mut s, &root, "autoplace_circuit", json!({}));
        let after = mp(&call(&mut s, &root, "get_circuit", json!({})));
        assert_eq!(before, after);

        // render_svg bakes values into the file
        let r = call(
            &mut s,
            &root,
            "render_svg",
            json!({ "values": { "state(Mn:switch)": 1.0, "v(x)": 1.0 }, "path": "out/inv.svg" }),
        );
        let path = r["structuredContent"]["path"].as_str().unwrap().to_string();
        let svg_txt = std::fs::read_to_string(&path).unwrap();
        assert!(svg_txt.contains("rotate(0.00,"));
        assert_eq!(r["structuredContent"]["values"]["v(x)"], 1.0);
        let bad = call(
            &mut s,
            &root,
            "render_svg",
            json!({ "values": { "v(nope)": 1.0 } }),
        );
        assert_eq!(bad["structuredContent"]["unknown_keys"], json!(["v(nope)"]));

        // render_png returns an image when a converter is installed
        let png = call(
            &mut s,
            &root,
            "render_png",
            json!({ "reset_values": true, "width": 300 }),
        );
        if png["isError"] != true {
            assert_eq!(png["content"][0]["type"], "image");
            assert!(
                png["content"][0]["data"]
                    .as_str()
                    .unwrap()
                    .starts_with("iVBOR")
            );
        }

        // check_layout and show_circuit
        let chk = call(&mut s, &root, "check_layout", json!({}));
        assert!(chk["structuredContent"]["issues"].is_array());
        let shown = call(&mut s, &root, "show_circuit", json!({}));
        assert!(
            shown["structuredContent"]["svg"]
                .as_str()
                .unwrap()
                .contains("<svg")
        );

        // set_values + get_values share live session with browser editor
        let v_before = s.live.values_version();
        let sv = call(
            &mut s,
            &root,
            "set_values",
            json!({
                "values": { "v(x)": 1.0, "v(y)": 0.0, "v(bogus)": 0.5 },
                "preview": true,
                "caption": "Step 1: x high"
            }),
        );
        assert!(s.live.values_version() > v_before);
        assert_eq!(sv["structuredContent"]["preview_mode"], true);
        assert_eq!(sv["structuredContent"]["caption"], "Step 1: x high");
        assert_eq!(sv["structuredContent"]["unknown_keys"], json!(["v(bogus)"]));
        // Simulate user toggling a slider in the browser
        s.live
            .set_values([("v(y)".to_string(), 1.0)].into_iter().collect(), false);
        let gv = call(&mut s, &root, "get_values", json!({}));
        assert_eq!(gv["structuredContent"]["values"]["v(x)"], 1.0);
        assert_eq!(gv["structuredContent"]["values"]["v(y)"], 1.0);
        assert_eq!(gv["structuredContent"]["preview_mode"], true);

        // export_gizmo into a chosen folder
        let exported = call(&mut s, &root, "export_gizmo", json!({ "dir": "gizmos" }));
        assert_eq!(
            exported["structuredContent"]["saved"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert!(root.join("gizmos/mcp-inv.svg").is_file());
        assert!(root.join("gizmos/mcp-inv.keyframes.json").is_file());

        // module with per-side pin lists
        let m = call(
            &mut s,
            &root,
            "build_circuit",
            json!({
                "components": [
                    { "id": "U1", "kind": "module", "label": "DFF", "pins": { "left": ["D", "CLK"], "right": ["Q"] } },
                    { "id": "D", "kind": "port" }, { "id": "C", "kind": "port" }, { "id": "Q", "kind": "port" }
                ],
                "nets": [
                    { "name": "d", "pins": ["D.p", "U1.D"] },
                    { "name": "clk", "pins": ["C.p", "U1.CLK"] },
                    { "name": "q", "pins": ["U1.Q", "Q.p"] }
                ]
            }),
        );
        assert!(m["isError"] != true, "{m}");
        let typo = call(
            &mut s,
            &root,
            "build_circuit",
            json!({ "components": [ { "id": "U1", "kind": "module", "pins": { "left": ["A"] } } ],
                    "nets": [ { "name": "n", "pins": ["U1.B"] } ] }),
        );
        assert_eq!(typo["isError"], true);

        // import + export_spice to a file
        let imported = call(
            &mut s,
            &root,
            "import_circuit",
            json!({ "format": "spice", "slug": "rc-lp",
                    "content": "* RC lowpass\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1p\n.end\n" }),
        );
        assert_eq!(imported["structuredContent"]["action"], "imported");
        let sp = call(
            &mut s,
            &root,
            "export_spice",
            json!({ "path": "net/rc.sp" }),
        );
        assert!(
            sp["structuredContent"]["spice"]
                .as_str()
                .unwrap()
                .contains("R1")
        );
        assert!(root.join("net/rc.sp").is_file());

        let _ = std::fs::remove_dir_all(&root);
    }
}
