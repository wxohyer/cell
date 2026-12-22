//! Canvas input and read-only markers share the personal configuration service.
use super::*;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget, MAX_PAGE_RECORDS};
use blueprint_editor_frontend::blueprint_debug::{
    BlueprintBreakpointMarker, BlueprintDebugAction, BlueprintDebugContext, BlueprintDebugRequest,
};

type AuthorKey = (
    crate::blueprint_actions::BlueprintEditContext,
    u64,
    Option<::blueprint::RunId>,
);
type CurrentNode = (
    ::blueprint::DefinitionSourceKey,
    blueprint_editor::GraphId,
    blueprint_editor::NodeId,
);

#[derive(Clone, PartialEq, Eq)]
struct ProjectionKey {
    context: BlueprintDebugContext,
    run: Option<::blueprint::RunId>,
    bound_generation: Option<u64>,
    binding_failed: bool,
    current: Option<CurrentNode>,
}

#[derive(Default)]
pub(super) struct BreakpointCanvasUi {
    author_key: Option<AuthorKey>,
    author_source: Option<::blueprint::DefinitionSourceKey>,
    records_key: Option<(db::ProjectId, u64, u64)>,
    records: Vec<BreakpointRecord>,
    main: Option<ProjectionKey>,
    modal: Option<ProjectionKey>,
    trial: Option<ProjectionKey>,
    pause: Option<cell_runtime::DebugTaskLease>,
    current: Option<CurrentNode>,
}

fn matches_context(target: BreakpointTarget, context: BlueprintDebugContext) -> bool {
    target.project == context.project
        && target.asset == context.asset
        && target.definition == context.definition
        && target.graph == context.graph
}

impl CellEditor {
    fn refresh_breakpoint_canvas_context(&mut self) -> Result<(), String> {
        let configuration = self.project_controller.breakpoint_configuration()?;
        let project = configuration.project();
        let config_generation = configuration.generation();
        let session_generation = self.project_controller.application_session_generation();
        let records_key = (project, session_generation, config_generation);
        if self.breakpoint_canvas.records_key != Some(records_key) {
            let mut records = Vec::new();
            let mut offset = 0;
            loop {
                let page = configuration
                    .page(project, config_generation, offset, MAX_PAGE_RECORDS)
                    .map_err(|error| error.to_string())?;
                records.extend(page.records);
                let Some(next) = page.next_offset else { break };
                offset = next;
            }
            self.breakpoint_canvas.records = records;
            self.breakpoint_canvas.records_key = Some(records_key);
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref().filter(|live| {
            live.authorized
                && self.application_run_ui.bound_session_generation == Some(session_generation)
                && live.run.frozen_input().project == project
        });
        let run = live.map(|live| live.run.observe().run);
        let context = self.project_controller.blueprint_edit_context();
        let author_key = context.map(|context| (context, session_generation, run));
        if self.breakpoint_canvas.author_key != author_key {
            self.breakpoint_canvas.author_key = author_key;
            self.breakpoint_canvas.author_source = context.and_then(|context| {
                let blueprint_editor::GraphTarget::Definition { definition, .. } = context.graph;
                live?
                    .run
                    .prepared_input()
                    .programs
                    .values()
                    .find_map(|program| {
                        let source = program.definition_source?;
                        if source.resource.project != context.project.into_raw()
                            || source.resource.resource != context.asset.into_raw()
                            || source.definition != definition
                        {
                            return None;
                        }
                        // Without an exact version comparison a current author view is
                        // only a desired marker, never proof that this run is bound.
                        match source.resource.version {
                            ::blueprint::ResourceVersion::Author {
                                project_revision,
                                document_revision,
                                ..
                            } if project_revision == context.project_revision.value()
                                && document_revision == context.document_revision =>
                            {
                                Some(source)
                            }
                            _ => None,
                        }
                    })
            });
        }
        let context = context
            .filter(|context| context.project == project)
            .map(|context| {
                let blueprint_editor::GraphTarget::Definition { definition, graph } = context.graph;
                BlueprintDebugContext {
                    project,
                    asset: context.asset,
                    definition,
                    graph,
                    session_generation,
                    config_generation,
                    source: self.breakpoint_canvas.author_source,
                }
            });
        if let Some(canvas) = &self.application_run_ui.graph_trial_canvas {
            let context = live.map(|_| BlueprintDebugContext {
                project,
                asset: db::AssetId::from_raw(canvas.source.resource.resource),
                definition: canvas.source.definition,
                graph: canvas.graph,
                session_generation,
                config_generation,
                source: Some(canvas.source),
            });
            canvas.views.set_debug_context(context);
        }
        drop(shared);
        self.blueprint_views.set_debug_context(context);
        if let Some(views) = &self.shared_event_navigation.views {
            let context = views
                .debug_context()
                .filter(|context| {
                    context.project == project && context.session_generation == session_generation
                })
                .map(|mut context| {
                    context.config_generation = config_generation;
                    context
                });
            views.set_debug_context(context);
        }
        Ok(())
    }

    pub(super) fn process_blueprint_breakpoint_shortcut(&mut self, input: &InputFrame) {
        self.poll_debugger_pause_navigation();
        if input.just_triggered("blueprint.debug.step_over") {
            use blueprint_editor_frontend::debugger::DebuggerIntent;
            let scene = self.declarative.runtime().scene();
            if !self.text_editor_focused()
                && !input.active("shortcut.command")
                && !input.active("shortcut.alt")
                && !input.active("shortcut.shift")
                && !scene.overlay_keyboard_owned()
                && scene.overlay_manager().focus_scopes().next().is_none()
                && self.titlebar_debugger_control_enabled(DebuggerIntent::Over)
                && let Err(error) = self.execute_titlebar_debugger_intent(DebuggerIntent::Over)
            {
                self.show_project_message("debug-step", &error, eui::MessageKind::Warning, false);
            }
            return;
        }
        if !input.just_triggered("blueprint.breakpoint.toggle")
            || self.text_editor_focused()
            || input.active("shortcut.command")
            || input.active("shortcut.alt")
        {
            return;
        }
        if self.refresh_breakpoint_canvas_context().is_err() {
            return;
        }
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        let scopes: Vec<_> = scene.overlay_manager().focus_scopes().collect();
        if let Some(views) = &self.shared_event_navigation.views
            && views.debug_canvas_widget().is_some()
            && views.debug_canvas_widget() == focused
            && scopes.last().copied() == self.shared_event_modal()
        {
            views.request_toggle_selected_breakpoint();
            return;
        }
        if let Some(canvas) = &self.application_run_ui.graph_trial_canvas
            && scopes.is_empty()
            && canvas.views.debug_canvas_widget() == focused
        {
            canvas.views.request_toggle_selected_breakpoint();
            return;
        }
        if self.debug_author_canvas_visible()
            && scopes.is_empty()
            && self.blueprint_views.debug_canvas_widget().is_some()
            && self.blueprint_views.debug_canvas_widget() == focused
        {
            self.blueprint_views.request_toggle_selected_breakpoint();
        }
    }

    pub(super) fn apply_blueprint_breakpoint_request(
        &mut self,
        request: BlueprintDebugRequest,
    ) -> Result<(), String> {
        self.refresh_breakpoint_canvas_context()?;
        let context = request.context;
        let configuration = self.project_controller.breakpoint_configuration()?;
        if self.project_controller.current_project_id() != Some(context.project)
            || self.project_controller.application_session_generation()
                != context.session_generation
            || configuration.generation() != context.config_generation
        {
            return Err("断点来源或配置已变化，请重新操作".into());
        }
        if self.blueprint_views.debug_context() == Some(context) {
            let snapshot = self
                .project_controller
                .blueprint_snapshot()
                .ok_or("断点作者视图已退休")?;
            if snapshot.document.node(request.node).is_none() {
                return Err("断点节点已不存在".into());
            }
        } else {
            let current = self
                .shared_event_navigation
                .views
                .iter()
                .chain(
                    self.application_run_ui
                        .graph_trial_canvas
                        .iter()
                        .map(|canvas| &canvas.views),
                )
                .any(|views| views.debug_context() == Some(context));
            if !current {
                return Err("断点画布来源已变化".into());
            }
            self.authorize_debug_access(super::debugger::DebugAccess::Inspect)?;
            let source = context.source.ok_or("历史断点缺少冻结代码身份")?;
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("运行已退休")?;
            if !live.run.prepared_input().programs.values().any(|program| {
                program.definition_source == Some(source)
                    && program.debug_sites().iter().any(|site| {
                        site.source.graph == context.graph && site.source.node == Some(request.node)
                    })
            }) {
                return Err("断点不属于当前冻结代码的可执行节点".into());
            }
        }
        let target = BreakpointTarget {
            project: context.project,
            asset: context.asset,
            definition: context.definition,
            graph: context.graph,
            node: request.node,
        };
        let existing = self
            .breakpoint_canvas
            .records
            .iter()
            .find(|r| r.target == target);
        match request.action {
            BlueprintDebugAction::Toggle if existing.is_none() => {
                self.project_controller.set_breakpoint(
                    context.config_generation,
                    BreakpointRecord {
                        target,
                        enabled: true,
                    },
                )?;
            }
            BlueprintDebugAction::SetEnabled(enabled) => {
                if existing.is_none() {
                    return Err("断点记录已不存在".into());
                }
                self.project_controller.set_breakpoint(
                    context.config_generation,
                    BreakpointRecord { target, enabled },
                )?;
            }
            BlueprintDebugAction::Toggle | BlueprintDebugAction::Remove => {
                self.project_controller
                    .remove_breakpoint(context.config_generation, target)?;
            }
        }
        Ok(())
    }

    pub(super) fn poll_blueprint_breakpoints(&mut self) -> bool {
        self.poll_debugger_pause_navigation();
        if self.refresh_breakpoint_canvas_context().is_err() {
            self.blueprint_views.set_debug_context(None);
            if let Some(views) = &self.shared_event_navigation.views {
                views.set_debug_context(None);
            }
            if let Some(canvas) = &self.application_run_ui.graph_trial_canvas {
                canvas.views.set_debug_context(None);
            }
            self.breakpoint_canvas = Default::default();
            return false;
        }
        let mut requests = Vec::new();
        while let Some(request) = self.blueprint_views.take_debug_request() {
            requests.push(request);
        }
        if let Some(views) = &self.shared_event_navigation.views {
            while let Some(request) = views.take_debug_request() {
                requests.push(request);
            }
        }
        if let Some(canvas) = &self.application_run_ui.graph_trial_canvas {
            while let Some(request) = canvas.views.take_debug_request() {
                requests.push(request);
            }
        }
        let mut changed = !requests.is_empty();
        for request in requests {
            if let Err(error) = self.apply_blueprint_breakpoint_request(request) {
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left = error;
                });
            }
        }
        // Applying configuration does not tick a VM. Runtime policies and receipts
        // remain owned by the P2 binding service on its next ordinary poll.
        if changed {
            let _ = self.refresh_breakpoint_canvas_context();
        }
        let authorized = self
            .authorize_debug_access(super::debugger::DebugAccess::Inspect)
            .is_ok();
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref().filter(|_| authorized);
        let run = live.map(|live| live.run.observe().run);
        let pause = live
            .and_then(|live| live.run.session().debug_selection())
            .filter(|lease| lease.core_pause_generation.is_some());
        if pause != self.breakpoint_canvas.pause {
            self.breakpoint_canvas.current = pause.as_ref().and_then(|lease| {
                let session = live?.run.session();
                let source = session.debug_code_source(lease.task.instance).ok()??;
                let snapshot = session
                    .debug_frames(
                        lease,
                        ::blueprint::DebugSnapshotLimits {
                            frames: 1,
                            values: 1,
                            bytes: 1024,
                        },
                    )
                    .ok()?;
                Some((
                    source,
                    snapshot.pause.cursor.source.graph,
                    snapshot.pause.cursor.source.node?,
                ))
            });
            self.breakpoint_canvas.pause = pause;
        }
        let binding = self.breakpoint_binding.bindings.as_ref();
        for (views, cached) in [
            (
                Some(&self.blueprint_views),
                &mut self.breakpoint_canvas.main,
            ),
            (
                self.shared_event_navigation.views.as_ref(),
                &mut self.breakpoint_canvas.modal,
            ),
            (
                self.application_run_ui
                    .graph_trial_canvas
                    .as_ref()
                    .map(|canvas| &canvas.views),
                &mut self.breakpoint_canvas.trial,
            ),
        ] {
            let Some(views) = views else {
                *cached = None;
                continue;
            };
            let Some(context) = views.debug_context() else {
                *cached = None;
                continue;
            };
            let key = ProjectionKey {
                context,
                run,
                bound_generation: binding.map(|binding| binding.generation),
                binding_failed: self.breakpoint_binding.error.is_some(),
                current: self.breakpoint_canvas.current,
            };
            if cached.as_ref() == Some(&key) {
                continue;
            }
            let mut markers: Vec<_> = self
                .breakpoint_canvas
                .records
                .iter()
                .filter(|record| matches_context(record.target, context))
                .map(|record| BlueprintBreakpointMarker {
                    node: record.target.node,
                    configured: true,
                    enabled: record.enabled,
                    bound: run.is_some()
                        && !key.binding_failed
                        && binding.is_some_and(|binding| {
                            binding.generation == context.config_generation
                                && binding.records.iter().any(|bound| {
                                    bound.target == record.target
                                        && bound.enabled
                                        && context.source.is_some_and(|source| {
                                            bound.bound_sources.contains(&source)
                                        })
                                })
                        }),
                    current: false,
                })
                .collect();
            if let Some((source, graph, node)) = key.current
                && context.source == Some(source)
                && context.graph == graph
            {
                if let Some(marker) = markers.iter_mut().find(|marker| marker.node == node) {
                    marker.current = true;
                } else {
                    markers.push(BlueprintBreakpointMarker {
                        node,
                        configured: false,
                        enabled: false,
                        bound: false,
                        current: true,
                    });
                }
            }
            views.set_debug_markers(markers);
            views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            *cached = Some(key);
            changed = true;
        }
        changed
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_breakpoints_tests.rs"]
mod tests;
