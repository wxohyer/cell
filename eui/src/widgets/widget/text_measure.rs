use std::{cell::RefCell, sync::Arc};

use math::Vec2;

use crate::font::{
    FontFamilyList, FontLoadError, FontRequest, FontRole, LogicalMeasurementService, MeasuredText,
    MeasurementStamp, SharedFontAtlas, TextLayoutOptions,
};

/// 当前线程作用域中的逻辑字体测量服务句柄；不持有像素图集或平台字体发现策略。
#[derive(Clone)]
struct FontMeasurementContext {
    service: LogicalMeasurementService,
}

thread_local! {
    static ACTIVE_FONT_CONTEXT: RefCell<Option<FontMeasurementContext>> = const { RefCell::new(None) };
}

fn with_context<R>(context: FontMeasurementContext, operation: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_FONT_CONTEXT.with(|active| active.replace(Some(context)));
    /// 保存上一层字体测量上下文的 RAII 守卫，退出作用域或展开 panic 时恢复。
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
    // Scene 在构造 Renderer 前进入此作用域；取得服务句柄后，
    // 即使 Renderer 正在借用图集，也可从同一派生字体目录测量。
    let service = atlas.borrow_mut().measurement_service();
    with_font_measurement_service_context(service, operation)
}

/// 安装已准备的逻辑测量服务而不借用图集。Renderer 在控件绘制外围使用此边界，
/// 确保直接 Scene 绘制与网格快照入口也从同一字体目录测量。
/// 嵌套或 panic 时由同一 RAII 守卫恢复先前上下文。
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

/// 作者校验只需要工厂／属性诊断，不需要运行几何。
/// 此私有空服务不发现平台字体，也不拥有位图；
/// 嵌套或 panic 后由 RAII 恢复外围运行／校验上下文。
pub(crate) fn with_author_validation_font_context<R>(operation: impl FnOnce() -> R) -> R {
    with_font_measurement_service_context(LogicalMeasurementService::empty(), operation)
}

fn default_measurement_service() -> LogicalMeasurementService {
    // 字体内核拥有进程级 OnceLock 及唯一的有界缓存。
    LogicalMeasurementService::platform_default()
}

/// 当前布局测量上下文的戳，供控件校验自己保留的测量结果。
pub(crate) fn layout_measurement_stamp() -> MeasurementStamp {
    measurement_service().measurement_stamp()
}

fn measurement_service() -> LogicalMeasurementService {
    ACTIVE_FONT_CONTEXT
        .with(|active| active.borrow().as_ref().map(|c| c.service.clone()))
        .unwrap_or_else(default_measurement_service)
}

#[cfg(feature = "math-formula")]
pub(crate) fn with_font_measurement_service<R>(
    operation: impl FnOnce(&LogicalMeasurementService) -> R,
) -> R {
    operation(&measurement_service())
}

/// Identity of the active font catalog and device scale for geometry reuse.
pub fn active_font_measurement_stamp() -> Option<MeasurementStamp> {
    with_active_font_measurement_service(|service| service.measurement_stamp())
}

pub(crate) fn font_measurement_stamp() -> MeasurementStamp {
    measurement_service().measurement_stamp()
}

/// 取出并消费 Scene 外测量入口的失败；
/// Scene 上下文写入自身共享图集／Host 错误槽，不使用此默认槽。
pub fn take_default_font_measurement_error() -> Option<FontLoadError> {
    default_measurement_service().take_error()
}

/// 估算文本尺寸：布局阶段只测量，不生成字形像素。
pub fn estimate_text_size(text: &str, font_size: f32) -> Vec2 {
    estimate_text_size_with_font(text, font_size, FontRole::Ui, None)
}

/// 按字素边界与二分查找将文本截断到 `max_width` 以内并附加 `ellipsis`。
pub fn ellipsize_to_width(
    text: &str,
    ellipsis: &str,
    max_width: f32,
    mut measure_width: impl FnMut(&str) -> f32,
) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    if !max_width.is_finite() || max_width <= 0.0 {
        return String::new();
    }
    if measure_width(text) <= max_width {
        return text.to_owned();
    }
    if measure_width(ellipsis) > max_width {
        return String::new();
    }
    let boundaries = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let mut low = 0;
    let mut high = boundaries.len() - 1;
    let mut candidate = String::with_capacity(text.len() + ellipsis.len());
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        candidate.clear();
        candidate.push_str(&text[..boundaries[mid]]);
        candidate.push_str(ellipsis);
        if measure_width(&candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    candidate.clear();
    candidate.push_str(&text[..boundaries[low]]);
    candidate.push_str(ellipsis);
    candidate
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

pub(crate) fn measure_with_request(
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

/// 共享且与原点无关的文本编辑几何。失败显式返回，并记录到活动 Host；
/// Scene 外则记录到默认测量服务。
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
