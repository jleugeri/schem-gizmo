function gridToSvg(gx, gy) {
  return [state.svgMeta.ox + gx * state.svgMeta.cellPx, state.svgMeta.oy + gy * state.svgMeta.cellPx];
}
function svgToGrid(x, y) {
  return [Math.round((x - state.svgMeta.ox) / state.svgMeta.cellPx), Math.round((y - state.svgMeta.oy) / state.svgMeta.cellPx)];
}
function escapeHtml(t) {
  return String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
}

function drawIssueAndNoteMarkers(svg) {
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

function renderIssuesAndNotes() {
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
    nl.innerHTML = notes.length ? '<div class="prop-label" style="margin-bottom:4px">Notes</div>' : '';
    // Notes scroll in a small box instead of pushing the rest of the sidebar down.
    const box = document.createElement('div');
    box.className = 'notes-scroll';
    if (notes.length) nl.appendChild(box);
    notes.forEach((n) => {
      const row = document.createElement('div');
      row.className = 'issue-row';
      row.className = 'issue-row note-row' + (noteLevel(n) >= 0.5 ? ' on' : '') + (noteVisible(n) ? '' : ' gone');
      row.innerHTML = `<span class="sev ${n.resolved ? 'info' : 'warn'}">#${n.id}</span><span class="note-row-text">${noteTextHtml(n.text)}</span>`
        + `<button type="button" class="note-row-del" title="Delete note ${n.id}">×</button>`
        + (n.resolved ? `<div class="muted">✓ ${escapeHtml(n.reply || 'resolved')}</div>` : '');
      row.title = 'Click to open this note';
      row.addEventListener('click', () => { setNoteLevel(n, 1); renderIssuesAndNotes(); });
      row.querySelector('.note-row-del').addEventListener('click', async (ev) => {
        ev.stopPropagation();
        try { await apiPost('/api/notes/delete', { id: n.id }); refreshNotes(); }
        catch (e) { showToast(`Delete failed: ${e.message}`); }
      });
      box.appendChild(row);
    });
  }
}

async function refreshNotes() {
  if (backend.mode === 'wasm') return;
  try {
    const r = await fetch('/api/notes');
    if (!r.ok) return;
    state.notes = (await r.json()).notes || [];
    if (state.schematic) state.schematic.notes = state.notes;
    const svg = document.querySelector('#svgHost svg');
    if (svg) drawIssueAndNoteMarkers(svg);
  } catch (_) {}
}

function setNoteMode(on) {
  state.noteMode = on;
  $('btnNote').classList.toggle('active', on);
  $('stageViewport').classList.toggle('note-mode', on);
}

function setupLiveFeatures() {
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
  document.addEventListener('click', () => $('optimizerMenu').classList.add('hidden'));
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
    const text = await askNote(`Note for Claude at (${gx},${gy})${target ? ' on ' + target : ''}`);
    if (!text || !text.trim()) return;
    try {
      await apiPost('/api/notes', { gx, gy, target, text: text.trim() });
      showToast('Note saved; Claude reads it with get_notes');
      refreshNotes();
    } catch (e) { showToast(`Note failed: ${e.message}`); }
  }, { capture: true });

  // Live session: follow circuit + signal values + preview mode changes from MCP or other tabs.
  setInterval(async () => {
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
function netPrefix(id) {
  const i = id.lastIndexOf('/');
  return i < 0 ? '' : id.slice(0, i + 1);
}
function netKeyName(net) {
  return netPrefix(net.id) + net.name;
}

// Nets that are one node across module boundaries (outer net with pin M.p <-> inner net
// with boundary port M/p), outermost first. Cached per schematic object.
let aliasCache = { schem: null, groups: [] };
function netAliasGroups() {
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
function effectiveValues() {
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

function applySignalValues() {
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
function glowOpacity(v) {
  const c = [-0.25, 0, 0.5, 1, 1.25], o = [0.75, 0.55, 0.45, 0.55, 0.75];
  if (v <= c[0]) return o[0];
  for (let i = 0; i < c.length - 1; i++) {
    if (v <= c[i + 1]) return o[i] + (o[i + 1] - o[i]) * (v - c[i]) / (c[i + 1] - c[i]);
  }
  return o[o.length - 1];
}

// The blur filter probes use, in user space (a percentage region of a straight wire's
// zero-height bbox is empty). Added or fixed up when the SVG lacks a usable one.
function ensureGlowFilter(svg) {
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

function hoverTipEl() {
  let el = document.getElementById('hoverReadout');
  if (!el) {
    el = document.createElement('div');
    el.id = 'hoverReadout';
    el.className = 'hover-readout hidden';
    document.body.appendChild(el);
  }
  return el;
}
function hideHoverReadout() {
  hoverTipEl().classList.add('hidden');
}

function fmtReadout(v) {
  if (v === undefined) return '–';
  return isFloating(v) ? 'Z' : Number(v).toFixed(2);
}

function texHtml(tex) {
  try { if (window.katex) return window.katex.renderToString(tex, { throwOnError: false }); } catch (_) {}
  return tex;
}

// What is under the cursor: { kind: 'pin', comp, pin } or { kind: 'net', netId } or null.
function hoverTarget(svg, ev) {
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

function showHoverReadout(ev) {
  if (document.querySelector('.note-dragging')) return;
  const tip = hoverTipEl();
  const svg = $('svgHost')?.querySelector('svg');
  const schem = state.schematic;
  if (ev.target.closest && ev.target.closest('.note-pin, .note-bubble')) { tip.classList.add('hidden'); return; }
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

// ---- Notes: HTML overlay above every label (KaTeX included) -----------------------------
// Two signals per note: `note(<id>)` makes it appear (>= 0.5) or vanish, and
// `note(<id>):active` opens it (pulsing marker + bubble) or leaves a subdued "?!" marker whose
// bubble only peeks out on hover. Values come from the live signal values (Claude, a step,
// the × button) or else the note's saved defaults.
// Notes live in the circuit; /api/notes only refreshes them between circuit reloads.
function allNotes() {
  return state.schematic?.notes || state.notes || [];
}
function noteSignal(k, dflt) {
  const v = state.values?.[k];
  return (typeof v === 'number' && !isNaN(v)) ? v : (dflt ? 1 : 0);
}
function noteLevel(n) { return noteSignal(`note(${n.id}):active`, n.active); }
function noteVisible(n) { return noteSignal(`note(${n.id})`, n.visible !== false) >= 0.5; }

function noteTextHtml(text) {
  // Plain text with inline $...$ math.
  return String(text).split(/(\$[^$]+\$)/g).map((part) => (
    part.length > 2 && part.startsWith('$') && part.endsWith('$')
      ? texHtml(part.slice(1, -1))
      : escapeHtml(part).replace(/\n/g, '<br>')
  )).join('');
}

function setNoteLevel(n, v) {
  const k = `note(${n.id}):active`;
  state.values = { ...(state.values || {}), [k]: v };
  updateNoteLevels();
  renderSignalPanel();
  pushValuesToServer({ values: { [k]: v } }, true);
}

function renderNoteOverlay() {
  const overlay = $('htmlLabelsOverlay');
  const svg = $('svgHost')?.querySelector('svg');
  if (!overlay || !svg || !state.svgMeta) return;
  overlay.querySelector('#noteOverlay')?.remove();
  const layer = document.createElement('div');
  layer.id = 'noteOverlay';
  // Markers first, every bubble (with its leader line) after: an open bubble covers markers.
  const pinLayer = document.createElement('div');
  const bubLayer = document.createElement('div');
  layer.append(pinLayer, bubLayer);
  overlay.appendChild(layer);
  const { vbW, vbH } = state.svgMeta;
  allNotes().filter((n) => !n.resolved).forEach((n) => {
    const [x, y] = gridToSvg(n.gx, n.gy);
    const place = (el) => {
      el.style.left = `${(x / vbW) * 100}%`;
      el.style.top = `${(y / vbH) * 100}%`;
    };
    const pin = document.createElement('div');
    pin.className = 'note-pin';
    pin.dataset.noteId = String(n.id);
    pin.innerHTML = '<span class="note-idle">?!</span><span class="note-ring"></span><span class="note-core"></span><span class="note-dot"></span>';
    place(pin);
    const bub = document.createElement('div');
    bub.className = 'note-bubble'
      + (x / vbW > 0.62 ? ' left' : '')
      + (y / vbH < 0.22 ? ' below' : '');
    bub.dataset.noteId = String(n.id);
    bub.innerHTML = `<button type="button" class="note-x" title="Close">×</button><div class="note-text">${noteTextHtml(n.text)}</div>`;
    place(bub);
    // Leader from the marker's rim to the bubble corner (which hides its inner end).
    const sx = bub.classList.contains('left') ? -1 : 1;
    const sy = bub.classList.contains('below') ? 1 : -1;
    const ex = sx * 37, ey = sy * 31, len = Math.hypot(ex, ey), r = 9.5;
    const lead = document.createElementNS(SVG_NS, 'svg');
    lead.setAttribute('class', 'note-leader');
    lead.dataset.noteId = String(n.id);
    lead.innerHTML = `<line x1="${(ex / len) * r}" y1="${(ey / len) * r}" x2="${ex}" y2="${ey}"/>`;
    place(lead);
    pinLayer.append(pin);
    bubLayer.append(lead, bub);

    // Hover peeks at a closed note.
    let peekTimer = null;
    const peek = (on) => {
      clearTimeout(peekTimer);
      if (on && noteLevel(n) < 0.5) bub.classList.add('peek');
      else peekTimer = setTimeout(() => bub.classList.remove('peek'), 250);
    };
    pin.addEventListener('pointerenter', () => peek(true));
    pin.addEventListener('pointerleave', () => peek(false));
    bub.addEventListener('pointerenter', () => peek(true));
    bub.addEventListener('pointerleave', () => peek(false));
    bub.querySelector('.note-x').addEventListener('click', (ev) => {
      ev.stopPropagation();
      bub.classList.remove('peek');
      setNoteLevel(n, 0);
    });
    bub.addEventListener('pointerdown', (ev) => ev.stopPropagation());

    // Drag moves the note (snapped to the grid); a plain click opens / closes it.
    pin.addEventListener('pointerdown', (ev) => {
      if (ev.button !== 0 || backend.mode === 'wasm') return;
      ev.stopPropagation();
      ev.preventDefault();
      const start = svgPointFromEvent(svg, ev);
      let moved = false;
      let cell = [n.gx, n.gy];
      const onMove = (me) => {
        const p = svgPointFromEvent(svg, me);
        if (!moved && Math.hypot(p.x - start.x, p.y - start.y) < 3) return;
        if (!moved) { moved = true; pin.classList.add('dragging'); bub.classList.add('dragging'); lead.classList.add('dragging'); hideHoverReadout(); }
        cell = svgToGrid(x + p.x - start.x, y + p.y - start.y);
        const [sx, sy] = gridToSvg(cell[0], cell[1]);
        for (const el of [pin, bub, lead]) {
          el.style.left = `${(sx / vbW) * 100}%`;
          el.style.top = `${(sy / vbH) * 100}%`;
        }
      };
      const onUp = async () => {
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        pin.classList.remove('dragging');
        bub.classList.remove('dragging');
        lead.classList.remove('dragging');
        if (!moved) { bub.classList.remove('peek'); if (noteLevel(n) < 0.5) setNoteLevel(n, 1); return; }
        if (cell[0] === n.gx && cell[1] === n.gy) return;
        try {
          await apiPost('/api/notes/move', { id: n.id, gx: cell[0], gy: cell[1] });
        } catch (e) { showToast(`Move failed: ${e.message}`); }
        refreshNotes();
      };
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
    });
  });
  updateNoteLevels();
}

function updateNoteLevels() {
  const layer = document.getElementById('noteOverlay');
  if (!layer) return;
  for (const n of allNotes()) {
    const on = noteLevel(n) >= 0.5;
    const gone = !noteVisible(n);
    layer.querySelectorAll(`[data-note-id="${n.id}"]`).forEach((el) => {
      el.classList.toggle('on', on);
      el.classList.toggle('gone', gone);
    });
  }
}

let pushTimer = null;
async function pushValuesToServer(patch, immediate = false) {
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

function renderSignalPanel() {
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
    const noteM = /^note\((\d+)\)(:active)?$/.exec(k);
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

function applyPreviewUi() {
  document.body.classList.toggle('preview-mode', !!state.previewMode);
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

function setPreviewMode(on, syncServer = true) {
  state.previewMode = !!on;
  applyPreviewUi();
  renderSignalPanel();
  applySignalValues();
  if (syncServer) {
    pushValuesToServer({ preview_mode: state.previewMode }, true);
  }
}

$('btnPreviewMode').addEventListener('click', () => setPreviewMode(!state.previewMode, true));

// Continuous animation loop for signed current `:phase` keys
let lastPhaseT = performance.now();
function tickSignalPhase(now) {
  const dt = Math.min(0.05, (now - lastPhaseT) / 1000);
  lastPhaseT = now;
  if (advanceCurrentPhase(state.keyframes, state.values, state.animPhase, dt)) applySignalValues();
  requestAnimationFrame(tickSignalPhase);
}
requestAnimationFrame(tickSignalPhase);

// In-page note dialog (window.prompt is blocked in embedded browsers).
let noteResolve = null;
function closeNoteModal(value) {
  $('noteModal').classList.add('hidden');
  const r = noteResolve;
  noteResolve = null;
  if (r) r(value);
}
function askNote(title) {
  if (noteResolve) closeNoteModal(null);
  $('noteTitle').textContent = title;
  $('noteText').value = '';
  $('noteModal').classList.remove('hidden');
  setTimeout(() => $('noteText').focus(), 0);
  return new Promise((resolve) => { noteResolve = resolve; });
}
$('btnNoteSave').addEventListener('click', () => closeNoteModal($('noteText').value));
$('btnNoteCancel').addEventListener('click', () => closeNoteModal(null));
$('noteModal').addEventListener('pointerdown', (ev) => { if (ev.target === $('noteModal')) closeNoteModal(null); });
$('noteText').addEventListener('keydown', (ev) => {
  if (ev.key === 'Enter' && !ev.shiftKey && !ev.isComposing) {
    ev.preventDefault();
    closeNoteModal($('noteText').value);
  }
});

function updateLiveUi() {
  $('btnNote').classList.toggle('hidden', !state.live);
  $('liveBadge').classList.toggle('hidden', !state.live);
}

window.addEventListener('DOMContentLoaded', async () => {
  await initBackend();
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

  const studioBtn = $('btnOpenStudio');
  if (studioBtn) {
    studioBtn.addEventListener('click', () => {
      if (!state.schematic) return;
      let slug = state.schematic.slug || 'schematic';
      let svg = state.svgHtml;
      let keyframes = state.keyframes;
      if (backend.mode === 'wasm' && backend.session) {
        const assets = JSON.parse(backend.session.export_assets(JSON.stringify(state.schematic)));
        slug = assets.slug || slug;
        svg = assets.svg;
        keyframes = assets.keyframes;
      }
      const studioUrl =
        new URLSearchParams(window.location.search).get('studio') ||
        'https://jleugeri.github.io/gizmos/studio.html';
      const win = window.open(studioUrl, '_blank');
      if (!win) {
        showToast('Popup blocked — allow popups to open Gizmo Studio');
        return;
      }
      let sent = false;
      const sendHandoff = () => {
        if (sent) return;
        sent = true;
        win.postMessage({ type: 'gizmo-handoff', slug, svg, keyframes }, '*');
        showToast(`Sent '${slug}' to Gizmo Studio`);
      };
      const onReady = (ev) => {
        if (ev.data && ev.data.type === 'gizmo-studio-ready') {
          window.removeEventListener('message', onReady);
          sendHandoff();
        }
      };
      window.addEventListener('message', onReady);
      setTimeout(() => {
        window.removeEventListener('message', onReady);
        sendHandoff();
      }, 1500);
    });
  }

  setupInfiniteViewport();
  setupLiveFeatures();
  loadWorkspace(null);
});
