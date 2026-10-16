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
        self.paint_with_state(renderer, bounds, &eui::Theme::dark(), None, None, false);
    }

    fn paint_with_state(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        theme: &eui::Theme,
        hovered: Option<AlignmentChoice>,
        pressed: Option<AlignmentChoice>,
        focus_visible: bool,
    ) {
        if bounds.width() <= 0. || bounds.height() <= 0. {
            return;
        }
        let colors = theme.palette;
        renderer.draw_rounded_rect(bounds, 4., Some(colors.field), None);
        let width = bounds.width() / 4.;
        for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
            let cell = Rect::from_min_max(
                Vec2::new(bounds.min.x + width * index as f32, bounds.min.y),
                Vec2::new(bounds.min.x + width * (index + 1) as f32, bounds.max.y),
            );
            let inset = 2_f32.min(width * 0.1).min(bounds.height() * 0.1);
            let rect =
                Rect::from_min_max(cell.min + Vec2::splat(inset), cell.max - Vec2::splat(inset));
            let selected = self.selected == Some(choice);
            let hovered = self.enabled && hovered == Some(choice);
            if selected || hovered {
                renderer.draw_rounded_rect(
                    rect,
                    3.,
                    Some(if selected {
                        colors.elevated
                    } else {
                        colors.surface
                    }),
                    None,
                );
            }
            if hovered && pressed == Some(choice) {
                renderer.draw_rounded_rect(rect, 3., Some(colors.accent.with_alpha(35)), None);
            }
            let foreground = if !self.enabled {
                colors.muted.with_alpha(100)
            } else if selected || hovered {
                colors.text
            } else {
                colors.muted
            };
            let guide = foreground.with_alpha(if self.enabled { 160 } else { 65 });
            paint_alignment_icon(renderer, rect, self.axis, choice, foreground, guide);
        }
        if self.enabled && focus_visible {
            let inset = Vec2::splat(0.75);
            renderer.draw_rounded_rect(
                Rect::from_min_max(bounds.min + inset, bounds.max - inset),
                3.5,
                None,
                Some(StrokeStyle::new(colors.accent, 1.5)),
            );
        }
    }
}

/// All icons share one 18 px construction grid. Transposing that geometry makes
/// top/bottom alignment exactly match the left/right icon language.
fn alignment_icon_bars(choice: AlignmentChoice) -> [Rect; 2] {
    std::array::from_fn(|index| {
        let length = if choice == AlignmentChoice::Stretch || index == 0 {
            11.
        } else {
            7.
        };
        let start = match choice {
            AlignmentChoice::Start | AlignmentChoice::Stretch => 3.5,
            AlignmentChoice::Center => (18. - length) * 0.5,
            AlignmentChoice::End => 14.5 - length,
        };
        let y = 5. + index as f32 * 6.;
        Rect::from_min_max(Vec2::new(start, y), Vec2::new(start + length, y + 2.5))
    })
}

fn paint_alignment_icon(
    renderer: &mut Renderer,
    bounds: Rect,
    axis: AlignmentAxis,
    choice: AlignmentChoice,
    foreground: Color32,
    guide: Color32,
) {
    let scale = (bounds.width() / 18.).min(bounds.height() / 18.).min(1.);
    let origin = (bounds.min + bounds.max) * 0.5 - Vec2::splat(9. * scale);
    let transform = |point: Vec2| {
        origin
            + if axis == AlignmentAxis::Vertical {
                Vec2::new(point.y, point.x) * scale
            } else {
                point * scale
            }
    };
    let guides: &[f32] = match choice {
        AlignmentChoice::Start => &[2.],
        AlignmentChoice::Center => &[9.],
        AlignmentChoice::End => &[16.],
        AlignmentChoice::Stretch => &[2., 16.],
    };
    for &x in guides {
        for dash in 0..6 {
            let y = 1. + dash as f32 * 3.;
            let rect = Rect::from_min_max(
                transform(Vec2::new(x - 0.5, y)),
                transform(Vec2::new(x + 0.5, y + 1.5)),
            );
            renderer.draw_rect(rect, Some(guide), None);
        }
    }
    for bar in alignment_icon_bars(choice) {
        renderer.draw_rect(
            Rect::from_min_max(transform(bar.min), transform(bar.max)),
            Some(foreground),
            None,
        );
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
    hovered: Option<AlignmentChoice>,
    focus_visible: bool,
    theme: eui::Theme,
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
            hovered: None,
            focus_visible: false,
            theme: eui::Theme::dark(),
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
            self.hovered = None;
            self.focus_visible = false;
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
            description: Some(
                "依次为起点、居中、终点、拉伸；方向键切换，Home / End 选择首尾项".into(),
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
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        let hovered = picker.hit(self.bounds, pointer.position);
                        if self.hovered != hovered {
                            self.hovered = hovered;
                            self.dirty = true;
                        }
                    }
                    PointerEventKind::Leave => {
                        self.hovered = None;
                        self.dirty = true;
                    }
                    PointerEventKind::Down => {
                        self.pressed = picker.hit(self.bounds, pointer.position);
                        self.hovered = self.pressed;
                        self.focus_visible = false;
                        self.dirty = true;
                        if self.pressed.is_some() {
                            ctx.capture_pointer();
                            ctx.request_focus();
                        }
                    }
                    PointerEventKind::Up => {
                        let pressed = self.pressed.take();
                        self.dirty = true;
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
                        self.hovered = None;
                        self.dirty = true;
                        ctx.release_pointer();
                    }
                }
            }
            UiEventKind::Focus(focus) => {
                self.focus_visible =
                    focus.kind == eui::UiFocusEventKind::In && ctx.is_focus_visible();
                if focus.kind == eui::UiFocusEventKind::Out {
                    self.pressed = None;
                    ctx.release_pointer();
                }
                self.dirty = true;
            }
            UiEventKind::Key(key) if ctx.is_focused() => {
                self.focus_visible = true;
                self.dirty = true;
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
        .paint_with_state(
            renderer,
            self.bounds,
            &self.theme,
            self.hovered,
            self.pressed,
            self.focus_visible,
        );
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        self.dirty = true;
    }
    fn is_dirty(&self) -> bool {
        self.dirty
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
    fn refresh_audit_controlled_selection_only_paints_and_keeps_choice_routing() {
        let mut widget = AlignmentStripWidget::new(AlignmentAxis::Horizontal);
        widget.set_selected(Some(AlignmentChoice::Start));
        let id = widget.id();
        let size = Vec2::new(144., 24.);
        let mut scene = UiScene::new(widget);
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<AlignmentStripWidget>()
                .unwrap()
                .set_selected(Some(AlignmentChoice::End));
        });
        let changed = scene.update(size, UiInput::default());
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(changed.mesh_changed);
        for down in [true, false] {
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: Vec2::new(54., 12.),
                        pressed: down,
                        released: !down,
                    }),
                    pointer_pressed: down,
                    ..Default::default()
                },
            );
            assert_eq!(frame.timings.layout_passes, 0);
            if !down {
                assert!(matches!(frame.actions.as_slice(), [action]
                    if action.value == UiActionValue::Text("Center".into())));
            }
        }
        assert_eq!(
            scene.with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap()
                .selected()),
            Some(Some(AlignmentChoice::End))
        );
        let resized = Vec2::new(240., 24.);
        assert_eq!(
            scene
                .update(resized, UiInput::default())
                .timings
                .layout_passes,
            1
        );
        assert_eq!(
            scene.with_widget(id, Widget::bounds).unwrap().size(),
            resized
        );
    }
    #[test]
    fn icon_bars_share_the_requested_edge_or_center_and_stretch_both_edges() {
        for choice in AlignmentChoice::ALL {
            let [a, b] = alignment_icon_bars(choice);
            match choice {
                AlignmentChoice::Start => assert_eq!(a.min.x, b.min.x),
                AlignmentChoice::Center => {
                    assert_eq!((a.min.x + a.max.x) * 0.5, 9.);
                    assert_eq!((b.min.x + b.max.x) * 0.5, 9.);
                }
                AlignmentChoice::End => assert_eq!(a.max.x, b.max.x),
                AlignmentChoice::Stretch => {
                    assert_eq!(a.min.x, b.min.x);
                    assert_eq!(a.max.x, b.max.x);
                }
            }
            if choice != AlignmentChoice::Stretch {
                assert!(a.width() > b.width());
            }
        }
    }

    #[test]
    fn theme_and_disabled_state_preserve_the_controlled_selection() {
        let mut widget = AlignmentStripWidget::new(AlignmentAxis::Vertical);
        widget.set_selected(Some(AlignmentChoice::Center));
        widget.hovered = Some(AlignmentChoice::End);
        widget.pressed = Some(AlignmentChoice::End);
        widget.focus_visible = true;
        widget.mark_clean();
        let theme = eui::Theme::light();
        widget.apply_theme(&theme);
        assert_eq!(widget.theme.palette, theme.palette);
        assert_eq!(widget.selected(), Some(AlignmentChoice::Center));
        assert!(widget.is_dirty());
        widget.set_enabled(false);
        assert_eq!(widget.hovered, None);
        assert_eq!(widget.pressed, None);
        assert!(!widget.focus_visible);
        assert!(!widget.is_focusable());
        assert_eq!(widget.selected(), Some(AlignmentChoice::Center));
    }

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
