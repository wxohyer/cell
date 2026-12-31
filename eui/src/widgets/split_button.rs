//! 分裂按钮控件（`SplitButton`）：主操作区域与附着下拉菜单触发器合一的复合命令按钮。
//!
//! 弹出菜单直接复用 [`super::ContextMenu`] 浮层，因此自动获得视口钳制、Esc/外部点击关闭、
//! 子菜单级联、图标、快捷键、禁用项与危险项支持。

use cell_icons::IconRef;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    ButtonVisual, ContextMenu, ContextMenuItemsError, MenuItem, UiActionKind, UiActionValue,
    UiOpenSource,
    pressable::PressableState,
    visual::{draw_focus_ring, lerp_color, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, FocusPolicy, PointerButton, PointerEventKind,
        SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget,
        WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
        estimate_text_size,
    },
};
use crate::{
    IconRequestCollector,
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `SplitButton` 语义外观。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitButtonKind {
    Primary,
    #[default]
    Secondary,
    Danger,
}

/// `SplitButton` 预设尺寸，与 `ButtonSize` 保持一致。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl SplitButtonSize {
    pub(crate) fn apply(self, style: &mut SplitButtonStyle) {
        let (height, padding_x, trigger_width, font_size, radius, chevron) = match self {
            Self::Small => (24.0, 9.0, 22.0, 12.5, 4.0, 5.5),
            Self::Medium => (32.0, 13.0, 26.0, 13.5, 6.0, 6.0),
            Self::Large => (40.0, 16.0, 32.0, 15.0, 8.0, 7.0),
        };
        style.min_height = height;
        style.padding_x = padding_x;
        style.trigger_width = trigger_width;
        style.font_size = font_size;
        style.corner_radii = CornerRadii::same(radius);
        style.chevron_size = chevron;
    }
}

/// `SplitButton` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitButtonStyle {
    pub normal: ButtonVisual,
    pub hover: ButtonVisual,
    pub focus: ButtonVisual,
    pub pressed: ButtonVisual,
    pub disabled: ButtonVisual,
    pub divider_color: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub border_width: f32,
    pub padding_x: f32,
    pub trigger_width: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub chevron_size: f32,
    pub font_size: f32,
    pub font_weight: crate::FontWeight,
    pub min_height: f32,
    pub corner_radii: CornerRadii,
    pub kind: SplitButtonKind,
}

impl SplitButtonStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self::from_theme_kind(theme, SplitButtonKind::Secondary)
    }

    pub fn from_theme_kind(theme: &Theme, kind: SplitButtonKind) -> Self {
        let p = theme.palette;
        let m = theme.metrics;
        let (normal, hover, pressed, divider_color) = match kind {
            SplitButtonKind::Secondary => (
                ButtonVisual::new(p.surface, p.text, Some(p.border)),
                ButtonVisual::new(lerp_color(p.surface, p.accent, 0.08), p.text, Some(p.accent)),
                ButtonVisual::new(lerp_color(p.surface, p.accent, 0.16), p.text, Some(p.accent)),
                p.border,
            ),
            SplitButtonKind::Primary => {
                let on_accent = contrast_on(p.accent, p.on_accent);
                let hover_bg = lerp_color(p.accent, Color32::white(), 0.12);
                let pressed_bg = lerp_color(p.accent, Color32::black(), 0.14);
                (
                    ButtonVisual::new(p.accent, on_accent, Some(p.accent)),
                    ButtonVisual::new(hover_bg, on_accent, Some(hover_bg)),
                    ButtonVisual::new(pressed_bg, on_accent, Some(pressed_bg)),
                    multiply_alpha(on_accent, 0.28),
                )
            }
            SplitButtonKind::Danger => {
                let on_danger = contrast_on(p.danger, Color32::white());
                let hover_bg = lerp_color(p.danger, Color32::white(), 0.10);
                let pressed_bg = lerp_color(p.danger, Color32::black(), 0.14);
                (
                    ButtonVisual::new(p.danger, on_danger, Some(p.danger)),
                    ButtonVisual::new(hover_bg, on_danger, Some(hover_bg)),
                    ButtonVisual::new(pressed_bg, on_danger, Some(pressed_bg)),
                    multiply_alpha(on_danger, 0.28),
                )
            }
        };
        let disabled = ButtonVisual::new(
            multiply_alpha(p.surface, 0.55),
            multiply_alpha(p.muted, 0.65),
            Some(multiply_alpha(p.border, 0.55)),
        );
        let mut style = Self {
            normal,
            hover,
            focus: hover,
            pressed,
            disabled,
            divider_color,
            focus_ring_color: p.accent,
            focus_ring_width: m.focus_ring_width,
            focus_ring_gap: m.focus_ring_gap,
            border_width: 1.0,
            padding_x: 13.0,
            trigger_width: 26.0,
            icon_size: 15.0,
            icon_gap: 6.0,
            chevron_size: 6.0,
            font_size: theme.typography.text.font_size.min(14.0),
            font_weight: crate::FontWeight::REGULAR,
            min_height: m.control_height.clamp(28.0, 36.0),
            corner_radii: CornerRadii::same(m.corner_radius),
            kind,
        };
        style.min_height = m.control_height.max(24.0);
        style
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.padding_x == other.padding_x
            && self.trigger_width == other.trigger_width
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.min_height == other.min_height
    }
}

impl Default for SplitButtonStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn contrast_on(bg: Color32, fallback_light: Color32) -> Color32 {
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * lin(bg.r()) + 0.7152 * lin(bg.g()) + 0.0722 * lin(bg.b());
    if lum > 0.35 {
        Color32::from_rgb(17, 24, 39)
    } else {
        fallback_light
    }
}

/// 分裂按钮控件：左侧主操作按钮 + 右侧下拉菜单触发按钮。
pub struct SplitButton {
    id: WidgetId,
    label: String,
    icon: Option<IconRef>,
    items: Vec<MenuItem>,
    size: SplitButtonSize,
    style: SplitButtonStyle,
    theme: Theme,
    theme_managed: bool,
    enabled: bool,
    bounds: Rect,
    primary_bounds: Rect,
    trigger_bounds: Rect,
    primary_hovered: bool,
    primary_pressed: bool,
    trigger_hovered: bool,
    trigger_pressed: bool,
    interaction: PressableState,
    menu: Option<Box<ContextMenu>>,
    last_items_error: Option<ContextMenuItemsError>,
    dirty: bool,
    layout_dirty: bool,
}

impl SplitButton {
    pub fn new(label: impl Into<String>) -> Self {
        let theme = Theme::default();
        let mut style = SplitButtonStyle::from_theme(&theme);
        SplitButtonSize::Medium.apply(&mut style);
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            icon: None,
            items: Vec::new(),
            size: SplitButtonSize::Medium,
            style,
            theme,
            theme_managed: true,
            enabled: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            primary_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            trigger_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            primary_hovered: false,
            primary_pressed: false,
            trigger_hovered: false,
            trigger_pressed: false,
            interaction: PressableState::default(),
            menu: None,
            last_items_error: None,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.set_icon_ref(Some(icon));
        self
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        self.icon.as_ref()
    }

    pub fn set_icon_ref(&mut self, icon: Option<IconRef>) {
        if self.icon != icon {
            self.icon = icon;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let next = label.into();
        if self.label != next {
            self.label = next;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn with_kind(mut self, kind: SplitButtonKind) -> Self {
        self.set_kind(kind);
        self
    }

    pub fn kind(&self) -> SplitButtonKind {
        self.style.kind
    }

    pub fn set_kind(&mut self, kind: SplitButtonKind) {
        if self.style.kind != kind {
            let mut next = SplitButtonStyle::from_theme_kind(&self.theme, kind);
            self.size.apply(&mut next);
            self.layout_dirty |= !self.style.same_layout(&next);
            self.style = next;
            self.dirty = true;
        }
    }

    pub fn with_size(mut self, size: SplitButtonSize) -> Self {
        self.set_size(size);
        self
    }

    pub fn size(&self) -> SplitButtonSize {
        self.size
    }

    pub fn set_size(&mut self, size: SplitButtonSize) {
        if self.size != size {
            self.size = size;
            let mut next = self.style;
            size.apply(&mut next);
            self.layout_dirty |= !self.style.same_layout(&next);
            self.style = next;
            self.rebuild_zones();
            self.dirty = true;
        }
    }

    pub fn with_items(mut self, items: Vec<MenuItem>) -> Self {
        let _ = self.set_items(items);
        self
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    pub fn set_items(&mut self, items: Vec<MenuItem>) -> Result<(), ContextMenuItemsError> {
        if let Err(err) = ContextMenu::validate_item_tree(&items) {
            self.last_items_error = Some(err.clone());
            return Err(err);
        }
        self.last_items_error = None;
        if self.items == items {
            return Ok(());
        }
        self.items = items;
        if let Some(menu) = &mut self.menu {
            let _ = menu.set_items(self.items.clone());
        }
        self.dirty = true;
        Ok(())
    }

    pub fn last_items_error(&self) -> Option<&ContextMenuItemsError> {
        self.last_items_error.as_ref()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.primary_hovered = false;
                self.primary_pressed = false;
                self.trigger_hovered = false;
                self.trigger_pressed = false;
                self.interaction.reset();
                self.close_menu();
            }
            self.dirty = true;
        }
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.set_enabled(!disabled);
    }

    pub fn is_open(&self) -> bool {
        self.menu.as_deref().is_some_and(ContextMenu::is_visible)
    }

    /// 静默打开或关闭附加下拉菜单（不发出用户动作）。
    pub fn set_open(&mut self, open: bool) {
        if open && self.enabled && !self.items.is_empty() {
            self.open_menu();
        } else {
            self.close_menu();
        }
    }

    pub fn style(&self) -> &SplitButtonStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SplitButtonStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    pub fn context_menu(&self) -> Option<&ContextMenu> {
        self.menu.as_deref()
    }

    pub fn primary_bounds(&self) -> Rect {
        self.primary_bounds
    }

    pub fn trigger_bounds(&self) -> Rect {
        self.trigger_bounds
    }

    fn icon_width(&self) -> f32 {
        if self.icon.is_some() {
            self.style.icon_size + if self.label.is_empty() { 0.0 } else { self.style.icon_gap }
        } else {
            0.0
        }
    }

    fn icon_rect(&self) -> Rect {
        let content_w = self.icon_width()
            + if self.label.is_empty() {
                0.0
            } else {
                estimate_text_size(&self.label, self.style.font_size).x
            };
        let x = (self.primary_bounds.min.x + (self.primary_bounds.width() - content_w) * 0.5)
            .max(self.primary_bounds.min.x + 2.0);
        let cy = (self.primary_bounds.min.y + self.primary_bounds.max.y) * 0.5;
        Rect::from_min_max(
            Vec2::new(x, cy - self.style.icon_size * 0.5),
            Vec2::new(x + self.style.icon_size, cy + self.style.icon_size * 0.5),
        )
    }

    fn rebuild_zones(&mut self) {
        let total_w = self.bounds.width().max(0.0);
        let trigger_w = self.style.trigger_width.min(total_w * 0.5).max(0.0);
        let split_x = (self.bounds.max.x - trigger_w).max(self.bounds.min.x);
        self.primary_bounds =
            Rect::from_min_max(self.bounds.min, Vec2::new(split_x, self.bounds.max.y));
        self.trigger_bounds =
            Rect::from_min_max(Vec2::new(split_x, self.bounds.min.y), self.bounds.max);
        if let Some(menu) = &mut self.menu {
            menu.set_trigger_bounds(Some(self.trigger_bounds));
        }
    }

    fn open_menu(&mut self) {
        if !self.enabled || self.items.is_empty() {
            return;
        }
        let anchor = Vec2::new(self.bounds.min.x, self.bounds.max.y + 4.0);
        let trigger = self.trigger_bounds;
        let theme = self.theme.clone();
        let owner_id = self.id;
        let menu = self.menu.get_or_insert_with(|| {
            let mut m = ContextMenu::themed_with_id(crate::virtual_semantics_id(owner_id, "menu"));
            m.set_global_overlay(true);
            m.set_capture_keyboard(true);
            m.apply_theme(&theme);
            Box::new(m)
        });
        menu.apply_theme(&theme);
        menu.set_trigger_bounds(Some(trigger));
        let _ = menu.set_items(self.items.clone());
        let fallback_viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(4096.0, 4096.0));
        menu.open_at(anchor, fallback_viewport);
        self.dirty = true;
    }

    fn close_menu(&mut self) -> bool {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            menu.set_visible(false);
            self.dirty = true;
            return true;
        }
        false
    }

    fn find_item_index_and_key(&self, id: Uuid) -> (usize, Option<String>) {
        fn search(items: &[MenuItem], id: Uuid) -> Option<(usize, Option<String>)> {
            for (index, item) in items.iter().enumerate() {
                if item.id == id {
                    return Some((index, item.key.clone()));
                }
                if let Some(found) = search(&item.children, id) {
                    return Some(found);
                }
            }
            None
        }
        search(&self.items, id).unwrap_or((0, None))
    }

    fn reset_press_states(&mut self) {
        self.primary_pressed = false;
        self.trigger_pressed = false;
        self.primary_hovered = false;
        self.trigger_hovered = false;
    }
}

impl Widget for SplitButton {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu
            && menu.is_visible()
        {
            visitor(menu.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu
            && menu.is_visible()
        {
            visitor(menu.as_mut());
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble {
            if self
                .menu
                .as_deref_mut()
                .is_some_and(ContextMenu::take_trigger_dismissed)
            {
                self.dirty = true;
                ctx.emit_action_value(
                    UiActionKind::Closed,
                    UiActionValue::OpenSource(UiOpenSource::Trigger),
                );
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            let selected_id = self
                .menu
                .as_deref_mut()
                .and_then(ContextMenu::take_last_selected);
            if let Some(selected_id) = selected_id {
                let (index, key) = self.find_item_index_and_key(selected_id);
                if let Some(menu) = &mut self.menu {
                    menu.set_visible(false);
                }
                self.dirty = true;
                ctx.emit_action_value(
                    UiActionKind::Activated,
                    UiActionValue::Item {
                        index,
                        id: selected_id,
                        key,
                    },
                );
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if !self.enabled {
            return;
        }
        let is_repeat = self.interaction.activation_repeat(event);
        match &event.kind {
            UiEventKind::Focus(focus) => {
                let focused = focus.kind == UiFocusEventKind::In;
                let changed = self
                    .interaction
                    .set_focused(focused, focused && ctx.is_focus_visible());
                if !focused {
                    self.primary_pressed = false;
                    self.trigger_pressed = false;
                }
                if changed {
                    self.dirty = true;
                    ctx.request_paint();
                }
            }
            UiEventKind::Pointer(pointer) => {
                let in_primary = rect_contains(self.primary_bounds, pointer.position);
                let in_trigger = rect_contains(self.trigger_bounds, pointer.position);
                match pointer.kind {
                    PointerEventKind::Leave | PointerEventKind::Cancel => {
                        let had = self.primary_hovered
                            || self.trigger_hovered
                            || self.primary_pressed
                            || self.trigger_pressed;
                        self.reset_press_states();
                        if pointer.kind == PointerEventKind::Cancel {
                            ctx.release_pointer();
                        }
                        if had {
                            self.dirty = true;
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Enter | PointerEventKind::Move => {
                        if self.primary_hovered != in_primary
                            || self.trigger_hovered != in_trigger
                        {
                            self.primary_hovered = in_primary;
                            self.trigger_hovered = in_trigger;
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        if in_primary || in_trigger {
                            ctx.set_cursor_icon(crate::CursorIcon::Pointer);
                        }
                    }
                    PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                        if in_trigger {
                            ctx.request_focus();
                            self.trigger_pressed = true;
                            self.dirty = true;
                            if self.is_open() {
                                self.close_menu();
                                ctx.emit_action_value(
                                    UiActionKind::Closed,
                                    UiActionValue::OpenSource(UiOpenSource::Trigger),
                                );
                            } else if !self.items.is_empty() {
                                self.open_menu();
                                ctx.emit_action_value(
                                    UiActionKind::Opened,
                                    UiActionValue::OpenSource(UiOpenSource::Trigger),
                                );
                            }
                            ctx.request_layout();
                            ctx.request_paint();
                            ctx.stop_propagation();
                        } else if in_primary {
                            ctx.request_focus();
                            self.close_menu();
                            self.primary_pressed = true;
                            ctx.capture_pointer();
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                        if self.trigger_pressed {
                            self.trigger_pressed = false;
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        } else if self.primary_pressed {
                            self.primary_pressed = false;
                            ctx.release_pointer();
                            self.dirty = true;
                            if in_primary {
                                ctx.emit_action(UiActionKind::Activated);
                            }
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                if is_repeat {
                    return;
                }
                if key.modifiers.control || key.modifiers.command {
                    return;
                }
                match key.key {
                    UiKey::Enter | UiKey::Space if !key.modifiers.alt => {
                        if !self.is_open() {
                            ctx.emit_action(UiActionKind::Activated);
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    UiKey::ArrowDown if !self.items.is_empty() => {
                        if !self.is_open() {
                            self.open_menu();
                            ctx.emit_action_value(
                                UiActionKind::Opened,
                                UiActionValue::OpenSource(UiOpenSource::Trigger),
                            );
                            ctx.request_layout();
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    UiKey::Escape if self.is_open() => {
                        self.close_menu();
                        ctx.emit_action_value(
                            UiActionKind::Closed,
                            UiActionValue::OpenSource(UiOpenSource::Escape),
                        );
                        ctx.request_layout();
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
        let text_size = if self.label.is_empty() {
            Vec2::ZERO
        } else {
            estimate_text_size(&self.label, self.style.font_size)
        };
        let primary_w = self.style.padding_x * 2.0 + self.icon_width() + text_size.x;
        let width = primary_w + self.style.trigger_width;
        let height = self
            .style
            .min_height
            .max(text_size.y + 8.0)
            .max(self.style.icon_size + 8.0);
        Vec2::new(width, height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let width = pref.x.min(if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        });
        let height = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.rebuild_zones();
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
        let radii = s.corner_radii;
        let base_visual = if !self.enabled {
            s.disabled
        } else {
            s.normal
        };
        let primary_visual = if !self.enabled {
            s.disabled
        } else if self.primary_pressed {
            s.pressed
        } else if self.primary_hovered {
            s.hover
        } else if self.interaction.focused() {
            s.focus
        } else {
            s.normal
        };
        let trigger_visual = if !self.enabled {
            s.disabled
        } else if self.trigger_pressed || self.is_open() {
            s.pressed
        } else if self.trigger_hovered {
            s.hover
        } else {
            s.normal
        };

        // 整体外框底色与边框
        renderer.draw_rounded_rect_aa(self.bounds, radii, Some(base_visual.background), None);

        // 左半主按钮高亮底色
        if self.enabled && self.primary_bounds.width() > 0.0 && primary_visual.background != base_visual.background {
            let left_radii = CornerRadii {
                top_left: radii.top_left,
                top_right: 0.0,
                bottom_right: 0.0,
                bottom_left: radii.bottom_left,
            };
            renderer.draw_rounded_rect_aa(
                self.primary_bounds,
                left_radii,
                Some(primary_visual.background),
                None,
            );
        }

        // 右半下拉触发器高亮底色
        if self.enabled && self.trigger_bounds.width() > 0.0 && trigger_visual.background != base_visual.background {
            let right_radii = CornerRadii {
                top_left: 0.0,
                top_right: radii.top_right,
                bottom_right: radii.bottom_right,
                bottom_left: 0.0,
            };
            renderer.draw_rounded_rect_aa(
                self.trigger_bounds,
                right_radii,
                Some(trigger_visual.background),
                None,
            );
        }

        // 中间 1px 竖向分隔线
        if self.primary_bounds.width() > 1.0 && self.trigger_bounds.width() > 1.0 {
            let x = self.primary_bounds.max.x;
            let inset = (self.bounds.height() * 0.2).clamp(3.0, 7.0);
            let div_color = if !self.enabled {
                multiply_alpha(s.divider_color, 0.45)
            } else {
                s.divider_color
            };
            renderer.draw_polyline_aa(
                &[
                    Vec2::new(x, self.bounds.min.y + inset),
                    Vec2::new(x, self.bounds.max.y - inset),
                ],
                StrokeStyle::new(div_color, 1.0),
            );
        }

        // 统一外描边
        if let Some(border) = base_visual.border_color {
            let stroke_color = if self.enabled && (self.primary_hovered || self.trigger_hovered || self.is_open()) {
                primary_visual.border_color.unwrap_or(border)
            } else {
                border
            };
            renderer.draw_rounded_rect_aa(
                self.bounds,
                radii,
                None,
                Some(StrokeStyle::new(stroke_color, s.border_width)),
            );
        }

        // 绘制主按钮内容（图标 + 文本）
        let text_layout = if self.label.is_empty() {
            None
        } else {
            Some(renderer.layout_text(&self.label, s.font_size, Vec2::ZERO, None))
        };
        let text_w = text_layout.as_ref().map_or(0.0, |l| l.bounds.width());
        let content_w = self.icon_width() + text_w;
        let mut cursor_x =
            (self.primary_bounds.min.x + (self.primary_bounds.width() - content_w) * 0.5)
                .max(self.primary_bounds.min.x + 2.0);
        let center_y = (self.primary_bounds.min.y + self.primary_bounds.max.y) * 0.5;
        let content_clip = super::text_helpers::snap_text_clip_x(
            self.primary_bounds,
            self.primary_bounds,
            renderer.paint_device_scale(),
        );
        renderer.push_clip(content_clip);
        if let Some(icon) = &self.icon {
            let icon_rect = Rect::from_min_max(
                Vec2::new(cursor_x, center_y - s.icon_size * 0.5),
                Vec2::new(cursor_x + s.icon_size, center_y + s.icon_size * 0.5),
            );
            renderer.draw_icon(icon, icon_rect, primary_visual.text_color);
            cursor_x += self.icon_width();
        }
        if let Some(mut layout) = text_layout {
            let dx = cursor_x - layout.bounds.min.x;
            layout.origin.x += dx;
            layout.bounds.min.x += dx;
            layout.bounds.max.x += dx;
            for g in &mut layout.glyphs {
                g.rect.min.x += dx;
                g.rect.max.x += dx;
            }
            super::text_helpers::center_text_layout_vertically(&mut layout, center_y);
            let _ = renderer.draw_text_layout(&layout, primary_visual.text_color);
        }
        renderer.pop_clip();

        // 绘制右侧下拉箭头
        if self.trigger_bounds.width() >= 8.0 {
            let cx = (self.trigger_bounds.min.x + self.trigger_bounds.max.x) * 0.5;
            let cy = (self.trigger_bounds.min.y + self.trigger_bounds.max.y) * 0.5;
            let half = s.chevron_size * 0.5;
            let y_dir = if self.is_open() { -1.0 } else { 1.0 };
            renderer.draw_polyline(
                &[
                    Vec2::new(cx - half, cy - y_dir * half * 0.35),
                    Vec2::new(cx, cy + y_dir * half * 0.45),
                    Vec2::new(cx + half, cy - y_dir * half * 0.35),
                ],
                StrokeStyle::new(trigger_visual.text_color, 1.5),
                false,
            );
        }

        if self.enabled && self.interaction.focus_visible() {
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
        self.theme = theme.clone();
        if self.theme_managed {
            let mut next = SplitButtonStyle::from_theme_kind(theme, self.style.kind);
            self.size.apply(&mut next);
            if self.style != next {
                self.layout_dirty |= !self.style.same_layout(&next);
                self.style = next;
                self.dirty = true;
            }
        }
        if let Some(menu) = &mut self.menu {
            menu.apply_theme(theme);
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

impl WidgetSurface for SplitButton {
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
            self.rebuild_zones();
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let Some(icon) = &self.icon {
            collector.request(icon, self.icon_rect());
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.menu {
            visitor(menu.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.menu {
            visitor(menu.as_mut());
        }
    }
}

impl BoundedSemanticsWidget for SplitButton {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Button,
            label: (!self.label.is_empty()).then(|| self.label.clone()),
            expanded: Some(self.is_open()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Button,
            label: if self.label.is_empty() {
                None
            } else {
                Some(budget.copy_text(&self.label)?)
            },
            expanded: Some(self.is_open()),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    fn click(runtime: &mut UiRuntime, size: Vec2, pos: Vec2) -> crate::UiFrame {
        let mut input = UiInputCollector::default();
        input.pointer_moved(pos);
        input.pointer_button(input::UiPointerButton::Primary, true, false);
        input.pointer_button(input::UiPointerButton::Primary, false, false);
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016))
    }

    fn key(runtime: &mut UiRuntime, size: Vec2, k: UiInputKey) -> crate::UiFrame {
        let mut input = UiInputCollector::default();
        input.key_input(k.clone(), true, false);
        input.key_input(k, false, false);
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.016))
    }

    fn make_split() -> SplitButton {
        SplitButton::new("保存")
            .with_kind(SplitButtonKind::Primary)
            .with_items(vec![
                MenuItem::new("另存为...").with_key("save_as"),
                MenuItem::new("导出 PDF").with_key("export_pdf"),
                MenuItem::separator(),
                MenuItem::new("重置").with_key("reset").with_danger(true),
            ])
    }

    #[test]
    fn primary_click_emits_activated_and_trigger_toggles_menu() {
        let split = make_split();
        let id = split.id();
        let size = Vec2::new(400.0, 260.0);
        let mut runtime = UiRuntime::new(UiScene::new(split));
        runtime.update(size);

        let (primary_center, trigger_center) = runtime
            .scene()
            .with_widget(id, |w| {
                let s = w.as_any().downcast_ref::<SplitButton>().unwrap();
                (
                    (s.primary_bounds().min + s.primary_bounds().max) * 0.5,
                    (s.trigger_bounds().min + s.trigger_bounds().max) * 0.5,
                )
            })
            .unwrap();

        let frame = click(&mut runtime, size, primary_center);
        assert!(frame
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated));

        // Clicking chevron opens menu.
        let open_frame = click(&mut runtime, size, trigger_center);
        assert!(open_frame.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Opened
            && a.value == UiActionValue::OpenSource(UiOpenSource::Trigger)));
        let is_open = runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<SplitButton>().unwrap().is_open()
            })
            .unwrap();
        assert!(is_open);

        // Clicking chevron again closes menu without flickering re-open.
        let close_frame = click(&mut runtime, size, trigger_center);
        assert!(close_frame.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::Closed
            && a.value == UiActionValue::OpenSource(UiOpenSource::Trigger)));
        let is_open = runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<SplitButton>().unwrap().is_open()
            })
            .unwrap();
        assert!(!is_open);
    }

    #[test]
    fn keyboard_enter_activates_arrow_down_opens_and_escape_closes() {
        let split = make_split();
        let id = split.id();
        let size = Vec2::new(400.0, 260.0);
        let mut runtime = UiRuntime::new(UiScene::new(split));
        runtime.update(size);
        runtime.focus_widget(id);
        runtime.update(size);

        let enter = key(&mut runtime, size, UiInputKey::Enter);
        assert!(enter
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated));

        let open = key(&mut runtime, size, UiInputKey::ArrowDown);
        assert!(open
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Opened));
        assert!(runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<SplitButton>().unwrap().is_open()
            })
            .unwrap());

        key(&mut runtime, size, UiInputKey::Escape);
        assert!(!runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<SplitButton>().unwrap().is_open()
            })
            .unwrap());
    }

    #[test]
    fn disabled_split_button_rejects_interaction_and_zero_size_renders_cleanly() {
        let mut split = make_split();
        split.set_enabled(false);
        assert_eq!(split.widget_policy().focus_policy, FocusPolicy::None);
        assert!(!split.widget_policy().enabled);

        split.set_enabled(true);
        let mut scene = UiScene::new(split);
        let mesh = scene.render(Vec2::ZERO);
        assert!(mesh.vertices.is_empty());
    }

    #[test]
    fn theme_switch_updates_split_button_style() {
        let mut split = make_split();
        let dark_bg = split.style().normal.background;
        let light = Theme::light();
        split.apply_theme(&light);
        let mut sec = SplitButton::new("操作");
        let sec_dark = sec.style().normal.background;
        sec.apply_theme(&light);
        assert_ne!(sec_dark, sec.style().normal.background);
        assert_ne!(split.style().normal.background, dark_bg);
    }
}
