//! 保留式面板：内容未变化时复用上一次生成的网格。

use std::cell::{Cell, RefCell};

use cell_graphics::UiMesh;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::renderer::Renderer;
use crate::widgets::widget::{Widget, WidgetId, WidgetRef};

/// Retainer 面板会将子控件绘制到离屏网格并重复使用，避免每帧重绘复杂内容。
/// 灵感来自虚幻引擎 UMG 的 Retainer Panel，可配置刷新策略以按需更新。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetainerUpdateMode {
    /// 每一帧都重新渲染内容。
    Always,
    /// 仅在自身或子控件标记为脏时重新渲染。
    WhenDirty,
    /// 每隔固定帧数重新渲染一次内容。
    Interval(u32),
}

#[derive(Default)]
struct RetainerCache {
    icon_stamp: Option<crate::IconPaintStamp>,
    mesh: UiMesh,
    frames_since_redraw: u32,
}

/// 使用离屏缓存的容器控件，可减少复杂子树的重复绘制。
pub struct RetainerPanel {
    id: WidgetId,
    content: WidgetRef,
    bounds: Rect,
    dirty: bool,
    clip_content: bool,
    update_mode: RetainerUpdateMode,
    cache: RefCell<RetainerCache>,
    cached_preferred_size: Cell<Vec2>,
    manual_invalidation: Cell<bool>,
}

impl RetainerPanel {
    pub fn new(content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            clip_content: true,
            update_mode: RetainerUpdateMode::WhenDirty,
            cache: RefCell::new(RetainerCache::default()),
            cached_preferred_size: Cell::new(Vec2::ZERO),
            manual_invalidation: Cell::new(false),
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    pub fn content_mut(&mut self) -> &mut WidgetRef {
        self.dirty = true;
        self.cached_preferred_size.set(Vec2::ZERO);
        &mut self.content
    }

    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.cache.replace(RetainerCache::default());
        self.cached_preferred_size.set(Vec2::ZERO);
    }

    pub fn clip_content(&self) -> bool {
        self.clip_content
    }

    pub fn set_clip_content(&mut self, clip: bool) {
        if self.clip_content != clip {
            self.clip_content = clip;
            self.dirty = true;
        }
    }

    pub fn update_mode(&self) -> RetainerUpdateMode {
        self.update_mode
    }

    pub fn set_update_mode(&mut self, mode: RetainerUpdateMode) {
        let normalized = match mode {
            RetainerUpdateMode::Interval(frames) => RetainerUpdateMode::Interval(frames.max(1)),
            other => other,
        };
        if self.update_mode != normalized {
            self.update_mode = normalized;
            self.dirty = true;
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
        self.manual_invalidation.set(true);
    }

    fn should_redraw(&self, cache: &RetainerCache) -> bool {
        if cache.mesh.is_empty() {
            return true;
        }

        if self.dirty || self.content.is_dirty() || self.manual_invalidation.get() {
            return true;
        }

        match self.update_mode {
            RetainerUpdateMode::Always => true,
            RetainerUpdateMode::WhenDirty => false,
            RetainerUpdateMode::Interval(interval) => {
                cache.frames_since_redraw.saturating_add(1) >= interval.max(1)
            }
        }
    }

    fn redraw_content(&self, renderer: &mut Renderer) -> UiMesh {
        let capture = renderer.begin_capture();
        let pushed_clip = if self.clip_content {
            renderer.push_clip(self.bounds);
            true
        } else {
            false
        };
        self.content.render(renderer);
        if pushed_clip {
            renderer.pop_clip();
        }
        renderer.end_capture(capture)
    }
}

impl Widget for RetainerPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let cached = self.cached_preferred_size.get();
        if cached != Vec2::ZERO && !self.content.is_dirty() {
            return cached;
        }
        let preferred = self.content.preferred_size();
        self.cached_preferred_size.set(preferred);
        preferred
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );
        let bounds_changed = new_bounds.min != self.bounds.min || new_bounds.max != self.bounds.max;
        if bounds_changed {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        if bounds_changed || self.content.is_dirty() {
            self.content
                .arrange(Rect::from_min_max(origin, origin + max_size));
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if renderer.is_recording_widgets() {
            let pushed_clip = if self.clip_content {
                renderer.push_clip(self.bounds);
                true
            } else {
                false
            };
            renderer.render_widget(self.content.as_ref());
            if pushed_clip {
                renderer.pop_clip();
            }
            return;
        }
        let mut cache = self.cache.borrow_mut();
        let needs_redraw = self.should_redraw(&cache)
            || !renderer.mesh_is_reusable(&cache.mesh)
            || cache.icon_stamp != renderer.icon_paint_stamp();

        if needs_redraw {
            let mesh = self.redraw_content(renderer);
            cache.mesh = mesh;
            cache.icon_stamp = renderer.icon_paint_stamp();
            cache.frames_since_redraw = 0;
            self.manual_invalidation.set(false);
        } else {
            cache.frames_since_redraw = cache.frames_since_redraw.saturating_add(1);
        }

        if !cache.mesh.is_empty() {
            renderer
                .draw_mesh(&cache.mesh)
                .expect("retainer validated before reuse");
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.content.is_dirty()
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty || self.manual_invalidation.get() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if matches!(
            self.update_mode,
            RetainerUpdateMode::Always | RetainerUpdateMode::Interval(_)
        ) {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.manual_invalidation.set(false);
        self.content.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn needs_frame(&self) -> bool {
        !matches!(self.update_mode, RetainerUpdateMode::WhenDirty)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;

    use math::Color32;
    use std::rc::Rc;

    struct DummyWidget {
        id: WidgetId,
        preferred: Vec2,
        bounds: Cell<Rect>,
        layout_calls: Rc<Cell<u32>>,
        render_calls: Rc<Cell<u32>>,
        dirty: Rc<Cell<bool>>,
    }

    impl DummyWidget {
        fn new(
            preferred: Vec2,
            layout_calls: Rc<Cell<u32>>,
            render_calls: Rc<Cell<u32>>,
            dirty: Rc<Cell<bool>>,
        ) -> Self {
            Self {
                id: Uuid::new_v4(),
                preferred,
                bounds: Cell::new(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)),
                layout_calls,
                render_calls,
                dirty,
            }
        }
    }

    impl Widget for DummyWidget {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            self.preferred
        }

        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.layout_calls
                .set(self.layout_calls.get().saturating_add(1));
            self.bounds.set(Rect::from_min_max(
                origin,
                Vec2::new(origin.x + size.x, origin.y + size.y),
            ));
        }

        fn bounds(&self) -> Rect {
            self.bounds.get()
        }

        fn render(&self, renderer: &mut Renderer) {
            self.render_calls
                .set(self.render_calls.get().saturating_add(1));
            let bounds = self.bounds.get();
            renderer.draw_rect(bounds, Some(Color32::from_rgb(255, 255, 255)), None);
        }

        fn is_dirty(&self) -> bool {
            self.dirty.get()
        }

        fn mark_clean(&mut self) {
            self.dirty.set(false);
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn retainer_caches_render_until_invalidated() {
        let render_calls = Rc::new(Cell::new(0));
        let layout_calls = Rc::new(Cell::new(0));
        let dirty_flag = Rc::new(Cell::new(true));
        let child = DummyWidget::new(
            Vec2::new(50.0, 50.0),
            layout_calls.clone(),
            render_calls.clone(),
            dirty_flag.clone(),
        );
        let mut retainer = RetainerPanel::new(Box::new(child));
        retainer.layout(Vec2::ZERO, Vec2::new(100.0, 100.0));

        let mut font = FontAtlas::default();
        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert!(!mesh.vertices.is_empty());
        }
        assert_eq!(render_calls.get(), 1);
        retainer.mark_clean();
        dirty_flag.set(false);
        retainer.layout(Vec2::ZERO, Vec2::new(100.0, 100.0));
        assert_eq!(layout_calls.get(), 1);

        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            let mesh = renderer.into_mesh();
            assert!(!mesh.vertices.is_empty());
        }
        assert_eq!(render_calls.get(), 1);

        dirty_flag.set(true);
        retainer.invalidate();
        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            renderer.into_mesh();
        }
        assert_eq!(render_calls.get(), 2);
    }

    #[test]
    fn interval_update_triggers_periodically() {
        let render_calls = Rc::new(Cell::new(0));
        let layout_calls = Rc::new(Cell::new(0));
        let dirty_flag = Rc::new(Cell::new(true));
        let child = DummyWidget::new(
            Vec2::new(20.0, 20.0),
            layout_calls,
            render_calls.clone(),
            dirty_flag.clone(),
        );
        let mut retainer = RetainerPanel::new(Box::new(child));
        retainer.set_update_mode(RetainerUpdateMode::Interval(2));
        retainer.layout(Vec2::ZERO, Vec2::new(40.0, 40.0));

        let mut font = FontAtlas::default();
        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            renderer.into_mesh();
        }
        retainer.mark_clean();
        dirty_flag.set(false);
        assert_eq!(render_calls.get(), 1);

        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            renderer.into_mesh();
        }
        assert_eq!(render_calls.get(), 1);

        {
            let mut renderer = Renderer::new(&mut font, None);
            retainer.render(&mut renderer);
            renderer.into_mesh();
        }
        assert_eq!(render_calls.get(), 2);
    }
}
