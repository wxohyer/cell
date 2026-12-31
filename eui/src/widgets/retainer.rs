//! 保留式面板：内容未变化时复用上一次生成的网格。

use std::cell::{Cell, RefCell};

use cell_graphics::UiMesh;
use math::{Rect, Vec2};
use uuid::Uuid;

use crate::renderer::Renderer;
use crate::widgets::widget::{
    BoundedSemanticsWidget, Widget, WidgetId, WidgetInvalidation, WidgetRef, tree_invalidation,
};

/// 子树绘制网格的刷新策略；缓存保存 CPU 绘制描述，不是离屏 GPU 纹理。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetainerUpdateMode {
    /// 每一帧都重新渲染内容。
    Always,
    /// 仅在自身或子控件标记为脏时重新渲染。
    WhenDirty,
    /// 每隔固定帧数重新渲染一次内容。
    Interval(u32),
}

/// Retainer 派生绘制缓存，持有捕获网格、图标准备戳和距刷新帧数，不拥有子树状态。
#[derive(Default)]
struct RetainerCache {
    icon_stamp: Option<crate::IconPaintStamp>,
    mesh: UiMesh,
    frames_since_redraw: u32,
}

/// 拥有单个保留子树及其 CPU 网格缓存的容器，按刷新策略复用绘制；子树仍负责自身交互状态。
pub struct RetainerPanel {
    id: WidgetId,
    content: WidgetRef,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
    clip_content: bool,
    update_mode: RetainerUpdateMode,
    cache: RefCell<RetainerCache>,
    cached_preferred_size: Cell<Vec2>,
    manual_invalidation: Cell<bool>,
    deferred_invalidation: Cell<WidgetInvalidation>,
    rendered_since_clean: Cell<bool>,
}

impl RetainerPanel {
    /// 接管内容子树，默认按脏状态刷新 CPU 网格并裁剪到容器边界。
    pub fn new(content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
            clip_content: true,
            update_mode: RetainerUpdateMode::WhenDirty,
            cache: RefCell::new(RetainerCache::default()),
            cached_preferred_size: Cell::new(Vec2::ZERO),
            manual_invalidation: Cell::new(false),
            deferred_invalidation: Cell::new(WidgetInvalidation::Clean),
            rendered_since_clean: Cell::new(false),
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// 取得内容可变引用并使尺寸缓存及 Layout 失效；适用于内容或子树可能变化的访问。
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        self.dirty = true;
        self.layout_dirty = true;
        self.cached_preferred_size.set(Vec2::ZERO);
        &mut self.content
    }

    /// 替换内容子树并丢弃旧网格与尺寸缓存，请求 Layout 及重绘。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.layout_dirty = true;
        self.cache.replace(RetainerCache::default());
        self.cached_preferred_size.set(Vec2::ZERO);
    }

    /// 查询缓存绘制是否裁剪到容器边界。
    pub fn clip_content(&self) -> bool {
        self.clip_content
    }

    /// 切换内容边界裁剪；变化只使绘制缓存失效，不改变内容尺寸。
    pub fn set_clip_content(&mut self, clip: bool) {
        if self.clip_content != clip {
            self.clip_content = clip;
            self.dirty = true;
        }
    }

    /// 返回当前网格刷新策略。
    pub fn update_mode(&self) -> RetainerUpdateMode {
        self.update_mode
    }

    /// 设置刷新策略，Interval 的帧间隔至少为 1；变化使绘制缓存失效。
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

    /// 显式作废当前缓存并请求 Layout；保留子树自身状态。
    pub fn invalidate(&mut self) {
        self.dirty = true;
        self.layout_dirty = true;
        self.cached_preferred_size.set(Vec2::ZERO);
        self.manual_invalidation.set(true);
    }

    // 刷新策略要求的帧推进不等于缓存失效；剔除时不要把 Interval 提前。
    fn own_invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty || self.manual_invalidation.get() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    /// 综合网格是否为空、内容脏状态、手动失效及刷新间隔，判断是否重捕获派生网格。
    fn should_redraw(&self, cache: &RetainerCache) -> bool {
        if cache.mesh.is_empty() {
            return true;
        }

        if self.own_invalidation().needs_paint()
            || self.deferred_invalidation.get().needs_paint()
            || tree_invalidation(self.content.as_ref()).needs_paint()
        {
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

    /// 在 Renderer 捕获区内绘制内容并返回 CPU 网格，按配置应用容器裁剪。
    fn redraw_content(&self, renderer: &mut Renderer) -> UiMesh {
        let capture = renderer.begin_capture();
        let pushed_clip = if self.clip_content {
            renderer.push_clip(self.bounds);
            true
        } else {
            false
        };
        renderer.without_surface_capture(|renderer| renderer.render_widget(self.content.as_ref()));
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
        if cached != Vec2::ZERO && !tree_invalidation(self.content.as_ref()).needs_layout() {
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
        if bounds_changed
            || self.layout_dirty
            || self.deferred_invalidation.get().needs_layout()
            || tree_invalidation(self.content.as_ref()).needs_layout()
        {
            // 即使外部尺寸未变，挂载或调整后代也必须重新排列。子布局可能就地清脏，
            // 所以在 arrange 前记住本边界还欠一次网格重捕获。
            self.bounds = new_bounds;
            self.dirty = true;
            self.cached_preferred_size.set(Vec2::ZERO);
            self.deferred_invalidation.set(WidgetInvalidation::Paint);
            self.content
                .arrange(Rect::from_min_max(origin, origin + max_size));
        }
        self.layout_dirty = false;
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
            self.deferred_invalidation.set(WidgetInvalidation::Clean);
        } else {
            cache.frames_since_redraw = cache.frames_since_redraw.saturating_add(1);
        }

        if !cache.mesh.is_empty() {
            renderer
                .draw_mesh(&cache.mesh)
                .expect("retainer validated before reuse");
        }
        // 嵌入预览先在源 Scene 清脏，再由宿主绘制。宿主可刷新网格，
        // 但不能替源 Scene 的下一轮 mark_clean 确认尚未发生的变化。
        self.rendered_since_clean
            .set(!renderer.is_painting_embedded_scene());
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let own = self.own_invalidation();
        match self.update_mode {
            RetainerUpdateMode::WhenDirty => own,
            RetainerUpdateMode::Always | RetainerUpdateMode::Interval(_) => {
                own.max(WidgetInvalidation::Paint)
            }
        }
    }

    fn mark_clean(&mut self) {
        if !self.rendered_since_clean.replace(false) {
            // 清理隐藏或剔除的子树前保留最强失效；恢复可见时再处理，不持续请求帧。
            let pending = self
                .deferred_invalidation
                .get()
                .max(self.own_invalidation())
                .max(tree_invalidation(self.content.as_ref()));
            self.deferred_invalidation.set(pending);
            if pending.needs_layout() {
                self.cached_preferred_size.set(Vec2::ZERO);
            }
        }
        self.dirty = false;
        self.layout_dirty = false;
        self.manual_invalidation.set(false);
        self.content.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: !matches!(self.update_mode, RetainerUpdateMode::WhenDirty),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for RetainerPanel {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

// 与 visit_children 共用唯一的活动子树。观察和路由不读取缓存网格，
// 也不经会无条件触发布局失效的 content_mut。
impl BoundedSemanticsWidget for RetainerPanel {
    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then_some(self.content.as_ref())
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        (index == 0).then_some(self.content.as_mut())
    }

    fn bounded_semantics_child_clip(&self, index: usize) -> Option<Rect> {
        (index == 0 && self.clip_content).then_some(self.bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_grid_repaints_theme_rows_and_selection_then_returns_to_idle() {
        use crate::{
            SizeBox, Theme, TreeGrid, TreeGridColumn, TreeGridRow, TreeGridRowId, TreeGridStyle,
        };

        let grid = TreeGrid::new(vec![TreeGridColumn::new("Name", 160.)]);
        let grid_id = grid.id();
        let wrapper = SizeBox::new().with_child(grid);
        let wrapper_id = wrapper.id();
        let mut scene = crate::UiScene::new(RetainerPanel::new(Box::new(wrapper)));
        let size = Vec2::new(260., 160.);
        let dark = scene.update(size, crate::UiInput::default());
        let dark_field = scene.theme().palette.field;
        assert!(dark.mesh.vertices.iter().any(|v| v.color == dark_field));
        assert!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .base_mesh_reused
        );

        scene.set_theme(Theme::light()).unwrap();
        let style = TreeGridStyle::from_theme(&scene.theme());
        assert_ne!(style.background, dark_field);
        assert_eq!(
            scene.with_widget(wrapper_id, Widget::invalidation),
            Some(WidgetInvalidation::Clean)
        );
        let light = scene.update(size, crate::UiInput::default());
        assert!(
            light
                .mesh
                .vertices
                .iter()
                .any(|v| v.color == style.background)
        );
        assert!(!light.mesh.vertices.iter().any(|v| v.color == dark_field));

        let row = TreeGridRowId::from_u128(1);
        scene
            .with_widget_mut_preserving_structure(grid_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_rows(vec![TreeGridRow::new(row, ["Speed"])])
                    .unwrap();
            })
            .unwrap();
        let added = scene.update(size, crate::UiInput::default());
        assert!(added.mesh.glyphs.len() > light.mesh.glyphs.len());
        assert!(
            !added
                .mesh
                .vertices
                .iter()
                .any(|v| v.color == style.selection)
        );
        scene
            .with_widget_mut_preserving_structure(grid_id, |widget| {
                assert!(
                    widget
                        .as_any_mut()
                        .downcast_mut::<TreeGrid>()
                        .unwrap()
                        .set_selected(Some(row))
                );
            })
            .unwrap();
        let selected = scene.update(size, crate::UiInput::default());
        assert_eq!(selected.timings.layout_passes, 0);
        assert!(
            selected
                .mesh
                .vertices
                .iter()
                .any(|v| v.color == style.selection)
        );
        let idle = scene.update(size, crate::UiInput::default());
        assert!(idle.timings.base_mesh_reused);
        assert!(!idle.mesh_changed);
        assert_eq!(idle.timings.layout_passes, 0);

        scene.set_theme(Theme::default()).unwrap();
        let dark_again = scene.update(size, crate::UiInput::default());
        assert!(
            dark_again
                .mesh
                .vertices
                .iter()
                .any(|v| v.color == dark_field)
        );
    }

    #[test]
    fn nested_resize_arranges_and_recaptures_even_when_layout_clears_child_dirty() {
        let layouts = Rc::new(Cell::new(0));
        let renders = Rc::new(Cell::new(0));
        let leaf = DummyWidget::new(
            Vec2::new(120., 20.),
            layouts.clone(),
            renders.clone(),
            Rc::new(Cell::new(false)),
        );
        let mut child = crate::SizeBox::new().with_child(leaf);
        child.set_padding(Vec2::ZERO);
        child.set_width(Some(40.));
        let id = child.id();
        let mut content = crate::SizeBox::new().with_child(child);
        content.set_padding(Vec2::ZERO);
        let mut scene = crate::UiScene::new(RetainerPanel::new(Box::new(content)));
        let size = Vec2::new(240., 120.);
        scene.update(size, crate::UiInput::default());
        let bounds = scene.root().bounds();
        assert_eq!(scene.root().preferred_size().x, 40.);
        let before = (layouts.get(), renders.get());
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<crate::SizeBox>()
                    .unwrap()
                    .set_width(Some(96.));
            })
            .unwrap();
        assert_eq!(scene.root().preferred_size().x, 96.);
        let changed = scene.update(size, crate::UiInput::default());
        assert_eq!(scene.root().bounds(), bounds);
        assert_eq!(scene.with_widget(id, Widget::bounds).unwrap().width(), 96.);
        assert!(layouts.get() > before.0);
        assert_eq!(renders.get(), before.1 + 1);
        assert!(changed.mesh.vertices.iter().any(|v| v.pos.x == 96.));
        assert!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .base_mesh_reused
        );
        assert_eq!(renders.get(), before.1 + 1);
    }

    #[test]
    fn delegated_host_paint_cannot_acknowledge_the_next_source_update() {
        use crate::{SizeBox, TreeGrid, TreeGridColumn, TreeGridRow, TreeGridRowId, TreeGridStyle};

        let row = TreeGridRowId::from_u128(1);
        let mut grid = TreeGrid::new(vec![TreeGridColumn::new("Name", 160.)]);
        grid.set_rows(vec![TreeGridRow::new(row, ["Speed"])])
            .unwrap();
        let grid_id = grid.id();
        let content = SizeBox::new().with_child(grid);
        let mut source = crate::UiScene::new(RetainerPanel::new(Box::new(content)));
        source.set_surface_paint_delegated(true);
        let selection = TreeGridStyle::from_theme(&source.theme()).selection;
        let size = Vec2::new(260., 160.);
        let mut font = FontAtlas::default();
        for selected in [false, true, false] {
            source
                .with_widget_mut_preserving_structure(grid_id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TreeGrid>()
                        .unwrap()
                        .set_selected(selected.then_some(row));
                })
                .unwrap();
            let frame = source.update_for_embedded_paint(size, crate::UiInput::default());
            assert!(frame.mesh.is_empty());
            let mut host = Renderer::new(&mut font, None);
            host.render_scene_root(&source);
            let mesh = host.into_mesh();
            assert_eq!(mesh.vertices.iter().any(|v| v.color == selection), selected);
        }
    }

    #[test]
    fn paint_policy_changes_refresh_mesh_without_layout_and_preserve_frame_modes() {
        let renders = Rc::new(Cell::new(0));
        let child = DummyWidget::new(
            Vec2::new(20., 20.),
            Rc::new(Cell::new(0)),
            renders.clone(),
            Rc::new(Cell::new(true)),
        );
        let retainer = RetainerPanel::new(Box::new(child));
        let id = retainer.id();
        let mut fixed = crate::SizeBox::new().with_child(retainer);
        fixed.set_width(Some(80.));
        fixed.set_height(Some(40.));
        let mut scene = crate::UiScene::new(fixed);
        let size = Vec2::new(200., 100.);
        let original = scene.update(size, crate::UiInput::default());
        let bounds = scene.with_widget(id, Widget::bounds).unwrap();
        let clip = original.mesh.vertices[0].clip_max;
        let before = renders.get();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<RetainerPanel>()
                .unwrap()
                .set_clip_content(false);
        });
        let unclipped = scene.update(size, crate::UiInput::default());
        assert_eq!(unclipped.timings.layout_passes, 0);
        assert!(!unclipped.timings.base_mesh_reused);
        assert_ne!(
            unclipped.mesh.vertices[0].clip_max, clip,
            "new clipping must reach actual mesh"
        );
        assert_eq!(renders.get(), before + 1);
        assert_eq!(scene.with_widget(id, Widget::bounds), Some(bounds));
        for (mode, active) in [
            (RetainerUpdateMode::Always, true),
            (RetainerUpdateMode::Interval(2), true),
            (RetainerUpdateMode::WhenDirty, false),
        ] {
            let before = renders.get();
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<RetainerPanel>()
                    .unwrap()
                    .set_update_mode(mode);
            });
            let frame = scene.update(size, crate::UiInput::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert_eq!(frame.animations_active, active);
            assert_eq!(scene.with_widget(id, |w| w.needs_frame()), Some(active));
            assert!(
                renders.get() > before,
                "policy change must refresh the cache"
            );
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let retainer = widget.as_any_mut().downcast_mut::<RetainerPanel>().unwrap();
            retainer.set_clip_content(false);
            retainer.set_update_mode(RetainerUpdateMode::WhenDirty);
        });
        let unchanged = scene.update(size, crate::UiInput::default());
        assert_eq!(unchanged.timings.layout_passes, 0);
        assert!(unchanged.timings.base_mesh_reused);
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<RetainerPanel>()
                .unwrap()
                .invalidate();
        });
        assert_eq!(
            scene.with_widget(id, Widget::invalidation),
            Some(crate::WidgetInvalidation::Layout)
        );
        assert!(
            scene
                .update(size, crate::UiInput::default())
                .timings
                .layout_passes
                > 0
        );
    }

    #[test]
    fn culled_cache_owes_paint_without_requesting_frames_and_refreshes_when_exposed() {
        let color = Color32::from_rgb(13, 227, 23);
        let mut label = crate::Label::new("retained label");
        label.style_mut().text_color = color;
        let retainer = RetainerPanel::new(Box::new(label));
        let retainer_id = retainer.id();
        let mut spacer = crate::SizeBox::new();
        spacer.set_height(Some(1000.));
        let mut rows = crate::VBox::new();
        rows.set_padding(Vec2::ZERO);
        rows.set_spacing(0.);
        rows.set_viewport_culling(true);
        rows.push(spacer);
        rows.push(retainer);
        let mut scroll = crate::widgets::ScrollView::with_content(Box::new(rows));
        scroll.set_padding(Vec2::ZERO);
        let scroll_id = scroll.id();
        let mut scene = crate::UiScene::new(scroll);
        let size = Vec2::new(240., 120.);
        scene.update(size, crate::UiInput::default());
        assert_eq!(
            scene.with_widget(retainer_id, Widget::invalidation),
            Some(crate::WidgetInvalidation::Clean)
        );
        assert_eq!(
            scene.with_widget(retainer_id, |w| w.needs_frame()),
            Some(false)
        );
        for _ in 0..8 {
            let idle = scene.update(size, crate::UiInput::default());
            assert!(!idle.mesh_changed);
            assert!(!idle.animations_active);
            assert_eq!(idle.timings.layout_passes, 0);
            assert!(!idle.mesh.glyphs.iter().any(|glyph| glyph.color == color));
        }
        // 进入 ScrollView 会正常触发滚动条淡入；待此可见反馈稳定后，
        // 再测量本应不产生变化的指针移动。
        let mut pointer = crate::PointerState {
            position: Vec2::new(10., 20.),
            pressed: false,
            released: false,
        };
        for _ in 0..20 {
            scene.update(
                size,
                crate::UiInput {
                    pointer: Some(pointer),
                    delta_seconds: 1. / 60.,
                    ..Default::default()
                },
            );
        }
        for step in 0..8 {
            pointer.position.x = 10. + step as f32;
            let frame = scene.update(
                size,
                crate::UiInput {
                    pointer: Some(pointer),
                    ..Default::default()
                },
            );
            eprintln!(
                "EUI_AUDIT culled_retainer_pointer_step={step} base_reused={} mesh_changed={}",
                frame.timings.base_mesh_reused, frame.mesh_changed
            );
            assert!(
                frame.timings.base_mesh_reused,
                "an offscreen cache debt must not rebuild visible content"
            );
            assert_eq!(frame.timings.layout_passes, 0);
        }
        scene.with_widget_mut_preserving_structure(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<crate::widgets::ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0., 1000.));
        });
        // 保持指针静止，只改变滚动位置。传入 None 会同时派发 Leave，触发滚动条淡出。
        let exposed = scene.update(
            size,
            crate::UiInput {
                pointer: Some(pointer),
                ..Default::default()
            },
        );
        assert_eq!(exposed.timings.layout_passes, 0);
        assert!(!exposed.animations_active);
        assert!(exposed.mesh.glyphs.iter().any(|glyph| glyph.color == color));
        assert_eq!(
            scene.with_widget(retainer_id, |w| w.needs_frame()),
            Some(false)
        );
        assert_eq!(
            scene.with_widget(retainer_id, Widget::invalidation),
            Some(crate::WidgetInvalidation::Clean)
        );
    }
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

        fn mark_clean(&mut self) {
            self.dirty.set(false);
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> WidgetInvalidation {
            if self.dirty.get() {
                WidgetInvalidation::Layout
            } else {
                WidgetInvalidation::Clean
            }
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
        // 未绘制的剔除帧不应把定时刷新误作内容失效。
        retainer.mark_clean();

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
