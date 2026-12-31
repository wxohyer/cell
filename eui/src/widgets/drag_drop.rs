//! 通用拖放生命周期（`DragSession`）与纯交互语义的文件拖入区域（`FileDropZone`）。
//!
//! 仅管理拖动启动阈值、取消、释放及拖入高亮/语义反馈，不包含文件读取或平台 I/O。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::gesture::within_click_distance;
use super::pressable::{PressableResponse, PressableState};
use super::visual::{draw_focus_ring, multiply_alpha};
use super::widget::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, PointerEventKind, SemanticsRole, UiEvent,
    UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics,
    WidgetSurface,
};
use crate::{
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 通用拖动会话状态机。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DragSessionState<P> {
    #[default]
    Idle,
    Pending {
        payload: P,
        origin: Vec2,
        copy: bool,
    },
    Dragging {
        payload: P,
        origin: Vec2,
        position: Vec2,
        copy: bool,
    },
}

/// 拖动会话在一次指针事件后产生的语义结果。
#[derive(Clone, Debug, PartialEq)]
pub enum DragEvent<P> {
    None,
    Started {
        payload: P,
        origin: Vec2,
        position: Vec2,
        copy: bool,
    },
    Updated {
        position: Vec2,
        copy: bool,
    },
    Dropped {
        payload: P,
        position: Vec2,
        copy: bool,
    },
    Cancelled {
        payload: P,
    },
}

/// 与业务无关的拖动启动/更新/放下/取消状态机，复用 [`super::gesture`] 阈值。
#[derive(Clone, Debug, PartialEq)]
pub struct DragSession<P> {
    state: DragSessionState<P>,
    cancelled_until_release: bool,
}

impl<P> Default for DragSession<P> {
    fn default() -> Self {
        Self {
            state: DragSessionState::Idle,
            cancelled_until_release: false,
        }
    }
}

impl<P: Clone> DragSession<P> {
    /// 开始候选拖动；若已取消未松手或坐标非有限则返回 `false`。
    pub fn begin(&mut self, payload: P, origin: Vec2, copy: bool) -> bool {
        if self.cancelled_until_release
            || !matches!(self.state, DragSessionState::Idle)
            || !origin.x.is_finite()
            || !origin.y.is_finite()
        {
            return false;
        }
        self.state = DragSessionState::Pending {
            payload,
            origin,
            copy,
        };
        true
    }

    /// 指针移动更新：跨过 [`super::gesture::DRAG_THRESHOLD`] 后从 `Pending` 进入 `Dragging`。
    pub fn update(&mut self, position: Vec2, copy: bool) -> DragEvent<P> {
        if self.cancelled_until_release || !position.x.is_finite() || !position.y.is_finite() {
            return DragEvent::None;
        }
        match &mut self.state {
            DragSessionState::Idle => DragEvent::None,
            DragSessionState::Pending {
                payload,
                origin,
                copy: current_copy,
            } => {
                *current_copy = copy;
                if within_click_distance(*origin, position) {
                    return DragEvent::None;
                }
                let origin = *origin;
                let payload = payload.clone();
                self.state = DragSessionState::Dragging {
                    payload: payload.clone(),
                    origin,
                    position,
                    copy,
                };
                DragEvent::Started {
                    payload,
                    origin,
                    position,
                    copy,
                }
            }
            DragSessionState::Dragging {
                position: current,
                copy: current_copy,
                ..
            } => {
                if *current == position && *current_copy == copy {
                    return DragEvent::None;
                }
                *current = position;
                *current_copy = copy;
                DragEvent::Updated { position, copy }
            }
        }
    }

    /// 指针释放结束：仅在已进入 `Dragging` 时返回 `Dropped`，`Pending` 静默归零。
    pub fn finish(&mut self, position: Vec2) -> DragEvent<P> {
        self.cancelled_until_release = false;
        match std::mem::take(&mut self.state) {
            DragSessionState::Dragging {
                payload,
                position: last,
                copy,
                ..
            } => {
                let final_pos = if position.x.is_finite() && position.y.is_finite() {
                    position
                } else {
                    last
                };
                DragEvent::Dropped {
                    payload,
                    position: final_pos,
                    copy,
                }
            }
            DragSessionState::Pending { .. } | DragSessionState::Idle => DragEvent::None,
        }
    }

    /// 取消当前拖动；`wait_for_release` 为 `true` 时在松手前禁止重新启动。
    pub fn cancel(&mut self, wait_for_release: bool) -> DragEvent<P> {
        if wait_for_release {
            self.cancelled_until_release = true;
        }
        match std::mem::take(&mut self.state) {
            DragSessionState::Pending { payload, .. }
            | DragSessionState::Dragging { payload, .. } => DragEvent::Cancelled { payload },
            DragSessionState::Idle => DragEvent::None,
        }
    }

    /// 在 `Esc` 取消后的指针抬起边沿解除重启保护。
    pub fn release_cancelled_guard(&mut self) {
        self.cancelled_until_release = false;
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.state, DragSessionState::Idle)
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.state, DragSessionState::Dragging { .. })
    }

    pub fn state(&self) -> &DragSessionState<P> {
        &self.state
    }
}

/// 文件拖入区域的视觉与校验反馈状态。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DropZoneVisualState {
    #[default]
    Idle,
    HoverAccepted,
    HoverRejected,
}

/// `FileDropZone` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileDropZoneStyle {
    pub background: Color32,
    pub hover_background: Color32,
    pub accepted_background: Color32,
    pub rejected_background: Color32,
    pub border: Color32,
    pub accepted_border: Color32,
    pub rejected_border: Color32,
    pub text_color: Color32,
    pub hint_color: Color32,
    pub disabled_text_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub font_size: f32,
    pub hint_font_size: f32,
    pub min_size: Vec2,
    pub padding: Vec2,
}

impl FileDropZoneStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.surface,
            hover_background: p.field,
            accepted_background: multiply_alpha(p.accent, 0.12),
            rejected_background: multiply_alpha(p.danger, 0.12),
            border: p.border,
            accepted_border: p.accent,
            rejected_border: p.danger,
            text_color: p.text,
            hint_color: p.muted,
            disabled_text_color: multiply_alpha(p.muted, 0.55),
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            border_width: 1.5,
            corner_radius: m.overlay_corner_radius,
            font_size: 14.0,
            hint_font_size: 12.0,
            min_size: Vec2::new(220.0, 96.0),
            padding: Vec2::new(16.0, 14.0),
        }
    }
}

impl Default for FileDropZoneStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 纯交互语义的文件拖入区域控件（不包含文件 I/O）。
///
/// 宿主可将原生拖放悬停/离开事件映射为 [`Self::set_drop_state`]，
/// 或在用户点击 / `Enter` / `Space` 激活时弹出系统文件选择框。
pub struct FileDropZone {
    id: WidgetId,
    bounds: Rect,
    label: String,
    hint: Option<String>,
    accepted_extensions: Vec<String>,
    drop_state: DropZoneVisualState,
    enabled: bool,
    pressable: PressableState,
    style: FileDropZoneStyle,
    theme_managed: bool,
    dirty: bool,
}

impl FileDropZone {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            label: label.into(),
            hint: None,
            accepted_extensions: Vec::new(),
            drop_state: DropZoneVisualState::Idle,
            enabled: true,
            pressable: PressableState::default(),
            style: FileDropZoneStyle::default(),
            theme_managed: true,
            dirty: true,
        }
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let next = label.into();
        if self.label != next {
            self.label = next;
            self.dirty = true;
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn set_hint(&mut self, hint: Option<String>) {
        if self.hint != hint {
            self.hint = hint;
            self.dirty = true;
        }
    }

    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.drop_state = DropZoneVisualState::Idle;
                self.pressable.reset();
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn drop_state(&self) -> DropZoneVisualState {
        self.drop_state
    }

    pub fn set_drop_state(&mut self, state: DropZoneVisualState) {
        let next = if self.enabled {
            state
        } else {
            DropZoneVisualState::Idle
        };
        if self.drop_state != next {
            self.drop_state = next;
            self.dirty = true;
        }
    }

    /// 设置允许的文件扩展名（不区分大小写，自动去除前导 `.`）；空列表表示接受任意文件。
    pub fn set_accepted_extensions(&mut self, extensions: Vec<String>) {
        self.accepted_extensions = extensions
            .into_iter()
            .map(|ext| ext.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|ext| !ext.is_empty())
            .collect();
    }

    /// 校验单个文件名是否符合扩展名白名单（纯字符串判断，不访问文件系统）。
    pub fn accepts_extension(&self, filename: &str) -> bool {
        if self.accepted_extensions.is_empty() {
            return true;
        }
        let Some((_, ext)) = filename.rsplit_once('.') else {
            return false;
        };
        let normalized = ext.to_ascii_lowercase();
        self.accepted_extensions
            .iter()
            .any(|allowed| allowed == &normalized)
    }

    /// 校验一批文件名是否全部可接受（空列表返回 `false`）。
    pub fn accepts_filenames(&self, filenames: &[&str]) -> bool {
        !filenames.is_empty() && filenames.iter().all(|name| self.accepts_extension(name))
    }

    pub fn style(&self) -> &FileDropZoneStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut FileDropZoneStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }
}

impl Widget for FileDropZone {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if !self.enabled {
            if let UiEventKind::Pointer(pointer) = &event.kind
                && !matches!(pointer.kind, PointerEventKind::Leave | PointerEventKind::Cancel)
            {
                ctx.set_cursor_icon(crate::CursorIcon::NotAllowed);
            }
            return;
        }
        let response = self
            .pressable
            .handle_event(self.bounds, self.enabled, ctx, event);
        if self.pressable.hovered() {
            ctx.set_cursor_icon(crate::CursorIcon::Pointer);
        } else if let UiEventKind::Pointer(pointer) = &event.kind
            && matches!(pointer.kind, PointerEventKind::Leave | PointerEventKind::Cancel)
        {
            ctx.set_cursor_icon(crate::CursorIcon::Default);
        }
        if response == PressableResponse::Activated {
            ctx.emit_action(crate::UiActionKind::Activated);
            ctx.stop_propagation();
        }
        if response != PressableResponse::None {
            self.dirty = true;
            ctx.request_paint();
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.min_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            self.style.min_size.x
        };
        let height = self.style.min_size.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            self.style.min_size.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let (bg, border) = match self.drop_state {
            DropZoneVisualState::HoverAccepted => (
                self.style.accepted_background,
                self.style.accepted_border,
            ),
            DropZoneVisualState::HoverRejected => (
                self.style.rejected_background,
                self.style.rejected_border,
            ),
            DropZoneVisualState::Idle => {
                let bg = if self.enabled && self.pressable.hovered() {
                    self.style.hover_background
                } else {
                    self.style.background
                };
                (bg, self.style.border)
            }
        };
        let radii = CornerRadii::same(self.style.corner_radius);
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(bg),
            Some(StrokeStyle::new(border, self.style.border_width)),
        );
        if self.enabled && self.pressable.focus_visible() {
            draw_focus_ring(
                renderer,
                self.bounds,
                radii,
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                self.style.focus_ring_gap,
                1.0,
            );
        }
        let label_color = if self.enabled {
            self.style.text_color
        } else {
            self.style.disabled_text_color
        };
        let center_y = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let has_hint = self.hint.as_deref().is_some_and(|s| !s.is_empty());
        let label_y = if has_hint {
            center_y - self.style.font_size * 0.9
        } else {
            center_y - self.style.font_size * 0.5
        };
        let label_layout = renderer.layout_text(&self.label, self.style.font_size, Vec2::ZERO, None);
        let label_x = (self.bounds.min.x + self.bounds.max.x - label_layout.bounds.width()) * 0.5;
        renderer.draw_text(
            Vec2::new(label_x.max(self.bounds.min.x + self.style.padding.x), label_y),
            &self.label,
            label_color,
            self.style.font_size,
            None,
        );
        if let Some(hint) = self.hint.as_deref().filter(|s| !s.is_empty()) {
            let hint_layout = renderer.layout_text(hint, self.style.hint_font_size, Vec2::ZERO, None);
            let hint_x = (self.bounds.min.x + self.bounds.max.x - hint_layout.bounds.width()) * 0.5;
            renderer.draw_text(
                Vec2::new(
                    hint_x.max(self.bounds.min.x + self.style.padding.x),
                    center_y + 4.0,
                ),
                hint,
                if self.enabled {
                    self.style.hint_color
                } else {
                    self.style.disabled_text_color
                },
                self.style.hint_font_size,
                None,
            );
        }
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
        if self.theme_managed {
            let next = FileDropZoneStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.enabled {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.enabled,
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

impl WidgetSurface for FileDropZone {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                self.style.min_size.x.min(input.constraints.max.x.max(0.0))
            } else {
                self.style.min_size.x
            },
            if input.constraints.max.y.is_finite() {
                self.style.min_size.y.min(input.constraints.max.y.max(0.0))
            } else {
                self.style.min_size.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for FileDropZone {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Button,
            label: Some(budget.copy_text(&self.label)?),
            description: budget.copy_optional_text(self.hint.as_deref())?,
            invalid: self.drop_state == DropZoneVisualState::HoverRejected,
            actions: if self.enabled {
                vec![crate::SemanticsActionKind::Activate]
            } else {
                Vec::new()
            },
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiActionKind, UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    #[test]
    fn drag_session_respects_threshold_copy_flag_and_final_drop_position() {
        let mut session = DragSession::default();
        assert!(!session.begin("bad", Vec2::new(f32::NAN, 0.0), false));
        assert!(session.begin("item-1", Vec2::new(10.0, 10.0), false));
        assert!(session.is_active());
        assert!(!session.is_dragging());
        assert_eq!(
            session.update(Vec2::new(12.0, 11.0), false),
            DragEvent::None
        );
        assert_eq!(
            session.update(Vec2::new(20.0, 10.0), true),
            DragEvent::Started {
                payload: "item-1",
                origin: Vec2::new(10.0, 10.0),
                position: Vec2::new(20.0, 10.0),
                copy: true,
            }
        );
        assert!(session.is_dragging());
        assert_eq!(
            session.update(Vec2::new(40.0, 30.0), true),
            DragEvent::Updated {
                position: Vec2::new(40.0, 30.0),
                copy: true,
            }
        );
        assert_eq!(
            session.finish(Vec2::new(42.0, 35.0)),
            DragEvent::Dropped {
                payload: "item-1",
                position: Vec2::new(42.0, 35.0),
                copy: true,
            }
        );
        assert!(!session.is_active());
    }

    #[test]
    fn drag_session_cancel_blocks_restart_until_release() {
        let mut session = DragSession::default();
        assert!(session.begin("a", Vec2::ZERO, false));
        assert_eq!(session.cancel(true), DragEvent::Cancelled { payload: "a" });
        assert!(!session.begin("b", Vec2::ZERO, false));
        assert_eq!(session.update(Vec2::new(20.0, 0.0), false), DragEvent::None);
        session.release_cancelled_guard();
        assert!(session.begin("b", Vec2::ZERO, false));
        assert_eq!(session.finish(Vec2::new(1.0, 0.0)), DragEvent::None);
    }

    #[test]
    fn file_drop_zone_filters_extensions_and_exposes_visual_and_semantic_states() {
        let mut zone = FileDropZone::new("拖入资源文件");
        zone.set_hint(Some("支持 PNG / GLB".into()));
        zone.set_accepted_extensions(vec![".PNG".into(), "glb".into()]);
        assert!(zone.accepts_extension("hero.png"));
        assert!(zone.accepts_filenames(&["hero.png", "scene.GLB"]));
        assert!(!zone.accepts_filenames(&["hero.png", "notes.txt"]));
        assert!(!zone.accepts_filenames(&[]));
        zone.set_drop_state(DropZoneVisualState::HoverRejected);
        assert!(zone.semantics().invalid);
        zone.set_enabled(false);
        assert_eq!(zone.drop_state(), DropZoneVisualState::Idle);
        assert!(!zone.semantics().invalid);
        assert!(zone.semantics().actions.is_empty());
    }

    #[test]
    fn file_drop_zone_activates_on_click_and_keyboard_when_enabled() {
        let zone = FileDropZone::new("拖入文件");
        let id = zone.id();
        let mut runtime = UiRuntime::new(UiScene::new(zone));
        runtime.update(Vec2::new(300.0, 140.0));
        runtime.pointer_moved(Vec2::new(50.0, 40.0));
        runtime.pointer_pressed();
        runtime.pointer_released();
        let click = runtime.update(Vec2::new(300.0, 140.0));
        assert!(
            click
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Activated)
        );
        let mut input = UiInputCollector::default();
        input.key_input(UiInputKey::Enter, true, false);
        input.key_input(UiInputKey::Enter, false, false);
        let key_frame =
            runtime.update_with_input(Vec2::new(300.0, 140.0), &input.next_frame_with_delta(None, 0.0));
        assert_eq!(
            key_frame
                .actions
                .iter()
                .filter(|a| a.source == id && a.kind == UiActionKind::Activated)
                .count(),
            1
        );
    }
}
