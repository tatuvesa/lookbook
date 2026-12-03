//! Custom corner rounding, for people whose desktop uses sharper (or rounder) corners than
//! libadwaita's.
//!
//! Window corners come from libadwaita's `--window-radius`, so that is simply set. Corners
//! inside the app are spread over a couple of hundred rules in libadwaita's stylesheet, so
//! instead of listing them, the stylesheet the app is actually running with is read and
//! every corner radius in it is rescaled. Rules keep their selectors, so square edges
//! stay square (linked buttons, flat entries) and everything keeps its proportions.

use std::cell::OnceCell;

use gtk::{gdk, gio};

/// libadwaita's own radii, which the settings are measured against.
pub const STOCK_RADIUS: u32 = 9;
pub const STOCK_WINDOW_RADIUS: u32 = 15;
/// Radii at least this big mean "fully round" (pills and circles).
const ROUND: f64 = 99.0;

/// A rule from the stylesheet: its selector and its corner-radius declarations.
type Rule = (String, Vec<(String, String)>);

thread_local! {
    static PROVIDER: OnceCell<gtk::CssProvider> = const { OnceCell::new() };
    static STOCK_RULES: OnceCell<Vec<Rule>> = const { OnceCell::new() };
}

/// Applies the corner settings to the whole app. `None` keeps libadwaita's corners.
pub fn apply(window: Option<u32>, inside: Option<u32>) {
    let css = STOCK_RULES.with(|rules| {
        let rules = rules.get_or_init(|| {
            gio::resources_lookup_data("/org/gnome/Adwaita/styles/gtk.css", gio::ResourceLookupFlags::NONE)
                .map(|bytes| radius_rules(&String::from_utf8_lossy(&bytes)))
                .unwrap_or_default()
        });
        build_css(rules, window, inside)
    });
    PROVIDER.with(|cell| {
        let provider = cell.get_or_init(|| {
            let provider = gtk::CssProvider::new();
            if let Some(display) = gdk::Display::default() {
                // Above the user's own gtk.css, since asking Lookbook for custom corners is
                // the more specific wish.
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
                );
            }
            provider
        });
        provider.load_from_string(&css);
    });
}

fn build_css(rules: &[Rule], window: Option<u32>, inside: Option<u32>) -> String {
    let mut css = String::new();
    if let Some(r) = inside {
        for (selector, decls) in rules {
            let body: Vec<String> = decls
                .iter()
                .map(|(prop, value)| format!("{prop}: {}", scale_value(value, r)))
                .collect();
            css.push_str(&format!("{selector} {{ {}; }}\n", body.join("; ")));
        }
    }
    if let Some(r) = window {
        // libadwaita squares tiled windows; a custom radius applies to those too, since
        // tiling desktops are where people most often want to choose. Maximized and
        // fullscreen windows stay square.
        css.push_str(&format!(
            ":root, window.csd, window.csd.tiled, window.csd.tiled-top, window.csd.tiled-left, \
             window.csd.tiled-right, window.csd.tiled-bottom {{ --window-radius: {r}px; }}\n\
             window.csd.maximized, window.csd.fullscreen {{ --window-radius: 0px; }}\n"
        ));
    }
    css
}

/// Every rule with a corner radius in a stylesheet, keeping only those declarations.
/// Rules inside @-blocks are skipped; libadwaita only uses those for colors and contrast.
fn radius_rules(css: &str) -> Vec<Rule> {
    let css = strip_comments(css);
    let mut rules = Vec::new();
    let mut rest = css.as_str();
    while let Some(open) = rest.find('{') {
        let selector = rest[..open].trim();
        let Some(len) = block_len(&rest[open..]) else { break };
        let body = &rest[open + 1..open + len - 1];
        rest = &rest[open + len..];
        if selector.is_empty() || selector.starts_with('@') {
            continue;
        }
        let decls: Vec<(String, String)> = body
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(p, v)| (p.trim().to_string(), v.trim().to_string()))
            .filter(|(p, v)| p.ends_with("radius") && !p.starts_with("--") && !v.starts_with("var("))
            .collect();
        if !decls.is_empty() {
            rules.push((selector.to_string(), decls));
        }
    }
    rules
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..].split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// Length of the `{ … }` block at the start of `s`, braces included.
fn block_len(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Rescales a radius value so that libadwaita's 9px button radius becomes `r` pixels.
fn scale_value(value: &str, r: u32) -> String {
    let factor = r as f64 / STOCK_RADIUS as f64;
    if let Some(inner) = value.strip_prefix("calc(").and_then(|v| v.strip_suffix(')')) {
        // e.g. calc(9px - var(---group-padding)): the inner corner of a padded group.
        // Below the padding it would go negative, so it becomes square instead.
        if let Some((first, rest)) = inner.split_once(' ') {
            if let Some(px) = first.strip_suffix("px").and_then(|n| n.parse::<f64>().ok()) {
                let scaled = px * factor;
                return if scaled <= 3.0 { "0".into() } else { format!("calc({}px {rest})", fmt(scaled)) };
            }
        }
        return value.to_string();
    }
    value
        .split_whitespace()
        .map(|token| {
            if let Some(n) = token.strip_suffix("px").and_then(|n| n.parse::<f64>().ok()) {
                // Pills and circles: round at libadwaita's size, squarer below it.
                let px = if n >= ROUND { 3.4 * r as f64 } else { n * factor };
                format!("{}px", fmt(px))
            } else if let Some(n) = token.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
                // 50% is already a circle, so only smaller settings change these.
                format!("{}%", fmt(n * factor.min(1.0)))
            } else {
                token.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn fmt(v: f64) -> String {
    let v = (v * 10.0).round() / 10.0;
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
/* A comment with { braces } */
button { padding: 4px; border-radius: 9px; color: red; }
button.pill { border-radius: 9999px; }
.linked > button:first-child { border-top-right-radius: 0; border-bottom-right-radius: 0; }
toggle-group > toggle { border-radius: calc(9px - var(---group-padding)); }
radio { border-radius: 100%; }
label { color: blue; }
window.csd { border-radius: var(--window-radius); }
@media (prefers-contrast: more) { button { border-radius: 2px; } }
.card { border-radius: 12px 12px 0 0; }
";

    #[test]
    fn finds_only_radius_rules() {
        let rules = radius_rules(SAMPLE);
        let selectors: Vec<&str> = rules.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            selectors,
            ["button", "button.pill", ".linked > button:first-child", "toggle-group > toggle", "radio", ".card"]
        );
        assert_eq!(rules[0].1, [("border-radius".to_string(), "9px".to_string())]);
    }

    #[test]
    fn scales_radii() {
        assert_eq!(scale_value("9px", 9), "9px");
        assert_eq!(scale_value("9px", 0), "0px");
        assert_eq!(scale_value("12px 12px 0 0", 3), "4px 4px 0 0");
        assert_eq!(scale_value("9999px", 0), "0px");
        assert_eq!(scale_value("9999px", 9), "30.6px");
        assert_eq!(scale_value("100%", 18), "100%");
        assert_eq!(scale_value("100%", 0), "0%");
        assert_eq!(scale_value("calc(9px - var(---group-padding))", 18), "calc(18px - var(---group-padding))");
        assert_eq!(scale_value("calc(9px - var(---group-padding))", 2), "0");
    }

    #[test]
    fn builds_css_for_each_switch() {
        let rules = radius_rules(SAMPLE);
        assert_eq!(build_css(&rules, None, None), "");
        let inside = build_css(&rules, None, Some(0));
        assert!(inside.contains("button.pill { border-radius: 0px; }"));
        assert!(!inside.contains("--window-radius"));
        let window = build_css(&rules, Some(4), None);
        assert!(window.contains("--window-radius: 4px") && !window.contains("button"));
    }
}
