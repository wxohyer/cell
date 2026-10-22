use std::{
    cell::RefCell,
    sync::{Mutex, OnceLock},
};

use math::Vec2;

use crate::font::{
    FontAtlas, FontFamilyList, FontRequest, FontRole, SharedFontAtlas, TextLayoutOptions,
};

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

/// Borrow the active Scene font context without constructing a global/platform fallback.
pub(crate) fn with_active_font_atlas<R>(operation: impl FnOnce(&mut FontAtlas) -> R) -> Option<R> {
    let shared = ACTIVE_FONT_ATLAS.with(|active| active.borrow().clone())?;
    let mut atlas = shared.try_borrow_mut().ok()?;
    Some(operation(&mut atlas))
}

/// Author validation needs factory/property diagnostics, not runtime geometry.
/// Keep this scope private: callers enter it through UiDocument::validate_authoring,
/// never through a global measurement-disable flag. The existing RAII restore
/// also restores a surrounding runtime or validation atlas after panic/nesting.
pub(crate) fn with_author_validation_font_context<R>(operation: impl FnOnce() -> R) -> R {
    let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(
        crate::font::FontManager::empty(),
    )));
    with_font_measurement_context(&atlas, operation)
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

pub fn estimate_text_size_with_options(
    text: &str,
    font_size: f32,
    request: &FontRequest,
    options: TextLayoutOptions,
) -> Vec2 {
    if text.is_empty() {
        return Vec2::ZERO;
    }
    let measure = |atlas: &mut FontAtlas| {
        atlas
            .layout_text_with_request_and_options(text, font_size, Vec2::ZERO, options, request)
            .bounds
            .size()
    };
    if let Some(shared) = ACTIVE_FONT_ATLAS.with(|active| active.borrow().clone())
        && let Ok(mut atlas) = shared.try_borrow_mut()
    {
        return measure(&mut atlas);
    }
    static FONT_ATLAS: OnceLock<Mutex<FontAtlas>> = OnceLock::new();
    let atlas = FONT_ATLAS.get_or_init(|| Mutex::new(FontAtlas::default()));
    match atlas.lock() {
        Ok(mut atlas) => measure(&mut atlas),
        Err(poisoned) => measure(&mut poisoned.into_inner()),
    }
}

fn measure(
    atlas: &mut FontAtlas,
    text: &str,
    font_size: f32,
    role: FontRole,
    families: Option<&FontFamilyList>,
) -> Vec2 {
    match families {
        Some(families) => atlas.measure_text_with_families(text, font_size, None, families.clone()),
        None => atlas.measure_text_with_role(text, font_size, None, role),
    }
}

/// Full layout for editing outside a render callback, using the scene font context.
pub(crate) fn editing_text_layout_with_request(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    request: &FontRequest,
) -> crate::font::TextLayout {
    if let Some(shared) = ACTIVE_FONT_ATLAS.with(|active| active.borrow().clone())
        && let Ok(mut atlas) = shared.try_borrow_mut()
    {
        return atlas.layout_text_with_request_and_options(
            text,
            font_size,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            request,
        );
    }
    static ATLAS: OnceLock<Mutex<FontAtlas>> = OnceLock::new();
    ATLAS
        .get_or_init(|| Mutex::new(FontAtlas::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .layout_text_with_request_and_options(
            text,
            font_size,
            Vec2::ZERO,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            request,
        )
}

#[cfg(test)]
mod author_validation_tests {
    use super::*;

    fn empty_atlas() -> SharedFontAtlas {
        std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(
            crate::font::FontManager::empty(),
        )))
    }
    fn active() -> Option<SharedFontAtlas> {
        ACTIVE_FONT_ATLAS.with(|atlas| atlas.borrow().clone())
    }

    #[test]
    fn author_validation_uses_no_runtime_fonts_or_glyph_layouts() {
        with_author_validation_font_context(|| {
            let atlas = active().unwrap();
            assert!(atlas.borrow().font_manager().database().is_empty());
            assert_eq!(estimate_text_size("Cold 中文", 18.), Vec2::ZERO);
            assert_eq!(
                estimate_text_size_with_options(
                    "Cold 中文",
                    18.,
                    &FontRequest::default(),
                    TextLayoutOptions::default()
                ),
                Vec2::ZERO
            );
            let editing =
                editing_text_layout_with_request("Cold 中文", 18., None, &FontRequest::default());
            assert!(editing.glyphs.is_empty());
            assert_eq!(atlas.borrow().text_layout_cache_stats().1, 0);
        });
    }

    #[test]
    fn author_validation_restores_runtime_and_nested_contexts_after_panic() {
        let previous = active();
        let runtime = empty_atlas();
        with_font_measurement_context(&runtime, || {
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_author_validation_font_context(|| {
                    let outer = active().unwrap();
                    assert!(!std::rc::Rc::ptr_eq(&outer, &runtime));
                    with_author_validation_font_context(|| {
                        assert!(!std::rc::Rc::ptr_eq(&active().unwrap(), &outer));
                    });
                    assert!(std::rc::Rc::ptr_eq(&active().unwrap(), &outer));
                    panic!("injected author validation panic");
                });
            }));
            assert!(panic.is_err());
            assert!(std::rc::Rc::ptr_eq(&active().unwrap(), &runtime));
        });
        match (previous, active()) {
            (None, None) => {}
            (Some(before), Some(after)) => assert!(std::rc::Rc::ptr_eq(&before, &after)),
            _ => panic!("outer measurement context changed"),
        }
    }
}
