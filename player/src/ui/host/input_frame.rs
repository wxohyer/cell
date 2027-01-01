//! Canonical Input frames enter the same composed UI driver on Native and Web.
use super::*;

/// Read-only arbitration at one original canonical index, after queued AX.
/// `events` are a global-coordinate observer view, not a second UI dispatch.
pub struct RuntimeUiInputStep<'a> {
    pub index: usize,
    pub event: Option<&'a input::UiInputEvent>,
    pub events: &'a [UiEventKind],
    pub window_focused: bool,
    pub ui_pointer_blocked: bool,
    pub ui_wheel_blocked: bool,
    pub ui_keyboard_blocked: bool,
    pub ui_pointer_captured: bool,
}
#[derive(Default)]
pub struct RuntimeUiInputDisposition {
    pub consumed: bool,
    pub blur_ui: bool,
    pub suppress_pointer_idle: bool,
}
pub struct RuntimeUiInputBatch {
    pub frames: Vec<(OwnerHandle, RuntimeUiFrame)>,
    pub focused: Option<OwnerHandle>,
}
struct FrameRegion {
    root: OwnerHandle,
    bounds: math::Rect,
    focused: bool,
    spatial: bool,
    world: bool,
}

impl RuntimeUiHost {
    /// Consumes the canonical event stream in order. Delta advances exactly once;
    /// IME/clipboard receipts survive intra-frame projection refresh and retire at
    /// this batch boundary. Returned events have already been queued to RunSession.
    pub fn update_input_frame(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
        size: Vec2,
        input: &input::UiInputFrame,
    ) -> Result<RuntimeUiFrame> {
        let root = self.root_region_owner(owner)?;
        let mut batch = self.update_canonical_regions(
            session,
            vec![FrameRegion {
                root,
                bounds: math::Rect::from_min_max(Vec2::ZERO, size),
                focused: true,
                spatial: false,
                world: false,
            }],
            input,
            None,
            None,
            |_| RuntimeUiInputDisposition::default(),
        )?;
        Ok(batch.frames.remove(0).1)
    }
    /// Window-region policy only: pointer coordinates become region-local,
    /// press-origin capture survives outside moves/releases, and only the
    /// selected region receives keyboard/IME commands. EUI owns their mapping.
    pub fn update_input_frame_in_region(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
        bounds: math::Rect,
        input: &input::UiInputFrame,
        focused: bool,
    ) -> Result<RuntimeUiFrame> {
        let mut batch = self.update_input_frame_in_regions(
            session,
            &[(owner, bounds, focused)],
            input,
            |_| RuntimeUiInputDisposition::default(),
        )?;
        Ok(batch.frames.remove(0).1)
    }
    /// All regions share one ordered event stream and one final batch boundary.
    /// An empty region list still observes Scene-only input exactly once.
    /// Regions must not overlap with positive area; shared edges are allowed.
    /// Geometry is rejected before any AX, input, or delta is consumed.
    pub fn update_input_frame_in_regions(
        &mut self,
        session: &mut RunSession,
        regions: &[(OwnerHandle, math::Rect, bool)],
        input: &input::UiInputFrame,
        observer: impl FnMut(RuntimeUiInputStep<'_>) -> RuntimeUiInputDisposition,
    ) -> Result<RuntimeUiInputBatch> {
        self.update_window_regions(session, regions, input, None, observer)
    }

    pub fn update_application_input_frame(
        &mut self,
        session: &mut RunSession,
        regions: &[(OwnerHandle, math::Rect, bool)],
        input: &input::UiInputFrame,
        blueprint_input: &mut crate::blueprint_input::BlueprintInputRoutes,
        bounds: math::Rect,
        observer: impl FnMut(RuntimeUiInputStep<'_>) -> RuntimeUiInputDisposition,
    ) -> Result<RuntimeUiInputBatch> {
        self.update_window_regions(
            session,
            regions,
            input,
            Some((blueprint_input, bounds)),
            observer,
        )
    }

    fn update_window_regions(
        &mut self,
        session: &mut RunSession,
        regions: &[(OwnerHandle, math::Rect, bool)],
        input: &input::UiInputFrame,
        blueprint_input: Option<(
            &mut crate::blueprint_input::BlueprintInputRoutes,
            math::Rect,
        )>,
        observer: impl FnMut(RuntimeUiInputStep<'_>) -> RuntimeUiInputDisposition,
    ) -> Result<RuntimeUiInputBatch> {
        if regions.len() > self.limits.instances {
            return Err(RuntimeUiHostError::Budget);
        }
        let mut normalized = Vec::new();
        for &(owner, bounds, focused) in regions {
            if [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
                .into_iter()
                .any(|v| !v.is_finite())
                || bounds.width() <= 0.
                || bounds.height() <= 0.
            {
                return Err(RuntimeUiHostError::InvalidValue);
            }
            let root = self.root_region_owner(owner)?;
            if normalized.iter().any(|r: &FrameRegion| r.root == root) {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if normalized.iter().any(|r| {
                bounds.min.x < r.bounds.max.x
                    && r.bounds.min.x < bounds.max.x
                    && bounds.min.y < r.bounds.max.y
                    && r.bounds.min.y < bounds.max.y
            }) {
                return Err(RuntimeUiHostError::InvalidValue);
            }
            normalized.push(FrameRegion {
                root,
                bounds,
                focused,
                spatial: true,
                world: false,
            });
        }
        self.append_world_regions(&mut normalized);
        self.update_canonical_regions(session, normalized, input, None, blueprint_input, observer)
    }

    /// A single active spatial pointer uses the same ordered keyboard, clipboard,
    /// IME and pointer transactions as the window. Rays are sampled at each
    /// event, so a move and a release in one batch retain distinct positions.
    pub fn update_world_ray_frame(
        &mut self,
        session: &mut RunSession,
        input: &input::UiInputFrame,
        rays: &[Option<cell_3d::picking::PickRay>],
        idle_ray: Option<cell_3d::picking::PickRay>,
    ) -> Result<RuntimeUiInputBatch> {
        if rays.len() != input.events().len() {
            return Err(RuntimeUiHostError::InvalidValue);
        }
        let mut regions = Vec::new();
        self.append_world_regions(&mut regions);
        self.update_canonical_regions(
            session,
            regions,
            input,
            Some((rays, idle_ray)),
            None,
            |_| RuntimeUiInputDisposition::default(),
        )
    }

    fn append_world_regions(&self, regions: &mut Vec<FrameRegion>) {
        for (&root, name) in &self.world_regions {
            let Some(region) = self.regions.get(name) else {
                continue;
            };
            if region.occupant != Some(root) {
                continue;
            }
            regions.push(FrameRegion {
                root,
                bounds: math::Rect::from_min_max(Vec2::ZERO, region.size),
                focused: self.world_input.focused() == Some(root),
                spatial: true,
                world: true,
            });
        }
    }
    /// Observe OS activation while the Run is gated, without delivering any
    /// application input, AX, clipboard operation, or simulation delta. Running
    /// input must use the ordered global loop instead of pre-reading frame focus.
    pub fn observe_inactive_window_focus(&mut self, input: &input::UiInputFrame) -> Result<()> {
        if self.host_gate == RuntimeInputGate::Running {
            return Err(RuntimeUiHostError::NotReady);
        }
        if input.events().len() > 4096 {
            return Err(RuntimeUiHostError::Budget);
        }
        for event in input.events() {
            let input::UiInputEventKind::WindowFocus(focused) = event.kind else {
                continue;
            };
            self.observe_window_focus_without_content(focused)?;
        }
        Ok(())
    }
    /// The display Host has suspended content after a failed complete frame.
    /// Observe only a real activation fact: no input, clock, focus acquisition,
    /// mounting or execution authorization is performed, even for a Running Run.
    pub fn observe_display_suspended_window_focus(&mut self, focused: bool) -> Result<()> {
        self.observe_window_focus_without_content(focused)
    }
    fn observe_window_focus_without_content(&mut self, focused: bool) -> Result<()> {
        if self.canonical_window_focused != focused && !focused {
            self.retire_unconsumed_input();
            let roots = self
                .ui
                .iter()
                .filter_map(|(owner, record)| record.region.is_some().then_some(*owner))
                .collect::<Vec<_>>();
            for root in roots {
                self.blur_owner(root)?;
            }
        }
        self.canonical_window_focused = focused;
        Ok(())
    }
    pub fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        let root = self.canonical_focused_region?;
        let owner = self.effective_focused_owner(root).unwrap_or(root);
        self.record(owner).ok()?.driver.clipboard_context()
    }
    pub fn complete_clipboard(&mut self, completion: eui::ClipboardCompletion) -> Result<bool> {
        if self.host_gate != RuntimeInputGate::Running {
            return Ok(false);
        }
        let owner = self.ui.iter().find_map(|(owner, record)| {
            (!record.close_pending
                && record.driver.scene().clipboard_session() == completion.session)
                .then_some(*owner)
        });
        let Some(owner) = owner else {
            return Ok(false);
        };
        if self
            .canonical_clipboard_completions
            .iter()
            .any(|(_, previous)| {
                previous.id == completion.id && previous.session == completion.session
            })
        {
            return Ok(false);
        }
        let bytes = completion_bytes(&completion);
        let retained = self
            .ui
            .values()
            .map(|record| {
                record
                    .bytes
                    .saturating_add(record.driver.retained_value_bytes().saturating_mul(2))
            })
            .sum::<usize>();
        if bytes > super::super::runtime_instance::MAX_RUNTIME_VALUE_BYTES
            || self.canonical_clipboard_completions.len() >= self.limits.pending
            || self
                .canonical_clipboard_completions
                .iter()
                .map(|(_, value)| completion_bytes(value))
                .sum::<usize>()
                .saturating_add(bytes)
                .saturating_add(retained)
                > self.limits.source_bytes
        {
            return Err(RuntimeUiHostError::Budget);
        }
        // Host replies arrive before the pending canonical frame is consumed.
        // Deferring delivery prevents a reply from applying before a later
        // focus/selection event which was already queued when it arrived.
        self.canonical_clipboard_completions
            .push_back((owner, completion));
        Ok(true)
    }
    fn flush_canonical_clipboard(&mut self, root: OwnerHandle) -> Result<()> {
        let count = self.canonical_clipboard_completions.len();
        for _ in 0..count {
            let Some((owner, completion)) = self.canonical_clipboard_completions.pop_front() else {
                break;
            };
            if !self.ui.contains_key(&owner) {
                continue;
            }
            if self.root_region_owner(owner)? != root {
                self.canonical_clipboard_completions
                    .push_back((owner, completion));
                continue;
            }
            self.record_mut(owner)?
                .driver
                .complete_clipboard(completion)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        }
        Ok(())
    }
    fn update_canonical_regions(
        &mut self,
        session: &mut RunSession,
        regions: Vec<FrameRegion>,
        input: &input::UiInputFrame,
        spatial_rays: Option<(
            &[Option<cell_3d::picking::PickRay>],
            Option<cell_3d::picking::PickRay>,
        )>,
        mut blueprint_input: Option<(
            &mut crate::blueprint_input::BlueprintInputRoutes,
            math::Rect,
        )>,
        mut observer: impl FnMut(RuntimeUiInputStep<'_>) -> RuntimeUiInputDisposition,
    ) -> Result<RuntimeUiInputBatch> {
        if input.events().len() > 4096 {
            return Err(RuntimeUiHostError::Budget);
        }
        self.synchronize_gate(session.observe().state)?;
        if eui::input_diagnostics::enabled() && !input.events().is_empty() {
            eui::input_diagnostics::emit(
                "runtime_gate",
                format_args!(
                    "run={:?} state={:?} window_focused={} gate={:?} input_events={}",
                    session.observe().run,
                    session.observe().state,
                    self.canonical_window_focused,
                    self.host_gate,
                    input.events().len()
                ),
            );
        }
        let roots = regions.iter().map(|r| r.root).collect::<Vec<_>>();
        let mut selected = regions.iter().rev().find(|r| r.focused).map(|r| r.root);
        let result = (|| {
            for r in &regions {
                if selected != Some(r.root) || !self.canonical_window_focused {
                    self.blur_owner(r.root)?;
                }
            }
            let mut frames = roots
                .iter()
                .map(|root| (*root, None))
                .collect::<BTreeMap<_, Option<RuntimeUiFrame>>>();
            let mut accessibility = self
                .take_accessibility_actions_for_roots(&roots, input.events().len())
                .into_iter()
                .peekable();
            let mut suppress_pointer = false;
            for index in 0..=input.events().len() {
                eui::input_diagnostics::event_index(index);
                while accessibility
                    .peek()
                    .is_some_and(|action| action.at <= index)
                {
                    let action = accessibility.next().expect("peeked AX");
                    let root = action.root;
                    let size = regions
                        .iter()
                        .find(|r| r.root == root)
                        .expect("selected AX region")
                        .bounds
                        .size();
                    match self.apply_accessibility_action(session, action, size) {
                        Ok(Some(frame)) => {
                            self.world_input.focus_owner(root);
                            selected = Some(root);
                            for other in &roots {
                                if *other != root {
                                    self.blur_owner(*other)?;
                                }
                            }
                            merge(frames.get_mut(&root).unwrap(), frame);
                        }
                        Ok(None) => {}
                        Err(error) => self.diagnose(error),
                    }
                }
                let raw = input.events().get(index);
                if let Some(input::UiInputEvent {
                    kind: input::UiInputEventKind::WindowFocus(focused),
                    ..
                }) = raw
                {
                    self.canonical_window_focused = *focused;
                    if !focused {
                        self.world_input.reset();
                        for root in &roots {
                            self.blur_owner(*root)?;
                            self.canonical_region_capture.remove(root);
                        }
                    }
                }
                let view = observer_events(raw);
                let point = raw
                    .and_then(|e| e.pointer_position)
                    .or_else(|| raw.is_none().then(|| input.pointer_position()).flatten());
                let mut pointer_blocked = false;
                let mut wheel_blocked = false;
                let mut keyboard_blocked = false;
                for r in &regions {
                    if let Some(point) =
                        point.filter(|p| !r.world && (!r.spatial || inside_region(r.bounds, *p)))
                    {
                        let scene = self.record(r.root)?.driver.main_scene();
                        let local = if r.spatial {
                            point - r.bounds.min
                        } else {
                            point
                        };
                        pointer_blocked |= scene.blocks_host_pointer_at(local);
                        wheel_blocked |= scene.blocks_host_wheel_at(local);
                    }
                    for (owner, record) in &self.ui {
                        if record.close_pending
                            || self.root_region_owner(*owner).ok() != Some(r.root)
                        {
                            continue;
                        }
                        let scene = record.driver.scene();
                        keyboard_blocked |= scene.overlay_keyboard_owned()
                            || (selected == Some(r.root)
                                && scene.is_window_focused()
                                && scene.focused_widget().is_some());
                    }
                }
                let world_hit = if let Some((rays, idle)) = spatial_rays {
                    let ray = rays.get(index).copied().unwrap_or(idle);
                    self.world_ray_at(ray)
                } else if self.world_input.is_captured() || !pointer_blocked && !wheel_blocked {
                    point.and_then(|p| self.world_pointer_at(p))
                } else {
                    None
                };
                if world_hit.is_some() {
                    pointer_blocked = true;
                    wheel_blocked = true;
                }
                let captured = roots.iter().any(|r| {
                    self.internal_capture.contains_key(r)
                        || self
                            .canonical_region_capture
                            .get(r)
                            .is_some_and(|(a, b)| *a || *b)
                });
                let mut blueprint_consumed = false;
                if let Some((routes, bounds)) = blueprint_input.as_mut()
                    && !routes.is_empty()
                {
                    routes.synchronize_focus(self.canonical_window_focused, !keyboard_blocked);
                    if self.canonical_window_focused
                        && let Some(event) = raw
                    {
                        let available = match event.kind {
                            _ if event.key_binding.is_some() => !keyboard_blocked,
                            input::UiInputEventKind::PointerButton { .. }
                            | input::UiInputEventKind::Gesture { .. } => {
                                !pointer_blocked
                                    && !captured
                                    && point.is_some_and(|point| inside_region(*bounds, point))
                            }
                            _ => false,
                        };
                        match routes.route(session, event, available) {
                            Ok(consumed) => blueprint_consumed = consumed,
                            Err(error) => routes.report_failure(session, &error),
                        }
                    }
                }
                let decision = if blueprint_consumed {
                    RuntimeUiInputDisposition {
                        consumed: true,
                        ..Default::default()
                    }
                } else {
                    observer(RuntimeUiInputStep {
                    index,
                    event: raw,
                    events: &view,
                    window_focused: self.canonical_window_focused,
                    ui_pointer_blocked: pointer_blocked,
                    ui_wheel_blocked: wheel_blocked,
                    ui_keyboard_blocked: keyboard_blocked,
                    ui_pointer_captured: captured,
                    })
                };
                if eui::input_diagnostics::enabled() && raw.is_some() {
                    eui::input_diagnostics::emit(
                        "runtime_route",
                        format_args!(
                            "run={:?} window_focused={} pointer_blocked={} wheel_blocked={} keyboard_blocked={} captured={} consumed={} blur_ui={}",
                            session.observe().run,
                            self.canonical_window_focused,
                            pointer_blocked,
                            wheel_blocked,
                            keyboard_blocked,
                            captured,
                            decision.consumed,
                            decision.blur_ui
                        ),
                    );
                }
                if raw.is_some_and(|e| {
                    matches!(
                        e.kind,
                        input::UiInputEventKind::PointerMove
                            | input::UiInputEventKind::PointerLeave
                            | input::UiInputEventKind::PointerButton { .. }
                            | input::UiInputEventKind::Wheel(_)
                            | input::UiInputEventKind::TouchpadScroll(_)
                            | input::UiInputEventKind::Pinch(_)
                    )
                }) {
                    suppress_pointer = decision.suppress_pointer_idle || decision.consumed;
                } else {
                    suppress_pointer |= decision.suppress_pointer_idle;
                }
                if decision.blur_ui {
                    // Retire before blur removes capture records, preserving the
                    // invalidated-release marker for any later platform reply.
                    self.retire_internal_capture(|root, _| roots.contains(&root));
                    let affected = self
                        .ui
                        .keys()
                        .copied()
                        .filter(|owner| {
                            self.root_region_owner(*owner)
                                .ok()
                                .is_some_and(|root| roots.contains(&root))
                        })
                        .collect::<Vec<_>>();
                    self.last_pointers
                        .retain(|(owner, _), _| !affected.contains(owner));
                    self.focus_intents
                        .retain(|intent| !affected.contains(&intent.owner));
                    for root in &roots {
                        self.blur_owner(*root)?;
                        self.canonical_region_capture.remove(root);
                    }
                    selected = None;
                    self.world_input.reset();
                }
                self.canonical_focused_region = selected.filter(|_| self.canonical_window_focused);
                let Some(raw) = raw else {
                    break;
                };
                if decision.consumed
                    || matches!(
                        raw.kind,
                        input::UiInputEventKind::PointerButton {
                            button: input::UiPointerButton::Middle,
                            ..
                        }
                    )
                {
                    continue;
                }
                if matches!(
                    raw.kind,
                    input::UiInputEventKind::PointerButton { pressed: true, .. }
                ) {
                    self.world_input.press(world_hit);
                    let next = world_hit.map(|h| h.owner).or_else(|| {
                        regions
                            .iter()
                            .rev()
                            .find(|r| {
                                !r.world
                                    && (!r.spatial
                                        || raw
                                            .pointer_position
                                            .is_some_and(|p| inside_region(r.bounds, p)))
                            })
                            .map(|r| r.root)
                    });
                    if selected != next {
                        for root in &roots {
                            if Some(*root) != next {
                                self.blur_owner(*root)?;
                            }
                        }
                        selected = next;
                    }
                }
                let focus_navigation = view
                    .iter()
                    .any(|e| matches!(e, UiEventKind::FocusNavigation(_)));
                for r in &regions {
                    let focused = (selected == Some(r.root)
                        || (selected.is_none() && focus_navigation))
                        && self.canonical_window_focused;
                    let mut routed;
                    let raw = if r.world || world_hit.is_some() {
                        routed = raw.clone();
                        routed.pointer_position = world_hit
                            .filter(|h| r.world && h.owner == r.root)
                            .map(|h| h.point);
                        &routed
                    } else {
                        raw
                    };
                    let event = if r.spatial {
                        let Some(event) = self.region_event(r.root, r.bounds, focused, raw) else {
                            continue;
                        };
                        event
                    } else {
                        raw.clone()
                    };
                    let Some((step, semantics)) = eui::runtime::canonical_input_event(&event)
                    else {
                        continue;
                    };
                    let frame = self.dispatch_canonical_step(
                        session,
                        r.root,
                        r.bounds.size(),
                        step,
                        semantics,
                    )?;
                    if frame.navigation_consumed {
                        self.world_input.focus_owner(r.root);
                        selected = Some(r.root);
                    }
                    merge(frames.get_mut(&r.root).unwrap(), frame);
                }
                if matches!(
                    raw.kind,
                    input::UiInputEventKind::PointerButton { pressed: false, .. }
                        | input::UiInputEventKind::PointerLeave
                ) && !self
                    .canonical_region_capture
                    .values()
                    .any(|(a, b)| *a || *b)
                {
                    self.world_input.release();
                }
            }
            self.canonical_focused_region = selected.filter(|_| self.canonical_window_focused);
            for r in &regions {
                self.flush_canonical_clipboard(r.root)?;
                let focused = selected == Some(r.root) && self.canonical_window_focused;
                let pointer = if suppress_pointer {
                    None
                } else {
                    (if r.world {
                        let hit = if let Some((_, ray)) = spatial_rays {
                            self.world_ray_at(ray)
                        } else {
                            input
                                .pointer_position()
                                .and_then(|p| self.world_pointer_at(p))
                        };
                        hit.filter(|h| h.owner == r.root).map(|h| h.point)
                    } else {
                        input.pointer_position()
                    })
                    .and_then(|position| {
                        (!r.spatial
                            || inside_region(r.bounds, position)
                            || self
                                .canonical_region_capture
                                .get(&r.root)
                                .is_some_and(|(a, b)| *a || *b))
                        .then_some(eui::PointerState {
                            position: if r.spatial {
                                position - r.bounds.min
                            } else {
                                position
                            },
                            pressed: input.pointer_down(),
                            released: false,
                        })
                    })
                };
                let lease = self.input_lease(r.root)?;
                let frame = self.update_with_lease(
                    session,
                    r.bounds.size(),
                    UiInput {
                        pointer,
                        window_focused: r.spatial.then_some(focused),
                        modifiers: input.modifiers(),
                        delta_seconds: input.delta_seconds(),
                        ..Default::default()
                    },
                    None,
                    lease,
                )?;
                merge(frames.get_mut(&r.root).unwrap(), frame);
            }
            Ok(RuntimeUiInputBatch {
                frames: roots
                    .iter()
                    .map(|root| {
                        (
                            *root,
                            frames.remove(root).unwrap().expect("final idle frame"),
                        )
                    })
                    .collect(),
                focused: selected,
            })
        })();
        // Finish each composed UI exactly once, including rejected/cancelled input.
        let owners = self
            .ui
            .keys()
            .copied()
            .filter(|owner| {
                self.root_region_owner(*owner)
                    .ok()
                    .is_some_and(|root| roots.contains(&root))
            })
            .collect::<Vec<_>>();
        for owner in owners {
            self.record_mut(owner)?.driver.finish_input_batch();
        }
        result
    }
    fn dispatch_canonical_step(
        &mut self,
        session: &mut RunSession,
        root: OwnerHandle,
        size: Vec2,
        step: UiInput,
        semantics: Vec<UiEventKind>,
    ) -> Result<RuntimeUiFrame> {
        let mut merged = None;
        if semantics.is_empty() {
            let lease = self.input_lease(root)?;
            merge(
                &mut merged,
                self.update_with_lease(session, size, step, None, lease)?,
            );
        } else {
            let pointer = step.pointer;
            let modifiers = step.modifiers;
            let mut first = Some(step);
            for event in semantics {
                let step = first.take().unwrap_or_else(|| UiInput {
                    pointer,
                    modifiers,
                    ..Default::default()
                });
                let lease = self.input_lease(root)?;
                merge(
                    &mut merged,
                    self.update_with_lease(session, size, step, Some(event), lease)?,
                );
            }
        }
        Ok(merged.expect("a canonical step yields a frame"))
    }
    fn region_event(
        &mut self,
        root: OwnerHandle,
        bounds: math::Rect,
        focused: bool,
        event: &input::UiInputEvent,
    ) -> Option<input::UiInputEvent> {
        use input::{UiInputEventKind as K, UiPointerButton as B};
        let inside = event
            .pointer_position
            .is_some_and(|position| inside_region(bounds, position));
        let captured = self
            .canonical_region_capture
            .get(&root)
            .copied()
            .unwrap_or_default();
        let mut routed = event.clone();
        match &event.kind {
            K::PointerMove => {
                if !inside && !captured.0 && !captured.1 {
                    routed.kind = K::PointerLeave;
                    routed.pointer_position = None;
                    return Some(routed);
                }
            }
            K::PointerLeave => {
                self.canonical_region_capture.remove(&root);
            }
            K::PointerButton { button, pressed } => {
                let held = match button {
                    B::Primary => captured.0,
                    B::Secondary => captured.1,
                    B::Middle | B::Back | B::Forward => return None,
                };
                if !inside && (*pressed || !held) {
                    return None;
                }
                let state = self.canonical_region_capture.entry(root).or_default();
                match button {
                    B::Primary => state.0 = *pressed,
                    B::Secondary => state.1 = *pressed,
                    B::Middle | B::Back | B::Forward => return None,
                }
                if !state.0 && !state.1 {
                    self.canonical_region_capture.remove(&root);
                }
            }
            K::Wheel(_) | K::TouchpadScroll(_) if !inside => return None,
            K::WindowFocus(_) => {
                routed.kind = K::WindowFocus(focused);
            }
            K::Modifiers | K::Key { .. } | K::Text(_) | K::Ime(_) | K::Command { .. }
                if !focused =>
            {
                return None;
            }
            _ => {}
        }
        routed.pointer_position = routed
            .pointer_position
            .map(|position| position - bounds.min);
        Some(routed)
    }
}
pub(super) fn merge(merged: &mut Option<RuntimeUiFrame>, mut next: RuntimeUiFrame) {
    let Some(mut previous) = merged.take() else {
        *merged = Some(next);
        return;
    };
    previous.events.append(&mut next.events);
    next.events = previous.events;
    previous.frame.actions.append(&mut next.frame.actions);
    next.frame.actions = previous.frame.actions;
    previous.frame.ui_events.append(&mut next.frame.ui_events);
    next.frame.ui_events = previous.frame.ui_events;
    previous
        .frame
        .clipboard_requests
        .append(&mut next.frame.clipboard_requests);
    next.frame.clipboard_requests = previous.frame.clipboard_requests;
    previous
        .frame
        .clipboard_reports
        .append(&mut next.frame.clipboard_reports);
    next.frame.clipboard_reports = previous.frame.clipboard_reports;
    if next.frame.clipboard_text.is_none() {
        next.frame.clipboard_text = previous.frame.clipboard_text;
    }
    next.frame.mesh_changed |= previous.frame.mesh_changed;
    next.frame.wheel_consumed |= previous.frame.wheel_consumed;
    next.navigation_consumed |= previous.navigation_consumed;
    next.frame.timings.layout += previous.frame.timings.layout;
    next.frame.timings.interaction += previous.frame.timings.interaction;
    next.frame.timings.mesh += previous.frame.timings.mesh;
    next.frame.timings.tree_nodes_visited = next
        .frame
        .timings
        .tree_nodes_visited
        .saturating_add(previous.frame.timings.tree_nodes_visited);
    next.frame.timings.widgets_advanced = next
        .frame
        .timings
        .widgets_advanced
        .saturating_add(previous.frame.timings.widgets_advanced);
    next.frame.timings.layout_passes = next
        .frame
        .timings
        .layout_passes
        .saturating_add(previous.frame.timings.layout_passes);
    next.frame.timings.mesh_rebuilt |= previous.frame.timings.mesh_rebuilt;
    next.frame.timings.base_mesh_reused &= previous.frame.timings.base_mesh_reused;
    *merged = Some(next);
}

fn inside_region(bounds: math::Rect, point: Vec2) -> bool {
    point.x >= bounds.min.x
        && point.x < bounds.max.x
        && point.y >= bounds.min.y
        && point.y < bounds.max.y
}

pub(super) fn completion_bytes(completion: &eui::ClipboardCompletion) -> usize {
    match &completion.result {
        Ok(Some(text)) | Err(eui::ClipboardFailure::Platform(text)) => text.len(),
        _ => 0,
    }
}

// Observer-only global-coordinate events. The retained UI still receives the
// original canonical conversion exactly once; pointer views are never replayed.
pub(super) fn observer_events(raw: Option<&input::UiInputEvent>) -> Vec<UiEventKind> {
    use input::UiInputEventKind as K;
    let Some(raw) = raw else {
        return Vec::new();
    };
    let mut events = eui::runtime::canonical_input_event(raw)
        .map(|(_, events)| events)
        .unwrap_or_default();
    let pointer = match &raw.kind {
        K::PointerMove => Some((eui::PointerEventKind::Move, eui::PointerButton::Primary)),
        K::PointerLeave => Some((eui::PointerEventKind::Leave, eui::PointerButton::Primary)),
        K::PointerButton { button, pressed } => Some((
            if *pressed {
                eui::PointerEventKind::Down
            } else {
                eui::PointerEventKind::Up
            },
            match button {
                input::UiPointerButton::Primary => eui::PointerButton::Primary,
                input::UiPointerButton::Secondary => eui::PointerButton::Secondary,
                input::UiPointerButton::Middle
                | input::UiPointerButton::Back
                | input::UiPointerButton::Forward => return events,
            },
        )),
        _ => None,
    };
    if let Some((mut kind, button)) = pointer {
        // A release outside the window can lack any current coordinate. It
        // retires navigation without inventing a drag delta toward the origin.
        if raw.pointer_position.is_none() {
            if kind == eui::PointerEventKind::Up {
                kind = eui::PointerEventKind::Cancel;
            } else if kind != eui::PointerEventKind::Leave {
                return events;
            }
        }
        events.push(UiEventKind::Pointer(eui::PointerEvent {
            kind,
            button,
            position: raw.pointer_position.unwrap_or(Vec2::ZERO),
            pressed: if button == eui::PointerButton::Primary {
                raw.pointer_down
            } else {
                raw.secondary_pointer_down
            },
            modifiers: raw.modifiers,
        }));
    }
    if let K::Wheel(delta) | K::TouchpadScroll(delta) = raw.kind
        && let Some(position) = raw.pointer_position
    {
        events.push(UiEventKind::Wheel(eui::UiWheelEvent { position, delta }));
    }
    if let K::WindowFocus(focused) = raw.kind {
        events.push(UiEventKind::Focus(eui::UiFocusEvent {
            kind: if focused {
                eui::UiFocusEventKind::In
            } else {
                eui::UiFocusEventKind::Out
            },
            origin: eui::FocusOrigin::Programmatic,
        }));
    }
    events
}
