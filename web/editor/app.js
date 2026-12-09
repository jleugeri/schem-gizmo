const state = {
  files: [],
  activeFile: null,
  schematic: null,
  routed: null,
  componentStates: {},
  componentProbes: {},
  componentPins: {},
  svgHtml: '',
  showGrid: true,
  showAllProbes: false,
  selectedComp: null,
  selectedNet: null,
  selectedPin: null, // { comp, pin }
  multiSelected: [], // [{ type: 'comp', id } | { type: 'pin', comp, pin } | { type: 'net', id }]
  hoveredProbeId: null,
  placingSpec: null, // { kind, port_side?, label? }
  wireMode: false,
  wireAutoEntered: false,
  wireStart: null, // { comp, pin, x, y }
  activeDragCancel: null,
  spaceDown: false,
  lastSpice: null,
  svgMeta: { ox: 0, oy: 0, cellPx: 30, vbW: 600, vbH: 400 },
  cam: { panX: 0, panY: 0, zoom: 1.0, initialized: false },
  issues: [],
  notes: [],
  version: 0,
  live: false,
  noteMode: false,
  keyframes: { base: {}, keys: {} },
  values: {},
  animPhase: {},
  valuesVersion: 0,
  previewMode: false,
  initialUrlPreview: ['1', 'true'].includes(new URLSearchParams(window.location.search).get('preview')),
  caption: null,
  showAllNetsSignals: false,
  probeValMirrors: new Map(),
};

const SVG_NS = 'http://www.w3.org/2000/svg';
const $ = (id) => document.getElementById(id);
let toastTimer = null;
function showToast(msg) {
  const el = $('toast');
  el.textContent = msg;
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('show'), 2400);
}

const backend = {
  mode: 'server', // 'server' | 'wasm'
  session: null,
};

const DRAFT_STORAGE_KEY = 'schem-wasm-draft-v1';

// Embedded (`?embed=1`): Gizmo Studio's editor for `schem/schematic@1` blocks, in a frame, over
// Studio's editor protocol v1 (gizmos' docs/packages.md): `ready` goes to the parent, the
// schematic comes in `load` and every edit goes back as `change`. A Studio built with
// schem-gizmo (feature `editor`) serves these files itself.
const EMBED = new URLSearchParams(window.location.search).get('embed') === '1';
const PROTOCOL = 1;
let studioOrigin = null;

function downloadTextFile(filename, text, mime = 'text/plain;charset=utf-8') {
  const url = URL.createObjectURL(new Blob([text], { type: mime }));
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
}

function saveWasmDraft(schem) {
  if (backend.mode !== 'wasm' || !schem) return;
  if (EMBED) {
    if (studioOrigin) window.parent.postMessage({ gizmoEditor: PROTOCOL, type: 'change', value: schem }, studioOrigin);
    return;
  }
  try {
    localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(schem));
  } catch (_) {}
}

async function initBackend() {
  const params = new URLSearchParams(window.location.search);
  const forceWasm =
    EMBED ||
    params.get('mode') === 'wasm' ||
    window.location.hostname.endsWith('github.io');

  if (!forceWasm) {
    try {
      const res = await fetch('/api/symbols');
      if (res.ok) {
        const ct = res.headers.get('content-type') || '';
        if (ct.includes('json')) {
          backend.mode = 'server';
          return;
        }
      }
    } catch (_) {}
  }

  // In a Studio built with schem-gizmo's `editor` feature, the session is part of Studio's own
  // module (`?module=<url>`); standalone, it is schem-wasm's.
  const moduleUrl = params.get('module') || new URL('./pkg/schem_wasm.js', window.location.href).href;
  const mod = await import(moduleUrl);
  await mod.default();
  backend.session = new mod.SchemSession();
  backend.mode = 'wasm';

  if (EMBED) {
    document.body.classList.add('embedded');
    const value = await new Promise((resolve) => {
      window.addEventListener('message', function onLoad(ev) {
        const m = ev.data;
        if (ev.source !== window.parent || m?.gizmoEditor !== PROTOCOL || m.type !== 'load') return;
        window.removeEventListener('message', onLoad);
        studioOrigin = ev.origin;
        resolve(m.value);
      });
      window.parent.postMessage({ gizmoEditor: PROTOCOL, type: 'ready', types: ['schem/schematic@1'] }, '*');
    });
    if (value) backend.session.load_schematic_json(JSON.stringify(value), state.showGrid);
    return;
  }

  try {
    const saved = localStorage.getItem(DRAFT_STORAGE_KEY);
    if (saved) {
      backend.session.load_schematic_json(saved, state.showGrid);
    }
  } catch (_) {}
}

async function apiPost(path, payload) {
  if (backend.mode === 'wasm' && backend.session) {
    const s = backend.session;
    const grid = payload?.show_grid !== undefined ? !!payload.show_grid : state.showGrid;
    switch (path) {
      case '/api/mutate': {
        const res = JSON.parse(s.mutate(JSON.stringify(payload)));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/autoplace': {
        const res = JSON.parse(s.autoplace(JSON.stringify(payload)));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/undo': {
        const res = JSON.parse(s.undo(grid));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/redo': {
        const res = JSON.parse(s.redo(grid));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/new-schematic': {
        const res = JSON.parse(s.new_schematic(payload?.slug || 'untitled', payload?.name || 'Untitled Schematic', grid));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/import-xschem': {
        const slug = payload?.slug || 'imported';
        const res = JSON.parse(s.import_xschem(payload?.content || '', slug, payload?.name || slug, grid));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/import-spice': {
        const slug = payload?.slug || 'spice-circuit';
        const res = JSON.parse(s.import_spice(payload?.content || '', slug, payload?.name || slug, grid));
        saveWasmDraft(res.schematic);
        return res;
      }
      case '/api/export-spice':
        return JSON.parse(s.export_spice(JSON.stringify(payload?.schematic || state.schematic)));
      case '/api/save': {
        const assets = JSON.parse(s.export_assets(JSON.stringify(payload?.schematic || state.schematic)));
        const slug = assets.slug || 'schematic';
        downloadTextFile(`${slug}.schematic.json`, assets.schematic_json, 'application/json;charset=utf-8');
        if (payload?.export_assets) {
          // A gizmo view folder's two files (views/<slot>/view.svg + keyframes.json).
          downloadTextFile('view.svg', assets.svg, 'image/svg+xml;charset=utf-8');
          downloadTextFile('keyframes.json', JSON.stringify(assets.keyframes, null, 2) + '\n', 'application/json;charset=utf-8');
        }
        return { saved: [`${slug}.schematic.json`, ...(payload?.export_assets ? ['view.svg', 'keyframes.json'] : [])] };
      }
      default:
        throw new Error(`Unsupported WASM endpoint: ${path}`);
    }
  }

  const res = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  if (!res.ok) {
    const j = await res.json().catch(() => ({}));
    throw new Error(j.error || `HTTP ${res.status}`);
  }
  return res.json();
}

function renderAllKatex(rootEl) {
  rootEl.querySelectorAll('[data-katex]').forEach((el) => {
    const tex = el.getAttribute('data-katex') || '';
    if (!tex) return;
    if (window.katex && typeof window.katex.render === 'function') {
      try {
        window.katex.render(tex, el, { throwOnError: false, displayMode: false });
        return;
      } catch (_) {}
    }
    // Clean fallback when KaTeX assets are absent
    const html = tex
      .replace(/\\mathrm\{([^}]*)\}/g, '$1')
      .replace(/_\{([^}]*)\}/g, '<sub>$1</sub>')
      .replace(/_([A-Za-z0-9]+)/g, '<sub>$1</sub>');
    el.innerHTML = html;
  });
}

async function loadWorkspace(file = null) {
  let data;
  if (backend.mode === 'wasm' && backend.session) {
    data = JSON.parse(backend.session.current_payload(state.showGrid));
    state.files = [];
    state.activeFile = `${data.schematic?.slug || 'schematic'}.schematic.json`;
  } else {
    const params = new URLSearchParams();
    if (file) params.set('file', file);
    params.set('grid', state.showGrid ? '1' : '0');
    const res = await fetch(`/api/workspace?${params.toString()}`);
    data = await res.json();
    state.files = data.files || [];
    state.activeFile = data.active_file || null;
  }

  renderFileMenuList();
  state.cam.initialized = false;
  state.selectedComp = null;
  state.selectedNet = null;
  state.selectedPin = null;
  state.multiSelected = [];
  state.wireMode = false;
  state.wireAutoEntered = false;
  state.wireStart = null;
  state.placingSpec = null;
  applyResponse(data);
  updateModeUi();
}

function renderFileMenuList() {
  const list = $('fileOpenList');
  if (!list) return;
  list.innerHTML = '';
  if (state.files.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'muted';
    empty.style.padding = '4px 9px';
    empty.textContent = 'No saved .schematic.json files';
    list.appendChild(empty);
    return;
  }
  state.files.forEach((f) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'dropdown-item' + (f === state.activeFile ? ' active' : '');
    const shortName = f.replace(/^circuits\//, '').replace(/\.schematic\.json$/, '');
    btn.innerHTML = `<span>${shortName}</span><span class="pill">.schematic.json</span>`;
    btn.addEventListener('click', () => {
      $('fileMenu').classList.add('hidden');
      loadWorkspace(f);
    });
    list.appendChild(btn);
  });
}

function applyResponse(data) {
  state.schematic = data.schematic;
  state.routed = data.routed;
  state.componentStates = data.component_states || {};
  state.componentProbes = data.component_probes || {};
  state.componentPins = data.component_pins || {};
  state.history = data.history || { can_undo: false, can_redo: false };
  state.svgHtml = data.svg || '';
  state.keyframes = data.keyframes || { base: {}, keys: {} };
  state.issues = data.issues || [];
  if (typeof data.version === 'number') state.version = data.version;
  if (typeof data.values_version === 'number') state.valuesVersion = data.values_version;
  if (data.values && typeof data.values === 'object') state.values = { ...data.values };
  if ('caption' in data) state.caption = data.caption || null;
  if (typeof data.preview_mode === 'boolean') {
    if (state.initialUrlPreview && !data.preview_mode) {
      state.previewMode = true;
      state.initialUrlPreview = false;
      pushValuesToServer({ preview_mode: true }, true);
    } else {
      state.previewMode = data.preview_mode;
      state.initialUrlPreview = false;
    }
  }
  if (typeof data.live === 'boolean') state.live = data.live;
  $('schemTitleLabel').textContent = state.schematic?.name || 'Untitled';
  renderFileMenuList();
  updateToolbarToggles();
  applyPreviewUi();
  mountSvg();
  renderSidebar();
  renderSignalPanel();
  applySignalValues();
  updateLiveUi();
}

function updateToolbarToggles() {
  const opts = state.schematic?.options || {};
  const isHop = opts.crossing_style === 'hop';
  $('btnToggleHops').textContent = isHop ? 'Crossings: Hop' : 'Crossings: Straight';
  $('btnToggleHops').classList.toggle('active', isHop);

  const align = !!opts.align_local_supplies;
  $('btnToggleRails').textContent = align ? 'Align Supplies: On' : 'Align Supplies: Off';
  $('btnToggleRails').classList.toggle('active', align);

  const portSyms = opts.port_dir_symbols !== false;
  $('btnTogglePortSymbols').textContent = portSyms ? 'Port Symbols: On' : 'Port Symbols: Off';
  $('btnTogglePortSymbols').classList.toggle('active', portSyms);

  $('btnProbeVis').textContent = state.showAllProbes ? 'Probes: All' : 'Probes: Selected';
  $('btnProbeVis').classList.toggle('active', state.showAllProbes);

  $('btnToggleGrid').classList.toggle('active', state.showGrid);
  $('btnUndo').disabled = !state.history?.can_undo;
  $('btnRedo').disabled = !state.history?.can_redo;

  const nCross = state.routed?.crossings?.length || 0;
  const nOver = state.routed?.overflow_edges || 0;
  const badge = $('routeBadge');
  badge.textContent = nOver > 0
    ? `${nOver} overflow · ${nCross} cross`
    : `${nCross} crossing${nCross === 1 ? '' : 's'}`;
  badge.className = nOver > 0 ? 'badge warn' : 'badge ok';
}

