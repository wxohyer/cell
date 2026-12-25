//! Running-window automation: observations and view intents share the existing Host.
use super::*;

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn is_automation_observation(intent: &crate::automation::ViewIntent) -> bool {
    match intent {
        crate::automation::ViewIntent::PreviewObserve { .. }
        | crate::automation::ViewIntent::ModelPreviewObserve { .. }
        | crate::automation::ViewIntent::Breakpoints {
            control: crate::automation::BreakpointIntent::List { .. },
        }
        | crate::automation::ViewIntent::RuntimePoll { .. }
        | crate::automation::ViewIntent::ProjectPoll { .. }
        | crate::automation::ViewIntent::EditorScreenshotPoll { .. } => true,
        crate::automation::ViewIntent::Runtime { control, .. } => matches!(
            control.as_ref(),
            crate::automation::RuntimeIntent::Observe { .. }
                | crate::automation::RuntimeIntent::UiObserve { .. }
                | crate::automation::RuntimeIntent::Interfaces { .. }
                | crate::automation::RuntimeIntent::Debug {
                    control: crate::automation::DebugIntent::Targets { .. }
                        | crate::automation::DebugIntent::Frames { .. }
                        | crate::automation::DebugIntent::Variables { .. }
                        | crate::automation::DebugIntent::AuthorizeReadback { .. }
                }
        ),
        // Even read-only Inspector capture is staged for one normal frame.
        // Polling and cached readback below must remain frame-independent.
        crate::automation::ViewIntent::EditorUiPoll { .. }
        | crate::automation::ViewIntent::EditorUiReadback { .. } => true,
        _ => false,
    }
}

impl CellEditor {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(super) fn automation_write_enabled(&self) -> bool {
        self.mcp_allow_write
            || std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value == "1")
    }

    pub(super) fn apply_global_mcp_preferences(
        &mut self,
        preferences: &crate::global_preferences::GlobalPreferences,
    ) {
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            self.mcp_enabled = preferences.mcp_enabled;
            self.mcp_allow_write = preferences.mcp_allow_write;
            if self.mcp_enabled {
                if self.automation.is_none()
                    && let Some(wake) = self.automation_wake.clone()
                {
                    match crate::automation::Automation::start(wake) {
                        Ok(server) => self.automation = Some(server),
                        Err(error) => log::error!("自动化端点启动失败：{}", error.message),
                    }
                }
            } else if let Some(mut server) = self.automation.take() {
                server.set_accepting_requests(false);
                drop(server);
            }
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
        let _ = preferences;
    }

    pub(super) fn boot_automation(&mut self, wake: eui_winit::HostWaker) {
        self.project_controller
            .set_host_completion_waker(wake.clone());
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            self.automation_wake = Some(wake.clone());
            if self.mcp_enabled && self.automation.is_none() {
                match crate::automation::Automation::start(wake) {
                    Ok(server) => self.automation = Some(server),
                    Err(error) => log::error!("自动化端点启动失败：{}", error.message),
                }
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
            self.editor_ui_retire_observation_if_needed();
            use crate::automation::HostContext;
            let Some(mut server) = self.automation.take() else {
                return changed;
            };
            let was_mutating = server.is_mutating();
            let session = self.project_controller.automation_session();
            let generation = self.project_controller.automation_generation();
            let busy = self.project_controller.local_pending_operation();
            let pending_author = self
                .project_controller
                .has_pending_author_operation_without_external();
            let author_gate = self.current_live_gate_without_settings_with_pending(pending_author);
            let author_gate = match author_gate {
                crate::application_run_control::AuthorStartGate::Pending => {
                    crate::automation::AdmissionGate::Pending
                }
                _ if self.project_settings.blocks_author_action() => {
                    crate::automation::AdmissionGate::DraftActive
                }
                crate::application_run_control::AuthorStartGate::DraftActive => {
                    crate::automation::AdmissionGate::DraftActive
                }
                crate::application_run_control::AuthorStartGate::Ready => {
                    crate::automation::AdmissionGate::Ready
                }
            };
            let admission = crate::automation::HostAdmission {
                // Author queries observe confirmed Session state, including while a GUI Draft exists.
                author_query: crate::automation::AdmissionGate::Ready,
                author_write: author_gate,
                save_history: author_gate,
                author_freeze: author_gate,
                // Saved-publication operations do not consume unconfirmed author Drafts.
                saved_publication: crate::automation::AdmissionGate::Ready,
            };
            let write_access = self.project_controller.has_project_write_access();
            // The endpoint defaults to same-user read access. Write activation is explicit.
            let writes = self.automation_write_enabled();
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
                    admission,
                    authorize: &authorize,
                },
                &mut |intent| {
                    let observe_only = is_automation_observation(&intent);
                    let result = self.automation_view_intent(intent);
                    view_changed |= result.is_ok() && !observe_only;
                    result
                },
            );
            self.project_controller
                .set_external_command_pending(server.is_mutating());
            changed |= view_changed || was_mutating != server.is_mutating();
            for result in server.take_completed_results() {
                let outcome = match result.result {
                    crate::automation::CompletedProjectOutcome::Command(command)
                    | crate::automation::CompletedProjectOutcome::DocumentEdit {
                        command, ..
                    } => self
                        .project_controller
                        .consume_automation_result_from_source(
                            result.project,
                            result.session_generation,
                            result.source,
                            command,
                        ),
                };
                self.apply_project_outcome(outcome);
                changed = true;
            }
            for (source, result) in server.take_acknowledged_document_results() {
                self.project_controller
                    .confirm_consumed_document_result(source, result);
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
                    "surface":match kind { EditorKind::Ui => self.ui_author_surface().map(|surface|format!("{surface:?}")), EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect => self.editor_documents.spatial_author_surface().map(|surface|format!("{surface:?}")), _ => None },
                    "zoom_factor":if self.author_surface_is_blueprint() { Some(self.blueprint_views.zoom_factor()) } else if kind == EditorKind::Ui { self.editor_documents.active_ui_views().map(|views|views.zoom_factor()) } else { None },
                    "selected_widgets":if kind == EditorKind::Ui { self.editor_documents.active_ui_views().map(|views| views.selected_nodes()) } else { None },
                    "show_layout_bounds":if kind == EditorKind::Ui { self.editor_documents.active_ui_views().map(|views| views.toolbar_state().show_layout_bounds) } else { None },
                    "canvas_size":if kind == EditorKind::Ui { self.editor_documents.active_ui_views().map(|views| match views.canvas_size_mode() { ui_editor_frontend::author_view::UiCanvasSizeMode::Fullscreen => serde_json::json!("fullscreen"), ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed { width, height } => serde_json::json!({"width": width, "height": height}) }) } else { None },
                })
            });
        serde_json::json!({
            "project":self.project_controller.current_project_id(),
            "project_revision":self.project_controller.current_project_revision(),
            "session_generation":self.project_controller.automation_generation(),
            "active_view":active,"pending":self.project_controller.has_pending_operation(),
            "write_enabled":self.project_controller.has_project_write_access() && self.automation_write_enabled(),
            "personal_breakpoint_write_enabled":self.project_controller.current_project_id().is_some() && self.automation_write_enabled(),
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
            let actions = if outer_blocked {
                Vec::new()
            } else {
                semantics
                    .actions
                    .iter()
                    .map(|action| {
                        cell_editor_host::automation::read_contract::canonical_action_name(
                            &format!("{action:?}"),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let safe_value = if semantics.sensitive {
                None
            } else {
                semantics.value.as_ref()
            };
            serde_json::json!({
                "id": node.source.to_string(),
                "node_id": node.source,
                "author_name": node.author_name,
                "name": node.author_name,
                "kind": "ui.widget",
                "tag": node.tag,
                "widget_kind": node.tag,
                "parent_id": node.parent.map(|p| p.to_string()),
                "children_count": node.children_count,
                "source":node.source,"parent":node.parent,"target":node.target,
                "bounds":rect_observation(bounds),"clip":rect_observation(clipped),
                "preview_bounds":rect_observation(node.bounds),"preview_clip":rect_observation(node.clip),
                "visible":visible,"enabled":node.enabled,"focused":node.focused,
                "role":format!("{:?}",semantics.role),"label":semantics.label,
                "description":semantics.description,"sensitive":semantics.sensitive,
                "value":safe_value,
                "text_selection":if semantics.sensitive {None} else {semantics.text_selection},
                "read_only":semantics.read_only,
                "state": {
                    "visible": visible,
                    "enabled": node.enabled,
                    "focused": node.focused,
                    "read_only": semantics.read_only,
                    "label": semantics.label,
                    "value": safe_value,
                },
                "actions": actions,
                "affordance_kinds": actions,
            })
        }).collect::<Vec<_>>();
        let node_count = nodes.len();
        Ok(serde_json::json!({
            "schema_version": cell_editor_host::automation::read_contract::READ_ENVELOPE_SCHEMA_VERSION,
            "observation_kind":"runtime_preview","project":self.project_controller.current_project_id(),
            "asset":asset,"session_generation":self.project_controller.automation_generation(),
            "generation":lease,"revision":observation.document_revision,"document_revision":observation.document_revision,
            "mode":format!("{:?}",views.mode()),
            "viewport":{"width":observation.viewport.x,"height":observation.viewport.y},
            "transform":{"origin":[canvas.min.x+pan.x,canvas.min.y+pan.y],"scale":zoom,
                "canvas_clip":rect_observation(canvas),"coordinate_space":"window_logical_pixels"},
            "interaction_blocked":observation.interaction_blocked || outer_blocked,"host_window_focused":self.declarative.runtime().scene().is_window_focused(),"nodes":nodes,
            "meta": {
                "projection_level": "runtime_preview",
                "total_nodes": node_count,
                "returned_nodes": node_count,
            },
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
    pub(super) fn automation_view_intent(
        &mut self,
        intent: crate::automation::ViewIntent,
    ) -> crate::automation::Reply {
        use crate::automation::{BridgeError, EditorMode, ViewIntent};
        match &intent {
            ViewIntent::SessionClose => {
                return Err(BridgeError::unsupported("当前 GUI Host 不支持关闭独立会话"));
            }
            ViewIntent::EditorUi {
                operation,
                source,
                intent,
            } => {
                return self.editor_ui_intent(operation.clone(), source.clone(), intent.clone());
            }
            ViewIntent::EditorUiPoll {
                operation,
                sequence,
            } => {
                return self.editor_ui_poll(operation, *sequence);
            }
            ViewIntent::EditorUiRetire {
                operation,
                sequence,
            } => {
                return self.editor_ui_retire(operation, *sequence);
            }
            ViewIntent::EditorUiReadback {
                expected_generation,
            } => {
                return self.editor_ui_readback(expected_generation);
            }
            ViewIntent::VerifiedFunctionPackageExecution { proof } => {
                let status = self
                    .apply_verified_function_package_execution(proof.clone())
                    .map_err(|message| BridgeError::new("invalid_request", message))?;
                return Ok(
                    serde_json::json!({"status":"completed","message":status,"project":proof.intent().project,"source":proof.intent().source,"package_digest":proof.intent().package_digest,"action":proof.intent().action}),
                );
            }
            ViewIntent::Breakpoints { control } => {
                return self.automation_breakpoint_intent(control.clone());
            }
            ViewIntent::Runtime { operation, control } => {
                return self.automation_runtime_intent(operation.clone(), control.as_ref().clone());
            }
            ViewIntent::RuntimePoll { sequence } => return self.automation_runtime_poll(*sequence),
            ViewIntent::Project { operation, control } => {
                return self.automation_project_intent(operation.clone(), control.clone());
            }
            ViewIntent::ProjectPoll { sequence } => return self.automation_project_poll(*sequence),
            ViewIntent::EditorScreenshot { request, .. } => {
                return self.automation_screenshot.start(request.clone());
            }
            ViewIntent::EditorScreenshotPoll { sequence } => {
                return self.automation_screenshot.poll(*sequence);
            }
            _ => {}
        }
        let unsupported = || BridgeError::unsupported("当前编辑器不支持该视图意图");
        let surface_navigation = matches!(
            intent,
            ViewIntent::SetMode {
                mode: EditorMode::Design | EditorMode::Logic,
                ..
            }
        );
        let overlays = self.declarative.runtime().scene().overlay_manager();
        let overlay_blocked = if surface_navigation {
            // Match the existing face navigation helpers: the active UI test
            // window keeps running while its author moves between Layout/Logic.
            overlays.focus_scopes().any(|owner| {
                self.project_controller
                    .active_document()
                    .map(|(_, kind)| kind)
                    != Some(EditorKind::Ui)
                    || owner != self.ids.ui_test_layer
            })
        } else {
            !overlays.entries().is_empty()
        };
        if !matches!(
            intent,
            ViewIntent::PreviewObserve { .. } | ViewIntent::ModelPreviewObserve { .. }
        ) && overlay_blocked
        {
            return Err(BridgeError::new(
                "view_blocked",
                "工作台浮层正在接收输入，请关闭后再操作预览",
            ));
        }
        match intent {
            ViewIntent::VerifiedFunctionPackageExecution { .. }
            | ViewIntent::SessionClose
            | ViewIntent::EditorUi { .. }
            | ViewIntent::EditorUiPoll { .. }
            | ViewIntent::EditorUiRetire { .. }
            | ViewIntent::EditorUiReadback { .. }
            | ViewIntent::Breakpoints { .. }
            | ViewIntent::Project { .. }
            | ViewIntent::ProjectPoll { .. }
            | ViewIntent::EditorScreenshot { .. }
            | ViewIntent::EditorScreenshotPoll { .. }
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
                let Some((current, kind)) = self.project_controller.active_document() else {
                    return Err(unsupported());
                };
                if current != asset {
                    return Err(unsupported());
                }
                use crate::spatial_author_document::SceneAuthorSurface;
                use ui_editor_frontend::author_view::{UiAuthorMode, UiAuthorSurface};
                let result = match (kind, mode) {
                    (EditorKind::Ui, EditorMode::Logic) => {
                        self.set_ui_author_surface(UiAuthorSurface::Logic)
                    }
                    (EditorKind::Ui, EditorMode::Design) => {
                        let switched = if self.ui_author_surface() == Some(UiAuthorSurface::Logic) {
                            self.set_ui_author_surface(UiAuthorSurface::Layout)
                        } else {
                            Ok(())
                        };
                        switched.and_then(|()| {
                            let views = self
                                .editor_documents
                                .active_ui_views()
                                .ok_or_else(|| "当前编辑器不支持该视图意图".to_owned())?;
                            views.activate_titlebar_mode(UiAuthorMode::Design);
                            views.invalidate_changed_views(
                                self.declarative.runtime_mut().scene_mut(),
                            );
                            Ok(())
                        })
                    }
                    (EditorKind::Ui, EditorMode::Preview) => self.preview_current_resource(),
                    (
                        EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect,
                        EditorMode::Logic,
                    ) => self.set_spatial_author_surface(SceneAuthorSurface::Logic),
                    (
                        EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect,
                        EditorMode::Design,
                    ) => self.set_spatial_author_surface(SceneAuthorSurface::Layout),
                    _ => return Err(unsupported()),
                };
                result.map_err(|message| BridgeError::new("view_blocked", message))?;
                self.sync_editor_titlebar();
            }
            ViewIntent::Fit { asset } => match self.project_controller.active_document() {
                Some((current, _)) if current == asset && self.author_surface_is_blueprint() => {
                    self.blueprint_views
                        .fit_canvas(self.declarative.runtime_mut().scene_mut());
                }
                Some((current, EditorKind::Ui)) if current == asset => {
                    let views = self
                        .editor_documents
                        .active_ui_views()
                        .ok_or_else(unsupported)?;
                    views.fit_canvas();
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                _ => return Err(unsupported()),
            },
            ViewIntent::SetZoom { asset, factor } => {
                if !factor.is_finite() || !(0.1..=8.).contains(&factor) {
                    return Err(BridgeError::new("invalid_parameter", "缩放范围为10%–800%"));
                }
                match self.project_controller.active_document() {
                    Some((current, _))
                        if current == asset && self.author_surface_is_blueprint() =>
                    {
                        self.blueprint_views.set_zoom_factor(factor);
                        self.blueprint_views
                            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                    Some((current, EditorKind::Ui)) if current == asset => {
                        let views = self
                            .editor_documents
                            .active_ui_views()
                            .ok_or_else(unsupported)?;
                        views.set_zoom_factor(factor);
                        views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                    _ => return Err(unsupported()),
                }
            }
            ViewIntent::SelectWidgets { asset, nodes } => {
                if self.project_controller.active_document() != Some((asset, EditorKind::Ui)) {
                    return Err(unsupported());
                }
                if nodes.len() > 256 {
                    return Err(BridgeError::new(
                        "invalid_parameter",
                        "最多同时选择 256 个控件",
                    ));
                }
                let outcome = if nodes.is_empty() {
                    self.project_controller.ui_clear_selection()
                } else {
                    let primary = nodes.first().copied();
                    self.project_controller.ui_select_nodes(primary, nodes)
                };
                if outcome.error_code.is_some() {
                    return Err(BridgeError::new("view_failed", outcome.status));
                }
                self.inspector_owner = InspectorOwner::Editor;
                self.apply_project_outcome(outcome);
                self.refresh_author_ui();
            }
            ViewIntent::SetLayoutBounds { asset, enabled } => {
                if self.project_controller.active_document() != Some((asset, EditorKind::Ui)) {
                    return Err(unsupported());
                }
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or_else(unsupported)?;
                views.set_show_layout_bounds(enabled);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            }
            ViewIntent::SetCanvasSize {
                asset,
                width,
                height,
            } => {
                if self.project_controller.active_document() != Some((asset, EditorKind::Ui)) {
                    return Err(unsupported());
                }
                let mode = match (width, height) {
                    (None, None) => ui_editor_frontend::author_view::UiCanvasSizeMode::Fullscreen,
                    (Some(w), Some(h))
                        if (64..=16384).contains(&w) && (64..=16384).contains(&h) =>
                    {
                        ui_editor_frontend::author_view::UiCanvasSizeMode::Fixed {
                            width: w,
                            height: h,
                        }
                    }
                    _ => {
                        return Err(BridgeError::new(
                            "invalid_parameter",
                            "画布尺寸需同时为 null（全屏）或 64..=16384 之间的整数",
                        ));
                    }
                };
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or_else(unsupported)?;
                views.set_canvas_size_mode(mode);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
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
                if needs_owner_focus
                    && let Some(canvas) = views.canvas_widget_id(self.declarative.runtime().scene())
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
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                return self.preview_observation(None);
            }
            ViewIntent::PreviewObserve {
                expected_generation,
            } => {
                return self.preview_observation(expected_generation.as_deref());
            }
            ViewIntent::ModelPreviewObserve { asset } => {
                return self.model_preview_observe(asset);
            }
            ViewIntent::ModelPreviewControl { asset, action } => {
                return self.model_preview_control(asset, action);
            }
        }
        self.sync_editor_titlebar();
        Ok(self.automation_observation())
    }
}

#[cfg(all(test, unix, not(target_arch = "wasm32")))]
use crate::automation::authorization::authorize_delegation;
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(super) use crate::automation::authorization::authorize_host_operation;

#[cfg(all(test, unix, not(target_arch = "wasm32")))]
mod delegation_tests {
    use super::{authorize_delegation, authorize_host_operation, is_automation_observation};
    use cell_permission::ScopePath;
    use cell_project::AuthorizationRequirement;

    fn requirement(capability: &str, scope: &str) -> AuthorizationRequirement {
        AuthorizationRequirement {
            capability: capability.parse().unwrap(),
            scope: scope.parse().unwrap(),
        }
    }

    #[test]
    fn object_function_revocation_is_delegated_only_to_current_write_enabled_project() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        let view = [requirement("asset.view", "project/p1/asset/scene")];
        for operation in [
            "run.ui_value.revoke",
            "run.scene_animator.revoke",
            "run.public_number.revoke",
        ] {
            assert!(
                crate::automation::runtime_schema::inputs()
                    .iter()
                    .any(|(name, _, _, readonly)| *name == operation && !readonly),
                "revocation must remain an explicit runtime write operation"
            );
            for (writes_granted, project_writable) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                let expected = writes_granted && project_writable;
                // The attach capability projection asks with empty requirements;
                // original runtime preflight repeats the current Host policy.
                for requirements in [&[][..], view.as_slice()] {
                    assert_eq!(
                        authorize_host_operation(
                            operation,
                            requirements,
                            Some(&scope),
                            writes_granted,
                            project_writable
                        ),
                        expected,
                        "{operation}: writes={writes_granted}, writer={project_writable}"
                    );
                }
                assert!(!authorize_host_operation(
                    operation,
                    &[],
                    None,
                    writes_granted,
                    project_writable
                ));
                assert!(!authorize_host_operation(
                    operation,
                    &[requirement("asset.view", "project/p2/asset/other")],
                    Some(&scope),
                    writes_granted,
                    project_writable
                ));
                assert!(!authorize_host_operation(
                    operation,
                    &[requirement("policy.write", "project/p1")],
                    Some(&scope),
                    writes_granted,
                    project_writable
                ));
            }
        }
        for unknown in [
            "run.scene_animator.grant",
            "run.scene_animator.seek",
            "run.ui_value.grant",
            "run.object.revoke",
        ] {
            assert!(!authorize_host_operation(
                unknown,
                &[],
                Some(&scope),
                true,
                true
            ));
        }
    }

    #[test]
    fn inspector_delegation_keeps_readonly_selection_and_separate_write_admission() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        let view = [requirement("asset.view", "project/p1/asset/a1")];
        for operation in ["editor.ui.observe", "editor.ui.select_node"] {
            assert!(authorize_host_operation(
                operation,
                &view,
                Some(&scope),
                false,
                false
            ));
            assert!(!authorize_host_operation(
                operation, &view, None, true, true
            ));
            assert!(!authorize_host_operation(
                operation,
                &[requirement("asset.view", "project/p2/asset/a1")],
                Some(&scope),
                true,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &[requirement("project.domain.edit", "project/p1/asset/a1")],
                Some(&scope),
                true,
                true
            ));
        }
        for (grant, writer, accepted) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, true),
        ] {
            assert_eq!(
                authorize_host_operation("editor.ui.perform", &view, Some(&scope), grant, writer),
                accepted
            );
        }
    }

    #[test]
    fn function_operations_require_explicit_writes_and_complete_project_scope() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        for operation in [
            "resource.function_package.prepare",
            "resource.function_package.cancel",
            "function_package.execution.grant",
            "function_package.execution.revoke",
        ] {
            assert!(!authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                false,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                true,
                false
            ));
            assert!(!authorize_host_operation(operation, &[], None, true, true));
            assert!(authorize_host_operation(
                operation,
                &[],
                Some(&scope),
                true,
                true
            ));
        }
        assert!(authorize_host_operation(
            "function_package.catalog",
            &[],
            Some(&scope),
            false,
            false
        ));
        let required = [
            requirement("project.resource.import", "project/p1"),
            requirement("project.resource.create", "project/p1"),
        ];
        assert!(authorize_host_operation(
            "resource.function_package.prepare",
            &required,
            Some(&scope),
            true,
            true
        ));
        assert!(!authorize_host_operation(
            "resource.function_package.prepare",
            &[requirement("project.resource.import", "project/p2")],
            Some(&scope),
            true,
            true
        ));
        assert!(!authorize_host_operation(
            "resource.function_package.prepare",
            &[requirement("policy.write", "project/p1")],
            Some(&scope),
            true,
            true
        ));
    }

    #[test]
    fn personal_breakpoint_permissions_are_independent_of_author_and_live_run_writes() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        for (operation, _, _, readonly) in crate::automation::breakpoint_protocol::inputs() {
            for project_writable in [false, true] {
                for writes_granted in [false, true] {
                    assert_eq!(
                        authorize_host_operation(
                            operation,
                            &[],
                            Some(&scope),
                            writes_granted,
                            project_writable
                        ),
                        readonly || writes_granted,
                        "{operation}: writes={writes_granted}, author={project_writable}"
                    );
                    assert!(!authorize_host_operation(
                        operation,
                        &[],
                        None,
                        writes_granted,
                        project_writable
                    ));
                    assert!(!authorize_host_operation(
                        operation,
                        &[requirement("project.domain.edit", "project/p1")],
                        Some(&scope),
                        writes_granted,
                        project_writable,
                    ));
                    assert!(!authorize_host_operation(
                        operation,
                        &[requirement("asset.view", "project/p2")],
                        Some(&scope),
                        writes_granted,
                        project_writable,
                    ));
                }
            }
        }
        assert!(!authorize_host_operation(
            "project.debug.breakpoints.unknown",
            &[],
            Some(&scope),
            true,
            true
        ));
        // Personal preference access must not broaden existing live or author operation grants.
        for operation in ["run.debug.breakpoints", "command.apply"] {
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
    fn private_debug_observations_do_not_invalidate_render_but_controls_do() {
        use crate::automation::{
            DebugIntent, DebugLease, DebugTaskRef, RuntimeInstanceRef, RuntimeIntent,
            RuntimeOwnerRef, ViewIntent,
        };
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let owner = RuntimeOwnerRef {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let instance = RuntimeInstanceRef {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        let lease = DebugLease {
            task: DebugTaskRef {
                instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            },
            invocation: SystemIdGenerator.generate(),
            pause_generation: 1,
            query_epoch: 0,
            host_generation: 1,
            core_pause_generation: Some(1),
        };
        let wrap = |control| ViewIntent::Runtime {
            operation: "test".into(),
            control: Box::new(RuntimeIntent::Debug { control }),
        };
        for intent in [
            DebugIntent::Targets {
                run: owner.run,
                limit: 1,
            },
            DebugIntent::Frames {
                lease: lease.clone(),
                frames: 1,
                values: 1,
                bytes: 100,
            },
            DebugIntent::Variables {
                lease: lease.clone(),
                offset: 0,
                limit: 1,
                bytes: 100,
            },
            DebugIntent::AuthorizeReadback {
                run: owner.run,
                host_generation: Some(1),
            },
        ] {
            assert!(is_automation_observation(&wrap(intent)));
        }
        for intent in [
            DebugIntent::Pause { task: lease.task },
            DebugIntent::Continue {
                lease: lease.clone(),
            },
            DebugIntent::StepInto {
                lease: lease.clone(),
            },
            DebugIntent::StepOver {
                lease: lease.clone(),
            },
            DebugIntent::StepOut {
                lease: lease.clone(),
            },
            DebugIntent::Cancel { lease },
            DebugIntent::Breakpoints {
                instance,
                sources: vec![],
                stop_on_entry: false,
            },
        ] {
            assert!(!is_automation_observation(&wrap(intent)));
        }
    }

    #[test]
    fn provider_lifecycle_grant_survives_readonly_project_without_expanding_author_access() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        for operation in [
            "project.create",
            "project.create_with_profile",
            "project.open",
        ] {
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
    fn import_capability_is_only_delegated_to_formal_import_prepare_and_apply() {
        let scope: ScopePath = "project/p1".parse().unwrap();
        let chain = [
            requirement("project.resource.import", "project/p1"),
            requirement("project.resource.create", "project/p1/folder/models"),
            requirement("asset.view", "project/p1/asset/material"),
            requirement("project.domain.edit", "project/p1/asset/prefab"),
            requirement("project.domain.commit", "project/p1/asset/prefab"),
        ];
        for operation in ["resource.import3d.prepare", "command.apply"] {
            assert!(authorize_host_operation(
                operation,
                &chain,
                Some(&scope),
                true,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &chain,
                Some(&scope),
                false,
                true
            ));
            assert!(!authorize_host_operation(
                operation,
                &chain,
                Some(&scope),
                true,
                false
            ));
            let mut outside = chain.to_vec();
            outside.push(requirement("asset.view", "project/p2/asset/other"));
            assert!(!authorize_host_operation(
                operation,
                &outside,
                Some(&scope),
                true,
                true
            ));
        }
        for operation in [
            "command.prepare.semantic",
            "command.prepare.create",
            "command.prepare.extract",
            "resource.import3d.cancel",
            "run.start",
            "run.debug.frames",
            "document.query",
            "project.save_all",
            "history.undo",
        ] {
            assert!(
                !authorize_host_operation(operation, &chain, Some(&scope), true, true),
                "import privilege leaked to {operation}"
            );
        }
    }

    #[test]
    fn actual_gltf_prepared_impact_is_authorized_for_import_and_same_opaque_apply() {
        let temp = tempfile::tempdir().unwrap();
        let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
            temp.path().join("state"),
        );
        let session = pollster::block_on(
            crate::project_controller::document_project::create_v3_session(
                &provider,
                cell_project::ProjectCreateRequest {
                    name: "Import delegation".into(),
                    locator: Some(cell_project::ProjectLocator::DesktopPath(
                        temp.path().join("Import.cell"),
                    )),
                },
            ),
        )
        .unwrap();
        for adapter in [
            std::sync::Arc::new(scene_editor::ThreeDResourceAdapter::new())
                as std::sync::Arc<dyn cell_project::ProjectDomainAdapter>,
            std::sync::Arc::new(scene_editor::ImportRecordAdapter::new()),
            std::sync::Arc::new(scene_editor::PrefabProjectAdapter::new()),
        ] {
            session.register_domain_adapter(adapter).unwrap();
        }
        let bin = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .chain([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>();
        let mut json=serde_json::to_vec(&serde_json::json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"name":"Triangle"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"buffers":[{"byteLength":bin.len()}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}]})).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ')
        }
        let mut bin = bin;
        while bin.len() % 4 != 0 {
            bin.push(0)
        }
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes.extend((bin.len() as u32).to_le_bytes());
        bytes.extend(b"BIN\0");
        bytes.extend(bin);
        let path = temp.path().join("triangle.glb");
        std::fs::write(&path, bytes).unwrap();
        let source = crate::gltf_source::GltfSource::read_native(&path).unwrap();
        let project = session.manifest().project_id;
        let before =
            pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(project)))
                .unwrap();
        let mut dependencies = source.dependencies;
        let prepared = pollster::block_on(scene_editor::prepare_gltf_source_auto_into(
            session.as_ref(),
            project,
            before.project_revision,
            &source.bytes,
            &source.name,
            &mut dependencies,
            &mut cell_id::SystemIdGenerator,
            cell_storage::OperationContext::default(),
            cell_project::ProjectEntryRef::Project { id: project },
            scene_editor::GltfImportProfile::Standard,
        ))
        .unwrap();
        let (plan, _cleanup, prefab) = prepared.into_parts();
        let requirements = plan.authorization_requirements().unwrap();
        assert!(
            requirements
                .iter()
                .any(|r| r.capability.as_str() == "project.resource.import")
        );
        let scope: ScopePath = format!("project/{project}").parse().unwrap();
        for operation in ["resource.import3d.prepare", "command.apply"] {
            assert!(
                authorize_host_operation(operation, requirements, Some(&scope), true, true),
                "{operation} denied formal requirements {requirements:?}"
            );
        }
        assert!(!authorize_host_operation(
            "command.prepare.semantic",
            requirements,
            Some(&scope),
            true,
            true
        ));
        assert_eq!(
            pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(project)))
                .unwrap()
                .project_revision,
            before.project_revision
        );
        let result = pollster::block_on(session.apply_prepared(plan)).unwrap();
        assert_eq!(result.status, cell_project::ProjectCommandStatus::Applied);
        let after =
            pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(project)))
                .unwrap();
        assert!(after.assets.iter().any(|asset| asset.asset == prefab));
        assert!(
            after
                .assets
                .iter()
                .any(|asset| asset.kind == db::AssetKind::Model)
        );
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
