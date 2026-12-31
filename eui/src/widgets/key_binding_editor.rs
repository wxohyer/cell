//! 快捷键录入框控件（`KeyBindingEditor`）：点击进入监听态、实时键帽渲染、冲突提示、`Esc` 取消、`Backspace` 清空。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    kbd::{KbdStyle, draw_keycap},
    visual::{draw_focus_ring, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
        SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget,
        WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
        estimate_text_size,
    },
};
use crate::{
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `KeyBindingEditor` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyBindingEditorStyle {
    pub background: Color32,
    pub recording_background: Color32,
    pub border_color: Color32,
    pub recording_border_color: Color32,
    pub conflict_border_color: Color32,
    pub text_color: Color32,
    pub muted_color: Color32,
    pub conflict_text_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub kbd: KbdStyle,
    pub height: f32,
    pub width: f32,
    pub padding_x: f32,
    pub corner_radius: f32,
    pub font_size: f32,
}

impl KeyBindingEditorStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        Self {
            background: p.field,
            recording_background: multiply_alpha(p.accent, 0.10),
            border_color: p.border,
            recording_border_color: p.accent,
            conflict_border_color: p.danger,
            text_color: p.text,
            muted_color: p.muted,
            conflict_text_color: p.danger,
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            kbd: KbdStyle::from_theme(theme),
            height: m.control_height.clamp(28.0, 36.0),
            width: 210.0,
            padding_x: 10.0,
            corner_radius: m.corner_radius,
            font_size: 12.5,
        }
    }
}

impl Default for KeyBindingEditorStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 快捷键录入框控件。
pub struct KeyBindingEditor {
    id: WidgetId,
    keys: Vec<String>,
    conflict: Option<String>,
    recording: bool,
    enabled: bool,
    focused: bool,
    focus_visible: bool,
    style: KeyBindingEditorStyle,
    theme_managed: bool,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl KeyBindingEditor {
    pub fn new<I, S>(keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            id: Uuid::new_v4(),
            keys: keys.into_iter().map(Into::into).collect(),
            conflict: None,
            recording: false,
            enabled: true,
            focused: false,
            focus_visible: false,
            style: KeyBindingEditorStyle::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn empty() -> Self {
        Self::new(std::iter::empty::<&str>())
    }

    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    pub fn binding_text(&self) -> String {
        self.keys.join("+")
    }

    pub fn set_keys(&mut self, keys: Vec<String>) {
        if self.keys != keys {
            self.keys = keys;
            self.dirty = true;
        }
    }

    pub fn conflict(&self) -> Option<&str> {
        self.conflict.as_deref()
    }

    pub fn set_conflict(&mut self, conflict: Option<String>) {
        if self.conflict != conflict {
            self.conflict = conflict;
            self.dirty = true;
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.recording = false;
                self.focused = false;
                self.focus_visible = false;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &KeyBindingEditorStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut KeyBindingEditorStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }
}

fn format_input_key(key: &input::UiInputKey) -> Option<String> {
    use input::UiInputKey;
    let label = match key {
        UiInputKey::Character(s) => s.to_uppercase(),
        UiInputKey::Enter => "Enter".into(),
        UiInputKey::Space => "Space".into(),
        UiInputKey::Tab => "Tab".into(),
        UiInputKey::F2 => "F2".into(),
        UiInputKey::ArrowUp => "↑".into(),
        UiInputKey::ArrowDown => "↓".into(),
        UiInputKey::ArrowLeft => "←".into(),
        UiInputKey::ArrowRight => "→".into(),
        UiInputKey::Home => "Home".into(),
        UiInputKey::End => "End".into(),
        UiInputKey::PageUp => "PgUp".into(),
        UiInputKey::PageDown => "PgDn".into(),
        UiInputKey::Escape | UiInputKey::Backspace | UiInputKey::Delete => return None,
    };
    Some(label)
}

impl Widget for KeyBindingEditor {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.focus_visible = self.focused && ctx.is_focus_visible();
                if !self.focused && self.recording {
                    self.recording = false;
                    ctx.emit_action(UiActionKind::EditCancelled);
                }
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == PointerButton::Primary
                    && rect_contains(self.bounds, pointer.position)
                {
                    ctx.request_focus();
                    if !self.recording {
                        self.recording = true;
                        ctx.emit_action(UiActionKind::EditStarted);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                } else if matches!(pointer.kind, PointerEventKind::Enter | PointerEventKind::Move)
                    && rect_contains(self.bounds, pointer.position)
                {
                    ctx.set_cursor_icon(crate::CursorIcon::Pointer);
                }
            }
            UiEventKind::KeyState {
                key,
                pressed: true,
                repeat: false,
                modifiers,
            } if ctx.is_focused() && self.recording => {
                if let Some(key_name) = format_input_key(key) {
                    let mut combo = Vec::new();
                    if modifiers.control {
                        combo.push("Ctrl".into());
                    }
                    if modifiers.command {
                        combo.push("⌘".into());
                    }
                    if modifiers.alt {
                        combo.push("⌥".into());
                    }
                    if modifiers.shift {
                        combo.push("⇧".into());
                    }
                    combo.push(key_name);
                    self.recording = false;
                    let changed = self.keys != combo;
                    self.keys = combo;
                    let text = self.binding_text();
                    if changed {
                        ctx.emit_action_value(
                            UiActionKind::ValueChanged,
                            UiActionValue::Text(text.clone()),
                        );
                    }
                    ctx.emit_action_value(
                        UiActionKind::EditConfirmed,
                        UiActionValue::Text(text),
                    );
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if !self.recording {
                    match key.key {
                        UiKey::Enter | UiKey::Space => {
                            self.recording = true;
                            ctx.emit_action(UiActionKind::EditStarted);
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        UiKey::Backspace | UiKey::Delete => {
                            if !self.keys.is_empty() {
                                self.keys.clear();
                                self.dirty = true;
                                ctx.emit_action(UiActionKind::Cleared);
                                ctx.emit_action_value(
                                    UiActionKind::ValueChanged,
                                    UiActionValue::Text(String::new()),
                                );
                                ctx.request_paint();
                            }
                            ctx.stop_propagation();
                        }
                        _ => {}
                    }
                    return;
                }
                match key.key {
                    UiKey::Escape => {
                        self.recording = false;
                        self.dirty = true;
                        ctx.emit_action(UiActionKind::EditCancelled);
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    UiKey::Backspace | UiKey::Delete => {
                        self.recording = false;
                        if !self.keys.is_empty() {
                            self.keys.clear();
                            ctx.emit_action(UiActionKind::Cleared);
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Text(String::new()),
                            );
                        }
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.width, self.style.height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = pref.x.min(if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        });
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.layout_dirty = false;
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
        let s = &self.style;
        let radii = CornerRadii::same(s.corner_radius);
        let bg = if self.recording {
            s.recording_background
        } else if self.enabled {
            s.background
        } else {
            multiply_alpha(s.background, 0.55)
        };
        let border = if self.conflict.is_some() {
            s.conflict_border_color
        } else if self.recording || (self.enabled && self.focused) {
            s.recording_border_color
        } else {
            s.border_color
        };
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(bg),
            Some(StrokeStyle::new(border, if self.recording { 1.5 } else { 1.0 })),
        );

        let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
        let clip = super::text_helpers::snap_text_clip_x(
            self.bounds,
            self.bounds,
            renderer.paint_device_scale(),
        );
        renderer.push_clip(clip);

        if self.recording {
            let mut layout = renderer.layout_text("按下快捷键… (Esc 取消)", s.font_size, Vec2::ZERO, None);
            let dx = self.bounds.min.x + s.padding_x - layout.bounds.min.x;
            layout.origin.x += dx;
            layout.bounds.min.x += dx;
            layout.bounds.max.x += dx;
            for g in &mut layout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut layout, cy);
            let _ = renderer.draw_text_layout(&layout, s.recording_border_color);
        } else if self.keys.is_empty() {
            let mut layout = renderer.layout_text("未绑定 · 点击录入", s.font_size, Vec2::ZERO, None);
            let dx = self.bounds.min.x + s.padding_x - layout.bounds.min.x;
            layout.origin.x += dx;
            layout.bounds.min.x += dx;
            layout.bounds.max.x += dx;
            for g in &mut layout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut layout, cy);
            let _ = renderer.draw_text_layout(&layout, s.muted_color);
        } else {
            let mut x = self.bounds.min.x + s.padding_x;
            let kh = s.kbd.key_height.min((self.bounds.height() - 6.0).max(16.0));
            let y = cy - kh * 0.5;
            for key in &self.keys {
                let kw = (estimate_text_size(key, s.kbd.font_size).x + s.kbd.key_padding_x * 2.0)
                    .max(s.kbd.key_min_width);
                draw_keycap(
                    renderer,
                    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + kw, y + kh)),
                    key,
                    &s.kbd,
                );
                x += kw + s.kbd.gap;
            }
        }
        renderer.pop_clip();

        if self.enabled && self.focus_visible {
            draw_focus_ring(
                renderer,
                self.bounds,
                radii,
                s.focus_ring_color,
                s.focus_ring_width,
                s.focus_ring_gap,
                1.0,
            );
        }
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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = KeyBindingEditorStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.layout_dirty = true;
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

impl WidgetSurface for KeyBindingEditor {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            pref.x.min(if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            }),
            pref.y.min(if input.constraints.max.y.is_finite() {
                input.constraints.max.y.max(0.0)
            } else {
                pref.y
            }),
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect || self.layout_dirty {
            self.bounds = rect;
            self.layout_dirty = false;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for KeyBindingEditor {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TextInput,
            value: Some(self.binding_text()),
            invalid: self.conflict.is_some(),
            error_message: self.conflict.clone(),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::TextInput,
            value: Some(budget.copy_text(&self.binding_text())?),
            invalid: self.conflict.is_some(),
            error_message: match &self.conflict {
                Some(msg) => Some(budget.copy_text(msg)?),
                None => None,
            },
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    #[test]
    fn records_combo_and_cancels_on_escape() {
        let editor = KeyBindingEditor::new(["⌘", "S"]);
        let id = editor.id();
        let size = Vec2::new(260.0, 50.0);
        let mut rt = UiRuntime::new(UiScene::new(editor));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        // Start recording with Enter
        let mut c = UiInputCollector::default();
        c.key_input(UiInputKey::Enter, true, false);
        c.key_input(UiInputKey::Enter, false, false);
        let f = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        assert!(f
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::EditStarted));

        // Escape cancels without changing binding
        let mut esc = UiInputCollector::default();
        esc.key_input(UiInputKey::Escape, true, false);
        esc.key_input(UiInputKey::Escape, false, false);
        let f2 = rt.update_with_input(size, &esc.next_frame_with_delta(None, 0.016));
        assert!(f2
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::EditCancelled));
        let text = rt
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<KeyBindingEditor>()
                    .unwrap()
                    .binding_text()
            })
            .unwrap();
        assert_eq!(text, "⌘+S");
    }
}
