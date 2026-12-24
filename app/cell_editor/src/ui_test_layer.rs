//! Transient composition of the shared EUI Window and the existing screen-message widget.
//! It owns presentation geometry and an input fence, never an author document or VM.
use eui::WidgetSurface;
use crate::blueprint_messages::BlueprintMessages;
use eui::{Widget, WidgetId, WidgetRef};
use math::{Color32, CornerRadii, Rect, Vec2};

pub(crate) struct UiTestLayer {
    id: WidgetId,
    window: Option<eui::Window>,
    screen: BlueprintMessages,
    backdrops: Vec<TestBackdrop>,
    run: Option<blueprint::RunId>,
    sequence: u64,
    body: Rect,
    console: Option<Rect>,
    focus_roots: Vec<WidgetId>,
    theme: eui::Theme,
    dirty: bool,
}

impl UiTestLayer {
    pub(crate) fn new() -> Self {
        let empty = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            id: uuid::Uuid::new_v4(),
            window: None,
            screen: BlueprintMessages::new_screen(),
            backdrops: Vec::new(),
            run: None,
            sequence: 0,
            body: empty,
            console: None,
            focus_roots: Vec::new(),
            theme: eui::Theme::default(),
            dirty: true,
        }
    }
    pub(crate) fn register(
        registry: &mut eui::WidgetFactoryRegistry,
    ) -> Result<(), eui::DeclarativeError> {
        registry.register("UiTestLayer", |_, _| Ok(Box::new(Self::new())))?;
        registry.register_layout_descriptor(
            "UiTestLayer",
            eui::WidgetLayoutDescriptor {
                participation: Some(eui::LayoutParticipation::Overlay),
                ..Default::default()
            },
        )
    }
    pub(crate) fn install(
        &mut self,
        surface: WidgetRef,
        title: &str,
        run: blueprint::RunId,
        sequence: u64,
    ) -> WidgetId {
        self.close();
        let mut window = eui::Window::with_style(title, preview_window_style(&self.theme));
        window.set_subtitle("测试界面");
        window.set_title_icon(Some(cell_icons::builtin::editor::DESKTOP));
        window.set_min_size(Vec2::new(260., 180.));
        let area = self.body.size();
        let size = Vec2::new((area.x * 0.92).max(260.), (area.y * 0.9).max(180.));
        window.set_size(size);
        window.set_position(Vec2::new((area.x - size.x).max(0.), (area.y - size.y).max(0.)) * 0.5);
        window.set_constrain_to_parent(true);
        window.set_closable(true);
        window.set_maximizable(true);
        window.set_collapsible(false);
        window.set_resizable(true);
        window.set_horizontal_scroll(false);
        window.set_vertical_scroll(false);
        window.content_mut().set_padding(0.);
        window.content_mut().set_spacing(0.);
        window.content_mut().add_child(surface);
        let id = window.id();
        self.window = Some(window);
        self.run = Some(run);
        self.sequence = sequence;
        self.dirty = true;
        id
    }
    pub(crate) fn close(&mut self) {
        self.window = None;
        self.screen.message.destroy(None);
        self.run = None;
        self.dirty = true;
    }
    pub(crate) fn window(&self) -> Option<&eui::Window> {
        self.window.as_ref()
    }
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
    pub(crate) fn has_context(
        &self,
        body: Rect,
        console: Option<Rect>,
        focus_roots: &[WidgetId],
    ) -> bool {
        self.body == body && self.console == console && self.focus_roots == focus_roots
    }
    pub(crate) fn set_context(
        &mut self,
        body: Rect,
        console: Option<Rect>,
        focus_roots: Vec<WidgetId>,
    ) {
        if self.has_context(body, console, &focus_roots) {
            return;
        }
        self.body = body;
        self.console = console;
        self.focus_roots = focus_roots;
        let fragments = subtract(body, console);
        self.backdrops = fragments.into_iter().map(TestBackdrop::new).collect();
        self.dirty = true;
    }
    pub(crate) fn push_screen(&mut self, message: &blueprint::RuntimeMessage) -> bool {
        if self.run != Some(message.scope.run) || self.window.is_none() {
            return false;
        }
        self.screen.message.open(screen_config(message));
        self.dirty = true;
        true
    }
}

pub(crate) fn screen_config(message: &blueprint::RuntimeMessage) -> eui::MessageConfig {
    let rgba = message
        .color
        .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
    let mut config = eui::MessageConfig::new(message.text.clone(), eui::MessageKind::Info)
        .with_duration(message.duration.as_secs_f32().min(86_400.))
        .pause_on_hover(false)
        .with_text_color(Color32::from_rgba_unmultiplied(
            rgba[0], rgba[1], rgba[2], rgba[3],
        ));
    config.key = message.key.as_ref().map(|key| {
        format!(
            "{}:{}:{}:{key}",
            message.scope.run, message.scope.owner.owner, message.scope.instance.instance
        )
    });
    config
}

fn subtract(body: Rect, excluded: Option<Rect>) -> Vec<Rect> {
    if body.width() <= 0. || body.height() <= 0. {
        return Vec::new();
    }
    let Some(excluded) = excluded else {
        return vec![body];
    };
    let min = Vec2::new(
        body.min.x.max(excluded.min.x),
        body.min.y.max(excluded.min.y),
    );
    let max = Vec2::new(
        body.max.x.min(excluded.max.x),
        body.max.y.min(excluded.max.y),
    );
    if max.x <= min.x || max.y <= min.y {
        return vec![body];
    }
    [
        Rect::from_min_max(body.min, Vec2::new(body.max.x, min.y)),
        Rect::from_min_max(Vec2::new(body.min.x, max.y), body.max),
        Rect::from_min_max(Vec2::new(body.min.x, min.y), Vec2::new(min.x, max.y)),
        Rect::from_min_max(Vec2::new(max.x, min.y), Vec2::new(body.max.x, max.y)),
    ]
    .into_iter()
    .filter(|r| r.width() > 0. && r.height() > 0.)
    .collect()
}

struct TestBackdrop {
    id: WidgetId,
    bounds: Rect,
}
impl TestBackdrop {
    fn new(bounds: Rect) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            bounds,
        }
    }
}
impl Widget for TestBackdrop {
    fn mark_clean(&mut self) {}
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn layout(&mut self, _: Vec2, _: Vec2) {}
    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.draw_rect(
            self.bounds,
            Some(Color32::from_rgba_unmultiplied(0, 0, 0, 112)),
            None,
        );
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            activation_focus_policy: eui::ActivationFocusPolicy::Preserve,
            layout_participation: eui::LayoutParticipation::Overlay,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
}

impl eui::OverlayWidget for TestBackdrop {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        Some(eui::OverlayDescriptor {
            kind: eui::OverlayKind::CustomWindow,
            bounds: self.bounds,
            pointer_policy: eui::OverlayPointerPolicy::BlockWithin,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
}
impl eui::WidgetSurface for TestBackdrop {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}
impl Widget for UiTestLayer {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn bounds(&self) -> Rect {
        self.body
    }
    fn layout(&mut self, _: Vec2, _: Vec2) {
        if let Some(window) = &mut self.window {
            window.arrange(self.body);
            self.screen.viewport = Some(window.content_bounds());
        }
    }
    fn render(&self, _: &mut eui::Renderer) {}
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        if let Some(window) = &self.window {
            for backdrop in &self.backdrops {
                visit(backdrop);
            }
            visit(window);
            visit(&self.screen);
        }
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(window) = &mut self.window {
            for backdrop in &mut self.backdrops {
                visit(backdrop);
            }
            visit(window);
            visit(&mut self.screen);
        }
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        if let Some(window) = &mut self.window {
            *window.style_mut() = preview_window_style(theme);
            window.apply_theme(theme);
        }
        self.screen.apply_theme(theme);
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        let mut value = if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        };
        if let Some(window) = &self.window {
            value = value.max(window.invalidation());
        }
        value.max(self.screen.invalidation())
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        if let Some(window) = &mut self.window {
            window.mark_clean();
        }
        self.screen.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            layout_participation: eui::LayoutParticipation::Overlay,
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            visibility: {

        if self.window.is_some() {
            eui::WidgetVisibility::Visible
        } else {
            eui::WidgetVisibility::Collapsed
        }
    
},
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

impl eui::OverlayWidget for UiTestLayer {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        self.window.as_ref().map(|_| eui::OverlayDescriptor {
            kind: eui::OverlayKind::CustomModal,
            bounds: self.body,
            pointer_policy: eui::OverlayPointerPolicy::PassThrough,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: true,
            portal: true,
            creates_stacking_context: true,
        })
    }
    fn overlay_focus_roots(&self) -> &[WidgetId] {
        &self.focus_roots
    }
}

impl eui::WidgetSurface for UiTestLayer {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn visit_all_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        self.visit_children(visit);
    }
    fn visit_all_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_children_mut(visit);
    }
}

/// Compact presentation belongs to the editor's transient preview, not every EUI window.
fn preview_window_style(theme: &eui::Theme) -> eui::WindowStyle {
    let mut style = eui::WindowStyle::from_theme(theme);
    style.background = theme.palette.surface;
    style.corner_radii = CornerRadii::same(8.);
    style.title_bar_corner_radii = CornerRadii::new(8., 8., 0., 0.);
    style.title_bar_height = 36.;
    style.title_font_size = 14.;
    style.subtitle_font_size = 12.;
    style.subtitle_text_color = theme.palette.muted;
    style.padding = Vec2::new(10., 0.);
    style.content_padding = Some(Vec2::splat(1.));
    style.button_size = Vec2::new(28., 26.);
    style.button_spacing = 4.;
    style.button_corner_radii = CornerRadii::same(5.);
    style.button_icon_line_width = 1.25;
    style.transparent_idle_chrome = true;
    style.shadow = Some(eui::Shadow {
        offset: Vec2::new(0., 8.),
        spread: 0.,
        blur: 20.,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
    });
    style
}
