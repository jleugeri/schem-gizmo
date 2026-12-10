import { $, host } from './host.js';
import { mountSvg, updateModeUi } from './canvas.js';
import { mutate, renderSidebar } from './sidebar.js';
import { applyPreviewUi, applySignalValues, pushValuesToServer, renderSignalPanel, updateLiveUi } from './live.js';

const initialState = () => ({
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
});

export const state = initialState();

// A fresh editor: the same object, so every module's `state` sees it.
export function resetState() {
  for (const k of Object.keys(state)) delete state[k];
  Object.assign(state, initialState());
}

export const SVG_NS = 'http://www.w3.org/2000/svg';
export let toastTimer = null;
export function showToast(msg) {
  const el = $('toast');
  el.textContent = msg;
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('show'), 2400);
}

export const backend = {
  mode: 'server', // 'server' | 'wasm'
  session: null,
};

export const DRAFT_STORAGE_KEY = 'schem-wasm-draft-v1';

export function downloadTextFile(filename, text, mime = 'text/plain;charset=utf-8') {
  const url = URL.createObjectURL(new Blob([text], { type: mime }));
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
}

export function saveWasmDraft(schem) {
  if (backend.mode !== 'wasm' || !schem) return;
  if (host.onChange) return host.onChange(schem);
  try {
    localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(schem));
  } catch (_) {}
}

export async function initBackend() {
  const params = new URLSearchParams(window.location.search);
  const forceWasm =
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

  const moduleUrl = new URL('./pkg/schem_wasm.js', window.location.href).href;
  const mod = await import(moduleUrl);
  await mod.default();
  backend.session = new mod.SchemSession();
  backend.mode = 'wasm';

  try {
    const saved = localStorage.getItem(DRAFT_STORAGE_KEY);
    if (saved) {
      backend.session.load_schematic_json(saved, state.showGrid);
    }
  } catch (_) {}
}

export async function apiPost(path, payload) {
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

export function renderAllKatex(rootEl) {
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

export async function loadWorkspace(file = null) {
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

export function renderFileMenuList() {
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

export function applyResponse(data) {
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

// One symbol drawn alone by schem's own renderer (schem-layout's `symbol_preview_svg`, through
// the session): `{ svg, footprint }`, its group drawn as if placed at grid (0, 0). Null without a
// WASM session (the server-backed page), whose callers then draw a plain outline.
const symbolCache = new Map();

/** A palette item as the component it adds: `{ kind, port_side? }`. */
export const symbolSpec = (item) => ({ kind: item.kind, ...(item.port_side ? { port_side: item.port_side } : {}) });

export function symbolSvg(spec, cellPx) {
  const s = backend.mode === 'wasm' ? backend.session : null;
  if (!s?.symbol_svg) return null;
  const key = `${JSON.stringify(spec)}@${cellPx}`;
  if (!symbolCache.has(key)) {
    try {
      symbolCache.set(key, JSON.parse(s.symbol_svg(JSON.stringify(spec), cellPx)));
    } catch {
      symbolCache.set(key, null);
    }
  }
  return symbolCache.get(key);
}

/** An icon toggle: pressed or not, with its state in the tooltip. */
function toggleButton(id, on, title) {
  const b = $(id);
  b.classList.toggle('active', on);
  b.setAttribute('aria-pressed', String(on));
  b.title = title;
}

export function updateToolbarToggles() {
  const opts = state.schematic?.options || {};
  const isHop = opts.crossing_style === 'hop';
  toggleButton('btnToggleHops', isHop, isHop ? 'Crossings: hops (click for straight)' : 'Crossings: straight (click for hops)');

  const align = !!opts.align_local_supplies;
  toggleButton('btnToggleRails', align, `Align VDD/GND symbols: ${align ? 'on' : 'off'}`);

  const portSyms = opts.port_dir_symbols !== false;
  toggleButton('btnTogglePortSymbols', portSyms, `Port symbols (inputs as pentagons, outputs as diamonds): ${portSyms ? 'on' : 'off'}`);

  toggleButton('btnProbeVis', state.showAllProbes, state.showAllProbes ? 'Probes: all shown' : 'Probes: only the selection’s');
  toggleButton('btnToggleGrid', state.showGrid, `Grid: ${state.showGrid ? 'on' : 'off'}`);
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

