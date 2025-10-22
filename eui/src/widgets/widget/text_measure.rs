use std::sync::{Mutex, OnceLock};

use math::Vec2;

use crate::font::FontAtlas;

/// 估算文本尺寸：用于布局阶段的粗略计算。
pub fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    if text.is_empty() {
        return Vec2::new(0.0, 0.0);
    }

    static FONT_ATLAS: OnceLock<Mutex<FontAtlas>> = OnceLock::new();
    let atlas = FONT_ATLAS.get_or_init(|| Mutex::new(FontAtlas::default()));

    let mut atlas = atlas
        .lock()
        .expect("font atlas mutex poisoned while measuring text");
    let layout = atlas.layout_text(text, font_size, Vec2::new(0.0, 0.0), None);
    let size = layout.bounds.size();

    Vec2::new(size.x, size.y)
}
