//! Static evaluation of `keyframes.json` against a set of key values (e.g. `v(F)=1`,
//! `state(Mset:switch)=0.4`), baking the resulting attributes straight into an SVG string.
//! Mirrors the interactive widget's `applyState()` so a PNG/SVG snapshot shows exactly what the
//! live viewer would show for the same values.

use std::collections::BTreeMap;

use serde_json::Value as JsonValue;

fn lerp_val(a: &JsonValue, b: &JsonValue, t: f64) -> JsonValue {
    match (a, b) {
        (JsonValue::Number(x), JsonValue::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
            serde_json::json!(x + (y - x) * t)
        }
        (JsonValue::Array(xs), JsonValue::Array(ys)) => JsonValue::Array(
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| lerp_val(x, y, t))
                .collect(),
        ),
        (JsonValue::Object(xa), JsonValue::Object(ya)) => {
            let mut out = serde_json::Map::new();
            for (k, xv) in xa {
                let yv = ya.get(k).unwrap_or(xv);
                out.insert(k.clone(), lerp_val(xv, yv, t));
            }
            JsonValue::Object(out)
        }
        _ => b.clone(),
    }
}

/// Evaluate one key's keyframe stops at coordinate `c` (clamped, piecewise-linear).
fn eval_key(stops: &[JsonValue], c: f64) -> serde_json::Map<String, JsonValue> {
    let coord = |s: &JsonValue| s.get("coord").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let values = |s: &JsonValue| {
        s.get("values")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default()
    };
    if stops.is_empty() {
        return serde_json::Map::new();
    }
    if c <= coord(&stops[0]) {
        return values(&stops[0]);
    }
    let last = &stops[stops.len() - 1];
    if c >= coord(last) {
        return values(last);
    }
    for w in stops.windows(2) {
        let (c0, c1) = (coord(&w[0]), coord(&w[1]));
        if c >= c0 && c <= c1 {
            let t = (c - c0) / (c1 - c0).max(1e-6);
            let (v0, v1) = (values(&w[0]), values(&w[1]));
            let mut out = serde_json::Map::new();
            for (k, a) in &v0 {
                let b = v1.get(k).unwrap_or(a);
                out.insert(k.clone(), lerp_val(a, b, t));
            }
            return out;
        }
    }
    values(&stops[0])
}

/// Merge `base` with every key present in `values`, returning `"elemId.attr" -> value`.
pub fn evaluate_keyframes(
    keyframes: &JsonValue,
    values: &BTreeMap<String, f32>,
) -> BTreeMap<String, JsonValue> {
    let mut merged: BTreeMap<String, JsonValue> = BTreeMap::new();
    if let Some(base) = keyframes.get("base").and_then(|b| b.as_object()) {
        for (k, v) in base {
            merged.insert(k.clone(), v.clone());
        }
    }
    if let Some(keys) = keyframes.get("keys").and_then(|k| k.as_object()) {
        for (key, stops) in keys {
            if let (Some(v), Some(stops)) = (values.get(key), stops.as_array()) {
                for (k, val) in eval_key(stops, *v as f64) {
                    merged.insert(k, val);
                }
            }
        }
    }
    merged
}

/// Keys in `values` that the keyframes do not define (likely typos).
pub fn unknown_keys(keyframes: &JsonValue, values: &BTreeMap<String, f32>) -> Vec<String> {
    let known = keyframes.get("keys").and_then(|k| k.as_object());
    values
        .keys()
        .filter(|k| !known.is_some_and(|m| m.contains_key(*k)))
        .cloned()
        .collect()
}

fn format_attr(attr: &str, val: &JsonValue) -> Option<String> {
    match (attr, val) {
        ("text", JsonValue::Number(n)) => Some(format!("{:.2}", n.as_f64().unwrap_or(0.0))),
        ("text", JsonValue::String(s)) => Some(s.clone()),
        ("transform", JsonValue::Object(o)) => {
            let g = |k: &str| o.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
            Some(format!(
                "rotate({:.2},{:.2},{:.2})",
                g("rot"),
                g("px"),
                g("py")
            ))
        }
        ("stroke" | "fill", JsonValue::Array(a)) => {
            let c = |i: usize| a.get(i).and_then(|v| v.as_f64()).unwrap_or(1.0);
            Some(format!(
                "rgba({},{},{},{:.3})",
                (c(0) * 255.0).round() as i32,
                (c(1) * 255.0).round() as i32,
                (c(2) * 255.0).round() as i32,
                c(3)
            ))
        }
        (_, JsonValue::Number(n)) => Some(format!("{}", n.as_f64().unwrap_or(0.0))),
        (_, JsonValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// Locate the start-tag span `[lt, gt]` of the element carrying `id="<id>"`.
fn find_tag(svg: &str, id: &str) -> Option<(usize, usize)> {
    let needle = format!(" id=\"{id}\"");
    let at = svg.find(&needle)?;
    let lt = svg[..at].rfind('<')?;
    let gt = at + svg[at..].find('>')?;
    Some((lt, gt))
}

fn set_attribute(svg: &mut String, id: &str, attr: &str, value: &str) {
    let Some((lt, gt)) = find_tag(svg, id) else {
        return;
    };
    let tag = &svg[lt..gt];
    let needle = format!(" {attr}=\"");
    let escaped = escape_attr(value);
    if let Some(pos) = tag.find(&needle) {
        let v0 = lt + pos + needle.len();
        if let Some(len) = svg[v0..].find('"') {
            svg.replace_range(v0..v0 + len, &escaped);
        }
    } else {
        let insert_at = if svg[..gt].ends_with('/') { gt - 1 } else { gt };
        svg.insert_str(insert_at, &format!(" {attr}=\"{escaped}\""));
    }
}

fn set_text(svg: &mut String, id: &str, value: &str) {
    let Some((_, gt)) = find_tag(svg, id) else {
        return;
    };
    let start = gt + 1;
    if let Some(len) = svg[start..].find('<') {
        let escaped = value.replace('&', "&amp;").replace('<', "&lt;");
        svg.replace_range(start..start + len, &escaped);
    }
}

/// Bake key values into a rendered SVG (base keyframe values are always applied).
pub fn apply_values_to_svg(
    svg: &str,
    keyframes: &JsonValue,
    values: &BTreeMap<String, f32>,
) -> String {
    let mut out = svg.to_string();
    for (attr_key, val) in evaluate_keyframes(keyframes, values) {
        let Some(dot) = attr_key.rfind('.') else {
            continue;
        };
        let (id, attr) = (&attr_key[..dot], &attr_key[dot + 1..]);
        let Some(s) = format_attr(attr, &val) else {
            continue;
        };
        if attr == "text" {
            set_text(&mut out, id, &s);
        } else {
            set_attribute(&mut out, id, attr, &s);
        }
    }
    out
}
