from pathlib import Path
import subprocess

path = Path('eui/src/widgets/breadcrumb.rs')
expected = 'b63a7cc1f7e1695f7a875f3ced65afc17044928f'
actual = subprocess.check_output(['git', 'hash-object', str(path)], text=True).strip()
if actual != expected:
    raise SystemExit(f'Breadcrumb baseline changed: {actual}, expected {expected}')
text = path.read_text()

def replace_once(text, old, new):
    if text.count(old) != 1:
        raise SystemExit(f'Expected one replacement site: {old[:100]!r}')
    return text.replace(old, new, 1)

text = replace_once(text, 'use math::{Color32, CornerRadii, Rect, Vec2};', '''use math::{Color32, CornerRadii, Rect, Vec2};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

const MAX_LABEL_CHARACTERS: usize = 18;''')
text = replace_once(text, '    pub max_item_width: f32,', '''    /// Preferred width cap. The character-limited label takes precedence over this hint.
    pub max_item_width: f32,''')
text = replace_once(text, '''        (estimate_text_size(&item.label, finite(self.style.font_size)).x
            + finite(self.style.padding) * 2.0)
            .clamp(min, max)''', '''        let font_size = finite(self.style.font_size);
        let padding = finite(self.style.padding) * 2.0;
        let label = ellipsize(&item.label);
        let label_width = estimate_text_size(&label, font_size).x + padding;
        let preferred = (estimate_text_size(&item.label, font_size).x + padding).clamp(min, max);
        // Pixel preferences must not hide any of the first 18 characters or the suffix.
        // The enclosing breadcrumb still clips/scrolls an overflowing whole path.
        preferred.max(label_width)''')
text = replace_once(text, '''#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_labels_are_ellipsized_without_wrapping() {
        let text = ellipsize("这是一个非常长的层级名称", 55.0, 10.5);
        assert!(text.ends_with("..."));
        assert!(estimate_text_size(&text, 10.5).x <= 55.0);
        assert_eq!(ellipsize("短", 55.0, 10.5), "短");
    }
}''', '''#[cfg(test)]
#[path = "breadcrumb_tests.rs"]
mod tests;''')
text = replace_once(text, '''fn ellipsize(text: &str, max_width: f32, font_size: f32) -> String {
    if estimate_text_size(text, font_size).x <= max_width {
        return text.to_owned();
    }
    let suffix = "...";
    let suffix_width = estimate_text_size(suffix, font_size).x;
    if max_width <= suffix_width {
        return suffix.to_owned();
    }
    let mut result = String::new();
    for ch in text.chars() {
        let candidate = format!("{result}{ch}{suffix}");
        if estimate_text_size(&candidate, font_size).x > max_width {
            break;
        }
        result.push(ch);
    }
    format!("{result}{suffix}")
}''', '''/// Count user-perceived characters, not bytes or pixel widths. Keep source labels intact.
fn ellipsize(text: &str) -> Cow<'_, str> {
    match text.grapheme_indices(true).nth(MAX_LABEL_CHARACTERS) {
        Some((end, _)) => Cow::Owned(format!("{}...", &text[..end])),
        None => Cow::Borrowed(text),
    }
}''')
text = replace_once(text, '''            let text_width = (rect.width() - finite(self.style.padding) * 2.0).max(0.0);
            let display_label = ellipsize(&item.label, text_width, finite(self.style.font_size));''', '''            let display_label = ellipsize(&item.label);''')
text = replace_once(text, '''                Some(text_width),''', '''                // Width is a path clipping concern, never a label wrap/ellipsis trigger.
                None,''')
doc = Path('eui/docs/components.md')
doc_text = doc.read_text()
doc_text = replace_once(doc_text, '空列表呈现空导航区；父控件及条目均可禁用。控件无浮层。', '''空列表呈现空导航区；父控件及条目均可禁用。控件无浮层。

每级名称不超过 **18 个字符**时完整显示，超过时保留前 18 个字符并追加 `...`。
按 Unicode 字素簇计数，中英文使用同一阈值，组合字符和 Emoji 不从中间截开。
字号、缩放和可用宽度不改变省略位置；原始 label、导航 key 与无障碍名称保持完整。
布局必须容纳显示文字，`max-item-width` 仅作为首选宽度上限，不得缩短显示名称。
路径整体超出控件范围时沿用裁剪和键盘焦点滚动，不换行、不对短名称追加省略号。''')
path.write_text(text)
doc.write_text(doc_text)
print('Updated breadcrumb character truncation and component documentation.')
