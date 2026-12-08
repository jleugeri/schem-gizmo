use std::collections::BTreeMap;

use crate::ir::Schematic;
use crate::router::route_schematic;
use crate::svg_emit::{generate_keyframes_json, render_svg_with_mode};

const KEYFRAME_RUNTIME_JS: &str = include_str!("../../../../web/keyframe-runtime.js");

/// Render a self-contained, CSP-safe interactive HTML widget (zero external CDNs, theme-aware,
/// pure-JS `keyframes.json` evaluator + signed current dash animation + Safari-safe HTML labels)
/// suitable for Antigravity `<agent-embed>`, Claude Artifacts, and MCP App inline iframes.
pub fn render_inline_widget_html(schem: &Schematic, values: &BTreeMap<String, f32>) -> String {
    let routed = route_schematic(schem);
    let svg = render_svg_with_mode(schem, &routed, false, false);
    let keyframes = generate_keyframes_json(schem, &routed);
    let kf_json = serde_json::to_string(&keyframes).unwrap_or_else(|_| "{}".into());
    let values_json = serde_json::to_string(values).unwrap_or_else(|_| "{}".into());
    let title = schem
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title}</title>
<style>
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 8px 0; background: transparent; color: var(--foreground, #0f172a); font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; font-size: 13px; }}
  .bar {{ display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 0 4px 8px; border-bottom: 1px solid var(--card-border, #e2e8f0); }}
  .bar button {{ padding: 4px 9px; border-radius: 6px; border: 1px solid var(--border, #cbd5e1); background: var(--card, #fff); color: inherit; font: inherit; font-size: 12px; cursor: pointer; }}
  .bar button.active {{ background: var(--primary, #2563eb); border-color: var(--primary, #2563eb); color: var(--primary-foreground, #fff); }}
  .stage {{ display: flex; justify-content: center; padding: 10px 4px 4px; overflow-x: auto; }}
  .wrap {{ display: block; width: 100%; background: #ffffff; border-radius: 8px; padding: 8px; border: 1px solid var(--card-border, #e2e8f0); }}
  .svg-box {{ position: relative; width: 100%; line-height: 0; }}
  .svg-box > svg {{ display: block; width: 100%; height: auto; }}
  .overlay {{ position: absolute; inset: 0; pointer-events: none; overflow: visible; }}
  .lbl {{ position: absolute; transform: translate(-50%, -50%); display: inline-flex; align-items: center; gap: calc(4px * var(--lbl-scale, 1)); white-space: nowrap; font-size: calc(13px * var(--lbl-scale, 1)); color: #0f172a; line-height: 1.2; font-family: Georgia, "Times New Roman", serif; font-style: italic; }}
  .lbl .val {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-style: normal; font-size: calc(11px * var(--lbl-scale, 1)); color: #334155; }}
</style>
</head>
<body>
  <div class="bar" id="bar"></div>
  <div class="stage"><div class="wrap" id="wrap"><div class="svg-box" id="svgBox">{svg}<div class="overlay" id="overlay"></div></div></div></div>
<script>
{KEYFRAME_RUNTIME_JS}
const KF = {kf_json};
const INITIAL = {values_json};
const svg = document.querySelector('#wrap svg');
const overlay = document.getElementById('overlay');
const mirrors = new Map();

function texHtml(t) {{
  return String(t || '').replace(/\\mathrm\{{([^}}]*)\}}/g, '<span style="font-style:normal">$1</span>')
    .replace(/_\{{\s*([^}}]*)\s*\}}/g, '<sub>$1</sub>').replace(/_([A-Za-z0-9]+)/g, '<sub>$1</sub>')
    .replace(/\^\{{\s*([^}}]*)\s*\}}/g, '<sup>$1</sup>').replace(/\^([A-Za-z0-9+-]+)/g, '<sup>$1</sup>');
}}
(function mountLabels() {{
  const vb = (svg.getAttribute('viewBox') || '0 0 1 1').trim().split(/\s+/).map(Number);
  const vbW = vb[2] || 480;
  const vbH = vb[3] || 360;
  const wrap = document.getElementById('wrap');
  if (wrap) {{
    wrap.style.maxWidth = `${{Math.round(Math.min(vbW, 720 * (vbW / vbH)) + 16)}}px`;
  }}
  svg.querySelectorAll('#labels-layer [data-tex]').forEach((a) => {{
    const lx = parseFloat(a.getAttribute('data-label-x') || '0');
    const ly = parseFloat(a.getAttribute('data-label-y') || '0');
    const d = document.createElement('div');
    d.className = 'lbl';
    d.style.left = `${{((lx - vb[0]) / vb[2]) * 100}}%`;
    d.style.top = `${{((ly - vb[1]) / vb[3]) * 100}}%`;
    const sp = document.createElement('span');
    sp.innerHTML = a.getAttribute('data-html') ?? texHtml(a.getAttribute('data-tex'));
    d.appendChild(sp);
    const r = a.querySelector('[id$="-val"]');
    if (r) {{
      const vs = document.createElement('span');
      vs.className = 'val';
      vs.textContent = r.textContent || '';
      d.appendChild(vs);
      mirrors.set(r.id, vs);
    }}
    overlay.appendChild(d);
  }});
  svg.classList.add('has-html-labels');
  const fitLabels = () => {{
    const w = svg.getBoundingClientRect().width;
    if (w > 0) overlay.style.setProperty('--lbl-scale', String(w / vbW));
  }};
  fitLabels();
  if (window.ResizeObserver) new ResizeObserver(fitLabels).observe(svg);
}})();

const stateVals = {{}};
const animPhase = {{}};
const applyState = () => applyKeyframesToSvg(svg, KF, stateVals, animPhase, mirrors);
const bar = document.getElementById('bar');
{{
  const keys = Object.keys(KF.keys || {{}}).filter((k) => !k.endsWith(':phase'));
  if (!keys.length) bar.style.display = 'none';
  keys.forEach((k) => {{
    const stops = KF.keys[k];
    const lo = stops[0].coord, hi = stops[stops.length - 1].coord;
    const v0 = (k in INITIAL) ? INITIAL[k] : 0;
    const lbl = document.createElement('label');
    lbl.style.cssText = 'display:inline-flex;align-items:center;gap:5px;font-size:12px;font-family:ui-monospace,monospace';
    lbl.innerHTML = `<span>${{k}}</span><input type="range" min="${{lo}}" max="${{hi}}" step="0.02" value="${{v0}}">`;
    const inp = lbl.querySelector('input');
    stateVals[k] = v0;
    inp.addEventListener('input', () => {{ stateVals[k] = parseFloat(inp.value); applyState(); }});
    bar.appendChild(lbl);
  }});
  applyState();
}}
let lastT = performance.now();
function tick(now) {{
  const dt = Math.min(0.05, (now - lastT) / 1000);
  lastT = now;
  if (advanceCurrentPhase(KF, stateVals, animPhase, dt)) applyState();
  requestAnimationFrame(tick);
}}
requestAnimationFrame(tick);
</script>
</body>
</html>"##
    )
}
