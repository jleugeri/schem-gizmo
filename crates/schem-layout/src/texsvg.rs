//! Minimal TeX → SVG `<tspan>` conversion for standalone SVG/PNG labels (no KaTeX available):
//! sub/superscripts become shifted, smaller tspans; `\mathrm`/`\text` upright; `\bar`/`\overline`
//! an overline; Greek letters and a few symbols map to Unicode.

#[derive(Clone, Copy, PartialEq)]
struct Style {
    level: i8,
    upright: bool,
    over: bool,
}

struct Run {
    text: String,
    st: Style,
}

fn greek(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "eta" => "η",
        "theta" => "θ",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "cdot" => "·",
        "times" => "×",
        "pm" => "±",
        "to" | "rightarrow" => "→",
        "leftarrow" => "←",
        "infty" => "∞",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "partial" => "∂",
        "ell" => "ℓ",
        "prime" => "′",
        "dots" | "ldots" => "…",
        "circ" => "∘",
        "deg" => "°",
        "," | ";" | " " | "quad" | ":" => " ",
        "!" => "",
        "{" => "{",
        "}" => "}",
        "_" => "_",
        "%" => "%",
        "&" => "&",
        "#" => "#",
        "$" => "$",
        _ => return None,
    })
}

struct Parser<'a> {
    chars: Vec<char>,
    i: usize,
    runs: &'a mut Vec<Run>,
}

impl Parser<'_> {
    fn push(&mut self, s: &str, st: Style) {
        if s.is_empty() {
            return;
        }
        if let Some(last) = self.runs.last_mut()
            && last.st == st
        {
            last.text.push_str(s);
            return;
        }
        self.runs.push(Run {
            text: s.to_string(),
            st,
        });
    }

    fn command(&mut self) -> String {
        // at char after '\'
        let mut name = String::new();
        if let Some(&c) = self.chars.get(self.i) {
            if c.is_ascii_alphabetic() {
                while let Some(&c) = self.chars.get(self.i) {
                    if !c.is_ascii_alphabetic() {
                        break;
                    }
                    name.push(c);
                    self.i += 1;
                }
            } else {
                name.push(c);
                self.i += 1;
            }
        }
        name
    }

    /// Parse one argument: `{...}`, `\cmd`, or a single char.
    fn arg(&mut self, st: Style) {
        while self.chars.get(self.i) == Some(&' ') {
            self.i += 1;
        }
        match self.chars.get(self.i).copied() {
            Some('{') => {
                self.i += 1;
                self.seq(st, true);
            }
            Some('\\') => {
                self.i += 1;
                let cmd = self.command();
                self.apply(&cmd, st);
            }
            Some(c) => {
                self.i += 1;
                self.push(&c.to_string(), st);
            }
            None => {}
        }
    }

    fn apply(&mut self, cmd: &str, st: Style) {
        match cmd {
            "mathrm" | "text" | "textrm" | "operatorname" | "rm" => self.arg(Style {
                upright: true,
                ..st
            }),
            "mathit" | "textit" | "mathbf" | "boldsymbol" | "mathsf" | "mathtt" => self.arg(st),
            "bar" | "overline" => self.arg(Style { over: true, ..st }),
            "hat" | "tilde" | "vec" | "dot" => self.arg(st),
            "left" | "right" | "big" | "Big" => {}
            c => {
                let s = greek(c)
                    .map(str::to_string)
                    .unwrap_or_else(|| c.to_string());
                self.push(&s, st);
            }
        }
    }

    fn seq(&mut self, st: Style, in_group: bool) {
        while let Some(c) = self.chars.get(self.i).copied() {
            self.i += 1;
            match c {
                '}' if in_group => return,
                '{' => self.seq(st, true),
                '}' | '$' => {}
                '_' | '^' => {
                    let d = if c == '_' { -1 } else { 1 };
                    let level = (st.level + d).clamp(-2, 2);
                    self.arg(Style { level, ..st });
                }
                '\\' => {
                    let cmd = self.command();
                    self.apply(&cmd, st);
                }
                '~' => self.push(" ", st),
                c => self.push(&c.to_string(), st),
            }
        }
    }
}

fn parse(tex: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut p = Parser {
        chars: tex.chars().collect(),
        i: 0,
        runs: &mut runs,
    };
    p.seq(
        Style {
            level: 0,
            upright: false,
            over: false,
        },
        false,
    );
    runs
}

/// Plain-text rendering (for sizing and lint messages).
pub fn tex_to_plain(tex: &str) -> String {
    parse(tex).into_iter().map(|r| r.text).collect()
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// SVG `<tspan>` markup for `tex` at `font_size`, and the residual baseline shift (px, positive =
/// down) that the next sibling tspan must undo with `dy`.
pub fn tex_to_svg_tspans(tex: &str, font_size: f32) -> (String, f32) {
    let mut out = String::new();
    let mut cur = 0.0f32; // current baseline offset from the label baseline
    for r in parse(tex) {
        let target = match r.st.level {
            0 => 0.0,
            -1 => 0.32 * font_size,
            -2 => 0.52 * font_size,
            1 => -0.38 * font_size,
            _ => -0.62 * font_size,
        };
        let size = font_size * 0.72f32.powi(r.st.level.unsigned_abs() as i32);
        let mut attrs = String::new();
        let dy = target - cur;
        if dy.abs() > 0.01 {
            attrs.push_str(&format!(" dy=\"{dy:.2}\""));
        }
        if r.st.level != 0 {
            attrs.push_str(&format!(" font-size=\"{size:.1}\""));
        }
        if r.st.upright {
            attrs.push_str(" font-style=\"normal\"");
        }
        if r.st.over {
            attrs.push_str(" text-decoration=\"overline\"");
        }
        // Non-breaking spaces: SVG renderers collapse plain spaces at tspan boundaries.
        let text = esc(&r.text).replace(' ', "\u{a0}");
        out.push_str(&format!("<tspan{attrs}>{text}</tspan>"));
        cur = target;
    }
    (out, cur)
}

/// HTML rendering for overlay viewers without KaTeX (`<sub>`/`<sup>`, upright spans, overlines).
pub fn tex_to_html(tex: &str) -> String {
    let mut out = String::new();
    for r in parse(tex) {
        let mut text = esc(&r.text);
        let mut style = String::new();
        if r.st.upright {
            style.push_str("font-style:normal;");
        }
        if r.st.over {
            style.push_str("text-decoration:overline;");
        }
        if !style.is_empty() {
            text = format!("<span style=\"{style}\">{text}</span>");
        }
        for _ in 0..r.st.level.unsigned_abs() {
            text = if r.st.level < 0 {
                format!("<sub>{text}</sub>")
            } else {
                format!("<sup>{text}</sup>")
            };
        }
        out.push_str(&text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_forms() {
        assert_eq!(tex_to_plain("V_{DD}"), "VDD");
        assert_eq!(tex_to_plain(r"V_{\mathrm{in}}"), "Vin");
        assert_eq!(tex_to_plain(r"\overline{\mathrm{REQ}}"), "REQ");
        assert_eq!(tex_to_plain(r"\tau_m"), "τm");
    }

    #[test]
    fn html_overline_and_sub() {
        assert_eq!(
            tex_to_html(r"\overline{\mathrm{spk}}_i"),
            r#"<span style="font-style:normal;text-decoration:overline;">spk</span><sub>i</sub>"#
        );
    }

    #[test]
    fn subscript_markup_resets() {
        let (m, res) = tex_to_svg_tspans("V_{DD}", 13.0);
        assert!(
            m.contains(r#"<tspan>V</tspan><tspan dy="4.16" font-size="9.4">DD</tspan>"#),
            "{m}"
        );
        assert!((res - 4.16).abs() < 0.01);
        let (m, res) = tex_to_svg_tspans(r"\bar{x}_i y", 13.0);
        assert!(m.contains("overline"));
        assert!(m.ends_with("<tspan dy=\"-4.16\">\u{a0}y</tspan>"), "{m}");
        assert_eq!(res, 0.0);
    }
}
