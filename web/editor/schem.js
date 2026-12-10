// schem's editor as a module: an editing session for one schematic, whose views a host mounts
// wherever it wants them. Gizmo Studio mounts them in its own page (its in-page editor contract,
// gizmos' docs/packages.md); schem-editor.html mounts all of them in the editor's own layout.
//
//   const s = await open({ value, onChange, wasm });   // one session at a time
//   const unmount = s.mount('canvas', el);              // any of `views`, in any element
//   s.update(value);                                     // the host's value changed
//   s.close();

import { $, addRoot, host, teardown } from './host.js';
import { applyResponse, backend, initBackend, loadWorkspace, resetState, state } from './app.js';
import { applyCamera, fitCameraToSchematic, setupInfiniteViewport } from './canvas.js';
import { bindSidebar, clearSelection } from './sidebar.js';
import { bindLive, resumePhaseLoop, setupLiveFeatures } from './live.js';
import * as V from './views.js';

export const types = ['schem/schematic@1'];

// `place` is where the view goes when the host has no say: the main pane or the sidebar.
export const views = [
  { id: 'canvas', label: 'Schematic', place: 'main' },
  { id: 'selection', label: 'Selection', place: 'sidebar' },
  { id: 'probes', label: 'Probes', place: 'sidebar' },
  { id: 'nets', label: 'Nets', place: 'sidebar' },
  { id: 'components', label: 'Components', place: 'sidebar' },
];

const HTML = { canvas: V.CANVAS, selection: V.SELECTION, probes: V.PROBES, nets: V.NETS, components: V.COMPONENTS };

// The page assets the editor needs, once per page.
const loaded = new Map();
function asset(rel) {
  const href = new URL(rel, import.meta.url).href;
  if (!loaded.has(href)) {
    loaded.set(href, new Promise((resolve, reject) => {
      const el = rel.endsWith('.css')
        ? Object.assign(document.createElement('link'), { rel: 'stylesheet', href })
        : Object.assign(document.createElement('script'), { src: href });
      el.onload = resolve;
      el.onerror = () => reject(new Error(`could not load ${href}`));
      document.head.append(el);
    }));
  }
  return loaded.get(href);
}
const assets = () =>
  Promise.all([
    asset('./editor.css'),
    // Without KaTeX (schem's MCP server does not serve it), labels fall back to plain text.
    asset('../katex/katex.min.css').catch(() => {}),
    asset('../katex/katex.min.js').catch(() => {}),
    asset('../keyframe-runtime.js'),
    asset('../annotation-layer.js'),
  ]);

let current = null;

// Builds every view (mounted or not, the editor keeps them all) and binds them.
function start({ inStudio }) {
  const roots = {};
  for (const v of views) {
    const el = document.createElement('div');
    el.className = `schem-ed ${v.id === 'canvas' ? 'schem-canvas' : 'schem-side'}${inStudio ? ' in-studio' : ''}`;
    el.dataset.view = v.id;
    el.innerHTML = HTML[v.id];
    addRoot(el);
    roots[v.id] = el;
  }
  const overlay = document.createElement('div');
  overlay.className = 'schem-ed schem-overlay';
  overlay.innerHTML = V.OVERLAY;
  addRoot(overlay);
  document.body.append(overlay);
  host.inStudio = inStudio;

  setupInfiniteViewport();
  setupLiveFeatures();
  bindSidebar();
  bindLive();

  // The camera fits the schematic once the canvas has a size, i.e. once it is on the page.
  let fitted = false;
  const session = {
    views,
    mount(id, el) {
      const root = roots[id];
      if (!root) throw new Error(`schem has no view \`${id}\``);
      el.append(root);
      if (id === 'canvas') {
        resumePhaseLoop();
        requestAnimationFrame(() => {
          if (!root.isConnected) return;
          if (fitted) applyCamera();
          else if ($('stageViewport').clientWidth > 0) {
            fitCameraToSchematic();
            fitted = true;
          }
        });
      }
      return () => root.remove();
    },
    close() {
      if (current !== session) return;
      current = null;
      host.onChange = null;
      teardown();
    },
  };
  return session;
}

// An editing session in a host's page (Gizmo Studio). `wasm` is a started module with
// `SchemSession` (Studio's own, built with schem-gizmo's `editor` feature); `onChange` gets the
// schematic after every edit.
export async function open({ value, onChange, wasm, inStudio = true }) {
  current?.close();
  await assets();
  resetState();
  backend.mode = 'wasm';
  backend.session = new wasm.SchemSession();
  if (value) backend.session.load_schematic_json(JSON.stringify(value), state.showGrid);
  else {
    // An unset block starts blank (the session's own start is schem's example inverter), with
    // nothing to undo; it stays unset until the first edit.
    const blank = JSON.parse(backend.session.new_schematic('untitled', 'Untitled', state.showGrid)).schematic;
    backend.session.load_schematic_json(JSON.stringify(blank), state.showGrid);
  }
  let last = value ? JSON.stringify(value) : null;
  host.onChange = (schem) => {
    last = JSON.stringify(schem);
    onChange(schem);
  };
  const session = (current = start({ inStudio }));
  session.update = (next) => {
    const text = next ? JSON.stringify(next) : null;
    if (!text || text === last) return;
    last = text;
    const data = JSON.parse(backend.session.load_schematic_json(text, state.showGrid));
    clearSelection();
    applyResponse(data);
  };
  await loadWorkspace(null);
  return session;
}

// The standalone editor: schem's MCP server's (`/api/…`) when it is there, else WASM with a
// local draft. Mounts each view in the page's `[data-slot=<view>]` element.
export async function boot(page) {
  await assets();
  await initBackend();
  const session = (current = start({ inStudio: false }));
  for (const v of views) {
    const slot = page.querySelector(`[data-slot="${v.id}"]`);
    if (slot) session.mount(v.id, slot);
  }
  await loadWorkspace(null);
  return session;
}
