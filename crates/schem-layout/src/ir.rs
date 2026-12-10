use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GridPoint {
    pub x: i32,
    pub y: i32,
}

impl GridPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridSegment {
    pub a: GridPoint,
    pub b: GridPoint,
}

impl GridSegment {
    pub const fn new(a: GridPoint, b: GridPoint) -> Self {
        Self { a, b }
    }

    pub fn is_horizontal(&self) -> bool {
        self.a.y == self.b.y && self.a.x != self.b.x
    }

    pub fn is_vertical(&self) -> bool {
        self.a.x == self.b.x && self.a.y != self.b.y
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Nmos,
    Pmos,
    Nmos4,
    Pmos4,
    Npn,
    Pnp,
    Resistor,
    Capacitor,
    Inductor,
    Diode,
    Zener,
    Schottky,
    Led,
    VSource,
    SinVSource,
    PulseVSource,
    Battery,
    ISource,
    DepVSource,
    DepISource,
    Switch,
    TransmissionGate,
    OpAmp,
    DiffOpAmp,
    Comparator,
    Not,
    Buffer,
    Schmitt,
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Vdd,
    Gnd,
    Port,
    /// Generic rectangular module (subcircuit / functional block) with user-defined named pins
    /// on each side (`Component.block_pins`). Serialized as `"module"`; `"block"` is accepted on load.
    #[serde(alias = "block")]
    Module,
}

impl ComponentKind {
    pub fn is_mos(&self) -> bool {
        matches!(self, Self::Nmos | Self::Pmos | Self::Nmos4 | Self::Pmos4)
    }

    pub fn is_bjt(&self) -> bool {
        matches!(self, Self::Npn | Self::Pnp)
    }

    pub fn is_vsource_like(&self) -> bool {
        matches!(
            self,
            Self::VSource
                | Self::SinVSource
                | Self::PulseVSource
                | Self::Battery
                | Self::DepVSource
        )
    }

    pub fn is_isource_like(&self) -> bool {
        matches!(self, Self::ISource | Self::DepISource)
    }

    pub fn is_diode_like(&self) -> bool {
        matches!(self, Self::Diode | Self::Zener | Self::Schottky | Self::Led)
    }

    pub fn is_digital(&self) -> bool {
        matches!(
            self,
            Self::Comparator
                | Self::Not
                | Self::Buffer
                | Self::Schmitt
                | Self::And
                | Self::Nand
                | Self::Or
                | Self::Nor
                | Self::Xor
        )
    }

    pub fn is_supply(&self) -> bool {
        matches!(self, Self::Vdd | Self::Gnd)
    }

    pub fn is_port(&self) -> bool {
        matches!(self, Self::Port)
    }

    /// All supported `ComponentKind` variants (used by `list_symbols`, CLI schema, and MCP parity tests).
    pub const ALL: &'static [ComponentKind] = &[
        Self::Nmos,
        Self::Pmos,
        Self::Nmos4,
        Self::Pmos4,
        Self::Npn,
        Self::Pnp,
        Self::Resistor,
        Self::Capacitor,
        Self::Inductor,
        Self::Diode,
        Self::Zener,
        Self::Schottky,
        Self::Led,
        Self::VSource,
        Self::SinVSource,
        Self::PulseVSource,
        Self::Battery,
        Self::ISource,
        Self::DepVSource,
        Self::DepISource,
        Self::Switch,
        Self::TransmissionGate,
        Self::OpAmp,
        Self::DiffOpAmp,
        Self::Comparator,
        Self::Not,
        Self::Buffer,
        Self::Schmitt,
        Self::And,
        Self::Nand,
        Self::Or,
        Self::Nor,
        Self::Xor,
        Self::Vdd,
        Self::Gnd,
        Self::Port,
        Self::Module,
    ];

    /// Footprint width and height in half-cell grid units.
    /// Standard active/passive symbols occupy `2×2` so one symbol can sit staggered/centered
    /// next to two stacked symbols. Local supply/port markers sit on a single grid vertex (`0×0` footprint).
    pub fn footprint(&self) -> (i32, i32) {
        match self {
            Self::Vdd | Self::Gnd | Self::Port => (0, 0),
            Self::Module => (4, 2),
            _ => (2, 2),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortSide {
    #[default]
    Free,
    Top,
    Right,
    Bottom,
    Left,
}

/// Signal direction of an external port: drawn as a circle (none), a pentagon pointing into the
/// circuit (input) or a diamond (output).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortDir {
    #[default]
    None,
    #[serde(alias = "in")]
    Input,
    #[serde(alias = "out")]
    Output,
}

impl PortDir {
    pub fn is_none(&self) -> bool {
        *self == PortDir::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossingStyle {
    #[default]
    Straight,
    Hop,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PinRef {
    pub comp: String,
    pub pin: String,
}

impl PinRef {
    pub fn new(comp: impl Into<String>, pin: impl Into<String>) -> Self {
        Self {
            comp: comp.into(),
            pin: pin.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PinRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetRoute {
    /// Unit or orthogonal grid segments forming this net's routed tree.
    pub segments: Vec<GridSegment>,
}

/// A named pin on a [`ComponentKind::Module`] symbol.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockPin {
    pub name: String,
    #[serde(default)]
    pub side: PortSide,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    pub kind: ComponentKind,
    /// Top-left half-cell X coordinate (or vertex X for 0×0 markers like Vdd/Gnd/Port).
    pub gx: i32,
    /// Top-left half-cell Y coordinate (or vertex Y for 0×0 markers like Vdd/Gnd/Port).
    pub gy: i32,
    /// Clockwise 90° rotations (`0`, `1`, `2`, `3`).
    #[serde(default)]
    pub rot: u8,
    /// Horizontal mirror around component center.
    #[serde(default)]
    pub flip: bool,
    /// KaTeX/LaTeX source string for this component's label (e.g. `M_p`, `V_{\mathrm{in}}`).
    #[serde(default)]
    pub label_tex: String,
    /// Pinned label offset `[dx, dy]` in SVG pixels relative to the component anchor.
    /// `None` places the label at the default offset for this symbol + orientation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_offset: Option<[f32; 2]>,
    /// Optional boundary assignment for external ports (`Free`, `Top`, `Right`, `Bottom`, `Left`).
    #[serde(default)]
    pub port_side: PortSide,
    /// Input / output marking for ports (changes the symbol only).
    #[serde(default, skip_serializing_if = "PortDir::is_none")]
    pub port_dir: PortDir,
    /// Electrical / SPICE attributes (e.g. `W=2u`, `L=180n`, `value=0.9`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// User-configurable pins for [`ComponentKind::Module`] components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_pins: Vec<BlockPin>,
    /// Locked components keep their position, rotation and flip during auto-placement.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Module hierarchy: which expanded module this part is drawn in, and for modules their
    /// contents and expansion state.
    #[serde(default, skip_serializing_if = "Nesting::is_empty")]
    pub nest: Nesting,
}

/// Hierarchy state of a component (see `hier.rs`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Nesting {
    /// The expanded module this component sits inside (drawn within its frame).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Modules: contents drawn in place, inside a dashed frame.
    #[serde(default, skip_serializing_if = "is_false")]
    pub expanded: bool,
    /// Expanded modules: frame `[x0, y0, x1, y1]` in grid units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[i32; 4]>,
    /// Expanded modules: grid position of each module pin (on the frame).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pin_at: BTreeMap<String, GridPoint>,
    /// Collapsed modules: their contents, in coordinates relative to the frame origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<Box<SubCircuit>>,
}

impl Nesting {
    pub fn is_empty(&self) -> bool {
        self.parent.is_none()
            && !self.expanded
            && self.frame.is_none()
            && self.pin_at.is_empty()
            && self.sub.is_none()
    }
}

/// Contents of a collapsed module: its parts and nets (ports are the module pins) and the frame
/// size it expands to.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SubCircuit {
    pub components: Vec<Component>,
    pub nets: Vec<Net>,
    /// Frame `[width, height]` in grid units.
    pub size: [i32; 2],
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Component {
    /// Effective `(width, height)` footprint in half-cell grid units, accounting for dynamic
    /// [`ComponentKind::Module`] pin counts and 90° rotation.
    pub fn footprint(&self) -> (i32, i32) {
        // An expanded module is only a frame around its contents.
        if self.nest.expanded {
            return (0, 0);
        }
        if self.kind != ComponentKind::Module {
            return self.kind.footprint();
        }
        let mut n_l = 0i32;
        let mut n_r = 0i32;
        let mut n_t = 0i32;
        let mut n_b = 0i32;
        for p in &self.block_pins {
            match p.side {
                PortSide::Left | PortSide::Free => n_l += 1,
                PortSide::Right => n_r += 1,
                PortSide::Top => n_t += 1,
                PortSide::Bottom => n_b += 1,
            }
        }
        let bw = (n_t.max(n_b).max(1) * 2).max(4);
        let bh = (n_l.max(n_r).max(1) * 2).max(2);
        if self.rot % 2 == 1 {
            (bh, bw)
        } else {
            (bw, bh)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Net {
    pub id: String,
    pub name: String,
    /// Optional KaTeX label displayed on the net (e.g. `x`, `y`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_tex: Option<String>,
    pub pins: Vec<PinRef>,
    /// When `Some`, draws the net thicker with a diagonal bus marker on its first segment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<BusSpec>,
    /// User-dragged pin nodes ("Google Maps" waypoints) that force this net to route through them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<GridPoint>,
    /// Legacy full-route pin (kept optional for backward compatibility with older JSON files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_route: Option<NetRoute>,
    /// Legacy spelling of `draw: virtual` (still read; `draw_mode()` folds it in).
    #[serde(default, skip_serializing_if = "is_false")]
    pub label_only: bool,
    /// How the net is drawn: `auto` (the optimizer may cut it), `drawn` (always wired) or
    /// `virtual` (no wires: a labelled stub per pin, connectivity unchanged).
    #[serde(default, skip_serializing_if = "NetDraw::is_auto")]
    pub draw: NetDraw,
    /// Pin groups chosen by the cut optimizer for an `auto` net: each group is wired on its own
    /// and labelled with the net name. Empty = drawn whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Vec<PinRef>>,
}

/// Drawing mode of a net (see [`Net::draw`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetDraw {
    #[default]
    Auto,
    Drawn,
    #[serde(alias = "label_only")]
    Virtual,
}

impl NetDraw {
    pub fn is_auto(&self) -> bool {
        *self == NetDraw::Auto
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            NetDraw::Auto => "auto",
            NetDraw::Drawn => "drawn",
            NetDraw::Virtual => "virtual",
        }
    }
}

impl Net {
    /// Effective drawing mode (`label_only` counts as `virtual`).
    pub fn draw_mode(&self) -> NetDraw {
        if self.label_only {
            NetDraw::Virtual
        } else {
            self.draw
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProbeKind {
    /// Voltage probe on a net (also used when probing a MOSFET's gate voltage).
    Voltage { net_id: String },
    /// Current probe through a component pin (e.g. MOSFET `d`/`s` pin or any device pin).
    Current { comp_id: String, pin: String },
    /// Generalized component-owned visual state probe (e.g. MOSFET `"switch"` arm rotating 0..1,
    /// Capacitor `"charge"` plates, etc.) that selects that component's built-in keyframes.
    ComponentState { comp_id: String, state_id: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Probe {
    pub id: String,
    pub kind: ProbeKind,
    /// KaTeX label prefix (e.g. `V_x`, `I_{M_p}`).
    #[serde(default)]
    pub label_tex: String,
    /// Show copy-path glow/color (Voltage) or copy-path dashed flow animation (Current).
    #[serde(default = "default_true")]
    pub show_path_effect: bool,
    /// Show movable voltage label or current arrow-label badge.
    #[serde(default = "default_true")]
    pub show_label: bool,
    /// Pinned `[dx, dy]` offset in SVG pixels relative to the probe's anchor point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_offset: Option<[f32; 2]>,
    /// The values its drawing spans, in volts or amperes: `[low, high]` for a voltage (default
    /// `[0, options.supply_v]`), `[most negative, most positive]` for a current (default
    /// `[-1, 1]`). Its key (`v(net)`, `i(comp:pin)`) takes these values, as a simulation gives them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderOptions {
    #[serde(default)]
    pub crossing_style: CrossingStyle,
    /// Horizontally align local VDD symbols on a shared top row and local GND symbols on a shared bottom row.
    #[serde(default = "default_true")]
    pub align_local_supplies: bool,
    /// Pixels per half-cell grid unit (`2×2` symbol = `2 * cell_px`).
    #[serde(default = "default_cell_px")]
    pub cell_px: f32,
    /// Spacing between parallel unrelated wires traversing the same channel cell.
    #[serde(default = "default_track_pitch")]
    pub track_pitch_px: f32,
    /// Radius of bridge hops when `crossing_style == Hop`.
    #[serde(default = "default_hop_radius")]
    pub hop_radius_px: f32,
    /// Maximum number of unrelated parallel tracks per empty grid cell channel.
    #[serde(default = "default_channel_cap")]
    pub default_channel_cap: usize,
    /// Draw ports marked input/output as a pentagon/diamond (off: every port is a plain circle).
    #[serde(default = "default_true")]
    pub port_dir_symbols: bool,
    /// Weights of the net-cut optimizer.
    #[serde(default)]
    pub cut_weights: CutWeights,
    /// Weights of the auto-placer's cost function.
    #[serde(default)]
    pub place_weights: PlaceWeights,
    /// The supply voltage (V): a voltage probe's drawing spans 0 to this unless it has a `range`.
    #[serde(default = "default_supply_v")]
    pub supply_v: f32,
}

/// Terms of the auto-placer's cost (simulated annealing minimises their weighted sum).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaceWeights {
    /// Half-perimeter wire length per net part.
    pub wirelength: f32,
    /// Estimated crossings (pairs of net boxes crossing like a plus sign).
    pub crossing: f32,
    /// PMOS sitting level with or below an NMOS it shares a drain net with.
    pub pmos_above: f32,
    /// Horizontal offset between such a PMOS and NMOS (per cell).
    pub drain_align: f32,
    /// Series stack links (two channel terminals on one net): horizontal offset per cell.
    pub series_dx: f32,
    /// ... and vertical gap beyond one cell, per cell.
    pub series_dy: f32,
    /// Bounding-box area per cell².
    pub area: f32,
    /// Matched pairs (current mirror, differential pair) not in one row, per cell.
    pub pair_row: f32,
    /// Matched pair facing the wrong way (mirror gates should face each other, differential pair
    /// gates face outward), per device.
    pub pair_orient: f32,
    /// Matched pair spacing differing from 3 cells, per cell.
    pub pair_gap: f32,
    /// Stacked pairs (e.g. mirror load over differential pair) off a common axis, per cell.
    pub pair_axis: f32,
    /// Stacked pairs wired crosswise (left to right).
    pub pair_cross: f32,
    /// Tail device off its differential pair's axis, per cell.
    pub tail_center: f32,
    /// VDD-tied parts below the top row / ground-tied parts above the bottom row, per cell.
    pub supply_row: f32,
    /// Two pins of different nets on the same grid point.
    pub pin_clash: f32,
}

impl Default for PlaceWeights {
    fn default() -> Self {
        Self {
            wirelength: 1.4,
            crossing: 18.0,
            pmos_above: 24.0,
            drain_align: 2.5,
            series_dx: 3.0,
            series_dy: 1.5,
            area: 0.0,
            pair_row: 6.0,
            pair_orient: 6.0,
            pair_gap: 0.5,
            pair_axis: 6.0,
            pair_cross: 6.0,
            tail_center: 0.75,
            supply_row: 2.0,
            pin_clash: 20.0,
        }
    }
}

/// Penalties the net-cut optimizer trades off. A drawing scores
/// `crossing·crossings + cut·breaks + length·wire length + bend·bends` (a net drawn in k parts has
/// k-1 breaks); a cut is taken when it lowers the score by more than `min_gain`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CutWeights {
    /// Let auto-placement cut `auto` nets.
    pub auto_cut: bool,
    pub crossing: f32,
    /// Per break (a net drawn in k parts has k-1).
    pub cut: f32,
    /// Per grid cell of wire.
    pub length: f32,
    pub bend: f32,
    pub min_gain: f32,
}

impl Default for CutWeights {
    fn default() -> Self {
        Self {
            auto_cut: true,
            crossing: 1.0,
            cut: 1.5,
            length: 0.02,
            bend: 0.1,
            min_gain: 0.25,
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_supply_v() -> f32 {
    1.0
}
fn default_cell_px() -> f32 {
    30.0
}
fn default_track_pitch() -> f32 {
    6.5
}
fn default_hop_radius() -> f32 {
    5.5
}
fn default_channel_cap() -> usize {
    3
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            crossing_style: CrossingStyle::Straight,
            align_local_supplies: true,
            cell_px: default_cell_px(),
            track_pitch_px: default_track_pitch(),
            hop_radius_px: default_hop_radius(),
            default_channel_cap: default_channel_cap(),
            port_dir_symbols: true,
            cut_weights: CutWeights::default(),
            place_weights: PlaceWeights::default(),
            supply_v: default_supply_v(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schematic {
    pub name: String,
    pub slug: String,
    pub components: Vec<Component>,
    pub nets: Vec<Net>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<Probe>,
    #[serde(default)]
    pub options: RenderOptions,
    /// Annotations pinned to the drawing (notes for now: review notes from the user and
    /// explanations from Claude). Exported as overlay data in the keyframes; each has the keys
    /// `ann(<id>)` (visible) and, for notes, `ann(<id>):active` (bubble open).
    #[serde(default, alias = "notes", skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
}

/// An annotation pinned to a grid point of the drawing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    /// Overlay kind (`note`, `label`, ...; see gizmos `docs/annotations.md`).
    #[serde(default = "default_annotation_kind")]
    pub kind: String,
    pub gx: i32,
    pub gy: i32,
    pub text: String,
    /// Element the note is about (component / net / `comp.pin`), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// "user" (left in the editor) or "claude" (an annotation).
    #[serde(default = "default_note_author")]
    pub author: String,
    /// Default visibility; the `ann(<id>)` signal value overrides it (0 hidden, 1 shown).
    #[serde(default = "default_true")]
    pub visible: bool,
    /// Default open state of a note (bubble shown); `ann(<id>):active` overrides it.
    #[serde(default)]
    pub active: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

fn default_annotation_kind() -> String {
    "note".into()
}

fn default_note_author() -> String {
    "user".into()
}

impl Schematic {
    pub fn annotation(&self, id: u64) -> Option<&Annotation> {
        self.annotations.iter().find(|n| n.id == id)
    }

    pub fn annotation_mut(&mut self, id: u64) -> Option<&mut Annotation> {
        self.annotations.iter_mut().find(|n| n.id == id)
    }

    pub fn next_annotation_id(&self) -> u64 {
        self.annotations.iter().map(|n| n.id).max().unwrap_or(0) + 1
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    pub fn component_mut(&mut self, id: &str) -> Option<&mut Component> {
        self.components.iter_mut().find(|c| c.id == id)
    }

    pub fn net(&self, id: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.id == id)
    }

    pub fn net_mut(&mut self, id: &str) -> Option<&mut Net> {
        self.nets.iter_mut().find(|n| n.id == id)
    }

    pub fn probe_mut(&mut self, id: &str) -> Option<&mut Probe> {
        self.probes.iter_mut().find(|p| p.id == id)
    }

    /// Find the net connected to `(comp_id, pin)`.
    pub fn net_for_pin(&self, comp_id: &str, pin: &str) -> Option<&Net> {
        self.nets
            .iter()
            .find(|n| n.pins.iter().any(|pr| pr.comp == comp_id && pr.pin == pin))
    }

    /// Snap local VDD symbols to a common top row and local GND symbols to a common bottom row
    /// when `options.align_local_supplies` is enabled.
    pub fn apply_supply_alignment(&mut self) {
        if !self.options.align_local_supplies {
            return;
        }
        let min_vdd_y = self
            .components
            .iter()
            .filter(|c| c.kind == ComponentKind::Vdd)
            .map(|c| c.gy)
            .min();
        if let Some(y) = min_vdd_y {
            for c in &mut self.components {
                if c.kind == ComponentKind::Vdd && !c.locked {
                    c.gy = y;
                }
            }
        }
        let max_gnd_y = self
            .components
            .iter()
            .filter(|c| c.kind == ComponentKind::Gnd)
            .map(|c| c.gy)
            .max();
        if let Some(y) = max_gnd_y {
            for c in &mut self.components {
                if c.kind == ComponentKind::Gnd && !c.locked {
                    c.gy = y;
                }
            }
        }
    }

    /// Create an empty schematic ready for interactive editing.
    pub fn blank(slug: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            slug: slug.into(),
            components: Vec::new(),
            nets: Vec::new(),
            probes: Vec::new(),
            annotations: Vec::new(),
            options: RenderOptions::default(),
        }
    }

    /// Canonical starting test case: CMOS inverter
    /// `gnd -> V_in -> node x -> (M_p, M_n) -> node y`, with local `VDD` and `GND` symbols.
    /// `V_in` is placed staggered (`gy=4..6`) centered beside the stacked `M_p` (`gy=2..4`) and `M_n` (`gy=6..8`).
    pub fn inverter_example() -> Self {
        let mut mp_params = BTreeMap::new();
        mp_params.insert("W".into(), "2u".into());
        mp_params.insert("L".into(), "180n".into());

        let mut mn_params = BTreeMap::new();
        mn_params.insert("W".into(), "1u".into());
        mn_params.insert("L".into(), "180n".into());

        let mut vin_params = BTreeMap::new();
        vin_params.insert("value".into(), "0.9".into());

        Self {
            name: "CMOS Inverter".into(),
            slug: "cmos-inverter".into(),
            components: vec![
                Component {
                    id: "Vin".into(),
                    kind: ComponentKind::VSource,
                    gx: 2,
                    gy: 4,
                    rot: 0,
                    flip: false,
                    label_tex: r"V_{\mathrm{in}}".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: vin_params,
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "gnd_in".into(),
                    kind: ComponentKind::Gnd,
                    gx: 3,
                    gy: 9,
                    rot: 0,
                    flip: false,
                    label_tex: String::new(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "Mp".into(),
                    kind: ComponentKind::Pmos,
                    gx: 7,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: r"M_p".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: mp_params,
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "Mn".into(),
                    kind: ComponentKind::Nmos,
                    gx: 7,
                    gy: 6,
                    rot: 0,
                    flip: false,
                    label_tex: r"M_n".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: mn_params,
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "vdd_p".into(),
                    kind: ComponentKind::Vdd,
                    gx: 8,
                    gy: 1,
                    rot: 0,
                    flip: false,
                    label_tex: r"V_{\mathrm{DD}}".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "gnd_n".into(),
                    kind: ComponentKind::Gnd,
                    gx: 8,
                    gy: 9,
                    rot: 0,
                    flip: false,
                    label_tex: String::new(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "port_x".into(),
                    kind: ComponentKind::Port,
                    gx: 5,
                    gy: 5,
                    rot: 0,
                    flip: false,
                    label_tex: "x".into(),
                    label_offset: Some([0.0, 18.0]),
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "port_y".into(),
                    kind: ComponentKind::Port,
                    gx: 11,
                    gy: 5,
                    rot: 0,
                    flip: false,
                    label_tex: "y".into(),
                    label_offset: Some([18.0, 0.0]),
                    port_side: PortSide::Right,
                    port_dir: Default::default(),
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
            ],
            nets: vec![
                Net {
                    id: "n_gnd_in".into(),
                    name: "gnd_in".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("Vin", "n"), PinRef::new("gnd_in", "p")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_x".into(),
                    name: "x".into(),
                    label_tex: None,
                    pins: vec![
                        PinRef::new("Vin", "p"),
                        PinRef::new("port_x", "p"),
                        PinRef::new("Mp", "g"),
                        PinRef::new("Mn", "g"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_vdd".into(),
                    name: "vdd".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("vdd_p", "p"), PinRef::new("Mp", "s")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_y".into(),
                    name: "y".into(),
                    label_tex: Some("y".into()),
                    pins: vec![
                        PinRef::new("Mp", "d"),
                        PinRef::new("Mn", "d"),
                        PinRef::new("port_y", "p"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_gnd_n".into(),
                    name: "gnd_n".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("Mn", "s"), PinRef::new("gnd_n", "p")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
            ],
            probes: Vec::new(),
            annotations: Vec::new(),
            options: RenderOptions::default(),
        }
    }
}
