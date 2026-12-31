//! 控件之间共享的文本辅助函数：大小写不敏感子串匹配与文本布局的原地垂直居中。

use crate::font::TextLayout;
use math::Rect;

/// 按物理像素向外对齐文本裁剪区域的左右边界（不超过控件自身边界），
/// 避免非整数 DPI（如 125% / 150% / 175%）下首尾字形墨迹被裁切。
pub(crate) fn snap_text_clip_x(text_rect: Rect, field_bounds: Rect, scale: f32) -> Rect {
    let mut clip = text_rect;
    if scale.is_finite() && scale > 0.0 {
        clip.min.x = ((text_rect.min.x * scale).floor() / scale).max(field_bounds.min.x);
        clip.max.x = ((text_rect.max.x * scale).ceil() / scale).min(field_bounds.max.x);
    }
    clip
}

/// 判断 `haystack` 是否包含 `lowercase_query`（调用方须先 `trim().to_lowercase()`）。
///
/// 当两侧均为 ASCII 时走无分配的 ASCII 忽略大小写比较；否则回退到
/// `haystack.to_lowercase().contains(lowercase_query)`，与原实现结果完全一致。
/// ASCII 文本的 Unicode 小写与 ASCII 小写相同，因此快速路径不会改变匹配结果；
/// 任一侧含非 ASCII 字符（例如会小写为 `k` 的 U+212A）时一律走回退路径。
pub(crate) fn contains_ignore_case(haystack: &str, lowercase_query: &str) -> bool {
    if haystack.is_ascii() && lowercase_query.is_ascii() {
        return contains_ignore_ascii_case(haystack.as_bytes(), lowercase_query.as_bytes());
    }
    haystack.to_lowercase().contains(lowercase_query)
}

fn contains_ignore_ascii_case(haystack: &[u8], lowercase_needle: &[u8]) -> bool {
    if lowercase_needle.is_empty() {
        return true;
    }
    if lowercase_needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(lowercase_needle.len()).any(|window| {
        window
            .iter()
            .zip(lowercase_needle)
            .all(|(hay, needle)| hay.to_ascii_lowercase() == *needle)
    })
}

/// 按实际字形墨迹将文本布局原地垂直居中到 `center_y`；没有字形时退回布局边界中心。
///
/// 与 `eui_font::translate_text_layout` 的平移结果一致，但不复制字形数组与字形 key。
pub(crate) fn center_text_layout_vertically(layout: &mut TextLayout, center_y: f32) {
    let ink = layout
        .glyphs
        .iter()
        .fold(None::<(f32, f32)>, |bounds, glyph| {
            Some(match bounds {
                Some((top, bottom)) => (top.min(glyph.rect.min.y), bottom.max(glyph.rect.max.y)),
                None => (glyph.rect.min.y, glyph.rect.max.y),
            })
        });
    let text_center = ink.map_or(
        (layout.bounds.min.y + layout.bounds.max.y) * 0.5,
        |(top, bottom)| (top + bottom) * 0.5,
    );
    let dy = center_y - text_center;
    if dy == 0.0 {
        return;
    }
    layout.origin.y += dy;
    layout.bounds.min.y += dy;
    layout.bounds.max.y += dy;
    for glyph in &mut layout.glyphs {
        glyph.rect.min.y += dy;
        glyph.rect.max.y += dy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_ignore_case_matches_lowercase_contains() {
        let cases = [
            ("Hello World", "world"),
            ("Hello World", "WORLD"),
            ("ABC", "d"),
            ("abc", ""),
            ("", ""),
            ("", "a"),
            ("İstanbul", "i"),
            ("Kelvin \u{212A}", "k"),
            ("Ärger", "är"),
            ("Ärger", "ÄR"),
            ("ΣΟΦΙΑ", "σοφ"),
            ("Straße", "straße"),
            ("中文AbC", "abc"),
        ];
        for (haystack, query) in cases {
            let lowercase_query = query.trim().to_lowercase();
            assert_eq!(
                contains_ignore_case(haystack, &lowercase_query),
                haystack.to_lowercase().contains(&lowercase_query),
                "{haystack:?} {query:?}"
            );
        }
    }
}
