use std::{cell::Cell, rc::Rc};

use eui::{
    EventContext, Label, PointerEventKind, Renderer, UiEvent, UiEventKind, UiEventPhase, UiInput,
    UiRuntime, UiScene, UiSurfacePolicy, WidgetInvalidation,
};
use input::UiInputCollector;
use math::Color32;

use super::*;

struct SideBarProbe {
    id: WidgetId,
    bounds: Rect,
    layout_requested: bool,
    request_layout_on_press: bool,
    paint_requested: bool,
    paint_color: Color32,
    counts: Rc<(Cell<u32>, Cell<u32>)>,
}

impl SideBarProbe {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: zero_rect(),
            layout_requested: false,
            request_layout_on_press: false,
            paint_requested: false,
            paint_color: Color32::white(),
            counts: Rc::default(),
        }
    }
}

impl Widget for SideBarProbe {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(120., 120.)
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.layout_requested = false;
        self.paint_requested = true;
        self.counts.0.set(self.counts.0.get() + 1);
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.paint_color), None);
        self.counts.1.set(self.counts.1.get() + 1);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_requested {
            WidgetInvalidation::Layout
        } else if self.paint_requested {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.paint_requested = false;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.request_layout_on_press
            && ctx.phase() == UiEventPhase::Target
            && matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down)
        {
            ctx.request_layout();
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[test]
fn explicit_layout_request_reaches_the_same_sidebar_slot_without_contagion() {
    let primary = SideBarProbe::new();
    let primary_counts = primary.counts.clone();
    let mut secondary = SideBarProbe::new();
    secondary.request_layout_on_press = true;
    let secondary_id = secondary.id();
    let secondary_counts = secondary.counts.clone();
    let mut runtime = UiRuntime::new(UiScene::new(Workbench::new(
        Box::new(primary),
        Box::new(Label::new("Editor")),
        Box::new(secondary),
        Box::new(Label::new("Panel")),
    )));
    let size = Vec2::new(1400., 900.);
    let mut input = UiInputCollector::default();
    let frame = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.))
    };
    frame(&mut runtime, &mut input);
    let bounds = runtime
        .scene()
        .with_widget(secondary_id, Widget::bounds)
        .unwrap();
    let before = (primary_counts.0.get(), secondary_counts.0.get());
    input.pointer_moved(bounds.min + bounds.size() * 0.5);
    input.primary_pressed();
    let after = frame(&mut runtime, &mut input);
    assert_eq!(after.timings.layout_passes, 1);
    assert_eq!(primary_counts.0.get(), before.0);
    assert_eq!(secondary_counts.0.get(), before.1 + 1);
}

#[test]
fn other_sidebar_does_not_layout_or_capture_during_child_layout_animation() {
    let primary = SideBarProbe::new();
    let primary_id = primary.id();
    let primary_counts = primary.counts.clone();
    let secondary = SideBarProbe::new();
    let secondary_id = secondary.id();

    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("Editor")),
        Box::new(secondary),
        Box::new(Label::new("Panel")),
    );
    let mut scene = UiScene::new(workbench);
    assert!(scene.set_surface_policy(primary_id, UiSurfacePolicy::Cached));
    assert!(scene.set_surface_policy(secondary_id, UiSurfacePolicy::Cached));
    let size = Vec2::new(1400., 900.);
    scene.update(size, UiInput::default());
    let plans = scene.surface_plans().to_vec();
    assert_eq!(plans.len(), 2);
    for plan in plans {
        assert!(scene.set_surface_ready(plan.image, plan.generation, true));
    }
    scene.update(size, UiInput::default());
    let counts = (primary_counts.0.get(), primary_counts.1.get());
    let primary = scene
        .surface_plans()
        .iter()
        .find(|plan| plan.owner == primary_id)
        .unwrap()
        .clone();
    assert!(primary.sampled);

    for _ in 0..7 {
        scene.with_widget_mut_preserving_structure(secondary_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<SideBarProbe>()
                .unwrap()
                .layout_requested = true;
        });
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 1);
        assert_eq!((primary_counts.0.get(), primary_counts.1.get()), counts);
        let current = scene
            .surface_plans()
            .iter()
            .find(|plan| plan.owner == primary_id)
            .unwrap();
        assert_eq!(current.generation, primary.generation);
        assert!(current.sampled);
    }
}

#[test]
fn active_editor_paint_preserves_static_workbench_surfaces() {
    let primary = SideBarProbe::new();
    let secondary = SideBarProbe::new();
    let panel = SideBarProbe::new();
    let activity = SideBarProbe::new();
    let editor = SideBarProbe::new();
    let editor_id = editor.id();
    let editor_counts = editor.counts.clone();
    let neighbors = [&primary, &secondary, &panel, &activity]
        .map(|widget| (widget.id(), widget.counts.clone()));
    let mut shell = Workbench::new(
        Box::new(primary),
        Box::new(editor),
        Box::new(secondary),
        Box::new(panel),
    );
    shell.set_activity_bar(Some(Box::new(activity)));
    let title = shell.title_bar().id();
    let status = shell.bottom_bar().id();
    let mut scene = UiScene::new(shell);
    for owner in neighbors.iter().map(|p| p.0).chain([title, status]) {
        assert!(scene.set_surface_policy(owner, UiSurfacePolicy::Cached));
    }

    let size = Vec2::new(1400., 900.);
    scene.update(size, UiInput::default());
    let plans = scene.surface_plans().to_vec();
    assert_eq!(plans.len(), 6);
    for plan in &plans {
        assert_ne!(plan.owner, editor_id);
        assert!(scene.set_surface_ready(plan.image, plan.generation, true));
    }
    scene.update(size, UiInput::default());
    let counts = || neighbors.each_ref().map(|(_, n)| (n.0.get(), n.1.get()));
    let warm = counts();
    let editor_paints = editor_counts.1.get();
    for i in 1..=7 {
        scene.with_widget_mut_preserving_structure(editor_id, |widget| {
            let probe = widget.as_any_mut().downcast_mut::<SideBarProbe>().unwrap();
            probe.paint_color = Color32::from_rgb(i, 12, 34);
            probe.paint_requested = true;
        });
        let frame = scene.update(size, UiInput::default());
        assert!(frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(editor_counts.1.get(), editor_paints + u32::from(i));
        assert_eq!(counts(), warm);
        for plan in &plans {
            assert!(scene.surface_plans().iter().any(|p| {
                p.owner == plan.owner
                    && p.image == plan.image
                    && p.generation == plan.generation
                    && p.sampled
            }));
        }
    }

    // A real project/thumbnail update still invalidates that boundary.
    let panel_id = neighbors[2].0;
    scene.with_widget_mut_preserving_structure(panel_id, |widget| {
        let probe = widget.as_any_mut().downcast_mut::<SideBarProbe>().unwrap();
        probe.paint_color = Color32::from_rgb(100, 31, 21);
        probe.paint_requested = true;
    });
    scene.update(size, UiInput::default());
    let before = plans.iter().find(|p| p.owner == panel_id).unwrap();
    let after = scene
        .surface_plans()
        .iter()
        .find(|p| p.owner == panel_id)
        .unwrap();
    assert!(!after.sampled);
    assert_ne!(after.generation, before.generation);
}

#[test]
fn captured_splitter_press_and_drag_keep_the_other_sidebar_resident() {
    let size = Vec2::new(1400., 900.);
    for (kind, direction) in [
        (SplitterKind::Primary, 1.0),
        (SplitterKind::Secondary, -1.0),
    ] {
        let mut primary = SideBarHost::new();
        let mut secondary = SideBarHost::new();
        let primary_probe = SideBarProbe::new();
        let secondary_probe = SideBarProbe::new();
        let neighbor_counts = if kind == SplitterKind::Primary {
            secondary_probe.counts.clone()
        } else {
            primary_probe.counts.clone()
        };
        primary.add_page("primary", "Primary", Box::new(primary_probe));
        secondary.add_page("secondary", "Secondary", Box::new(secondary_probe));
        let [dragged_id, neighbor_id] = if kind == SplitterKind::Primary {
            [primary.id(), secondary.id()]
        } else {
            [secondary.id(), primary.id()]
        };
        let shell = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("Editor")),
            Box::new(secondary),
            Box::new(Label::new("Panel")),
        );
        let shell_id = shell.id();
        let mut scene = UiScene::new(shell);
        scene.set_surface_policy(dragged_id, UiSurfacePolicy::Cached);
        scene.set_surface_policy(neighbor_id, UiSurfacePolicy::Cached);
        let mut runtime = UiRuntime::new(scene);
        let mut input = UiInputCollector::default();
        let frame = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
            runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.))
        };
        frame(&mut runtime, &mut input);
        for plan in runtime.scene().surface_plans().to_vec() {
            assert!(
                runtime
                    .scene_mut()
                    .set_surface_ready(plan.image, plan.generation, true)
            );
        }
        frame(&mut runtime, &mut input);
        let neighbor = runtime
            .scene()
            .surface_plans()
            .iter()
            .find(|plan| plan.owner == neighbor_id)
            .unwrap()
            .clone();
        assert!(neighbor.sampled);
        let start = runtime
            .scene()
            .with_widget(shell_id, |widget| {
                let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let sash = shell
                    .splitters
                    .iter()
                    .find(|sash| sash.kind == kind)
                    .unwrap();
                (sash.hit.min + sash.hit.max) * 0.5
            })
            .unwrap();
        let counts = (neighbor_counts.0.get(), neighbor_counts.1.get());
        input.pointer_moved(start);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        for i in 1..=6 {
            input.pointer_moved(start + Vec2::new(direction * i as f32 * 3.0, 0.0));
            let resized = frame(&mut runtime, &mut input);
            assert!(
                resized
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::Resized)
            );
        }
        input.primary_released();
        frame(&mut runtime, &mut input);
        let current = runtime
            .scene()
            .surface_plans()
            .iter()
            .find(|plan| plan.owner == neighbor_id)
            .unwrap();
        assert!(current.sampled);
        assert_eq!(current.generation, neighbor.generation);
        assert_eq!((neighbor_counts.0.get(), neighbor_counts.1.get()), counts);
    }
}
