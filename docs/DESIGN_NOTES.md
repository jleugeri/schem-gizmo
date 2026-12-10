# schem — design notes and handoff (2026-12-08)

State of the `schem` tool (`~/Projects/cmos-gizmos`, Rust workspace: `crates/schem-layout` core,
`crates/schem-cli` CLI on files, `crates/schem-gizmo` the editor and agents' tools for Gizmo
Studio). Update (2026-12-10): schem-cli's editor server, its standalone page and its MCP server
are gone; the editor runs in Studio and agents use `gizmo mcp` with schem-gizmo's tools. Sections
below about the MCP server and the live editor session describe how it was. Tests:
`cargo test`, `cargo clippy --all-targets` is clean. README.md documents user-facing behaviour; this file records *why*.

For each area: what was considered, pros/cons, and what we settled on.

---

## 1. Net drawing modes and net cutting

**Settled:** `Net.draw: auto | drawn | virtual` (`label_only: true` is the legacy spelling of
`virtual`). `auto` nets may be cut by the optimizer into parts (`Net.cuts`: groups of pins), each
wired separately and labelled with the net name (on its longest straight run; a lone pin gets a
short stub + label). Parts containing a port or supply symbol are named by it and get no label.
Unlabelled nets take the label of a port on them.

| Option | Pros | Cons |
|---|---|---|
| Boolean `label_only` only (old) | simple | no middle ground; long nets either full spaghetti or all stubs |
| Per-net mode + optimizer cuts (chosen) | user can lock a net as drawn/virtual; optimizer only touches `auto` | cuts must be invalidated whenever placement changes (auto-place clears them) |

**Cut heuristic** (`routing/cuts.rs`): score = `crossing·crossings + cut·breaks + length·cells +
bend·bends` (breaks = parts − 1; defaults 1 / 1.5 / 0.02 / 0.1, `min_gain` 0.25). Candidates per net:
drop the 1–3 longest edges of the pin MST, cut fully, or uncut; only "troubled" nets (crossings, or
long/bendy), top 8, greedy up to 8 rounds; each candidate is actually re-routed.
- First version charged per *label* → never cut anything; switched to per *break*.
- Pros: never makes the drawing worse (tested), cheap enough, explainable.
- Cons: re-routing per candidate is the cost driver; no "wire through symbol" term (the gate
  blocking below made it unnecessary so far). Nets with waypoints, pinned routes or bus marks are
  never cut.

## 2. Router factoring

**Settled:** `crates/schem-layout/src/routing/`: `WireRouter` trait
(`RoutingProblem{bounds, policies, default_cap, tasks}` → `RoutingSolution{edges per task,
overflow}`), `NegotiatedAStar` default engine, `fragments.rs` decides which pins are wired
together. `router.rs` only builds tasks and turns edges into geometry, stubs, labels.
- Pros: an engine can be swapped/iterated without touching placement, rendering, editor.
- Cons: geometric rules are injected as an edge-policy map (`Blocked`, `Open(cap)`,
  `ConditionalNet(net)`) built in three places: `symbols::build_edge_policies` (bodies; MOS gate
  edges blocked for *all* nets so no wire passes through a channel), `symbols::port_entry_policies`
  (input ports only exit the way their arrow points), `hier::frame_policies` (module frames).

## 3. Ports

**Settled:** `Component.port_dir: none | input | output`. Input = pentagon pointing into the
circuit with a short lead (0.3 cell) from the pin, wireable only from its tip side; output =
diamond; none = circle. `port_symbols: false` turns shapes off. Ports with `port_side` sit on a
drawing edge; on a `virtual` net an edge port is left unwired (symbol + name stand in).
`straighten_ports` (runs after auto-place, also an edit op) slides ports along their side onto the
row/column of the nearest connected pin if the run is free (max 16 cells, ≥2 rows between ports).

## 4. Auto-placement and the benchmark

**Settled:** simulated annealing (translate ±2, flip MOS/BJT only, rotate passives, swap),
cost recomputed fully each step: HPWL per fragment, bbox-crossing estimate (O(nets²)), PMOS above,
drain alignment, series stacks, plus recognised structures (`placer.rs::Topo`): mirrors (gates
face each other), diff pairs (gates outward, tail centred), parallel pairs (NAND pull-up/NOR
pull-down side by side, same orientation), stacked-pair axis, VDD/GND rows, pin clash. Logic
gates and amps are never mirrored (signal flow left→right). Weights in `options.place_weights`
(`set_place_weights {weights, reset}`, editor ⚙ Optimizer menu).

Tuning: `bench/*.json` = 12 hand-drawn textbook references; `schem bench bench/ [--tune N]
[--render dir]` scores auto vs reference (pairwise relative position 75 % + orientation 25 %,
minus crossings/errors). Defaults tuned 0.60 → 0.95. `area` weight is 0 (any area penalty
squashed mirrors/OTAs). Re-run the bench after any placer change.
- Known metric flaw: swapping symmetric inputs (A/B in NAND/NOR) counts as a difference, so those
  score ~0.6 although the drawings are textbook.
- Scaling cons: full cost per step; big circuits would need incremental cost and real crossing
  counts.

## 5. Nested modules (latest work)

Goal (user): expand a module to full size showing its contents in a dashed frame; nested parts
behave like top-level parts; moving/adding parts into or out of a frame moves them into or out of
the module; wires crossing the frame become module pins on that side.

### Data model — two options considered

| | (a) Hierarchical storage + derived flat *view* | (b) Inline on expand (**chosen**) |
|---|---|---|
| Idea | contents always in the module; router/render/lint/editor work on a computed flat view | expanded contents live in the normal flat lists (absolute coords, `nest.parent`); collapsed contents stored in `nest.sub` (local coords) |
| Pros | clean source of truth, multiple instances could share a definition | every existing consumer (router, placer, lint, inspect, editor, MCP ops) works unchanged; ids are real |
| Cons | every consumer and every editor id needs translation; edits on the view must be mapped back | expand/collapse mutate the circuit; each module owns its own copy of contents (no shared definitions/instances yet) |

### Boundary between inner and outer nets — options

- Merge outer + inner into one net with cut groups through the port: rejected (collapse must split
  again; the cut optimizer clears/rebuilds cuts).
- **Chosen:** keep two nets. Each module pin `M.pin` has a boundary port component `M/pin`
  (kind port, `nest.parent = M`) at the *same grid point* (`nest.pin_at`). Outer net ends on
  `M.pin`, inner net on the port. Router: at that point the inward edge is `ConditionalNet(inner)`,
  outward `ConditionalNet(outer)`; all other frame-crossing edges and edges along the frame are
  blocked. Lint (marker-on-pin, wires_overlap) and auto-connect exempt these pairs.

### Frame and membership — options

- Frame auto-fitted to members after every edit: rejected (a part could never be dragged out; refit
  can swallow neighbours in a cascade).
- **Chosen:** explicit stored frame `nest.frame`; a part belongs to the innermost expanded frame its
  centre lies strictly inside. `fit_module` shrink-wraps on demand; expand sizes it from contents.

### `hier::sync` (runs after every `apply_mutation`)
1. Drop parents of modules that are gone/collapsed; reassign parents by frame.
2. Split nets crossing a frame (deepest module first): reuse a boundary port already on the net,
   else create pin + port on the side facing the outside pins (dir: input if driven from outside,
   output if from inside). The outer part joins the existing outer net of that pin if any.
   VDD/GND nets get a local supply symbol on the side lacking one instead of a pin; a side left
   with only supply symbols drops them.
3. Ensure every block pin has a port and vice versa; place ports on their side, innermost module
   first, aligned with their nearest inner (then outer) partner, ≥2 apart; a port dragged by the
   user is locked and stays.

Other behaviour: moving an expanded module moves its subtree; removing a module removes its
contents; removing a boundary port removes that pin; renaming a module renames everything under
the `M/` prefix. Expand pushes overlapping neighbours right/down and grows enclosing frames.
Top-level auto-place keeps expanded modules rigid, keeps others off frames (`evict_from_frames`),
then straightens ports. `autoplace_module` places contents on their own. SPICE export collapses a
copy and writes one `.subckt` per module with contents (nested too).

Compact spec: a `module` takes `contents: {components, nets}` (its ports = module pins, inner ids
prefixed `M/`) and `expanded: true`. Ops: `expand_module`, `collapse_module`, `fit_module`,
`autoplace_module`. Editor: double-click a module, or Expand/Fit/Auto-place-inside buttons in the
module inspector. CLI: `schem build spec.json -o x.schematic.json`, `schem edit file '<op json>'`.
Demo: `circuits/nested_modules_demo.schematic.json`.

### Aligning chained modules (`hier::align_modules`)
Boundary ports line up with their *inner* partner, so `U1.y` (drain row) and `U2.a` (gate row)
sat on different rows and the wire between two expanded modules jogged. Options: (a) let one port
follow the outer partner instead (moves the jog inside the frame), (b) shift a whole module along
the shared side (**chosen**: no jog anywhere, frames end up staggered). Sibling expanded modules
wired across facing sides (right→left, bottom→top) are visited left to right / top to bottom; the
first of each connected group stays, the others slide so the pins meet, only onto free space and
inside the parent frame; `locked` modules never move. Runs after `expand_module`, after the
spec's `expanded: true` expansion in build, and in auto-place (after `place_parts`) — not in
`sync`, so it never fights a frame the user dragged. Only module↔module links count; a plain part
between two modules is still aligned only by the placer.

### Open questions / known gaps
- A pin whose inner side no longer connects to anything is kept (lint: single-pin net) rather than
  pruned — chosen so temporary edits don't lose pins; revisit if annoying.
- No shared module definitions: two instances of "inv" are independent copies.
- Frame does not grow when a member is dragged onto its edge (use Fit frame).
- Collapsed module label sits on the box (pre-existing lint warning `label_overlaps_symbol`).
- Editor: frame dragging uses the generic ghost; boundary-port dragging untested in the UI.

## 6. Other context
- MCP tool schemas: Claude's client caches tool descriptions per conversation; a resumed
  conversation keeps showing old ones even after the server restarted (calls still validate
  against the live list). Start a fresh conversation after schema changes.
- Scan-token cell (cerebellum_hardware project): redrawn with port dirs and straight inputs;
  `analog/out/scan_token_cell_schem.png` + `analog/out/scan_token_cell.schematic.json`.
- User preferences: use the schem tool often for schematics; prefers driver pages over presets
  in the tool; don't commit cmos-gizmos.
