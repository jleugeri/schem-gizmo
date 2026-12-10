import { $ } from './host.js';
import { SVG_NS, renderAllKatex, showToast, state, symbolSpec, symbolSvg } from './app.js';
import { clearSelection, mutate, selectComponent, selectMultiple, selectNet, selectPin } from './sidebar.js';
import { drawIssueAndNoteMarkers } from './live.js';

export function svgPointFromEvent(svg, ev) {
  const pt = svg.createSVGPoint();
  pt.x = ev.clientX;
  pt.y = ev.clientY;
  const ctm = svg.getScreenCTM();
  return ctm ? pt.matrixTransform(ctm.inverse()) : { x: 0, y: 0 };
}

export function screenToSvg(clientX, clientY) {
  const vp = $('stageViewport');
  const rect = vp.getBoundingClientRect();
  const vpX = clientX - rect.left;
  const vpY = clientY - rect.top;
  const { panX, panY, zoom } = state.cam;
  const { ox, oy } = state.svgMeta;
  return {
    x: (vpX - (panX - ox * zoom)) / zoom,
    y: (vpY - (panY - oy * zoom)) / zoom,
  };
}

export function fitCameraToSchematic() {
  const vp = $('stageViewport');
  if (!vp) return;
  const { vbW, vbH, ox, oy } = state.svgMeta;
  const availW = Math.max(240, vp.clientWidth - 96);
  const availH = Math.max(200, vp.clientHeight - 96);
  const z = Math.max(0.35, Math.min(1.5, Math.min(availW / vbW, availH / vbH)));
  state.cam = {
    zoom: z,
    panX: (vp.clientWidth - vbW * z) / 2 + ox * z,
    panY: (vp.clientHeight - vbH * z) / 2 + oy * z,
    initialized: true,
  };
  applyCamera();
}

export function applyCamera() {
  const { panX, panY, zoom } = state.cam;
  const { ox, oy, cellPx, vbW, vbH } = state.svgMeta;
  const wrap = $('svgHost').querySelector('.svg-stage-wrap');
  const svg = $('svgHost').querySelector('svg');
  if (wrap && svg) {
    wrap.style.left = `${(panX - ox * zoom).toFixed(2)}px`;
    wrap.style.top = `${(panY - oy * zoom).toFixed(2)}px`;
    svg.style.width = `${(vbW * zoom).toFixed(2)}px`;
    svg.style.height = `${(vbH * zoom).toFixed(2)}px`;
    wrap.style.setProperty('--label-zoom', zoom.toFixed(4));
  }
  const gridSvg = $('infiniteGridSvg');
  if (gridSvg) {
    gridSvg.style.display = state.showGrid ? 'block' : 'none';
    const minor = cellPx * zoom;
    const major = minor * 2;
    const mPat = $('gridMinorPat');
    const MPat = $('gridMajorPat');
    if (mPat && MPat && minor > 2) {
      mPat.setAttribute('width', minor.toFixed(3));
      mPat.setAttribute('height', minor.toFixed(3));
      mPat.querySelector('path').setAttribute('d', `M ${minor.toFixed(3)} 0 L 0 0 0 ${minor.toFixed(3)}`);
      MPat.setAttribute('width', major.toFixed(3));
      MPat.setAttribute('height', major.toFixed(3));
      MPat.setAttribute('patternTransform', `translate(${panX.toFixed(2)}, ${panY.toFixed(2)})`);
      const mr = MPat.querySelector('rect');
      mr.setAttribute('width', major.toFixed(3));
      mr.setAttribute('height', major.toFixed(3));
      MPat.querySelector('path').setAttribute('d', `M ${major.toFixed(3)} 0 L 0 0 0 ${major.toFixed(3)}`);
    }
  }
  $('zoomLabel').textContent = `${Math.round(zoom * 100)}%`;
}

export function zoomAtViewportPoint(vpX, vpY, factor) {
  const oldZ = state.cam.zoom;
  const newZ = Math.max(0.25, Math.min(3.5, oldZ * factor));
  if (Math.abs(newZ - oldZ) < 1e-4) return;
  const ratio = newZ / oldZ;
  state.cam.panX = vpX - (vpX - state.cam.panX) * ratio;
  state.cam.panY = vpY - (vpY - state.cam.panY) * ratio;
  state.cam.zoom = newZ;
  applyCamera();
}

export function mountSvg() {
  const host = $('svgHost');
  host.innerHTML = `<div class="svg-stage-wrap">${state.svgHtml}<div class="html-labels-overlay" id="htmlLabelsOverlay"></div></div>`;
  const svg = host.querySelector('svg');
  const overlay = $('htmlLabelsOverlay');
  if (!svg || !overlay) return;

  const vb = (svg.getAttribute('viewBox') || '').trim().split(/\s+/).map(Number);
  state.svgMeta = {
    ox: parseFloat(svg.getAttribute('data-origin-x') || '0'),
    oy: parseFloat(svg.getAttribute('data-origin-y') || '0'),
    cellPx: parseFloat(svg.getAttribute('data-cell-px') || '30'),
    vbW: (vb.length === 4 && vb[2] > 0) ? vb[2] : 600,
    vbH: (vb.length === 4 && vb[3] > 0) ? vb[3] : 400,
  };

  if (!state.cam.initialized) fitCameraToSchematic();
  else applyCamera();

  buildHtmlLabelsOverlay(svg, overlay);
  drawIssueAndNoteMarkers(svg);
  highlightSelections(svg);
  updateProbeVisibility(svg);
  wireSvgInteractions(svg);
}

export function buildHtmlLabelsOverlay(svg, overlay) {
  overlay.innerHTML = '';
  state.probeValMirrors.clear();
  const vbW = state.svgMeta.vbW || 1;
  const vbH = state.svgMeta.vbH || 1;

  // Component KaTeX labels (HTML overlay positioned in exact % of SVG viewBox -> Safari-proof!)
  svg.querySelectorAll('#labels-layer .schem-label').forEach((anchor) => {
    const compId = anchor.getAttribute('data-comp') || '';
    const anchorX = parseFloat(anchor.getAttribute('data-anchor-x') || '0');
    const anchorY = parseFloat(anchor.getAttribute('data-anchor-y') || '0');
    const offX = parseFloat(anchor.getAttribute('data-offset-x') || '0');
    const offY = parseFloat(anchor.getAttribute('data-offset-y') || '0');
    const lx = parseFloat(anchor.getAttribute('data-label-x') || String(anchorX + offX));
    const ly = parseFloat(anchor.getAttribute('data-label-y') || String(anchorY + offY));
    const tex = anchor.getAttribute('data-tex') || '';

    const item = document.createElement('div');
    item.className = 'html-label-item html-comp-label';
    item.setAttribute('data-comp', compId);
    item.style.left = `${(lx / vbW) * 100}%`;
    item.style.top = `${(ly / vbH) * 100}%`;

    const box = document.createElement('span');
    box.className = 'schem-label-box';
    box.setAttribute('data-katex', tex);
    box.textContent = tex;
    item.appendChild(box);
    overlay.appendChild(item);

    item.addEventListener('click', (ev) => ev.stopPropagation());
    item.addEventListener('pointerdown', (ev) => {
      ev.stopPropagation();
      selectComponent(compId);
      const startSvg = svgPointFromEvent(svg, ev);
      let curOffX = offX;
      let curOffY = offY;
      let moved = false;

      const onMove = (me) => {
        const p = svgPointFromEvent(svg, me);
        if (Math.hypot(p.x - startSvg.x, p.y - startSvg.y) > 2) moved = true;
        if (!moved) return;
        curOffX = offX + (p.x - startSvg.x);
        curOffY = offY + (p.y - startSvg.y);
        item.style.left = `${((anchorX + curOffX) / vbW) * 100}%`;
        item.style.top = `${((anchorY + curOffY) / vbH) * 100}%`;
      };

      const onUp = async () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        if (!moved) return;
        await mutate({
          op: 'set_label_offset',
          id: compId,
          offset: [Math.round(curOffX * 10) / 10, Math.round(curOffY * 10) / 10],
        });
        showToast(`Pinned label offset for ${compId}`);
      };
      state.activeDragCancel = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        item.style.left = `${((anchorX + offX) / vbW) * 100}%`;
        item.style.top = `${((anchorY + offY) / vbH) * 100}%`;
      };

      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    });
  });

  // Probe KaTeX labels (voltage & current arrow badges)
  svg.querySelectorAll('#labels-layer .schem-probe-label').forEach((anchor) => {
    const probeId = anchor.getAttribute('data-probe') || '';
    const kind = anchor.getAttribute('data-probe-kind') || 'voltage';
    const anchorX = parseFloat(anchor.getAttribute('data-anchor-x') || '0');
    const anchorY = parseFloat(anchor.getAttribute('data-anchor-y') || '0');
    const offX = parseFloat(anchor.getAttribute('data-offset-x') || '0');
    const offY = parseFloat(anchor.getAttribute('data-offset-y') || '0');
    const lx = parseFloat(anchor.getAttribute('data-label-x') || String(anchorX + offX));
    const ly = parseFloat(anchor.getAttribute('data-label-y') || String(anchorY + offY));
    const tex = anchor.getAttribute('data-tex') || '';
    const readout = anchor.getAttribute('data-readout') || '';

    const item = document.createElement('div');
    item.className = `html-label-item html-probe-label ${kind}`;
    item.setAttribute('data-probe', probeId);
    ['data-probe-net', 'data-probe-nets', 'data-probe-comp', 'data-probe-comps', 'data-probe-pin'].forEach((attr) => {
      const val = anchor.getAttribute(attr);
      if (val !== null) item.setAttribute(attr, val);
    });
    item.style.left = `${(lx / vbW) * 100}%`;
    item.style.top = `${(ly / vbH) * 100}%`;

    const box = document.createElement('span');
    box.className = 'schem-label-box';
    if (kind === 'current') {
      box.innerHTML = `<svg width="13" height="10" viewBox="0 0 13 10" style="flex-shrink:0"><path d="M1 5H11M8 2L11 5L8 8" fill="none" stroke="#059669" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
    }
    const texSpan = document.createElement('span');
    texSpan.setAttribute('data-katex', tex);
    texSpan.textContent = tex;
    const valSpan = document.createElement('span');
    valSpan.className = 'probe-val';
    valSpan.textContent = readout;
    if (probeId) state.probeValMirrors.set(`probe-${probeId}-val`, valSpan);
    if (probeId && readout !== '') {
      const eq = document.createElement('span');
      eq.className = 'probe-eq';
      eq.textContent = '=';
      box.append(texSpan, eq, valSpan);
    } else {
      box.append(texSpan, valSpan);
    }
    item.appendChild(box);
    overlay.appendChild(item);

    item.addEventListener('click', (ev) => ev.stopPropagation());
    item.addEventListener('pointerdown', (ev) => {
      ev.stopPropagation();
      const startSvg = svgPointFromEvent(svg, ev);
      let curOffX = offX;
      let curOffY = offY;
      let moved = false;

      const onMove = (me) => {
        const p = svgPointFromEvent(svg, me);
        if (Math.hypot(p.x - startSvg.x, p.y - startSvg.y) > 2) moved = true;
        if (!moved) return;
        curOffX = offX + (p.x - startSvg.x);
        curOffY = offY + (p.y - startSvg.y);
        item.style.left = `${((anchorX + curOffX) / vbW) * 100}%`;
        item.style.top = `${((anchorY + curOffY) / vbH) * 100}%`;
      };

      const onUp = async () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        if (!moved) return;
        await mutate({
          op: 'update_probe',
          id: probeId,
          label_offset: [Math.round(curOffX * 10) / 10, Math.round(curOffY * 10) / 10],
        });
        showToast(`Moved probe label ${probeId}`);
      };
      state.activeDragCancel = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        item.style.left = `${((anchorX + offX) / vbW) * 100}%`;
        item.style.top = `${((anchorY + offY) / vbH) * 100}%`;
      };

      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    });
  });

  // Net labels of label-only nets (fixed at their pin stubs; not draggable).
  svg.querySelectorAll('#labels-layer .schem-net-label').forEach((anchor) => {
    const lx = parseFloat(anchor.getAttribute('data-label-x') || '0');
    const ly = parseFloat(anchor.getAttribute('data-label-y') || '0');
    const tex = anchor.getAttribute('data-tex') || '';
    const item = document.createElement('div');
    item.className = 'html-label-item html-net-label';
    item.setAttribute('data-net', anchor.getAttribute('data-net') || '');
    item.style.left = `${(lx / vbW) * 100}%`;
    item.style.top = `${(ly / vbH) * 100}%`;
    item.style.pointerEvents = 'none';
    const box = document.createElement('span');
    box.className = 'schem-label-box';
    box.setAttribute('data-katex', tex);
    box.textContent = tex;
    item.appendChild(box);
    overlay.appendChild(item);
  });

  renderAllKatex(overlay);
  svg.classList.add('has-html-labels');
}

export function isPortComp(id) {
  return state.schematic?.components?.some((c) => c.id === id && c.kind === 'port') || false;
}

export function isSupplyComp(id) {
  return state.schematic?.components?.some((c) => c.id === id && (c.kind === 'vdd' || c.kind === 'gnd')) || false;
}

export function highlightSelections(svg) {
  svg.querySelectorAll('.selected-comp').forEach((n) => n.classList.remove('selected-comp'));
  svg.querySelectorAll('.selected-net').forEach((n) => n.classList.remove('selected-net'));
  svg.querySelectorAll('.selected-pin').forEach((n) => n.classList.remove('selected-pin'));
  svg.querySelectorAll('.multi-selected-pin').forEach((n) => n.classList.remove('multi-selected-pin'));
  svg.querySelectorAll('.multi-parent-comp').forEach((n) => n.classList.remove('multi-parent-comp'));
  svg.querySelectorAll('.hover-focus').forEach((n) => n.classList.remove('hover-focus'));

  if (state.selectedComp) {
    const el = svg.querySelector(`[id="${CSS.escape(state.selectedComp)}"]`);
    if (el) el.classList.add('selected-comp');
    if (isPortComp(state.selectedComp)) {
      const pinEl = svg.querySelector(`.schem-pin-hit[data-comp="${CSS.escape(state.selectedComp)}"][data-pin="p"]`);
      if (pinEl) pinEl.classList.add('selected-pin');
    }
  }
  if (state.selectedNet) {
    const el = svg.querySelector(`[data-net="${CSS.escape(state.selectedNet)}"]`);
    if (el) el.classList.add('selected-net');
  }
  if (state.selectedPin) {
    const sel = `.schem-pin-hit[data-comp="${CSS.escape(state.selectedPin.comp)}"][data-pin="${CSS.escape(state.selectedPin.pin)}"]`;
    const el = svg.querySelector(sel);
    if (el) el.classList.add('selected-pin');
    if (isPortComp(state.selectedPin.comp)) {
      const compEl = svg.querySelector(`[id="${CSS.escape(state.selectedPin.comp)}"]`);
      if (compEl) compEl.classList.add('selected-comp');
    }
  }
  for (const item of state.multiSelected || []) {
    if (item.type === 'comp') {
      const el = svg.querySelector(`[id="${CSS.escape(item.id)}"]`);
      if (el) el.classList.add('selected-comp');
      if (isPortComp(item.id)) {
        const pinEl = svg.querySelector(`.schem-pin-hit[data-comp="${CSS.escape(item.id)}"][data-pin="p"]`);
        if (pinEl) pinEl.classList.add('selected-pin', 'multi-selected-pin');
      }
    } else if (item.type === 'pin') {
      const sel = `.schem-pin-hit[data-comp="${CSS.escape(item.comp)}"][data-pin="${CSS.escape(item.pin)}"]`;
      const el = svg.querySelector(sel);
      if (el) el.classList.add('selected-pin', 'multi-selected-pin');
      const compEl = svg.querySelector(`[id="${CSS.escape(item.comp)}"]`);
      if (compEl) compEl.classList.add('multi-parent-comp');
    } else if (item.type === 'net') {
      const el = svg.querySelector(`[data-net="${CSS.escape(item.id)}"]`);
      if (el) el.classList.add('selected-net');
    }
  }
}

export function setHoverFocus(svg, item) {
  if (!svg) return;
  svg.querySelectorAll('.hover-focus').forEach((n) => n.classList.remove('hover-focus'));
  if (!item) return;
  if (item.type === 'comp') {
    const el = svg.querySelector(`[id="${CSS.escape(item.id)}"]`);
    if (el) el.classList.add('hover-focus');
    if (isPortComp(item.id)) {
      const pinEl = svg.querySelector(`.schem-pin-hit[data-comp="${CSS.escape(item.id)}"][data-pin="p"]`);
      if (pinEl) pinEl.classList.add('hover-focus');
    }
  } else if (item.type === 'pin') {
    const pinEl = svg.querySelector(`.schem-pin-hit[data-comp="${CSS.escape(item.comp)}"][data-pin="${CSS.escape(item.pin)}"]`);
    if (pinEl) pinEl.classList.add('hover-focus');
    const compEl = svg.querySelector(`[id="${CSS.escape(item.comp)}"]`);
    if (compEl) compEl.classList.add('hover-focus');
  } else if (item.type === 'net') {
    const el = svg.querySelector(`[data-net="${CSS.escape(item.id)}"]`);
    if (el) el.classList.add('hover-focus');
  }
}

export function probeMatchesSelection(el, pinNetId) {
  if (state.showAllProbes || state.previewMode) return true;
  const pid = el.getAttribute('data-probe') || '';
  const pComp = el.getAttribute('data-probe-comp') || '';
  const pComps = (el.getAttribute('data-probe-comps') || '').split(',').filter(Boolean);
  const pNet = el.getAttribute('data-probe-net') || '';
  const pNets = (el.getAttribute('data-probe-nets') || '').split(',').filter(Boolean);
  const pPin = el.getAttribute('data-probe-pin') || '';
  if (state.hoveredProbeId && pid === state.hoveredProbeId) return true;
  if (state.selectedComp) return (pComp === state.selectedComp) || pComps.includes(state.selectedComp);
  if (state.selectedNet) return pNet === state.selectedNet || pNets.includes(state.selectedNet);
  if (state.selectedPin) {
    const pk = `${state.selectedPin.comp}.${state.selectedPin.pin}`;
    return (pPin === pk) || (!pPin && !!pinNetId && (pNet === pinNetId || pNets.includes(pinNetId)));
  }
  if (state.multiSelected && state.multiSelected.length > 0) {
    return state.multiSelected.some((item) => {
      if (item.type === 'comp') return pComp === item.id || pComps.includes(item.id);
      if (item.type === 'net') return pNet === item.id || pNets.includes(item.id);
      if (item.type === 'pin') {
        const pk = `${item.comp}.${item.pin}`;
        const pNetObj = state.schematic?.nets?.find((n) =>
          n.pins.some((pr) => pr.comp === item.comp && pr.pin === item.pin)
        );
        return (pPin === pk) || (!pPin && !!pNetObj && (pNet === pNetObj.id || pNets.includes(pNetObj.id)));
      }
      return false;
    });
  }
  return false;
}

export function updateProbeVisibility(svg) {
  if (!svg) return;
  svg.classList.toggle('probes-selected-only', !(state.showAllProbes || state.previewMode));
  let pinNetId = null;
  if (state.selectedPin && state.schematic) {
    const n = state.schematic.nets.find((net) =>
      net.pins.some((pr) => pr.comp === state.selectedPin.comp && pr.pin === state.selectedPin.pin)
    );
    if (n) pinNetId = n.id;
  }
  svg.querySelectorAll('.probe-item').forEach((el) => {
    el.classList.toggle('probe-visible', probeMatchesSelection(el, pinNetId));
  });
  const overlay = $('htmlLabelsOverlay');
  if (overlay) {
    overlay.querySelectorAll('.html-probe-label').forEach((el) => {
      el.classList.toggle('probe-hidden', !probeMatchesSelection(el, pinNetId));
    });
  }
}

export function compFootprint(compOrKind) {
  if (typeof compOrKind === 'string') {
    if (compOrKind === 'vdd' || compOrKind === 'gnd' || compOrKind === 'port') return [0, 0];
    if (compOrKind === 'module') return [4, 2];
    return [2, 2];
  }
  const c = compOrKind;
  if (c.kind === 'vdd' || c.kind === 'gnd' || c.kind === 'port') return [0, 0];
  if (c.nest?.expanded) return [0, 0]; // only a frame; anchored at its top-left corner
  if (c.kind !== 'module') return [2, 2];
  let nL = 0, nR = 0, nT = 0, nB = 0;
  for (const p of (c.block_pins || [])) {
    if (p.side === 'right') nR++;
    else if (p.side === 'top') nT++;
    else if (p.side === 'bottom') nB++;
    else nL++;
  }
  const bw = Math.max(4, Math.max(1, nT, nB) * 2);
  const bh = Math.max(2, Math.max(1, nL, nR) * 2);
  return (c.rot % 2 === 1) ? [bh, bw] : [bw, bh];
}

export function isFootprintFreeLocal(gx, gy, w, h, ignoreId) {
  for (const c of (state.schematic?.components || [])) {
    if (c.id === ignoreId) continue;
    const [cw, ch] = compFootprint(c);
    if (w > 0 && h > 0 && cw > 0 && ch > 0) {
      if (gx < c.gx + cw && c.gx < gx + w && gy < c.gy + ch && c.gy < gy + h) return false;
    } else if (w === 0 && h === 0 && cw === 0 && ch === 0) {
      if (gx === c.gx && gy === c.gy) return false;
    } else if (w === 0 && h === 0 && cw > 0 && ch > 0) {
      if (gx > c.gx && gx < c.gx + cw && gy > c.gy && gy < c.gy + ch) return false;
    } else if (w > 0 && h > 0 && cw === 0 && ch === 0) {
      if (c.gx > gx && c.gx < gx + w && c.gy > gy && c.gy < gy + h) return false;
    }
  }
  return true;
}

export function findNearestLegalGrid(comp, targetGx, targetGy) {
  const [w, h] = compFootprint(comp);
  if (isFootprintFreeLocal(targetGx, targetGy, w, h, comp.id)) return [targetGx, targetGy];
  for (let r = 1; r <= 8; r++) {
    let best = null;
    let bestD2 = Infinity;
    for (let dy = -r; dy <= r; dy++) {
      for (let dx = -r; dx <= r; dx++) {
        if (Math.max(Math.abs(dx), Math.abs(dy)) !== r) continue;
        const nx = targetGx + dx;
        const ny = targetGy + dy;
        if (isFootprintFreeLocal(nx, ny, w, h, comp.id)) {
          const d2 = dx * dx + dy * dy;
          if (d2 < bestD2) { bestD2 = d2; best = [nx, ny]; }
        }
      }
    }
    if (best) return best;
  }
  return [comp.gx ?? 0, comp.gy ?? 0];
}

export function collectObjectsAtPoint(svg, clientX, clientY) {
  const els = document.elementsFromPoint(clientX, clientY);
  const pinKeys = new Set();
  const pins = [];
  const compIds = new Set();
  const comps = [];
  const netIds = new Set();
  const nets = [];

  const addPin = (comp, pin) => {
    if (!comp || !pin) return;
    const k = `${comp}.${pin}`;
    if (!pinKeys.has(k)) {
      pinKeys.add(k);
      pins.push({ type: 'pin', comp, pin });
    }
  };

  for (const el of els) {
    if (!svg.contains(el)) continue;
    if (el.classList?.contains('schem-pin-hit')) {
      addPin(el.getAttribute('data-comp'), el.getAttribute('data-pin'));
      continue;
    }
    const compEl = el.closest?.('.schem-comp');
    if (compEl && svg.contains(compEl)) {
      const cid = compEl.getAttribute('data-comp');
      if (cid && !compIds.has(cid)) {
        compIds.add(cid);
        comps.push({ type: 'comp', id: cid });
      }
      continue;
    }
    if (el.classList?.contains('schem-wire-hit') || el.classList?.contains('schem-wire')) {
      const netEl = el.closest?.('.schem-net');
      if (netEl && svg.contains(netEl)) {
        const nid = netEl.getAttribute('data-net');
        if (nid && !netIds.has(nid)) {
          netIds.add(nid);
          nets.push({ type: 'net', id: nid });
        }
      }
    }
  }

  // Geometric radius check on all .schem-pin-hit circles so stacked identical-coordinate pins are never missed
  const svgPt = svgPointFromEvent(svg, { clientX, clientY });
  svg.querySelectorAll('.schem-pin-hit').forEach((pinEl) => {
    const cx = parseFloat(pinEl.getAttribute('cx') || '0');
    const cy = parseFloat(pinEl.getAttribute('cy') || '0');
    if (Math.hypot(svgPt.x - cx, svgPt.y - cy) <= 7.5) {
      addPin(pinEl.getAttribute('data-comp'), pinEl.getAttribute('data-pin'));
    }
  });

  // Deduplicate Port and Supply components vs their single "p" pin (keep { type: 'comp', id })
  const dedupPins = [];
  for (const p of pins) {
    if (isPortComp(p.comp) || isSupplyComp(p.comp)) {
      if (!compIds.has(p.comp)) {
        compIds.add(p.comp);
        comps.push({ type: 'comp', id: p.comp });
      }
    } else {
      dedupPins.push(p);
    }
  }

  // Exclude any component that already owns a hit pin (clicking a pin on R1 should select the pin, not R1 + R1.p)
  const pinOwnerComps = new Set(dedupPins.map((p) => p.comp));
  const filteredComps = comps.filter((c) => !pinOwnerComps.has(c.id));

  // Exclude nets directly connected to any hit pin or hit component so normal pin/component clicks don't false-overlap
  let filteredNets = nets;
  if (dedupPins.length + filteredComps.length > 0 && state.schematic?.nets) {
    const connectedNetIds = new Set();
    for (const n of state.schematic.nets) {
      const touchesHitPin = dedupPins.some((p) =>
        n.pins.some((pr) => pr.comp === p.comp && pr.pin === p.pin)
      );
      const touchesHitComp = filteredComps.some((c) =>
        n.pins.some((pr) => pr.comp === c.id)
      );
      if (touchesHitPin || touchesHitComp) connectedNetIds.add(n.id);
    }
    filteredNets = nets.filter((n) => !connectedNetIds.has(n.id));
  }

  return [...dedupPins, ...filteredComps, ...filteredNets];
}

export function startWireFromPin(svg, comp, pin, autoEntered = false) {
  const pinEl = svg?.querySelector(`.schem-pin-hit[data-comp="${CSS.escape(comp)}"][data-pin="${CSS.escape(pin)}"]`);
  if (!pinEl) return;
  const x = parseFloat(pinEl.getAttribute('cx') || '0');
  const y = parseFloat(pinEl.getAttribute('cy') || '0');
  state.wireMode = true;
  state.wireAutoEntered = !!autoEntered;
  state.ignoreNextPinClick = !!autoEntered;
  if (autoEntered) setTimeout(() => { state.ignoreNextPinClick = false; }, 0);
  state.placingSpec = null;
  state.wireStart = { comp, pin, x, y };
  svg.querySelectorAll('.wire-start-pin').forEach((el) => el.classList.remove('wire-start-pin'));
  pinEl.classList.add('wire-start-pin');
  updateModeUi();
}

export function handleCanvasClick(svg, ev) {
  const hits = collectObjectsAtPoint(svg, ev.clientX, ev.clientY);
  if (hits.length === 0) {
    clearSelection();
  } else if (hits.length === 1) {
    const h = hits[0];
    if (h.type === 'comp') {
      const wasSelected = state.selectedComp === h.id;
      selectComponent(h.id);
      if (!wasSelected && (isPortComp(h.id) || isSupplyComp(h.id))) {
        startWireFromPin(svg, h.id, 'p', true);
      }
    } else if (h.type === 'pin') {
      const wasSelected = state.selectedPin && state.selectedPin.comp === h.comp && state.selectedPin.pin === h.pin;
      selectPin(h.comp, h.pin);
      if (!wasSelected) {
        startWireFromPin(svg, h.comp, h.pin, true);
      }
    } else if (h.type === 'net') {
      selectNet(h.id);
    }
  } else {
    selectMultiple(hits);
  }
}

export function wireSvgInteractions(svg) {
  const ox = parseFloat(svg.getAttribute('data-origin-x') || '0');
  const oy = parseFloat(svg.getAttribute('data-origin-y') || '0');
  const cellPx = parseFloat(svg.getAttribute('data-cell-px') || '30');

  const startCompDrag = (compId, ev) => {
    if (state.previewMode || state.placingSpec || state.wireMode) return;
    ev.stopPropagation();
    const compEl = svg.querySelector(`.schem-comp[data-comp="${CSS.escape(compId)}"]`);
    const comp = state.schematic.components.find((c) => c.id === compId);
    if (!compEl || !comp) return;

    const startSvg = svgPointFromEvent(svg, ev);
    const startGx = comp.gx;
    const startGy = comp.gy;
    const [fw, fh] = compFootprint(comp);
    const fx = fw / 2;
    const fy = fh / 2;
    const rotDeg = (comp.rot % 4) * 90;
    const flipX = comp.flip ? -1 : 1;
    let moved = false;
    let ghost = null;
    let legalGx = startGx;
    let legalGy = startGy;

    const onMove = (me) => {
      const p = svgPointFromEvent(svg, me);
      const dxPx = p.x - startSvg.x;
      const dyPx = p.y - startSvg.y;
      if (!moved && Math.hypot(dxPx, dyPx) > 4) {
        moved = true;
        // Leave original component & circuit intact; attach translucent blue ghost to mouse
        ghost = compEl.cloneNode(true);
        ghost.removeAttribute('id');
        ghost.classList.remove('selected-comp');
        ghost.setAttribute('opacity', '0.52');
        ghost.setAttribute('pointer-events', 'none');
        const ring = ghost.querySelector('.schem-comp-sel-ring');
        if (ring) {
          ring.setAttribute('opacity', '1');
          ring.style.opacity = '1';
          ring.setAttribute('fill', 'rgba(37,99,235,0.12)');
        }
        svg.appendChild(ghost);
      }
      if (!moved || !ghost) return;
      const rawGx = startGx + Math.round(dxPx / cellPx);
      const rawGy = startGy + Math.round(dyPx / cellPx);
      [legalGx, legalGy] = findNearestLegalGrid(comp, rawGx, rawGy);
      const cx = ox + (legalGx + fx) * cellPx;
      const cy = oy + (legalGy + fy) * cellPx;
      ghost.setAttribute('transform', `translate(${cx.toFixed(2)},${cy.toFixed(2)}) rotate(${rotDeg}) scale(${flipX},1)`);
    };

    const onUp = async (ue) => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      state.activeDragCancel = null;
      if (ghost) ghost.remove();
      if (!moved) {
        handleCanvasClick(svg, ue);
        return;
      }
      if (legalGx !== startGx || legalGy !== startGy) {
        await mutate({ op: 'move_comp', id: compId, gx: legalGx, gy: legalGy });
      }
    };
    state.activeDragCancel = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      state.activeDragCancel = null;
      if (ghost) ghost.remove();
    };

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  // 1. Single-click (overlap-aware) / ghost-drag components snapping strictly to legal unoccupied grid cells
  svg.querySelectorAll('.schem-comp').forEach((compEl) => {
    compEl.addEventListener('click', (ev) => {
      ev.stopPropagation();
    });
    // Double-click a module to show / hide its contents.
    if (compEl.getAttribute('data-kind') === 'Module') {
      compEl.addEventListener('dblclick', (ev) => {
        ev.stopPropagation();
        const id = compEl.getAttribute('data-comp');
        const expanded = compEl.getAttribute('data-expanded') === 'true';
        mutate({ op: expanded ? 'collapse_module' : 'expand_module', id });
      });
    }
    compEl.addEventListener('pointerdown', (ev) => {
      // Clicking the hover padlock toggles the component's auto-place lock instead of dragging.
      const lockEl = ev.target.closest?.('.schem-lock');
      if (lockEl) {
        ev.stopPropagation();
        ev.preventDefault();
        mutate({ op: 'set_locked', id: lockEl.getAttribute('data-comp'), locked: lockEl.getAttribute('data-locked') !== 'true' });
        return;
      }
      startCompDrag(compEl.getAttribute('data-comp'), ev);
    });
  });

  // 1b. Pin hit targets (ports & supplies share ghost-drag with their component; Wire Mode connects pins)
  svg.querySelectorAll('.schem-pin-hit').forEach((pinEl) => {
    pinEl.addEventListener('click', (ev) => {
      ev.stopPropagation();
      if (state.ignoreNextPinClick) {
        state.ignoreNextPinClick = false;
        return;
      }
      if (state.wireMode) {
        handleWirePinClick(svg, pinEl);
      }
    });
    if (pinEl.getAttribute('data-port') === '1' || pinEl.getAttribute('data-supply') === '1') {
      pinEl.addEventListener('pointerdown', (ev) => {
        if (state.wireMode || state.placingSpec) return;
        startCompDrag(pinEl.getAttribute('data-comp'), ev);
      });
    } else {
      pinEl.addEventListener('pointerdown', (ev) => {
        if (state.wireMode || state.placingSpec) return;
        ev.stopPropagation();
        const onUp = (ue) => {
          window.removeEventListener('pointerup', onUp);
          handleCanvasClick(svg, ue);
        };
        window.addEventListener('pointerup', onUp);
      });
    }
  });

  // 2. Drag or double-click existing Google-Maps-style wire waypoints
  svg.querySelectorAll('.schem-waypoint').forEach((wpEl) => {
    wpEl.addEventListener('click', (ev) => ev.stopPropagation());
    wpEl.addEventListener('dblclick', (ev) => {
      ev.stopPropagation();
      const netId = wpEl.getAttribute('data-net');
      const idx = parseInt(wpEl.getAttribute('data-wp-idx') || '0', 10);
      mutate({ op: 'remove_net_waypoint', net_id: netId, index: idx });
      showToast('Removed wire waypoint');
    });
    wpEl.addEventListener('pointerdown', (ev) => {
      ev.stopPropagation();
      const netId = wpEl.getAttribute('data-net');
      const idx = parseInt(wpEl.getAttribute('data-wp-idx') || '0', 10);
      selectNet(netId);
      const startSvg = svgPointFromEvent(svg, ev);
      let moved = false;
      let gx = Math.round((parseFloat(wpEl.getAttribute('cx') || '0') - ox) / cellPx);
      let gy = Math.round((parseFloat(wpEl.getAttribute('cy') || '0') - oy) / cellPx);

      const onMove = (me) => {
        const p = svgPointFromEvent(svg, me);
        if (Math.hypot(p.x - startSvg.x, p.y - startSvg.y) > 3) moved = true;
        if (!moved) return;
        gx = Math.round((p.x - ox) / cellPx);
        gy = Math.round((p.y - oy) / cellPx);
        wpEl.setAttribute('cx', (ox + gx * cellPx).toFixed(2));
        wpEl.setAttribute('cy', (oy + gy * cellPx).toFixed(2));
      };
      const onUp = async () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        if (!moved) return;
        await mutate({ op: 'move_net_waypoint', net_id: netId, index: idx, gx, gy });
      };
      state.activeDragCancel = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        wpEl.setAttribute('cx', startSvg.x.toFixed(2));
        wpEl.setAttribute('cy', startSvg.y.toFixed(2));
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    });
  });

  // 3. Click nets to select (or wire pin->net in Wire Mode), or drag any wire to pin a routing waypoint!
  svg.querySelectorAll('.schem-net').forEach((netEl) => {
    netEl.addEventListener('click', async (ev) => {
      ev.stopPropagation();
      if (state.wireMode && state.wireStart) {
        const netId = netEl.getAttribute('data-net');
        const from = { comp: state.wireStart.comp, pin: state.wireStart.pin };
        const auto = state.wireAutoEntered;
        state.wireStart = null;
        if (auto) setWireMode(false);
        else updateModeUi();
        await mutate({ op: 'connect_pin_to_net', pin: from, net_id: netId });
        showToast(`Connected ${from.comp}.${from.pin} to net`);
      }
    });
    netEl.addEventListener('pointerdown', (ev) => {
      if (state.wireMode || state.placingSpec) return;
      if (ev.target.classList.contains('schem-waypoint')) return;
      ev.stopPropagation();
      const netId = netEl.getAttribute('data-net');
      const startSvg = svgPointFromEvent(svg, ev);
      let moved = false;
      let ghostDot = null;
      let gx = Math.round((startSvg.x - ox) / cellPx);
      let gy = Math.round((startSvg.y - oy) / cellPx);

      const onMove = (me) => {
        const p = svgPointFromEvent(svg, me);
        if (!moved && Math.hypot(p.x - startSvg.x, p.y - startSvg.y) > 6) {
          moved = true;
          ghostDot = document.createElementNS(SVG_NS, 'circle');
          ghostDot.setAttribute('r', '5.5');
          ghostDot.setAttribute('fill', '#dbeafe');
          ghostDot.setAttribute('stroke', '#2563eb');
          ghostDot.setAttribute('stroke-width', '2');
          ghostDot.setAttribute('pointer-events', 'none');
          svg.appendChild(ghostDot);
        }
        if (!moved || !ghostDot) return;
        gx = Math.round((p.x - ox) / cellPx);
        gy = Math.round((p.y - oy) / cellPx);
        ghostDot.setAttribute('cx', (ox + gx * cellPx).toFixed(2));
        ghostDot.setAttribute('cy', (oy + gy * cellPx).toFixed(2));
      };
      const onUp = async (ue) => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        if (ghostDot) ghostDot.remove();
        if (!moved) {
          handleCanvasClick(svg, ue);
          return;
        }
        await mutate({ op: 'add_net_waypoint', net_id: netId, gx, gy });
        showToast(`Pinned waypoint (${gx}, ${gy}) on net`);
      };
      state.activeDragCancel = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        state.activeDragCancel = null;
        if (ghostDot) ghostDot.remove();
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    });
  });
}

export function appendHoppedAxisSegment(d, p0, p1, fixedCoord, isHoriz, startNetId, hopR) {
  if (Math.abs(p1 - p0) <= 0.5) return d;
  const pt = (v) => (isHoriz ? `${v.toFixed(2)},${fixedCoord.toFixed(2)}` : `${fixedCoord.toFixed(2)},${v.toFixed(2)}`);
  const hops = [];
  const lo = Math.min(p0, p1);
  const hi = Math.max(p0, p1);
  for (const rnet of (state.routed?.nets || [])) {
    if (rnet.net_id === startNetId) continue;
    for (const seg of (rnet.segments_px || [])) {
      const isPerp = isHoriz ? Math.abs(seg.x1 - seg.x2) < 0.5 : Math.abs(seg.y1 - seg.y2) < 0.5;
      if (!isPerp) continue;
      const cross = isHoriz ? seg.x1 : seg.y1;
      const spanLo = isHoriz ? Math.min(seg.y1, seg.y2) : Math.min(seg.x1, seg.x2);
      const spanHi = isHoriz ? Math.max(seg.y1, seg.y2) : Math.max(seg.x1, seg.x2);
      if (spanLo < fixedCoord - 1.0 && spanHi > fixedCoord + 1.0 && cross > lo + hopR + 1.0 && cross < hi - hopR - 1.0) {
        hops.push(cross);
      }
    }
  }
  if (hops.length === 0) return `${d} L ${pt(p1)}`;
  const forward = p1 >= p0;
  hops.sort((a, b) => (forward ? a - b : b - a));
  let cur = p0;
  for (const xc of hops) {
    const pb = forward ? Math.max(cur, xc - hopR) : Math.min(cur, xc + hopR);
    const pa = forward ? Math.min(p1, xc + hopR) : Math.max(p1, xc - hopR);
    if (forward ? pa <= pb + 0.5 : pb <= pa + 0.5) continue;
    const r = Math.abs(pa - pb) * 0.5;
    d += ` L ${pt(pb)} A ${r.toFixed(2)},${r.toFixed(2)} 0 0 ${forward ? 1 : 0} ${pt(pa)}`;
    cur = pa;
  }
  if (forward ? cur < p1 - 0.1 : cur > p1 + 0.1) d += ` L ${pt(p1)}`;
  return d;
}

export function buildPreviewWirePathD(svg, sx, sy, rawX, rawY, startComp, startPin) {
  const { ox, oy, cellPx } = state.svgMeta;
  let tx = ox + Math.round((rawX - ox) / cellPx) * cellPx;
  let ty = oy + Math.round((rawY - oy) / cellPx) * cellPx;
  let bestDist = 11.0;
  svg.querySelectorAll('.schem-pin-hit').forEach((pinEl) => {
    const c = pinEl.getAttribute('data-comp');
    const p = pinEl.getAttribute('data-pin');
    if (c === startComp && p === startPin) return;
    const px = parseFloat(pinEl.getAttribute('cx') || '0');
    const py = parseFloat(pinEl.getAttribute('cy') || '0');
    const d = Math.hypot(rawX - px, rawY - py);
    if (d < bestDist) {
      bestDist = d;
      tx = px;
      ty = py;
    }
  });

  const useHop = state.schematic?.options?.crossing_style === 'hop';
  const hopR = state.schematic?.options?.hop_radius_px || 5.5;
  let d = `M ${sx.toFixed(2)},${sy.toFixed(2)}`;
  if (!useHop) {
    if (Math.abs(tx - sx) > 0.5) d += ` L ${tx.toFixed(2)},${sy.toFixed(2)}`;
    if (Math.abs(ty - sy) > 0.5) d += ` L ${tx.toFixed(2)},${ty.toFixed(2)}`;
    return d;
  }
  const startNetId = state.schematic?.nets?.find((n) =>
    n.pins.some((pr) => pr.comp === startComp && pr.pin === startPin)
  )?.id ?? null;
  d = appendHoppedAxisSegment(d, sx, tx, sy, true, startNetId, hopR);
  d = appendHoppedAxisSegment(d, sy, ty, tx, false, startNetId, hopR);
  return d;
}

export function clearViewportPreviews() {
  const svg = $('svgHost')?.querySelector('svg');
  if (!svg) return;
  svg.querySelector('#placeGhost')?.remove();
  svg.querySelector('#wirePreviewPath')?.remove();
}

export function setupInfiniteViewport() {
  const vp = $('stageViewport');
  if (!vp) return;
  let suppressNextClick = false;

  vp.addEventListener('pointerdown', (ev) => {
    if (ev.target.closest('.zoom-controls, .signal-panel')) return;
    const isPanTrigger = ev.button === 1
      || (ev.button === 0 && state.spaceDown)
      || (ev.button === 0 && state.previewMode && !state.noteMode)
      || (ev.button === 0 && !state.placingSpec && !ev.target.closest('.schem-comp, .schem-pin-hit, .schem-net, .schem-waypoint, .html-label-item'));
    if (!isPanTrigger) return;
    ev.preventDefault();
    const startX = ev.clientX;
    const startY = ev.clientY;
    const startPanX = state.cam.panX;
    const startPanY = state.cam.panY;
    let moved = false;

    const onMove = (me) => {
      const dx = me.clientX - startX;
      const dy = me.clientY - startY;
      if (!moved && Math.hypot(dx, dy) > 4) {
        moved = true;
        vp.classList.add('panning');
      }
      if (!moved) return;
      state.cam.panX = startPanX + dx;
      state.cam.panY = startPanY + dy;
      applyCamera();
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      state.activeDragCancel = null;
      vp.classList.remove('panning');
      if (moved) suppressNextClick = true;
    };
    state.activeDragCancel = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      state.activeDragCancel = null;
      vp.classList.remove('panning');
      state.cam.panX = startPanX;
      state.cam.panY = startPanY;
      applyCamera();
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  });

  vp.addEventListener('wheel', (ev) => {
    ev.preventDefault();
    const rect = vp.getBoundingClientRect();
    if (ev.ctrlKey || ev.metaKey) {
      const factor = Math.exp(-ev.deltaY * 0.008);
      zoomAtViewportPoint(ev.clientX - rect.left, ev.clientY - rect.top, factor);
    } else {
      state.cam.panX -= ev.deltaX;
      state.cam.panY -= ev.deltaY;
      applyCamera();
    }
  }, { passive: false });

  vp.addEventListener('pointermove', (ev) => {
    const svg = $('svgHost')?.querySelector('svg');
    if (!svg) return;
    const p = screenToSvg(ev.clientX, ev.clientY);
    const { ox, oy, cellPx } = state.svgMeta;
    if (state.placingSpec) {
      svg.querySelector('#wirePreviewPath')?.remove();
      const [w, h] = compFootprint(state.placingSpec.kind);
      const rawGx = Math.round((p.x - ox) / cellPx - w / 2);
      const rawGy = Math.round((p.y - oy) / cellPx - h / 2);
      const dummy = { id: '__new__', kind: state.placingSpec.kind, gx: rawGx, gy: rawGy, rot: 0, block_pins: [] };
      const [gx, gy] = findNearestLegalGrid(dummy, rawGx, rawGy);
      // The component itself, faint, where it would land (drawn by schem's renderer).
      const sym = symbolSvg(symbolSpec(state.placingSpec), cellPx);
      if (sym) {
        const key = `${state.placingSpec.kind}:${state.placingSpec.port_side || ''}:${cellPx}`;
        let ghost = svg.querySelector('#placeGhost');
        if (!ghost || ghost.dataset.key !== key) {
          ghost?.remove();
          ghost = document.createElementNS(SVG_NS, 'g');
          ghost.setAttribute('id', 'placeGhost');
          ghost.dataset.key = key;
          ghost.setAttribute('opacity', '0.4');
          ghost.setAttribute('pointer-events', 'none');
          ghost.innerHTML = sym.svg;
          svg.appendChild(ghost);
        }
        ghost.setAttribute('transform', `translate(${(ox + gx * cellPx).toFixed(1)},${(oy + gy * cellPx).toFixed(1)})`);
        return;
      }
      let placeGhost = svg.querySelector('#placeGhost');
      if (!placeGhost) {
        placeGhost = document.createElementNS(SVG_NS, w > 0 ? 'rect' : 'circle');
        placeGhost.setAttribute('id', 'placeGhost');
        placeGhost.setAttribute('fill', 'rgba(37, 99, 235, 0.16)');
        placeGhost.setAttribute('stroke', '#2563eb');
        placeGhost.setAttribute('stroke-width', '1.6');
        placeGhost.setAttribute('stroke-dasharray', '4 3');
        placeGhost.setAttribute('pointer-events', 'none');
        svg.appendChild(placeGhost);
      }
      if (w > 0) {
        placeGhost.setAttribute('x', (ox + gx * cellPx + 4).toFixed(1));
        placeGhost.setAttribute('y', (oy + gy * cellPx + 4).toFixed(1));
        placeGhost.setAttribute('width', (w * cellPx - 8).toFixed(1));
        placeGhost.setAttribute('height', (h * cellPx - 8).toFixed(1));
        placeGhost.setAttribute('rx', '4');
      } else {
        placeGhost.setAttribute('cx', (ox + gx * cellPx).toFixed(1));
        placeGhost.setAttribute('cy', (oy + gy * cellPx).toFixed(1));
        placeGhost.setAttribute('r', '9');
      }
    } else if (state.wireMode && state.wireStart) {
      svg.querySelector('#placeGhost')?.remove();
      let wireLine = svg.querySelector('#wirePreviewPath');
      if (!wireLine) {
        wireLine = document.createElementNS(SVG_NS, 'path');
        wireLine.setAttribute('id', 'wirePreviewPath');
        wireLine.setAttribute('fill', 'none');
        wireLine.setAttribute('stroke', '#059669');
        wireLine.setAttribute('stroke-width', '2');
        wireLine.setAttribute('stroke-dasharray', '5 4');
        wireLine.setAttribute('pointer-events', 'none');
        svg.appendChild(wireLine);
      }
      wireLine.setAttribute(
        'd',
        buildPreviewWirePathD(svg, state.wireStart.x, state.wireStart.y, p.x, p.y, state.wireStart.comp, state.wireStart.pin)
      );
    } else {
      clearViewportPreviews();
    }
  });

  vp.addEventListener('pointerleave', clearViewportPreviews);

  vp.addEventListener('click', async (ev) => {
    if (suppressNextClick) {
      suppressNextClick = false;
      return;
    }
    if (ev.target.closest('.zoom-controls, .signal-panel')) return;
    if (state.previewMode) return;
    const svg = $('svgHost')?.querySelector('svg');
    if (!svg) return;

    if (state.placingSpec) {
      ev.stopPropagation();
      const p = screenToSvg(ev.clientX, ev.clientY);
      const { ox, oy, cellPx } = state.svgMeta;
      const [w, h] = compFootprint(state.placingSpec.kind);
      const rawGx = Math.round((p.x - ox) / cellPx - w / 2);
      const rawGy = Math.round((p.y - oy) / cellPx - h / 2);
      const dummy = { id: '__new__', kind: state.placingSpec.kind, gx: rawGx, gy: rawGy, rot: 0, block_pins: [] };
      const [gx, gy] = findNearestLegalGrid(dummy, rawGx, rawGy);
      const spec = state.placingSpec;
      if (!ev.shiftKey) setPlacingSpec(null);
      await mutate({
        op: 'add_comp',
        kind: spec.kind,
        gx,
        gy,
        port_side: spec.port_side || 'free',
      });
      showToast(`Added ${spec.label || spec.kind}`);
      return;
    }

    if (state.wireMode) {
      setWireMode(false);
      clearSelection();
      return;
    }

    if (ev.target.closest('.schem-comp, .schem-pin-hit, .schem-net, .schem-waypoint, .html-label-item')) return;
    clearSelection();
  });
}

export async function handleWirePinClick(svg, pinEl) {
  const comp = pinEl.getAttribute('data-comp');
  const pin = pinEl.getAttribute('data-pin');
  const x = parseFloat(pinEl.getAttribute('cx') || '0');
  const y = parseFloat(pinEl.getAttribute('cy') || '0');
  if (!state.wireStart) {
    state.wireStart = { comp, pin, x, y };
    svg.querySelectorAll('.wire-start-pin').forEach((el) => el.classList.remove('wire-start-pin'));
    pinEl.classList.add('wire-start-pin');
    updateModeUi();
    return;
  }
  if (state.wireStart.comp === comp && state.wireStart.pin === pin) {
    if (state.wireAutoEntered) {
      setWireMode(false);
    } else {
      state.wireStart = null;
      pinEl.classList.remove('wire-start-pin');
      clearViewportPreviews();
      updateModeUi();
    }
    return;
  }
  const from = { comp: state.wireStart.comp, pin: state.wireStart.pin };
  const to = { comp, pin };
  const auto = state.wireAutoEntered;
  state.wireStart = null;
  if (auto) setWireMode(false);
  else {
    clearViewportPreviews();
    updateModeUi();
  }
  await mutate({ op: 'connect_pins', from, to });
  showToast(`Wired ${from.comp}.${from.pin} ↔ ${to.comp}.${to.pin}`);
}

export function setWireMode(on, autoEntered = false) {
  state.wireMode = !!on;
  state.wireAutoEntered = !!on && !!autoEntered;
  state.wireStart = null;
  if (state.wireMode) state.placingSpec = null;
  clearViewportPreviews();
  updateModeUi();
}

export function setPlacingSpec(spec) {
  state.placingSpec = spec || null;
  if (state.placingSpec) {
    state.wireMode = false;
    state.wireAutoEntered = false;
    state.wireStart = null;
  }
  $('addPalette').classList.add('hidden');
  clearViewportPreviews();
  updateModeUi();
}

export function updateModeUi() {
  const vp = $('stageViewport');
  if (vp) {
    vp.classList.toggle('placing-mode', !!state.placingSpec);
    vp.classList.toggle('wire-mode', !!state.wireMode);
  }
  $('btnWireMode').classList.toggle('active', !!state.wireMode);
  $('btnAddMenu').classList.toggle('active', !!state.placingSpec);
  const svg = $('svgHost')?.querySelector('svg');
  if (svg && !state.wireStart) {
    svg.querySelectorAll('.wire-start-pin').forEach((el) => el.classList.remove('wire-start-pin'));
  }
  const pill = $('modePill');
  if (pill) {
    if (state.placingSpec) {
      pill.textContent = `Placing ${state.placingSpec.label || state.placingSpec.kind} · Click to place (Shift+click for multiple · Esc to cancel)`;
      pill.classList.remove('hidden');
    } else if (state.wireMode && state.wireStart) {
      pill.textContent = `Wiring from ${state.wireStart.comp}.${state.wireStart.pin} · Click target pin or wire (Esc to cancel)`;
      pill.classList.remove('hidden');
    } else if (state.wireMode) {
      pill.textContent = 'Wire mode · Click source pin, then destination pin or wire (Esc to exit)';
      pill.classList.remove('hidden');
    } else {
      pill.classList.add('hidden');
    }
  }
}

