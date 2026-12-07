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
    /// Electrical / SPICE attributes (e.g. `W=2u`, `L=180n`, `value=0.9`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// User-configurable pins for [`ComponentKind::Module`] components.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_pins: Vec<BlockPin>,
    /// Locked components keep their position, rotation and flip during auto-placement.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Component {
    /// Effective `(width, height)` footprint in half-cell grid units, accounting for dynamic
    /// [`ComponentKind::Module`] pin counts and 90° rotation.
    pub fn footprint(&self) -> (i32, i32) {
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
}

fn default_true() -> bool {
    true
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
}

impl Schematic {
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
                    params: vin_params,
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: mp_params,
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: mn_params,
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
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
                    params: BTreeMap::new(),
                    block_pins: Vec::new(),
                    locked: false,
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
                },
                Net {
                    id: "n_x".into(),
                    name: "x".into(),
                    label_tex: Some("x".into()),
                    pins: vec![
                        PinRef::new("Vin", "p"),
                        PinRef::new("port_x", "p"),
                        PinRef::new("Mp", "g"),
                        PinRef::new("Mn", "g"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                },
                Net {
                    id: "n_vdd".into(),
                    name: "vdd".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("vdd_p", "p"), PinRef::new("Mp", "s")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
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
                },
                Net {
                    id: "n_gnd_n".into(),
                    name: "gnd_n".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("Mn", "s"), PinRef::new("gnd_n", "p")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                },
            ],
            probes: Vec::new(),
            options: RenderOptions::default(),
        }
    }
}
