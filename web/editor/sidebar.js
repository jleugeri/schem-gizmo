import { $, listen } from './host.js';
import { SVG_NS, apiPost, applyResponse, showToast, state, symbolSpec, symbolSvg, updateToolbarToggles } from './app.js';
import { applyCamera, compFootprint, fitCameraToSchematic, highlightSelections, setHoverFocus, setPlacingSpec, setWireMode, updateProbeVisibility, zoomAtViewportPoint } from './canvas.js';
import { closeNoteModal, setNoteMode, setPreviewMode } from './live.js';

export function clearSelection() {
  state.selectedComp = null;
  state.selectedNet = null;
  state.selectedPin = null;
  state.multiSelected = [];
  const svg = $('svgHost').querySelector('svg');
  if (svg) {
    highlightSelections(svg);
    updateProbeVisibility(svg);
  }
  renderSidebar();
}

export const tabCycle = { x: null, y: null };
export function selectComponent(id) {
  state.selectedComp = id;
  state.selectedNet = null;
  state.selectedPin = null;
  state.multiSelected = [];
  const svg = $('svgHost').querySelector('svg');
  if (svg) {
    highlightSelections(svg);
    updateProbeVisibility(svg);
  }
  renderSidebar();
}

export function selectNet(id) {
  state.selectedNet = id;
  state.selectedComp = null;
  state.selectedPin = null;
  state.multiSelected = [];
  const svg = $('svgHost').querySelector('svg');
  if (svg) {
    highlightSelections(svg);
    updateProbeVisibility(svg);
  }
  renderSidebar();
}

export function selectPin(comp, pin) {
  state.selectedPin = { comp, pin };
  state.selectedComp = null;
  state.selectedNet = null;
  state.multiSelected = [];
  const svg = $('svgHost').querySelector('svg');
  if (svg) {
    highlightSelections(svg);
    updateProbeVisibility(svg);
  }
  renderSidebar();
}

export function selectMultiple(items) {
  state.selectedComp = null;
  state.selectedNet = null;
  state.selectedPin = null;
  state.multiSelected = items;
  const svg = $('svgHost').querySelector('svg');
  if (svg) {
    highlightSelections(svg);
    updateProbeVisibility(svg);
  }
  renderSidebar();
}

export function renderSidebar() {
  if (!state.schematic) return;
  const comp = state.schematic.components.find((c) => c.id === state.selectedComp);
  const net = state.schematic.nets.find((n) => n.id === state.selectedNet);
  const pinSel = state.selectedPin;

  const multi = state.multiSelected || [];
  const isMulti = multi.length > 0;

  // Contextual sidebar: ONLY show the dialog matching the currently selected object type
  $('emptyInspector').classList.toggle('hidden', !!(comp || net || pinSel || isMulti));
  $('multiInspector').classList.toggle('hidden', !isMulti);
  $('compInspector').classList.toggle('hidden', !comp);
  $('netInspector').classList.toggle('hidden', !net);
  $('pinInspector').classList.toggle('hidden', !pinSel);

  if (isMulti) {
    $('multiTag').textContent = `${multi.length} overlapping`;
    const ml = $('multiList');
    ml.innerHTML = '';
    const labels = [];
    multi.forEach((item) => {
      const div = document.createElement('div');
      div.className = 'list-item multi-active';
      let title = '';
      let badge = '';
      if (item.type === 'pin') {
        title = `${item.comp}.${item.pin}`;
        badge = 'pin';
        labels.push(title);
      } else if (item.type === 'comp') {
        const c = state.schematic.components.find((x) => x.id === item.id);
        const isP = c?.kind === 'port';
        title = isP ? `${item.id} (${c.port_side || 'free'})` : item.id;
        badge = isP ? 'port/pin' : (c?.kind || 'comp');
        labels.push(item.id);
      } else if (item.type === 'net') {
        const n = state.schematic.nets.find((x) => x.id === item.id);
        title = n ? n.name : item.id;
        badge = 'net';
        labels.push(title);
      }
      div.innerHTML = `<span>${title}</span><span class="pill warn">${badge}</span>`;
      div.addEventListener('mouseenter', () => setHoverFocus($('svgHost').querySelector('svg'), item));
      div.addEventListener('mouseleave', () => setHoverFocus($('svgHost').querySelector('svg'), null));
      div.addEventListener('click', () => {
        if (item.type === 'comp') selectComponent(item.id);
        else if (item.type === 'pin') selectPin(item.comp, item.pin);
        else if (item.type === 'net') selectNet(item.id);
      });
      ml.appendChild(div);
    });
    $('selFooter').textContent = `Multiple selected (${multi.length}): ${labels.join(', ')} — select one from sidebar`;
  } else if (comp) {
    const isPort = comp.kind === 'port';
    const isBlock = comp.kind === 'module';
    $('compInspectorTitle').textContent = isPort ? 'Port / Pin' : isBlock ? 'Module' : 'Component';
    $('compTag').textContent = `${comp.id} (${comp.kind})`;
    $('compIdInput').value = comp.id;
    $('compCoords').textContent = `(${comp.gx}, ${comp.gy}) · rot=${comp.rot * 90}°${comp.flip ? ' · flip' : ''}`;
    $('compLabelTex').value = comp.label_tex || '';
    $('portSideLbl').style.display = isPort ? '' : 'none';
    $('portSideSelect').style.display = isPort ? '' : 'none';
    $('portSideSelect').value = comp.port_side || 'free';
    $('portDirLbl').style.display = isPort ? '' : 'none';
    $('portDirSelect').style.display = isPort ? '' : 'none';
    $('portDirSelect').value = comp.port_dir || 'none';

    $('compPortNetLbl').classList.toggle('hidden', !isPort);
    $('compPortNetCell').classList.toggle('hidden', !isPort);
    if (isPort) {
      const pNet = state.schematic.nets.find((n) =>
        n.pins.some((pr) => pr.comp === comp.id && pr.pin === 'p')
      );
      const cell = $('compPortNetCell');
      cell.innerHTML = '';
      if (pNet) {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'sm';
        b.textContent = pNet.name;
        b.addEventListener('click', () => selectNet(pNet.id));
        const disc = document.createElement('button');
        disc.type = 'button';
        disc.className = 'sm danger';
        disc.textContent = 'Disconnect';
        disc.addEventListener('click', () => mutate({ op: 'disconnect_pin', pin: { comp: comp.id, pin: 'p' } }));
        cell.append(b, disc);
      } else {
        cell.innerHTML = '<span class="muted">unconnected</span>';
      }
    }

    // Parameters editor
    const pList = $('compParamsList');
    pList.innerHTML = '';
    const paramEntries = Object.entries(comp.params || {});
    if (paramEntries.length === 0) {
      pList.innerHTML = '<span class="muted" style="font-size:11px">No parameters</span>';
    } else {
      paramEntries.forEach(([pk, pv]) => {
        const row = document.createElement('div');
        row.className = 'row';
        row.style.cssText = 'justify-content:space-between;margin-bottom:3px;font-family:var(--mono);font-size:11px';
        row.innerHTML = `<span>${pk} = ${pv}</span><button type="button" class="sm" data-rm-param="1">×</button>`;
        row.querySelector('[data-rm-param]').addEventListener('click', () => {
          mutate({ op: 'set_comp_param', id: comp.id, key: pk, value: null });
        });
        pList.appendChild(row);
      });
    }

    // Custom Block Pins editor
    $('blockPinsBox').classList.toggle('hidden', !isBlock);
    if (isBlock) {
      const expanded = !!comp.nest?.expanded;
      const inside = (state.schematic.components || []).filter((x) => x.nest?.parent === comp.id).length;
      const stored = comp.nest?.sub?.components?.length || 0;
      $('btnModuleExpand').textContent = expanded ? 'Collapse' : 'Expand';
      $('btnModuleFit').disabled = !expanded;
      $('moduleInfo').textContent = expanded
        ? `Expanded: ${inside} part(s) inside. Drag parts into or out of the frame to move them into or out of the module; wires crossing the frame become pins.`
        : stored ? `Collapsed: ${stored} part(s) inside.` : 'Empty: expand it and add parts inside the frame.';
    }
    if (isBlock) {
      const bpl = $('blockPinsList');
      bpl.innerHTML = '';
      const bps = comp.block_pins || [];
      bps.forEach((bp, idx) => {
        const row = document.createElement('div');
        row.className = 'row';
        row.style.cssText = 'justify-content:space-between;margin-bottom:3px;font-family:var(--mono);font-size:11px';
        row.innerHTML = `<span>${bp.name} <span class="pill">${bp.side || 'left'}</span></span><button type="button" class="sm" data-rm-bp="1">×</button>`;
        row.querySelector('[data-rm-bp]').addEventListener('click', () => {
          const next = bps.filter((_, i) => i !== idx);
          mutate({ op: 'set_module_pins', id: comp.id, pins: next });
        });
        bpl.appendChild(row);
      });
    }
    $('selFooter').textContent = `${isPort ? 'Selected port/pin' : 'Selected component'}: ${comp.id} at (${comp.gx}, ${comp.gy})`;

    // Pin jump buttons
    const pinWrap = $('compPinButtons');
    pinWrap.innerHTML = '';
    const pins = state.componentPins[comp.id] || [];
    pins.forEach((pinName) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'sm';
      b.textContent = pinName;
      b.title = `Inspect pin ${comp.id}.${pinName}`;
      b.addEventListener('click', () => selectPin(comp.id, pinName));
      pinWrap.appendChild(b);
    });

    // Populate component-specific Probe buttons declaratively from Rust (`available_component_probes`)
    const pWrap = $('compProbeButtons');
    pWrap.innerHTML = '';
    const probeOpts = state.componentProbes[comp.id] || [];
    probeOpts.forEach((opt) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'sm';
      btn.textContent = opt.label;
      btn.title = opt.description || '';
      btn.disabled = !!opt.disabled;
      btn.addEventListener('click', () => {
        if (!opt.disabled) mutate({ op: 'add_probe', kind: opt.kind });
      });
      pWrap.appendChild(btn);
    });
  } else if (net) {
    const rnet = state.routed?.nets?.find((n) => n.net_id === state.selectedNet);
    $('netTag').textContent = net.name;
    $('netNameInput').value = net.name;
    const drawMode = net.label_only ? 'virtual' : (net.draw || 'auto');
    $('netDrawSelect').value = drawMode;
    const parts = rnet?.parts || 1;
    $('netDrawInfo').textContent = drawMode === 'auto'
      ? (parts > 1 ? `Cut by the optimizer into ${parts} labelled parts.` : 'Drawn whole (the optimizer found no better cut).')
      : drawMode === 'virtual' ? 'Every pin carries a labelled stub; no wires.' : 'Always drawn as one wire.';
    const nWp = (net.waypoints || []).length;
    $('btnClearWaypoints').textContent = nWp > 0 ? `Clear Waypoints (${nWp})` : 'No Waypoints';
    $('btnClearWaypoints').disabled = nWp === 0;
    $('btnClearWaypoints').classList.toggle('active', nWp > 0);
    $('btnToggleBus').textContent = net.bus ? 'Remove Bus' : 'Mark as Bus';
    $('btnToggleBus').classList.toggle('active', !!net.bus);
    $('busWidthInput').value = net.bus?.width || '';
    const npl = $('netPinsList');
    npl.innerHTML = '';
    (net.pins || []).forEach((pr) => {
      const chip = document.createElement('span');
      chip.className = 'row';
      chip.style.cssText = 'background:var(--surface-2);border-radius:6px;padding:2px 6px;font-family:var(--mono);font-size:11px;gap:4px';
      chip.innerHTML = `<span>${pr.comp}.${pr.pin}</span><button type="button" class="sm" style="padding:0 4px;border:none;background:transparent" title="Disconnect">×</button>`;
      chip.querySelector('button').addEventListener('click', () => {
        mutate({ op: 'disconnect_pin', pin: pr });
      });
      npl.appendChild(chip);
    });
    $('selFooter').textContent = `Selected net: ${net.name}${nWp > 0 ? ` [${nWp} waypoint${nWp === 1 ? '' : 's'}]` : ''}${net.bus ? ' [bus]' : ''}${rnet?.detached ? ' [DETACHED]' : ''}`;
  } else if (pinSel) {
    $('pinTag').textContent = `${pinSel.comp}.${pinSel.pin}`;
    $('btnPinJumpComp').textContent = pinSel.comp;
    const connNet = state.schematic.nets.find((n) =>
      n.pins.some((pr) => pr.comp === pinSel.comp && pr.pin === pinSel.pin)
    );
    const cell = $('pinNetCell');
    cell.innerHTML = '';
    if (connNet) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'sm';
      b.textContent = connNet.name;
      b.addEventListener('click', () => selectNet(connNet.id));
      cell.appendChild(b);
    } else {
      cell.innerHTML = '<span class="muted">unconnected</span>';
    }
    $('btnDisconnectPin').classList.toggle('hidden', !connNet);
    $('btnProbePinNetVoltage').disabled = !connNet;
    $('selFooter').textContent = `Selected pin: ${pinSel.comp}.${pinSel.pin}${connNet ? ` (net ${connNet.name})` : ' (unconnected)'}`;
  } else {
    $('selFooter').textContent = 'Selected: none';
  }

  // A probe's range: the values its key takes (V or A) from the lowest to the highest look.
  const rangeRow = (p) => {
    const unit = p.kind.type === 'current' ? 'A' : 'V';
    const dflt = p.kind.type === 'current' ? [-1, 1] : [0, state.schematic.options?.supply_v ?? 1];
    const [lo, hi] = p.range || ['', ''];
    return `<div class="row" style="gap:4px;font-size:11px;color:var(--muted);margin-bottom:4px" title="The values its key takes, as a simulation gives them (empty: ${dflt[0]} to ${dflt[1]} ${unit})">
      <span>Range</span><input data-range="lo" type="number" step="any" style="width:62px" placeholder="${dflt[0]}" value="${lo}">
      <span>to</span><input data-range="hi" type="number" step="any" style="width:62px" placeholder="${dflt[1]}" value="${hi}"><span>${unit}</span></div>`;
  };

  // Probes list
  const probes = state.schematic.probes || [];
  $('probeCount').textContent = String(probes.length);
  const pl = $('probesList');
  pl.innerHTML = '';
  // The supply voltage: what a voltage probe's drawing spans unless it has its own range.
  const supply = document.createElement('label');
  supply.className = 'row';
  supply.style.cssText = 'gap:6px;font-size:11.5px;margin-bottom:6px';
  supply.title = 'A voltage probe’s key (v(net)) runs from 0 to this, in volts, unless the probe has its own range.';
  supply.innerHTML = `<span>Supply</span><input type="number" step="any" min="0" style="width:70px" value="${state.schematic.options?.supply_v ?? 1}"><span class="muted">V</span>`;
  supply.querySelector('input').addEventListener('change', (e) => {
    const v = parseFloat(e.target.value);
    if (v > 0) mutate({ op: 'set_supply', volts: v });
  });
  pl.appendChild(supply);
  if (probes.length === 0) {
    pl.innerHTML = '<div class="muted">No probes yet — select a component, wire, or pin to add one. Only probed items emit animation keys.</div>';
  } else {
    probes.forEach((p) => {
      const card = document.createElement('div');
      card.style.cssText = 'border:1px solid var(--border);border-radius:6px;padding:6px 8px;margin-bottom:6px;background:var(--bg);font-size:11.5px;cursor:pointer';
      const isCompState = p.kind.type === 'component_state';
      const stInfo = isCompState
        ? (state.componentStates[p.kind.comp_id] || []).find((s) => s.state_id === p.kind.state_id)
        : null;
      const hasLabelToggle = !isCompState || !!stInfo?.default_show_label || !!p.show_label;
      let desc;
      if (p.kind.type === 'voltage') {
        desc = `Voltage (${state.schematic.nets.find((n) => n.id === p.kind.net_id)?.name || p.kind.net_id})`;
      } else if (p.kind.type === 'current') {
        desc = p.kind.pin === 'thru' ? `Current (${p.kind.comp_id})` : `Current (${p.kind.comp_id}.${p.kind.pin})`;
      } else {
        desc = `${stInfo ? stInfo.label : p.kind.state_id} (${p.kind.comp_id})`;
      }
      card.innerHTML = `
        <div class="row" style="justify-content:space-between;margin-bottom:${hasLabelToggle ? 4 : 0}px">
          <strong style="font-family:var(--mono)">${desc}</strong>
          <button type="button" class="sm" data-rm="1">×</button>
        </div>
        ${isCompState ? '' : rangeRow(p)}
        ${hasLabelToggle ? `
          <div class="row" style="font-size:11px;color:var(--muted)">
            ${isCompState ? '' : `<label class="row" style="gap:3px"><input type="checkbox" data-pe="1" ${p.show_path_effect ? 'checked' : ''}><span>${p.kind.type === 'voltage' ? 'Glow/color' : 'Dashed flow'}</span></label>`}
            <label class="row" style="gap:3px"><input type="checkbox" data-lb="1" ${p.show_label ? 'checked' : ''}><span>${p.kind.type === 'current' ? 'Arrow label' : 'V label'}</span></label>
            <button type="button" class="sm" data-rst="1">Reset pos</button>
          </div>
        ` : ''}
      `;
      card.addEventListener('mouseenter', () => {
        state.hoveredProbeId = p.id;
        updateProbeVisibility($('svgHost').querySelector('svg'));
      });
      card.addEventListener('mouseleave', () => {
        state.hoveredProbeId = null;
        updateProbeVisibility($('svgHost').querySelector('svg'));
      });
      card.addEventListener('click', (ev) => {
        if (ev.target.closest('button, input, label')) return;
        if (p.kind.type === 'voltage') selectNet(p.kind.net_id);
        else if (p.kind.type === 'current' && p.kind.pin !== 'thru') selectPin(p.kind.comp_id, p.kind.pin);
        else selectComponent(p.kind.comp_id);
      });
      card.querySelector('[data-rm]').addEventListener('click', (ev) => {
        ev.stopPropagation();
        mutate({ op: 'remove_probe', id: p.id });
      });
      // The values its drawing spans: what its key (v(net), i(…)) takes, in V or A.
      for (const inp of card.querySelectorAll('[data-range]')) {
        inp.addEventListener('change', () => {
          const [lo, hi] = [...card.querySelectorAll('[data-range]')].map((x) => x.value.trim());
          if (lo === '' && hi === '') return mutate({ op: 'update_probe', id: p.id, reset_range: true });
          const r = [parseFloat(lo), parseFloat(hi)];
          if (!(r[0] < r[1])) return showToast('The range needs a lower and a higher value');
          mutate({ op: 'update_probe', id: p.id, range: r });
        });
      }
      if (hasLabelToggle) {
        const peEl = card.querySelector('[data-pe]');
        if (peEl) {
          peEl.addEventListener('change', (e) => {
            mutate({ op: 'update_probe', id: p.id, show_path_effect: e.target.checked });
          });
        }
        card.querySelector('[data-lb]').addEventListener('change', (e) => {
          mutate({ op: 'update_probe', id: p.id, show_label: e.target.checked });
        });
        card.querySelector('[data-rst]').addEventListener('click', (ev) => {
          ev.stopPropagation();
          mutate({ op: 'update_probe', id: p.id, reset_label_offset: true });
        });
      }
      pl.appendChild(card);
    });
  }

  // Nets list
  const nl = $('netsList');
  nl.innerHTML = '';
  $('netCount').textContent = String(state.schematic.nets.length);
  state.schematic.nets.forEach((n) => {
    const rn = state.routed?.nets?.find((x) => x.net_id === n.id);
    const div = document.createElement('div');
    const inMulti = (state.multiSelected || []).some((m) => m.type === 'net' && m.id === n.id);
    div.className = 'list-item' + (n.id === state.selectedNet ? ' active' : '') + (inMulti ? ' multi-active' : '');
    const tags = [];
    if ((n.waypoints || []).length > 0) tags.push(`<span class="pill pin">${n.waypoints.length} wp</span>`);
    if (n.bus) tags.push(`<span class="pill bus">bus${n.bus.width ? ' ' + n.bus.width : ''}</span>`);
    if (rn?.detached) tags.push('<span class="pill warn">detached</span>');
    div.innerHTML = `<span>${n.name} (${n.pins.length} pins)</span><span class="row">${tags.join('')}</span>`;
    div.addEventListener('click', () => selectNet(n.id));
    nl.appendChild(div);
  });

  // Components list
  const cl = $('compsList');
  cl.innerHTML = '';
  $('compCount').textContent = String(state.schematic.components.length);
  state.schematic.components.forEach((c) => {
    const div = document.createElement('div');
    const inMulti = (state.multiSelected || []).some((m) =>
      (m.type === 'comp' && m.id === c.id) || (m.type === 'pin' && m.comp === c.id)
    );
    div.className = 'list-item' + (c.id === state.selectedComp ? ' active' : '') + (inMulti ? ' multi-active' : '');
    let portLabel = c.kind;
    if (c.kind === 'port') {
      portLabel = c.port_side === 'left' ? 'in port' : c.port_side === 'right' ? 'out port' : `port (${c.port_side})`;
    }
    const extra = `<span class="pill">${portLabel}</span>`;
    div.innerHTML = `<span>${c.id} (${c.gx},${c.gy})</span>${extra}`;
    div.addEventListener('click', () => selectComponent(c.id));
    cl.appendChild(div);
  });
}

export async function mutate(action) {
  try {
    const beforeNets = (state.schematic?.nets || []).reduce((acc, n) => acc + (n.pins?.length || 0), 0);
    const data = await apiPost('/api/mutate', {
      schematic: state.schematic,
      action,
      show_grid: state.showGrid,
    });
    applyResponse(data);
    if (['add_comp', 'move_comp', 'rotate_comp', 'flip_comp', 'set_module_pins'].includes(action?.op)) {
      const afterNets = (data.schematic?.nets || []).reduce((acc, n) => acc + (n.pins?.length || 0), 0);
      if (afterNets > beforeNets) showToast('Auto-connected overlapping pins');
    }
  } catch (e) {
    showToast(`Error: ${e.message}`);
  }
}

export async function doUndo() {
  if (!state.history?.can_undo) return;
  try {
    const data = await apiPost('/api/undo', { show_grid: state.showGrid });
    applyResponse(data);
    showToast('Undid last change');
  } catch (err) {
    showToast(err.message);
  }
}
export async function doRedo() {
  if (!state.history?.can_redo) return;
  try {
    const data = await apiPost('/api/redo', { show_grid: state.showGrid });
    applyResponse(data);
    showToast('Redid change');
  } catch (err) {
    showToast(err.message);
  }
}
export const selectedModule = () =>
  state.schematic?.components?.find((x) => x.id === state.selectedComp && x.kind === 'module');
export const PALETTE_GROUPS = [
  ['Transistors', [
    { label: 'NMOS', kind: 'nmos' },
    { label: 'PMOS', kind: 'pmos' },
    { label: 'NMOS4', kind: 'nmos4' },
    { label: 'PMOS4', kind: 'pmos4' },
    { label: 'NPN', kind: 'npn' },
    { label: 'PNP', kind: 'pnp' },
  ]],
  ['Passives & Diodes', [
    { label: 'Resistor', kind: 'resistor' },
    { label: 'Capacitor', kind: 'capacitor' },
    { label: 'Inductor', kind: 'inductor' },
    { label: 'Diode', kind: 'diode' },
    { label: 'Zener', kind: 'zener' },
    { label: 'Switch', kind: 'switch' },
  ]],
  ['Sources', [
    { label: 'V Source', kind: 'v_source' },
    { label: 'Sin V', kind: 'sin_v_source' },
    { label: 'Pulse V', kind: 'pulse_v_source' },
    { label: 'I Source', kind: 'i_source' },
    { label: 'Battery', kind: 'battery' },
    { label: 'T-Gate', kind: 'transmission_gate' },
  ]],
  ['Analog & Logic', [
    { label: 'Op-Amp', kind: 'op_amp' },
    { label: 'Comp', kind: 'comparator' },
    { label: 'NOT', kind: 'not' },
    { label: 'Buffer', kind: 'buffer' },
    { label: 'AND', kind: 'and' },
    { label: 'NAND', kind: 'nand' },
    { label: 'OR', kind: 'or' },
    { label: 'NOR', kind: 'nor' },
    { label: 'XOR', kind: 'xor' },
  ]],
  ['Ports, Supplies & Blocks', [
    { label: 'VDD', kind: 'vdd' },
    { label: 'GND', kind: 'gnd' },
    { label: 'Port (In)', kind: 'port', port_side: 'left' },
    { label: 'Port (Out)', kind: 'port', port_side: 'right' },
    { label: 'Module', kind: 'module' },
  ]],
];

// Binds this file's controls; called once per session, after the views exist.
export function bindSidebar() {
  listen(window, 'mousemove', (ev) => { tabCycle.x = ev.clientX; tabCycle.y = ev.clientY; }, { passive: true });

  // Toolbar & Inspector handlers
  $('btnFileMenu').addEventListener('click', (ev) => {
    ev.stopPropagation();
    $('addPalette').classList.add('hidden');
    $('fileMenu').classList.toggle('hidden');
  });

  $('btnImportSch').addEventListener('click', () => {
    $('fileMenu').classList.add('hidden');
    $('schFileInput').click();
  });
  $('schFileInput').addEventListener('change', async (e) => {
    const f = e.target.files?.[0];
    if (!f) return;
    try {
      const isSch = /\.sch$/i.test(f.name);
      const stem = f.name.replace(/\.(sch|sp|cir|spice|net)$/i, '');
      const endpoint = isSch ? '/api/import-xschem' : '/api/import-spice';
      const data = await apiPost(endpoint, {
        content: await f.text(),
        slug: stem,
        name: stem,
        show_grid: state.showGrid,
      });
      state.activeFile = `circuits/${stem}.schematic.json`;
      state.cam.initialized = false;
      applyResponse(data);
      showToast(`Imported ${f.name}`);
    } catch (err) {
      showToast(`Import failed: ${err.message}`);
    }
    e.target.value = '';
  });

  $('btnUndo').addEventListener('click', doUndo);
  $('btnRedo').addEventListener('click', doRedo);

  $('btnAutoPlace').addEventListener('click', async () => {
    try {
      const data = await apiPost('/api/autoplace', {
        schematic: state.schematic,
        show_grid: state.showGrid,
      });
      applyResponse(data);
      showToast('Auto-placed & rerouted');
    } catch (err) {
      showToast(`Auto-place failed: ${err.message}`);
    }
  });

  $('btnToggleHops').addEventListener('click', () => {
    const next = state.schematic.options.crossing_style === 'hop' ? 'straight' : 'hop';
    mutate({ op: 'set_crossing_style', style: next });
  });

  $('btnToggleRails').addEventListener('click', () => {
    const next = !state.schematic.options.align_local_supplies;
    mutate({ op: 'set_align_supplies', align: next });
  });

  $('btnTogglePortSymbols').addEventListener('click', () => {
    const next = state.schematic.options.port_dir_symbols === false;
    mutate({ op: 'set_port_symbols', enabled: next });
  });

  $('btnProbeVis').addEventListener('click', () => {
    state.showAllProbes = !state.showAllProbes;
    updateToolbarToggles();
    updateProbeVisibility($('svgHost').querySelector('svg'));
  });

  $('btnToggleGrid').addEventListener('click', () => {
    state.showGrid = !state.showGrid;
    mutate({ op: 'reroute' });
  });

  $('btnPinJumpComp').addEventListener('click', () => {
    if (state.selectedPin) selectComponent(state.selectedPin.comp);
  });
  $('btnProbePinCurrent').addEventListener('click', () => {
    if (state.selectedPin) {
      mutate({ op: 'add_probe', kind: { type: 'current', comp_id: state.selectedPin.comp, pin: state.selectedPin.pin } });
      showToast(`Added current probe on ${state.selectedPin.comp}.${state.selectedPin.pin}`);
    }
  });
  $('btnProbePinNetVoltage').addEventListener('click', () => {
    if (!state.selectedPin) return;
    const connNet = state.schematic.nets.find((n) =>
      n.pins.some((pr) => pr.comp === state.selectedPin.comp && pr.pin === state.selectedPin.pin)
    );
    if (connNet) {
      mutate({ op: 'add_probe', kind: { type: 'voltage', net_id: connNet.id } });
      showToast(`Added voltage probe on net ${connNet.name}`);
    }
  });

  $('btnSave').addEventListener('click', async () => {
    $('fileMenu').classList.add('hidden');
    try {
      const res = await apiPost('/api/save', {
        path: state.activeFile,
        schematic: state.schematic,
        export_assets: true,
      });
      showToast(`Saved: ${(res.saved || []).join(', ')}`);
    } catch (err) {
      showToast(`Save failed: ${err.message}`);
    }
  });

  $('btnRotate').addEventListener('click', () => state.selectedComp && mutate({ op: 'rotate_comp', id: state.selectedComp }));
  $('btnFlip').addEventListener('click', () => state.selectedComp && mutate({ op: 'flip_comp', id: state.selectedComp }));
  $('btnDupComp').addEventListener('click', async () => {
    const c = state.schematic?.components?.find((x) => x.id === state.selectedComp);
    if (!c) return;
    const [fw] = compFootprint(c);
    await mutate({
      op: 'add_comp',
      kind: c.kind,
      gx: c.gx + fw + 1,
      gy: c.gy,
      rot: c.rot,
      flip: c.flip,
      port_side: c.port_side,
      block_pins: c.block_pins || [],
    });
    showToast(`Duplicated ${c.id}`);
  });
  $('btnDelComp').addEventListener('click', async () => {
    if (!state.selectedComp) return;
    const id = state.selectedComp;
    state.selectedComp = null;
    await mutate({ op: 'remove_comp', id });
    showToast(`Deleted ${id}`);
  });
  $('btnRenameComp').addEventListener('click', () => {
    if (!state.selectedComp) return;
    const next = $('compIdInput').value.trim();
    if (!next || next === state.selectedComp) return;
    const oldId = state.selectedComp;
    state.selectedComp = next;
    mutate({ op: 'rename_comp', id: oldId, new_id: next });
  });
  $('btnAddParam').addEventListener('click', () => {
    if (!state.selectedComp) return;
    const k = $('paramKeyInput').value.trim();
    const v = $('paramValInput').value.trim();
    if (!k) return;
    $('paramKeyInput').value = '';
    $('paramValInput').value = '';
    mutate({ op: 'set_comp_param', id: state.selectedComp, key: k, value: v || null });
  });
  $('btnModuleExpand').addEventListener('click', () => {
    const c = selectedModule();
    if (c) mutate({ op: c.nest?.expanded ? 'collapse_module' : 'expand_module', id: c.id });
  });
  $('btnModuleFit').addEventListener('click', () => {
    const c = selectedModule();
    if (c) mutate({ op: 'fit_module', id: c.id });
  });
  $('btnModuleAutoplace').addEventListener('click', () => {
    const c = selectedModule();
    if (c) mutate({ op: 'autoplace_module', id: c.id });
  });
  $('btnAddBlockPin').addEventListener('click', () => {
    const c = state.schematic?.components?.find((x) => x.id === state.selectedComp && x.kind === 'module');
    if (!c) return;
    const name = $('bpNameInput').value.trim();
    const side = $('bpSideSelect').value;
    if (!name) return;
    $('bpNameInput').value = '';
    const pins = [...(c.block_pins || []), { name, side }];
    mutate({ op: 'set_module_pins', id: c.id, pins });
  });
  $('btnResetLabelPos').addEventListener('click', () => {
    if (state.selectedComp) {
      mutate({ op: 'set_label_offset', id: state.selectedComp, offset: null });
      showToast('Reset label to default position');
    }
  });
  $('btnApplyLabel').addEventListener('click', () => {
    if (state.selectedComp) {
      mutate({ op: 'set_label', id: state.selectedComp, label_tex: $('compLabelTex').value });
    }
  });
  $('portDirSelect').addEventListener('change', () => {
    if (state.selectedComp) {
      mutate({ op: 'set_port_dir', id: state.selectedComp, dir: $('portDirSelect').value });
    }
  });
  $('portSideSelect').addEventListener('change', () => {
    if (state.selectedComp) {
      mutate({ op: 'set_port_side', id: state.selectedComp, side: $('portSideSelect').value });
    }
  });

  $('btnRenameNet').addEventListener('click', () => {
    if (!state.selectedNet) return;
    const name = $('netNameInput').value.trim();
    if (name) mutate({ op: 'rename_net', net_id: state.selectedNet, name });
  });
  $('btnDisconnectPin').addEventListener('click', () => {
    if (state.selectedPin) {
      mutate({ op: 'disconnect_pin', pin: state.selectedPin });
      showToast(`Disconnected ${state.selectedPin.comp}.${state.selectedPin.pin}`);
    }
  });

  (function buildPalette() {
    const pop = $('addPalette');
    PALETTE_GROUPS.forEach(([title, items]) => {
      const hdr = document.createElement('div');
      hdr.className = 'palette-group-title';
      hdr.textContent = title;
      pop.appendChild(hdr);
      const grid = document.createElement('div');
      grid.className = 'palette-grid';
      items.forEach((item) => {
        // A card: the name over the symbol (drawn when the gallery first opens, see drawPalette).
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'palette-btn';
        b.title = `Add ${item.label}: click, then click where it goes (Shift keeps adding)`;
        const name = document.createElement('span');
        name.className = 'palette-name';
        name.textContent = item.label;
        b.append(name);
        b._spec = symbolSpec(item);
        b.addEventListener('click', (ev) => {
          ev.stopPropagation();
          setPlacingSpec(item);
        });
        grid.appendChild(b);
      });
      pop.appendChild(grid);
    });
  })();

  // Each card's symbol, drawn by schem's renderer once the gallery is on screen (its size comes
  // from the drawing's own bounds).
  function drawPalette() {
    for (const b of $('addPalette').querySelectorAll('.palette-btn')) {
      if (b.querySelector('svg')) continue;
      const sym = symbolSvg(b._spec, 24);
      if (!sym) continue;
      const svg = document.createElementNS(SVG_NS, 'svg');
      svg.setAttribute('class', 'palette-sym');
      svg.setAttribute('aria-hidden', 'true');
      svg.innerHTML = sym.svg;
      b.append(svg);
      const box = svg.getBBox();
      if (box.width || box.height) {
        const pad = 2;
        svg.setAttribute('viewBox', `${box.x - pad} ${box.y - pad} ${box.width + 2 * pad} ${box.height + 2 * pad}`);
      }
    }
  }

  $('btnAddMenu').addEventListener('click', (ev) => {
    ev.stopPropagation();
    $('fileMenu').classList.add('hidden');
    $('addPalette').classList.toggle('hidden');
    if (!$('addPalette').classList.contains('hidden')) drawPalette();
  });
  listen(window, 'click', (ev) => {
    if (!ev.target.closest('.add-wrap')) $('addPalette').classList.add('hidden');
    if (!ev.target.closest('.menu-wrap')) $('fileMenu').classList.add('hidden');
  });
  $('btnWireMode').addEventListener('click', () => setWireMode(!state.wireMode, false));
  $('btnNewSchem').addEventListener('click', async () => {
    $('fileMenu').classList.add('hidden');
    try {
      const data = await apiPost('/api/new-schematic', {
        slug: 'untitled',
        name: 'Untitled Schematic',
        show_grid: state.showGrid,
      });
      state.activeFile = 'circuits/untitled.schematic.json';
      state.cam.initialized = false;
      clearSelection();
      applyResponse(data);
      showToast('Created blank schematic');
    } catch (err) {
      showToast(err.message);
    }
  });
  $('btnExportSpice').addEventListener('click', async () => {
    $('fileMenu').classList.add('hidden');
    try {
      const res = await apiPost('/api/export-spice', { schematic: state.schematic });
      state.lastSpice = res;
      $('spicePre').textContent = res.spice || '';
      $('spiceModal').classList.remove('hidden');
    } catch (err) {
      showToast(`SPICE export failed: ${err.message}`);
    }
  });
  $('btnCloseSpice').addEventListener('click', () => $('spiceModal').classList.add('hidden'));
  $('btnCopySpice').addEventListener('click', async () => {
    if (!state.lastSpice?.spice) return;
    await navigator.clipboard?.writeText(state.lastSpice.spice).catch(() => {});
    showToast('Copied SPICE netlist');
  });
  $('btnDownloadSpice').addEventListener('click', () => {
    if (!state.lastSpice?.spice) return;
    const blob = new Blob([state.lastSpice.spice], { type: 'text/plain;charset=utf-8' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = state.lastSpice.filename || 'circuit.sp';
    a.click();
    URL.revokeObjectURL(a.href);
  });

  $('btnClearWaypoints').addEventListener('click', () => {
    if (state.selectedNet) mutate({ op: 'clear_net_waypoints', net_id: state.selectedNet });
  });
  $('btnProbeNetVoltage').addEventListener('click', () => {
    if (state.selectedNet) {
      mutate({ op: 'add_probe', kind: { type: 'voltage', net_id: state.selectedNet } });
      showToast('Added voltage probe');
    }
  });
  $('btnToggleBus').addEventListener('click', () => {
    if (state.selectedNet) {
      const w = parseInt($('busWidthInput').value, 10);
      mutate({ op: 'toggle_bus_net', net_id: state.selectedNet, width: Number.isFinite(w) ? w : null });
    }
  });
  $('btnSetBusWidth').addEventListener('click', () => {
    if (state.selectedNet) {
      const w = parseInt($('busWidthInput').value, 10);
      mutate({ op: 'toggle_bus_net', net_id: state.selectedNet, width: Number.isFinite(w) ? w : null });
    }
  });

  // Global Escape capture + keyboard shortcuts
  listen(window, 'keydown', (ev) => {
    // Shortcuts belong to the canvas: none while it is not on the page.
    if (!$('stageViewport')?.isConnected) return;
    if (ev.key === ' ') {
      if (!document.activeElement || !['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement.tagName)) {
        state.spaceDown = true;
      }
    }
    if (ev.key === 'Escape') {
      ev.preventDefault();
      if (!$('noteModal').classList.contains('hidden')) {
        closeNoteModal(null);
        return;
      }
      if (!$('spiceModal').classList.contains('hidden')) {
        $('spiceModal').classList.add('hidden');
        return;
      }
      if (!$('fileMenu').classList.contains('hidden') || !$('addPalette').classList.contains('hidden') || !$('optimizerMenu').classList.contains('hidden')) {
        $('fileMenu').classList.add('hidden');
        $('addPalette').classList.add('hidden');
        $('optimizerMenu').classList.add('hidden');
        return;
      }
      if (state.activeDragCancel) {
        state.activeDragCancel();
        return;
      }
      if (state.noteMode) { setNoteMode(false); return; }
      if (state.placingSpec) { setPlacingSpec(null); return; }
      if (state.wireMode) { setWireMode(false); return; }
      if (document.activeElement && ['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement.tagName)) {
        document.activeElement.blur();
      }
      clearSelection();
      return;
    }
    if (!$('noteModal').classList.contains('hidden')) return;
    if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === 'z') {
      ev.preventDefault();
      if (ev.shiftKey) doRedo();
      else doUndo();
      return;
    }
    if (document.activeElement && ['INPUT', 'TEXTAREA', 'SELECT', '[contenteditable]'].includes(document.activeElement.tagName)) return;
    if (ev.key === 'p' || ev.key === 'P') {
      ev.preventDefault();
      setPreviewMode(!state.previewMode, true);
      return;
    }
    if (ev.key === 'n' || ev.key === 'N') {
      setNoteMode(!state.noteMode);
      return;
    }
    if (state.previewMode) return;
    if (ev.key === 'Tab' && !ev.ctrlKey && !ev.metaKey && !ev.altKey) {
      const comps = state.schematic?.components || [];
      if (!comps.length) return;
      ev.preventDefault();
      let ids = [];
      if (tabCycle.x != null) {
        for (const el of document.elementsFromPoint(tabCycle.x, tabCycle.y)) {
          const g = el.closest && el.closest('#svgHost [data-comp]');
          const id = g && g.getAttribute('data-comp');
          if (id && !ids.includes(id) && comps.some((c) => c.id === id)) ids.push(id);
        }
      }
      if (ids.length < 2) {
        ids = [...comps].sort((a, b) => (a.gy - b.gy) || (a.gx - b.gx) || a.id.localeCompare(b.id)).map((c) => c.id);
      }
      const i = ids.indexOf(state.selectedComp);
      const next = i < 0 ? (ev.shiftKey ? ids.length - 1 : 0) : (i + (ev.shiftKey ? -1 : 1) + ids.length) % ids.length;
      selectComponent(ids[next]);
      showToast(`${ids[next]}  (${next + 1}/${ids.length})`);
      return;
    }
    if (ev.key === 'w' || ev.key === 'W') { setWireMode(!state.wireMode, false); return; }
    if (!state.selectedComp) return;
    if (ev.key === 'r' || ev.key === 'R') mutate({ op: 'rotate_comp', id: state.selectedComp });
    if (ev.key === 'f' || ev.key === 'F') mutate({ op: 'flip_comp', id: state.selectedComp });
    if (ev.key === 'd' || ev.key === 'D') $('btnDupComp').click();
    if (ev.key === 'Delete' || ev.key === 'Backspace') $('btnDelComp').click();
  }, { capture: true });

  listen(window, 'keyup', (ev) => {
    if (ev.key === ' ') state.spaceDown = false;
  });

  // Floating zoom controls
  $('btnZoomIn').addEventListener('click', () => {
    const vp = $('stageViewport');
    zoomAtViewportPoint(vp.clientWidth / 2, vp.clientHeight / 2, 1.18);
  });
  $('btnZoomOut').addEventListener('click', () => {
    const vp = $('stageViewport');
    zoomAtViewportPoint(vp.clientWidth / 2, vp.clientHeight / 2, 1 / 1.18);
  });
  $('btnZoomFit').addEventListener('click', fitCameraToSchematic);
  $('zoomLabel').addEventListener('click', fitCameraToSchematic);

  listen(window, 'resize', applyCamera);



}
