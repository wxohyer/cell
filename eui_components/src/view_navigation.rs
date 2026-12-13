//! Camera-independent orientation presentation. The host owns and updates the camera.
use eui::{WidgetExt, WidgetSurface};
use eui::layout::LayoutSupport;
use eui::{
    Button, EventContext, HitTestBehavior, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, PointerEventKind, Renderer, StrokeStyle, UiAction, UiActionKind, UiEvent,
    UiEventKind, UiEventPhase, Widget, WidgetId, WidgetSemantics,
};
use math::{Color32, CornerRadii, Rect, Vec2};

/// Signed axes in a Y-up host. Labels follow the side facing the observer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationAxis {
    PositiveX,
    NegativeX,
    PositiveY,
    NegativeY,
    PositiveZ,
    NegativeZ,
}
impl NavigationAxis {
    pub const ALL: [Self; 6] = [
        Self::PositiveX,
        Self::NegativeX,
        Self::PositiveY,
        Self::NegativeY,
        Self::PositiveZ,
        Self::NegativeZ,
    ];
    fn index(self) -> usize {
        Self::ALL.iter().position(|v| *v == self).unwrap()
    }
    fn label(self) -> &'static str {
        match self {
            Self::PositiveX => "右视图",
            Self::NegativeX => "左视图",
            Self::PositiveY => "顶视图",
            Self::NegativeY => "底视图",
            Self::PositiveZ => "前视图",
            Self::NegativeZ => "后视图",
        }
    }
    fn default_label(self) -> &'static str {
        match self {
            Self::PositiveX => "X",
            Self::PositiveY => "Y",
            Self::PositiveZ => "Z",
            Self::NegativeX | Self::NegativeY | Self::NegativeZ => "",
        }
    }
    fn hover_label(self) -> &'static str {
        match self {
            Self::PositiveX => "X",
            Self::NegativeX => "-X",
            Self::PositiveY => "Y",
            Self::NegativeY => "-Y",
            Self::PositiveZ => "Z",
            Self::NegativeZ => "-Z",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewNavigationAction {
    SelectAxis(NavigationAxis),
    ToggleProjection,
}

/// Screen-space basis and selected mode, supplied by the host. No camera or renderer dependency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewNavigationModel {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub back: [f32; 3],
    pub orthographic: bool,
    pub selected: Option<NavigationAxis>,
}
impl Default for ViewNavigationModel {
    fn default() -> Self {
        Self {
            right: [1., 0., 0.],
            up: [0., 1., 0.],
            back: [0., 0., 1.],
            orthographic: false,
            selected: None,
        }
    }
}

struct AxisButton {
    button: Button,
    axis: NavigationAxis,
}
impl Widget for AxisButton {
    fn preferred_size(&self) -> Vec2 {
        Vec2::splat(20.)
    }
    fn id(&self) -> WidgetId {
        self.button.id()
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.button
            .arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        self.button.render(renderer);
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.button.handle_event(ctx, event);
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        self.button.invalidation()
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: self.button.focus_policy(),
            layout_support: LayoutSupport::Slot,
            needs_frame: self.button.needs_frame(),
            ..eui::WidgetPolicy::DEFAULT
        }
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

impl eui::BoundedSemanticsWidget for AxisButton {
    fn semantics(&self) -> WidgetSemantics {
        let mut s = self.button.semantics();
        s.label = Some(self.axis.label().into());
        s
    }
}

impl eui::WidgetSurface for AxisButton {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.button.arrange_in_slot(rect);
    }
}

/// Six native buttons, depth-ordered for paint/hit testing, plus a projection button.
/// When opposite endpoints overlap, the front endpoint wins; hosts may toggle an already
/// selected axis to its opposite. All six endpoints remain independently keyboard accessible.
pub struct ViewNavigation {
    id: WidgetId,
    axes: [AxisButton; 6],
    projection: Button,
    order: [usize; 6],
    model: ViewNavigationModel,
    bounds: Rect,
    viewport: Rect,
    hover: Option<usize>,
    palette: eui::ThemePalette,
    axis_palette: fn(&eui::Theme) -> [Color32; 3],
    colors: [Color32; 3],
    dirty: bool,
    layout_dirty: bool,
}
impl ViewNavigation {
    pub fn new(model: ViewNavigationModel) -> Self {
        Self::with_axis_palette(model, &eui::Theme::default(), |theme| {
            [
                theme.palette.danger,
                theme.palette.success,
                theme.palette.accent,
            ]
        })
    }

    /// Keep native buttons and orientation stems in sync with the host's X, Y, Z ink.
    pub fn with_axis_palette(
        model: ViewNavigationModel,
        theme: &eui::Theme,
        axis_palette: fn(&eui::Theme) -> [Color32; 3],
    ) -> Self {
        let mut this = Self {
            id: WidgetId::new_v4(),
            axes: std::array::from_fn(|i| AxisButton {
                button: Button::new(["X", "X", "Y", "Y", "Z", "Z"][i]),
                axis: NavigationAxis::ALL[i],
            }),
            projection: Button::new("透视"),
            order: [5, 0, 1, 2, 3, 4],
            model: ViewNavigationModel::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            hover: None,
            palette: theme.palette,
            axis_palette,
            colors: axis_palette(theme),
            dirty: true,
            layout_dirty: true,
        };
        this.set_model(model);
        this.apply_theme(theme);
        this.update_axis_labels();
        this
    }
    pub fn model(&self) -> ViewNavigationModel {
        self.model
    }
    pub fn axis_button_id(&self, axis: NavigationAxis) -> WidgetId {
        self.axes[axis.index()].id()
    }
    pub fn projection_button_id(&self) -> WidgetId {
        self.projection.id()
    }
    pub fn action(&self, action: &UiAction) -> Option<ViewNavigationAction> {
        if action.kind != UiActionKind::Activated {
            return None;
        }
        if action.source == self.projection.id() {
            return Some(ViewNavigationAction::ToggleProjection);
        }
        self.axes
            .iter()
            .find(|b| b.id() == action.source)
            .map(|b| ViewNavigationAction::SelectAxis(b.axis))
    }
    pub fn set_model(&mut self, model: ViewNavigationModel) {
        if model == self.model
            || !model
                .right
                .iter()
                .chain(&model.up)
                .chain(&model.back)
                .all(|v| v.is_finite() && v.abs() <= 1.001)
        {
            return;
        }
        self.model = model;
        self.projection.set_label(if model.orthographic {
            "正交"
        } else {
            "透视"
        });
        self.order.sort_by(|a, b| {
            let depth = |i: usize| model.back[i / 2] * if i.is_multiple_of(2) { 1. } else { -1. };
            depth(*a).total_cmp(&depth(*b))
        });
        self.style_buttons();
        self.update_axis_labels();
        self.arrange_in_slot(self.bounds);
        self.dirty = true;
    }
    fn style_buttons(&mut self) {
        for (i, axis) in self.axes.iter_mut().enumerate() {
            let color = self.colors[i / 2];
            let style = axis.button.style_mut();
            style.min_size = Vec2::ZERO;
            style.padding = Vec2::ZERO;
            style.font_size = 10.;
            style.corner_radii = CornerRadii::same(20.);
            let face = self.palette.surface;
            let positive = i % 2 == 0;
            style.normal.background = if positive { color } else { face };
            style.normal.text_color = if positive { face } else { color };
            style.normal.border_color = Some(if self.model.selected == Some(axis.axis) {
                self.palette.text
            } else {
                color
            });
            style.border_width = if self.model.selected == Some(axis.axis) {
                2.
            } else {
                1.
            };
            for visual in [&mut style.hover, &mut style.focus, &mut style.pressed] {
                *visual = style.normal;
                visual.border_color = Some(self.palette.text);
                visual.text_color = face;
                visual.background = color;
            }
            style.pressed.background = self.palette.text;
        }
        let style = self.projection.style_mut();
        style.min_size = Vec2::ZERO;
        style.padding = Vec2::ZERO;
        style.font_size = 11.;
        style.corner_radii = CornerRadii::same(4.);
    }
    fn update_axis_labels(&mut self) {
        let hover = self.hover;
        for (index, axis) in self.axes.iter_mut().enumerate() {
            let label = hover
                .filter(|hover| *hover == index)
                .map(|_| axis.axis.hover_label())
                .unwrap_or_else(|| axis.axis.default_label());
            if axis.button.label() != label {
                axis.button.set_label(label);
                // Endpoint slots stay 20x20. Recenter the changed label locally,
                // without asking ancestors to lay out the entire workbench.
                axis.arrange_in_slot(axis.bounds());
            }
            axis.button.set_hovered(hover == Some(index));
        }
    }
    fn center(&self) -> Vec2 {
        self.bounds.min + Vec2::new(self.bounds.width() * 0.5, 42.)
    }
    fn tooltip(&self) -> Option<(Rect, String)> {
        let i = self.hover?;
        let text = if i == 6 {
            "切换正交 / 透视投影".to_owned()
        } else {
            let axis = self.axes[i].axis;
            if self.model.selected == Some(axis) {
                format!("{} · 再次点击反向", axis.label())
            } else {
                axis.label().to_owned()
            }
        };
        let size = Vec2::new((text.chars().count() as f32 * 12. + 20.).min(280.), 30.);
        let min = Vec2::new(
            (self.bounds.max.x - size.x).max(self.viewport.min.x),
            (self.bounds.max.y + 4.).min((self.viewport.max.y - size.y).max(self.viewport.min.y)),
        );
        Some((Rect::from_min_max(min, min + size), text))
    }
}
impl Widget for ViewNavigation {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::splat(104.)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            return;
        }
        if let UiEventKind::Pointer(p) = &event.kind {
            let contains = |r: Rect| {
                p.position.x >= r.min.x
                    && p.position.x < r.max.x
                    && p.position.y >= r.min.y
                    && p.position.y < r.max.y
            };
            let hover = if matches!(p.kind, PointerEventKind::Leave | PointerEventKind::Cancel) {
                None
            } else if contains(self.projection.bounds()) {
                Some(6)
            } else {
                self.order
                    .iter()
                    .rev()
                    .copied()
                    .find(|i| contains(self.axes[*i].bounds()))
            };
            if self.hover != hover {
                self.hover = hover;
                self.update_axis_labels();
                self.dirty = true;
                ctx.request_paint();
            }
            ctx.stop_propagation();
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.hover.is_some() {
            renderer.draw_circle(
                self.center(),
                40.,
                Some(self.palette.surface.with_alpha(76)),
                Some(StrokeStyle::new(self.palette.border.with_alpha(150), 1.)),
            );
        }
        for i in self.order {
            let b = &self.axes[i];
            let end = (b.bounds().min + b.bounds().max) * 0.5;
            if i % 2 == 0 {
                renderer.draw_polyline_aa(
                    &[self.center(), end],
                    StrokeStyle::new(self.colors[i / 2], 2.),
                );
            }
            renderer.render_widget(b);
        }
        renderer.render_widget(&self.projection);
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for i in self.order {
            visitor(&self.axes[i]);
        }
        visitor(&self.projection);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for i in self.order {
            visitor(&mut self.axes[i]);
        }
        visitor(&mut self.projection);
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.palette = theme.palette;
        self.colors = (self.axis_palette)(theme);
        *self.projection.style_mut() = eui::widgets::ButtonStyle::from_theme(theme);
        self.style_buttons();
        self.arrange_in_slot(self.bounds);
        self.dirty = true;
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.layout_dirty {
            eui::WidgetInvalidation::Layout
        } else if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        for b in &mut self.axes {
            b.mark_clean();
        }
        self.projection.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::SelfAndChildren,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for ViewNavigation {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let (bounds, _) = self.tooltip()?;
        Some(OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some((rect, label)) = self.tooltip() {
            renderer.draw_rounded_rect(
                rect,
                CornerRadii::same(4.),
                Some(self.palette.surface),
                Some(StrokeStyle::new(self.palette.border, 1.)),
            );
            renderer.draw_text(
                rect.min + Vec2::new(10., 7.),
                &label,
                self.palette.text,
                12.,
                Some(rect.width() - 20.),
            );
        }
    }
}

impl eui::WidgetSurface for ViewNavigation {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        let center = self.center();
        for (i, axis) in self.axes.iter_mut().enumerate() {
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let pos =
                center + Vec2::new(self.model.right[i / 2], -self.model.up[i / 2]) * (29. * sign);
            axis.arrange_in_slot(Rect::from_center_size(pos, Vec2::splat(20.)));
        }
        self.projection.arrange_in_slot(Rect::from_min_max(
            rect.min + Vec2::new(22., 82.),
            rect.min + Vec2::new(82., 103.),
        ));
        self.dirty = true;
        self.layout_dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiInput, UiScene};
    const SIZE: Vec2 = Vec2::new(104., 104.);

    #[test]
    fn orientation_ink_and_projection_button_follow_the_same_theme() {
        let mut nav = ViewNavigation::new(ViewNavigationModel::default());
        for theme in [eui::Theme::light(), eui::Theme::dark()] {
            nav.apply_theme(&theme);
            let face = theme.palette.surface;
            assert_eq!(nav.projection.style().normal.background, face);
            for i in 0..3 {
                let positive = nav.axes[i * 2].button.style().normal;
                let negative = nav.axes[i * 2 + 1].button.style().normal;
                assert_eq!(positive.background, nav.colors[i]);
                assert_eq!(positive.text_color, face);
                assert_eq!(negative.background, face);
                assert_eq!(negative.border_color, Some(nav.colors[i]));
            }
        }
    }
    fn pointer(point: Vec2, down: bool, up: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: down,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }
    fn decode(scene: &UiScene, id: WidgetId, actions: &[UiAction]) -> Vec<ViewNavigationAction> {
        scene
            .with_widget(id, |w| {
                actions
                    .iter()
                    .filter_map(|a| {
                        w.as_any()
                            .downcast_ref::<ViewNavigation>()
                            .unwrap()
                            .action(a)
                    })
                    .collect()
            })
            .unwrap()
    }
    #[test]
    fn hover_click_and_camera_model_changes_only_paint_fixed_slots() {
        let nav = ViewNavigation::new(ViewNavigationModel::default());
        let id = nav.id();
        let x = nav.axis_button_id(NavigationAxis::PositiveX);
        let z = nav.axis_button_id(NavigationAxis::PositiveZ);
        let projection = nav.projection_button_id();
        let mut scene = UiScene::new(nav);
        assert_eq!(
            scene.update(SIZE, UiInput::default()).timings.layout_passes,
            1
        );
        let x_before = scene.with_widget(x, Widget::bounds).unwrap();
        let z_before = scene.with_widget(z, Widget::bounds).unwrap();
        assert_eq!((x_before.min + x_before.max) * 0.5, Vec2::new(81., 42.));

        // The negative endpoint changes from an empty label to "-X". The label
        // needs local text recentering, while its allocated endpoint slot is fixed.
        for input in [
            pointer(Vec2::new(23., 42.), false, false),
            pointer(Vec2::new(23., 42.), true, false),
            pointer(Vec2::new(23., 42.), false, true),
        ] {
            let frame = scene.update(SIZE, input);
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(
                frame.mesh_changed,
                "hover/press/release must produce fresh paint"
            );
            if !frame.actions.is_empty() {
                assert!(
                    decode(&scene, id, &frame.actions)
                        .iter()
                        .all(|action| *action
                            == ViewNavigationAction::SelectAxis(NavigationAxis::NegativeX))
                );
            }
        }
        assert_eq!(scene.with_widget(x, Widget::bounds), Some(x_before));
        assert_eq!(scene.with_widget(z, Widget::bounds), Some(z_before));
        assert_eq!(
            scene.with_widget(id, |widget| {
                let nav = widget.as_any().downcast_ref::<ViewNavigation>().unwrap();
                nav.axes[1].button.label().to_owned()
            }),
            Some("-X".into())
        );
        // Animation frames must also retain Paint classification after the input ends.
        for _ in 0..12 {
            let frame = scene.update(
                SIZE,
                UiInput {
                    delta_seconds: 0.05,
                    ..pointer(Vec2::new(23., 42.), false, false)
                },
            );
            assert_eq!(frame.timings.layout_passes, 0);
        }

        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ViewNavigation>()
                .unwrap()
                .set_model(ViewNavigationModel {
                    right: [0., 0., -1.],
                    up: [0., 1., 0.],
                    back: [1., 0., 0.],
                    orthographic: true,
                    selected: Some(NavigationAxis::PositiveZ),
                });
        });
        let model_frame = scene.update(SIZE, UiInput::default());
        assert_eq!(model_frame.timings.layout_passes, 0);
        assert!(model_frame.mesh_changed);
        let z_rotated = scene.with_widget(z, Widget::bounds).unwrap();
        assert_eq!((z_rotated.min + z_rotated.max) * 0.5, Vec2::new(23., 42.));
        assert_eq!(
            scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ViewNavigation>()
                    .unwrap()
                    .projection
                    .label()
                    .to_owned()
            }),
            Some("正交".into())
        );
        // Hit testing follows the newly projected endpoint without a root layout.
        scene.update(SIZE, pointer(Vec2::new(23., 42.), true, false));
        let activated = scene.update(SIZE, pointer(Vec2::new(23., 42.), false, true));
        assert_eq!(activated.timings.layout_passes, 0);
        assert_eq!(
            decode(&scene, id, &activated.actions),
            [ViewNavigationAction::SelectAxis(NavigationAxis::PositiveZ)]
        );
        let projection_bounds = scene.with_widget(projection, Widget::bounds).unwrap();
        let projection_point = (projection_bounds.min + projection_bounds.max) * 0.5;
        scene.update(SIZE, pointer(projection_point, true, false));
        let activated = scene.update(SIZE, pointer(projection_point, false, true));
        assert_eq!(activated.timings.layout_passes, 0);
        assert_eq!(
            decode(&scene, id, &activated.actions),
            [ViewNavigationAction::ToggleProjection]
        );

        // External slot changes still traverse the ordinary layout path, with stable IDs.
        let resized = Vec2::new(152., 132.);
        let frame = scene.update(resized, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 1);
        let z_resized = scene.with_widget(z, Widget::bounds).unwrap();
        assert_eq!((z_resized.min + z_resized.max) * 0.5, Vec2::new(47., 42.));
        assert_eq!(
            scene.with_widget(id, Widget::bounds).unwrap().size(),
            resized
        );
        assert!(scene.with_widget(projection, Widget::bounds).is_some());
    }

    #[test]
    fn default_front_endpoint_wins_overlap_and_all_axes_accept_keyboard() {
        let nav = ViewNavigation::new(ViewNavigationModel::default());
        let id = nav.id();
        let buttons = NavigationAxis::ALL.map(|a| (a, nav.axis_button_id(a)));
        let mut scene = UiScene::new(nav);
        scene.update(SIZE, UiInput::default());
        assert_eq!(scene.duplicate_widget_ids().count(), 0);
        scene.update(SIZE, pointer(Vec2::new(52., 42.), true, false));
        let frame = scene.update(SIZE, pointer(Vec2::new(52., 42.), false, true));
        assert_eq!(
            decode(&scene, id, &frame.actions),
            [ViewNavigationAction::SelectAxis(NavigationAxis::PositiveZ)]
        );
        let mut runtime = eui::UiRuntime::new(scene);
        // The dev-only input dependency drives canonical keyboard edges here;
        // ViewNavigation production remains independent of input and host policy.
        let mut input = input::UiInputCollector::default();
        for (axis, button) in buttons {
            assert_eq!(
                runtime.scene().with_widget(button, |w| w.semantics().label),
                Some(Some(axis.label().into()))
            );
            runtime.scene_mut().request_focus(button);
            runtime.update(SIZE);
            assert_eq!(runtime.scene().focused_widget(), Some(button));
            // Native Buttons activate Space on release, not on the down edge.
            // Consume the same ordered canonical key edges as the real Host.
            input.key_input(input::UiInputKey::Space, true, false);
            let down = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
            assert!(decode(runtime.scene(), id, &down.actions).is_empty());
            input.key_input(input::UiInputKey::Space, false, false);
            let released = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
            assert_eq!(
                decode(runtime.scene(), id, &released.actions),
                [ViewNavigationAction::SelectAxis(axis)]
            );
            let idle = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
            assert!(decode(runtime.scene(), id, &idle.actions).is_empty());
        }
    }
    #[test]
    fn hover_tooltip_and_animation_settle_without_new_input() {
        let nav = ViewNavigation::new(ViewNavigationModel::default());
        let id = nav.id();
        let mut scene = UiScene::new(nav);
        scene.update(SIZE, UiInput::default());
        assert_eq!(
            scene.with_widget(id, |w| {
                let nav = w.as_any().downcast_ref::<ViewNavigation>().unwrap();
                (
                    nav.axes[0].button.label().to_owned(),
                    nav.axes[1].button.label().to_owned(),
                )
            }),
            Some(("X".to_owned(), String::new()))
        );
        let frame = scene.update(
            SIZE,
            UiInput {
                delta_seconds: 0.001,
                ..pointer(Vec2::new(81., 42.), false, false)
            },
        );
        assert!(frame.animations_active);
        assert_eq!(
            scene.with_widget(id, |w| {
                w.as_any().downcast_ref::<ViewNavigation>().unwrap().axes[0]
                    .button
                    .label()
                    .to_owned()
            }),
            Some("X".to_owned())
        );
        assert_eq!(
            scene.with_widget(id, |w| {
                let nav = w.as_any().downcast_ref::<ViewNavigation>().unwrap();
                (
                    nav.axes[0].button.is_hovered(),
                    nav.axes[1].button.label().to_owned(),
                )
            }),
            Some((true, String::new()))
        );
        let _ = scene.update(
            SIZE,
            UiInput {
                delta_seconds: 0.001,
                ..pointer(Vec2::new(23., 42.), false, false)
            },
        );
        assert_eq!(
            scene.with_widget(id, |w| {
                let nav = w.as_any().downcast_ref::<ViewNavigation>().unwrap();
                (
                    nav.axes[0].button.label().to_owned(),
                    nav.axes[1].button.label().to_owned(),
                )
            }),
            Some(("X".to_owned(), "-X".to_owned()))
        );
        scene.update(
            SIZE,
            UiInput {
                delta_seconds: 0.001,
                ..pointer(Vec2::new(81., 42.), false, false)
            },
        );
        let tooltip = scene
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<ViewNavigation>()
                    .unwrap()
                    .tooltip()
            })
            .flatten()
            .unwrap();
        assert_eq!(tooltip.1, "右视图");
        let frame = scene.update(
            SIZE,
            UiInput {
                delta_seconds: 0.01,
                ..pointer(Vec2::new(81., 42.), false, false)
            },
        );
        assert!(frame.animations_active);
        for _ in 0..30 {
            scene.update(
                SIZE,
                UiInput {
                    delta_seconds: 0.05,
                    ..pointer(Vec2::new(81., 42.), false, false)
                },
            );
        }
        assert!(!scene.needs_frame());
    }
    #[test]
    fn navigation_blocks_camera_and_tracks_resize_without_new_identity() {
        use crate::{ImageViewport, ImageViewportAction, ViewportTools};
        use eui::layout::{AnchorAxis, AnchorSlot, ItemLayout, LayoutLength, LayoutSize};
        let image = ImageViewport::new(cell_graphics::paint_image::ExternalImageId::new());
        let image_id = image.id();
        let nav = ViewNavigation::new(ViewNavigationModel::default());
        let id = nav.id();
        let mut tools =
            ViewportTools::new(Box::new(image), Box::new(Button::new("tools"))).unwrap();
        tools
            .add_anchored_tool(
                Box::new(nav),
                AnchorSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Pixels(104.),
                            height: LayoutLength::Pixels(104.),
                        },
                        ..Default::default()
                    },
                    x: AnchorAxis::Point {
                        at: 1.,
                        offset: -14.,
                    },
                    y: AnchorAxis::Point {
                        at: 0.,
                        offset: 14.,
                    },
                    pivot: Vec2::new(1., 0.),
                },
            )
            .unwrap();
        let mut scene = UiScene::new(tools);
        for size in [Vec2::new(640., 480.), Vec2::new(900., 600.)] {
            scene.update(size, UiInput::default());
            let bounds = scene.with_widget(id, Widget::bounds).unwrap();
            assert_eq!(bounds.max.x, size.x - 14.);
            assert_eq!(bounds.min.y, 14.);
            let point = bounds.min + Vec2::new(52., 42.);
            let first = scene.update(size, pointer(point, true, false));
            let mut moving = pointer(point + Vec2::new(-140., 90.), true, false);
            moving.pointer_pressed = false;
            let moved = scene.update(size, moving);
            let last = scene.update(size, pointer(point + Vec2::new(-140., 90.), false, true));
            assert!(
                first
                    .actions
                    .iter()
                    .chain(&moved.actions)
                    .chain(&last.actions)
                    .all(|a| ImageViewportAction::from_ui(a, image_id).is_none())
            );
        }
    }
}
