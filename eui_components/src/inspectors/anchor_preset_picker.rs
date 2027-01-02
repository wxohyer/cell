//! Presentation-only anchor presets; the author frontend owns conversion and commands.
use eui::WidgetSurface;
use eui::{
    EventContext, OverlayDescriptor, OverlayDismissReason, OverlayKind, PointerButton,
    PointerEventKind, Renderer, StrokeStyle, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiKey, Widget, WidgetId, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};

pub struct AnchorPresetPicker;

impl AnchorPresetPicker {
    pub const NAMES: [&'static str; 12] = [
        "左上",
        "上中",
        "右上",
        "左中",
        "居中",
        "右中",
        "左下",
        "下中",
        "右下",
        "横拉伸",
        "纵拉伸",
        "全拉伸",
    ];
    pub const COLUMNS: usize = 3;
    pub const ROWS: usize = 4;
    pub const WIDTH: f32 = 206.;
    pub const HEIGHT: f32 = 216.;

    pub fn bounds(row: Rect, viewport: Rect) -> Rect {
        let width = Self::WIDTH.min((viewport.width() - 8.).max(0.));
        let height = Self::HEIGHT.min((viewport.height() - 8.).max(0.));
        let x = (row.max.x - width)
            .min(viewport.max.x - width - 4.)
            .max(viewport.min.x + 4.);
        let y = if row.max.y + height + 6. <= viewport.max.y {
            row.max.y + 2.
        } else {
            row.min.y - height - 2.
        }
        .min(viewport.max.y - height - 4.)
        .max(viewport.min.y + 4.);
        Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
    }

    fn cell(bounds: Rect, index: usize) -> Rect {
        let pitch = Vec2::new(
            (bounds.width() - 8.) / Self::COLUMNS as f32,
            (bounds.height() - 8.) / Self::ROWS as f32,
        );
        let min = bounds.min
            + Vec2::splat(6.)
            + Vec2::new(
                (index % Self::COLUMNS) as f32 * pitch.x,
                (index / Self::COLUMNS) as f32 * pitch.y,
            );
        Rect::from_min_max(min, min + pitch - Vec2::splat(4.))
    }

    pub fn hit(bounds: Rect, point: Vec2) -> Option<&'static str> {
        if bounds.width() <= 8. || bounds.height() <= 8. {
            return None;
        }
        (0..Self::NAMES.len())
            .find(|index| contains(Self::cell(bounds, *index), point))
            .map(|index| Self::NAMES[index])
    }

    pub fn paint(renderer: &mut Renderer, bounds: Rect) {
        Self::paint_state(renderer, bounds, None, None, &eui::Theme::dark());
    }

    fn paint_state(
        renderer: &mut Renderer,
        bounds: Rect,
        selected: Option<usize>,
        highlighted: Option<usize>,
        theme: &eui::Theme,
    ) {
        let colors = theme.palette;
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(4.),
            Some(colors.surface),
            Some(StrokeStyle::new(colors.border, 1.)),
        );
        for (index, label) in Self::NAMES.iter().enumerate() {
            let cell = Self::cell(bounds, index);
            renderer.draw_rounded_rect(
                cell,
                CornerRadii::same(3.),
                Some(if highlighted == Some(index) {
                    colors.elevated
                } else {
                    colors.field
                }),
                Some(StrokeStyle::new(
                    if selected == Some(index) {
                        colors.accent
                    } else {
                        colors.border
                    },
                    1.,
                )),
            );
            let min = Vec2::new((cell.min.x + cell.max.x) * 0.5 - 10., cell.min.y + 5.);
            paint_preset_icon(
                renderer,
                Rect::from_min_max(min, min + Vec2::splat(20.)),
                Some(index),
                colors.muted,
                colors.accent,
            );
            renderer.draw_text(
                Vec2::new(
                    (cell.min.x + cell.max.x) * 0.5 - label.chars().count() as f32 * 5.,
                    cell.max.y - 15.,
                ),
                label,
                colors.text,
                10.,
                None,
            );
        }
    }
}

fn draw_line(renderer: &mut Renderer, a: Vec2, b: Vec2, stroke: StrokeStyle) {
    renderer.draw_polyline_aa(&[a, b], stroke);
}

/// The same vector glyph is used in the selected-value trigger and grid cells.
fn paint_preset_icon(
    renderer: &mut Renderer,
    bounds: Rect,
    preset: Option<usize>,
    frame: Color32,
    accent: Color32,
) {
    renderer.draw_rect(bounds, None, Some(StrokeStyle::new(frame, 1.)));
    let center = (bounds.min + bounds.max) * 0.5;
    let inset = 3.;
    match preset {
        Some(index @ 0..=8) => {
            let at = Vec2::new(
                bounds.min.x + inset + (bounds.width() - inset * 2.) * (index % 3) as f32 * 0.5,
                bounds.min.y + inset + (bounds.height() - inset * 2.) * (index / 3) as f32 * 0.5,
            );
            draw_line(
                renderer,
                Vec2::new(at.x, bounds.min.y),
                Vec2::new(at.x, bounds.max.y),
                StrokeStyle::new(frame, 0.6),
            );
            draw_line(
                renderer,
                Vec2::new(bounds.min.x, at.y),
                Vec2::new(bounds.max.x, at.y),
                StrokeStyle::new(frame, 0.6),
            );
            renderer.draw_rect(
                Rect::from_min_max(at - Vec2::splat(2.5), at + Vec2::splat(2.5)),
                Some(accent),
                None,
            );
        }
        Some(index @ 9..=11) => {
            let size = match index {
                9 => Vec2::new(bounds.width() - 6., 5.),
                10 => Vec2::new(5., bounds.height() - 6.),
                _ => bounds.size() - Vec2::splat(6.),
            };
            renderer.draw_rect(
                Rect::from_min_max(center - size * 0.5, center + size * 0.5),
                None,
                Some(StrokeStyle::new(accent, 1.5)),
            );
            if index != 10 {
                for x in [bounds.min.x, bounds.max.x] {
                    draw_line(
                        renderer,
                        Vec2::new(x, center.y - 3.),
                        Vec2::new(x, center.y + 3.),
                        StrokeStyle::new(accent, 2.),
                    );
                }
            }
            if index != 9 {
                for y in [bounds.min.y, bounds.max.y] {
                    draw_line(
                        renderer,
                        Vec2::new(center.x - 3., y),
                        Vec2::new(center.x + 3., y),
                        StrokeStyle::new(accent, 2.),
                    );
                }
            }
        }
        _ => renderer.draw_circle(center, 2., Some(frame), None),
    }
}

/// A retained trigger with a detached three-column, four-row icon popup, usable inside a keyed
/// declarative Inspector row without changing surrounding row layout.
pub struct AnchorPresetPickerWidget {
    id: WidgetId,
    bounds: Rect,
    popup: Rect,
    open: bool,
    enabled: bool,
    pressed: bool,
    highlighted: usize,
    value: String,
    hovered: bool,
    theme: eui::Theme,
    dirty: bool,
}

impl Default for AnchorPresetPickerWidget {
    fn default() -> Self {
        Self::new()
    }
}
impl AnchorPresetPickerWidget {
    pub fn new() -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            popup: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            open: false,
            enabled: true,
            pressed: false,
            highlighted: 0,
            value: "自定义".into(),
            hovered: false,
            theme: eui::Theme::dark(),
            dirty: true,
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.open = false;
                self.pressed = false;
                self.hovered = false;
            }
            self.dirty = true;
        }
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn set_value(&mut self, value: &str) {
        if self.value != value {
            self.value = value.to_owned();
            self.highlighted = self.selected_index().unwrap_or(0);
            self.set_open(false);
            self.dirty = true;
        }
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    fn selected_index(&self) -> Option<usize> {
        AnchorPresetPicker::NAMES
            .iter()
            .position(|name| *name == self.value)
    }
    fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            if open {
                self.highlighted = self.selected_index().unwrap_or(0);
            }
            self.dirty = true;
        }
    }
}
fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x < rect.max.x && point.y >= rect.min.y && point.y < rect.max.y
}
impl Widget for AnchorPresetPickerWidget {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(164., 30.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) if pointer.button == PointerButton::Primary => {
                match pointer.kind {
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        let hovered = contains(self.bounds, pointer.position);
                        if hovered != self.hovered {
                            self.hovered = hovered;
                            self.dirty = true;
                        }
                        if self.open
                            && let Some(name) =
                                AnchorPresetPicker::hit(self.popup, pointer.position)
                        {
                            let index = AnchorPresetPicker::NAMES
                                .iter()
                                .position(|value| *value == name)
                                .unwrap();
                            if self.highlighted != index {
                                self.highlighted = index;
                                self.dirty = true;
                            }
                        }
                    }
                    PointerEventKind::Leave => {
                        self.hovered = false;
                        self.dirty = true;
                    }
                    PointerEventKind::Down => {
                        self.pressed = contains(self.bounds, pointer.position)
                            || (self.open && contains(self.popup, pointer.position));
                        if self.pressed {
                            ctx.capture_pointer();
                            ctx.request_focus();
                        }
                    }
                    PointerEventKind::Up => {
                        let pressed = std::mem::take(&mut self.pressed);
                        ctx.release_pointer();
                        if !pressed {
                            return;
                        }
                        if self.open {
                            if let Some(name) =
                                AnchorPresetPicker::hit(self.popup, pointer.position)
                            {
                                self.set_open(false);
                                ctx.emit_action_value(
                                    UiActionKind::SelectionChanged,
                                    UiActionValue::Text(name.into()),
                                );
                            } else if contains(self.bounds, pointer.position) {
                                self.set_open(false);
                            }
                        } else if contains(self.bounds, pointer.position) {
                            self.set_open(true);
                        }
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = false;
                        ctx.release_pointer();
                    }
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => match key.key {
                UiKey::Enter | UiKey::Space if !self.open => self.set_open(true),
                UiKey::Enter | UiKey::Space => {
                    self.set_open(false);
                    ctx.emit_action_value(
                        UiActionKind::SelectionChanged,
                        UiActionValue::Text(AnchorPresetPicker::NAMES[self.highlighted].into()),
                    );
                }
                UiKey::ArrowLeft if self.open => {
                    if !self.highlighted.is_multiple_of(AnchorPresetPicker::COLUMNS) {
                        self.highlighted -= 1;
                    }
                }
                UiKey::ArrowRight if self.open => {
                    if self.highlighted % AnchorPresetPicker::COLUMNS + 1
                        < AnchorPresetPicker::COLUMNS
                    {
                        self.highlighted += 1;
                    }
                }
                UiKey::ArrowUp if self.open => {
                    if self.highlighted >= AnchorPresetPicker::COLUMNS {
                        self.highlighted -= AnchorPresetPicker::COLUMNS;
                    }
                }
                UiKey::ArrowDown if self.open => {
                    if self.highlighted + AnchorPresetPicker::COLUMNS
                        < AnchorPresetPicker::NAMES.len()
                    {
                        self.highlighted += AnchorPresetPicker::COLUMNS;
                    }
                }
                UiKey::Escape if self.open => self.set_open(false),
                _ => return,
            },
            _ => return,
        }
        self.dirty = true;
        ctx.request_paint();
        ctx.stop_propagation();
    }
    fn render(&self, renderer: &mut Renderer) {
        let colors = self.theme.palette;
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(3.),
            Some(if self.hovered || self.open {
                colors.elevated
            } else {
                colors.field
            }),
            Some(StrokeStyle::new(
                if self.open {
                    colors.accent
                } else {
                    colors.border
                },
                1.,
            )),
        );
        let min = self.bounds.min + Vec2::new(8., (self.bounds.height() - 18.) * 0.5);
        paint_preset_icon(
            renderer,
            Rect::from_min_max(min, min + Vec2::splat(18.)),
            self.selected_index(),
            colors.muted,
            if self.enabled {
                colors.accent
            } else {
                colors.muted
            },
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(34., (self.bounds.height() - 14.) * 0.5),
            &self.value,
            if self.enabled {
                colors.text
            } else {
                colors.muted
            },
            12.,
            Some((self.bounds.width() - 54.).max(0.)),
        );
        let center = Vec2::new(
            self.bounds.max.x - 12.,
            (self.bounds.min.y + self.bounds.max.y) * 0.5,
        );
        draw_line(
            renderer,
            center + Vec2::new(-3., -1.5),
            center + Vec2::new(0., 1.5),
            StrokeStyle::new(colors.muted, 1.),
        );
        draw_line(
            renderer,
            center + Vec2::new(0., 1.5),
            center + Vec2::new(3., -1.5),
            StrokeStyle::new(colors.muted, 1.),
        );
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if self.enabled { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            layout_support: eui::layout::LayoutSupport::Slot,
            enabled: self.enabled,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for AnchorPresetPickerWidget {
    fn prepare_overlay(&mut self, viewport: Rect) {
        let next = AnchorPresetPicker::bounds(self.bounds, viewport);
        if self.popup != next {
            self.popup = next;
            self.dirty = true;
        }
    }
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.open
            .then(|| OverlayDescriptor::popup(OverlayKind::CustomPopup, self.popup))
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        self.set_open(false);
        Some(WidgetUpdate::default())
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if self.open {
            AnchorPresetPicker::paint_state(
                renderer,
                self.popup,
                self.selected_index(),
                Some(self.highlighted),
                &self.theme,
            );
        }
    }
}

impl eui::BoundedSemanticsWidget for AnchorPresetPickerWidget {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some("锚点预设".into()),
            description: Some(format!(
                "当前：{}；三列四行，九点或拉伸锚点预设",
                self.value
            )),
            expanded: Some(self.open),
            read_only: !self.enabled,
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for AnchorPresetPickerWidget {
    fn arrange_in_slot(&mut self, bounds: Rect) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiInput, UiScene};
    #[test]
    fn refresh_audit_value_and_popup_navigation_do_not_relayout_the_inspector() {
        let picker = AnchorPresetPickerWidget::new();
        let id = picker.id();
        let size = Vec2::new(300., 300.);
        let mut scene = UiScene::new(picker);
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<AnchorPresetPickerWidget>()
                .unwrap()
                .set_value("居中");
        });
        let changed = scene.update(size, UiInput::default());
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(changed.mesh_changed);
        scene.request_focus(id);
        scene.update(size, UiInput::default());
        let mut choices = Vec::new();
        for key in [UiKey::Enter, UiKey::ArrowRight, UiKey::Enter] {
            let frame = scene.update_with_event(
                size,
                UiInput::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(frame.mesh_changed);
            choices.extend(frame.actions.into_iter().map(|action| action.value));
        }
        assert_eq!(
            choices,
            [UiActionValue::Text(AnchorPresetPicker::NAMES[5].into())]
        );
        assert_eq!(
            scene.with_widget(id, |widget| {
                let picker = widget
                    .as_any()
                    .downcast_ref::<AnchorPresetPickerWidget>()
                    .unwrap();
                (picker.value().to_owned(), picker.is_open())
            }),
            Some(("居中".into(), false))
        );
        assert_eq!(
            scene
                .update(Vec2::new(340., 320.), UiInput::default())
                .timings
                .layout_passes,
            1
        );
        assert!(scene.with_widget(id, Widget::bounds).is_some());
    }
    #[test]
    fn scrolled_picker_popup_keeps_screen_bounds_and_routes_last_cell() {
        let picker = AnchorPresetPickerWidget::new();
        let id = picker.id();
        let mut column = eui::VBox::new();
        column.set_padding(Vec2::ZERO);
        column.set_spacing(0.);
        let mut spacer = eui::SizeBox::new();
        spacer.set_height(Some(200.));
        column.add_child(Box::new(spacer));
        let mut row = eui::SizeBox::new();
        row.set_height(Some(30.));
        row.set_width(Some(244.));
        row.set_padding(Vec2::ZERO);
        row.set_child(Box::new(picker));
        column.add_child(Box::new(row));
        let mut spacer = eui::SizeBox::new();
        spacer.set_height(Some(400.));
        column.add_child(Box::new(spacer));
        let mut scroll = eui::widgets::ScrollView::new();
        let scroll_id = scroll.id();
        scroll.set_padding(Vec2::ZERO);
        scroll.set_content(Box::new(column));
        let mut scene = UiScene::new(scroll);
        let size = Vec2::new(320., 300.);
        scene.update(size, UiInput::default());
        scene.with_widget_mut(scroll_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::widgets::ScrollView>()
                .unwrap()
                .set_scroll_offset(Vec2::new(0., 180.))
        });
        scene.update(size, UiInput::default());
        let translation = scene
            .with_widget(scroll_id, |widget| widget.children_translation())
            .unwrap();
        let trigger = scene.with_widget(id, |widget| widget.bounds()).unwrap();
        let click = |scene: &mut UiScene, position| {
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..Default::default()
                },
            );
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed: false,
                        released: true,
                    }),
                    ..Default::default()
                },
            )
        };
        click(&mut scene, (trigger.min + trigger.max) * 0.5 + translation);
        let popup = scene
            .with_widget(id, |widget| widget.overlay_descriptor().unwrap().bounds)
            .unwrap();
        assert!(popup.min.y + translation.y >= 0.);
        assert!(popup.max.y + translation.y <= size.y);
        assert_eq!(popup.height(), AnchorPresetPicker::HEIGHT);
        let cell = AnchorPresetPicker::cell(popup, 11);
        let frame = click(&mut scene, (cell.min + cell.max) * 0.5 + translation);
        assert!(
            matches!(frame.actions.as_slice(), [action] if action.value == UiActionValue::Text("全拉伸".into()))
        );
    }

    #[test]
    fn keyboard_navigation_starts_at_current_preset_and_steps_by_three_columns() {
        let mut picker = AnchorPresetPickerWidget::new();
        picker.set_value("居中");
        let id = picker.id();
        let mut scene = UiScene::new(picker);
        let size = Vec2::new(300., 300.);
        scene.request_focus(id);
        scene.update(size, UiInput::default());
        let press = |scene: &mut UiScene, key| {
            scene.update_with_event(
                size,
                Default::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            )
        };
        press(&mut scene, UiKey::Enter);
        press(&mut scene, UiKey::ArrowDown);
        let frame = press(&mut scene, UiKey::Enter);
        assert!(
            matches!(frame.actions.as_slice(), [action] if action.value == UiActionValue::Text("下中".into()))
        );
        // Selection is controlled by the author's projection, not optimistic local history.
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<AnchorPresetPickerWidget>()
                .unwrap()
                .value()
                .to_owned()),
            Some("居中".into())
        );
    }

    #[test]
    fn all_presets_have_separate_targets_and_popup_stays_in_viewport() {
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 400.));
        let row = Rect::from_min_max(Vec2::new(0., 370.), Vec2::new(300., 396.));
        let bounds = AnchorPresetPicker::bounds(row, viewport);
        assert!(bounds.min.y >= viewport.min.y && bounds.max.y <= viewport.max.y);
        for (index, name) in AnchorPresetPicker::NAMES.iter().enumerate() {
            let cell = AnchorPresetPicker::cell(bounds, index);
            let point = (cell.min + cell.max) * 0.5;
            assert_eq!(AnchorPresetPicker::hit(bounds, point), Some(*name));
        }
        let narrow = AnchorPresetPicker::bounds(
            Rect::from_min_max(Vec2::new(0., 40.), Vec2::new(180., 66.)),
            Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 400.)),
        );
        assert!(narrow.max.x <= 180.);
        let last = AnchorPresetPicker::cell(narrow, 11);
        assert_eq!(
            AnchorPresetPicker::hit(narrow, (last.min + last.max) * 0.5),
            Some("全拉伸")
        );
    }

    #[test]
    fn retained_picker_uses_a_detached_popup_and_emits_one_preset() {
        let picker = AnchorPresetPickerWidget::new();
        let id = picker.id();
        let mut box_layout = eui::SizeBox::new();
        box_layout.set_width(Some(244.));
        box_layout.set_height(Some(26.));
        box_layout.set_child(Box::new(picker));
        let mut scene = UiScene::new(box_layout);
        let size = Vec2::new(320., 200.);
        scene.update(size, UiInput::default());
        let click = |scene: &mut UiScene, point| {
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: point,
                        pressed: true,
                        released: false,
                    }),
                    pointer_pressed: true,
                    ..Default::default()
                },
            );
            scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: point,
                        pressed: false,
                        released: true,
                    }),
                    ..Default::default()
                },
            )
        };
        assert!(click(&mut scene, Vec2::new(120., 13.)).actions.is_empty());
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<AnchorPresetPickerWidget>()
                    .unwrap()
                    .is_open())
                .unwrap()
        );
        let popup = scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<AnchorPresetPickerWidget>()
                    .unwrap()
                    .popup
            })
            .unwrap();
        assert!(
            popup.height() > 100.,
            "popup must escape its 26px trigger row"
        );
        let frame = click(&mut scene, popup.min + Vec2::new(30., 18.));
        assert!(matches!(frame.actions.as_slice(), [action]
            if action.kind == UiActionKind::SelectionChanged
                && action.value == UiActionValue::Text("左上".into())));
        assert!(
            !scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<AnchorPresetPickerWidget>()
                    .unwrap()
                    .is_open())
                .unwrap()
        );
    }
}
