use crate::{Renderer, ThemeMode};
use math::{Color32, CornerRadii, Rect, Vec2};

/// 标签前的辅助色标。色标随主题切换，标签仍是可读名称和辅助功能文本。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemedMarker {
    pub light: Color32,
    pub dark: Color32,
}

impl ThemedMarker {
    pub const fn color(self, mode: ThemeMode) -> Color32 {
        match mode {
            ThemeMode::Light => self.light,
            ThemeMode::Dark => self.dark,
        }
    }

    /// 优先利用已有的左内边距。空间不足时保留文字，返回实际文字缩进。
    pub(super) fn paint(
        self,
        renderer: &mut Renderer,
        mode: ThemeMode,
        bounds: Rect,
        padding: f32,
    ) -> f32 {
        let inset = padding.max(11.);
        if bounds.width() < inset + 10. || bounds.height() < 12. {
            return padding;
        }
        let origin = Vec2::new(
            bounds.min.x + inset - 8.,
            (bounds.min.y + bounds.max.y) * 0.5 - 5.,
        );
        renderer.draw_rounded_rect(
            Rect::from_min_max(origin, origin + Vec2::new(4., 10.)),
            CornerRadii::same(2.),
            Some(self.color(mode)),
            None,
        );
        inset
    }
}
