use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintNode, NodeTemplate};
use eui::{Renderer, StrokeStyle};
use math::{Rect, Vec2};

use super::{BlueprintPaint, HEADER_HEIGHT, PIN_GAP, PIN_TOP};

impl BlueprintPaint {
    // Print String 只折叠可选输入。执行、文本和后续执行引脚始终保留原始索引。
    pub(crate) const PRINT_ADVANCED: std::ops::Range<usize> = 2..7;
    pub(crate) const PRINT_HEIGHT: f32 = 126.;

    /// Print String 的显示高度，折叠可选引脚时保留作品中的原始尺寸。
    pub fn print_height(folded: bool, authored: f32) -> f32 {
        if folded {
            Self::PRINT_HEIGHT
        } else {
            authored.max(PIN_TOP + PIN_GAP * 6. + 51.)
        }
    }

    pub(crate) fn hidden_print_pin(node: &BlueprintNode, pin: usize) -> bool {
        node.template == NodeTemplate::PrintString
            && node.size.y == Self::PRINT_HEIGHT
            && Self::PRINT_ADVANCED.contains(&pin)
    }

    pub(crate) fn print_toggle(rect: Rect, scale: f32) -> Rect {
        Rect::from_min_max(
            Vec2::new(rect.max.x - 32. * scale, rect.min.y),
            Vec2::new(rect.max.x, rect.min.y + HEADER_HEIGHT * scale),
        )
    }

    pub(super) fn draw_print_toggle(
        colors: CanvasColors,
        r: &mut Renderer,
        rect: Rect,
        scale: f32,
        node: &BlueprintNode,
    ) {
        let toggle = Self::print_toggle(rect, scale);
        let center = (toggle.min + toggle.max) * 0.5;
        let dy = if node.size.y == Self::PRINT_HEIGHT {
            2.
        } else {
            -2.
        };
        r.draw_polyline_aa(
            &[
                center + Vec2::new(-4., -dy) * scale,
                center + Vec2::new(0., dy) * scale,
                center + Vec2::new(4., -dy) * scale,
            ],
            StrokeStyle::new(colors.palette.text, 1.6 * scale),
        );
    }
}
