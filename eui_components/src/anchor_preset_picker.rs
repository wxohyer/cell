//! Presentation-only anchor presets; the author frontend owns conversion and commands.
use eui::{
    EventContext, OverlayDescriptor, OverlayDismissReason, OverlayKind, PointerButton,
    PointerEventKind, Renderer, StrokeStyle, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiKey, Widget, WidgetId, WidgetUpdate,
};
use math::{Color32, Rect, Vec2};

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
    pub const WIDTH: f32 = 244.;
    pub const HEIGHT: f32 = 88.;

    pub fn bounds(row: Rect, viewport: Rect) -> Rect {
        let width = Self::WIDTH.min((viewport.width() - 8.).max(80.));
        let x = (row.max.x - width - 4.).max(viewport.min.x + 4.);
        let y = (row.max.y + 2.)
            .min(viewport.max.y - Self::HEIGHT - 4.)
            .max(viewport.min.y + 4.);
        Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + Self::HEIGHT))
    }

    pub fn hit(bounds: Rect, point: Vec2) -> Option<&'static str> {
        if point.x < bounds.min.x
            || point.x >= bounds.max.x
            || point.y < bounds.min.y
            || point.y >= bounds.max.y
        {
            return None;
        }
        let column =
            ((point.x - bounds.min.x - 4.) / ((bounds.width() - 8.) / 4.)).floor() as isize;
        let row = ((point.y - bounds.min.y - 4.) / 27.).floor() as isize;
        if !(0..4).contains(&column) || !(0..3).contains(&row) {
            return None;
        }
        Self::NAMES.get(row as usize * 4 + column as usize).copied()
    }

    pub fn paint(renderer: &mut Renderer, bounds: Rect) {
        renderer.draw_rect(
            bounds,
            Some(Color32::from_rgb(28, 37, 47)),
            Some(StrokeStyle::new(Color32::from_rgb(90, 113, 132), 1.)),
        );
        let width = (bounds.width() - 8.) / 4.;
        for (index, label) in Self::NAMES.iter().enumerate() {
            let x = bounds.min.x + 4. + (index % 4) as f32 * width;
            let y = bounds.min.y + 4. + (index / 4) as f32 * 27.;
            let cell = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width - 3., y + 24.));
            renderer.draw_rect(
                cell,
                Some(Color32::from_rgb(45, 59, 73)),
                Some(StrokeStyle::new(Color32::from_rgb(69, 84, 99), 1.)),
            );
            renderer.draw_text(
                cell.min + Vec2::new(5., 4.),
                label,
                Color32::from_rgb(207, 221, 232),
                11.,
                None,
            );
        }
    }
}

/// A retained trigger with a detached 4×3 popup, usable inside a keyed
/// declarative Inspector row without changing surrounding row layout.
pub struct AnchorPresetPickerWidget {
    id: WidgetId,
    bounds: Rect,
    popup: Rect,
    open: bool,
    enabled: bool,
    pressed: bool,
    highlighted: usize,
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
            dirty: true,
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.open = false;
            }
            self.dirty = true;
        }
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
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
        Vec2::new(244., 26.)
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, bounds: Rect) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
    }
    fn is_focusable(&self) -> bool {
        self.enabled
    }
    fn is_enabled(&self) -> bool {
        self.enabled
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some("锚点预设".into()),
            description: Some("选择九点或拉伸锚点预设".into()),
            expanded: Some(self.open),
            read_only: !self.enabled,
            ..Default::default()
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) if pointer.button == PointerButton::Primary => {
                match pointer.kind {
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
                    _ => {}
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
                    self.highlighted = self.highlighted.saturating_sub(1)
                }
                UiKey::ArrowRight if self.open => self.highlighted = (self.highlighted + 1).min(11),
                UiKey::ArrowUp if self.open => {
                    self.highlighted = self.highlighted.saturating_sub(4)
                }
                UiKey::ArrowDown if self.open => self.highlighted = (self.highlighted + 4).min(11),
                UiKey::Escape if self.open => self.set_open(false),
                _ => return,
            },
            _ => {}
        }
    }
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
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        self.set_open(false);
        Some(WidgetUpdate::default())
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_text(
            self.bounds.min + Vec2::new(0., 5.),
            "锚点预设   点击选择 ▾",
            Color32::from_rgb(187, 194, 206),
            12.,
            None,
        );
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if self.open {
            AnchorPresetPicker::paint(renderer, self.popup);
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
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
    use eui::{PointerState, UiInput, UiScene};
    #[test]
    fn all_presets_have_separate_targets_and_popup_stays_in_viewport() {
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 400.));
        let row = Rect::from_min_max(Vec2::new(0., 370.), Vec2::new(300., 396.));
        let bounds = AnchorPresetPicker::bounds(row, viewport);
        assert!(bounds.min.y >= viewport.min.y && bounds.max.y <= viewport.max.y);
        for (index, name) in AnchorPresetPicker::NAMES.iter().enumerate() {
            let point = bounds.min
                + Vec2::new(
                    4. + (index % 4) as f32 * 59. + 20.,
                    4. + (index / 4) as f32 * 27. + 12.,
                );
            assert_eq!(AnchorPresetPicker::hit(bounds, point), Some(*name));
        }
        let narrow = AnchorPresetPicker::bounds(
            Rect::from_min_max(Vec2::new(0., 40.), Vec2::new(180., 66.)),
            Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 400.)),
        );
        assert!(narrow.max.x <= 180.);
        assert_eq!(
            AnchorPresetPicker::hit(
                narrow,
                narrow.min + Vec2::new(4. + 3.5 * 41., 4. + 2.5 * 27.)
            ),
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
