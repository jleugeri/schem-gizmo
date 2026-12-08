// Shared keyframe evaluator and voltage color ramp used by both the editor's Pure Preview
// mode (`web/schem-editor.html`) and standalone inline widgets (`render_inline_widget_html`).
(function (root) {
  function lerpVal(a, b, t) {
    if (typeof a === 'number' && typeof b === 'number') return a + (b - a) * t;
    if (Array.isArray(a) && Array.isArray(b)) return a.map((x, i) => x + (b[i] - x) * t);
    if (a && b && typeof a === 'object') {
      const out = {};
      for (const k of Object.keys(a)) out[k] = a[k] + (b[k] - a[k]) * t;
      return out;
    }
    return b;
  }

  function evalKey(stops, c) {
    if (!stops || !stops.length) return {};
    if (c <= stops[0].coord) return stops[0].values || {};
    if (c >= stops[stops.length - 1].coord) return stops[stops.length - 1].values || {};
    for (let i = 0; i < stops.length - 1; i++) {
      const s0 = stops[i], s1 = stops[i + 1];
      if (c >= s0.coord && c <= s1.coord) {
        const t = (c - s0.coord) / Math.max(1e-6, s1.coord - s0.coord);
        const out = {};
        for (const k of Object.keys(s0.values || {})) {
          out[k] = lerpVal(s0.values[k], (s1.values || {})[k] ?? s0.values[k], t);
        }
        return out;
      }
    }
    return stops[0].values || {};
  }

  const VOLTAGE_STOPS = [
    { coord: -0.25, c: [0.263, 0.220, 0.792, 1.0] },
    { coord: 0.0, c: [0.145, 0.388, 0.922, 1.0] },
    { coord: 0.5, c: [0.392, 0.455, 0.545, 1.0] },
    { coord: 1.0, c: [0.918, 0.345, 0.047, 1.0] },
    { coord: 1.25, c: [0.859, 0.153, 0.467, 1.0] },
  ];

  function voltageColorRgba(v) {
    const s = VOLTAGE_STOPS;
    let col = s[1].c;
    if (v <= s[0].coord) col = s[0].c;
    else if (v >= s[s.length - 1].coord) col = s[s.length - 1].c;
    else {
      for (let i = 0; i < s.length - 1; i++) {
        if (v >= s[i].coord && v <= s[i + 1].coord) {
          const t = (v - s[i].coord) / Math.max(1e-6, s[i + 1].coord - s[i].coord);
          col = lerpVal(s[i].c, s[i + 1].c, t);
          break;
        }
      }
    }
    return `rgba(${Math.round(col[0] * 255)},${Math.round(col[1] * 255)},${Math.round(col[2] * 255)},${(col[3] ?? 1).toFixed(3)})`;
  }

  // A floating (high-impedance) value: null or NaN.
  const FLOAT_COLOR = 'rgba(158,163,173,1.000)';
  const FLOAT_DASH = '5 4';
  function isFloating(v) {
    return v === null || (typeof v === 'number' && Number.isNaN(v));
  }

  // Everything a key drives, shown as floating: grey dashed strokes, grey fills, label "Z".
  function floatingValues(stops) {
    const out = {};
    const first = (stops && stops[0] && stops[0].values) || {};
    for (const attrKey of Object.keys(first)) {
      const dot = attrKey.lastIndexOf('.');
      if (dot < 0) continue;
      const attr = attrKey.slice(dot + 1);
      if (attr === 'stroke' || attr === 'fill') out[attrKey] = FLOAT_COLOR;
      else if (attr === 'text') out[attrKey] = 'Z';
      else if (attr === 'opacity') out[attrKey] = 0.25;
    }
    return out;
  }

  function applyKeyframesToSvg(svg, kf, values, animPhase, mirrors) {
    if (!svg) return;
    const merged = Object.assign({}, (kf && kf.base) || {});
    const floatingIds = new Set();
    for (const [k, stops] of Object.entries((kf && kf.keys) || {})) {
      const val = k.endsWith(':phase')
        ? (animPhase && (k in animPhase) ? animPhase[k] : undefined)
        : (values && (k in values) ? values[k] : undefined);
      if (val === undefined) continue;
      if (isFloating(val)) {
        const fv = floatingValues(stops);
        Object.assign(merged, fv);
        for (const a of Object.keys(fv)) {
          if (a.endsWith('.stroke')) floatingIds.add(a.slice(0, a.lastIndexOf('.')));
        }
      } else {
        Object.assign(merged, evalKey(stops, val));
      }
    }
    for (const [attrKey, val] of Object.entries(merged)) {
      const dot = attrKey.lastIndexOf('.');
      if (dot < 0) continue;
      const id = attrKey.slice(0, dot);
      const attr = attrKey.slice(dot + 1);
      const el = svg.querySelector('#' + CSS.escape(id));
      if (!el) continue;
      if (attr === 'text') {
        const s = typeof val === 'number' ? val.toFixed(2) : String(val);
        el.textContent = s;
        if (mirrors && mirrors.has(id)) mirrors.get(id).textContent = s;
      } else if (attr === 'transform' && val && typeof val === 'object') {
        el.setAttribute('transform', `rotate(${val.rot.toFixed(2)},${val.px.toFixed(2)},${val.py.toFixed(2)})`);
      } else if (attr === 'stroke' || attr === 'fill') {
        const col = Array.isArray(val)
          ? `rgba(${Math.round(val[0] * 255)},${Math.round(val[1] * 255)},${Math.round(val[2] * 255)},${(val[3] ?? 1).toFixed(3)})`
          : String(val);
        el.setAttribute(attr, col);
        if (attr === 'stroke') setFloatingDash(el, floatingIds.has(id));
      } else {
        el.setAttribute(attr, String(val));
      }
    }
  }

  // Dash a stroke while floating; restore its own dash pattern afterwards.
  function setFloatingDash(el, on) {
    if (on) {
      if (!el.hasAttribute('data-fz')) el.setAttribute('data-fz', el.getAttribute('stroke-dasharray') || '');
      el.setAttribute('stroke-dasharray', FLOAT_DASH);
    } else if (el.hasAttribute('data-fz')) {
      const orig = el.getAttribute('data-fz');
      if (orig) el.setAttribute('stroke-dasharray', orig); else el.removeAttribute('stroke-dasharray');
      el.removeAttribute('data-fz');
    }
  }

  function advanceCurrentPhase(kf, values, animPhase, dt) {
    let dirty = false;
    for (const k of Object.keys((kf && kf.keys) || {})) {
      if (!k.endsWith(':phase')) continue;
      const baseK = k.slice(0, -6);
      const cur = (values && values[baseK]) || 0;
      if (Math.abs(cur) > 0.01) {
        let ph = ((animPhase[k] || 0) + cur * dt * 2.0) % 1.0;
        if (ph < -1.0) ph += 2.0;
        if (ph > 1.0) ph -= 2.0;
        animPhase[k] = ph;
        dirty = true;
      }
    }
    return dirty;
  }

  root.lerpVal = lerpVal;
  root.evalKey = evalKey;
  root.voltageColorRgba = voltageColorRgba;
  root.isFloating = isFloating;
  root.FLOAT_COLOR = FLOAT_COLOR;
  root.FLOAT_DASH = FLOAT_DASH;
  root.applyKeyframesToSvg = applyKeyframesToSvg;
  root.advanceCurrentPhase = advanceCurrentPhase;
})(window);
