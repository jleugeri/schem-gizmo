// What ties the editor to the page it runs in. Its DOM is a set of views (editor/views.js) that a
// host mounts wherever it likes, or not at all; the editor finds its elements by id among them,
// attached or not. Listeners and timers that outlive one view go through `listen`/`every`, so a
// session can be torn down without a page reload.

const roots = new Set();
const cache = new Map();

export function addRoot(el) {
  roots.add(el);
}

export function viewRoots() {
  return [...roots];
}

const within = (el) => [...roots].some((r) => r.contains(el));

export function $(id) {
  const hit = cache.get(id);
  if (hit && hit.id === id && within(hit)) return hit;
  for (const r of roots) {
    const el = r.id === id ? r : r.querySelector(`#${CSS.escape(id)}`);
    if (el) {
      cache.set(id, el);
      return el;
    }
  }
  return document.getElementById(id);
}

const disposers = [];

export function listen(target, type, fn, opts) {
  target.addEventListener(type, fn, opts);
  disposers.push(() => target.removeEventListener(type, fn, opts));
}

export function every(fn, ms) {
  const t = setInterval(fn, ms);
  disposers.push(() => clearInterval(t));
}

export function onTeardown(fn) {
  disposers.push(fn);
}

export function teardown() {
  while (disposers.length) disposers.pop()();
  for (const r of roots) r.remove();
  roots.clear();
  cache.clear();
}

// Set by the host: `onChange(schematic)` gets every edit (Studio); without it, edits are kept as
// a local draft (the standalone page).
// `frame(value)` is the package's drawing `frame` (Studio): key values to attribute text.
export const host = { onChange: null, inStudio: false, frame: null };
