//! Compact alignment choices for narrow, retained Inspector rows.
use eui::{
    EventContext, PointerButton, PointerEventKind, Renderer, StrokeStyle, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey, Widget, WidgetId,
};
use math::{Color32, Rect, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentAxis {
    Horizontal,
    Vertical,
    Cross,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentChoice {
    Start,
    Center,
    End,
    Stretch,
}
impl AlignmentChoice {
    pub const ALL: [Self; 4] = [Self::Start, Self::Center, Self::End, Self::Stretch];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Center => "Center",
            Self::End => "End",
            Self::Stretch => "Stretch",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.name().eq_ignore_ascii_case(value))
    }
}
/// Presentation-only geometry. The owning editor validates the current Slot and
/// converts a choice into one revision-bound Project Command.
pub struct AlignmentStrip {
    pub axis: AlignmentAxis,
    pub selected: Option<AlignmentChoice>,
    pub enabled: bool,
}
impl AlignmentStrip {
    pub const WIDTH: f32 = 144.;
    pub const HEIGHT: f32 = 24.;
    pub fn bounds(row: Rect) -> Rect {
        let right = (row.max.x - 8.).max(row.min.x);
        Rect::from_min_max(
            Vec2::new((right - Self::WIDTH).max(row.min.x), row.min.y),
            Vec2::new(right, row.min.y + Self::HEIGHT),
        )
    }
    pub fn hit(&self, bounds: Rect, point: Vec2) -> Option<AlignmentChoice> {
        if !self.enabled
            || point.x < bounds.min.x
            || point.x >= bounds.max.x
            || point.y < bounds.min.y
            || point.y >= bounds.max.y
        {
            return None;
        }
        let index = ((point.x - bounds.min.x) / (bounds.width() / 4.)).floor() as usize;
        AlignmentChoice::ALL.get(index).copied()
    }
    pub fn paint(&self, renderer: &mut Renderer, bounds: Rect) {
        let labels = match self.axis {
            AlignmentAxis::Horizontal => ["左", "中", "右", "拉伸"],
            AlignmentAxis::Vertical => ["上", "中", "下", "拉伸"],
            AlignmentAxis::Cross => ["起", "中", "末", "填充"],
        };
        let width = bounds.width() / 4.;
        for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
            let rect = Rect::from_min_max(
                Vec2::new(bounds.min.x + width * index as f32, bounds.min.y),
                Vec2::new(bounds.min.x + width * (index + 1) as f32 - 2., bounds.max.y),
            );
            let selected = self.selected == Some(choice);
            let fill = if selected {
                Color32::from_rgb(40, 103, 135)
            } else {
                Color32::from_rgb(42, 53, 65)
            };
            let border = if selected {
                Color32::from_rgb(91, 166, 205)
            } else {
                Color32::from_rgb(69, 84, 99)
            };
            renderer.draw_rect(rect, Some(fill), Some(StrokeStyle::new(border, 1.)));
            renderer.draw_text(
                rect.min + Vec2::new(6., 4.),
                labels[index],
                if self.enabled {
                    Color32::from_rgb(206, 219, 231)
                } else {
                    Color32::from_rgb(125, 139, 153)
                },
                11.,
                None,
            );
        }
    }
}

/// Retained control for declarative Inspector rows. It emits only a display
/// choice; the editor owns the frozen Slot lease and author command.
pub struct AlignmentStripWidget {
    id: WidgetId,
    bounds: Rect,
    axis: AlignmentAxis,
    selected: Option<AlignmentChoice>,
    enabled: bool,
    pressed: Option<AlignmentChoice>,
    dirty: bool,
}

impl AlignmentStripWidget {
    pub fn new(axis: AlignmentAxis) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            axis,
            selected: None,
            enabled: true,
            pressed: None,
            dirty: true,
        }
    }
    pub fn set_selected(&mut self, selected: Option<AlignmentChoice>) {
        if self.selected != selected {
            self.selected = selected;
            self.dirty = true;
        }
    }
    pub fn set_axis(&mut self, axis: AlignmentAxis) {
        if self.axis != axis {
            self.axis = axis;
            self.dirty = true;
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.pressed = None;
            self.dirty = true;
        }
    }
    pub fn selected(&self) -> Option<AlignmentChoice> {
        self.selected
    }
}

impl Widget for AlignmentStripWidget {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(AlignmentStrip::WIDTH, AlignmentStrip::HEIGHT)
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
            role: eui::SemanticsRole::Group,
            label: Some(
                match self.axis {
                    AlignmentAxis::Horizontal => "水平对齐",
                    AlignmentAxis::Vertical => "垂直对齐",
                    AlignmentAxis::Cross => "交叉对齐",
                }
                .into(),
            ),
            value: self.selected.map(|choice| choice.name().into()),
            read_only: !self.enabled,
            ..Default::default()
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        let picker = AlignmentStrip {
            axis: self.axis,
            selected: self.selected,
            enabled: self.enabled,
        };
        match &event.kind {
            UiEventKind::Pointer(pointer) if pointer.button == PointerButton::Primary => {
                match pointer.kind {
                    PointerEventKind::Down => {
                        self.pressed = picker.hit(self.bounds, pointer.position);
                        if self.pressed.is_some() {
                            ctx.capture_pointer();
                            ctx.request_focus();
                        }
                    }
                    PointerEventKind::Up => {
                        let pressed = self.pressed.take();
                        ctx.release_pointer();
                        if let Some(choice) = pressed.filter(|choice| {
                            picker.hit(self.bounds, pointer.position) == Some(*choice)
                        }) {
                            ctx.emit_action_value(
                                UiActionKind::SelectionChanged,
                                UiActionValue::Text(choice.name().into()),
                            );
                        }
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = None;
                        ctx.release_pointer();
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                let index = self
                    .selected
                    .and_then(|selected| {
                        AlignmentChoice::ALL
                            .iter()
                            .position(|choice| *choice == selected)
                    })
                    .unwrap_or(0);
                let choice = match key.key {
                    UiKey::ArrowLeft | UiKey::ArrowUp => {
                        AlignmentChoice::ALL[index.saturating_sub(1)]
                    }
                    UiKey::ArrowRight | UiKey::ArrowDown => {
                        AlignmentChoice::ALL[(index + 1).min(3)]
                    }
                    UiKey::Home => AlignmentChoice::Start,
                    UiKey::End => AlignmentChoice::Stretch,
                    _ => return,
                };
                ctx.emit_action_value(
                    UiActionKind::SelectionChanged,
                    UiActionValue::Text(choice.name().into()),
                );
                ctx.stop_propagation();
            }
            _ => {}
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        AlignmentStrip {
            axis: self.axis,
            selected: self.selected,
            enabled: self.enabled,
        }
        .paint(renderer, self.bounds);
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
    fn four_choices_have_stable_hit_regions_and_disabled_does_not_emit() {
        let row = Rect::from_min_max(Vec2::new(0., 0.), Vec2::new(280., 26.));
        let bounds = AlignmentStrip::bounds(row);
        let picker = AlignmentStrip {
            axis: AlignmentAxis::Horizontal,
            selected: None,
            enabled: true,
        };
        assert_eq!(bounds.width(), 144.);
        for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
            assert_eq!(
                picker.hit(
                    bounds,
                    Vec2::new(bounds.min.x + index as f32 * 36. + 18., 12.)
                ),
                Some(choice)
            );
        }
        assert_eq!(
            AlignmentChoice::parse("center"),
            Some(AlignmentChoice::Center)
        );
        assert_eq!(
            AlignmentStrip {
                enabled: false,
                ..picker
            }
            .hit(bounds, Vec2::new(150., 12.)),
            None
        );
    }

    #[test]
    fn retained_alignment_widget_emits_one_device_independent_choice() {
        let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
        widget.set_selected(Some(AlignmentChoice::Start));
        let mut scene = UiScene::new(widget);
        scene.update(Vec2::new(144., 24.), UiInput::default());
        let point = Vec2::new(90., 12.);
        let press = scene.update(
            Vec2::new(144., 24.),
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
        assert!(press.actions.is_empty());
        let release = scene.update(
            Vec2::new(144., 24.),
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        assert!(matches!(release.actions.as_slice(), [action]
            if action.kind == UiActionKind::SelectionChanged
                && action.value == UiActionValue::Text("End".into())));
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap()
                .selected(),
            Some(AlignmentChoice::Start)
        );
    }

    #[test]
    fn declarative_alignment_tag_builds_the_same_retained_control() {
        let mut factories = eui::WidgetFactoryRegistry::new();
        crate::register_declarative_factories(&mut factories).unwrap();
        let document =
            eui::UiDocument::parse(r#"<AlignmentStrip axis="vertical" selected="Center"/>"#)
                .unwrap();
        let mut output = document
            .build(&eui::StyleSheet::default(), &factories)
            .unwrap();
        let root = output.take_root();
        let widget = root
            .as_any()
            .downcast_ref::<AlignmentStripWidget>()
            .unwrap();
        assert_eq!(widget.selected(), Some(AlignmentChoice::Center));
        assert_eq!(widget.semantics().label.as_deref(), Some("垂直对齐"));
    }
}
