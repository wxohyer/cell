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
