//! Retained runtime region surface. This is a generic input/geometry adapter;
//! it owns neither author documents nor a Project command/Undo route.
use eui::WidgetExt;
use crate::application_run_control::{LiveApplicationUi, SharedApplicationRun};
use crate::runtime_ui_host::RuntimeUiInputLease;
use blueprint::OwnerHandle;
use cell_runtime::RunState;
use eui::{
    EventContext, PointerButton, PointerEventKind, PointerState, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiFrame, UiInput, Widget, WidgetId, WidgetRef, WidgetSemantics,
};
use math::{Rect, Vec2};
use cell_player::scene::execution::SceneRenderSource;
use std::{any::Any, collections::BTreeMap};

fn region_layout(bounds: Rect, names: &[&str]) -> BTreeMap<String, Rect> {
    let active = ["left", "main", "right"]
        .into_iter()
        .filter(|name| names.contains(name))
        .collect::<Vec<_>>();
    let mut result = BTreeMap::new();
    let half = bounds.width() * 0.5;
    // Reserve sensible sizes for regions mounted by a Ready event next frame.
    result.insert("main".into(), bounds);
    result.insert(
        "left".into(),
        Rect::from_min_max(bounds.min, Vec2::new(bounds.min.x + half, bounds.max.y)),
    );
    result.insert(
        "right".into(),
        Rect::from_min_max(Vec2::new(bounds.min.x + half, bounds.min.y), bounds.max),
    );
    let mut x = bounds.min.x;
    for name in &active {
        let fraction = if active.len() == 3 {
            if *name == "main" { 0.5 } else { 0.25 }
        } else {
            1. / active.len() as f32
        };
        let max_x = x + bounds.width() * fraction;
        result.insert(
            (*name).into(),
            Rect::from_min_max(Vec2::new(x, bounds.min.y), Vec2::new(max_x, bounds.max.y)),
        );
        x = max_x;
    }
    result
}

pub(crate) struct ApplicationRunSurface {
    id: WidgetId,
    bounds: Rect,
    shared: SharedApplicationRun,
    capture: Option<(RuntimeUiInputLease, Rect)>,
    pointers: BTreeMap<OwnerHandle, PointerState>,
    dirty: bool,
    region_sizes: BTreeMap<String, Vec2>,
    mounted: Vec<(OwnerHandle, String, u64)>,
    composition: Option<RuntimeUiInputLease>,
    pending_commit: Option<Option<RuntimeUiInputLease>>,
    painted: (bool, Vec<(OwnerHandle, u64, u64, Rect)>),
    diagnostic: Option<String>,
    navigation_warning: Option<String>,
}
#[derive(Default)]
pub(crate) struct TrialPointerClick {
    pressed: Option<(Vec2, input::UiInputEvent)>,
}

impl TrialPointerClick {
    pub(crate) fn cancel(&mut self) {
        self.pressed = None;
    }

    fn pending_press(
        &mut self,
        event: &input::UiInputEvent,
        pointer_target: Option<Vec2>,
        can_begin: bool,
    ) -> Option<input::UiInputEvent> {
        use input::UiInputEventKind as K;
        let moved = self.pressed.as_ref().is_some_and(|(start, _)| {
            event
                .pointer_position
                .is_none_or(|point| point.distance(*start) > 4.)
        });
        match event.kind {
            K::PointerMove if moved => self.cancel(),
            K::PointerLeave
            | K::WindowFocus(false)
            | K::Wheel(_)
            | K::TouchpadScroll(_)
            | K::Pinch(_)
            | K::Key {
                key: input::UiInputKey::Escape,
                pressed: true,
                ..
            } => self.cancel(),
            K::PointerButton {
                button: input::UiPointerButton::Secondary,
                pressed: true,
            } if can_begin => {
                if let Some(point) = pointer_target {
                    self.pressed = Some((point, event.clone()));
                }
            }
            K::PointerButton {
                button: input::UiPointerButton::Secondary,
                pressed: false,
            } => {
                let (_, press) = self.pressed.take()?;
                return (!moved && pointer_target.is_some()).then_some(press);
            }
            K::PointerButton { pressed: true, .. } => self.cancel(),
            _ => {}
        }
        None
    }
}

impl ApplicationRunSurface {
    pub(crate) fn widget(shared: SharedApplicationRun) -> WidgetRef {
        Box::new(Self {
            id: uuid::Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            shared,
            capture: None,
            pointers: BTreeMap::new(),
            dirty: true,
            region_sizes: BTreeMap::new(),
            mounted: Vec::new(),
            composition: None,
            pending_commit: None,
            painted: (false, Vec::new()),
            diagnostic: None,
            navigation_warning: None,
        })
    }
    /// Root closes the ordered outer input batch after forwarding its transactions.
    pub(crate) fn finish_input_batch(&mut self) {
        self.pending_commit = None;
    }

    /// The retained surface may be parked while the run and its mounts stay alive.
    pub(crate) fn retire_input(&mut self) {
        if let Some(live) = self.shared.borrow_mut().as_mut() {
            Self::blur(live);
            live.platform = Default::default();
        }
        self.capture = None;
        self.pending_commit = None;
        self.composition = None;
        self.pointers.clear();
    }

    pub(crate) fn filter_blueprint_input(
        scene: &mut eui::UiScene,
        view: WidgetId,
        graph: Option<(&SharedApplicationRun, &mut TrialPointerClick)>,
        event: &input::UiInputEvent,
    ) -> Result<bool, String> {
        use input::UiInputEventKind as K;
        if graph.is_none()
            && matches!(
                event.kind,
                K::PointerMove | K::PointerLeave | K::Wheel(_) | K::TouchpadScroll(_) | K::Pinch(_)
            )
        {
            return Ok(false);
        }
        let window_focused = match event.kind {
            K::WindowFocus(focused) => focused,
            _ => scene.is_window_focused(),
        };
        let keyboard = scene.focused_widget() == Some(view) && !scene.overlay_keyboard_owned();
        let pointer_target = event.pointer_position.filter(|point| {
            matches!(event.kind, K::PointerButton { .. } | K::Gesture { .. })
                && scene.hit_test_widget(*point) == Some(view)
        });
        let pointer = pointer_target.filter(|_| !scene.has_active_pointer_capture());
        let consumed = if let Some((shared, click)) = graph {
            let mut shared = shared.borrow_mut();
            shared.as_mut().map_or(Ok(false), |live| {
                let ready = window_focused
                    && live.authorized
                    && live.run.session().state() == RunState::Running;
                if !ready {
                    click.cancel();
                } else if let Some(press) =
                    click.pending_press(event, pointer_target, pointer.is_some())
                {
                    // A stationary secondary click delivers both edges only after the
                    // release distinguishes it from a canvas drag.
                    Self::route_blueprint_input(live, &press, window_focused, keyboard, true)?;
                    Self::route_blueprint_input(live, event, window_focused, keyboard, true)?;
                }
                if matches!(
                    event.kind,
                    K::PointerButton {
                        button: input::UiPointerButton::Secondary,
                        ..
                    }
                ) {
                    return Ok(false);
                }
                Self::route_blueprint_input(
                    live,
                    event,
                    window_focused,
                    keyboard,
                    pointer.is_some(),
                )
            })
        } else {
            scene
                .with_widget(view, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Self>()
                        .map_or(Ok(false), |surface| {
                            surface.route_runtime_surface_input(event, window_focused, keyboard, pointer)
                        })
                })
                .unwrap_or(Ok(false))
        }?;
        if consumed
            && matches!(event.kind, K::PointerButton { pressed: true, .. })
            && scene.focused_widget() != Some(view)
        {
            scene.request_keyboard_focus(view);
        }
        Ok(consumed)
    }

    fn route_runtime_surface_input(
        &self,
        event: &input::UiInputEvent,
        window_focused: bool,
        keyboard: bool,
        pointer: Option<Vec2>,
    ) -> Result<bool, String> {
        let mut shared = self.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            return Ok(false);
        };
        let keyboard = keyboard
            && live.focused.is_none_or(|root| {
                let owner = live.host.effective_focused_owner(root).unwrap_or(root);
                live.host.scene(owner).is_ok_and(|scene| {
                    !scene.overlay_keyboard_owned() && scene.focused_widget().is_none()
                })
            });
        let pointer_available = pointer.is_some_and(|point| {
            self.capture.is_none()
                && !live.host.world_input().is_captured()
                && live.host.world_pointer_at(point).is_none()
                && !Self::region_at(live, point).is_some_and(|owner| {
                    live.host.scene(owner).is_ok_and(|scene| {
                        scene.blocks_host_pointer_at(point - live.regions[&owner].min)
                    })
                })
        });
        let active = window_focused && live.surface_visible;
        Self::route_blueprint_input(live, event, active, keyboard, pointer_available)
    }

    fn route_blueprint_input(
        live: &mut LiveApplicationUi,
        event: &input::UiInputEvent,
        window_focused: bool,
        keyboard: bool,
        pointer_available: bool,
    ) -> Result<bool, String> {
        let authorized = live.authorized && live.run.session().state() == RunState::Running;
        let (session, routes) = live.run.blueprint_input_parts();
        routes.synchronize_focus(window_focused && authorized, keyboard);
        if !window_focused || !authorized {
            return Ok(false);
        }
        let available = match event.kind {
            _ if event.key_binding.is_some() => keyboard,
            input::UiInputEventKind::PointerButton { .. }
            | input::UiInputEventKind::Gesture { .. } => pointer_available,
            _ => false,
        };
        routes
            .route(session, event, available)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn take_navigation_warning(&mut self) -> Option<String> {
        self.navigation_warning.take()
    }

    pub(crate) fn has_diagnostic(&self, diagnostic: &Option<String>) -> bool {
        &self.diagnostic == diagnostic
    }
    pub(crate) fn set_diagnostic(&mut self, diagnostic: Option<String>) {
        if self.diagnostic != diagnostic {
            self.diagnostic = diagnostic;
            self.dirty = true;
        }
    }

    /// Host bridge for shared runtime mutations. UiScene's idle fast path intentionally
    /// does not poll every Widget; call after VM/clipboard/mount receipts, before update.
    pub(crate) fn invalidate_changed_view(scene: &mut eui::UiScene, id: WidgetId) -> bool {
        if !scene
            .with_widget(id, |widget| widget.is_dirty() || widget.needs_frame())
            .unwrap_or(false)
        {
            return false;
        }
        scene
            .with_widget_mut_preserving_structure(id, |_| {})
            .is_some()
    }

    fn paint_stamp(&self) -> (bool, Vec<(OwnerHandle, u64, u64, Rect)>) {
        let shared = self.shared.borrow();
        let Some(live) = shared.as_ref() else {
            return (false, Vec::new());
        };
        let mut stamps = live
            .host
            .renderables()
            .into_iter()
            .filter_map(|entry| {
                let rect = live
                    .regions
                    .get(&entry.owner)
                    .copied()
                    .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                let revision = live.host.driver(entry.owner).ok()?.paint_revision();
                Some((entry.owner, entry.mount_generation, revision, rect))
            })
            .collect::<Vec<_>>();
        if let Some(owner) = live.host.scene_host.active_scene()
            && let Ok(source) = live.host.scene_host.render_source(owner)
            && let Some(snapshot) = source.render_snapshot()
        {
            stamps.push((owner, 0, snapshot.sample_epoch, self.bounds));
        }
        if let Some(effect) = live.effect_presentation.as_ref() {
            stamps.push((live.run.root_owner(), 0, effect.generation(), self.bounds));
        }
        (live.surface_visible, stamps)
    }

    fn plan_regions(&mut self) {
        let mut shared = self.shared.borrow_mut();
        let Some(live) = shared.as_mut() else { return };
        live.bounds = self.bounds;
        if live
            .scene_presentation
            .bind_owner(live.host.scene_host.active_scene())
        {
            live.host.scene_host.cancel_camera_navigation();
        }
        // Containers may arrange an intermediate zero slot before their final
        // positive pass. Outer visibility/input gates cover actual hidden views;
        // this provisional allocation must not retire a mounted driver's focus.
        if self.bounds.width() <= 0. || self.bounds.height() <= 0. {
            return;
        }
        let _ = live.scene_presentation.arrange(self.bounds);
        let renderables = live.host.renderables();
        let mounted = renderables
            .iter()
            .map(|entry| (entry.owner, entry.region.clone(), entry.mount_generation))
            .collect::<Vec<_>>();
        if mounted != self.mounted {
            self.region_sizes.clear();
            self.mounted = mounted;
        }
        let names = renderables
            .iter()
            .map(|entry| entry.region.as_str())
            .collect::<Vec<_>>();
        let mut planned = region_layout(self.bounds, &names);
        if live.host.scene_host.active_scene().is_some() {
            let side = self.bounds.width() * 0.25;
            planned.insert("main".into(), self.bounds);
            planned.insert(
                "left".into(),
                Rect::from_min_max(
                    self.bounds.min,
                    Vec2::new(self.bounds.min.x + side, self.bounds.max.y),
                ),
            );
            planned.insert(
                "right".into(),
                Rect::from_min_max(
                    Vec2::new(self.bounds.max.x - side, self.bounds.min.y),
                    self.bounds.max,
                ),
            );
        }
        let next = renderables
            .into_iter()
            .filter_map(|entry| {
                planned
                    .get(entry.region.as_str())
                    .map(|rect| (entry.owner, *rect))
            })
            .collect::<BTreeMap<_, _>>();
        if live.focused.is_some_and(|owner| {
            live.host.world_ui_size(owner).is_none()
                && (!next.contains_key(&owner) || live.regions.get(&owner) != next.get(&owner))
        }) {
            Self::blur(live);
        }
        // Arrange only changed region sizes: an idle arrange sends a no-pointer
        // transaction and would cancel an in-progress inner press/drag.
        for (name, rect) in &planned {
            if self.region_sizes.get(name) != Some(&rect.size())
                && live.host.set_region_size(name, rect.size()).is_ok()
            {
                self.region_sizes.insert(name.clone(), rect.size());
            }
        }
        if self.capture.is_some_and(|(lease, rect)| {
            next.get(&lease.owner).copied().or_else(|| {
                live.host
                    .world_ui_size(lease.owner)
                    .map(|size| Rect::from_min_max(Vec2::ZERO, size))
            }) != Some(rect)
                || live.host.input_lease(lease.owner).ok() != Some(lease)
        }) {
            self.capture = None;
        }
        self.pointers.retain(|owner, _| {
            next.contains_key(owner) || live.host.world_ui_size(*owner).is_some()
        });
        live.regions = next;
    }
    fn blur(live: &mut LiveApplicationUi) {
        live.host.world_input().reset();
        live.host.scene_host.cancel_camera_navigation();
        live.scene_presentation.retire_input();
        Self::blur_ui(live);
    }
    fn blur_ui(live: &mut LiveApplicationUi) {
        if let Some(owner) = live.focused.take() {
            let _ = live.host.blur_owner(owner);
        }
        live.flush_input = false;
        live.platform.ime_position = None;
        live.platform.clipboard_text = None;
        live.platform.clipboard_requests.clear();
        live.platform.clipboard_reports.clear();
    }
    fn input_rect(live: &LiveApplicationUi, owner: OwnerHandle) -> Option<Rect> {
        live.regions.get(&owner).copied().or_else(|| {
            live.host
                .world_ui_size(owner)
                .map(|size| Rect::from_min_max(Vec2::ZERO, size))
        })
    }
    fn region_at(live: &LiveApplicationUi, point: Vec2) -> Option<OwnerHandle> {
        // Region geometry is disjoint. Stable ordering also covers border hit ties.
        ["left", "right", "main"].into_iter().find_map(|name| {
            live.host.renderables().into_iter().find_map(|entry| {
                let rect = live.regions.get(&entry.owner)?;
                (entry.region == name
                    && point.x >= rect.min.x
                    && point.x < rect.max.x
                    && point.y >= rect.min.y
                    && point.y < rect.max.y)
                    .then_some(entry.owner)
            })
        })
    }
    fn collect_platform(
        live: &mut LiveApplicationUi,
        owner: OwnerHandle,
        rect: Rect,
        frame: UiFrame,
    ) {
        if live.focused != Some(owner) || !live.window_focused || !live.surface_visible {
            return;
        }
        live.platform.cursor_icon = frame.cursor_icon;
        live.platform.ime_position = frame.ime_position.and_then(|point| {
            if live.host.world_ui_size(owner).is_some() {
                live.host.world_ui_caret(owner, point)
            } else {
                Some(point + rect.min)
            }
        });
        if frame.clipboard_text.is_some() {
            live.platform.clipboard_text = frame.clipboard_text;
        }
        live.platform
            .clipboard_requests
            .extend(frame.clipboard_requests);
        live.platform
            .clipboard_reports
            .extend(frame.clipboard_reports);
        // actions/ui_events stay in RuntimeUiHost; they never enter author dispatch.
    }
}
impl Widget for ApplicationRunSurface {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.plan_regions();
        self.dirty = true;
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(800., 600.)
    }
    fn mark_clean(&mut self) {
        self.painted = self.paint_stamp();
        self.dirty = false;
    }
    fn render(&self, renderer: &mut eui::Renderer) {
        let shared = self.shared.borrow();
        let Some(live) = shared.as_ref() else { return };
        if !live.surface_visible {
            return;
        }
        if live.host.scene_host.active_scene().is_some() {
            live.scene_presentation.paint(renderer);
        } else if live.authorized && let Some(effect) = &live.effect_presentation {
            effect.paint(renderer, self.bounds);
        }
        for name in ["main", "left", "right"] {
            for entry in live
                .host
                .renderables()
                .into_iter()
                .filter(|entry| entry.region == name)
            {
                if let (Some(rect), Ok(scene)) =
                    (live.regions.get(&entry.owner), live.host.scene(entry.owner))
                {
                    if !scene.surface_plans().is_empty()
                        && let Ok(driver) = live.host.driver(entry.owner)
                        && renderer
                            .draw_mesh_translated_clipped(&driver.cached_mesh(), *rect, rect.min)
                            .is_ok()
                    {
                        continue;
                    }
                    let _ = renderer.render_scaled_translated_clipped(
                        *rect,
                        rect.min,
                        1.,
                        |renderer| renderer.render_widget(scene.root()),
                    );
                }
            }
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || ctx.current_target() != self.id {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = event.kind {
            self.plan_regions();
            let mut shared = self.shared.borrow_mut();
            if let Some(live) = shared.as_mut()
                && self.bounds.width() > 0.
                && self.bounds.height() > 0.
                && live.surface_visible
                && live.authorized
                && live.run.observe().state == RunState::Running
            {
                let flush = live.flush_input;
                for entry in live.host.renderables() {
                    let focused = live.focused == Some(entry.owner) && live.window_focused;
                    let animated = live
                        .host
                        .scene(entry.owner)
                        .is_ok_and(|scene| scene.needs_frame());
                    let changed = live.host.driver(entry.owner).is_ok_and(|driver| {
                        self.painted
                            .1
                            .iter()
                            .find(|(owner, _, _, _)| *owner == entry.owner)
                            .is_none_or(|(_, mount, paint, _)| {
                                *mount != entry.mount_generation || *paint != driver.paint_revision()
                            })
                    });
                    if !animated && !changed && !(focused && flush) {
                        continue;
                    }
                    let Some(rect) = live.regions.get(&entry.owner).copied() else {
                        continue;
                    };
                    let pointer = self.pointers.get(&entry.owner).copied().map(|mut pointer| {
                        pointer.released = false;
                        pointer
                    });
                    let input = UiInput {
                        pointer,
                        delta_seconds,
                        window_focused: Some(focused),
                        ..Default::default()
                    };
                    if let Ok(lease) = live.host.input_lease(entry.owner)
                        && let Ok(result) = live.host.update_with_lease(
                            live.run.session_mut(),
                            rect.size(),
                            input,
                            None,
                            lease,
                        )
                    {
                        Self::collect_platform(live, entry.owner, rect, result.frame);
                    }
                }
                let owners = live.host.world_ui_owners().collect::<Vec<_>>();
                for owner in owners {
                    let Some(rect) = Self::input_rect(live, owner) else {
                        continue;
                    };
                    let focused = live.focused == Some(owner) && live.window_focused;
                    if !live
                        .host
                        .driver(owner)
                        .is_ok_and(|d| d.any_view_needs_frame())
                        && !(focused && flush)
                    {
                        continue;
                    }
                    if let Ok(lease) = live.host.input_lease(owner)
                        && let Ok(result) = live.host.update_with_lease(
                            live.run.session_mut(),
                            rect.size(),
                            UiInput {
                                window_focused: Some(focused),
                                delta_seconds,
                                ..Default::default()
                            },
                            None,
                            lease,
                        )
                    {
                        Self::collect_platform(live, owner, rect, result.frame);
                    }
                }
                live.flush_input = false;
            }
            drop(shared);
            self.finish_input_batch();
            return;
        }
        self.plan_regions();
        let mut shared = self.shared.borrow_mut();
        let Some(live) = shared.as_mut() else { return };
        if matches!(&event.kind,UiEventKind::Focus(focus) if focus.kind==UiFocusEventKind::Out) {
            live.run.blueprint_input_parts().1.retire();
            let _ = live
                .scene_presentation
                .apply_intent(eui_components::ViewportIntent::Cancel);
            Self::blur(live);
            self.capture = None;
            self.pending_commit = None;
            self.pointers.clear();
            ctx.release_pointer();
            return;
        }
        if self.bounds.width() <= 0.
            || self.bounds.height() <= 0.
            || !live.surface_visible
            || !live.window_focused
            || !live.authorized
            || !matches!(
                live.run.observe().state,
                RunState::Running | RunState::Paused
            )
        {
            Self::blur(live);
            let _ = live
                .scene_presentation
                .apply_intent(eui_components::ViewportIntent::Cancel);
            self.capture = None;
            self.pending_commit = None;
            self.pointers.clear();
            ctx.release_pointer();
            return;
        }
        if let UiEventKind::FocusNavigation(direction) = event.kind {
            if !ctx.is_focused() || live.run.observe().state != RunState::Running {
                return;
            }
            let mut regions = live
                .regions
                .iter()
                .map(|(owner, rect)| (*owner, *rect))
                .collect::<Vec<_>>();
            if let Some(owner) = live.focused
                && live.host.world_ui_size(owner).is_some()
                && let Some(rect) = Self::input_rect(live, owner)
            {
                regions.push((owner, rect));
            }
            regions.sort_by(|a, b| {
                a.1.min
                    .x
                    .total_cmp(&b.1.min.x)
                    .then(a.1.min.y.total_cmp(&b.1.min.y))
                    .then(a.1.width().total_cmp(&b.1.width()))
            });
            if direction == input::UiFocusNavigation::Previous {
                regions.reverse();
            }
            let start = live
                .focused
                .and_then(|owner| regions.iter().position(|entry| entry.0 == owner))
                .unwrap_or(0);
            for (owner, rect) in regions.into_iter().skip(start) {
                if live.focused.is_some_and(|old| old != owner) {
                    Self::blur(live);
                }
                let Ok(lease) = live.host.input_lease(owner) else {
                    continue;
                };
                let Ok(result) = live.host.update_with_lease(
                    live.run.session_mut(),
                    rect.size(),
                    UiInput {
                        window_focused: Some(true),
                        ..Default::default()
                    },
                    Some(UiEventKind::FocusNavigation(direction)),
                    lease,
                ) else {
                    continue;
                };
                if result.navigation_consumed {
                    live.focused = Some(owner);
                    self.composition = None;
                    self.pending_commit = None;
                    self.capture = None;
                    ctx.release_pointer();
                    Self::collect_platform(live, owner, rect, result.frame);
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
            }
            // Leave the original outer focus traversal available at the end.
            Self::blur(live);
            return;
        }
        let mut input = UiInput {
            window_focused: Some(true),
            ..Default::default()
        };
        let mut semantic = None;
        let region = match &event.kind {
            UiEventKind::Pointer(pointer) => Self::region_at(live, pointer.position),
            UiEventKind::Wheel(wheel) => Self::region_at(live, wheel.position),
            _ => live.focused,
        };
        let hud_hit = match &event.kind {
            UiEventKind::Pointer(pointer) => region.is_some_and(|owner| {
                live.host.scene(owner).is_ok_and(|scene| {
                    scene.blocks_host_pointer_at(pointer.position - live.regions[&owner].min)
                })
            }),
            UiEventKind::Wheel(wheel) => region.is_some_and(|owner| {
                live.host.scene(owner).is_ok_and(|scene| {
                    scene.blocks_host_wheel_at(wheel.position - live.regions[&owner].min)
                })
            }),
            _ => region.is_some(),
        };
        let position = match &event.kind {
            UiEventKind::Pointer(p) => Some(p.position),
            UiEventKind::Wheel(w) => Some(w.position),
            _ => None,
        };
        let world_hit = if !hud_hit || live.host.world_input().is_captured() {
            position.and_then(|p| live.host.world_pointer_at(p))
        } else {
            None
        };
        live.scene_presentation
            .set_controller_mode(live.host.scene_host.camera_controller_kind());
        let camera_state_ok = matches!(
            live.run.observe().state,
            RunState::Running | RunState::Paused
        );
        let scene_camera_consumed = camera_state_ok
            && live.host.scene_host.active_scene().is_some()
            && live.scene_presentation.handle_event(
                ctx,
                event,
                world_hit.is_some() || hud_hit || self.capture.is_some(),
            );
        let effect_camera_consumed = !scene_camera_consumed
            && camera_state_ok
            && live.host.scene_host.active_scene().is_none()
            && !hud_hit
            && self.capture.is_none()
            && live
                .effect_presentation
                .as_mut()
                .is_some_and(|effect| effect.handle_camera_event(event, self.bounds));
        let camera_consumed = scene_camera_consumed || effect_camera_consumed;
        let navigation = live.scene_presentation.take_navigation();
        if let Err(error) = live.host.scene_host.camera_navigation(navigation) {
            self.navigation_warning = Some(error.to_string());
        }
        if camera_consumed {
            if matches!(&event.kind,UiEventKind::Pointer(p) if p.kind==PointerEventKind::Down) {
                Self::blur_ui(live);
                ctx.request_focus();
                if effect_camera_consumed {
                    ctx.capture_pointer();
                }
            }
            self.dirty = true;
            ctx.request_paint();
            return;
        }
        if live.run.observe().state != RunState::Running {
            return;
        }
        let owner = match &event.kind {
            UiEventKind::Pointer(pointer) => {
                let captured = self.capture.filter(|(lease, rect)| {
                    Self::input_rect(live, lease.owner) == Some(*rect)
                        && live.host.input_lease(lease.owner).ok() == Some(*lease)
                });
                let candidate = captured
                    .map(|(lease, _)| lease.owner)
                    .or_else(|| world_hit.map(|h| h.owner))
                    .or_else(|| Self::region_at(live, pointer.position));
                let Some(owner) = candidate else { return };
                if pointer.kind == PointerEventKind::Down {
                    if live.focused != Some(owner) {
                        Self::blur(live);
                        self.pointers.clear();
                    }
                    live.host.world_input().press(world_hit);
                    live.focused = Some(owner);
                    ctx.request_focus();
                    ctx.capture_pointer();
                }
                let Some(rect) = Self::input_rect(live, owner) else {
                    return;
                };
                let state = PointerState {
                    position: world_hit.map_or(pointer.position - rect.min, |h| h.point),
                    pressed: pointer.pressed && pointer.button == PointerButton::Primary,
                    released: pointer.kind == PointerEventKind::Up
                        && pointer.button == PointerButton::Primary,
                };
                input.pointer = Some(state);
                input.modifiers = pointer.modifiers;
                input.pointer_pressed = pointer.kind == PointerEventKind::Down
                    && pointer.button == PointerButton::Primary;
                input.secondary_pointer_pressed = pointer.kind == PointerEventKind::Down
                    && pointer.button == PointerButton::Secondary;
                input.secondary_pointer_released = pointer.kind == PointerEventKind::Up
                    && pointer.button == PointerButton::Secondary;
                if pointer.kind == PointerEventKind::Cancel {
                    input.window_focused = Some(false);
                }
                self.pointers.insert(owner, state);
                if matches!(
                    pointer.kind,
                    PointerEventKind::Up | PointerEventKind::Cancel
                ) {
                    self.capture = None;
                    live.host.world_input().release();
                    ctx.release_pointer();
                } else if pointer.kind == PointerEventKind::Down {
                    self.capture = live.host.input_lease(owner).ok().map(|lease| (lease, rect));
                }
                owner
            }
            UiEventKind::Wheel(wheel) => {
                let Some(owner) = world_hit
                    .map(|h| h.owner)
                    .or_else(|| Self::region_at(live, wheel.position))
                else {
                    return;
                };
                input.pointer = Some(PointerState {
                    position: world_hit
                        .map_or_else(|| wheel.position - live.regions[&owner].min, |h| h.point),
                    ..Default::default()
                });
                input.scroll_delta = wheel.delta;
                owner
            }
            UiEventKind::Key(_)
            | UiEventKind::KeyState { .. }
            | UiEventKind::Text(_)
            | UiEventKind::Ime(_)
            | UiEventKind::Command(_)
            | UiEventKind::FocusNavigation(_) => {
                if !ctx.is_focused() {
                    return;
                }
                let Some(owner) = live
                    .focused
                    .filter(|owner| Self::input_rect(live, *owner).is_some())
                else {
                    return;
                };
                input.pointer = self.pointers.get(&owner).copied().map(|mut pointer| {
                    pointer.released = false;
                    pointer
                });
                semantic = Some(event.kind.clone());
                owner
            }
            _ => return,
        };
        let Some(rect) = Self::input_rect(live, owner) else {
            return;
        };
        if let Ok(lease) = live.host.input_lease(owner) {
            let input_origin = live
                .host
                .effective_focused_owner(owner)
                .and_then(|leaf| live.host.input_lease(leaf).ok())
                .unwrap_or(lease);
            match &semantic {
                Some(UiEventKind::Ime(event)) if !event.preedit.is_empty() => {
                    self.composition = Some(input_origin);
                    self.pending_commit = None;
                }
                Some(UiEventKind::Ime(_)) => {
                    let origin = self.composition.or(Some(input_origin));
                    self.pending_commit = Some(origin.filter(|origin| *origin == input_origin));
                    if origin != Some(input_origin) {
                        ctx.stop_propagation();
                        return;
                    }
                }
                Some(UiEventKind::Text(_)) => {
                    if let Some(origin) = self.pending_commit.take() {
                        if origin != Some(input_origin) {
                            ctx.stop_propagation();
                            return;
                        }
                        self.composition = None;
                    }
                }
                _ => {}
            }
            if let Ok(result) = live.host.update_with_lease(
                live.run.session_mut(),
                rect.size(),
                input,
                semantic,
                lease,
            ) {
                if matches!(event.kind, UiEventKind::FocusNavigation(_)) {
                    if !result.navigation_consumed {
                        return;
                    }
                    self.composition = None;
                    self.pending_commit = None;
                    self.capture = None;
                    ctx.release_pointer();
                }
                Self::collect_platform(live, owner, rect, result.frame);
                if self
                    .capture
                    .is_some_and(|(capture, _)| capture.owner == owner)
                {
                    self.capture = live.host.input_lease(owner).ok().map(|lease| (lease, rect));
                }
            }
        }
        self.dirty = true;
        ctx.request_paint();
        ctx.stop_propagation();
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.paint_stamp() != self.painted {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            accepts_middle_pointer: self
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| live.effect_presentation.is_some()),
            focus_policy: if true {
                eui::FocusPolicy::Strong
            } else {
                eui::FocusPolicy::None
            },
            layout_participation: {

        // The host allocates this viewport; preferred content dimensions must not
        // introduce a scroll region or retain stale input geometry after resize.
        eui::LayoutParticipation::Overlay
    
},
            layout_support: eui::LayoutSupport::Slot,
            needs_frame: (|| {

        if self.is_dirty() {
            return true;
        }
        self.shared.borrow().as_ref().is_some_and(|live| {
            live.surface_visible
                && live.authorized
                && live.run.observe().state == RunState::Running
                && (live.effect_presentation.as_ref().is_some_and(|view| !view.failed())
                    && live.host.effect_host.playback_state(live.run.root_owner())
                        .is_some_and(|state| state.playing && !state.paused)
                    || live.flush_input
                    || live.host.world_ui_owners().any(|o| {
                        live.host
                            .driver(o)
                            .is_ok_and(|driver| driver.any_view_needs_frame())
                    })
                    || live.host.renderables().iter().any(|entry| {
                        live.host
                            .scene(entry.owner)
                            .is_ok_and(|scene| scene.needs_frame())
                    }))
        })
    
})(),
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

impl eui::BoundedSemanticsWidget for ApplicationRunSurface {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: eui::SemanticsRole::Group,
            label: Some("应用运行区域".into()),
            value: self.diagnostic.clone(),
            description: Some(
                "独立运行实例；本阶段通过指针与键盘操作，内部原生辅助功能代理尚未实现".into(),
            ),
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for ApplicationRunSurface {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if let Some(live) = self.shared.borrow().as_ref() {
            if !live.surface_visible {
                return;
            }
            for (owner, rect) in &live.regions {
                if let Ok(scene) = live.host.scene(*owner) {
                    let source_clip = Rect::from_min_max(Vec2::ZERO, rect.size());
                    collector.collect_subtree(scene.root(), source_clip);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application_run::ApplicationRun,
        run_compile::prepare_run,
        run_input::{FrozenAssetKey, FrozenRunAsset, FrozenRunInput, RunReadPolicy},
        runtime_ui_host::RuntimeUiHost,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    pub(super) fn fixture() -> (
        SharedApplicationRun,
        eui::UiRuntime,
        OwnerHandle,
        OwnerHandle,
        ui_editor::UiNodeId,
        Arc<Vec<u8>>,
    ) {
        fixture_with_root("TextInput")
    }

    fn fixture_with_root(
        kind: &str,
    ) -> (
        SharedApplicationRun,
        eui::UiRuntime,
        OwnerHandle,
        OwnerHandle,
        ui_editor::UiNodeId,
        Arc<Vec<u8>>,
    ) {
        let mut ids = SequenceIdGenerator::new(53_000_000);
        let asset: db::AssetId = ids.generate();
        let project = ids.generate();
        let mut root = ui_editor::layout_document::UiLayoutNode::new(kind);
        root.text = "initial".into();
        let node = root.id;
        let document = ui_editor::layout_document::LayoutDocument::new("Run", root);
        let bytes = Arc::new(
            ui_editor::UiProjectAdapter::new()
                .encode_layout(&document)
                .unwrap(),
        );
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        let fingerprint = db::BlobId::for_bytes(&bytes);
        let frozen = Arc::new(FrozenRunInput {
            project,
            project_revision: cell_project::ProjectRevision::new(3),
            root: key,
            policy: RunReadPolicy::ConfirmedAuthor,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path: db::AssetPath::new("UI/Test.eui").unwrap(),
                    kind: db::AssetKind::Custom("ui".into()),
                    domain: "ui".into(),
                    saved_revision: None,
                    author_revision: Some(2),
                    dirty: true,
                    bytes: bytes.clone(),
                    fingerprint,
                    references: vec![],
                    blobs: BTreeMap::new(),
                },
            )]),
            fingerprint,
            floating: BTreeMap::from([(asset, key)]),
            payload_bytes_limit: 1024 * 1024,
            author_cursor: None,
        });
        let prepared =
            Arc::new(prepare_run(frozen, &blueprint::builtin_operation_specs()).unwrap());
        let reference = prepared.resources[0];
        let host = RuntimeUiHost::new(
            prepared.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(prepared.clone(), host)
                .unwrap();
        let mut run = ApplicationRun::start(prepared, &mut host).unwrap();
        let main = run.root_owner();
        let parent = run.application_owner();
        let right = host
            .prepare_instance(run.session_mut(), parent, reference, BTreeMap::new())
            .unwrap();
        host.mount_prepared(run.session_mut(), right, "right")
            .unwrap();
        let shared = Rc::new(RefCell::new(Some(LiveApplicationUi {
            output_window: crate::run_observation::RunOutputWindow::new(run.observe().run),
            run,
            host,
            scene_presentation: Default::default(),
            scene_presentation_owner: None,
            effect_presentation: None,
            effect_presentation_error: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            regions: BTreeMap::new(),
            focused: None,
            platform: UiFrame::default(),
            surface_visible: true,
            window_focused: true,
            flush_input: false,
            authorized: true,
        })));
        let mut scene = eui::UiScene::from_boxed(ApplicationRunSurface::widget(shared.clone()));
        scene.set_root_slot_layout(true);
        let mut runtime = eui::UiRuntime::new(scene);
        runtime.update(Vec2::new(900., 500.));
        (shared, runtime, main, right, node, bytes)
    }
    pub(super) fn frame(
        runtime: &mut eui::UiRuntime,
        collector: &mut input::UiInputCollector,
    ) -> UiFrame {
        runtime.update_with_input(
            Vec2::new(900., 500.),
            &collector.next_frame_with_delta(None, 1. / 60.),
        )
    }
    fn click(
        runtime: &mut eui::UiRuntime,
        collector: &mut input::UiInputCollector,
        point: Vec2,
    ) -> UiFrame {
        collector.pointer_moved(point);
        collector.primary_pressed();
        collector.primary_released();
        frame(runtime, collector)
    }
    fn replace(
        runtime: &mut eui::UiRuntime,
        collector: &mut input::UiInputCollector,
        text: &str,
    ) -> UiFrame {
        collector.command(input::UiInputCommand::SelectAll);
        collector.insert_text(text);
        frame(runtime, collector)
    }
    fn text(
        shared: &SharedApplicationRun,
        owner: OwnerHandle,
        node: ui_editor::UiNodeId,
    ) -> String {
        shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .driver(owner)
            .unwrap()
            .get_text(node)
            .unwrap()
    }
    #[test]
    fn occupied_regions_are_disjoint_for_every_combination() {
        let bounds = Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(1010., 620.));
        for names in [
            vec!["main"],
            vec!["left"],
            vec!["right"],
            vec!["main", "left"],
            vec!["main", "right"],
            vec!["left", "right"],
            vec!["main", "left", "right"],
        ] {
            let regions = region_layout(bounds, &names);
            let sum: f32 = names.iter().map(|name| regions[*name].width()).sum();
            assert_eq!(sum, 1000.);
            for (i, a) in names.iter().enumerate() {
                for b in names.iter().skip(i + 1) {
                    let (a, b) = (regions[*a], regions[*b]);
                    assert!(a.max.x <= b.min.x || b.max.x <= a.min.x);
                }
            }
        }
    }
    #[test]
    fn focused_runtime_button_receives_space_release_on_each_press() {
        let (shared, mut runtime, main, _, _, _) = fixture_with_root("Button");
        let mut collector = input::UiInputCollector::default();
        click(&mut runtime, &mut collector, Vec2::new(16., 12.));
        for pressed in [true, false, true, false] {
            collector.key_input(input::UiInputKey::Space, pressed, false);
            assert!(frame(&mut runtime, &mut collector).actions.is_empty());
            let live = shared.borrow();
            let scene = live.as_ref().unwrap().host.scene(main).unwrap();
            let focused = scene.focused_widget().expect("focused button");
            let held = scene.with_widget(focused, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Button>()
                    .unwrap()
                    .is_pressed()
            });
            assert_eq!(held, Some(pressed));
        }
    }

    #[test]
    fn real_collector_pointer_keyboard_targets_two_independent_regions_without_author_actions() {
        let (shared, mut runtime, main, right, node, bytes) = fixture();
        let original = bytes.clone();
        let mut collector = input::UiInputCollector::default();
        let left_click = click(&mut runtime, &mut collector, Vec2::new(100., 40.));
        assert!(left_click.actions.is_empty());
        assert!(
            replace(&mut runtime, &mut collector, "A")
                .actions
                .is_empty()
        );
        assert_eq!(text(&shared, main, node), "A");
        assert_eq!(text(&shared, right, node), "initial");
        click(&mut runtime, &mut collector, Vec2::new(600., 40.));
        assert!(
            replace(&mut runtime, &mut collector, "B")
                .actions
                .is_empty()
        );
        assert_eq!(text(&shared, main, node), "A");
        assert_eq!(text(&shared, right, node), "B");
        let live = shared.borrow();
        let live = live.as_ref().unwrap();
        assert_eq!(live.focused, Some(right));
        assert!(!live.host.scene(main).unwrap().is_window_focused());
        assert_eq!(live.regions[&main].max.x, 450.);
        assert_eq!(live.regions[&right].min.x, 450.);
        assert_eq!(&*bytes, &*original);
        assert_eq!(live.run.frozen_input().project_revision.value(), 3);
    }
    #[test]
    fn region_switch_retires_ime_and_paused_or_window_blurred_input_is_gated_before_driver() {
        let (shared, mut runtime, main, right, node, _) = fixture();
        let mut collector = input::UiInputCollector::default();
        click(&mut runtime, &mut collector, Vec2::new(100., 40.));
        collector.preedit_text("候选", Some((0, 6)));
        frame(&mut runtime, &mut collector);
        assert!(
            shared
                .borrow()
                .as_ref()
                .unwrap()
                .host
                .composition_lease(main)
                .unwrap()
                .is_some()
        );
        click(&mut runtime, &mut collector, Vec2::new(600., 40.));
        assert!(
            shared
                .borrow()
                .as_ref()
                .unwrap()
                .host
                .composition_lease(main)
                .unwrap()
                .is_none()
        );
        shared.borrow_mut().as_mut().unwrap().run.pause().unwrap();
        replace(&mut runtime, &mut collector, "paused");
        assert_eq!(text(&shared, right, node), "initial");
        shared.borrow_mut().as_mut().unwrap().run.resume().unwrap();
        click(&mut runtime, &mut collector, Vec2::new(600., 40.));
        shared.borrow_mut().as_mut().unwrap().window_focused = false;
        collector.focus_lost();
        collector.insert_text("blurred");
        frame(&mut runtime, &mut collector);
        assert_eq!(text(&shared, right, node), "initial");
        assert!(shared.borrow().as_ref().unwrap().focused.is_none());
    }
    #[test]
    fn resize_and_close_retire_old_focus_and_geometry_while_preserving_runtime_values() {
        let (shared, mut runtime, main, right, node, _) = fixture();
        let mut collector = input::UiInputCollector::default();
        click(&mut runtime, &mut collector, Vec2::new(100., 40.));
        replace(&mut runtime, &mut collector, "kept");
        let old = shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .input_lease(main)
            .unwrap();
        runtime.update(Vec2::new(1200., 500.));
        assert!(shared.borrow().as_ref().unwrap().focused.is_none());
        assert_ne!(
            shared
                .borrow()
                .as_ref()
                .unwrap()
                .host
                .input_lease(main)
                .unwrap(),
            old
        );
        assert_eq!(text(&shared, main, node), "kept");
        {
            let mut live = shared.borrow_mut();
            let live = live.as_mut().unwrap();
            live.run
                .session_mut()
                .close_owner(right, &mut live.host)
                .unwrap();
        }
        runtime.update(Vec2::new(1200., 500.));
        assert_eq!(
            shared.borrow().as_ref().unwrap().regions[&main].width(),
            1200.
        );
        assert!(
            !shared
                .borrow()
                .as_ref()
                .unwrap()
                .regions
                .contains_key(&right)
        );
    }
    #[test]
    fn old_composition_commit_cannot_jump_regions_in_one_real_collector_batch() {
        let (shared, mut runtime, main, right, node, _) = fixture();
        let mut collector = input::UiInputCollector::default();
        click(&mut runtime, &mut collector, Vec2::new(100., 40.));
        collector.preedit_text("旧候选", Some((0, 9)));
        frame(&mut runtime, &mut collector);
        collector.pointer_moved(Vec2::new(600., 40.));
        collector.primary_pressed();
        collector.primary_released();
        collector.commit_text("旧候选");
        frame(&mut runtime, &mut collector);
        assert_eq!(text(&shared, main, node), "initial");
        assert_eq!(text(&shared, right, node), "initial");
        // Normal text in the next batch is not a continuation of the old IME commit.
        replace(&mut runtime, &mut collector, "fresh");
        assert_eq!(text(&shared, right, node), "fresh");
        collector.preedit_text("新候选", Some((0, 9)));
        frame(&mut runtime, &mut collector);
        collector.command(input::UiInputCommand::SelectAll);
        collector.commit_text("新候选");
        frame(&mut runtime, &mut collector);
        assert_eq!(text(&shared, right, node), "新候选");
    }
    #[test]
    fn drag_capture_stays_with_its_owner_until_release_across_region_boundary() {
        let (shared, mut runtime, main, right, node, _) = fixture();
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(Vec2::new(100., 40.));
        collector.primary_pressed();
        frame(&mut runtime, &mut collector);
        collector.pointer_moved(Vec2::new(700., 40.));
        frame(&mut runtime, &mut collector);
        collector.primary_released();
        frame(&mut runtime, &mut collector);
        assert_eq!(shared.borrow().as_ref().unwrap().focused, Some(main));
        replace(&mut runtime, &mut collector, "captured");
        assert_eq!(text(&shared, main, node), "captured");
        assert_eq!(text(&shared, right, node), "initial");
    }
    #[test]
    fn static_surface_goes_idle_and_same_rect_vm_text_change_requests_one_repaint() {
        let (shared, mut runtime, main, _, node, _) = fixture();
        runtime.update(Vec2::new(900., 500.));
        assert!(!runtime.scene().root().is_dirty());
        assert!(
            !runtime.scene().needs_frame(),
            "static running UI must not request permanent frames"
        );
        let bounds = shared.borrow().as_ref().unwrap().bounds;
        shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .driver_mut(main)
            .unwrap()
            .set_text(node, "VM changed")
            .unwrap();
        assert!(runtime.scene().root().is_dirty());
        assert!(runtime.scene().needs_frame());
        let id = runtime.scene().root().id();
        assert!(ApplicationRunSurface::invalidate_changed_view(
            runtime.scene_mut(),
            id
        ));
        runtime.update(Vec2::new(900., 500.));
        assert_eq!(text(&shared, main, node), "VM changed");
        assert_eq!(shared.borrow().as_ref().unwrap().bounds, bounds);
        assert!(!runtime.scene().root().is_dirty());
        // EUI's animation summary was sampled before mark_clean. One cached tail
        // frame retires it; the static scene does not keep repainting afterward.
        let tail = runtime.update(Vec2::new(900., 500.));
        assert!(!tail.mesh_changed);
        assert!(!runtime.scene().needs_frame());
    }

    #[test]
    fn navigation_warning_survives_surface_update_until_host_consumes_it() {
        let (_, mut runtime, ..) = fixture();
        let id = runtime.scene().root().id();
        runtime
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let surface = widget
                    .as_any_mut()
                    .downcast_mut::<ApplicationRunSurface>()
                    .unwrap();
                surface.navigation_warning = Some("camera lease expired".into());
            })
            .unwrap();
        runtime.update(Vec2::new(900., 500.));
        runtime
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let surface = widget
                    .as_any_mut()
                    .downcast_mut::<ApplicationRunSurface>()
                    .unwrap();
                assert_eq!(
                    surface.take_navigation_warning().as_deref(),
                    Some("camera lease expired")
                );
                assert!(surface.take_navigation_warning().is_none());
            })
            .unwrap();
    }

    #[test]
    fn accepted_clipboard_completion_is_consumed_on_idle_frame_without_another_user_event() {
        let (shared, mut runtime, main, _, node, _) = fixture();
        let mut collector = input::UiInputCollector::default();
        click(&mut runtime, &mut collector, Vec2::new(100., 40.));
        collector.command(input::UiInputCommand::SelectAll);
        collector.command(input::UiInputCommand::Paste);
        frame(&mut runtime, &mut collector);
        let request = shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .platform
            .clipboard_requests
            .pop()
            .unwrap();
        {
            let mut shared = shared.borrow_mut();
            let live = shared.as_mut().unwrap();
            assert!(
                live.host
                    .driver_mut(main)
                    .unwrap()
                    .complete_clipboard(request.completion(Ok(Some("paste".into()))))
                    .unwrap()
            );
            live.flush_input = true;
        }
        let id = runtime.scene().root().id();
        ApplicationRunSurface::invalidate_changed_view(runtime.scene_mut(), id);
        assert!(runtime.update(Vec2::new(900., 500.)).actions.is_empty());
        assert_eq!(text(&shared, main, node), "paste");
        assert!(!shared.borrow().as_ref().unwrap().flush_input);
    }
}

#[cfg(test)]
mod native_navigation_tests {
    use super::tests::{fixture, frame};
    use super::*;
    #[test]
    fn canonical_native_tab_and_shift_tab_delegate_between_two_real_regions() {
        let (shared, mut runtime, main, right, _, _) = fixture();
        let surface = runtime.scene().root().id();
        runtime.focus_widget(surface);
        runtime.update(Vec2::new(900., 500.));
        let mut collector = input::UiInputCollector::default();
        collector.key_input(input::UiInputKey::Tab, true, false);
        frame(&mut runtime, &mut collector);
        assert_eq!(shared.borrow().as_ref().unwrap().focused, Some(main));
        collector.key_input(input::UiInputKey::Tab, true, false);
        frame(&mut runtime, &mut collector);
        assert_eq!(shared.borrow().as_ref().unwrap().focused, Some(right));
        collector.modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
        collector.key_input(input::UiInputKey::Tab, true, false);
        frame(&mut runtime, &mut collector);
        assert_eq!(shared.borrow().as_ref().unwrap().focused, Some(main));
        let live = shared.borrow();
        let live = live.as_ref().unwrap();
        assert!(live.host.driver(main).unwrap().scene().is_window_focused());
        assert!(!live.host.driver(right).unwrap().scene().is_window_focused());
    }
}
