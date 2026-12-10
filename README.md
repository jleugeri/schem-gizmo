# cmos-gizmos (`schem`)

Rust schematic layout engine, CLI, infinite-canvas browser editor, and MCP server for CMOS/analog/digital schematics. Exports CircuiTikZ-styled gizmo views (`view.svg` + SPICE-keyed `keyframes.json`, for [`gizmos`](../gizmos)) as well as standard SPICE `.sp` netlists.

## Repository Layout

| Path | Role |
| :--- | :--- |
| `crates/schem-layout` | Core IR (`Schematic`, `Component`, `BlockPin`), occupancy grid, simulated-annealing auto-placer, orthogonal router, SPICE/xschem import & SPICE export, SVG + keyframes emitter, and `MutationOp` / `SessionHistory` API. |
| `crates/schem-wasm` | Browser WASM wrapper (`SchemSession`) over `schem-layout` for serverless editing and static hosting. |
| `crates/schem-cli` | `schem` binary: CLI subcommands, localhost HTTP editor server (`schem editor`), and stdio JSON-RPC 2.0 MCP server (`schem mcp`). |
| `web/` | The browser editor: a module (`web/editor/schem.js`) whose views (the canvas, and the sidebar's selection, probes, nets and components) a host mounts, so Gizmo Studio shows them in its own page; `schem-editor.html` mounts them all. Shared `keyframe-runtime.js` and bundled KaTeX assets (`web/katex/`). |
| `crates/schem-gizmo` | schem for gizmo packages (gizmos' `docs/packages.md`): the type `schem/schematic@1`, the component `SchemDrawing` (a schematic that draws a gizmo's keyed SVG view, adaptor `schem/keyed-svg@1`), the package `circuit-fsm` (feature `packages`: a schematic driven by a state machine, with a control bar), and, with feature `editor`, this repository's web editor (`web/`) embedded for Studio, with `SchemSession` compiled into Studio's module. gizmos' Studio includes it (by git), so Studio is where it is used online. |
| `scripts/` | `build-web.sh` (builds and `wasm-opt`-optimizes `schem-wasm` into `web/pkg/`) |
| `symbols/` | CircuiTikZ vector symbol library (`circuitikz_common.svg`). |
| `circuits/` | Saved `.schematic.json` project files and example `.sch` input. |
| `assets/` | Exported gizmo view folders: `assets/<slug>/view.svg` + `keyframes.json`. |

## Install

```bash
cargo install --path crates/schem-cli
```

## Interactive Editor

```bash
schem editor [workspace-dir] [--port 4176]
```

Open `http://127.0.0.1:4176/` in a browser:

- **Files (`File ▾`)**: Create a blank schematic, open/save `.schematic.json` project files (layout, netlist, and probes) + export a gizmo view folder (tight-bounding-box `view.svg` + `keyframes.json`), import `.sp`/`.cir`/`.sch`, or export a SPICE `.sp` netlist.
- **Infinite Canvas**: Pan by dragging empty background (or wheel / Space+drag), zoom with `Ctrl/Cmd+wheel` or the floating bottom-right zoom controls.
- **Place & Edit (`+ Add ▾`)**: Place transistors, passives, sources, logic gates, ports, supplies, or configurable `Module` boxes (pins per side); hover a part and click its padlock to lock it against Auto-Place; drag ghosts snap to unoccupied grid cells; edit `W`/`L`/`value`/`model` parameters and custom block pins in the sidebar.
- **Wiring & Auto-Connect**: Click any unselected pin to enter Wire Mode (`W`) with orthogonal/hopping preview (`Crossings: Hop`), or overlap two pins when placing/moving to auto-connect them. Press `Esc` to cancel any active menu, drag, placement, wire, or selection.

### Standalone Browser Mode (WASM) & Gizmo Studio Handoff

The same editor frontend also runs 100% client-side in WebAssembly (with no `schem` server process). Online, it is part of [Gizmo Studio](https://jleugeri.github.io/gizmo-studio/studio.html) (the editor of `schem/schematic@1` blocks, e.g. in the **Circuit state machine** package); it is not hosted on its own. Locally:

```bash
./scripts/build-web.sh
uv run python -m http.server 8001 --directory web
```

Open `http://127.0.0.1:8001/schem-editor.html?mode=wasm` (the `?mode=wasm` flag skips the `/api/symbols` probe):

| Feature | Local (`schem editor` / `schem mcp`) | Standalone WASM (`?mode=wasm`) |
| :--- | :--- | :--- |
| Placement, routing, auto-place, undo/redo, Pure Preview | Yes | Yes (in-memory `SchemSession`) |
| Open / Save | Reads & writes repo files on disk | `File ▾ → Open Local Schematic (.json)…` / browser downloads + `localStorage` draft |
| MCP live sync & annotations (`schem mcp`) | Yes | Not available (browser-only) |

To animate or publish your schematic (sliders via `keyframe-inspector`, protocol state machines via `fsm`, or SPICE waveform playback via `trace-player`), click **Open in Studio →** in the topbar. It opens [Gizmo Studio](https://jleugeri.github.io/gizmo-studio/studio.html) with the schematic as a new `keyframe-inspector` instance whose drawing Studio generates from it (adaptor `schem/keyed-svg@1`), so the circuit stays editable there in this editor (pass `?studio=http://127.0.0.1:4174/studio.html` to target a local Studio). For a plain static diagram, use `File ▾ → Save Schematic & Export SVG` or `schem render`.

In Studio, the schematic is the instance's `/schematics/schema` block, edited by this editor inside Studio's page: the canvas is a tab next to **Preview**, and the selection, probes, nets and components are boxes in Studio's sidebar; every edit regenerates the drawing. In a gizmo repository, `gizmo generate` does the same from `instance.json`.

## CLI Reference

```bash
schem init-inverter [-o circuits/inverter.schematic.json]
schem import <input.sch|input.sp> [--xschem|--spice] [--slug <slug>] [--name <title>] [-o out.schematic.json]
schem autoplace <in.schematic.json> [-o out.schematic.json]
schem route <in.schematic.json> [--hops]
schem check <in.schematic.json>          # layout issues as JSON, exit 1 on errors
schem cut <in.schematic.json> [-o out.json] # let the optimizer cut auto nets into labelled parts
schem bench bench/ [--weights w.json] [--render out/] [--tune rounds]  # auto-place vs. textbook references
schem build <spec.json> [-o out.schematic.json]   # compact spec (as for build_circuit) → placed schematic
schem edit <in.schematic.json> '<op or [ops]>' [-o out]  # apply edit ops, e.g. {"op":"expand_module","id":"U1"}
schem render <in.schematic.json> [-o <view-dir>] [--hops] [--grid]   # -o writes view.svg + keyframes.json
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

Stdio JSON-RPC 2.0 server. One schematic session per server; results are compact JSON summaries (counts, grid bbox, placement lines, layout issues, keys, history), never the full SVG.

| Tool | Purpose |
| --- | --- |
| `list_symbols` | Symbol kinds, pins, footprints (incl. `module`). |
| `build_circuit` | Start a session from a compact spec. Components without `gx`/`gy` are auto-placed around the placed (held) ones; inputs go left, outputs right, VDD/GND get local symbols. `module` components take `pins: {left, right, top, bottom}`; any component may set `locked: true`. |
| `import_circuit` | Start a session from xschem `.sch`, SPICE `.sp` or a saved `.schematic.json` (`format: json`). |
| `edit_circuit` | Apply an `actions` array (`move`, `add_comp`, `set_locked`, `set_module_pins`, `set_net_draw`, `set_cut_weights`, `optimize_cuts`, `set_port_dir`, `set_label_side`, …) as one undo step. |
| `autoplace_circuit` | Re-place everything not locked (optional `hold` list). |
| `undo` / `redo` | Session history. |
| `get_circuit` | Full schematic JSON (`include_routing` for wires). |
| `check_layout` | Lint: unwired pins, overlapping parts, supply/port symbols on top of each other or on foreign pins, wires of different nets touching on one line, clipped/overlapping labels, labels on wires, near-parallel wires of different nets, wires running through a symbol body, pins entered from behind, crossings. |
| `get_routes` | Per-net wire polylines in grid coordinates with length, bends and crossings, worst first (`nets`, `limit`). |
| `inspect_point` | What is at grid point(s): bodies, pins (with nets), wires, labels. |
| `get_labels` | Every placed label with centre and half-size in grid units and its px offset. |
| `open_editor` | Host the browser editor on this MCP session (default port 4177): both sides share one circuit, signal values, preview mode, and undo history live. Pass `preview: true` for Pure Preview mode. |
| `get_values` / `set_values` | Read or update live signal levels (`v(net)`, `state(...)`, `i(...)`), `preview`, and walkthrough `caption` in the open editor without sending SVG/HTML payloads. |
| `get_annotations` / `resolve_annotation` | Review notes the user dropped with the editor's Annotate tool (N), and replying to them. |
| `add_annotation` / `clear_annotations` | Pin notes / labels to the circuit (inline `$...$` TeX). Exported as overlay data in the gizmo keyframes, keyed `ann(<id>)` and `ann(<id>):active`, so steps can show and open them (gizmos `docs/annotations.md`). |
| `render_png` | PNG returned as an image (and written to `path`, default `renders/<slug>.png`); `values` bake key values (e.g. `{"v(F)":1}`) into the picture. |
| `render_svg` | Same, as SVG file (`inline: true` to return the text). |
| `export_gizmo` | Write a gizmo view folder, `view.svg` + `keyframes.json` (default `assets/<slug>/`; `dir` names the folder, e.g. a gizmo project's `instances/<slug>/views/<slot>`). |
| `export_spice` | Write the SPICE netlist (optional `path`). |

Ports take `dir`: `input` draws a pentagon whose tip sits on the pin and points into the circuit, `output` a diamond, `none` (default) the plain circle; `set_port_dir` changes it and `port_symbols: false` / `set_port_symbols` turns the shapes off. Ports with a `port_side` sit on that edge of the drawing (free ports get one on auto-place: inputs left, outputs right).

Nets have a drawing mode, `draw`: `auto` (default), `drawn` (always one wire) or `virtual` (no wires, a labelled stub per pin; `label_only: true` is the same). After auto-placement, `auto` nets may be **cut** into parts that are wired separately; every part of a cut net carries the net label (on its longest straight run, or on a stub for a lone pin; parts holding a port or supply symbol are named by it). The cut optimizer (`crates/schem-layout/src/routing/cuts.rs`) scores a drawing as `crossing·crossings + cut·breaks + length·cells + bend·bends` (a net in k parts has k−1 breaks), builds candidates by dropping the 1–3 longest edges of the net's pin spanning tree (or cutting every pin apart), re-routes each and greedily applies the best one while the score drops by more than `min_gain`. Nets with waypoints, locked routes or bus marks are never cut. Weights live in `options.cut_weights` (`set_cut_weights`, the editor's ⚙ Optimizer menu on the Nets header); `optimize_cuts` or `schem cut <file>` re-runs it.

Auto-placement is simulated annealing over a weighted cost (`options.place_weights`, `PlaceWeights` in `ir.rs`): wirelength, crossings, PMOS above NMOS, drain alignment, series stacks, plus recognised device structures — current mirrors (gates facing each other), differential pairs (gates outward, tail centred below), parallel pairs (NAND pull-up / NOR pull-down side by side), stacked pairs sharing an axis, VDD/GND-tied parts on the top/bottom row, and no two pins of different nets on one point. Logic gates and amplifiers are never mirrored, so signals flow left to right. Set the weights with `set_place_weights {weights:{...}, reset?}` or the ⚙ Optimizer menu. The defaults were tuned with `schem bench` against hand-drawn textbook layouts in `bench/` (inverter, NAND/NOR, mirrors, diff pair, 5T OTA, Miller OTA, CS amp, follower, SR latch, TG mux): it scores each auto-placement by relative position and orientation of device pairs versus the reference, and `--tune` runs a coordinate search over the weights. Wires never pass through a MOS gate/channel.

**Nested modules.** A `module` can hold a circuit (`contents` in the compact spec: `{components, nets}`; its ports become the module pins, inner ids get the prefix `Module/`). Collapsed, it is a box with pins and its contents are stored in the component (`nest.sub`). `expand_module` (or double-click in the editor) draws the contents in place inside a dashed frame, pushing neighbouring parts aside; every module pin becomes a boundary port on the frame where the outer and the inner wire meet. While expanded, nested parts are ordinary parts of the drawing (`nest.parent` names their module) and the hierarchy follows the geometry after every edit (`hier.rs`, `sync`): a part belongs to the innermost frame its centre lies in, so moving or adding parts into/out of a frame moves them into/out of the module; a net that crosses a frame is split there into an inner and an outer net joined by a module pin on the side facing the outside (direction from what drives it; VDD/GND nets get a local supply symbol instead of a pin). Boundary ports line up with what they connect to unless dragged (then they stay, on the nearest side). Expanded modules wired to each other across facing sides are slid along that side on expand and auto-place so the wire between them runs straight (`locked` modules stay). Wires cross a frame only at its ports. `collapse_module` folds it back, `fit_module` shrinks the frame, `autoplace_module` places the contents on their own; top-level auto-placement keeps expanded modules rigid and outside parts off their frames. SPICE export writes one `.subckt` per module with contents (nested ones too).

The wire router lives in `crates/schem-layout/src/routing/`: `WireRouter` is the engine interface (grid bounds + edge rules + one task per set of terminals in, edges per task out), `NegotiatedAStar` the default engine, `fragments.rs` decides what is wired together; `router.rs` only builds the tasks and assembles pixel geometry, so a new engine can be dropped in without touching placement, rendering or the editor.

Nets can be `label_only` (with an optional TeX `label`): no wires, each pin gets a short stub with the net label; free ports on such a net are wired straight to their nearest pin, edge ports are not (their symbol and name at the edge stand in, like a split net). Use it for clocks and enables shared by many parts. Labels are TeX everywhere: KaTeX in the editor, and a built-in converter (sub/superscripts, `\mathrm`, `\overline`, Greek) for SVG/PNG and the viewer widgets.

Summaries list pin positions per part (`Ma nmos @(12,6) | g(12,7) d(13,6) s(13,8)`) and a `server` block with version, build time and `stale: true` when the installed binary is newer than the running process (reconnect then). Grid renders carry gx/gy axis numbers.

The editor shows layout issues as circles on the schematic plus a list, the grid coordinate and pin/net under the cursor in the footer, and a "Labels only" toggle in the net inspector.

Values set via `values` persist in the session until `reset_values`; they only affect previews, the exported gizmo stays state-free (the driver page sets keys at runtime).

## Development

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```
