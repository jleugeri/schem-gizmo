pub mod api;
pub mod bench;
pub mod grid;
pub mod hier;
pub mod inspect;
pub mod ir;
pub mod lint;
pub mod placer;
pub mod router;
pub mod routing;
pub mod spice;
pub mod state;
pub mod svg_emit;
pub mod symbols;
pub mod texsvg;
pub mod xschem;

pub use api::{
    CompactCircuitSpec, CompactCompSpec, CompactNetSpec, CompactProbeSpec, ModulePinsSpec,
    MutationOp, SessionHistory, apply_mutation, build_render_payload,
    build_render_payload_from_routed, build_schematic_from_spec, list_symbols_json,
    render_inline_widget_html,
};
pub use grid::{PixelOccupancyGrid, is_footprint_free, nearest_legal_pos};
pub use ir::{
    Annotation, BlockPin, BusSpec, Component, ComponentKind, CrossingStyle, CutWeights, GridPoint,
    GridSegment, Net, NetDraw, NetRoute, PinRef, PlaceWeights, PortDir, PortSide, Probe, ProbeKind,
    RenderOptions, Schematic,
};
pub use lint::{LayoutIssue, check_layout};
pub use placer::{
    auto_place, auto_place_holding, infer_port_side, localize_supplies, snap_supplies_and_ports,
};
pub use router::{RoutedNet, RoutedSchematic, route_schematic};
pub use spice::{export_spice, import_spice};
pub use state::{apply_values_to_svg, evaluate_keyframes, unknown_keys};
pub use svg_emit::{
    PlacedLabel, generate_keyframes_json, gizmo_view, place_labels, render_svg,
    render_svg_with_mode,
};
pub use symbols::{
    ComponentProbeOption, ComponentStateInfo, all_component_pins, available_component_probes,
    available_component_states, pin_positive_current_flows_out,
    pin_positive_current_flows_out_comp, symbol_preview_svg,
};
pub use xschem::import_xschem;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::route_to_unit_edges;
    use crate::symbols::component_center_grid;

    #[test]
    fn routes_inverter_example_with_branch_dots_and_zero_overflows() {
        let schem = Schematic::inverter_example();
        let routed = route_schematic(&schem);
        assert_eq!(routed.overflow_edges, 0);

        // Net `x` connects Vin.p, port_x, Mp.g, Mn.g -> must have at least one branching junction dot
        let net_x = routed.nets.iter().find(|n| n.name == "x").unwrap();
        assert!(!net_x.segments_px.is_empty());
        assert!(
            !net_x.junctions_px.is_empty(),
            "Net x splits to Mp and Mn gates and must have a junction dot"
        );

        // Net `y` connects Mp.d, Mn.d, port_y -> must have a junction dot
        let net_y = routed.nets.iter().find(|n| n.name == "y").unwrap();
        assert!(!net_y.junctions_px.is_empty());

        let svg = render_svg(&schem, &routed, false);
        assert!(svg.contains("schem-branch-dot"));
        assert!(svg.contains(r#"marker-end="url(#schem-branch-dot)""#));
        assert!(svg.contains(r#"data-tex="V_{\mathrm{in}}""#));
        assert!(
            !svg.contains("<foreignObject"),
            "Must not emit <foreignObject> (WebKit Bug #23113)"
        );
    }

    #[test]
    fn no_wire_crosses_a_mosfet_body() {
        // Place Mp at (4, 2) -> center is (5, 3), gate pin is (4, 3).
        // Route net `g_net` from (2, 3) to (7, 3), also on Mp.g -> must still go around the body.
        // Route unrelated vertical net `v_net` from (5, 0) to (5, 6) -> MUST route around Mp, never through (5, 3)!
        let mut schem = Schematic {
            name: "Capacity Test".into(),
            slug: "cap-test".into(),
            components: vec![
                Component {
                    id: "Mp".into(),
                    kind: ComponentKind::Pmos,
                    gx: 4,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "M_p".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "p_l".into(),
                    kind: ComponentKind::Port,
                    gx: 2,
                    gy: 3,
                    rot: 0,
                    flip: false,
                    label_tex: "L".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "p_r".into(),
                    kind: ComponentKind::Port,
                    gx: 7,
                    gy: 3,
                    rot: 0,
                    flip: false,
                    label_tex: "R".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "p_t".into(),
                    kind: ComponentKind::Port,
                    gx: 5,
                    gy: 0,
                    rot: 0,
                    flip: false,
                    label_tex: "T".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "p_b".into(),
                    kind: ComponentKind::Port,
                    gx: 5,
                    gy: 6,
                    rot: 0,
                    flip: false,
                    label_tex: "B".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
            ],
            nets: vec![
                Net {
                    id: "g_net".into(),
                    name: "g".into(),
                    label_tex: None,
                    pins: vec![
                        PinRef::new("p_l", "p"),
                        PinRef::new("Mp", "g"),
                        PinRef::new("p_r", "p"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "v_net".into(),
                    name: "v".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("p_t", "p"), PinRef::new("p_b", "p")],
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
        };

        let routed = route_schematic(&schem);
        let center = component_center_grid(&schem.components[0]);
        assert_eq!(center, GridPoint::new(5, 3));

        // Vertical net must NOT use vertical edges into MOSFET center (5,3)
        let v_edges = route_to_unit_edges(
            &routed
                .nets
                .iter()
                .find(|n| n.net_id == "v_net")
                .unwrap()
                .route,
        );
        assert!(
            !v_edges
                .iter()
                .any(|&(a, b)| (a == center || b == center) && a.x == b.x),
            "Vertical wire must not pass vertically through MOSFET body"
        );

        // The gate net goes around too.
        let g_edges = route_to_unit_edges(
            &routed
                .nets
                .iter()
                .find(|n| n.net_id == "g_net")
                .unwrap()
                .route,
        );
        assert!(
            !g_edges.iter().any(|&(a, b)| a == center || b == center),
            "Not even the gate's own net may cross the MOSFET body"
        );

        // Toggle Hop mode and confirm hop arc path is emitted when crossing occurs
        schem.options.crossing_style = CrossingStyle::Hop;
        let routed_hop = route_schematic(&schem);
        let svg_hop = render_svg(&schem, &routed_hop, false);
        if !routed_hop.crossings.is_empty() {
            assert!(
                svg_hop.contains(" A "),
                "Hop mode must emit curved arc bridge"
            );
        }
    }

    #[test]
    fn preserves_pinned_net_and_renders_bus_marker() {
        let mut schem = Schematic::inverter_example();
        // Mark net `x` as a 4-bit bus and pin net `y`
        schem.net_mut("n_x").unwrap().bus = Some(BusSpec {
            width: Some(4),
            origin: Some(PinRef::new("Vin", "p")),
        });
        let initial = route_schematic(&schem);
        let y_route = initial
            .nets
            .iter()
            .find(|n| n.net_id == "n_y")
            .unwrap()
            .route
            .clone();
        schem.net_mut("n_y").unwrap().pinned_route = Some(y_route.clone());

        // Move Vin left -> unpinned net `x` reroutes, pinned net `y` stays exact
        schem.component_mut("Vin").unwrap().gx -= 1;
        let after = route_schematic(&schem);
        let y_after = after.nets.iter().find(|n| n.net_id == "n_y").unwrap();
        assert!(y_after.pinned);
        assert_eq!(y_after.route, y_route);

        let x_after = after.nets.iter().find(|n| n.net_id == "n_x").unwrap();
        assert!(x_after.bus_marker.is_some());
        let svg = render_svg(&schem, &after, false);
        assert!(svg.contains("bus-slash"));
    }

    #[test]
    fn imports_xschem_inverter_and_autoplaces_cleanly() {
        let sch = include_str!("../../../circuits/inverter.sch");
        let mut schem = import_xschem(sch, "inverter", "Inverter").unwrap();
        assert!(schem.components.len() >= 6);
        assert!(schem.nets.len() >= 4);

        auto_place(&mut schem);
        let routed = route_schematic(&schem);
        assert_eq!(routed.overflow_edges, 0);

        // No probes added -> keyframes should be empty (no automatic keys for every net!)
        let kf_empty = generate_keyframes_json(&schem, &routed);
        assert!(kf_empty["keys"].as_object().unwrap().is_empty());

        // Add explicit Voltage, Current, and Switch probes and verify selective keys + SVG copy-paths
        let net_x_id = schem.net_for_pin("Mp", "g").unwrap().id.clone();
        schem.probes.push(Probe {
            id: "vx".into(),
            kind: ProbeKind::Voltage { net_id: net_x_id },
            label_tex: "V_x".into(),
            show_path_effect: true,
            show_label: true,
            label_offset: None,
        });
        schem.probes.push(Probe {
            id: "imp".into(),
            kind: ProbeKind::Current {
                comp_id: "Mp".into(),
                pin: "d".into(),
            },
            label_tex: "I_{M_p}".into(),
            show_path_effect: true,
            show_label: true,
            label_offset: None,
        });
        schem.probes.push(Probe {
            id: "sw_mp".into(),
            kind: ProbeKind::ComponentState {
                comp_id: "Mp".into(),
                state_id: "switch".into(),
            },
            label_tex: String::new(),
            show_path_effect: true,
            show_label: false,
            label_offset: None,
        });

        let svg = render_svg(&schem, &routed, false);
        assert!(svg.contains("probe-vx-glow"));
        assert!(svg.contains("probe-vx-tint"));
        assert!(svg.contains("probe-imp-flow"));
        assert!(svg.contains("probe-sw_mp-arm"));
        assert!(!svg.contains("<foreignObject"));

        // Verify current flow on Mp.d starts at Mp's inner channel-bar horizontal leg and moves RIGHT -> DOWN (out of Mp.d)
        let flow_line = svg
            .lines()
            .find(|l| l.contains(r#"id="probe-imp-flow""#))
            .expect("missing probe-imp-flow path");
        let d_start = flow_line.find(r#" d=""#).unwrap() + 4;
        let d_end = flow_line[d_start..].find('"').unwrap() + d_start;
        let d_str = &flow_line[d_start..d_end];
        let mut pts = d_str
            .split_whitespace()
            .filter(|tok| tok.contains(','))
            .map(|tok| {
                let (x, y) = tok.split_once(',').unwrap();
                (x.parse::<f32>().unwrap(), y.parse::<f32>().unwrap())
            });
        let p0 = pts.next().unwrap();
        let p1 = pts.next().unwrap();
        let p2 = pts.next().unwrap();
        // Horizontal leg exits Mp channel bar rightward (p1.x > p0.x, same y), then descends down drain (p2.y > p1.y)
        assert!(
            p1.0 > p0.0 + 5.0 && (p1.1 - p0.1).abs() < 0.5,
            "Expected horizontal leg flowing out of Mp channel bar, got {p0:?} -> {p1:?} in `{d_str}`"
        );
        assert!(
            p2.1 > p1.1 + 5.0 && (p2.0 - p1.0).abs() < 0.5,
            "Expected drain current flowing downward out of Mp.d, got {p1:?} -> {p2:?} in `{d_str}`"
        );

        let kf = generate_keyframes_json(&schem, &routed);
        let keys = kf["keys"].as_object().unwrap();
        let net_x_name = schem.net_for_pin("Mp", "g").unwrap().name.clone();
        let v_key = format!("v({net_x_name})");
        assert!(
            keys.contains_key(&v_key),
            "Expected SPICE voltage key `{v_key}`, got {keys:?}"
        );
        assert!(keys.contains_key("i(Mp:d)"));
        assert!(keys.contains_key("i(Mp:d):phase"));
        assert!(keys.contains_key("state(Mp:switch)"));
        // Verify signed [-1, 1] current key stops
        let i_stops = keys["i(Mp:d)"].as_array().unwrap();
        assert_eq!(i_stops.len(), 3);
        assert_eq!(i_stops[0]["coord"], -1.0);
        assert_eq!(i_stops[1]["coord"], 0.0);
        assert_eq!(i_stops[2]["coord"], 1.0);
        // Verify rotating switch arm Transform2D stops (0=open -32deg, 1=closed 0deg)
        let sw_stops = keys["state(Mp:switch)"].as_array().unwrap();
        assert_eq!(
            sw_stops[0]["values"]["probe-sw_mp-arm.transform"]["rot"],
            -32.0
        );
        assert_eq!(
            sw_stops[1]["values"]["probe-sw_mp-arm.transform"]["rot"],
            0.0
        );
        // Verify voltage stops cover < 0 (-0.25) and > 1 (1.25)
        let v_stops = keys[&v_key].as_array().unwrap();
        assert_eq!(v_stops.len(), 5);
        assert_eq!(v_stops[0]["coord"], -0.25);
        assert_eq!(v_stops[4]["coord"], 1.25);
        assert_eq!(v_stops[3]["values"]["probe-vx-val.text"], 1.0);
        // Verify clean exported SVG strips grid and editor hit targets
        assert!(!svg.contains("grid-layer"));
        assert!(!svg.contains("schem-wire-hit"));
        assert!(!svg.contains("schem-comp-hit"));
        // Verify probe CSS classes do not override presentation attributes (`stroke`, `opacity`)
        let style_block = svg
            .split("<style>")
            .nth(1)
            .unwrap()
            .split("</style>")
            .next()
            .unwrap();
        for cls in [".probe-v-glow", ".probe-v-tint", ".probe-i-flow"] {
            let line = style_block.lines().find(|l| l.contains(cls)).unwrap();
            assert!(
                !line.contains("stroke:"),
                "CSS rule `{cls}` must not override stroke attr"
            );
            assert!(
                !line.contains("opacity:"),
                "CSS rule `{cls}` must not override opacity attr"
            );
        }
        assert!(svg.contains(r##"id="probe-vx-tint" class="probe-v-tint" stroke="#2563eb""##));
        assert!(
            svg.contains(
                r##"id="probe-imp-flow" class="probe-item probe-i-flow" data-probe="imp""##
            )
        );
    }

    #[test]
    fn supports_component_specific_probes_for_sources_cap_comparator_and_gates() {
        let mut schem = Schematic {
            name: "Mixed-Signal Probe Test".into(),
            slug: "mixed-probe".into(),
            components: vec![
                Component {
                    id: "V1".into(),
                    kind: ComponentKind::VSource,
                    gx: 0,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "V_1".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "I1".into(),
                    kind: ComponentKind::ISource,
                    gx: 4,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "I_1".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "C1".into(),
                    kind: ComponentKind::Capacitor,
                    gx: 8,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "C_1".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "CMP1".into(),
                    kind: ComponentKind::Comparator,
                    gx: 12,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "U_1".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "G1".into(),
                    kind: ComponentKind::Nand,
                    gx: 16,
                    gy: 2,
                    rot: 0,
                    flip: false,
                    label_tex: "U_2".into(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
                Component {
                    id: "gnd".into(),
                    kind: ComponentKind::Gnd,
                    gx: 5,
                    gy: 6,
                    rot: 0,
                    flip: false,
                    label_tex: String::new(),
                    label_offset: None,
                    port_side: PortSide::Free,
                    port_dir: Default::default(),
                    params: Default::default(),
                    block_pins: Vec::new(),
                    locked: false,
                    nest: Default::default(),
                },
            ],
            nets: vec![
                Net {
                    id: "n_v1".into(),
                    name: "v1".into(),
                    label_tex: None,
                    pins: vec![PinRef::new("V1", "p"), PinRef::new("CMP1", "in_p")],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_i_top".into(),
                    name: "i_top".into(),
                    label_tex: None,
                    pins: vec![
                        PinRef::new("I1", "p"),
                        PinRef::new("C1", "p"),
                        PinRef::new("CMP1", "in_n"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_gnd".into(),
                    name: "gnd".into(),
                    label_tex: None,
                    pins: vec![
                        PinRef::new("V1", "n"),
                        PinRef::new("I1", "n"),
                        PinRef::new("C1", "n"),
                        PinRef::new("gnd", "p"),
                    ],
                    bus: None,
                    waypoints: Vec::new(),
                    pinned_route: None,
                    label_only: false,
                    draw: Default::default(),
                    cuts: Vec::new(),
                },
                Net {
                    id: "n_cmp".into(),
                    name: "cmp_out".into(),
                    label_tex: None,
                    pins: vec![
                        PinRef::new("CMP1", "out"),
                        PinRef::new("G1", "a"),
                        PinRef::new("G1", "b"),
                    ],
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
        };

        // Check declarative probe options for each component type
        let v1_opts = available_component_probes(&schem, schem.component("V1").unwrap());
        assert!(
            v1_opts
                .iter()
                .any(|o| matches!(&o.kind, ProbeKind::Voltage { net_id } if net_id == "n_v1"))
        );

        let i1_opts = available_component_probes(&schem, schem.component("I1").unwrap());
        assert!(i1_opts.iter().any(|o| matches!(
            &o.kind,
            ProbeKind::Current { comp_id, pin } if comp_id == "I1" && pin == "thru"
        )));

        let c1_opts = available_component_probes(&schem, schem.component("C1").unwrap());
        assert!(c1_opts.iter().any(|o| matches!(
            &o.kind,
            ProbeKind::ComponentState { comp_id, state_id } if comp_id == "C1" && state_id == "voltage"
        )));

        for cid in ["CMP1", "G1"] {
            let opts = available_component_probes(&schem, schem.component(cid).unwrap());
            assert!(opts.iter().any(|o| matches!(
                &o.kind,
                ProbeKind::ComponentState { comp_id, state_id } if comp_id == cid && state_id == "logic"
            )));
        }

        // Attach all 5 probes and verify emitted SVG elements & keyframes
        schem.probes = vec![
            Probe {
                id: "v_v1".into(),
                kind: ProbeKind::Voltage {
                    net_id: "n_v1".into(),
                },
                label_tex: "V_1".into(),
                show_path_effect: true,
                show_label: true,
                label_offset: None,
            },
            Probe {
                id: "i_i1".into(),
                kind: ProbeKind::Current {
                    comp_id: "I1".into(),
                    pin: "thru".into(),
                },
                label_tex: "I_1".into(),
                show_path_effect: true,
                show_label: true,
                label_offset: None,
            },
            Probe {
                id: "voltage_c1".into(),
                kind: ProbeKind::ComponentState {
                    comp_id: "C1".into(),
                    state_id: "voltage".into(),
                },
                label_tex: "V_{C_1}".into(),
                show_path_effect: true,
                show_label: true,
                label_offset: None,
            },
            Probe {
                id: "logic_cmp1".into(),
                kind: ProbeKind::ComponentState {
                    comp_id: "CMP1".into(),
                    state_id: "logic".into(),
                },
                label_tex: String::new(),
                show_path_effect: true,
                show_label: false,
                label_offset: None,
            },
            Probe {
                id: "logic_g1".into(),
                kind: ProbeKind::ComponentState {
                    comp_id: "G1".into(),
                    state_id: "logic".into(),
                },
                label_tex: String::new(),
                show_path_effect: true,
                show_label: false,
                label_offset: None,
            },
        ];

        let routed = route_schematic(&schem);
        let svg = render_svg(&schem, &routed, false);
        assert!(svg.contains(r#"id="probe-i_i1-flow""#));
        assert!(svg.contains(r#"data-probe-nets="n_gnd,n_i_top""#));
        assert!(svg.contains(r#"id="probe-voltage_c1-plate-p""#));
        assert!(svg.contains(r#"id="probe-voltage_c1-val""#));
        assert!(svg.contains(r#"id="probe-logic_cmp1-lo""#));
        assert!(svg.contains(r#"id="probe-logic_cmp1-hi""#));
        assert!(svg.contains(r#"id="probe-logic_g1-bg""#));

        let kf = generate_keyframes_json(&schem, &routed);
        let keys = kf["keys"].as_object().unwrap();
        assert!(keys.contains_key("v(v1)"));
        assert!(keys.contains_key("i(I1)"));
        assert!(keys.contains_key("i(I1):phase"));
        assert!(keys.contains_key("v(C1)"));
        assert_eq!(keys["v(C1)"].as_array().unwrap().len(), 3);
        assert_eq!(
            keys["v(C1)"][2]["values"]["probe-voltage_c1-val.text"],
            serde_json::json!(1.0)
        );
        assert!(keys.contains_key("logic(CMP1)"));
        assert!(keys.contains_key("logic(G1)"));
        assert!(kf.get("format").is_none());
    }

    #[test]
    fn coupled_source_sink_probing_unprobing_and_spice_import_and_waypoints_and_undo() {
        // 1. Coupled source/sink probing on inverter net `y` (Mp.d = source; Mn.d & port_y.p = sinks)
        let mut schem = Schematic::inverter_example();
        apply_mutation(
            &mut schem,
            MutationOp::AddProbe {
                kind: ProbeKind::Current {
                    comp_id: "Mp".into(),
                    pin: "d".into(),
                },
                label_tex: None,
            },
        );
        // Probing source Mp.d must also probe sinks Mn.d and port_y.p!
        assert_eq!(schem.probes.len(), 3);
        // Removing ONE sink (port_y.p) must leave Mp.d and Mn.d intact (still >=1 source & >=1 sink!)
        let port_y_probe_id = schem
            .probes
            .iter()
            .find(|p| matches!(&p.kind, ProbeKind::Current { comp_id, .. } if comp_id == "port_y"))
            .unwrap()
            .id
            .clone();
        apply_mutation(
            &mut schem,
            MutationOp::RemoveProbe {
                id: port_y_probe_id,
            },
        );
        assert_eq!(schem.probes.len(), 2);
        // Removing the LAST sink (Mn.d) must also remove the source (Mp.d)!
        let mn_probe_id = schem
            .probes
            .iter()
            .find(|p| matches!(&p.kind, ProbeKind::Current { comp_id, .. } if comp_id == "Mn"))
            .unwrap()
            .id
            .clone();
        apply_mutation(&mut schem, MutationOp::RemoveProbe { id: mn_probe_id });
        assert!(schem.probes.is_empty());

        // 2. Non-overlapping move enforcement via OccupancyGrid
        let mp_pos = (
            schem.component("Mp").unwrap().gx,
            schem.component("Mp").unwrap().gy,
        );
        apply_mutation(
            &mut schem,
            MutationOp::MoveComp {
                id: "Mn".into(),
                gx: mp_pos.0,
                gy: mp_pos.1,
            },
        );
        let mn = schem.component("Mn").unwrap();
        assert!(
            !(mn.gx == mp_pos.0 && mn.gy == mp_pos.1),
            "Mn must not overlap Mp after MoveComp"
        );

        // 3. Google-Maps-style wire waypoint forces route through that grid vertex
        let mut hist = SessionHistory::new(32);
        hist.set_initial(schem.clone());
        let before = schem.clone();
        apply_mutation(
            &mut schem,
            MutationOp::AddNetWaypoint {
                net_id: "n_y".into(),
                gx: 10,
                gy: 3,
            },
        );
        hist.record_before_change(before, schem.clone());
        let routed = route_schematic(&schem);
        let ny = routed.nets.iter().find(|n| n.net_id == "n_y").unwrap();
        assert_eq!(ny.waypoints_px.len(), 1);
        let ny_edges = route_to_unit_edges(&ny.route);
        let wp_deg = ny_edges
            .iter()
            .filter(|&&(a, b)| a == GridPoint::new(10, 3) || b == GridPoint::new(10, 3))
            .count();
        assert!(
            wp_deg >= 2,
            "Net y must pass cleanly through waypoint (10, 3) (degree >= 2, never a dangling stub), got degree {wp_deg}"
        );

        // 4. Undo / Redo history round-trip
        let undone = hist.undo().unwrap();
        assert!(undone.net("n_y").unwrap().waypoints.is_empty());
        let redone = hist.redo().unwrap();
        assert_eq!(redone.net("n_y").unwrap().waypoints.len(), 1);

        // 5. SPICE netlist import (MOSFETs + resistor + capacitor + diode + voltage source)
        let spice = r#"
* CMOS Inverter with RC load
Vin in 0 0.9
Mp out in vdd vdd pmos W=2u L=180n
Mn out in 0 0 nmos W=1u L=180n
R1 out load 1k
C1 load 0 10f
.end
"#;
        let imported = import_spice(spice, "inv-rc", "Inverter RC").unwrap();
        assert!(imported.component("Mp").is_some());
        assert!(imported.component("Mn").is_some());
        assert!(imported.component("R1").is_some());
        assert!(imported.component("C1").is_some());
        let imp_routed = route_schematic(&imported);
        assert_eq!(imp_routed.overflow_edges, 0);

        // 6. Compact topology spec + self-contained HTML widget
        let spec: CompactCircuitSpec = serde_json::from_value(serde_json::json!({
            "name": "Compact Inv",
            "slug": "compact-inv",
            "components": [
                { "id": "Vin", "kind": "v_source", "label": "V_{\\mathrm{in}}" },
                { "id": "Mp", "kind": "pmos", "label": "M_p" },
                { "id": "Mn", "kind": "nmos", "label": "M_n" },
                { "id": "vdd", "kind": "vdd" },
                { "id": "gnd1", "kind": "gnd" },
                { "id": "gnd2", "kind": "gnd" }
            ],
            "nets": [
                { "name": "x", "pins": ["Vin.p", "Mp.g", "Mn.g"] },
                { "name": "y", "pins": ["Mp.d", "Mn.d"] },
                { "name": "vdd", "pins": ["vdd.p", "Mp.s"] },
                { "name": "g1", "pins": ["Vin.n", "gnd1.p"] },
                { "name": "g2", "pins": ["Mn.s", "gnd2.p"] }
            ],
            "probes": [
                { "kind": "voltage", "target": "x" },
                { "kind": "switch", "target": "Mn" }
            ]
        }))
        .unwrap();
        let built = build_schematic_from_spec(&spec).unwrap();
        let html = render_inline_widget_html(&built, &Default::default());
        assert!(html.contains("<svg"));
        assert!(html.contains("v(x)"));
        assert!(html.contains("state(Mn:switch)"));
    }

    #[test]
    fn ports_behave_as_pins_with_hit_targets_probes_and_directional_polarity() {
        let mut schem = Schematic::inverter_example();
        // Mark port_x as a left input port so it acts as a current source on net `x`
        schem.component_mut("port_x").unwrap().port_side = PortSide::Left;

        let routed = route_schematic(&schem);
        let editor_svg = render_svg_with_mode(&schem, &routed, true, true);
        assert!(editor_svg.contains(r#"data-comp="port_x" data-pin="p" data-port="1""#));
        assert!(editor_svg.contains(r#"data-comp="port_y" data-pin="p" data-port="1""#));

        let clean_svg = render_svg_with_mode(&schem, &routed, false, false);
        assert!(!clean_svg.contains("schem-pin-hit"));

        // Available probes for a Port must include BOTH Pin Current and Node Voltage
        let port_y_opts = available_component_probes(&schem, schem.component("port_y").unwrap());
        assert!(port_y_opts.iter().any(|o| matches!(
            &o.kind,
            ProbeKind::Current { comp_id, pin } if comp_id == "port_y" && pin == "p"
        )));
        assert!(port_y_opts.iter().any(|o| matches!(
            &o.kind,
            ProbeKind::Voltage { net_id } if net_id == "n_y"
        )));

        // Left input port sources current (+), right output port sinks current (-)
        assert!(pin_positive_current_flows_out_comp(
            schem.component("port_x").unwrap(),
            "p"
        ));
        assert!(!pin_positive_current_flows_out_comp(
            schem.component("port_y").unwrap(),
            "p"
        ));

        // Probing input port `port_x.p` couples with sink pins on net `x` (Mp.g, Mn.g)
        schem.probes.clear();
        apply_mutation(
            &mut schem,
            MutationOp::AddProbe {
                kind: ProbeKind::Current {
                    comp_id: "port_x".into(),
                    pin: "p".into(),
                },
                label_tex: None,
            },
        );
        assert!(schem.probes.iter().any(|p| matches!(
            &p.kind,
            ProbeKind::Current { comp_id, pin } if comp_id == "port_x" && pin == "p"
        )));
        assert!(schem.probes.iter().any(|p| matches!(
            &p.kind,
            ProbeKind::Current { comp_id, pin } if comp_id == "Mp" && pin == "g"
        )));
        assert!(schem.probes.iter().any(|p| matches!(
            &p.kind,
            ProbeKind::Current { comp_id, pin } if comp_id == "Mn" && pin == "g"
        )));
    }

    #[test]
    fn editor_mutations_blank_block_wiring_params_and_rename_remove() {
        let mut schem = Schematic::blank("test_blank", "Test Blank");
        assert!(schem.components.is_empty());
        assert!(schem.nets.is_empty());

        // Add VDD, Resistor, NMOS, Custom Block, GND
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("VDD1".into()),
                kind: ComponentKind::Vdd,
                gx: 10,
                gy: 4,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("R1".into()),
                kind: ComponentKind::Resistor,
                gx: 10,
                gy: 10,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("Mn1".into()),
                kind: ComponentKind::Nmos,
                gx: 10,
                gy: 16,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("B1".into()),
                kind: ComponentKind::Module,
                gx: 4,
                gy: 16,
                rot: 0,
                flip: false,
                label_tex: Some("BUF".into()),
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![
                    BlockPin {
                        name: "in".into(),
                        side: PortSide::Left,
                    },
                    BlockPin {
                        name: "out".into(),
                        side: PortSide::Right,
                    },
                ],
                locked: false,
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("gnd1".into()),
                kind: ComponentKind::Gnd,
                gx: 10,
                gy: 22,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );

        // Update block pins
        apply_mutation(
            &mut schem,
            MutationOp::SetModulePins {
                id: "B1".into(),
                pins: vec![
                    BlockPin {
                        name: "in".into(),
                        side: PortSide::Left,
                    },
                    BlockPin {
                        name: "out".into(),
                        side: PortSide::Right,
                    },
                    BlockPin {
                        name: "clk".into(),
                        side: PortSide::Bottom,
                    },
                ],
            },
        );
        assert_eq!(
            schem
                .components
                .iter()
                .find(|c| c.id == "B1")
                .unwrap()
                .block_pins
                .len(),
            3
        );

        // Wire pins together
        apply_mutation(
            &mut schem,
            MutationOp::ConnectPins {
                from: PinRef::new("VDD1", "p"),
                to: PinRef::new("R1", "p"),
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::ConnectPins {
                from: PinRef::new("R1", "n"),
                to: PinRef::new("Mn1", "d"),
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::ConnectPins {
                from: PinRef::new("Mn1", "s"),
                to: PinRef::new("gnd1", "p"),
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::ConnectPins {
                from: PinRef::new("B1", "out"),
                to: PinRef::new("Mn1", "g"),
            },
        );

        // Set parameter & rename component & rename net
        apply_mutation(
            &mut schem,
            MutationOp::SetCompParam {
                id: "Mn1".into(),
                key: "W".into(),
                value: Some("4u".into()),
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::SetCompParam {
                id: "R1".into(),
                key: "value".into(),
                value: Some("10k".into()),
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::RenameComp {
                id: "Mn1".into(),
                new_id: "M_drv".into(),
            },
        );
        assert!(schem.components.iter().any(|c| c.id == "M_drv"));
        let gate_net_id = schem
            .nets
            .iter()
            .find(|n| n.pins.iter().any(|p| p.comp == "M_drv" && p.pin == "g"))
            .unwrap()
            .id
            .clone();
        apply_mutation(
            &mut schem,
            MutationOp::RenameNet {
                net_id: gate_net_id.clone(),
                name: "drv_gate".into(),
            },
        );
        assert_eq!(
            schem
                .nets
                .iter()
                .find(|n| n.id == gate_net_id)
                .unwrap()
                .name,
            "drv_gate"
        );

        // Route & render Block in editor mode
        let routed = route_schematic(&schem);
        assert_eq!(
            routed.overflow_edges, 0,
            "expected clean routing, got {} overflow edges",
            routed.overflow_edges
        );
        let svg_doc = render_svg_with_mode(&schem, &routed, false, true);
        assert!(svg_doc.contains("<rect"));
        assert!(svg_doc.contains("clk"));
        assert!(svg_doc.contains("schem-pin-hit"));

        // ConnectPinToNet, DisconnectPin, RemoveComp
        apply_mutation(
            &mut schem,
            MutationOp::ConnectPinToNet {
                pin: PinRef::new("B1", "in"),
                net_id: gate_net_id,
            },
        );
        apply_mutation(
            &mut schem,
            MutationOp::DisconnectPin {
                pin: PinRef::new("B1", "in"),
            },
        );
        apply_mutation(&mut schem, MutationOp::RemoveComp { id: "B1".into() });
        assert!(!schem.components.iter().any(|c| c.id == "B1"));
    }

    #[test]
    fn export_spice_round_trips_and_preserves_connectivity() {
        let mut schem = Schematic::inverter_example();
        apply_mutation(
            &mut schem,
            MutationOp::SetCompParam {
                id: "Mn".into(),
                key: "W".into(),
                value: Some("4u".into()),
            },
        );
        let sp = export_spice(&schem);
        assert!(sp.contains(".end"));
        assert!(sp.contains("Mn"));
        assert!(sp.contains("W=4u"));

        let imported = import_spice(&sp, "inv_roundtrip", "Inverter Roundtrip").unwrap();
        let routed = route_schematic(&imported);
        assert_eq!(
            routed.overflow_edges, 0,
            "round-tripped SPICE schematic had {} overflow edges",
            routed.overflow_edges
        );
    }

    #[test]
    fn overlapping_pins_auto_connect_on_add_and_move() {
        let mut schem = Schematic::blank("test_overlap", "Test Overlap");
        // R1 at (10,4): p=(11,4), n=(11,6)
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("R1".into()),
                kind: ComponentKind::Resistor,
                gx: 10,
                gy: 4,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        // Mn1 at (10,6): d=(11,6) overlaps R1.n
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("Mn1".into()),
                kind: ComponentKind::Nmos,
                gx: 10,
                gy: 6,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        let net_rn = schem
            .net_for_pin("R1", "n")
            .expect("R1.n should auto-connect to Mn1.d");
        assert!(net_rn.pins.contains(&PinRef::new("Mn1", "d")));

        // Vdd at (11,2): not overlapping R1.p=(11,4)
        apply_mutation(
            &mut schem,
            MutationOp::AddComp {
                id: Some("vdd1".into()),
                kind: ComponentKind::Vdd,
                gx: 11,
                gy: 2,
                rot: 0,
                flip: false,
                label_tex: None,
                port_side: PortSide::Left,
                port_dir: Default::default(),
                block_pins: vec![],
                locked: false,
            },
        );
        assert!(schem.net_for_pin("R1", "p").is_none());

        // Move vdd1 to (11,4) so vdd1.p overlaps R1.p
        apply_mutation(
            &mut schem,
            MutationOp::MoveComp {
                id: "vdd1".into(),
                gx: 11,
                gy: 4,
            },
        );
        let net_rp = schem
            .net_for_pin("R1", "p")
            .expect("vdd1.p should auto-connect to R1.p");
        assert!(net_rp.pins.contains(&PinRef::new("vdd1", "p")));

        let routed = route_schematic(&schem);
        assert_eq!(routed.overflow_edges, 0);
    }
}
