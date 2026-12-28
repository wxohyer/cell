//! Unified MCP diagnostic envelope and minimal 4+1 UI/Plot verification checks:
//! 1. `zero_size_widget` — visible non-spacer widget with `width <= 0.5 || height <= 0.5`
//! 2. `text_overflow` — visible text-bearing widget whose preferred text size exceeds arranged bounds
//! 3. `out_of_bounds` — visible widget extending outside viewport or non-scrolling parent bounds
//! 4. `label_numeric_without_format` — numeric-bound or unformatted long-decimal Label missing `attribute.format`
//!    (respecting L1/L2: suppresses when `attribute.format` is set or author text already has 1..=3 decimal places)
//! 5. `plot_curve_compile_error` — Plot curve binding that failed Blueprint compile, signature check, or eval

use cell_player::ui::prepared_scene::{PreparedUiDocument, PreparedUiScene};
use cell_ui::UiNodeId;
use eui::Widget;
use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use ui_editor::layout_document::LayoutDocument;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub target_ref: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    pub metrics: Value,
    pub fix_hint: String,
}

#[derive(Clone, Debug)]
pub struct PlotCurveDiagnosticInput {
    pub curve_id: String,
    pub target: UiNodeId,
    pub target_name: Option<String>,
    pub label: String,
    pub error: String,
}

/// Returns `true` if `text` looks like a raw unformatted numeric float with excessive
/// precision (> 3 decimal places, e.g. `"1.000000"` or `"3.14159265"`).
/// Preformatted short decimals like `"1.00"` or `"0.5"` return `false` (L1).
pub fn is_raw_unformatted_float_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.parse::<f64>().is_err() {
        return false;
    }
    if let Some((_int, frac)) = trimmed.split_once('.') {
        let frac_digits = frac.split(['e', 'E']).next().unwrap_or(frac);
        return frac_digits.len() > 3;
    }
    false
}

/// Returns `true` if `text` already has explicit short decimal formatting (1..=3 decimal places,
/// e.g. `"1.00"` or `"42.5"`), which should NOT trigger `label_numeric_without_format` (L1).
pub fn has_preformatted_short_decimal(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.parse::<f64>().is_err() {
        return false;
    }
    if let Some((_int, frac)) = trimmed.split_once('.') {
        let frac_digits = frac.split(['e', 'E']).next().unwrap_or(frac);
        return (1..=3).contains(&frac_digits.len());
    }
    false
}

fn is_spacer_or_invisible_structural_tag(tag: &str) -> bool {
    matches!(tag, "Spacer" | "Divider" | "Separator" | "Visibility")
}

fn is_text_bearing_tag(tag: &str) -> bool {
    matches!(
        tag,
        "Label" | "Button" | "Text" | "Typography" | "Checkbox" | "RadioButton"
    )
}

fn is_scroll_container_tag(tag: &str) -> bool {
    matches!(tag, "ScrollView" | "ScrollArea" | "ListView" | "VirtualList")
}

fn widget_glyph_min_height(
    scene: &PreparedUiScene,
    widget_id: eui::WidgetId,
    live_text: &str,
) -> Option<f32> {
    let lines = live_text.lines().count().max(1) as f32;
    scene
        .scene
        .with_widget(widget_id, |w| {
            if let Some(lbl) = w.as_any().downcast_ref::<eui::Label>() {
                return Some(lines * lbl.style().font_size);
            }
            if let Some(btn) = w.as_any().downcast_ref::<eui::Button>() {
                return Some(lines * btn.style().font_size);
            }
            if let Some(txt) = w.as_any().downcast_ref::<eui::Text>() {
                return Some(lines * txt.style().font_size);
            }
            None
        })
        .flatten()
}

fn widget_live_text(scene: &PreparedUiScene, widget_id: eui::WidgetId) -> Option<String> {
    scene
        .scene
        .with_widget(widget_id, |w| {
            if let Some(lbl) = w.as_any().downcast_ref::<eui::Label>() {
                return Some(lbl.text().to_owned());
            }
            if let Some(btn) = w.as_any().downcast_ref::<eui::Button>() {
                return Some(btn.label().to_owned());
            }
            if let Some(txt) = w.as_any().downcast_ref::<eui::Text>() {
                return Some(txt.content().to_owned());
            }
            w.semantics().label
        })
        .flatten()
}

/// Run the 4+1 unified diagnostic checks against an arranged `PreparedUiScene` and its
/// source `LayoutDocument`.
pub fn collect_ui_diagnostics(
    document: &LayoutDocument,
    prepared: &PreparedUiDocument<cell_project::ProjectDomainAssetReference>,
    built: &PreparedUiScene,
    viewport: Vec2,
    dynamically_numeric_labels: &BTreeSet<UiNodeId>,
    plot_curve_errors: &[PlotCurveDiagnosticInput],
) -> Vec<AutomationDiagnostic> {
    collect_ui_diagnostics_for_theme(
        document,
        prepared,
        built,
        viewport,
        dynamically_numeric_labels,
        plot_curve_errors,
        false,
    )
}

/// Same as `collect_ui_diagnostics`, plus an explicit `force_light_theme` flag passed
/// when rendering `preview.screenshot(theme="light")` / `preview.interact(theme="light")`.
pub fn collect_ui_diagnostics_for_theme(
    document: &LayoutDocument,
    prepared: &PreparedUiDocument<cell_project::ProjectDomainAssetReference>,
    built: &PreparedUiScene,
    viewport: Vec2,
    dynamically_numeric_labels: &BTreeSet<UiNodeId>,
    plot_curve_errors: &[PlotCurveDiagnosticInput],
    force_light_theme: bool,
) -> Vec<AutomationDiagnostic> {
    let mut diagnostics = Vec::new();

    // Precompute bounds by UiNodeId.
    let mut bounds_by_node: BTreeMap<UiNodeId, Rect> = BTreeMap::new();
    for (&node_id, &widget_id) in &built.widgets {
        if let Some(rect) = built.scene.with_widget(widget_id, Widget::bounds) {
            bounds_by_node.insert(node_id, rect);
        }
    }

    for (node_id, prep_node) in &prepared.nodes {
        let Some(layout_node) = document.nodes.get(node_id) else {
            continue;
        };
        let author_name = (!layout_node.name.is_empty()).then(|| layout_node.name.clone());
        let target_ref = node_id.to_string();
        let bounds = bounds_by_node.get(node_id).copied();

        // Check 4: `label_numeric_without_format`
        if layout_node.tag == "Label" {
            let has_format = layout_node
                .attributes
                .get("format")
                .is_some_and(|f| !f.trim().is_empty());
            if !has_format {
                let live_text = built
                    .widgets
                    .get(node_id)
                    .and_then(|&wid| widget_live_text(built, wid))
                    .unwrap_or_else(|| layout_node.text.clone());
                let raw_long_float = is_raw_unformatted_float_text(&live_text);
                let dynamic_numeric = dynamically_numeric_labels.contains(node_id)
                    && !has_preformatted_short_decimal(&live_text);
                if raw_long_float || dynamic_numeric {
                    diagnostics.push(AutomationDiagnostic {
                        severity: DiagnosticSeverity::Warning,
                        code: "label_numeric_without_format".into(),
                        target_ref: target_ref.clone(),
                        author_name: author_name.clone(),
                        metrics: json!({
                            "text": live_text,
                            "dynamic_numeric": dynamic_numeric,
                            "raw_long_float": raw_long_float,
                        }),
                        fix_hint: "Set `attribute.format` (e.g. \"%.2f\") on this Label via ui.property_set so numeric values render with deterministic precision.".into(),
                    });
                }
            }
        }

        if !prep_node.visible {
            continue;
        }
        let Some(rect) = bounds else {
            continue;
        };

        // Check 1: `zero_size_widget`
        if !is_spacer_or_invisible_structural_tag(&layout_node.tag)
            && (rect.width() <= 0.5 || rect.height() <= 0.5)
        {
            diagnostics.push(AutomationDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "zero_size_widget".into(),
                target_ref: target_ref.clone(),
                author_name: author_name.clone(),
                metrics: json!({
                    "tag": layout_node.tag,
                    "width": rect.width(),
                    "height": rect.height(),
                }),
                fix_hint: format!(
                    "Widget `{}` ({}) arranged to zero size ({:.1}x{:.1}); check parent layout/stretch/min-width/min-height.",
                    author_name.as_deref().unwrap_or(&target_ref),
                    layout_node.tag,
                    rect.width(),
                    rect.height(),
                ),
            });
            continue;
        }

        // Check 2: `text_overflow`
        if is_text_bearing_tag(&layout_node.tag)
            && let Some(&widget_id) = built.widgets.get(node_id)
        {
            let live_text = widget_live_text(built, widget_id)
                .unwrap_or_else(|| layout_node.text.clone());
            if !live_text.trim().is_empty()
                && let Some(pref) = built.scene.with_widget(widget_id, Widget::preferred_size)
            {
                let overflow_x = pref.x - rect.width();
                let preferred_overflow_y = pref.y - rect.height();
                // For Label/Button/Text, `preferred_size().y` includes vertical padding,
                // line-height leading, and theme `min_size.y`. Only warn on vertical overflow
                // when actual glyph height exceeds the arranged height; avoid noisy warnings
                // for compact single-line widgets that visually fit without clipping.
                let min_glyph_height = widget_glyph_min_height(built, widget_id, &live_text);
                let vertical_overflow = match min_glyph_height {
                    Some(glyph_h) => glyph_h - rect.height() > 1.0,
                    None => preferred_overflow_y > 2.0,
                };
                if overflow_x > 2.0 || vertical_overflow {
                    let reported_overflow_y = match min_glyph_height {
                        Some(glyph_h) => (glyph_h - rect.height()).max(0.0),
                        None => preferred_overflow_y.max(0.0),
                    };
                    diagnostics.push(AutomationDiagnostic {
                        severity: DiagnosticSeverity::Warning,
                        code: "text_overflow".into(),
                        target_ref: target_ref.clone(),
                        author_name: author_name.clone(),
                        metrics: json!({
                            "tag": layout_node.tag,
                            "actual_width": rect.width(),
                            "actual_height": rect.height(),
                            "preferred_width": pref.x,
                            "preferred_height": pref.y,
                            "min_glyph_height": min_glyph_height,
                            "overflow_x": overflow_x.max(0.0),
                            "overflow_y": reported_overflow_y,
                            "preferred_overflow_y": preferred_overflow_y.max(0.0),
                            "text_len": live_text.chars().count(),
                        }),
                        fix_hint: "Increase widget/container width or height, shorten text, or reduce font-size.".into(),
                    });
                }
            }
        }

        // Check 3: `out_of_bounds` (viewport or non-scrolling parent clip)
        let outside_viewport = rect.min.x < -1.0
            || rect.min.y < -1.0
            || rect.max.x > viewport.x + 1.0
            || rect.max.y > viewport.y + 1.0;
        let mut outside_parent = false;
        let mut parent_bounds_json = Value::Null;
        if let Some(&parent_id) = built.parents.get(node_id)
            && let Some(parent_node) = document.nodes.get(&parent_id)
            && !is_scroll_container_tag(&parent_node.tag)
            && let Some(pb) = bounds_by_node.get(&parent_id)
            && pb.width() > 0.5
            && pb.height() > 0.5
        {
            parent_bounds_json = json!({
                "x": pb.min.x,
                "y": pb.min.y,
                "width": pb.width(),
                "height": pb.height(),
            });
            outside_parent = rect.min.x < pb.min.x - 1.5
                || rect.min.y < pb.min.y - 1.5
                || rect.max.x > pb.max.x + 1.5
                || rect.max.y > pb.max.y + 1.5;
        }
        if outside_viewport || outside_parent {
            diagnostics.push(AutomationDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "out_of_bounds".into(),
                target_ref: target_ref.clone(),
                author_name: author_name.clone(),
                metrics: json!({
                    "bounds": {
                        "x": rect.min.x,
                        "y": rect.min.y,
                        "width": rect.width(),
                        "height": rect.height(),
                    },
                    "viewport": {"width": viewport.x, "height": viewport.y},
                    "parent_bounds": parent_bounds_json,
                    "outside_viewport": outside_viewport,
                    "outside_parent": outside_parent,
                }),
                fix_hint: "Adjust layout margins/width/height or wrap overflowing children in a ScrollView.".into(),
            });
        }
    }

    // Check 5: `plot_curve_compile_error`
    for err in plot_curve_errors {
        diagnostics.push(AutomationDiagnostic {
            severity: DiagnosticSeverity::Error,
            code: "plot_curve_compile_error".into(),
            target_ref: err.target.to_string(),
            author_name: err.target_name.clone(),
            metrics: json!({
                "curve_id": err.curve_id,
                "label": err.label,
                "error": err.error,
            }),
            fix_hint: "Ensure the bound Plot curve function is a pure scalar function (no GetVariable/SetVariable) with finite numeric parameters and valid x/y ports.".into(),
        });
    }

    // Check 6: `light_theme_hardcoded_dark_color`
    let root_is_light = force_light_theme
        || document.nodes.get(&document.root).is_some_and(|root| {
            [
                "background",
                "fill",
                "bg",
                "surface-color",
                "attribute.background",
                "attribute.fill",
                "attribute.bg",
            ]
            .iter()
            .any(|k| {
                root.attributes
                    .get(*k)
                    .and_then(|v| parse_hex_relative_luminance(v))
                    .is_some_and(|lum| lum >= 0.65)
            }) || {
                let css = document.stylesheet.as_str();
                css.contains("theme: light") || css.contains("color-scheme: light")
            }
        });
    if root_is_light {
        for (node_id, prep_node) in &prepared.nodes {
            if !prep_node.visible {
                continue;
            }
            let Some(layout_node) = document.nodes.get(node_id) else {
                continue;
            };
            let author_name = (!layout_node.name.is_empty()).then(|| layout_node.name.clone());
            for key in [
                "background",
                "fill",
                "bg",
                "border-color",
                "surface",
                "attribute.background",
                "attribute.fill",
                "attribute.bg",
                "attribute.border-color",
                "attribute.surface",
            ] {
                let Some(raw) = layout_node.attributes.get(key) else {
                    continue;
                };
                if let Some((hex, lum)) = find_hardcoded_dark_hex(raw) {
                    diagnostics.push(AutomationDiagnostic {
                        severity: DiagnosticSeverity::Warning,
                        code: "light_theme_hardcoded_dark_color".into(),
                        target_ref: node_id.to_string(),
                        author_name: author_name.clone(),
                        metrics: json!({
                            "attribute": key,
                            "value": hex,
                            "relative_luminance": (lum * 1000.0).round() / 1000.0,
                        }),
                        fix_hint: "Avoid hardcoding dark hex colors inside a light-theme UI; use semantic theme tokens (e.g. `token(color.surface)` / `surface=\"card\"`) instead.".into(),
                    });
                }
            }
        }
        // Also scan stylesheet declarations for hardcoded dark backgrounds/fills in light theme.
        for (line_idx, line) in document.stylesheet.lines().enumerate() {
            let trimmed = line.trim();
            let lower = trimmed.to_ascii_lowercase();
            let is_bg_decl = lower.starts_with("background:")
                || lower.starts_with("background-color:")
                || lower.starts_with("fill:");
            if is_bg_decl
                && let Some((_, val)) = trimmed.split_once(':')
                && let Some((hex, lum)) = find_hardcoded_dark_hex(val)
            {
                diagnostics.push(AutomationDiagnostic {
                    severity: DiagnosticSeverity::Warning,
                    code: "light_theme_hardcoded_dark_color".into(),
                    target_ref: document.root.to_string(),
                    author_name: Some("stylesheet".into()),
                    metrics: json!({
                        "source": "stylesheet",
                        "line": line_idx + 1,
                        "declaration": trimmed,
                        "value": hex,
                        "relative_luminance": (lum * 1000.0).round() / 1000.0,
                    }),
                    fix_hint: "Replace hardcoded dark stylesheet background hex with a semantic token such as `token(color.surface)` or `token(color.background)` so light theme stays legible.".into(),
                });
            }
        }
    }

    // Check 7: `low_contrast_light_theme` — catch white/near-white text on white/near-white
    // background inside CSS stylesheet blocks (e.g. `.btn_tab_active { background: #fff; color: #fff; }`).
    for (selector, bg_hex, fg_hex) in find_same_pole_stylesheet_contrast_pairs(&document.stylesheet) {
        diagnostics.push(AutomationDiagnostic {
            severity: DiagnosticSeverity::Warning,
            code: "low_contrast_light_theme".into(),
            target_ref: document.root.to_string(),
            author_name: Some(selector),
            metrics: json!({
                "background": bg_hex,
                "color": fg_hex,
            }),
            fix_hint: "Text and background have near-identical luminance (invisible text); use contrasting semantic tokens (e.g. `token(color.accent)` with `token(color.on_accent)` or dark text `#111827` on light surfaces).".into(),
        });
    }

    diagnostics
}

fn find_same_pole_stylesheet_contrast_pairs(css: &str) -> Vec<(String, String, String)> {
    let mut findings = Vec::new();
    for block in css.split('}') {
        let Some((sel_raw, body)) = block.split_once('{') else {
            continue;
        };
        let selector = sel_raw.trim().to_owned();
        if selector.is_empty() {
            continue;
        }
        let mut bg: Option<(String, f32)> = None;
        let mut fg: Option<(String, f32)> = None;
        for decl in body.split(';') {
            let Some((k_raw, v_raw)) = decl.split_once(':') else {
                continue;
            };
            let k = k_raw.trim().to_ascii_lowercase();
            let v = v_raw.trim();
            if matches!(k.as_str(), "background" | "background-color")
                && let Some(lum) = parse_hex_relative_luminance(v)
            {
                bg = Some((v.to_owned(), lum));
            } else if k == "color"
                && let Some(lum) = parse_hex_relative_luminance(v)
            {
                fg = Some((v.to_owned(), lum));
            }
        }
        if let (Some((bg_hex, bg_lum)), Some((fg_hex, fg_lum))) = (bg, fg)
            && ((bg_lum > 0.8 && fg_lum > 0.8) || (bg_lum < 0.06 && fg_lum < 0.06))
        {
            findings.push((selector, bg_hex, fg_hex));
        }
    }
    findings
}

fn parse_hex_relative_luminance(raw: &str) -> Option<f32> {
    let hex = raw.trim().strip_prefix('#')?;
    let (r, g, b) = match hex.len() {
        3 | 4 => {
            let mut chars = hex.chars();
            let r = u8::from_str_radix(&chars.next()?.to_string().repeat(2), 16).ok()?;
            let g = u8::from_str_radix(&chars.next()?.to_string().repeat(2), 16).ok()?;
            let b = u8::from_str_radix(&chars.next()?.to_string().repeat(2), 16).ok()?;
            (r, g, b)
        }
        6 | 8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (r, g, b)
        }
        _ => return None,
    };
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b))
}

fn find_hardcoded_dark_hex(raw: &str) -> Option<(String, f32)> {
    for token in raw.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#')) {
        if token.starts_with('#')
            && let Some(lum) = parse_hex_relative_luminance(token)
            && lum < 0.08
        {
            return Some((token.to_owned(), lum));
        }
    }
    None
}

pub fn summarize_diagnostic_counts(diagnostics: &[AutomationDiagnostic]) -> Value {
    let mut error = 0usize;
    let mut warning = 0usize;
    let mut info = 0usize;
    for d in diagnostics {
        match d.severity {
            DiagnosticSeverity::Error => error += 1,
            DiagnosticSeverity::Warning => warning += 1,
            DiagnosticSeverity::Info => info += 1,
        }
    }
    json!({
        "total": diagnostics.len(),
        "error": error,
        "warning": warning,
        "info": info,
    })
}

#[cfg(test)]
mod lint_tests {
    use super::*;

    #[test]
    fn hex_luminance_detects_dark_and_light_colors() {
        assert!(parse_hex_relative_luminance("#ffffff").unwrap() > 0.99);
        assert!(parse_hex_relative_luminance("#0f172a").unwrap() < 0.02);
        assert!(find_hardcoded_dark_hex("card; fill=#111827").is_some());
        assert!(find_hardcoded_dark_hex("card; fill=#f8fafc").is_none());
        assert!(find_hardcoded_dark_hex("token(color.surface)").is_none());
        let pairs = find_same_pole_stylesheet_contrast_pairs(
            ".btn_tab_active { background: #ffffff; color: #f8fafc; }",
        );
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].0, ".btn_tab_active");
    }
}
