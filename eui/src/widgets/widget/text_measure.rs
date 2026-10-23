use std::{cell::RefCell, sync::Arc};

use math::Vec2;

use crate::font::{
    FontFamilyList, FontLoadError, FontRequest, FontRole, LogicalMeasurementService, MeasuredText,
    MeasurementStamp, SharedFontAtlas, TextLayoutOptions,
};

#[derive(Clone)]
struct FontMeasurementContext {
    service: LogicalMeasurementService,
}

thread_local! {
    static ACTIVE_FONT_CONTEXT: RefCell<Option<FontMeasurementContext>> = const { RefCell::new(None) };
}

fn with_context<R>(context: FontMeasurementContext, operation: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_FONT_CONTEXT.with(|active| active.replace(Some(context)));
    struct Restore(Option<FontMeasurementContext>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_FONT_CONTEXT.with(|active| {
                active.replace(self.0.take());
            });
        }
    }
    let _restore = Restore(previous);
    operation()
}

pub(crate) fn with_font_measurement_context<R>(
    atlas: &SharedFontAtlas,
    operation: impl FnOnce() -> R,
) -> R {
    // Scene enters the scope before constructing Renderer. Once acquired, this
    // handle measures from the same derived catalog while Renderer borrows atlas.
    let service = atlas.borrow_mut().measurement_service();
    with_font_measurement_service_context(service, operation)
}

/// Install a prepared logical service without borrowing an atlas. Renderer uses
/// this boundary around widget paint so render-time measurement resolves exactly
/// the same catalog even for direct Scene render and mesh snapshot entry points.
/// Nesting and panic restore the previous context through the same RAII guard.
pub(crate) fn with_font_measurement_service_context<R>(
    service: LogicalMeasurementService,
    operation: impl FnOnce() -> R,
) -> R {
    with_context(FontMeasurementContext { service }, operation)
}

pub(crate) fn with_active_font_measurement_service<R>(
    operation: impl FnOnce(&LogicalMeasurementService) -> R,
) -> Option<R> {
    let service =
        ACTIVE_FONT_CONTEXT.with(|active| active.borrow().as_ref().map(|c| c.service.clone()))?;
    Some(operation(&service))
}

/// Author validation needs factory/property diagnostics, not runtime geometry.
/// This private empty service never discovers platform fonts or owns bitmap data.
/// RAII restores the surrounding runtime/validation context after nesting or panic.
pub(crate) fn with_author_validation_font_context<R>(operation: impl FnOnce() -> R) -> R {
    with_font_measurement_service_context(LogicalMeasurementService::empty(), operation)
}

fn default_measurement_service() -> LogicalMeasurementService {
    // The core owns the process-wide OnceLock and the single bounded cache.
    LogicalMeasurementService::platform_default()
}

fn measurement_service() -> LogicalMeasurementService {
    ACTIVE_FONT_CONTEXT
        .with(|active| active.borrow().as_ref().map(|c| c.service.clone()))
        .unwrap_or_else(default_measurement_service)
}

pub(crate) fn with_font_measurement_service<R>(
    operation: impl FnOnce(&LogicalMeasurementService) -> R,
) -> R {
    operation(&measurement_service())
}

pub(crate) fn active_font_measurement_stamp() -> Option<MeasurementStamp> {
    with_active_font_measurement_service(|service| service.measurement_stamp())
}

pub(crate) fn font_measurement_stamp() -> MeasurementStamp {
    measurement_service().measurement_stamp()
}

/// Consume failures from the Scene-external measurement facade. Scene contexts
/// write to their own shared atlas/Host error slot instead of this default slot.
pub fn take_default_font_measurement_error() -> Option<FontLoadError> {
    default_measurement_service().take_error()
}

/// 估算文本尺寸：布局阶段只测量，不生成字形像素。
pub fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    estimate_text_size_with_font(text, font_size, FontRole::Ui, None)
}

pub fn estimate_text_size_with_font(
    text: &str,
    font_size: f32,
    role: FontRole,
    families: Option<&FontFamilyList>,
) -> Vec2 {
    let request = families.map_or_else(
        || FontRequest::role(role),
        |families| FontRequest::families(families.clone()),
    );
    estimate_text_size_with_options(text, font_size, &request, TextLayoutOptions::default())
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
    measure_with_request(text, font_size, request, options)
        .map_or(Vec2::ZERO, |measured| measured.bounds.size())
}

fn measure_with_request(
    text: &str,
    font_size: f32,
    request: &FontRequest,
    options: TextLayoutOptions,
) -> Result<Arc<MeasuredText>, FontLoadError> {
    let service = measurement_service();
    service
        .try_measure_text_with_request_and_options(text, font_size, options, request)
        .inspect_err(|error| service.record_error(*error))
}

/// Shared origin-independent editing geometry. Failures stay explicit and are
/// also latched into the active Host (or the default service outside a Scene).
pub(crate) fn editing_text_layout_with_request(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    request: &FontRequest,
) -> Result<Arc<MeasuredText>, FontLoadError> {
    measure_with_request(
        text,
        font_size,
        request,
        TextLayoutOptions {
            max_width,
            ..Default::default()
        },
    )
}

#[cfg(test)]
mod author_validation_tests {
    use super::*;
    use crate::font::FontAtlas;

    fn empty_atlas() -> SharedFontAtlas {
        std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(
            crate::font::FontManager::empty(),
        )))
    }
    fn active() -> Option<FontMeasurementContext> {
        ACTIVE_FONT_CONTEXT.with(|context| context.borrow().clone())
    }

    #[test]
    fn author_validation_uses_no_runtime_fonts_or_glyph_layouts() {
        with_author_validation_font_context(|| {
            assert!(active().unwrap().service.is_empty());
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
                editing_text_layout_with_request("Cold 中文", 18., None, &FontRequest::default())
                    .unwrap();
            assert!(editing.glyphs.is_empty());
            assert_eq!(editing.bounds.size(), Vec2::ZERO);
        });
    }

    #[test]
    fn author_validation_restores_runtime_and_nested_contexts_after_panic() {
        let previous = active().map(|c| c.service.measurement_stamp());
        let runtime = empty_atlas();
        with_font_measurement_context(&runtime, || {
            let runtime_stamp = font_measurement_stamp();
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_author_validation_font_context(|| {
                    let outer = font_measurement_stamp();
                    assert_ne!(outer, runtime_stamp);
                    with_author_validation_font_context(|| {
                        assert_ne!(font_measurement_stamp(), outer)
                    });
                    assert_eq!(font_measurement_stamp(), outer);
                    panic!("injected author validation panic");
                });
            }));
            assert!(panic.is_err());
            assert_eq!(font_measurement_stamp(), runtime_stamp);
        });
        assert_eq!(previous, active().map(|c| c.service.measurement_stamp()));
    }

    #[test]
    fn active_measurement_survives_renderer_atlas_borrow_without_default_fallback() {
        let runtime = empty_atlas();
        with_font_measurement_context(&runtime, || {
            let stamp = font_measurement_stamp();
            let mut atlas = runtime.borrow_mut();
            let rasterizations = atlas.glyph_rasterizations();
            let version = atlas.texture_version();
            let _renderer = crate::Renderer::new(&mut atlas, None);
            let measured =
                editing_text_layout_with_request("Cold 中文", 18., None, &FontRequest::default())
                    .unwrap();
            assert_eq!(measured.stamp, stamp);
            assert_eq!(measured.bounds.size(), Vec2::ZERO);
            drop(_renderer);
            assert_eq!(atlas.glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.texture_version(), version);
        });
    }

    #[test]
    fn explicit_service_scope_survives_renderer_borrow_and_restores_after_panic() {
        let previous = active_font_measurement_stamp();
        let runtime = empty_atlas();
        let mut atlas = runtime.borrow_mut();
        let service = atlas.measurement_service();
        let stamp = service.measurement_stamp();
        let version = atlas.texture_version();
        let rasterizations = atlas.glyph_rasterizations();
        let renderer = crate::Renderer::new(&mut atlas, None);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_font_measurement_service_context(service, || {
                assert_eq!(active_font_measurement_stamp(), Some(stamp));
                let measured = editing_text_layout_with_request(
                    "Cold 中文",
                    18.,
                    None,
                    &FontRequest::default(),
                )
                .unwrap();
                assert_eq!(measured.stamp, stamp);
                assert_eq!(measured.bounds.size(), Vec2::ZERO);
                with_author_validation_font_context(|| {
                    assert_ne!(active_font_measurement_stamp(), Some(stamp));
                });
                assert_eq!(active_font_measurement_stamp(), Some(stamp));
                panic!("injected render service scope panic");
            });
        }));
        assert!(panic.is_err());
        assert_eq!(active_font_measurement_stamp(), previous);
        drop(renderer);
        assert_eq!(atlas.texture_version(), version);
        assert_eq!(atlas.glyph_rasterizations(), rasterizations);
    }
}
