//! 系统设置中的外观主题缩略图选择卡片（默认 / 浅色 / 深色）。

use crate::global_preferences::Appearance;
use eui::{
    BoundedSemanticsWidget, CheckedState, CursorIcon, DeclarativeError, EventContext, FocusPolicy,
    FontRequest, FontRole, FontWeight, LayoutConstraints, LayoutParticipation, PointerButton,
    PointerEventKind, Renderer, SemanticsAction, SemanticsActionKind, SemanticsBudget,
    SemanticsRole, SemanticsSnapshotError, StrokeStyle, Theme, ThemePalette, UiAction,
    UiActionKind, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget,
    WidgetFactoryRegistry, WidgetId, WidgetInvalidation, WidgetLayoutCapability,
    WidgetLayoutDescriptor, WidgetPolicy, WidgetSemantics, WidgetSurface, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::any::Any;
use uuid::Uuid;

const PREVIEW_WIDTH: f32 = 88.0;
const PREVIEW_HEIGHT: f32 = 56.0;
const LABEL_GAP: f32 = 6.0;
const LABEL_HEIGHT: f32 = 18.0;
const CARD_SIZE: Vec2 = Vec2::new(PREVIEW_WIDTH, PREVIEW_HEIGHT + LABEL_GAP + LABEL_HEIGHT);
const PREVIEW_RADIUS: f32 = 8.0;

pub(super) struct AppearanceCard {
    id: WidgetId,
    appearance: Appearance,
    preview_palette: ThemePalette,
    active_palette: ThemePalette,
    focus_ring_width: f32,
    focus_ring_gap: f32,
    selected: bool,
    hovered: bool,
    pressed: bool,
    focused: bool,
    focus_visible: bool,
    bounds: Rect,
    dirty: bool,
}

impl AppearanceCard {
    pub(super) fn new(appearance: Appearance) -> Self {
        let active = Theme::default();
        Self {
            id: Uuid::new_v4(),
            appearance,
            preview_palette: appearance.theme().palette,
            active_palette: active.palette,
            focus_ring_width: active.metrics.focus_ring_width,
            focus_ring_gap: active.metrics.focus_ring_gap,
            selected: false,
            hovered: false,
            pressed: false,
            focused: false,
            focus_visible: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub(super) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
        registry.register("AppearanceCard", |element, _| {
            let key = element.attribute("variant").unwrap_or("default");
            let appearance = Appearance::from_key(key).ok_or_else(|| DeclarativeError::Build {
                tag: "AppearanceCard".into(),
                message: format!("unknown appearance variant '{key}'"),
            })?;
            Ok(Box::new(Self::new(appearance)))
        })?;
        registry.register_layout_descriptor(
            "AppearanceCard",
            WidgetLayoutDescriptor {
                capability: WidgetLayoutCapability::Slot,
                participation: Some(LayoutParticipation::Flow),
                ..Default::default()
            },
        )
    }

    #[cfg(test)]
    pub(super) fn is_selected(&self) -> bool {
        self.selected
    }

    pub(super) fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
            self.dirty = true;
        }
    }

    fn preview_rect(&self) -> Rect {
        let width = PREVIEW_WIDTH.min(self.bounds.width().max(0.0));
        let height = PREVIEW_HEIGHT.min(self.bounds.height().max(0.0));
        let x = self.bounds.min.x + (self.bounds.width() - width).max(0.0) * 0.5;
        let y = self.bounds.min.y;
        Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
    }

    fn contains(&self, point: Vec2) -> bool {
        self.bounds.width() > 0.0
            && self.bounds.height() > 0.0
            && point.x >= self.bounds.min.x
            && point.x <= self.bounds.max.x
            && point.y >= self.bounds.min.y
            && point.y <= self.bounds.max.y
    }
}

impl Widget for AppearanceCard {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                let inside = self.contains(pointer.position)
                    && !matches!(
                        pointer.kind,
                        PointerEventKind::Leave | PointerEventKind::Cancel
                    );
                if self.hovered != inside {
                    self.hovered = inside;
                    self.dirty = true;
                    ctx.request_paint();
                }
                ctx.set_cursor_icon(if inside {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                });
                if pointer.button != PointerButton::Primary {
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down if inside => {
                        self.pressed = true;
                        self.dirty = true;
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.request_paint();
                    }
                    PointerEventKind::Up => {
                        let activate = self.pressed && inside;
                        if self.pressed {
                            self.pressed = false;
                            self.dirty = true;
                            ctx.release_pointer();
                            ctx.request_paint();
                        }
                        if activate {
                            ctx.emit_action(UiActionKind::Activated);
                        }
                    }
                    PointerEventKind::Cancel => {
                        if self.pressed {
                            self.pressed = false;
                            self.dirty = true;
                            ctx.release_pointer();
                            ctx.request_paint();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Focus(focus) => {
                let (focused, visible) = match focus.kind {
                    UiFocusEventKind::In => (true, focus.origin == eui::FocusOrigin::Keyboard),
                    UiFocusEventKind::Out => {
                        if self.pressed {
                            self.pressed = false;
                            ctx.release_pointer();
                        }
                        (false, false)
                    }
                };
                if self.focused != focused || self.focus_visible != visible {
                    self.focused = focused;
                    self.focus_visible = visible;
                    self.dirty = true;
                    ctx.request_paint();
                }
            }
            UiEventKind::Key(key)
                if matches!(key.key, UiKey::Space | UiKey::Enter)
                    && (self.focused || ctx.is_focused() || ctx.is_semantic_activation()) =>
            {
                ctx.emit_action(UiActionKind::Activated);
                ctx.stop_propagation();
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        CARD_SIZE
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(CARD_SIZE)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let preview = self.preview_rect();
        if preview.width() <= 0.0 || preview.height() <= 0.0 {
            return;
        }
        let palette = self.preview_palette;
        let radii = CornerRadii::same(PREVIEW_RADIUS);

        // 键盘焦点外框
        if self.focus_visible && self.focus_ring_width > 0.0 {
            let outset = self.focus_ring_gap + self.focus_ring_width * 0.5;
            let focus_rect = Rect::from_min_max(
                preview.min - Vec2::splat(outset),
                preview.max + Vec2::splat(outset),
            );
            renderer.draw_rounded_rect_aa(
                focus_rect,
                CornerRadii::same(PREVIEW_RADIUS + outset),
                None,
                Some(StrokeStyle::new(
                    self.active_palette.accent,
                    self.focus_ring_width,
                )),
            );
        }

        // 1) 缩略图背景（画布底色）
        renderer.draw_rounded_rect_aa(preview, radii, Some(palette.canvas), None);

        // 2) 缩略图内部迷你工作台预览（裁剪在缩略图区域内）
        renderer.push_clip(preview);
        let p = preview.min;
        let w = preview.width();
        let h = preview.height();

        // 顶部细栏
        let header = Rect::from_min_max(p, Vec2::new(p.x + w, p.y + 11.0));
        renderer.draw_rect(header, Some(palette.surface), None);
        // 顶部左上圆点装饰
        let top_dot = Rect::from_min_max(p + Vec2::new(6.0, 3.5), p + Vec2::new(10.0, 7.5));
        renderer.draw_rounded_rect_aa(top_dot, CornerRadii::same(2.0), Some(palette.muted), None);

        // 左上浮动工具栏 + 强调色胶囊
        let bar_rect = Rect::from_min_max(
            p + Vec2::new(6.0, 14.0),
            p + Vec2::new((w * 0.62).min(56.0), 30.0),
        );
        renderer.draw_rounded_rect_aa(
            bar_rect,
            CornerRadii::same(4.0),
            Some(palette.elevated),
            Some(StrokeStyle::new(palette.border, 1.0)),
        );
        let pill_rect = Rect::from_min_max(
            bar_rect.min + Vec2::new(5.0, 5.0),
            bar_rect.max - Vec2::new(5.0, 5.0),
        );
        renderer.draw_rounded_rect_aa(
            pill_rect,
            CornerRadii::same(3.0),
            Some(palette.accent),
            None,
        );

        // 右下重叠窗口卡片 + 窗口三色圆点
        let card_rect = Rect::from_min_max(
            p + Vec2::new(w * 0.30, h * 0.57),
            p + Vec2::new(w - 3.0, h + 4.0),
        );
        renderer.draw_rounded_rect_aa(
            card_rect,
            CornerRadii::same(6.0),
            Some(palette.surface),
            Some(StrokeStyle::new(palette.border, 1.0)),
        );
        let dots = [
            Color32::from_rgb(0xff, 0x5f, 0x57),
            Color32::from_rgb(0xfe, 0xbc, 0x2e),
            Color32::from_rgb(0x28, 0xc8, 0x40),
        ];
        for (index, dot_color) in dots.into_iter().enumerate() {
            let cx = card_rect.min.x + 12.0 + index as f32 * 10.5;
            let cy = card_rect.min.y + 11.5;
            let dot = Rect::from_min_max(Vec2::new(cx - 3.0, cy - 3.0), Vec2::new(cx + 3.0, cy + 3.0));
            renderer.draw_rounded_rect_aa(dot, CornerRadii::same(3.0), Some(dot_color), None);
        }
        renderer.pop_clip();

        // 3) 缩略图边框（选中高亮 / 悬停 / 常规）
        let stroke = if self.selected {
            StrokeStyle::new(self.active_palette.accent, 2.5)
        } else if self.hovered {
            let [r, g, b, _] = self.active_palette.accent.to_rgba();
            StrokeStyle::new(Color32::from_rgba_unmultiplied(r, g, b, 175), 1.5)
        } else {
            StrokeStyle::new(self.active_palette.border, 1.0)
        };
        renderer.draw_rounded_rect_aa(preview, radii, None, Some(stroke));

        // 4) 居中标签文字（默认 / 浅色 / 深色）
        let label = self.appearance.label();
        let label_top = preview.max.y + LABEL_GAP;
        let label_color = if self.selected {
            self.active_palette.text
        } else {
            self.active_palette.muted
        };
        let font_request = FontRequest::role(FontRole::Ui).with_weight(if self.selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::REGULAR
        });
        let mut layout = renderer.layout_text_with_request(
            label,
            12.0,
            Vec2::new(self.bounds.min.x, label_top),
            None,
            &font_request,
        );
        let text_width = layout.bounds.width();
        let dx = self.bounds.min.x + (self.bounds.width() - text_width) * 0.5 - layout.bounds.min.x;
        for glyph in &mut layout.glyphs {
            glyph.rect.min.x += dx;
            glyph.rect.max.x += dx;
        }
        layout.origin.x += dx;
        layout.bounds.min.x += dx;
        layout.bounds.max.x += dx;
        let _ = renderer.draw_text_layout(&layout, label_color);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.active_palette = theme.palette;
        self.focus_ring_width = theme.metrics.focus_ring_width;
        self.focus_ring_gap = theme.metrics.focus_ring_gap;
        self.dirty = true;
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            enabled: true,
            layout_support: eui::layout::LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl BoundedSemanticsWidget for AppearanceCard {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Button,
            label: Some(self.appearance.label().to_owned()),
            checked: Some(if self.selected {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            actions: vec![SemanticsActionKind::Activate],
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Button,
            label: Some(budget.copy_text(self.appearance.label())?),
            checked: Some(if self.selected {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            actions: vec![SemanticsActionKind::Activate],
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !matches!(action, SemanticsAction::Activate) {
            return None;
        }
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Activated)))
    }
}

impl WidgetSurface for AppearanceCard {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}
