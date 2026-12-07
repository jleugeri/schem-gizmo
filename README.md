# cmos-gizmos (`schem`)

Rust schematic layout engine, CLI, infinite-canvas browser editor, and MCP server for CMOS/analog/digital schematics. Exports CircuiTikZ-styled SVGs + SPICE-keyed `*.keyframes.json` assets (for [`gizmos`](../gizmos)) as well as standard SPICE `.sp` netlists.

## Repository Layout

| Path | Role |
| :--- | :--- |
| `crates/schem-layout` | Core IR (`Schematic`, `Component`, `BlockPin`), occupancy grid, simulated-annealing auto-placer, orthogonal router, SPICE/xschem import & SPICE export, SVG + keyframes emitter, and `MutationOp` / `SessionHistory` API. |
| `crates/schem-cli` | `schem` binary: CLI subcommands, localhost HTTP editor server (`schem editor`), and stdio JSON-RPC 2.0 MCP server (`schem mcp`). |
| `web/` | Single-page browser editor (`schem-editor.html`) with bundled KaTeX assets (`web/katex/`). |
| `symbols/` | CircuiTikZ vector symbol library (`circuitikz_common.svg`). |
| `circuits/` | Saved `.schematic.json` project files and example `.sch` input. |
| `assets/` | Rendered `.svg` and `.keyframes.json` outputs. |

## Install

```bash
cargo install --path crates/schem-cli
```

## Interactive Editor

```bash
schem editor [workspace-dir] [--port 4176]
```

Open `http://127.0.0.1:4176/` in a browser:

- **Files (`File ▾`)**: Create a blank schematic, open/save `.schematic.json` project files (layout, netlist, and probes) + export tight-bounding-box `.svg` + `.keyframes.json`, import `.sp`/`.cir`/`.sch`, or export a SPICE `.sp` netlist.
- **Infinite Canvas**: Pan by dragging empty background (or wheel / Space+drag), zoom with `Ctrl/Cmd+wheel` or the floating bottom-right zoom controls.
- **Place & Edit (`+ Add ▾`)**: Place transistors, passives, sources, logic gates, ports, supplies, or configurable `Module` boxes (pins per side); hover a part and click its padlock to lock it against Auto-Place; drag ghosts snap to unoccupied grid cells; edit `W`/`L`/`value`/`model` parameters and custom block pins in the sidebar.
- **Wiring & Auto-Connect**: Click any unselected pin to enter Wire Mode (`W`) with orthogonal/hopping preview (`Crossings: Hop`), or overlap two pins when placing/moving to auto-connect them. Press `Esc` to cancel any active menu, drag, placement, wire, or selection.

## CLI Reference

```bash
schem init-inverter [-o circuits/inverter.schematic.json]
schem import <input.sch|input.sp> [--xschem|--spice] [--slug <slug>] [--name <title>] [-o out.schematic.json]
schem autoplace <in.schematic.json> [-o out.schematic.json]
schem route <in.schematic.json> [--hops]
schem render <in.schematic.json> -o <output-prefix> [--hops] [--grid]
schem export-spice <in.schematic.json> [-o out.sp]
schem render-widget <spec-or-schematic.json> [-o out.html]
schem symbols
schem editor [workspace-dir] [--port 4176]
schem mcp [workspace-dir]
```

## MCP Server

```bash
schem mcp [workspace-dir]
```

Stdio JSON-RPC 2.0 server (with `ui://schem/viewer.html` MCP App support). One schematic session per server; results are compact JSON summaries (counts, grid bbox, placement lines, layout issues, keys, history), never the full SVG.

| Tool | Purpose |
| --- | --- |
| `list_symbols` | Symbol kinds, pins, footprints (incl. `module`). |
| `build_circuit` | Start a session from a compact spec. Components without `gx`/`gy` are auto-placed around the placed (held) ones; inputs go left, outputs right, VDD/GND get local symbols. `module` components take `pins: {left, right, top, bottom}`; any component may set `locked: true`. |
| `import_circuit` | Start a session from xschem `.sch` / SPICE `.sp` / schematic JSON. |
| `edit_circuit` | Apply an `actions` array (`move`, `add_comp`, `set_locked`, `set_module_pins`, …) as one undo step. |
| `autoplace_circuit` | Re-place everything not locked (optional `hold` list). |
| `undo` / `redo` | Session history. |
| `get_circuit` | Full schematic JSON (`include_routing` for wires). |
| `check_layout` | Lint: unwired pins, overlaps, clipped/overlapping labels, labels on wires, near-parallel wires of different nets, crossings. |
| `render_png` | PNG returned as an image (and written to `path`, default `renders/<slug>.png`); `values` bake key values (e.g. `{"v(F)":1}`) into the picture. |
| `render_svg` | Same, as SVG file (`inline: true` to return the text). |
| `show_circuit` | Interactive viewer widget (MCP App). |
| `export_gizmo` | Write `.svg` + `.keyframes.json` (optional `dir`). |
| `export_spice` | Write the SPICE netlist (optional `path`). |

Values set via `values` persist in the session until `reset_values`; they only affect previews, the exported gizmo stays state-free (the driver page sets keys at runtime).

## Development

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```
