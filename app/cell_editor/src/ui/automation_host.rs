//! Running-window automation: observations and view intents share the existing Host.
use super::*;

impl CellEditor {
    pub(super) fn boot_automation(&mut self, wake: eui_winit::HostWaker) {
        self.project_controller
            .set_host_completion_waker(wake.clone());
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        if self.automation.is_none() {
            match crate::automation::Automation::start(wake) {
                Ok(server) => self.automation = Some(server),
                Err(error) => log::error!("自动化端点启动失败：{}", error.message),
            }
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        let _ = wake;
    }

    pub(super) fn pump_automation(&mut self) -> bool {
        let mut changed = false;
        // Local completions must be consumed even when the optional Unix bridge is unavailable.
        for _ in 0..8 {
            let Some(outcome) = self.project_controller.poll_async() else {
                break;
            };
            self.apply_project_outcome(outcome);
            changed = true;
        }
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            use crate::automation::HostContext;
            let Some(mut server) = self.automation.take() else {
                return changed;
            };
            let was_mutating = server.is_mutating();
            let session = self.project_controller.automation_session();
            let generation = self.project_controller.automation_generation();
            let busy = self.project_controller.local_pending_operation();
            let write_access = self.project_controller.has_project_write_access();
            // The endpoint defaults to same-user read access. Write activation is explicit.
            let writes =
                std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value == "1");
            let project_scope = self
                .project_controller
                .current_project_id()
                .and_then(|project| {
                    "project"
                        .parse::<cell_permission::ScopePath>()
                        .ok()?
                        .child(project.to_string())
                        .ok()
                });
            let authorize =
                |operation: &str, requirements: &[cell_project::AuthorizationRequirement]| {
                    authorize_host_operation(
                        operation,
                        requirements,
                        project_scope.as_ref(),
                        writes,
                        write_access,
                    )
                };
            let state = self.automation_observation();
            let mut view_changed = false;
            server.pump(
                HostContext {
                    runtime_access: self.automation_runtime_access(),
                    session,
                    session_generation: generation,
                    state,
                    busy,
                    authorize: &authorize,
                },
                &mut |intent| {
                    let observe_only = matches!(
                        intent,
                        crate::automation::ViewIntent::PreviewObserve { .. }
                            | crate::automation::ViewIntent::RuntimePoll { .. }
                            | crate::automation::ViewIntent::ProjectPoll { .. }
                            | crate::automation::ViewIntent::Runtime {
                                control: crate::automation::RuntimeIntent::Observe { .. }
                                    | crate::automation::RuntimeIntent::UiObserve { .. }
                                    | crate::automation::RuntimeIntent::Interfaces { .. },
                                ..
                            }
                    );
                    let result = self.automation_view_intent(intent);
                    view_changed |= result.is_ok() && !observe_only;
                    result
                },
            );
            self.project_controller
                .set_external_command_pending(server.is_mutating());
            changed |= view_changed || was_mutating != server.is_mutating();
            for result in server.take_completed_results() {
                let outcome = self.project_controller.consume_automation_result(
                    result.project,
                    result.session_generation,
                    result.result,
                );
                self.apply_project_outcome(outcome);
                changed = true;
            }
            self.automation = Some(server);
            changed
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        {
            changed
        }
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    fn automation_observation(&self) -> serde_json::Value {
        let active = self
            .editor_documents
            .active_titlebar_document(&self.declarative)
            .map(|(project, asset, kind, root, group, _)| {
                serde_json::json!({
                    "project":project,"asset":asset,"editor_kind":format!("{kind:?}"),
                    "view_root":root,"group":group,
                    "mode":if kind == EditorKind::Ui { self.editor_documents.active_ui_views().map(|views| format!("{:?}",views.mode())) } else { None },
                    "zoom_factor":match kind { EditorKind::Ui => self.editor_documents.active_ui_views().map(|views|views.zoom_factor()), EditorKind::Blueprint => Some(self.blueprint_views.zoom_factor()), _ => None },
                })
            });
        serde_json::json!({
            "project":self.project_controller.current_project_id(),
            "session_generation":self.project_controller.automation_generation(),
            "active_view":active,"pending":self.project_controller.has_pending_operation(),
            "write_enabled":self.project_controller.has_project_write_access() && std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value=="1"),
            "observation_kind":"workbench_view_state",
            "author_state_source":"document.query",
        })
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    fn preview_observation(&self, expected_generation: Option<&str>) -> crate::automation::Reply {
        use crate::automation::BridgeError;
        let Some((asset, EditorKind::Ui)) = self.project_controller.active_document() else {
            return Err(BridgeError::unsupported("活动文档不是 UI"));
        };
        let views = self
            .editor_documents
            .active_ui_views()
            .ok_or_else(|| BridgeError::unsupported("UI 预览不可用"))?;
        let observation = views.observe_preview_automation().map_err(preview_error)?;
        let lease = self.preview_host_lease(&views, &observation);
        if expected_generation.is_some_and(|expected| expected != lease) {
            return Err(BridgeError::new(
                "stale_observation",
                "预览观察已失效，请重新观察",
            ));
        }
        let (canvas, pan, zoom) = views.preview_canvas_transform();
        let world = |rect: math::Rect| {
            math::Rect::from_min_max(
                canvas.min + pan + rect.min * zoom,
                canvas.min + pan + rect.max * zoom,
            )
        };
        let outer_blocked = !self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty();
        let nodes = observation.nodes.iter().map(|node| {
            let bounds = world(node.bounds);
            let clip = world(node.clip);
            let clipped = math::Rect::from_min_max(
                Vec2::new(clip.min.x.max(canvas.min.x), clip.min.y.max(canvas.min.y)),
                Vec2::new(clip.max.x.min(canvas.max.x).max(clip.min.x.max(canvas.min.x)),
                          clip.max.y.min(canvas.max.y).max(clip.min.y.max(canvas.min.y))),
            );
            let visible = node.visible && bounds.min.x < clipped.max.x && bounds.max.x > clipped.min.x
                && bounds.min.y < clipped.max.y && bounds.max.y > clipped.min.y
                && clipped.width() > 0. && clipped.height() > 0.;
            let semantics = &node.semantics;
            serde_json::json!({
                "source":node.source,"parent":node.parent,"target":node.target,
                "bounds":rect_observation(bounds),"clip":rect_observation(clipped),
                "preview_bounds":rect_observation(node.bounds),"preview_clip":rect_observation(node.clip),
                "visible":visible,"enabled":node.enabled,"focused":node.focused,
                "role":format!("{:?}",semantics.role),"label":semantics.label,
                "description":semantics.description,"sensitive":semantics.sensitive,
                "value":if semantics.sensitive {None} else {semantics.value.as_ref()},
                "text_selection":if semantics.sensitive {None} else {semantics.text_selection},
                "read_only":semantics.read_only,
                "actions":if outer_blocked {Vec::new()} else {semantics.actions.iter().map(|action|format!("{action:?}")).collect::<Vec<_>>()},
            })
        }).collect::<Vec<_>>();
        Ok(serde_json::json!({
            "observation_kind":"runtime_preview","project":self.project_controller.current_project_id(),
            "asset":asset,"session_generation":self.project_controller.automation_generation(),
            "generation":lease,"document_revision":observation.document_revision,
            "mode":format!("{:?}",views.mode()),
            "viewport":{"width":observation.viewport.x,"height":observation.viewport.y},
            "transform":{"origin":[canvas.min.x+pan.x,canvas.min.y+pan.y],"scale":zoom,
                "canvas_clip":rect_observation(canvas),"coordinate_space":"window_logical_pixels"},
            "interaction_blocked":observation.interaction_blocked || outer_blocked,"host_window_focused":self.declarative.runtime().scene().is_window_focused(),"nodes":nodes,
        }))
    }

    /// View lease binds all outer observation coordinates and ownership, not author history.
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    fn preview_host_lease(
        &self,
        views: &ui_editor_frontend::UiAuthorViews,
        observation: &ui_editor_frontend::author_preview::automation::PreviewAutomationObservation,
    ) -> String {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.project_controller.current_project_id().hash(&mut hash);
        self.project_controller
            .automation_generation()
            .hash(&mut hash);
        self.project_controller
            .active_document()
            .map(|(asset, kind)| (asset, format!("{kind:?}")))
            .hash(&mut hash);
        self.editor_documents
            .active_titlebar_document(&self.declarative)
            .map(|(project, asset, kind, root, group, _)| {
                (project, asset, format!("{kind:?}"), root, group)
            })
            .hash(&mut hash);
        format!("{:?}", views.mode()).hash(&mut hash);
        let (canvas, pan, zoom) = views.preview_canvas_transform();
        for value in [
            canvas.min.x,
            canvas.min.y,
            canvas.max.x,
            canvas.max.y,
            pan.x,
            pan.y,
            zoom,
        ] {
            value.to_bits().hash(&mut hash);
        }
        self.declarative
            .runtime()
            .scene()
            .is_window_focused()
            .hash(&mut hash);
        (!self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty())
        .hash(&mut hash);
        // Keep the entire unique inner preview lease; never truncate it to a numeric ID.
        format!("{}:host:{:016x}", observation.generation, hash.finish())
    }

    #[cfg(all(unix, not(target_arch = "wasm32")))]
    fn automation_view_intent(
        &mut self,
        intent: crate::automation::ViewIntent,
    ) -> crate::automation::Reply {
        use crate::automation::{BridgeError, EditorMode, ViewIntent};
        match &intent {
            ViewIntent::Runtime { operation, control } => {
                return self.automation_runtime_intent(operation.clone(), control.clone());
            }
            ViewIntent::RuntimePoll { sequence } => return self.automation_runtime_poll(*sequence),
            ViewIntent::Project { operation, control } => {
                return self.automation_project_intent(operation.clone(), control.clone());
            }
            ViewIntent::ProjectPoll { sequence } => return self.automation_project_poll(*sequence),
            _ => {}
        }
        let unsupported = || BridgeError::unsupported("当前编辑器不支持该视图意图");
        if !matches!(intent, ViewIntent::PreviewObserve { .. })
            && !self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .entries()
                .is_empty()
        {
            return Err(BridgeError::new(
                "view_blocked",
                "工作台浮层正在接收输入，请关闭后再操作预览",
            ));
        }
        match intent {
            ViewIntent::Project { .. }
            | ViewIntent::ProjectPoll { .. }
            | ViewIntent::Runtime { .. }
            | ViewIntent::RuntimePoll { .. } => {
                unreachable!("runtime intents dispatched before author overlay guards")
            }
            ViewIntent::ActivateDocument { asset } => {
                let project = self
                    .project_controller
                    .current_project_id()
                    .ok_or_else(unsupported)?;
                let outcome = self.project_controller.open_document(project, asset);
                if outcome.error_code.is_some() {
                    return Err(BridgeError::new("view_failed", outcome.status));
                }
                self.apply_project_outcome(outcome);
            }
            ViewIntent::SetMode { asset, mode } => {
                if self.project_controller.active_document() != Some((asset, EditorKind::Ui)) {
                    return Err(unsupported());
                }
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or_else(unsupported)?;
                views.activate_titlebar_mode(match mode {
                    EditorMode::Design => ui_editor_frontend::author_view::UiAuthorMode::Design,
                    EditorMode::Preview => ui_editor_frontend::author_view::UiAuthorMode::Preview,
                });
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            }
            ViewIntent::Fit { asset } => match self.project_controller.active_document() {
                Some((current, EditorKind::Ui)) if current == asset => {
                    let views = self
                        .editor_documents
                        .active_ui_views()
                        .ok_or_else(unsupported)?;
                    views.fit_canvas();
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                Some((current, EditorKind::Blueprint)) if current == asset => {
                    self.blueprint_views
                        .fit_canvas(self.declarative.runtime_mut().scene_mut());
                }
                _ => return Err(unsupported()),
            },
            ViewIntent::SetZoom { asset, factor } => {
                if !factor.is_finite() || !(0.1..=8.).contains(&factor) {
                    return Err(BridgeError::new("invalid_parameter", "缩放范围为10%–800%"));
                }
                match self.project_controller.active_document() {
                    Some((current, EditorKind::Ui)) if current == asset => {
                        let views = self
                            .editor_documents
                            .active_ui_views()
                            .ok_or_else(unsupported)?;
                        views.set_zoom_factor(factor);
                        views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                    Some((current, EditorKind::Blueprint)) if current == asset => {
                        self.blueprint_views.set_zoom_factor(factor);
                        self.blueprint_views
                            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                    _ => return Err(unsupported()),
                }
            }
            ViewIntent::PreviewPerform {
                asset,
                expected_generation,
                target,
                action,
            } => {
                if self.project_controller.active_document() != Some((asset, EditorKind::Ui)) {
                    return Err(unsupported());
                }
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or_else(unsupported)?;
                let (canvas, _, _) = views.preview_canvas_transform();
                if canvas.width() <= 0. || canvas.height() <= 0. {
                    return Err(BridgeError::new("view_blocked", "当前预览画布不可见"));
                }
                let observation = views.observe_preview_automation().map_err(preview_error)?;
                if self.preview_host_lease(&views, &observation) != expected_generation {
                    return Err(BridgeError::new(
                        "stale_observation",
                        "预览观察已失效，请重新观察",
                    ));
                }
                let node = observation
                    .nodes
                    .iter()
                    .find(|node| node.target == target)
                    .ok_or_else(|| BridgeError::new("invalid_target", "目标不属于当前预览"))?;
                let lease =
                    ui_editor_frontend::author_preview::automation::PreviewAutomationTarget {
                        generation: observation.generation.clone(),
                        source: node.source,
                        target,
                    };
                let host_focused = self.declarative.runtime().scene().is_window_focused();
                let needs_owner_focus = !matches!(
                    action,
                    crate::automation::protocol::PreviewAction::ScrollIntoView
                );
                views
                    .perform_preview_automation(&lease, action.into_semantics(), host_focused)
                    .map_err(preview_error)?;
                if needs_owner_focus {
                    if let Some(canvas) = views.canvas_widget_id(self.declarative.runtime().scene())
                    {
                        // Focus joins the same ordered semantic Input transaction as native AX;
                        // subsequent keyboard/IME/clipboard events belong to this preview owner.
                        self.declarative
                            .runtime_mut()
                            .perform_semantics_action_after_input(
                                eui::SemanticsActionRequest {
                                    target: canvas,
                                    action: eui::SemanticsAction::Focus,
                                },
                                0,
                            );
                    }
                }
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                return self.preview_observation(None);
            }
            ViewIntent::PreviewObserve {
                expected_generation,
            } => {
                return self.preview_observation(expected_generation.as_deref());
            }
        }
        self.sync_editor_titlebar();
        Ok(self.automation_observation())
    }
}

/// The local grant is a capability subset of the existing session, not a new Principal.
/// ProjectSession independently authorizes the prepared command again at application time.
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn authorize_host_operation(
    operation: &str,
    requirements: &[cell_project::AuthorizationRequirement],
    project_scope: Option<&cell_permission::ScopePath>,
    writes_granted: bool,
    project_writable: bool,
) -> bool {
    if matches!(operation, "project.create" | "project.open") {
        // Provider lifecycle access is independent of the currently open project's
        // writer lease. Its own terminal receipt must survive opening read-only.
        return writes_granted && requirements.is_empty();
    }
    authorize_delegation(
        operation,
        requirements,
        project_scope,
        writes_granted && project_writable,
    )
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn authorize_delegation(
    operation: &str,
    requirements: &[cell_project::AuthorizationRequirement],
    project_scope: Option<&cell_permission::ScopePath>,
    writable: bool,
) -> bool {
    if matches!(
        operation,
        "run.observe" | "run.ui.observe" | "run.interfaces" | "run.poll"
    ) {
        return project_scope.is_some_and(|scope| {
            requirements.iter().all(|requirement| {
                scope.is_ancestor_of(&requirement.scope)
                    && requirement.capability.as_str() == "asset.view"
            })
        });
    }
    if matches!(
        operation,
        "project.catalog"
            | "project.entrypoint"
            | "document.query"
            | "capabilities.discover"
            | "editor.view_intent"
            | "preview.observe"
            | "preview.perform"
            | "run.observe"
            | "run.ui.observe"
            | "run.interfaces"
            | "run.poll"
    ) {
        return requirements.is_empty();
    }
    if !writable
        || !matches!(
            operation,
            "command.prepare.semantic"
                | "command.prepare.create"
                | "command.prepare.rename"
                | "command.prepare.delete"
                | "command.prepare.move"
                | "command.prepare.duplicate"
                | "command.prepare.set_entrypoint"
                | "command.apply"
                | "project.save_all"
                | "document.save"
                | "history.undo"
                | "history.redo"
                | "domain.migration.prepare"
                | "domain.migration.apply"
                | "run.start"
                | "run.pause"
                | "run.resume"
                | "run.stop"
                | "run.cancel_start"
                | "run.ui.perform"
                | "resource.import3d.prepare"
                | "resource.import3d.cancel"
        )
    {
        return false;
    }
    let Some(project_scope) = project_scope else {
        return false;
    };
    requirements.iter().all(|requirement| {
        project_scope.is_ancestor_of(&requirement.scope)
            && (matches!(
                requirement.capability.as_str(),
                "asset.view"
                    | "project.domain.edit"
                    | "project.domain.commit"
                    | "project.resource.create"
                    | "project.resource.rename"
                    | "project.resource.delete"
                    | "project.resource.move"
                    | "project.resource.duplicate"
                    | "project.resource.restore"
                    | "project.resource.set_entrypoint"
            ) || (matches!(
                operation,
                "domain.migration.prepare" | "domain.migration.apply"
            ) && matches!(
                requirement.capability.as_str(),
                "project.migrate" | "project.checkpoint"
            )))
    })
}

#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod delegation_tests {
    use super::{authorize_delegation, authorize_host_operation};
    use cell_permission::ScopePath;
    use cell_project::AuthorizationRequirement;

    fn requirement(capability: &str, scope: &str) -> AuthorizationRequirement {
        AuthorizationRequirement {
            capability: capability.parse().unwrap(),
            scope: scope.parse().unwrap(),
        }
    }

    #[test]
    fn provider_lifecycle_grant_survives_readonly_project_without_expanding_author_access() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        for operation in ["project.create", "project.open"] {
            assert!(authorize_host_operation(operation, &[], None, true, false));
            assert!(authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                true,
                false
            ));
            assert!(!authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                false,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &[requirement("policy.write", "/")],
                Some(&scope),
                true,
                true
            ));
        }
        assert!(!authorize_host_operation(
            "command.apply",
            &[],
            Some(&scope),
            true,
            false
        ));
        assert!(!authorize_host_operation(
            "project.unsupported",
            &[],
            None,
            true,
            false
        ));
        for operation in ["resource.import3d.prepare", "resource.import3d.cancel"] {
            assert!(authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                true,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                true,
                false
            ));
        }
    }

    #[test]
    fn explicit_write_opt_in_and_known_operations_are_required() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        assert!(authorize_delegation("project.catalog", &[], None, false));
        assert!(authorize_delegation("project.entrypoint", &[], None, false));
        assert!(!authorize_delegation(
            "command.apply",
            &[],
            Some(&scope),
            false
        ));
        assert!(!authorize_delegation("command.apply", &[], None, true));
        assert!(authorize_delegation(
            "history.undo",
            &[],
            Some(&scope),
            true
        ));
        assert!(!authorize_delegation(
            "command.prepare.unsupported",
            &[],
            Some(&scope),
            true
        ));
        assert!(!authorize_delegation(
            "invented.operation",
            &[],
            Some(&scope),
            true
        ));
    }

    #[test]
    fn every_requirement_must_fit_typed_project_scope_and_capability_subset() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        let allowed = requirement("project.domain.edit", "project/p1/asset/a1");
        assert!(authorize_delegation(
            "command.prepare.set_entrypoint",
            &[
                requirement("project.resource.set_entrypoint", "project/p1"),
                requirement("asset.view", "project/p1/asset/old"),
                requirement("asset.view", "project/p1/asset/new")
            ],
            Some(&scope),
            true,
        ));
        assert!(!authorize_delegation(
            "command.prepare.set_entrypoint",
            &[
                requirement("project.resource.set_entrypoint", "project/p1"),
                requirement("asset.view", "project/p2/asset/old")
            ],
            Some(&scope),
            true,
        ));
        assert!(authorize_delegation(
            "command.apply",
            std::slice::from_ref(&allowed),
            Some(&scope),
            true
        ));
        for denied in [
            requirement("project.domain.edit", "project/p10/asset/a1"),
            requirement("project.domain.edit", "/"),
            requirement("project.resource.reconcile", "project/p1"),
            requirement("policy.write", "project/p1"),
        ] {
            assert!(!authorize_delegation(
                "command.apply",
                &[allowed.clone(), denied],
                Some(&scope),
                true
            ));
        }
        assert!(!authorize_delegation(
            "document.query",
            &[allowed],
            Some(&scope),
            true
        ));
    }
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn rect_observation(rect: math::Rect) -> serde_json::Value {
    serde_json::json!({"x":rect.min.x,"y":rect.min.y,"width":rect.width(),"height":rect.height()})
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
fn preview_error(error: eui::layout::LayoutError) -> crate::automation::BridgeError {
    // Layout diagnostics describe structure/targets and do not include runtime input values.
    crate::automation::BridgeError::new("preview_unavailable", error.to_string())
}
