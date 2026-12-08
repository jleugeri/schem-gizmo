// Vendored from gizmos/web/gizmo-host.js by scripts/sync-annotation-layer.sh; do not edit here.
// >>> gizmo-annotations (shared with cmos-gizmos/web/annotation-layer.js; keep in sync)
// ---------------------------------------------------------------------------
// Annotation overlay: notes, TeX labels, lines/arrows, rectangles and axes drawn above an SVG,
// in the SVG's viewBox coordinates. Declared in `keyframes.json` under `annotations`; any
// engine animates them through keyframe targets `@ann:<id>.<prop>` (visible, opacity, active,
// x, y, value, rotate), conventionally from the keys `ann(<id>)` and `ann(<id>):active`.
// Plain script (no import/export) so non-module pages can load it too.
// ---------------------------------------------------------------------------

(function (global) {
  const SVGNS = 'http://www.w3.org/2000/svg';
  const RED = '#dc2626';

  // -- TeX ------------------------------------------------------------------
  const GREEK = {
    alpha: 'α', beta: 'β', gamma: 'γ', delta: 'δ', epsilon: 'ε', varepsilon: 'ε', zeta: 'ζ',
    eta: 'η', theta: 'θ', iota: 'ι', kappa: 'κ', lambda: 'λ', mu: 'μ', nu: 'ν', xi: 'ξ', pi: 'π',
    rho: 'ρ', sigma: 'σ', tau: 'τ', phi: 'φ', varphi: 'φ', chi: 'χ', psi: 'ψ', omega: 'ω',
    Gamma: 'Γ', Delta: 'Δ', Theta: 'Θ', Lambda: 'Λ', Xi: 'Ξ', Pi: 'Π', Sigma: 'Σ', Phi: 'Φ',
    Psi: 'Ψ', Omega: 'Ω',
  };
  const SYMBOLS = {
    cdot: '·', times: '×', pm: '±', mp: '∓', leq: '≤', le: '≤', geq: '≥', ge: '≥', neq: '≠',
    approx: '≈', sim: '∼', to: '→', rightarrow: '→', leftarrow: '←', infty: '∞', partial: '∂',
    sum: 'Σ', int: '∫', propto: '∝', degree: '°', ldots: '…', cdots: '⋯', ',': ' ',
    ';': ' ', ':': ' ', quad: ' ', qquad: '  ', '!': '', '%': '%',
    '{': '{', '}': '}', _: '_', '\\': ' ',
  };
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

  // Minimal TeX (math mode) -> HTML, used when KaTeX is not on the page.
  function texFallback(tex) {
    let i = 0;
    const s = String(tex);
    const group = (upright) => {
      if (s[i] === '{') {
        i++;
        const out = seq(upright, '}');
        i++;
        return out;
      }
      return atom(upright);
    };
    const atom = (upright) => {
      const c = s[i];
      if (c === undefined) return '';
      if (c === '\\') {
        i++;
        let name = '';
        if (/[a-zA-Z]/.test(s[i] || '')) while (/[a-zA-Z]/.test(s[i] || '')) name += s[i++];
        else name = s[i++] || '';
        if (name === 'mathrm' || name === 'text' || name === 'textrm' || name === 'operatorname') return `<span class="gz-tex-rm">${group(true)}</span>`;
        if (name === 'mathit' || name === 'textit') return `<i>${group(false)}</i>`;
        if (name === 'mathbf' || name === 'textbf') return `<b>${group(upright)}</b>`;
        if (name === 'overline' || name === 'bar') return `<span class="gz-tex-ov">${group(upright)}</span>`;
        if (name === 'hat') return `${group(upright)}̂`;
        if (name === 'vec') return `${group(upright)}⃗`;
        if (name === 'frac') { const a = group(upright); const b = group(upright); return `${a}/${b}`; }
        if (name === 'sqrt') return `√<span class="gz-tex-ov">${group(upright)}</span>`;
        if (name === 'left' || name === 'right') return atom(upright);
        if (GREEK[name]) return `<span class="gz-tex-rm">${GREEK[name]}</span>`;
        if (name in SYMBOLS) return `<span class="gz-tex-rm">${SYMBOLS[name]}</span>`;
        return esc(name);
      }
      i++;
      if (c === '{') { const out = seq(upright, '}'); i++; return out; }
      if (c === '_') return `<sub>${group(upright)}</sub>`;
      if (c === '^') return `<sup>${group(upright)}</sup>`;
      if (c === '~') return ' ';
      if (c === ' ') return upright ? ' ' : '';
      if (/[a-zA-Z]/.test(c) && !upright) return `<i>${c}</i>`;
      if (c === '-') return '−';
      if (/[=+<>]/.test(c) && !upright) return ` ${esc(c)} `;
      return esc(c);
    };
    const seq = (upright, end) => {
      let out = '';
      while (i < s.length && s[i] !== end) out += atom(upright);
      return out;
    };
    return `<span class="gz-tex">${seq(false)}</span>`;
  }

  function texHtml(tex) {
    const k = global.katex;
    if (k && typeof k.renderToString === 'function') {
      try { return k.renderToString(String(tex), { throwOnError: false }); } catch (_) {}
    }
    return texFallback(tex);
  }

  // Plain text with inline `$...$` math.
  function richHtml(text) {
    return String(text).split(/(\$[^$]+\$)/g).map((part) => (
      part.length > 2 && part[0] === '$' && part[part.length - 1] === '$'
        ? texHtml(part.slice(1, -1))
        : esc(part).replace(/\n/g, '<br>')
    )).join('');
  }

  // -- Styles ---------------------------------------------------------------
  const CSS = `
.gz-ann { position: absolute; left: 0; top: 0; width: 100%; height: 100%; pointer-events: none; container-type: size; z-index: 5; }
.gz-ann > * { position: absolute; inset: 0; pointer-events: none; overflow: visible; }
.gz-ann svg.gz-ann-strokes, .gz-ann svg.gz-ann-leaders { width: 100%; height: 100%; }
.gz-ann-item { transition: opacity 0.18s; }
.gz-ann-item.gz-hidden { display: none; }
.gz-ann-label { position: absolute; transform-origin: 0 0; white-space: nowrap; line-height: 1.15; font-family: ui-sans-serif, system-ui, sans-serif; color: #1e293b; }
.gz-ann-label.gz-boxed { background: rgba(255,255,255,0.85); border-radius: 0.3em; padding: 0.05em 0.3em; }
.gz-tex { font-family: 'Latin Modern Math', 'STIX Two Math', 'Cambria Math', 'Times New Roman', serif; }
.gz-tex-rm { font-style: normal; }
.gz-tex-ov { text-decoration: overline; }
.gz-tex sub, .gz-tex sup { font-size: 0.72em; line-height: 0; }
.gz-ann-pin { position: absolute; border-radius: 50%; pointer-events: auto; cursor: pointer; touch-action: none; transform: translate(-50%, -50%); }
.gz-ann-pin > span { position: absolute; border-radius: 50%; transition: opacity 0.2s, transform 0.2s; }
.gz-ann-pin .gz-idle { inset: 6%; display: flex; align-items: center; justify-content: center;
  background: rgba(255,255,255,0.5); border: 1px solid #a3acb9; color: #6b7482;
  font: 700 0.47em/1 ui-sans-serif, system-ui, sans-serif; letter-spacing: -0.02em; }
.gz-ann-pin:hover .gz-idle { transform: scale(1.1); border-color: #64748b; }
.gz-ann-pin .gz-core { inset: 6%; background: rgba(255,255,255,0.5); border: 1.6px solid ${RED}; opacity: 0; }
.gz-ann-pin .gz-dot { left: 36%; top: 36%; width: 28%; height: 28%; background: ${RED}; opacity: 0; }
.gz-ann-pin .gz-ring { inset: 0; border: 2px solid ${RED}; opacity: 0; }
.gz-ann-pin.gz-on .gz-idle { opacity: 0; }
.gz-ann-pin.gz-on .gz-core, .gz-ann-pin.gz-on .gz-dot { opacity: 1; }
.gz-ann-pin.gz-on .gz-ring { opacity: 1; animation: gz-ann-pulse 1.6s ease-out infinite; }
.gz-ann-pin.gz-drag { cursor: grabbing; }
.gz-ann-pin.gz-drag .gz-ring { animation: none; }
@keyframes gz-ann-pulse { 0% { transform: scale(0.55); opacity: 0.9; } 100% { transform: scale(1.9); opacity: 0; } }
.gz-ann-bubble { position: absolute; width: max-content; background: #fff; border-radius: 0.75em;
  border: 1.6px solid transparent; padding: 0.75em 2.3em 0.75em 1em; line-height: 1.45;
  box-shadow: 0 0.8em 2.8em rgba(15,23,42,0.22), 0 0.15em 0.6em rgba(15,23,42,0.08);
  font-family: ui-sans-serif, system-ui, sans-serif; color: #1e293b; white-space: normal;
  opacity: 0; transition: opacity 0.18s; pointer-events: none; }
.gz-ann-bubble.gz-on { border-color: ${RED}; }
/* An open or peeked bubble is always fully legible, even when its marker is faded/ghosted. */
.gz-ann-bubble.gz-on, .gz-ann-bubble.gz-peek { opacity: 1 !important; pointer-events: auto; }
.gz-ann-bubble .gz-x { position: absolute; top: 0.3em; right: 0.3em; width: 1.7em; height: 1.7em; padding: 0;
  border: none; border-radius: 50%; background: transparent; color: #94a3b8; font: 1.25em/1.35 ui-sans-serif, system-ui, sans-serif; cursor: pointer; }
.gz-ann-bubble .gz-x:hover { background: #f1f5f9; color: #334155; }
.gz-ann-bubble:not(.gz-on) .gz-x { visibility: hidden; }
.gz-ann-leader { opacity: 0; transition: opacity 0.18s; }
.gz-ann-leader.gz-on { opacity: 1; }
`;

  // -- Helpers --------------------------------------------------------------
  const ANCHOR = {
    c: [-50, -50], n: [-50, 0], s: [-50, -100], e: [-100, -50], w: [0, -50],
    ne: [-100, 0], nw: [0, 0], se: [-100, -100], sw: [0, -100],
  };
  const num = (v, d) => (typeof v === 'number' && Number.isFinite(v) ? v : d);
  const pt = (p, d = [0, 0]) => (Array.isArray(p) && p.length >= 2 ? [num(+p[0], d[0]), num(+p[1], d[1])] : d);
  const svgEl = (tag, attrs = {}) => {
    const el = document.createElementNS(SVGNS, tag);
    for (const [k, v] of Object.entries(attrs)) if (v !== undefined && v !== null) el.setAttribute(k, String(v));
    return el;
  };
  const fmtValue = (v, decimals) => (typeof v === 'number' ? v.toFixed(num(decimals, 2)) : String(v));
  // Arrow head polygon at `tip`, pointing along `dir` (unit), size in viewBox units.
  const headPath = (tip, dir, size) => {
    const [x, y] = tip, [ux, uy] = dir, w = size * 0.45;
    const bx = x - ux * size, by = y - uy * size;
    return `M ${x} ${y} L ${bx - uy * w} ${by + ux * w} L ${bx + uy * w} ${by - ux * w} Z`;
  };
  const niceTicks = (a, b, step) => {
    const lo = Math.min(a, b), hi = Math.max(a, b);
    if (!(step > 0)) {
      const raw = (hi - lo) / 5 || 1, mag = 10 ** Math.floor(Math.log10(raw));
      step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw) || raw;
    }
    const out = [];
    for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(+v.toFixed(10));
    return out;
  };

  /**
   * Create an annotation layer inside `parent` (an element or shadow root). Without `fitTo`,
   * the layer fills its positioned parent, which must have the SVG viewBox's box. With
   * `fitTo: svgElement` it tracks that SVG's rendered viewBox (preserveAspectRatio meet),
   * relative to `frame` (the positioned element the layer sits in; default `parent`).
   * opts: { viewBox: [x,y,w,h], annotations: [], fitTo, frame, katexCss,
   *         onActivate(id, on), onMove(id, [x,y]), snap([x,y]) -> [x,y] }
   */
  function createAnnotationLayer(parent, opts = {}) {
    const host = opts.frame || parent;
    const [vx, vy, vw, vh] = opts.viewBox || [0, 0, 100, 100];
    const root = document.createElement('div');
    root.className = 'gz-ann';
    const style = document.createElement('style');
    style.textContent = CSS;
    root.appendChild(style);
    const rootNode = parent.getRootNode ? parent.getRootNode() : parent;
    if (global.ShadowRoot && (parent instanceof global.ShadowRoot || rootNode instanceof global.ShadowRoot)) {
      // KaTeX styles do not reach into shadow roots: link them in.
      const href = opts.katexCss || [...document.querySelectorAll('link[rel="stylesheet"]')].map((l) => l.href).find((h) => /katex/i.test(h));
      if (href) root.appendChild(Object.assign(document.createElement('link'), { rel: 'stylesheet', href }));
    }
    const vb = `${vx} ${vy} ${vw} ${vh}`;
    const strokes = svgEl('svg', { class: 'gz-ann-strokes', viewBox: vb, preserveAspectRatio: 'none' });
    const texts = document.createElement('div');
    const pins = document.createElement('div');
    const leaders = svgEl('svg', { class: 'gz-ann-leaders', viewBox: vb, preserveAspectRatio: 'none' });
    const bubbles = document.createElement('div');
    root.append(strokes, texts, pins, leaders, bubbles);
    parent.appendChild(root);

    const u = (v) => `calc(${v} * 100cqw / ${vw})`; // viewBox units -> CSS length
    const pctX = (x) => `${((x - vx) / vw) * 100}%`;
    const pctY = (y) => `${((y - vy) / vh) * 100}%`;

    // Track the SVG's rendered viewBox (preserveAspectRatio meet) when asked to.
    let ro = null;
    const reclamp = new Set(); // per-note "keep the bubble inside the figure" passes
    if (opts.fitTo) {
      const fit = () => {
        const r = opts.fitTo.getBoundingClientRect(), h = host.getBoundingClientRect();
        const s = Math.min(r.width / vw, r.height / vh);
        const w = vw * s, hh = vh * s;
        Object.assign(root.style, {
          left: `${r.left - h.left + (r.width - w) / 2}px`, top: `${r.top - h.top + (r.height - hh) / 2}px`,
          width: `${w}px`, height: `${hh}px`,
        });
        reclamp.forEach((f) => f());
      };
      fit();
      if (global.ResizeObserver) { ro = new ResizeObserver(fit); ro.observe(opts.fitTo); }
    }

    const items = new Map(); // id -> { spec, props, els, override }

    function textHtml(spec, props) {
      let src = spec.tex != null ? spec.tex : (spec.text != null ? spec.text : '');
      if (props.value !== undefined) src = String(src).replace(/\{\}/g, fmtValue(props.value, spec.decimals));
      return spec.tex != null ? texHtml(src) : richHtml(src);
    }

    function makeLabel(spec, props, parent) {
      const el = document.createElement('div');
      el.className = 'gz-ann-label' + (spec.box ? ' gz-boxed' : '') + (spec.class ? ` ${spec.class}` : '');
      el.style.fontSize = u(num(spec.size, 12));
      if (spec.color) el.style.color = spec.color;
      if (spec.weight) el.style.fontWeight = spec.weight;
      parent.appendChild(el);
      return el;
    }
    function placeLabel(el, at, anchor, rotate) {
      const [ax, ay] = ANCHOR[anchor] || ANCHOR.c;
      el.style.left = pctX(at[0]);
      el.style.top = pctY(at[1]);
      el.style.transform = `rotate(${rotate || 0}deg) translate(${ax}%, ${ay}%)`;
    }

    // ---- kinds -------------------------------------------------------------
    function buildLabel(it) {
      const el = makeLabel(it.spec, it.props, texts);
      el.classList.add('gz-ann-item');
      it.els = [el];
      it.update = () => {
        const p = it.props;
        el.innerHTML = textHtml(it.spec, p);
        placeLabel(el, [p.x, p.y], it.spec.anchor || 'c', p.rotate);
      };
    }

    function strokeAttrs(spec, dflt = '#334155') {
      return {
        stroke: spec.color || dflt, 'stroke-width': num(spec.width, 1.2), fill: 'none',
        'stroke-dasharray': spec.dash || null, 'stroke-linecap': 'round', 'stroke-linejoin': 'round',
      };
    }

    function buildLine(it) {
      const spec = it.spec;
      const g = svgEl('g', { class: 'gz-ann-item' });
      const pts = (spec.points || [spec.from, spec.to]).map((p) => pt(p));
      const path = svgEl('path', { ...strokeAttrs(spec), d: pts.map((p, i) => `${i ? 'L' : 'M'} ${p[0]} ${p[1]}`).join(' ') });
      g.appendChild(path);
      const head = spec.head || (spec.kind === 'arrow' ? 'end' : 'none');
      const hs = num(spec.head_size, 4 + num(spec.width, 1.2) * 2.5);
      const addHead = (tip, prev) => {
        const dx = tip[0] - prev[0], dy = tip[1] - prev[1], l = Math.hypot(dx, dy) || 1;
        g.appendChild(svgEl('path', { d: headPath(tip, [dx / l, dy / l], hs), fill: spec.color || '#334155' }));
      };
      if (pts.length >= 2 && (head === 'end' || head === 'both')) addHead(pts[pts.length - 1], pts[pts.length - 2]);
      if (pts.length >= 2 && (head === 'start' || head === 'both')) addHead(pts[0], pts[1]);
      strokes.appendChild(g);
      it.els = [g];
      it.update = () => g.setAttribute('transform', `translate(${it.props.x - it.x0} ${it.props.y - it.y0})`);
    }

    function buildRect(it) {
      const spec = it.spec;
      const [w, h] = pt(spec.size, [10, 10]);
      const r = svgEl('rect', { ...strokeAttrs(spec, RED), width: w, height: h, rx: num(spec.rx, 0), fill: spec.fill || 'none', class: 'gz-ann-item' });
      strokes.appendChild(r);
      it.els = [r];
      it.update = () => { r.setAttribute('x', it.props.x); r.setAttribute('y', it.props.y); };
    }

    function buildAxis(it) {
      const spec = it.spec;
      const from = pt(spec.from), to = pt(spec.to);
      const dx = to[0] - from[0], dy = to[1] - from[1], len = Math.hypot(dx, dy) || 1;
      const ux = dx / len, uy = dy / len;
      // Ticks and labels go to one side: "right"/"left" of the direction of travel on screen.
      let side = spec.side;
      if (side !== 'left' && side !== 'right') side = Math.abs(ux) >= Math.abs(uy) ? (ux >= 0 ? 'right' : 'left') : (uy <= 0 ? 'left' : 'right');
      const [nx, ny] = side === 'right' ? [-uy, ux] : [uy, -ux];
      const [d0, d1] = Array.isArray(spec.domain) ? spec.domain : [0, 1];
      const at = (v) => { const t = (v - d0) / ((d1 - d0) || 1); return [from[0] + dx * t, from[1] + dy * t]; };
      const tl = num(spec.tick_len, 4), size = num(spec.size, 10), gap = num(spec.gap, 3);
      const g = svgEl('g', { class: 'gz-ann-item' });
      const sa = strokeAttrs(spec);
      g.appendChild(svgEl('line', { ...sa, x1: from[0], y1: from[1], x2: to[0], y2: to[1] }));
      if (spec.arrow) g.appendChild(svgEl('path', { d: headPath(to, [ux, uy], num(spec.head_size, 7)), fill: spec.color || '#334155' }));
      const anchor = Math.abs(nx) >= Math.abs(ny) ? (nx > 0 ? 'w' : 'e') : (ny > 0 ? 'n' : 's');
      const labels = [];
      const tickVals = Array.isArray(spec.ticks) ? spec.ticks.map((t) => (typeof t === 'object' ? t.at : t)) : (spec.ticks === false ? [] : niceTicks(d0, d1, num(spec.step, 0)));
      const tickTex = Array.isArray(spec.ticks) ? spec.ticks.map((t) => (typeof t === 'object' ? t.tex : null)) : [];
      tickVals.forEach((v, k) => {
        const p = at(v);
        if (spec.grid) g.appendChild(svgEl('line', { stroke: spec.grid_color || '#e2e8f0', 'stroke-width': 0.8, x1: p[0], y1: p[1], x2: p[0] - nx * spec.grid, y2: p[1] - ny * spec.grid }));
        g.appendChild(svgEl('line', { ...sa, x1: p[0], y1: p[1], x2: p[0] + nx * tl, y2: p[1] + ny * tl }));
        if (spec.tick_labels === false) return;
        const tex = tickTex[k] != null ? tickTex[k] : fmtValue(v, spec.decimals != null ? spec.decimals : (Number.isInteger(v) ? 0 : 2));
        const el = makeLabel({ size, color: spec.color }, {}, texts);
        el.innerHTML = texHtml(tex);
        placeLabel(el, [p[0] + nx * (tl + gap), p[1] + ny * (tl + gap)], anchor, 0);
        labels.push(el);
      });
      if (spec.label) {
        const L = typeof spec.label === 'string' ? { tex: spec.label } : spec.label;
        const mid = at((d0 + d1) / 2);
        // Clear the tick labels: their extent along the normal, plus half the axis label's height.
        const across = Math.abs(nx) >= Math.abs(ny)
          ? labels.reduce((m, l) => Math.max(m, l.textContent.length), 0) * 0.58 * size
          : (labels.length ? size * 1.25 : 0);
        const off = num(L.offset, tl + gap + across + gap + num(L.size, size * 1.1) * 0.7);
        const rot = L.rotate != null ? L.rotate : (Math.abs(uy) > Math.abs(ux) ? -90 : 0);
        const el = makeLabel({ size: num(L.size, size * 1.1), color: L.color || spec.color }, {}, texts);
        el.innerHTML = L.tex != null ? texHtml(L.tex) : richHtml(L.text || '');
        placeLabel(el, L.at ? pt(L.at) : [mid[0] + nx * off, mid[1] + ny * off], 'c', 0);
        if (rot) el.style.transform = `rotate(${rot}deg) translate(-50%, -50%)`;
        labels.push(el);
      }
      strokes.appendChild(g);
      labels.forEach((l) => l.classList.add('gz-ann-item'));
      it.els = [g, ...labels];
      it.update = () => {};
    }

    function buildNote(it) {
      const spec = it.spec;
      const r = num(spec.marker, 9);
      const pin = document.createElement('div');
      pin.className = 'gz-ann-pin gz-ann-item';
      pin.style.width = pin.style.height = u(2 * r);
      pin.style.fontSize = u(2 * r);
      pin.innerHTML = '<span class="gz-idle">?!</span><span class="gz-ring"></span><span class="gz-core"></span><span class="gz-dot"></span>';
      const bub = document.createElement('div');
      bub.className = 'gz-ann-bubble gz-ann-item';
      bub.style.fontSize = u(num(spec.size, 11.5));
      bub.style.maxWidth = u(num(spec.max_width, 240));
      bub.innerHTML = `<button type="button" class="gz-x" title="Close">×</button><div class="gz-ann-text"></div>`;
      const lead = svgEl('line', { class: 'gz-ann-leader gz-ann-item', stroke: RED, 'stroke-width': 1.6, 'stroke-linecap': 'round' });
      pins.appendChild(pin);
      leaders.appendChild(lead);
      bubbles.appendChild(bub);
      it.els = [pin, bub, lead];
      const gx = num(spec.gap_x, 28), gy = num(spec.gap_y, 22);
      it.update = () => {
        const p = it.props;
        bub.querySelector('.gz-ann-text').innerHTML = textHtml(spec, p);
        let place = spec.place && spec.place !== 'auto' ? spec.place : null;
        if (!place) place = ((p.y - vy) / vh < 0.25 ? 's' : 'n') + ((p.x - vx) / vw > 0.62 ? 'w' : 'e');
        const sx = place.includes('w') ? -1 : 1, sy = place.includes('s') ? 1 : -1;
        for (const el of [pin, bub]) { el.style.left = pctX(p.x); el.style.top = pctY(p.y); }
        bub.style.transform = `translate(${sx < 0 ? `calc(-100% - ${u(gx)})` : u(gx)}, ${sy < 0 ? `calc(-100% - ${u(gy)})` : u(gy)})`;
        // Leader: from the marker's rim to just inside the bubble's near corner.
        const ex = sx * (gx + 9), ey = sy * (gy + 9), l = Math.hypot(ex, ey), rr = r + 0.5;
        lead.setAttribute('x1', p.x + (ex / l) * rr); lead.setAttribute('y1', p.y + (ey / l) * rr);
        lead.setAttribute('x2', p.x + ex); lead.setAttribute('y2', p.y + ey);
        clamp();
      };
      // Nudge the bubble back inside the figure if it would stick out (the leader still meets it,
      // since the nudge only moves the bubble's far edges towards the marker).
      const clamp = () => {
        const R = root.getBoundingClientRect();
        if (!R.width) return;
        bub.style.translate = '';
        const b = bub.getBoundingClientRect(), pad = (4 * R.width) / vw;
        if (!b.width) return; // hidden: measured again when shown
        let dx = 0, dy = 0;
        if (b.right > R.right - pad) dx = R.right - pad - b.right;
        if (b.left + dx < R.left + pad) dx = R.left + pad - b.left;
        if (b.bottom > R.bottom - pad) dy = R.bottom - pad - b.bottom;
        if (b.top + dy < R.top + pad) dy = R.top + pad - b.top;
        const k = vw / R.width;
        if (dx || dy) bub.style.translate = `${u(dx * k)} ${u(dy * k)}`;
      };
      reclamp.add(clamp);
      it.clamp = clamp;
      it.isOpen = () => (it.override != null ? it.override : num(it.props.active, 0) >= 0.5);
      it.paint = () => {
        const on = it.isOpen();
        for (const el of it.els) el.classList.toggle('gz-on', on);
        if (on) bub.classList.remove('gz-peek');
      };
      const setOpen = (on) => {
        if (opts.onActivate) opts.onActivate(spec.id, on);
        else { it.override = on; it.paint(); }
      };
      bub.querySelector('.gz-x').addEventListener('click', (ev) => { ev.stopPropagation(); setOpen(false); });
      bub.addEventListener('pointerdown', (ev) => ev.stopPropagation());
      let peekTimer = null;
      const peek = (on) => {
        clearTimeout(peekTimer);
        if (on && !it.isOpen()) bub.classList.add('gz-peek');
        else if (!on) peekTimer = setTimeout(() => bub.classList.remove('gz-peek'), 250);
      };
      for (const el of [pin, bub]) {
        el.addEventListener('pointerenter', () => peek(true));
        el.addEventListener('pointerleave', () => peek(false));
      }
      pin.addEventListener('pointerdown', (ev) => {
        if (ev.button !== 0) return;
        ev.stopPropagation();
        ev.preventDefault();
        const rect = root.getBoundingClientRect();
        const toVb = (e) => [vx + ((e.clientX - rect.left) / rect.width) * vw, vy + ((e.clientY - rect.top) / rect.height) * vh];
        const start = toVb(ev), x0 = it.props.x, y0 = it.props.y;
        let moved = false, cur = [x0, y0];
        const onMove = (me) => {
          if (!opts.onMove) return;
          const q = toVb(me);
          if (!moved && Math.hypot((me.clientX - ev.clientX), (me.clientY - ev.clientY)) < 3) return;
          if (!moved) { moved = true; pin.classList.add('gz-drag'); bub.classList.remove('gz-peek'); }
          cur = [x0 + q[0] - start[0], y0 + q[1] - start[1]];
          if (opts.snap) cur = opts.snap(cur);
          it.props.x = cur[0]; it.props.y = cur[1];
          it.update();
        };
        const onUp = () => {
          global.removeEventListener('pointermove', onMove, true);
          global.removeEventListener('pointerup', onUp, true);
          pin.classList.remove('gz-drag');
          if (!moved) { bub.classList.remove('gz-peek'); if (!it.isOpen()) setOpen(true); return; }
          if (cur[0] !== x0 || cur[1] !== y0) opts.onMove(spec.id, cur);
        };
        global.addEventListener('pointermove', onMove, true);
        global.addEventListener('pointerup', onUp, true);
      });
    }

    const BUILD = { label: buildLabel, text: buildLabel, line: buildLine, arrow: buildLine, rect: buildRect, axis: buildAxis, note: buildNote };

    function paintVisibility(it) {
      const vis = num(it.props.visible, 1) * num(it.props.opacity, 1);
      for (const el of it.els) {
        el.classList.toggle('gz-hidden', vis <= 0.01);
        el.style.opacity = vis >= 0.999 ? '' : String(vis);
      }
      if (it.clamp && vis > 0.01) it.clamp();
    }

    function setAnnotations(list) {
      for (const it of items.values()) for (const el of it.els || []) el.remove();
      items.clear();
      reclamp.clear();
      for (const spec of list || []) {
        if (!spec || spec.id == null) continue;
        const kind = spec.kind || 'label';
        const build = BUILD[kind];
        if (!build) continue;
        const at = pt(spec.at || spec.from || (spec.points && spec.points[0]));
        const it = {
          spec: { ...spec, id: String(spec.id), kind },
          props: { visible: spec.visible === false ? 0 : 1, opacity: num(spec.opacity, 1), active: spec.active ? 1 : 0, x: at[0], y: at[1], rotate: num(spec.rotate, 0), value: spec.value },
          x0: at[0], y0: at[1], override: null,
        };
        build(it);
        it.update();
        if (it.paint) it.paint();
        paintVisibility(it);
        items.set(it.spec.id, it);
      }
    }

    // Apply engine values: { "@ann:<id>.<prop>": number, ... } (other keys are ignored).
    function apply(attrs) {
      let sceneMovedNotes = false;
      const touched = new Set();
      for (const [key, val] of Object.entries(attrs || {})) {
        if (!key.startsWith('@ann:')) continue;
        const dot = key.lastIndexOf('.');
        const it = items.get(key.slice(5, dot));
        if (!it) continue;
        const prop = key.slice(dot + 1);
        const v = typeof val === 'number' ? val : (Array.isArray(val) ? val[0] : parseFloat(val));
        if (it.props[prop] === v) continue;
        it.props[prop] = v;
        touched.add(it);
        if (it.spec.kind === 'note' && (prop === 'active' || prop === 'visible')) sceneMovedNotes = true;
      }
      // The scene changed a note (e.g. the next step): it takes back control of all notes.
      if (sceneMovedNotes) for (const it of items.values()) if (it.override != null) { it.override = null; touched.add(it); }
      for (const it of touched) {
        it.update();
        if (it.paint) it.paint();
        paintVisibility(it);
      }
    }

    setAnnotations(opts.annotations);
    return {
      root,
      apply,
      setAnnotations,
      get: (id) => items.get(String(id)),
      destroy() { if (ro) ro.disconnect(); root.remove(); },
    };
  }

  global.GizmoAnnotations = { createAnnotationLayer, texHtml, richHtml };
})(typeof globalThis !== 'undefined' ? globalThis : window);
// <<< gizmo-annotations
