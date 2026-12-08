//! 被动图像显示区域，进程内图像来源由渲染宿主提供。

use crate::widgets::widget::WidgetSurface;
use cell_graphics::paint_image::ExternalImageId;
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId};
use crate::{LayoutConstraints, Renderer, WidgetInvalidation, WidgetSemantics};

/// 将宿主图像拉伸至布局分配的矩形，不依赖图集或源像素尺寸。
///
/// 仅支持 Rust 构造：临时图像 ID 不能持久化到声明式文档。
/// 宿主负责图像注册、替换，以及内容改变时的重绘调度。
#[derive(Clone, Debug)]
pub struct ExternalImage {
    id: WidgetId,
    image_id: ExternalImageId,
    tint: Color32,
    desired_size: Option<Vec2>,
    alt: String,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl ExternalImage {
    /// 创建引用指定进程内宿主图像的被动显示控件，不拥有 GPU 图像。
    pub fn new(image_id: ExternalImageId) -> Self {
        Self {
            id: Uuid::new_v4(),
            image_id,
            tint: Color32::white(),
            desired_size: None,
            alt: String::new(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn image_id(&self) -> ExternalImageId {
        self.image_id
    }

    /// 静默切换宿主图像引用，仅在变化时请求绘制。
    pub fn set_image_id(&mut self, image_id: ExternalImageId) {
        if self.image_id != image_id {
            self.image_id = image_id;
            self.dirty = true;
        }
    }

    pub fn tint(&self) -> Color32 {
        self.tint
    }

    /// 静默设置图像乘色，仅在变化时请求绘制。
    pub fn set_tint(&mut self, tint: Color32) {
        if self.tint != tint {
            self.tint = tint;
            self.dirty = true;
        }
    }

    pub fn desired_size(&self) -> Option<Vec2> {
        self.desired_size
    }

    /// 设置期望布局尺寸；最终排列矩形仍由父布局决定。
    /// 未指定期望尺寸时，旧 `layout` 接口填满有限的可用空间。
    pub fn set_desired_size(&mut self, size: Option<Vec2>) {
        let size = size.map(finite_size);
        if self.desired_size != size {
            self.desired_size = size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn alt(&self) -> &str {
        &self.alt
    }

    /// 设置辅助技术描述，不改变图像内容与布局。
    pub fn set_alt(&mut self, alt: impl Into<String>) {
        let alt = alt.into();
        if self.alt != alt {
            self.alt = alt;
            self.dirty = true;
        }
    }
}

fn finite_size(size: Vec2) -> Vec2 {
    Vec2::new(
        if size.x.is_finite() {
            size.x.max(0.0)
        } else {
            0.0
        },
        if size.y.is_finite() {
            size.y.max(0.0)
        } else {
            0.0
        },
    )
}

impl Widget for ExternalImage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.desired_size.unwrap_or(Vec2::ZERO)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let available = finite_size(max_size);
        let size =
            LayoutConstraints::loose(available).constrain(self.desired_size.unwrap_or(available));
        self.arrange(Rect::from_min_max(origin, origin + size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_external_image(self.image_id, self.bounds, self.tint);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn handle_event(&mut self, _ctx: &mut crate::EventContext<'_>, _event: &crate::UiEvent) {}

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            hit_test_visible: false,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ExternalImage {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            label: (!self.alt.is_empty()).then(|| self.alt.clone()),
            read_only: true,
            ..WidgetSemantics::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for ExternalImage {

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange(rect);
        self.layout_dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
    use super::*;
    use cell_graphics::{
        UiMesh,
        paint_image::{EXTERNAL_IMAGE_MODE, PaintImage},
    };

    fn paint(widget: &ExternalImage) -> UiMesh {
        let mut font = crate::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        widget.render(&mut renderer);
        renderer.into_mesh()
    }

    #[test]
    fn slot_image_fills_the_slot_while_legacy_layout_keeps_desired_size() {
        let source = ExternalImageId::new();
        let mut image = ExternalImage::new(source);
        let desired = Vec2::new(32.0, 16.0);
        image.set_desired_size(Some(desired));
        image.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
        assert_eq!(image.bounds().size(), desired);
        let slot = Rect::from_min_max(Vec2::new(12.0, 20.0), Vec2::new(312.0, 220.0));
        image.arrange_in_slot(slot);
        assert_eq!(image.bounds(), slot);
        assert_eq!(image.preferred_size(), desired);
        assert_eq!(image.image_id(), source);
        let mesh = paint(&image);
        assert_eq!(mesh.vertices[0].pos, slot.min);
        assert_eq!(mesh.vertices[2].pos, slot.max);
        assert_eq!(image.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn arranged_geometry_changes_while_reusing_the_same_external_source() {
        let source = ExternalImageId::new();
        let mut widget = ExternalImage::new(source);
        let widget_id = widget.id();
        widget.set_desired_size(Some(Vec2::new(32.0, 16.0)));
        assert_eq!(
            widget.measure(LayoutConstraints::loose(Vec2::new(20.0, 40.0))),
            Vec2::new(20.0, 16.0)
        );
        let first_rect = Rect::from_min_max(Vec2::new(4.0, 8.0), Vec2::new(68.0, 56.0));
        widget.arrange(first_rect);
        assert_eq!(
            widget.bounds(),
            first_rect,
            "arrange must honor the parent's full rectangle"
        );
        let first = paint(&widget);
        widget.mark_clean();
        let second_rect = Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(180.0, 120.0));
        widget.arrange(second_rect);
        assert_eq!(widget.invalidation(), WidgetInvalidation::Paint);
        let second = paint(&widget);
        assert_eq!(widget.id(), widget_id);
        assert_eq!(widget.image_id(), source);
        for mesh in [&first, &second] {
            assert_eq!(mesh.indices.len(), 6);
            assert_eq!(mesh.vertices.len(), 4);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE)
            );
            assert!(
                matches!(mesh.paint_images.as_slice(), [PaintImage::External(id)] if *id == source)
            );
            assert!(
                mesh.image_mapping.is_none(),
                "external images do not require an atlas"
            );
        }
        assert_eq!(first.vertices[0].pos, first_rect.min);
        assert_eq!(first.vertices[2].pos, first_rect.max);
        assert_eq!(second.vertices[0].pos, second_rect.min);
        assert_eq!(second.vertices[2].pos, second_rect.max);
        assert_ne!(first.vertices, second.vertices);
    }

    #[test]
    fn unchanged_setters_remain_clean_and_visual_updates_do_not_request_layout() {
        let source = ExternalImageId::new();
        let mut widget = ExternalImage::new(source);
        widget.layout(Vec2::ZERO, Vec2::new(50.0, 25.0));
        widget.mark_clean();
        widget.set_image_id(source);
        widget.set_tint(Color32::white());
        widget.set_alt("");
        widget.set_desired_size(None);
        assert_eq!(widget.invalidation(), WidgetInvalidation::Clean);
        let next_source = ExternalImageId::new();
        widget.set_image_id(next_source);
        assert_eq!(widget.invalidation(), WidgetInvalidation::Paint);
        widget.mark_clean();
        let tint = Color32::from_rgba_unmultiplied(120, 180, 240, 128);
        widget.set_tint(tint);
        assert_eq!(widget.invalidation(), WidgetInvalidation::Paint);
        assert!(
            paint(&widget)
                .vertices
                .iter()
                .all(|vertex| vertex.color == tint)
        );
        widget.mark_clean();
        widget.set_alt("Live preview");
        assert_eq!(widget.invalidation(), WidgetInvalidation::Paint);
        assert_eq!(widget.semantics().label.as_deref(), Some("Live preview"));
        assert!(widget.semantics().read_only);
        assert!(widget.semantics().actions.is_empty());
        assert!(!widget.hit_test_visible());
        assert_eq!(widget.focus_policy(), crate::FocusPolicy::None);
        assert!(!widget.needs_frame());
        widget.mark_clean();
        widget.set_desired_size(Some(Vec2::new(80.0, 40.0)));
        assert_eq!(widget.invalidation(), WidgetInvalidation::Layout);
        assert_eq!(widget.preferred_size(), Vec2::new(80.0, 40.0));
    }

    #[test]
    fn empty_geometry_has_no_image_reference_and_invalid_desired_sizes_stay_finite() {
        let mut widget = ExternalImage::new(ExternalImageId::new());
        assert!(paint(&widget).paint_images.is_empty());
        widget.set_desired_size(Some(Vec2::new(f32::INFINITY, -1.0)));
        assert_eq!(widget.desired_size(), Some(Vec2::ZERO));
        widget.layout(Vec2::ZERO, Vec2::splat(100.0));
        assert_eq!(widget.bounds().size(), Vec2::ZERO);
        assert!(paint(&widget).is_empty());
        widget.set_desired_size(None);
        widget.layout(Vec2::new(2.0, 3.0), Vec2::new(50.0, 25.0));
        assert_eq!(widget.bounds().size(), Vec2::new(50.0, 25.0));
        assert_eq!(paint(&widget).paint_images.len(), 1);
    }
}
