//! 显式完整样式与保留继承来源的稀疏覆盖。
use super::ContextMenuStyle;
use crate::StyleOverride;
use math::{Color32, Vec2};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenuStyleError(pub &'static str);
impl std::fmt::Display for ContextMenuStyleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid ContextMenu style: {}", self.0)
    }
}
impl std::error::Error for ContextMenuStyleError {}
/// Inherited 恢复该字段的Theme/CSS继承；覆盖在完整基线之上，不冻结未覆盖字段。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContextMenuStylePatch {
    pub background: StyleOverride<Color32>,
    pub border_color: StyleOverride<Option<Color32>>,
    pub border_width: StyleOverride<f32>,
    pub text_color: StyleOverride<Color32>,
    pub disabled_text_color: StyleOverride<Color32>,
    pub highlight_color: StyleOverride<Color32>,
    pub font_size: StyleOverride<f32>,
    pub item_height: StyleOverride<f32>,
    pub item_spacing: StyleOverride<f32>,
    pub outer_padding: StyleOverride<Vec2>,
    pub item_padding: StyleOverride<Vec2>,
    pub min_width: StyleOverride<f32>,
    pub max_width: StyleOverride<f32>,
    pub corner_radius: StyleOverride<f32>,
    pub shadow: StyleOverride<Option<crate::Shadow>>,
    pub hover_delay: StyleOverride<f32>,
    pub submenu_grace: StyleOverride<f32>,
    pub separator_height: StyleOverride<f32>,
    pub group_height: StyleOverride<f32>,
}
impl ContextMenuStylePatch {
    pub(super) fn apply(self, base: ContextMenuStyle) -> ContextMenuStyle {
        ContextMenuStyle {
            background: self.background.resolve(base.background),
            border_color: self.border_color.resolve(base.border_color),
            border_width: self.border_width.resolve(base.border_width),
            text_color: self.text_color.resolve(base.text_color),
            disabled_text_color: self.disabled_text_color.resolve(base.disabled_text_color),
            highlight_color: self.highlight_color.resolve(base.highlight_color),
            font_size: self.font_size.resolve(base.font_size),
            item_height: self.item_height.resolve(base.item_height),
            item_spacing: self.item_spacing.resolve(base.item_spacing),
            outer_padding: self.outer_padding.resolve(base.outer_padding),
            item_padding: self.item_padding.resolve(base.item_padding),
            min_width: self.min_width.resolve(base.min_width),
            max_width: self.max_width.resolve(base.max_width),
            corner_radius: self.corner_radius.resolve(base.corner_radius),
            shadow: self.shadow.resolve(base.shadow),
            hover_delay: self.hover_delay.resolve(base.hover_delay),
            submenu_grace: self.submenu_grace.resolve(base.submenu_grace),
            separator_height: self.separator_height.resolve(base.separator_height),
            group_height: self.group_height.resolve(base.group_height),
        }
    }
}
impl ContextMenuStyle {
    pub fn validate(&self) -> Result<(), ContextMenuStyleError> {
        for (name, value, positive) in [
            ("border-width", self.border_width, false),
            ("font-size", self.font_size, true),
            ("item-height", self.item_height, true),
            ("item-spacing", self.item_spacing, false),
            ("min-width", self.min_width, true),
        ] {
            if !value.is_finite() || value < 0. || value > 4096. || (positive && value == 0.) {
                return Err(ContextMenuStyleError(name));
            }
        }
        for (name, value) in [
            ("max-width", self.max_width),
            ("separator-height", self.separator_height),
            ("group-height", self.group_height),
            ("corner-radius", self.corner_radius),
        ] {
            if !value.is_finite()
                || value < 0.
                || value > 4096.
                || (name == "max-width" && value == 0.)
            {
                return Err(ContextMenuStyleError(name));
            }
        }
        if self.min_width > self.max_width {
            return Err(ContextMenuStyleError("min-width exceeds max-width"));
        }
        for (name, value) in [
            ("hover-delay", self.hover_delay),
            ("submenu-grace", self.submenu_grace),
        ] {
            if !value.is_finite() || !(0.0..=5.0).contains(&value) {
                return Err(ContextMenuStyleError(name));
            }
        }
        if let Some(shadow) = self.shadow {
            if !shadow.offset.x.is_finite()
                || !shadow.offset.y.is_finite()
                || shadow.offset.x.abs() > 4096.
                || shadow.offset.y.abs() > 4096.
                || !shadow.spread.is_finite()
                || !shadow.blur.is_finite()
                || shadow.blur < 0.
                || shadow.spread.abs() > 4096.
                || shadow.blur > 4096.
            {
                return Err(ContextMenuStyleError("shadow"));
            }
        }
        for (name, value) in [
            ("outer-padding", self.outer_padding),
            ("item-padding", self.item_padding),
        ] {
            if !value.x.is_finite()
                || !value.y.is_finite()
                || value.x < 0.
                || value.y < 0.
                || value.x > 4096.
                || value.y > 4096.
            {
                return Err(ContextMenuStyleError(name));
            }
        }
        Ok(())
    }
}
