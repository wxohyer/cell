use std::{
    cell::RefCell,
    sync::{Mutex, OnceLock},
};

use math::Vec2;

use crate::font::{FontAtlas, FontFamilyList, FontRole, SharedFontAtlas};

thread_local! {
    static ACTIVE_FONT_ATLAS: RefCell<Option<SharedFontAtlas>> = const { RefCell::new(None) };
}

pub(crate) fn with_font_measurement_context<R>(
    atlas: &SharedFontAtlas,
    operation: impl FnOnce() -> R,
) -> R {
    let previous = ACTIVE_FONT_ATLAS.with(|active| active.replace(Some(atlas.clone())));
    struct Restore(Option<SharedFontAtlas>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_FONT_ATLAS.with(|active| {
                active.replace(self.0.take());
            });
        }
    }
    let _restore = Restore(previous);
    operation()
}

/// 估算文本尺寸：用于布局阶段的粗略计算。
pub fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    estimate_text_size_with_font(text, font_size, FontRole::Ui, None)
}

pub fn estimate_text_size_with_font(
    text: &str,
    font_size: f32,
    role: FontRole,
    families: Option<&FontFamilyList>,
) -> Vec2 {
    if text.is_empty() {
        return Vec2::new(0.0, 0.0);
    }

    if let Some(shared) = ACTIVE_FONT_ATLAS.with(|active| active.borrow().clone())
        && let Ok(mut atlas) = shared.try_borrow_mut()
    {
        return measure(&mut atlas, text, font_size, role, families);
    }

    static FONT_ATLAS: OnceLock<Mutex<FontAtlas>> = OnceLock::new();
    let atlas = FONT_ATLAS.get_or_init(|| Mutex::new(FontAtlas::default()));
    match atlas.lock() {
        Ok(mut atlas) => measure(&mut atlas, text, font_size, role, families),
        Err(poisoned) => {
            let mut atlas = poisoned.into_inner();
            measure(&mut atlas, text, font_size, role, families)
        }
    }
}

fn measure(
    atlas: &mut FontAtlas,
    text: &str,
    font_size: f32,
    role: FontRole,
    families: Option<&FontFamilyList>,
) -> Vec2 {
    let layout = match families {
        Some(families) => {
            atlas.layout_text_with_families(text, font_size, Vec2::ZERO, None, families.clone())
        }
        None => atlas.layout_text_with_role(text, font_size, Vec2::ZERO, None, role),
    };
    layout.bounds.size()
}
