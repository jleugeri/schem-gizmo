import { $, every, host, listen, onTeardown, viewRoots } from './host.js';
import { SVG_NS, apiPost, applyResponse, backend, saveWasmDraft, showToast, state } from './app.js';
import { setPlacingSpec, setWireMode, svgPointFromEvent, updateProbeVisibility } from './canvas.js';
import { clearSelection, mutate, selectComponent } from './sidebar.js';

export function gridToSvg(gx, gy) {
  return [state.svgMeta.ox + gx * state.svgMeta.cellPx, state.svgMeta.oy + gy * state.svgMeta.cellPx];
}
export function svgToGrid(x, y) {
  return [Math.round((x - state.svgMeta.ox) / state.svgMeta.cellPx), Math.round((y - state.svgMeta.oy) / state.svgMeta.cellPx)];
}
export function escapeHtml(t) {
  return String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
}

export function drawIssueAndNoteMarkers(svg) {
  svg.querySelector('#issue-markers')?.remove();
  const g = document.createElementNS(SVG_NS, 'g');
  g.id = 'issue-markers';
  (state.issues || []).filter((i) => i.at && i.severity !== 'info').forEach((i) => {
    const c = document.createElementNS(SVG_NS, 'circle');
    c.setAttribute('cx', i.at[0]);
    c.setAttribute('cy', i.at[1]);
    c.setAttribute('r', '9');
    c.setAttribute('fill', 'none');
    c.setAttribute('stroke', i.severity === 'error' ? '#dc2626' : '#d97706');
    c.setAttribute('stroke-width', '2');
    c.setAttribute('stroke-dasharray', i.severity === 'error' ? '' : '3 2');
    c.setAttribute('class', 'issue-marker');
    const t = document.createElementNS(SVG_NS, 'title');
    t.textContent = `[${i.severity}] ${i.message}`;
    c.appendChild(t);
    g.appendChild(c);
  });
  svg.appendChild(g);
  renderNoteOverlay();
  renderIssuesAndNotes();
}

export function renderIssuesAndNotes() {
  const issues = state.issues || [];
  const errs = issues.filter((i) => i.severity === 'error').length;
  const warns = issues.filter((i) => i.severity === 'warn').length;
  const badge = $('issuesBadge');
  badge.textContent = errs + warns === 0 ? 'no issues' : `${errs} error${errs === 1 ? '' : 's'} · ${warns} warning${warns === 1 ? '' : 's'}`;
  badge.className = errs > 0 ? 'badge warn' : (warns > 0 ? 'badge' : 'badge ok');
  const list = $('issuesList');
  if (list) {
    const shown = issues.filter((i) => i.severity !== 'info');
    list.innerHTML = shown.length ? '<div class="prop-label" style="margin-bottom:4px">Layout issues</div>' : '';
    shown.forEach((i) => {
      const row = document.createElement('div');
      row.className = 'issue-row';
      row.innerHTML = `<span class="sev ${i.severity}">${i.severity}</span>${escapeHtml(i.message)}`;
      row.addEventListener('click', () => {
        const id = (i.ids || []).find((x) => state.schematic?.components?.some((c) => c.id === x));
        if (id) selectComponent(id);
      });
      list.appendChild(row);
    });
  }
  const nl = $('notesList');
  if (nl) {
    const notes = allNotes();
    nl.innerHTML = notes.length ? '<div class="prop-label" style="margin-bottom:4px">Annotations</div>' : '';
    // Notes scroll in a small box instead of pushing the rest of the sidebar down.
    const box = document.createElement('div');
    box.className = 'notes-scroll';
    if (notes.length) nl.appendChild(box);
    notes.forEach((n) => {
      const row = document.createElement('div');
      row.className = 'issue-row';
      row.className = 'issue-row note-row' + (noteLevel(n) >= 0.5 ? ' on' : '') + (noteVisible(n) ? '' : ' gone');
      row.innerHTML = `<span class="sev ${n.resolved ? 'info' : 'warn'}">#${n.id}</span><span class="note-row-text">${noteTextHtml(n.text)}</span>`
        + `<button type="button" class="note-row-del" title="Delete annotation ${n.id}">×</button>`
        + (n.resolved ? `<div class="muted">✓ ${escapeHtml(n.reply || 'resolved')}</div>` : '');
      row.title = 'Click to open this annotation';
      row.addEventListener('click', () => { setNoteLevel(n, 1); renderIssuesAndNotes(); });
      row.querySelector('.note-row-del').addEventListener('click', async (ev) => {
        ev.stopPropagation();
        try { await apiPost('/api/annotations/delete', { id: n.id }); refreshNotes(); }
        catch (e) { showToast(`Delete failed: ${e.message}`); }
      });
      box.appendChild(row);
    });
  }
}

export async function refreshNotes() {
  if (backend.mode === 'wasm') return;
  try {
    const r = await fetch('/api/annotations');
    if (!r.ok) return;
    state.notes = (await r.json()).annotations || [];
    if (state.schematic) state.schematic.annotations = state.notes;
    const svg = $('svgHost')?.querySelector('svg');
    if (svg) drawIssueAndNoteMarkers(svg);
  } catch (_) {}
}

export function setNoteMode(on) {
  state.noteMode = on;
  $('btnNote').classList.toggle('active', on);
  $('stageViewport').classList.toggle('note-mode', on);
}

export function setupLiveFeatures() {
  $('btnNote').addEventListener('click', () => setNoteMode(!state.noteMode));
  $('issuesBadge').addEventListener('click', () => {
    clearSelection();
    $('issuesList')?.scrollIntoView({ behavior: 'smooth' });
  });
  $('netDrawSelect').addEventListener('change', () => {
    const net = state.schematic?.nets?.find((n) => n.id === state.selectedNet);
    if (net) mutate({ op: 'set_net_draw', net_id: net.id, draw: $('netDrawSelect').value });
  });

  // Net-cut optimizer menu (⚙ button or right-click on the Nets header).
  const CW_FIELDS = [
    ['crossing', 'Crossing', 'per wire crossing'],
    ['cut', 'Break', 'per break in a cut net (k parts = k-1 breaks)'],
    ['length', 'Length', 'per grid cell of wire'],
    ['bend', 'Bend', 'per wire bend'],
    ['min_gain', 'Min gain', 'score drop a cut must achieve'],
  ];
  const cwGrid = $('cwGrid');
  CW_FIELDS.forEach(([key, label, hint]) => {
    const l = document.createElement('span');
    l.className = 'prop-label';
    l.textContent = label;
    l.title = hint;
    const inp = document.createElement('input');
    inp.type = 'number'; inp.step = '0.05'; inp.min = '0'; inp.id = `cw_${key}`; inp.title = hint;
    inp.style.width = '80px';
    cwGrid.appendChild(l); cwGrid.appendChild(inp);
  });
  // Auto-placement penalties (PlaceWeights); used by the next auto-place.
  const PW_FIELDS = [
    ['wirelength', 'Wirelength', 'per cell of half-perimeter wirelength'],
    ['crossing', 'Crossing', 'per estimated wire crossing'],
    ['pmos_above', 'PMOS above', 'PMOS placed below the NMOS it drives'],
    ['drain_align', 'Drain align', 'drain-to-drain misalignment'],
    ['series_dx', 'Series dx', 'series devices not in one column'],
    ['series_dy', 'Series dy', 'series devices not stacked closely'],
    ['area', 'Area', 'bounding-box area'],
    ['pair_row', 'Pair row', 'matched pair not on one row'],
    ['pair_orient', 'Pair orient', 'mirror gates not facing / diff gates not outward'],
    ['pair_gap', 'Pair gap', 'pair spacing other than 3 cells'],
    ['pair_axis', 'Pair axis', 'stacked pairs off a common axis'],
    ['pair_cross', 'Pair cross', 'stacked pairs crossed over'],
    ['tail_center', 'Tail center', 'tail device off the pair axis'],
    ['supply_row', 'Supply row', 'VDD/GND-tied parts off the top/bottom row'],
    ['pin_clash', 'Pin clash', 'pins of different nets on one point'],
  ];
  PW_FIELDS.forEach(([key, label, hint]) => {
    const l = document.createElement('span');
    l.className = 'prop-label';
    l.textContent = label;
    l.title = hint;
    const inp = document.createElement('input');
    inp.type = 'number'; inp.step = '0.5'; inp.min = '0'; inp.id = `pw_${key}`; inp.title = hint;
    inp.style.width = '80px';
    $('pwGrid').appendChild(l); $('pwGrid').appendChild(inp);
  });
  const fillPlaceWeights = () => {
    const w = state.schematic?.options?.place_weights || {};
    PW_FIELDS.forEach(([key]) => { $(`pw_${key}`).value = w[key] == null ? '' : String(Math.round(w[key] * 1000) / 1000); });
  };
  const pwAction = () => {
    const weights = {};
    PW_FIELDS.forEach(([key]) => {
      const v = parseFloat($(`pw_${key}`).value);
      if (Number.isFinite(v)) weights[key] = v;
    });
    return { op: 'set_place_weights', weights };
  };
  $('btnPwReset').addEventListener('click', async () => {
    await mutate({ op: 'set_place_weights', reset: true });
    fillPlaceWeights();
  });
  const openOptimizer = () => {
    fillPlaceWeights();
    const w = state.schematic?.options?.cut_weights || {};
    $('cwAuto').checked = w.auto_cut !== false;
    CW_FIELDS.forEach(([key]) => { $(`cw_${key}`).value = w[key] == null ? '' : String(Math.round(w[key] * 1000) / 1000); });
    $('optimizerMenu').classList.remove('hidden');
  };
  const cwAction = () => {
    const a = { op: 'set_cut_weights', auto_cut: $('cwAuto').checked };
    CW_FIELDS.forEach(([key]) => {
      const v = parseFloat($(`cw_${key}`).value);
      if (Number.isFinite(v)) a[key] = v;
    });
    return a;
  };
  $('btnOptimizer').addEventListener('click', (ev) => {
    ev.stopPropagation();
    if ($('optimizerMenu').classList.contains('hidden')) openOptimizer();
    else $('optimizerMenu').classList.add('hidden');
  });
  $('netsSectionTitle').addEventListener('contextmenu', (ev) => { ev.preventDefault(); openOptimizer(); });
  $('optimizerMenu').addEventListener('click', (ev) => ev.stopPropagation());
  listen(document, 'click', () => $('optimizerMenu').classList.add('hidden'));
  $('btnCwApply').addEventListener('click', async () => {
    await mutate(cwAction());
    await mutate(pwAction());
    $('optimizerMenu').classList.add('hidden');
  });
  $('btnCutNow').addEventListener('click', async () => {
    await mutate(cwAction());
    await mutate({ op: 'optimize_cuts' });
    $('optimizerMenu').classList.add('hidden');
    const cut = (state.routed?.nets || []).filter((n) => (n.parts || 1) > 1);
    showToast(cut.length ? `Cut: ${cut.map((n) => `${n.name} (${n.parts})`).join(', ')}` : 'No cut improves the drawing');
  });

  const host = $('svgHost');
  // Coordinate + pin readout under the cursor.
  host.addEventListener('pointermove', (ev) => {
    const svg = host.querySelector('svg');
    if (!svg) return;
    const p = svgPointFromEvent(svg, ev);
    const [gx, gy] = svgToGrid(p.x, p.y);
    let txt = `gx ${gx}, gy ${gy}`;
    const pinEl = ev.target.closest && ev.target.closest('.schem-pin-hit');
    if (pinEl) {
      const comp = pinEl.getAttribute('data-comp');
      const pin = pinEl.getAttribute('data-pin');
      const net = state.schematic?.nets?.find((n) => n.pins.some((q) => q.comp === comp && q.pin === pin));
      txt += ` · ${comp}.${pin} (${net ? net.name : 'unconnected'})`;
    } else {
      const compEl = ev.target.closest && ev.target.closest('.schem-comp');
      const netEl = ev.target.closest && ev.target.closest('.schem-net');
      if (compEl) txt += ` · ${compEl.getAttribute('data-comp') || ''}`;
      else if (netEl) txt += ` · net ${netEl.getAttribute('data-net-name') || ''}`;
    }
    $('coordFooter').textContent = txt;
  });
  host.addEventListener('pointerleave', () => { $('coordFooter').textContent = ''; });

  // Hover readout: the voltage of a probed wire, the current of a probed pin. Hit-tested
  // geometrically because preview mode turns pointer events off on wires and pins.
  host.addEventListener('pointermove', (ev) => showHoverReadout(ev));
  host.addEventListener('pointerleave', () => hideHoverReadout());

  // Note tool: capture the click before any other handler.
  host.addEventListener('pointerdown', async (ev) => {
    if (!state.noteMode || ev.button !== 0) return;
    ev.stopPropagation();
    ev.preventDefault();
    const svg = host.querySelector('svg');
    if (!svg) return;
    const p = svgPointFromEvent(svg, ev);
    const [gx, gy] = svgToGrid(p.x, p.y);
    const el = ev.target.closest && (ev.target.closest('[data-comp]') || ev.target.closest('[data-net]'));
    const pinEl = ev.target.closest && ev.target.closest('.schem-pin-hit');
    const target = pinEl
      ? `${pinEl.getAttribute('data-comp')}.${pinEl.getAttribute('data-pin')}`
      : (el ? (el.getAttribute('data-comp') || el.getAttribute('data-net-name') || el.getAttribute('data-net')) : null);
    setNoteMode(false);
    const text = await askNote(`Annotation at (${gx},${gy})${target ? ' on ' + target : ''} (inline $TeX$ works)`);
    if (!text || !text.trim()) return;
    try {
      await apiPost('/api/annotations', { gx, gy, target, text: text.trim() });
      showToast('Annotation saved; Claude reads it with get_annotations');
      refreshNotes();
    } catch (e) { showToast(`Annotation failed: ${e.message}`); }
  }, { capture: true });

  // Live session: follow circuit + signal values + preview mode changes from MCP or other tabs.
  every(async () => {
    if (backend.mode === 'wasm') return;
    try {
      const r = await fetch('/api/live');
      if (!r.ok) return;
      const j = await r.json();
      if (typeof j.live === 'boolean' && j.live !== state.live) {
        state.live = j.live;
        updateLiveUi();
      }
      if (j.version !== state.version) {
        state.version = j.version;
        const params = new URLSearchParams();
        params.set('grid', state.showGrid ? '1' : '0');
        const res = await fetch(`/api/workspace?${params.toString()}`);
        const data = await res.json();
        applyResponse(data);
        refreshNotes();
      } else if (typeof j.values_version === 'number' && j.values_version !== state.valuesVersion) {
        state.valuesVersion = j.values_version;
        state.values = (j.values && typeof j.values === 'object') ? { ...j.values } : {};
        state.caption = j.caption || null;
        if (typeof j.preview_mode === 'boolean') state.previewMode = j.preview_mode;
        applyPreviewUi();
        renderSignalPanel();
        applySignalValues();
      }
    } catch (_) {}
  }, 400);
}

// Value / probe key name of a net: module path + local name ("F", "FULL/HALF/Fb").
export function netPrefix(id) {
  const i = id.lastIndexOf('/');
  return i < 0 ? '' : id.slice(0, i + 1);
}
export function netKeyName(net) {
  return netPrefix(net.id) + net.name;
}

// Nets that are one node across module boundaries (outer net with pin M.p <-> inner net
// with boundary port M/p), outermost first. Cached per schematic object.
export let aliasCache = { schem: null, groups: [] };
export function netAliasGroups() {
  const schem = state.schematic;
  if (!schem) return [];
  if (aliasCache.schem === schem) return aliasCache.groups;
  const nets = schem.nets || [];
  const pinNet = new Map();
  nets.forEach((n, i) => (n.pins || []).forEach((p) => pinNet.set(`${p.comp}.${p.pin}`, i)));
  const parent = nets.map((_, i) => i);
  const find = (x) => { while (parent[x] !== x) { parent[x] = parent[parent[x]]; x = parent[x]; } return x; };
  for (const c of schem.components || []) {
    if (c.kind !== 'module') continue;
    for (const [key, outer] of pinNet) {
      if (!key.startsWith(c.id + '.')) continue;
      const pin = key.slice(c.id.length + 1);
      const inner = pinNet.get(`${c.id}/${pin}.p`);
      if (inner === undefined) continue;
      const a = find(outer), b = find(inner);
      if (a !== b) parent[b] = a;
    }
  }
  const byRoot = new Map();
  nets.forEach((n, i) => {
    const r = find(i);
    if (!byRoot.has(r)) byRoot.set(r, []);
    byRoot.get(r).push(n);
  });
  const depth = (n) => (n.id.match(/\//g) || []).length;
  const groups = [...byRoot.values()].map((g) => g.sort((a, b) => depth(a) - depth(b)));
  aliasCache = { schem, groups };
  return groups;
}

// Values with every net-alias key filled in from whichever member key is set
// (an explicitly set key wins; otherwise the outermost member's value).
export function effectiveValues() {
  const vals = { ...(state.values || {}) };
  const groupVal = new Map();
  for (const g of netAliasGroups()) {
    const keys = g.map((n) => `v(${netKeyName(n)})`);
    const src = keys.find((k) => k in vals);
    if (src === undefined) continue;
    for (const k of keys) if (!(k in vals)) vals[k] = vals[src];
    groupVal.set(g, vals[src]);
  }
  return { vals, groupVal };
}

export function applySignalValues() {
  const svg = $('svgHost')?.querySelector('svg');
  if (!svg) return;
  const kf = state.keyframes || { base: {}, keys: {} };
  const { vals } = effectiveValues();
  applyKeyframesToSvg(svg, kf, vals, state.animPhase, state.probeValMirrors);
  updateNoteLevels();

  // Tint the wires of every net that has a value (directly or through an alias) and give
  // nets without their own voltage-probe overlay the same glow the probes draw.
  // A voltage probe's overlay (svg_emit.rs) covers every net joined to it through module ports.
  const probedNets = new Set();
  const probeRoots = new Set((state.schematic?.probes || [])
    .filter((p) => p.kind?.type === 'voltage' && p.show_path_effect)
    .map((p) => p.kind.net_id));
  for (const g of netAliasGroups()) {
    if (g.some((n) => probeRoots.has(n.id))) g.forEach((n) => probedNets.add(n.id));
  }
  const glowFilter = ensureGlowFilter(svg);
  (state.schematic?.nets || []).forEach((net) => {
    const netEl = svg.querySelector(`.schem-net[data-net="${CSS.escape(net.id)}"]`);
    if (!netEl) return;
    netEl.querySelectorAll('.net-v-glow').forEach((g) => g.remove());
    const vKey = `v(${netKeyName(net)})`;
    const has = vKey in vals;
    const v = has ? vals[vKey] : undefined;
    const floating = has && isFloating(v);
    const col = !has ? null : (floating ? FLOAT_COLOR : voltageColorRgba(v));
    const wires = [...netEl.querySelectorAll('.schem-wire')];
    if (col && !probedNets.has(net.id) && wires.length) {
      const op = floating ? 0.15 : glowOpacity(v);
      for (const w of wires) {
        const g = w.cloneNode(false);
        g.removeAttribute('id');
        g.setAttribute('class', 'net-v-glow');
        g.setAttribute('fill', 'none');
        g.setAttribute('stroke-linecap', 'round');
        g.setAttribute('stroke-linejoin', 'round');
        g.style.cssText = `stroke:${col};stroke-width:6.5;opacity:${op};pointer-events:none;`;
        if (glowFilter) g.setAttribute('filter', 'url(#schem-v-glow)');
        w.parentNode.insertBefore(g, wires[0]);
      }
    }
    wires.forEach((w) => {
      w.style.stroke = col || '';
      w.style.strokeWidth = col ? '2.2' : '';
      w.style.strokeDasharray = floating ? FLOAT_DASH : '';
    });
    netEl.querySelectorAll('.schem-junction').forEach((j) => {
      j.style.fill = col || '';
    });
  });
}

// Glow opacity along the voltage ramp, matching the probe keyframes (svg_emit.rs).
export function glowOpacity(v) {
  const c = [-0.25, 0, 0.5, 1, 1.25], o = [0.75, 0.55, 0.45, 0.55, 0.75];
  if (v <= c[0]) return o[0];
  for (let i = 0; i < c.length - 1; i++) {
    if (v <= c[i + 1]) return o[i] + (o[i + 1] - o[i]) * (v - c[i]) / (c[i + 1] - c[i]);
  }
  return o[o.length - 1];
}

// The blur filter probes use, in user space (a percentage region of a straight wire's
// zero-height bbox is empty). Added or fixed up when the SVG lacks a usable one.
export function ensureGlowFilter(svg) {
  const ns = 'http://www.w3.org/2000/svg';
  let f = svg.querySelector('#schem-v-glow');
  if (!f) {
    let defs = svg.querySelector('defs');
    if (!defs) { defs = document.createElementNS(ns, 'defs'); svg.prepend(defs); }
    f = document.createElementNS(ns, 'filter');
    f.setAttribute('id', 'schem-v-glow');
    const b = document.createElementNS(ns, 'feGaussianBlur');
    b.setAttribute('stdDeviation', '2.8');
    f.appendChild(b);
    defs.appendChild(f);
  }
  if (f.getAttribute('filterUnits') !== 'userSpaceOnUse') {
    const vb = svg.viewBox?.baseVal;
    f.setAttribute('filterUnits', 'userSpaceOnUse');
    f.setAttribute('x', String(vb ? vb.x : 0));
    f.setAttribute('y', String(vb ? vb.y : 0));
    f.setAttribute('width', String(vb ? vb.width : 1e5));
    f.setAttribute('height', String(vb ? vb.height : 1e5));
  }
  return true;
}

export function hoverTipEl() {
  let el = document.getElementById('hoverReadout');
  if (!el) {
    el = document.createElement('div');
    el.id = 'hoverReadout';
    el.className = 'hover-readout hidden';
    document.body.appendChild(el);
  }
  return el;
}
export function hideHoverReadout() {
  hoverTipEl().classList.add('hidden');
}

export function fmtReadout(v) {
  if (v === undefined) return '–';
  return isFloating(v) ? 'Z' : Number(v).toFixed(2);
}

export function texHtml(tex) {
  try { if (window.katex) return window.katex.renderToString(tex, { throwOnError: false }); } catch (_) {}
  return tex;
}

// What is under the cursor: { kind: 'pin', comp, pin } or { kind: 'net', netId } or null.
export function hoverTarget(svg, ev) {
  for (const el of svg.querySelectorAll('.schem-pin-hit')) {
    const r = el.getBoundingClientRect();
    if (ev.clientX >= r.left - 2 && ev.clientX <= r.right + 2 && ev.clientY >= r.top - 2 && ev.clientY <= r.bottom + 2) {
      return { kind: 'pin', comp: el.getAttribute('data-comp'), pin: el.getAttribute('data-pin') };
    }
  }
  const ctm = svg.getScreenCTM();
  if (!ctm) return null;
  const pt = new DOMPoint(ev.clientX, ev.clientY).matrixTransform(ctm.inverse());
  const tol = 7 / (ctm.a || 1);
  let best = null, bestD = tol;
  for (const netEl of svg.querySelectorAll('.schem-net')) {
    for (const w of netEl.querySelectorAll('.schem-wire')) {
      const nums = (w.getAttribute('d') || '').match(/[MLml]|-?[\d.]+/g) || [];
      let prev = null, i = 0;
      while (i < nums.length) {
        const cmd = nums[i++];
        if (!'MLml'.includes(cmd)) break; // arcs (bridge hops): skip the rest of this path
        const x = parseFloat(nums[i++]), y = parseFloat(nums[i++]);
        if (cmd === 'L' && prev) {
          const dx = x - prev[0], dy = y - prev[1];
          const len2 = dx * dx + dy * dy || 1;
          const t = Math.max(0, Math.min(1, ((pt.x - prev[0]) * dx + (pt.y - prev[1]) * dy) / len2));
          const d = Math.hypot(pt.x - (prev[0] + t * dx), pt.y - (prev[1] + t * dy));
          if (d < bestD) { bestD = d; best = netEl.getAttribute('data-net'); }
        }
        prev = [x, y];
      }
    }
  }
  return best ? { kind: 'net', netId: best } : null;
}

export function showHoverReadout(ev) {
  if (document.querySelector('.gz-drag')) return;
  const tip = hoverTipEl();
  const svg = $('svgHost')?.querySelector('svg');
  const schem = state.schematic;
  if (ev.target.closest && ev.target.closest('.gz-ann-pin, .gz-ann-bubble')) { tip.classList.add('hidden'); return; }
  const tgt = svg && schem ? hoverTarget(svg, ev) : null;
  let html = null;
  if (tgt && tgt.kind === 'pin') {
    const pr = (schem.probes || []).find((p) => p.kind?.type === 'current' && p.kind.comp_id === tgt.comp
      && (p.kind.pin === tgt.pin || p.kind.pin === 'thru'));
    if (pr) {
      const key = pr.kind.pin === 'thru' ? `i(${pr.kind.comp_id})` : `i(${pr.kind.comp_id}:${pr.kind.pin})`;
      const label = pr.label_tex ? texHtml(pr.label_tex) : `I(${tgt.comp}.${tgt.pin})`;
      html = `${label} = ${fmtReadout(state.values?.[key])}`;
    }
  } else if (tgt && tgt.kind === 'net') {
    const group = netAliasGroups().find((g) => g.some((n) => n.id === tgt.netId)) || [];
    const ids = new Set(group.map((n) => n.id));
    const pr = (schem.probes || []).find((p) => p.kind?.type === 'voltage' && ids.has(p.kind.net_id));
    if (pr) {
      const { vals } = effectiveValues();
      const net = group.find((n) => n.id === tgt.netId);
      const v = vals[`v(${netKeyName(net)})`];
      const label = pr.label_tex ? texHtml(pr.label_tex) : `V(${netKeyName(net)})`;
      html = `${label} = ${fmtReadout(v)}`;
    }
  }
  if (!html) { tip.classList.add('hidden'); return; }
  tip.innerHTML = html;
  tip.style.left = `${ev.clientX + 14}px`;
  tip.style.top = `${ev.clientY + 12}px`;
  tip.classList.remove('hidden');
}

// ---- Annotations: the shared overlay (web/annotation-layer.js, vendored from gizmos) -------
// Drawn above every label, exactly as in exported gizmos. Two signals per annotation:
// `ann(<id>)` shows / hides it and, for notes, `ann(<id>):active` opens the bubble. Values come
// from the live signal values (Claude, a step, a click, the × button) or the saved defaults.
// Annotations live in the circuit; /api/annotations only refreshes them between reloads.
export function allNotes() {
  return state.schematic?.annotations || state.notes || [];
}
export function noteSignal(k, dflt) {
  const v = state.values?.[k];
  return (typeof v === 'number' && !isNaN(v)) ? v : (dflt ? 1 : 0);
}
export function noteLevel(n) { return noteSignal(`ann(${n.id}):active`, n.active); }
export function noteVisible(n) { return noteSignal(`ann(${n.id})`, n.visible !== false) >= 0.5; }
export function noteTextHtml(text) {
  return window.GizmoAnnotations ? window.GizmoAnnotations.richHtml(text) : escapeHtml(text);
}

export function setNoteLevel(n, v) {
  const k = `ann(${n.id}):active`;
  state.values = { ...(state.values || {}), [k]: v };
  updateNoteLevels();
  renderSignalPanel();
  pushValuesToServer({ values: { [k]: v } }, true);
}

export function renderNoteOverlay() {
  const overlay = $('htmlLabelsOverlay');
  if (!overlay || !state.svgMeta || !window.GizmoAnnotations) return;
  if (state.annLayer) state.annLayer.destroy();
  const list = allNotes().filter((n) => !n.resolved).map((n) => {
    const [x, y] = gridToSvg(n.gx, n.gy);
    return { id: String(n.id), kind: n.kind || 'note', at: [x, y], text: n.text, visible: n.visible !== false, active: !!n.active };
  });
  state.annLayer = window.GizmoAnnotations.createAnnotationLayer(overlay, {
    viewBox: [0, 0, state.svgMeta.vbW, state.svgMeta.vbH],
    annotations: list,
    onActivate: (id, on) => {
      const n = allNotes().find((m) => String(m.id) === id);
      if (n) setNoteLevel(n, on ? 1 : 0);
    },
    snap: ([x, y]) => { const [gx, gy] = svgToGrid(x, y); return gridToSvg(gx, gy); },
    onMove: async (id, [x, y]) => {
      const [gx, gy] = svgToGrid(x, y);
      if (backend.mode === 'wasm') return;
      try { await apiPost('/api/annotations/move', { id: Number(id), gx, gy }); } catch (e) { showToast(`Move failed: ${e.message}`); }
      refreshNotes();
    },
  });
  updateNoteLevels();
}

export function updateNoteLevels() {
  const layer = state.annLayer;
  if (!layer) return;
  // While editing, hidden annotations stay as faint ghosts so they can still be found.
  const ghost = state.previewMode ? 0 : 0.3;
  const attrs = {};
  for (const n of allNotes()) {
    attrs[`@ann:${n.id}.visible`] = noteVisible(n) ? 1 : ghost;
    attrs[`@ann:${n.id}.active`] = noteLevel(n) >= 0.5 ? 1 : 0;
  }
  layer.apply(attrs);
}

export let pushTimer = null;
export async function pushValuesToServer(patch, immediate = false) {
  if (backend.mode === 'wasm') return;
  const send = async () => {
    try {
      const res = await apiPost('/api/values', patch);
      if (typeof res.values_version === 'number') state.valuesVersion = res.values_version;
      if (res.values && typeof res.values === 'object') state.values = { ...res.values };
      if ('caption' in res) state.caption = res.caption || null;
      if (typeof res.preview_mode === 'boolean') state.previewMode = res.preview_mode;
    } catch (_) {}
  };
  if (immediate) {
    clearTimeout(pushTimer);
    await send();
  } else {
    clearTimeout(pushTimer);
    pushTimer = setTimeout(send, 80);
  }
}

export function renderSignalPanel() {
  const panel = $('signalPanel');
  if (!panel) return;
  const kfKeys = Object.keys(state.keyframes?.keys || {}).filter((k) => !k.endsWith(':phase'));
  const activeExtra = Object.keys(state.values || {}).filter((k) => !kfKeys.includes(k) && !k.endsWith(':phase'));
  const netKeys = netAliasGroups()
    .map((g) => `v(${netKeyName(g[0])})`)
    .filter((k) => k !== 'v(vdd)' && k !== 'v(gnd)' && k !== 'v(0)');
  const unprobedNets = netKeys.filter((k) => !kfKeys.includes(k) && !activeExtra.includes(k));
  const keys = [...kfKeys, ...activeExtra];
  if (state.previewMode && (keys.length === 0 || state.showAllNetsSignals)) {
    for (const k of unprobedNets) keys.push(k);
  }

  const show = state.previewMode || Object.keys(state.values || {}).length > 0;
  panel.classList.toggle('hidden', !show);
  if (!show) return;

  panel.innerHTML = '';
  const hdr = document.createElement('div');
  hdr.className = 'signal-panel-hdr';
  hdr.innerHTML = `<span>Signals (${keys.length})</span><div class="spacer"></div>`;
  if (unprobedNets.length > 0) {
    const allBtn = document.createElement('button');
    allBtn.type = 'button';
    allBtn.className = 'sm' + (state.showAllNetsSignals ? ' active' : '');
    allBtn.textContent = state.showAllNetsSignals ? 'All Nets: On' : `+ All Nets (${unprobedNets.length})`;
    allBtn.addEventListener('click', () => {
      state.showAllNetsSignals = !state.showAllNetsSignals;
      renderSignalPanel();
    });
    hdr.appendChild(allBtn);
  }
  const rstBtn = document.createElement('button');
  rstBtn.type = 'button';
  rstBtn.className = 'sm';
  rstBtn.textContent = 'Reset';
  rstBtn.addEventListener('click', async () => {
    state.values = {};
    applySignalValues();
    renderSignalPanel();
    await pushValuesToServer({ reset_values: true }, true);
  });
  hdr.appendChild(rstBtn);
  panel.appendChild(hdr);

  if (keys.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'muted';
    empty.textContent = 'No signals or nets in this schematic yet.';
    panel.appendChild(empty);
    return;
  }

  const grid = document.createElement('div');
  grid.className = 'signal-grid';
  keys.forEach((k) => {
    const stops = state.keyframes?.keys?.[k];
    const lo = stops ? stops[0].coord : (k.startsWith('i(') ? -1 : 0);
    const hi = stops ? stops[stops.length - 1].coord : 1;
    const isCurrent = k.startsWith('i(');
    const noteM = /^ann\((\d+)\)(:active)?$/.exec(k);
    const noteDef = noteM && allNotes().find((n) => String(n.id) === noteM[1]);
    const noteDflt = noteDef ? (noteM[2] ? noteLevel(noteDef) : (noteVisible(noteDef) ? 1 : 0)) : 0;
    const v0 = (k in state.values) ? state.values[k] : noteDflt;
    const isVoltage = k.startsWith('v(');
    const fmt = (val) => (isFloating(val) ? 'Z' : Number(val).toFixed(2));
    const lvl = (val) => (isFloating(val) ? 'Z' : (val >= 0.5 ? '1' : '0'));

    const item = document.createElement('div');
    item.className = 'signal-item';

    const name = document.createElement('span');
    name.textContent = k;

    const tgl = document.createElement('button');
    tgl.type = 'button';
    const tglClass = (val) => 'sm signal-toggle ' + (isFloating(val) ? 'z' : (val >= 0.5 ? 'hi' : 'lo'));
    tgl.className = tglClass(v0);
    tgl.textContent = isCurrent ? '0' : lvl(v0);
    tgl.title = isCurrent ? 'Reset current to 0' : (isVoltage ? 'Cycle 0 / 1 / Z (floating)' : 'Toggle 0 / 1');

    const inp = document.createElement('input');
    inp.type = 'range';
    inp.min = String(lo);
    inp.max = String(hi);
    inp.step = isCurrent ? '0.05' : '0.02';
    inp.value = String(isFloating(v0) ? 0.5 : v0);

    const readout = document.createElement('span');
    readout.className = 'signal-val';
    readout.textContent = fmt(v0);

    const syncItemUi = (val) => {
      readout.textContent = fmt(val);
      if (!isCurrent) {
        tgl.textContent = lvl(val);
        tgl.className = tglClass(val);
      }
    };

    tgl.addEventListener('click', () => {
      const cur = state.values[k] ?? v0;
      const next = isCurrent ? 0
        : isFloating(cur) ? 0
        : cur >= 0.5 ? (isVoltage ? null : 0)
        : 1;
      state.values[k] = next;
      inp.value = String(next === null ? 0.5 : next);
      syncItemUi(next);
      applySignalValues();
      pushValuesToServer({ values: { [k]: next } }, true);
    });
    inp.addEventListener('input', () => {
      const next = parseFloat(inp.value);
      state.values[k] = next;
      syncItemUi(next);
      applySignalValues();
      pushValuesToServer({ values: { [k]: next } }, false);
    });
    inp.addEventListener('change', () => {
      const next = parseFloat(inp.value);
      state.values[k] = next;
      pushValuesToServer({ values: { [k]: next } }, true);
    });

    item.append(name, tgl, inp, readout);
    grid.appendChild(item);
  });
  panel.appendChild(grid);
}

export function applyPreviewUi() {
  for (const r of viewRoots()) r.classList.toggle('preview-mode', !!state.previewMode);
  updateNoteLevels();
  const btn = $('btnPreviewMode');
  if (btn) {
    btn.classList.toggle('active', !!state.previewMode);
    btn.textContent = state.previewMode ? 'Edit' : 'Preview';
  }
  const capEl = $('previewCaption');
  if (capEl) {
    if (state.caption) {
      capEl.textContent = state.caption;
      capEl.classList.remove('hidden');
    } else {
      capEl.classList.add('hidden');
    }
  }
  if (state.previewMode) {
    setPlacingSpec(null);
    setWireMode(false);
    $('fileMenu')?.classList.add('hidden');
    $('addPalette')?.classList.add('hidden');
  }
  const svg = $('svgHost')?.querySelector('svg');
  if (svg) updateProbeVisibility(svg);
}

export function setPreviewMode(on, syncServer = true) {
  state.previewMode = !!on;
  applyPreviewUi();
  renderSignalPanel();
  applySignalValues();
  if (syncServer) {
    pushValuesToServer({ preview_mode: state.previewMode }, true);
  }
}

let lastPhaseT = 0;
let phaseFrame = 0;
// Runs while the canvas is on the page; `resumePhaseLoop` starts it again when it is mounted.
export function tickSignalPhase(now) {
  phaseFrame = 0;
  if (!$('stageViewport')?.isConnected) return;
  const dt = Math.min(0.05, (now - lastPhaseT) / 1000);
  lastPhaseT = now;
  if (advanceCurrentPhase(state.keyframes, state.values, state.animPhase, dt)) applySignalValues();
  phaseFrame = requestAnimationFrame(tickSignalPhase);
}
export function resumePhaseLoop() {
  if (phaseFrame) return;
  lastPhaseT = performance.now();
  phaseFrame = requestAnimationFrame(tickSignalPhase);
}
// In-page note dialog (window.prompt is blocked in embedded browsers).
export let noteResolve = null;
export function closeNoteModal(value) {
  $('noteModal').classList.add('hidden');
  const r = noteResolve;
  noteResolve = null;
  if (r) r(value);
}
export function askNote(title) {
  if (noteResolve) closeNoteModal(null);
  $('noteTitle').textContent = title;
  $('noteText').value = '';
  $('noteModal').classList.remove('hidden');
  setTimeout(() => $('noteText').focus(), 0);
  return new Promise((resolve) => { noteResolve = resolve; });
}
export function updateLiveUi() {
  $('btnNote').classList.toggle('hidden', !state.live);
  $('liveBadge').classList.toggle('hidden', !state.live);
}


// Binds this file's controls; called once per session, after the views exist.
export function bindLive() {
  $('btnPreviewMode').addEventListener('click', () => setPreviewMode(!state.previewMode, true));

  // Continuous animation loop for signed current `:phase` keys
  resumePhaseLoop();
  onTeardown(() => {
    cancelAnimationFrame(phaseFrame);
    phaseFrame = 0;
  });

  $('btnNoteSave').addEventListener('click', () => closeNoteModal($('noteText').value));
  $('btnNoteCancel').addEventListener('click', () => closeNoteModal(null));
  $('noteModal').addEventListener('pointerdown', (ev) => { if (ev.target === $('noteModal')) closeNoteModal(null); });
  $('noteText').addEventListener('keydown', (ev) => {
    if (ev.key === 'Enter' && !ev.shiftKey && !ev.isComposing) {
      ev.preventDefault();
      closeNoteModal($('noteText').value);
    }
  });

  {
    const openLocalBtn = $('btnOpenLocalSchem');
    const localSchemInput = $('schemFileInput');
    if (openLocalBtn && localSchemInput) {
      openLocalBtn.addEventListener('click', () => {
        $('fileMenu').classList.add('hidden');
        localSchemInput.click();
      });
      localSchemInput.addEventListener('change', async (ev) => {
        const f = ev.target.files?.[0];
        localSchemInput.value = '';
        if (!f) return;
        try {
          const text = await f.text();
          if (backend.mode === 'wasm' && backend.session) {
            const data = JSON.parse(backend.session.load_schematic_json(text, state.showGrid));
            saveWasmDraft(data.schematic);
            state.cam.initialized = false;
            clearSelection();
            applyResponse(data);
          } else {
            const schem = JSON.parse(text);
            const data = await apiPost('/api/mutate', {
              schematic: schem,
              action: { op: 'reroute' },
              show_grid: state.showGrid,
            });
            state.cam.initialized = false;
            clearSelection();
            applyResponse(data);
          }
          showToast(`Opened ${f.name}`);
        } catch (err) {
          showToast(`Open failed: ${err.message}`);
        }
      });
    }

    // Open in Studio: a new Gizmo Studio window gets the schematic as an instance of
    // `keyframe-inspector` whose drawing Studio generates from it (schem's adaptor
    // `schem/keyed-svg@1`), so it stays editable there with this editor. Studio says `ready` to the
    // window that opened it and is answered with `open` (gizmos' web/studio/app.js).
    const studioBtn = $('btnOpenStudio');
    if (studioBtn && !host.inStudio) {
      studioBtn.addEventListener('click', () => {
        if (!state.schematic) return;
        const slug = state.schematic.slug || 'schematic';
        const doc = {
          gizmo: 'keyframe-inspector',
          ...(state.schematic.name ? { caption: state.schematic.name } : {}),
          schematics: { schema: state.schematic },
          views: { schema: { adapted: { by: 'schem/keyed-svg@1', from: '/schematics/schema' } } },
        };
        const studioUrl =
          new URLSearchParams(window.location.search).get('studio') ||
          'https://jleugeri.github.io/gizmo-studio/studio.html';
        const win = window.open(studioUrl, '_blank');
        if (!win) {
          showToast('Popup blocked — allow popups to open Gizmo Studio');
          return;
        }
        const onReady = (ev) => {
          if (ev.source !== win || ev.data?.gizmoStudio !== 1 || ev.data.type !== 'ready') return;
          window.removeEventListener('message', onReady);
          win.postMessage({ gizmoStudio: 1, type: 'open', slug, doc }, ev.origin);
          showToast(`Sent '${slug}' to Gizmo Studio`);
        };
        window.addEventListener('message', onReady);
        // Studio may take a while to load its packages; stop waiting after a minute.
        setTimeout(() => window.removeEventListener('message', onReady), 60000);
      });
    }
  }

}
