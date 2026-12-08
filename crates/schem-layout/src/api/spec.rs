use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ir::{
    BlockPin, BusSpec, Component, ComponentKind, CrossingStyle, Net, NetDraw, PinRef, PortDir,
    PortSide, ProbeKind, RenderOptions, Schematic,
};
use crate::placer::{auto_place_holding, localize_supplies};

use super::{MutationOp, apply_mutation};

// ---------------------------------------------------------------------------
// Compact Topology-First Circuit Spec (LLM / MCP / API Friendly)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactCompSpec {
    pub id: String,
    pub kind: ComponentKind,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub gx: Option<i32>,
    #[serde(default)]
    pub gy: Option<i32>,
    #[serde(default)]
    pub rot: u8,
    #[serde(default)]
    pub flip: bool,
    #[serde(default)]
    pub port_side: PortSide,
    /// Ports: `input`/`in`, `output`/`out` or `none` (default).
    #[serde(default)]
    pub dir: PortDir,
    /// Pin names per side for `module` components.
    #[serde(default)]
    pub pins: Option<ModulePinsSpec>,
    /// Keep this component fixed during every later auto-placement.
    #[serde(default)]
    pub locked: bool,
    /// `module` only: the circuit inside. Its ports become the module pins (port id = pin name,
    /// `port_side`/`dir` give side and direction); outer nets use `Module.pin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<Box<CompactCircuitSpec>>,
    /// `module` only: show the contents in place (dashed frame) instead of a box.
    #[serde(default)]
    pub expanded: bool,
}

/// Named pins on each side of a `module` box, listed top-to-bottom (left/right)
/// or left-to-right (top/bottom).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ModulePinsSpec {
    #[serde(default)]
    pub left: Vec<String>,
    #[serde(default)]
    pub right: Vec<String>,
    #[serde(default)]
    pub top: Vec<String>,
    #[serde(default)]
    pub bottom: Vec<String>,
}

impl ModulePinsSpec {
    pub fn to_block_pins(&self) -> Vec<BlockPin> {
        let mut out = Vec::new();
        for (names, side) in [
            (&self.left, PortSide::Left),
            (&self.right, PortSide::Right),
            (&self.top, PortSide::Top),
            (&self.bottom, PortSide::Bottom),
        ] {
            for n in names {
                out.push(BlockPin {
                    name: n.clone(),
                    side,
                });
            }
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactNetSpec {
    pub name: String,
    /// Pin strings in `"CompId.pin"` format (e.g. `["Vin.p", "Mp.g", "Mn.g"]`).
    pub pins: Vec<String>,
    #[serde(default)]
    pub bus: Option<u32>,
    /// Display label (TeX); defaults to the name.
    #[serde(default)]
    pub label: Option<String>,
    /// Same as `draw: virtual`.
    #[serde(default)]
    pub label_only: bool,
    /// `auto` (default; the optimizer may cut it), `drawn` or `virtual` (labels only).
    #[serde(default)]
    pub draw: NetDraw,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactProbeSpec {
    /// `"voltage"` (target = net name), `"current"` (target = `"Comp.pin"` or `"ISrc"`), or state id (`"switch"`, `"voltage"`, `"logic"` with target = `"Comp"`).
    pub kind: String,
    pub target: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CompactCircuitSpec {
    #[serde(default = "default_circuit_name")]
    pub name: String,
    #[serde(default = "default_circuit_slug")]
    pub slug: String,
    pub components: Vec<CompactCompSpec>,
    pub nets: Vec<CompactNetSpec>,
    #[serde(default)]
    pub probes: Vec<CompactProbeSpec>,
    #[serde(default)]
    pub hops: bool,
    /// Split VDD/GND symbols shared by several pins into one local symbol per pin
    /// (only for supplies without an explicit position). Default `true`.
    #[serde(default = "default_true")]
    pub local_supplies: bool,
    /// Draw input/output ports as pentagon/diamond (default `true`).
    #[serde(default = "default_true")]
    pub port_symbols: bool,
}

fn default_true() -> bool {
    true
}

fn default_circuit_name() -> String {
    "Circuit".into()
}
fn default_circuit_slug() -> String {
    "circuit".into()
}

/// Build and auto-place a [`Schematic`] from a compact topology-first [`CompactCircuitSpec`].
/// Components given an explicit `gx`/`gy` stay where they are; all others are auto-placed around them.
pub fn build_schematic_from_spec(spec: &CompactCircuitSpec) -> Result<Schematic, String> {
    let mut unplaced: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for c in &spec.components {
        if !seen.insert(c.id.as_str()) {
            return Err(format!("Duplicate component id `{}`", c.id));
        }
        if c.kind != ComponentKind::Module && (c.contents.is_some() || c.expanded) {
            return Err(format!(
                "Component `{}`: `contents`/`expanded` are only valid for kind `module`",
                c.id
            ));
        }
        if c.kind != ComponentKind::Module && c.pins.is_some() {
            return Err(format!(
                "Component `{}`: `pins` is only valid for kind `module`",
                c.id
            ));
        }
    }
    let components: Vec<Component> = spec
        .components
        .iter()
        .map(|c| {
            if c.gx.is_none() || c.gy.is_none() {
                unplaced.insert(c.id.clone());
            }
            let block_pins = match (&c.pins, c.kind) {
                (Some(p), _) => p.to_block_pins(),
                (None, ComponentKind::Module) => ModulePinsSpec {
                    left: vec!["in".into()],
                    right: vec!["out".into()],
                    ..Default::default()
                }
                .to_block_pins(),
                _ => Vec::new(),
            };
            Component {
                id: c.id.clone(),
                kind: c.kind,
                gx: c.gx.unwrap_or(0),
                gy: c.gy.unwrap_or(0),
                rot: c.rot % 4,
                flip: c.flip,
                label_tex: c.label.clone().unwrap_or_else(|| {
                    if c.kind.is_supply() {
                        if c.kind == ComponentKind::Vdd {
                            r"V_{\mathrm{DD}}".into()
                        } else {
                            String::new()
                        }
                    } else {
                        c.id.clone()
                    }
                }),
                label_offset: None,
                port_side: c.port_side,
                port_dir: c.dir,
                params: BTreeMap::new(),
                block_pins,
                locked: c.locked,
                nest: Default::default(),
            }
        })
        .collect();

    let mut components = components;
    for cs in &spec.components {
        let Some(contents) = &cs.contents else {
            continue;
        };
        let sub =
            build_schematic_from_spec(contents).map_err(|e| format!("Module `{}`: {e}", cs.id))?;
        let (pins, sub) = module_contents(&cs.id, sub);
        if let Some(c) = components.iter_mut().find(|c| c.id == cs.id) {
            c.block_pins = pins;
            c.nest.sub = Some(Box::new(sub));
        }
    }

    let mut nets = Vec::with_capacity(spec.nets.len());
    for n in &spec.nets {
        let mut pins = Vec::new();
        for pstr in &n.pins {
            let (cid, pin) = pstr
                .split_once('.')
                .or_else(|| pstr.split_once(':'))
                .ok_or_else(|| format!("Invalid pin `{pstr}` (expected `Comp.pin`)"))?;
            pins.push(PinRef::new(cid.trim(), pin.trim()));
        }
        let bus = n.bus.map(|w| BusSpec {
            width: if w > 0 { Some(w) } else { None },
            origin: pins.first().cloned(),
        });
        nets.push(Net {
            id: format!("n_{}", n.name),
            name: n.name.clone(),
            label_tex: Some(n.label.clone().unwrap_or_else(|| n.name.clone())),
            pins,
            bus,
            waypoints: Vec::new(),
            pinned_route: None,
            label_only: false,
            draw: if n.label_only {
                NetDraw::Virtual
            } else {
                n.draw
            },
            cuts: Vec::new(),
        });
    }

    let mut schem = Schematic {
        name: spec.name.clone(),
        slug: spec.slug.clone(),
        components,
        nets,
        probes: Vec::new(),
        annotations: Vec::new(),
        options: RenderOptions {
            crossing_style: if spec.hops {
                CrossingStyle::Hop
            } else {
                CrossingStyle::Straight
            },
            port_dir_symbols: spec.port_symbols,
            ..RenderOptions::default()
        },
    };

    // Validate pin references before placement so typos fail loudly.
    for n in &schem.nets {
        for pr in &n.pins {
            let Some(c) = schem.component(&pr.comp) else {
                return Err(format!("Net `{}`: unknown component `{}`", n.name, pr.comp));
            };
            let valid: Vec<String> = crate::symbols::all_component_pins(c)
                .into_iter()
                .map(|(p, _)| p)
                .collect();
            if !valid.iter().any(|p| p == &pr.pin) {
                return Err(format!(
                    "Net `{}`: `{}` has no pin `{}` (pins: {})",
                    n.name,
                    pr.comp,
                    pr.pin,
                    valid.join(", ")
                ));
            }
        }
    }

    if !unplaced.is_empty() {
        if spec.local_supplies {
            let before = schem.components.len();
            localize_supplies(&mut schem, &unplaced);
            if schem.components.len() != before {
                // Local rails sit right above/below their pin; a shared row would add long drops.
                schem.options.align_local_supplies = false;
            }
        }
        let held: std::collections::BTreeSet<String> = schem
            .components
            .iter()
            .filter(|c| spec.components.iter().any(|s| s.id == c.id) && !unplaced.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        auto_place_holding(&mut schem, &held);
    }

    let mut expanded_any = false;
    for cs in spec.components.iter().filter(|c| c.expanded) {
        expanded_any |= crate::hier::expand(&mut schem, &cs.id);
    }
    if expanded_any {
        crate::hier::align_modules(&mut schem);
        // Frames moved things around: line the outer ports up again.
        let held: std::collections::BTreeSet<String> = schem
            .components
            .iter()
            .filter(|c| c.nest.parent.is_some() || !unplaced.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        crate::placer::straighten_ports(&mut schem, &held);
        crate::hier::sync(&mut schem);
    }

    for pr in &spec.probes {
        let kind_l = pr.kind.to_ascii_lowercase();
        let pk = match kind_l.as_str() {
            "voltage" | "v" => {
                let net_id = schem
                    .nets
                    .iter()
                    .find(|n| n.id == pr.target || crate::hier::net_key_name(n) == pr.target)
                    .or_else(|| schem.nets.iter().find(|n| n.name == pr.target))
                    .map(|n| n.id.clone())
                    .unwrap_or_else(|| format!("n_{}", pr.target));
                ProbeKind::Voltage { net_id }
            }
            "current" | "i" => {
                if let Some((cid, pin)) = pr
                    .target
                    .split_once('.')
                    .or_else(|| pr.target.split_once(':'))
                {
                    ProbeKind::Current {
                        comp_id: cid.trim().into(),
                        pin: pin.trim().into(),
                    }
                } else {
                    ProbeKind::Current {
                        comp_id: pr.target.clone(),
                        pin: "thru".into(),
                    }
                }
            }
            state_id => ProbeKind::ComponentState {
                comp_id: pr.target.clone(),
                state_id: state_id.to_string(),
            },
        };
        apply_mutation(
            &mut schem,
            MutationOp::AddProbe {
                kind: pk,
                label_tex: pr.label.clone(),
            },
        );
    }

    Ok(schem)
}

/// Turn a built circuit into the stored contents of module `m`: ids get the `m/` prefix, its
/// ports become the module pins (named by their original ids), and coordinates start at the frame
/// margin.
fn module_contents(m: &str, sub: Schematic) -> (Vec<BlockPin>, crate::ir::SubCircuit) {
    let pid = |id: &str| crate::hier::port_id(m, id);
    let mut pins = Vec::new();
    let mut comps = sub.components;
    for c in comps.iter_mut() {
        if c.kind == ComponentKind::Port && c.nest.parent.is_none() {
            let side = match (c.port_side, c.port_dir) {
                (PortSide::Free, PortDir::Output) => PortSide::Right,
                (PortSide::Free, _) => PortSide::Left,
                (s, _) => s,
            };
            c.port_side = side;
            pins.push(BlockPin {
                name: c.id.clone(),
                side,
            });
        }
        c.id = pid(&c.id);
        if let Some(p) = c.nest.parent.as_mut() {
            *p = pid(p);
        }
    }
    let mut nets = sub.nets;
    for n in nets.iter_mut() {
        n.id = pid(&n.id);
        for p in n.pins.iter_mut() {
            p.comp = pid(&p.comp);
        }
    }
    let m0 = crate::hier::FRAME_MARGIN;
    let (mut x0, mut y0) = (i32::MAX, i32::MAX);
    for c in comps.iter().filter(|c| c.kind != ComponentKind::Port) {
        x0 = x0.min(c.gx);
        y0 = y0.min(c.gy);
    }
    if x0 == i32::MAX {
        (x0, y0) = (0, 0);
    }
    for c in comps.iter_mut() {
        c.gx += m0 + 1 - x0;
        c.gy += m0 - y0;
    }
    (
        pins,
        crate::ir::SubCircuit {
            components: comps,
            nets,
            size: [0, 0],
        },
    )
}
