//! Accessibility projects the real running scenes and reuses their semantic route.
use super::*;
use eui::{SemanticsAction, SemanticsActionRequest, SemanticsNode, SemanticsRole, WidgetSemantics};
use math::Rect;

pub(super) struct QueuedAccessibilityAction {
    pub(super) at: usize,
    pub(super) root: OwnerHandle,
    source: RuntimeUiInputLease,
    request: SemanticsActionRequest,
}
impl RuntimeUiHost {
    /// Bounds and owner selection come from the Native/Web surface. Widget and
    /// virtual resource identities remain those of the real running UiScenes.
    pub fn semantics_tree_in_regions(
        &self,
        regions: &[(OwnerHandle, Rect)],
    ) -> Option<SemanticsNode> {
        let mut children = Vec::new();
        let mut bounds: Option<Rect> = None;
        for (owner, region) in regions {
            let Some(record) = self.ui.get(owner) else {
                continue;
            };
            if record.close_pending || record.region.is_none() {
                continue;
            }
            let Some(mut tree) = record.driver.main_scene().semantics_tree() else {
                continue;
            };
            translate(&mut tree, region.min);
            let wrapper = eui::virtual_semantics_id(
                self.accessibility_namespace,
                &format!("runtime-region:{owner:?}"),
            );
            children.push(SemanticsNode {
                id: wrapper,
                owner: wrapper,
                clips_children: true,
                bounds: *region,
                enabled: self.host_gate == RuntimeInputGate::Running,
                focused: false,
                semantics: WidgetSemantics::with_role(SemanticsRole::Group),
                children: vec![tree],
            });
            bounds = Some(match bounds {
                None => *region,
                Some(previous) => Rect::from_min_max(
                    Vec2::new(
                        previous.min.x.min(region.min.x),
                        previous.min.y.min(region.min.y),
                    ),
                    Vec2::new(
                        previous.max.x.max(region.max.x),
                        previous.max.y.max(region.max.y),
                    ),
                ),
            });
        }
        if let Some(frame) = &self.world_input.frame {
            let active = self.world_input.active_display();
            let mut panels = frame
                .panels
                .iter()
                .filter(|p| p.placement.surface.interactive)
                .collect::<Vec<_>>();
            panels.sort_by_key(|p| active != Some((p.owner, p.placement.component)));
            let mut exposed = std::collections::BTreeSet::new();
            for panel in panels {
                if exposed.contains(&panel.owner) {
                    continue;
                }
                let Some(driver) = self.driver(panel.owner).ok() else {
                    continue;
                };
                let Some((view, _)) = driver.surface_view(panel.placement.surface.node) else {
                    continue;
                };
                let Some(mut tree) = driver.view_scene(view).and_then(UiScene::semantics_tree)
                else {
                    continue;
                };
                let Some(offset) = self.surface_view_offset(panel.owner, view) else {
                    continue;
                };
                translate(&mut tree, offset);
                if !project_node(&mut tree, frame, panel) {
                    continue;
                }
                let r = tree.bounds;
                bounds = Some(bounds.map_or(r, |b| {
                    Rect::from_min_max(
                        Vec2::new(r.min.x.min(b.min.x), r.min.y.min(b.min.y)),
                        Vec2::new(r.max.x.max(b.max.x), r.max.y.max(b.max.y)),
                    )
                }));
                exposed.insert(panel.owner);
                children.push(tree);
            }
        }
        Some(SemanticsNode {
            id: self.accessibility_namespace,
            owner: self.accessibility_namespace,
            clips_children: false,
            bounds: bounds?,
            enabled: self.host_gate == RuntimeInputGate::Running,
            focused: false,
            semantics: WidgetSemantics::with_role(SemanticsRole::Group),
            children,
        })
    }
    /// Capture physical source and insertion position when the OS delivers an
    /// action. Actions never become author commands or serialized execution grants.
    pub fn queue_accessibility_action_after_input(
        &mut self,
        request: SemanticsActionRequest,
        event_count: usize,
    ) -> Result<()> {
        if self.host_gate != RuntimeInputGate::Running
            || self.canonical_accessibility_actions.len() >= 64
        {
            eui::input_diagnostics::emit(
                "ax_rejected",
                format_args!(
                    "target={:?} action={:?} reason=gate_or_queue_limit",
                    request.target,
                    request.action.kind()
                ),
            );
            return Err(RuntimeUiHostError::NotReady);
        }
        if matches!(&request.action, SemanticsAction::SetValue(value) if value.len() > 64 * 1024) {
            return Err(RuntimeUiHostError::Budget);
        }
        for (owner, record) in &self.ui {
            if record.close_pending || record.region.is_none() {
                continue;
            }
            if record
                .driver
                .main_scene()
                .semantics_tree()
                .is_some_and(|tree| tree.find(request.target).is_some())
            {
                let source = RuntimeUiInputLease {
                    owner: *owner,
                    region_generation: record
                        .mount_generation()
                        .ok_or(RuntimeUiHostError::NotReady)?,
                    driver: record
                        .driver
                        .view_lease(record.driver.main_view())
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                };
                self.canonical_accessibility_actions
                    .push_back(QueuedAccessibilityAction {
                        at: event_count,
                        root: *owner,
                        source,
                        request,
                    });
                return Ok(());
            }
        }
        Err(RuntimeUiHostError::InvalidHandle)
    }
    pub(super) fn take_accessibility_actions_for_roots(
        &mut self,
        roots: &[OwnerHandle],
        event_count: usize,
    ) -> Vec<QueuedAccessibilityAction> {
        let mut selected = Vec::new();
        let count = self.canonical_accessibility_actions.len();
        for _ in 0..count {
            let Some(mut action) = self.canonical_accessibility_actions.pop_front() else {
                break;
            };
            if !self.ui.contains_key(&action.root) {
                continue;
            }
            if roots.contains(&action.root) {
                action.at = action.at.min(event_count);
                selected.push(action);
            } else {
                self.canonical_accessibility_actions.push_back(action);
            }
        }
        selected.sort_by_key(|action| action.at);
        selected
    }
    pub(super) fn apply_accessibility_action(
        &mut self,
        session: &mut RunSession,
        queued: QueuedAccessibilityAction,
        size: Vec2,
    ) -> Result<Option<RuntimeUiFrame>> {
        if eui::input_diagnostics::enabled() {
            eui::input_diagnostics::emit(
                "ax_apply",
                format_args!(
                    "run={:?} owner={:?} target={:?} action={:?} window_focused={} state={:?} region_generation={}",
                    session.observe().run,
                    queued.root,
                    queued.request.target,
                    queued.request.action.kind(),
                    self.canonical_window_focused,
                    session.observe().state,
                    queued.source.region_generation
                ),
            );
        }
        if !self.canonical_window_focused
            || session.observe().state != RunState::Running
            || session
                .validate_handle(RuntimeHandle::Owner(queued.root))
                .is_err()
        {
            eui::input_diagnostics::emit(
                "ax_rejected",
                format_args!(
                    "owner={:?} target={:?} reason=focus_state_or_owner",
                    queued.root, queued.request.target
                ),
            );
            return Ok(None);
        }
        let Ok(record) = self.record(queued.root) else {
            return Ok(None);
        };
        let lease = record
            .driver
            .view_lease(record.driver.main_view())
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        if record.close_pending
            || record.mount_generation() != Some(queued.source.region_generation)
            || !lease.same_view_generation(queued.source.driver)
        {
            eui::input_diagnostics::emit(
                "ax_rejected",
                format_args!(
                    "owner={:?} target={:?} reason=retired_or_stale_view",
                    queued.root, queued.request.target
                ),
            );
            return Ok(None);
        }
        if self.focus_intents.len() >= self.limits.pending {
            return Err(RuntimeUiHostError::Budget);
        }
        let target = self.main_target(queued.root)?;
        self.focus_leaf(queued.root, Some(target))?;
        let frame = self
            .record_mut(queued.root)?
            .driver
            .perform_proxy_semantics(
                size,
                queued.request.target,
                queued.request.action,
                queued.source.driver,
            )
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        self.route_frame_events(session, queued.root, &frame)?;
        eui::input_diagnostics::emit(
            "ax_dispatched",
            format_args!(
                "owner={:?} action_events={} claim=dispatch_not_business_result",
                queued.root,
                frame.events.len()
            ),
        );
        // A virtual resource target queues a Proxy intent. Drain it before the
        // next canonical event so that text/focus order matches native arrival.
        let lease = self.input_lease(queued.root)?;
        let projected = self.update_composed_input(
            session,
            size,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )?;
        let mut merged = Some(frame);
        super::input_frame::merge(&mut merged, projected);
        self.canonical_focused_region = Some(queued.root);
        self.focus_intents.push_back(self.input_lease(queued.root)?);
        Ok(merged)
    }
}
fn translate(node: &mut SemanticsNode, offset: Vec2) {
    node.bounds = Rect::from_min_max(node.bounds.min + offset, node.bounds.max + offset);
    for child in &mut node.children {
        translate(child, offset);
    }
}

fn project_node(
    node: &mut SemanticsNode,
    frame: &crate::scene::world_ui::WorldUiPresentation,
    panel: &crate::scene::world_ui::WorldUiPanel,
) -> bool {
    let Some(bounds) = frame.window_bounds(panel, node.bounds) else {
        return false;
    };
    node.bounds = bounds;
    node.children
        .retain_mut(|child| project_node(child, frame, panel));
    true
}
