//! 空状态占位控件（`Empty`）：内置简约几何插画、标题、说明与可选操作子控件槽位。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{
    BoundedSemanticsWidget, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
    WidgetRef, WidgetSemantics, WidgetSurface,
};
use crate::{
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `Empty` 样式快照，默认跟随主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmptyStyle {
    pub icon_color: Color32,
    pub title_color: Color32,
    pub description_color: Color32,
    pub title_font_size: f32,
    pub description_font_size: f32,
    pub padding: Vec2,
    pub gap: f32,
}

impl EmptyStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        Self {
            icon_color: p.muted,
            title_color: p.text,
            description_color: p.muted,
            title_font_size: 14.0,
            description_font_size: 12.5,
            padding: Vec2::new(24.0, 28.0),
            gap: 8.0,
        }
    }
}

impl Default for EmptyStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 空状态占位控件；可包裹一个操作按钮等子控件。
pub struct Empty {
    id: WidgetId,
    bounds: Rect,
    title: String,
    description: Option<String>,
    child: Option<WidgetRef>,
    style: EmptyStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Empty {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title: title.into(),
            description: None,
            child: None,
            style: EmptyStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title != title {
            self.title = title;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn set_description(&mut self, description: Option<String>) {
        if self.description != description {
            self.description = description;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_child(&mut self, child: Option<WidgetRef>) {
        self.child = child;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn with_child(mut self, child: WidgetRef) -> Self {
        self.child = Some(child);
        self
    }

    pub fn style(&self) -> &EmptyStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut EmptyStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn content_size(&self) -> Vec2 {
        let est = |text: &str, fs: f32| -> f32 {
            text.chars()
                .map(|ch| if ch.is_ascii() { 0.62 } else { 1.05 })
                .sum::<f32>()
                * fs
        };
        let icon_h = 44.0;
        let title_w = est(&self.title, self.style.title_font_size);
        let desc_w = self
            .description
            .as_deref()
            .map_or(0.0, |d| est(d, self.style.description_font_size));
        let child_size = self
            .child
            .as_deref()
            .map_or(Vec2::ZERO, Widget::preferred_size);
        let width = title_w
            .max(desc_w)
            .max(child_size.x)
            .max(96.0)
            + self.style.padding.x * 2.0;
        let mut height = self.style.padding.y * 2.0 + icon_h + self.style.gap + self.style.title_font_size * 1.4;
        if self.description.as_deref().is_some_and(|d| !d.is_empty()) {
            height += self.style.gap * 0.6 + self.style.description_font_size * 1.4;
        }
        if self.child.is_some() {
            height += self.style.gap * 1.4 + child_size.y;
        }
        Vec2::new(width.ceil(), height.ceil())
    }

    fn arrange_child(&mut self) {
        let Some(child) = self.child.as_deref_mut() else {
            return;
        };
        let child_size = child.preferred_size();
        let mut y = self.bounds.min.y
            + self.style.padding.y
            + 44.0
            + self.style.gap
            + self.style.title_font_size * 1.4;
        if self.description.as_deref().is_some_and(|d| !d.is_empty()) {
            y += self.style.gap * 0.6 + self.style.description_font_size * 1.4;
        }
        y += self.style.gap * 1.4;
        let x = (self.bounds.min.x + self.bounds.max.x) * 0.5 - child_size.x * 0.5;
        let max_w = (self.bounds.width() - self.style.padding.x * 2.0).max(0.0);
        let avail = Vec2::new(
            child_size.x.min(max_w),
            (self.bounds.max.y - y).max(0.0).min(child_size.y),
        );
        child.layout(Vec2::new(x.max(self.bounds.min.x + self.style.padding.x), y), avail);
    }
}

impl Widget for Empty {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.content_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let content = self.content_size();
        let size = Vec2::new(
            content.x.min(max_size.x.max(0.0)),
            content.y.min(max_size.y.max(0.0)),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.arrange_child();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let cx = (self.bounds.min.x + self.bounds.max.x) * 0.5;
        let mut y = self.bounds.min.y + self.style.padding.y;

        // 简约托盘几何图标（不依赖外部 LFS 图标资源）
        let tray = Rect::from_min_max(Vec2::new(cx - 22.0, y + 10.0), Vec2::new(cx + 22.0, y + 36.0));
        renderer.draw_rounded_rect_aa(
            tray,
            CornerRadii::same(6.0),
            None,
            Some(StrokeStyle::new(self.style.icon_color, 1.5)),
        );
        let inner = Rect::from_min_max(Vec2::new(cx - 10.0, y + 20.0), Vec2::new(cx + 10.0, y + 22.0));
        renderer.draw_rounded_rect_aa(
            inner,
            CornerRadii::same(1.0),
            Some(self.style.icon_color),
            None,
        );
        y += 44.0 + self.style.gap;

        let est = |text: &str, fs: f32| -> f32 {
            text.chars()
                .map(|ch| if ch.is_ascii() { 0.62 } else { 1.05 })
                .sum::<f32>()
                * fs
        };
        let title_w = est(&self.title, self.style.title_font_size);
        renderer.draw_text(
            Vec2::new((cx - title_w * 0.5).max(self.bounds.min.x + 8.0), y),
            &self.title,
            self.style.title_color,
            self.style.title_font_size,
            None,
        );
        y += self.style.title_font_size * 1.4;

        if let Some(desc) = self.description.as_deref().filter(|d| !d.is_empty()) {
            y += self.style.gap * 0.6;
            let desc_w = est(desc, self.style.description_font_size);
            renderer.draw_text(
                Vec2::new((cx - desc_w * 0.5).max(self.bounds.min.x + 8.0), y),
                desc,
                self.style.description_color,
                self.style.description_font_size,
                None,
            );
        }

        if let Some(child) = &self.child {
            renderer.render_widget(child.as_ref());
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.child {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = &mut self.child {
            visitor(child.as_mut());
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let child_inv = self
            .child
            .as_deref()
            .map_or(WidgetInvalidation::Clean, Widget::invalidation);
        if self.layout_dirty || child_inv.needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || child_inv.needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = EmptyStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
        if let Some(child) = &mut self.child {
            child.apply_theme(theme);
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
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
}

impl WidgetSurface for Empty {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let size = self.content_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                size.x.min(input.constraints.max.x.max(0.0))
            } else {
                size.x
            },
            if input.constraints.max.y.is_finite() {
                size.y.min(input.constraints.max.y.max(0.0))
            } else {
                size.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.arrange_child();
    }
}

impl BoundedSemanticsWidget for Empty {
    fn semantics(&self) -> WidgetSemantics {
        let mut sem = WidgetSemantics::with_role(SemanticsRole::Group).with_label(&self.title);
        sem.description = self.description.clone();
        sem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, UiInput, UiScene};

    #[test]
    fn empty_state_lays_out_optional_action_child() {
        let btn = Button::new("新建项目");
        let btn_id = btn.id();
        let mut empty = Empty::new("暂无数据");
        empty.set_description(Some("点击下方按钮创建第一条记录".into()));
        empty.set_child(Some(Box::new(btn)));
        let mut scene = UiScene::new(empty);
        let frame = scene.update(Vec2::new(400.0, 240.0), UiInput::default());
        assert!(!frame.mesh.vertices.is_empty());
        let btn_bounds = scene.with_widget(btn_id, Widget::bounds).unwrap();
        assert!(btn_bounds.width() > 0.0 && btn_bounds.height() > 0.0);
    }
}
