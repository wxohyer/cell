//! Application-only interactions for the declarative mathematics gallery.
use eui::{DeclarativeUi, MathFormula, MathFormulaStatus, MathStyle, UiValue};

pub(crate) const DEFAULT_SOURCE: &str = r"x_{1,2}=\frac{-b\pm\sqrt{b^2-4ac}}{2a}";

pub(crate) fn execute(ui: &mut DeclarativeUi, command: &str) -> bool {
    let source = match command {
        "formula-error" => Some(r"x=\frac{1}{"),
        "formula-recover" => Some(DEFAULT_SOURCE),
        "formula-aligned" => {
            Some(r"\begin{aligned}y&=x^2-2x-3\\&=(x-1)^2-4\\&=(x+1)(x-3)\end{aligned}")
        }
        _ => None,
    };
    if let Some(source) = source {
        let value = UiValue::Text(source.into());
        if ui.view_model().get("formula.source") == Some(&value) {
            return false;
        }
        ui.view_model_mut().insert("formula.source".into(), value);
        return true;
    }
    let font_size = match command {
        "formula-small" => Some(14.0),
        "formula-medium" => Some(24.0),
        "formula-large" => Some(40.0),
        _ => None,
    };
    let math_style = match command {
        "formula-text" => Some(MathStyle::Text),
        "formula-display" => Some(MathStyle::Display),
        _ => None,
    };
    if font_size.is_none() && math_style.is_none() {
        return false;
    }
    let Some(id) = ui.output().id("formula-live-preview") else {
        return false;
    };
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |widget| {
            let formula = widget
                .as_any_mut()
                .downcast_mut::<MathFormula>()
                .expect("formula preview");
            if let Some(size) = font_size {
                if formula.style().font_size == size {
                    return false;
                }
                let mut style = formula.style().clone();
                style.font_size = size;
                formula
                    .set_style(style)
                    .expect("gallery font size is in range");
            }
            if let Some(style) = math_style {
                if formula.math_style() == style {
                    return false;
                }
                formula.set_math_style(style);
            }
            true
        })
        .unwrap_or(false)
}

/// Publish actual preparation results after rendering. The preview's explicit
/// size controls retain the current theme text colour when appearance changes.
pub(crate) fn sync_status(ui: &mut DeclarativeUi) -> bool {
    let Some(id) = ui.output().id("formula-live-preview") else {
        return false;
    };
    let theme_color = ui.theme().palette.text;
    let color_changed = ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<MathFormula>()
                .is_some_and(|formula| formula.style().color != theme_color)
        })
        .unwrap_or(false);
    if color_changed {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let formula = widget
                    .as_any_mut()
                    .downcast_mut::<MathFormula>()
                    .expect("formula preview");
                let mut style = formula.style().clone();
                style.color = theme_color;
                formula
                    .set_style(style)
                    .expect("valid existing preview style");
            });
    }
    let summary = ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let formula = widget
                .as_any()
                .downcast_ref::<MathFormula>()
                .expect("formula preview");
            let state = match formula.status() {
                MathFormulaStatus::Empty => "空公式".to_owned(),
                MathFormulaStatus::Unprepared => "待排版".to_owned(),
                MathFormulaStatus::Ready => "已渲染 · READY".to_owned(),
                MathFormulaStatus::Error => formula
                    .diagnostic()
                    .map(|error| format!("公式错误 · {error}"))
                    .unwrap_or_else(|| "公式错误".into()),
            };
            format!(
                "{state}  |  {} px  |  {:?}",
                formula.style().font_size,
                formula.math_style()
            )
        })
        .unwrap_or_default();
    let value = UiValue::Text(summary);
    let status_changed = ui.view_model().get("formula.status") != Some(&value);
    if status_changed {
        ui.view_model_mut().insert("formula.status".into(), value);
    }
    color_changed || status_changed
}
