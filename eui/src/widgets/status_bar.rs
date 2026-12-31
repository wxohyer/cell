//! 桌面应用底栏状态栏控件（`StatusBar`）：左右分槽、可点击状态项、语义色调与后台进度条。

use cell_icons::IconRef;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    visual::{lerp_color, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
        SemanticsRole, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation,
        WidgetPolicy, WidgetSemantics, WidgetSurface, estimate_text_size,
    },
};
use crate::{
    IconRequestCollector,
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 状态栏槽位对齐侧。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBarSide {
    #[default]
    Left,
    Right,
}

/// 状态栏项语义色调。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBarTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// 单个状态栏项。
#[derive(Clone, Debug, PartialEq)]
pub struct StatusBarEntry {
    pub id: Uuid,
    pub key: String,
    pub text: String,
    pub icon: Option<IconRef>,
    pub side: StatusBarSide,
    pub tone: StatusBarTone,
    pub clickable: bool,
    pub enabled: bool,
}

impl StatusBarEntry {
    pub fn left(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(key, text, StatusBarSide::Left)
    }

    pub fn right(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(key, text, StatusBarSide::Right)
    }

    pub fn new(key: impl Into<String>, text: impl Into<String>, side: StatusBarSide) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            text: text.into(),
            icon: None,
            side,
            tone: StatusBarTone::Neutral,
            clickable: false,
            enabled: true,
        }
    }

    pub fn with_icon(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_tone(mut self, tone: StatusBarTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn with_clickable(mut self, clickable: bool) -> Self {
        self.clickable = clickable;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// `StatusBar` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusBarStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub hover_background: Color32,
    pub text_color: Color32,
    pub accent_color: Color32,
    pub success_color: Color32,
    pub warning_color: Color32,
    pub danger_color: Color32,
    pub disabled_text_color: Color32,
    pub progress_track: Color32,
    pub progress_fill: Color32,
    pub height: f32,
    pub padding_x: f32,
    pub item_padding_x: f32,
    pub item_gap: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub font_size: f32,
    pub corner_radius: f32,
}

impl StatusBarStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        Self {
            background: p.shell,
            border_color: p.border,
            hover_background: lerp_color(p.shell, p.accent, 0.14),
            text_color: p.muted,
            accent_color: theme.accent_ink(),
            success_color: p.success,
            warning_color: p.warning,
            danger_color: p.danger,
            disabled_text_color: multiply_alpha(p.muted, 0.5),
            progress_track: multiply_alpha(p.border, 0.7),
            progress_fill: p.accent,
            height: 26.0,
            padding_x: 8.0,
            item_padding_x: 7.0,
            item_gap: 4.0,
            icon_size: 13.0,
            icon_gap: 4.0,
            font_size: 11.5,
            corner_radius: theme.metrics.corner_radius,
        }
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.height == other.height
            && self.padding_x == other.padding_x
            && self.item_padding_x == other.item_padding_x
            && self.item_gap == other.item_gap
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.font_size == other.font_size
    }
}

impl Default for StatusBarStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 通用桌面底栏状态栏控件。
pub struct StatusBar {
    id: WidgetId,
    entries: Vec<StatusBarEntry>,
    entry_rects: Vec<Rect>,
    progress: Option<f32>,
    style: StatusBarStyle,
    theme_managed: bool,
    enabled: bool,
    bounds: Rect,
    hovered_index: Option<usize>,
    dirty: bool,
    layout_dirty: bool,
}

impl StatusBar {
    pub fn new(entries: Vec<StatusBarEntry>) -> Self {
        let mut bar = Self {
            id: Uuid::new_v4(),
            entries,
            entry_rects: Vec::new(),
            progress: None,
            style: StatusBarStyle::default(),
            theme_managed: true,
            enabled: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hovered_index: None,
            dirty: true,
            layout_dirty: true,
        };
        bar.rebuild_rects();
        bar
    }

    pub fn entries(&self) -> &[StatusBarEntry] {
        &self.entries
    }

    pub fn set_entry_text(&mut self, key: &str, text: impl Into<String>) -> bool {
        let next = text.into();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.key == key)
            && entry.text != next
        {
            entry.text = next;
            self.rebuild_rects();
            self.layout_dirty = true;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// 设置可选的紧凑后台任务进度（`0.0..=1.0`），`None` 隐藏进度条。
    pub fn set_progress(&mut self, progress: Option<f32>) {
        let clamped = progress.map(|p| p.clamp(0.0, 1.0));
        if self.progress != clamped {
            self.progress = clamped;
            self.dirty = true;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hovered_index = None;
            }
            self.dirty = true;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn style(&self) -> &StatusBarStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut StatusBarStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn entry_width(&self, entry: &StatusBarEntry) -> f32 {
        let icon_w = if entry.icon.is_some() {
            self.style.icon_size
                + if entry.text.is_empty() {
                    0.0
                } else {
                    self.style.icon_gap
                }
        } else {
            0.0
        };
        let text_w = if entry.text.is_empty() {
            0.0
        } else {
            estimate_text_size(&entry.text, self.style.font_size).x
        };
        self.style.item_padding_x * 2.0 + icon_w + text_w + 2.0
    }

    fn rebuild_rects(&mut self) {
        self.entry_rects
            .resize(self.entries.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        let s = &self.style;
        let y0 = self.bounds.min.y + 2.0;
        let y1 = (self.bounds.max.y - 2.0).max(y0);

        let mut lx = self.bounds.min.x + s.padding_x;
        for (i, entry) in self.entries.iter().enumerate() {
            if entry.side != StatusBarSide::Left {
                continue;
            }
            let w = self.entry_width(entry);
            self.entry_rects[i] = Rect::from_min_max(Vec2::new(lx, y0), Vec2::new(lx + w, y1));
            lx += w + s.item_gap;
        }

        let mut rx = self.bounds.max.x - s.padding_x;
        if self.progress.is_some() {
            rx -= 76.0 + s.item_gap;
        }
        for (i, entry) in self.entries.iter().enumerate().rev() {
            if entry.side != StatusBarSide::Right {
                continue;
            }
            let w = self.entry_width(entry);
            let x0 = (rx - w).max(lx);
            self.entry_rects[i] = Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(rx.max(x0), y1));
            rx = x0 - s.item_gap;
        }
    }

    fn tone_color(&self, tone: StatusBarTone, enabled: bool) -> Color32 {
        if !enabled {
            return self.style.disabled_text_color;
        }
        match tone {
            StatusBarTone::Neutral => self.style.text_color,
            StatusBarTone::Accent => self.style.accent_color,
            StatusBarTone::Success => self.style.success_color,
            StatusBarTone::Warning => self.style.warning_color,
            StatusBarTone::Danger => self.style.danger_color,
        }
    }
}

impl Widget for StatusBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let hit = self
                .entry_rects
                .iter()
                .position(|r| rect_contains(*r, pointer.position))
                .filter(|&i| self.entries[i].clickable && self.entries[i].enabled);
            match pointer.kind {
                PointerEventKind::Leave | PointerEventKind::Cancel => {
                    if self.hovered_index.take().is_some() {
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                PointerEventKind::Enter | PointerEventKind::Move => {
                    if self.hovered_index != hit {
                        self.hovered_index = hit;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.set_cursor_icon(if hit.is_some() {
                        crate::CursorIcon::Pointer
                    } else {
                        crate::CursorIcon::Default
                    });
                }
                PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                    if let Some(index) = hit {
                        let entry = &self.entries[index];
                        ctx.emit_action_value(
                            UiActionKind::Activated,
                            UiActionValue::Item {
                                index,
                                id: entry.id,
                                key: (!entry.key.is_empty()).then(|| entry.key.clone()),
                            },
                        );
                        ctx.stop_propagation();
                    }
                }
                _ => {}
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let w: f32 = self.entries.iter().map(|e| self.entry_width(e)).sum::<f32>()
            + self.entries.len().saturating_sub(1) as f32 * self.style.item_gap
            + self.style.padding_x * 2.0
            + if self.progress.is_some() { 80.0 } else { 0.0 };
        Vec2::new(w.max(120.0), self.style.height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        };
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.rebuild_rects();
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
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(s.background),
            Some(StrokeStyle::new(s.border_color, 1.0)),
        );
        renderer.push_clip(self.bounds);
        for (i, (entry, rect)) in self.entries.iter().zip(&self.entry_rects).enumerate() {
            if rect.width() <= 2.0 {
                continue;
            }
            if self.enabled && entry.clickable && entry.enabled && self.hovered_index == Some(i) {
                renderer.draw_rounded_rect_aa(
                    *rect,
                    CornerRadii::same(4.0),
                    Some(s.hover_background),
                    None,
                );
            }
            let color = self.tone_color(entry.tone, self.enabled && entry.enabled);
            let mut x = rect.min.x + s.item_padding_x;
            let cy = (rect.min.y + rect.max.y) * 0.5;
            if let Some(icon) = &entry.icon {
                let icon_rect = Rect::from_min_max(
                    Vec2::new(x, cy - s.icon_size * 0.5),
                    Vec2::new(x + s.icon_size, cy + s.icon_size * 0.5),
                );
                renderer.draw_icon(icon, icon_rect, color);
                x += s.icon_size + s.icon_gap;
            }
            if !entry.text.is_empty() {
                let mut layout = renderer.layout_text(&entry.text, s.font_size, Vec2::ZERO, None);
                let dx = x - layout.bounds.min.x;
                layout.origin.x += dx;
                layout.bounds.min.x += dx;
                layout.bounds.max.x += dx;
                for g in &mut layout.glyphs {
                    g.rect.min.x += dx;
                    g.rect.max.x += dx;
                }
                super::text_helpers::center_text_layout_vertically(&mut layout, cy);
                let _ = renderer.draw_text_layout(&layout, color);
            }
        }
        if let Some(p) = self.progress {
            let cy = (self.bounds.min.y + self.bounds.max.y) * 0.5;
            let bar_w = 68.0;
            let bar_h = 5.0;
            let x1 = self.bounds.max.x - s.padding_x - 2.0;
            let x0 = x1 - bar_w;
            let track = Rect::from_min_max(
                Vec2::new(x0, cy - bar_h * 0.5),
                Vec2::new(x1, cy + bar_h * 0.5),
            );
            renderer.draw_rounded_rect_aa(
                track,
                CornerRadii::same(bar_h * 0.5),
                Some(s.progress_track),
                None,
            );
            if p > 0.0 {
                let fill = Rect::from_min_max(
                    track.min,
                    Vec2::new(track.min.x + bar_w * p.clamp(0.0, 1.0), track.max.y),
                );
                renderer.draw_rounded_rect_aa(
                    fill,
                    CornerRadii::same(bar_h * 0.5),
                    Some(s.progress_fill),
                    None,
                );
            }
        }
        renderer.pop_clip();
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
            let next = StatusBarStyle::from_theme(theme);
            if self.style != next {
                self.layout_dirty |= !self.style.same_layout(&next);
                self.style = next;
                self.rebuild_rects();
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: FocusPolicy::None,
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

impl WidgetSurface for StatusBar {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            },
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
            self.rebuild_rects();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for (entry, rect) in self.entries.iter().zip(&self.entry_rects) {
            if let Some(icon) = &entry.icon
                && rect.width() > 2.0
            {
                let cy = (rect.min.y + rect.max.y) * 0.5;
                let x = rect.min.x + self.style.item_padding_x;
                collector.request(
                    icon,
                    Rect::from_min_max(
                        Vec2::new(x, cy - self.style.icon_size * 0.5),
                        Vec2::new(x + self.style.icon_size, cy + self.style.icon_size * 0.5),
                    ),
                );
            }
        }
    }
}

impl BoundedSemanticsWidget for StatusBar {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(
                self.entries
                    .iter()
                    .map(|e| e.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let joined = self
            .entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            value: Some(budget.copy_text(&joined)?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::UiInputCollector;

    #[test]
    fn clickable_status_bar_entry_emits_activated_with_key() {
        let bar = StatusBar::new(vec![
            StatusBarEntry::left("branch", "main").with_clickable(true),
            StatusBarEntry::right("encoding", "UTF-8"),
        ]);
        let id = bar.id();
        let size = Vec2::new(420.0, 40.0);
        let mut rt = UiRuntime::new(UiScene::new(bar));
        rt.update(size);
        let pos = rt
            .scene()
            .with_widget(id, |w| {
                let r = w.as_any().downcast_ref::<StatusBar>().unwrap().entry_rects[0];
                (r.min + r.max) * 0.5
            })
            .unwrap();
        let mut c = UiInputCollector::default();
        c.pointer_moved(pos);
        c.pointer_button(input::UiPointerButton::Primary, true, false);
        c.pointer_button(input::UiPointerButton::Primary, false, false);
        let frame = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        assert!(frame.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Activated
            && matches!(&a.value, UiActionValue::Item { key: Some(k), .. } if k == "branch")));
    }
}
