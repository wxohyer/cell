//! Private application debugger state. Runtime leases remain the only control authority.
use super::debug_inspection::short_id;
use super::*;
use crate::debug_breakpoints::{
    BreakpointConfiguration, BreakpointPage, BreakpointRecord, BreakpointTarget, MAX_PAGE_RECORDS,
};

/// A retained list is a bounded projection, never the configuration authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BreakpointListLease {
    project: db::ProjectId,
    session: u64,
    generation: u64,
}

impl BreakpointListLease {
    fn validate(
        self,
        project: Option<db::ProjectId>,
        session: u64,
        configuration: &BreakpointConfiguration,
    ) -> Result<(), String> {
        if project != Some(self.project)
            || configuration.project() != self.project
            || self.session != session
            || self.generation != configuration.generation()
        {
            return Err("个人断点来源或配置已变化，请重新选择。".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugAccess {
    Inspect,
    Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DebugHostProof {
    pub run: ::blueprint::RunId,
    pub session_generation: u64,
    pub host_generation: u64,
}

#[derive(Default)]
pub(super) struct DebuggerUi {
    pub(super) inspection: super::debug_inspection::InspectionUi,
    pub(super) proof: Option<DebugHostProof>,
    pub(super) lease: Option<cell_runtime::DebugTaskLease>,
    view: Option<DebuggerView>,
    projection_stale: bool,
    start_graph: Option<crate::blueprint_actions::BlueprintEditContext>,
    start_session: u64,
    targets: Vec<cell_runtime::DebugTarget>,
    selected: Option<usize>,
    pub(super) status: String,
    advancing: bool,
    pending_install: Option<cell_runtime::DebugInstallPermit>,
    breakpoint_lease: Option<BreakpointListLease>,
    breakpoint_page: Option<BreakpointPage>,
    breakpoint_offset: usize,
    selected_breakpoint: Option<BreakpointTarget>,
    surfaced_pause: Option<cell_runtime::DebugTaskLease>,
    last_run_state: Option<cell_runtime::RunState>,
}

use blueprint_editor_frontend::debugger::{
    BreakpointListModel, DebuggerIntent, DebuggerModel, DebuggerView,
};

fn selected_debug_status(state: &cell_runtime::DebugTargetState) -> &'static str {
    use cell_runtime::DebugTargetState;
    match state {
        DebugTargetState::Paused => "当前调用已在真实节点边界暂停。",
        DebugTargetState::Waiting => "当前调用正在等待异步结果；运行仍暂停。",
        DebugTargetState::Queued => "当前调用等待调度。",
        DebugTargetState::Active | DebugTargetState::Yielded => "当前调用正在执行。",
        DebugTargetState::Completed => "当前调用已完成。",
        DebugTargetState::Cancelled => "当前调用已取消。",
        DebugTargetState::Faulted => "当前调用已发生故障。",
    }
}

impl DebuggerUi {
    pub(super) fn template_output_mut(&mut self) -> Option<&mut eui::BuildOutput> {
        self.view.as_mut().map(DebuggerView::output_mut)
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.advancing || self.pending_install.is_some() || self.inspection.needs_frame()
    }
}
impl CellEditor {
    pub(super) fn report_breakpoint_error(&mut self, error: String) {
        self.debugger_ui.status = error.clone();
        self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
        self.sync_runtime_debugger();
    }

    fn refresh_breakpoint_page(&mut self) -> bool {
        let previous = self.debugger_ui.breakpoint_lease;
        let Ok(configuration) = self.project_controller.breakpoint_configuration() else {
            self.debugger_ui.breakpoint_lease = None;
            self.debugger_ui.breakpoint_page = None;
            self.debugger_ui.selected_breakpoint = None;
            self.debugger_ui.breakpoint_offset = 0;
            return previous.is_some();
        };
        let lease = BreakpointListLease {
            project: configuration.project(),
            session: self.project_controller.application_session_generation(),
            generation: configuration.generation(),
        };
        let different_session =
            previous.is_none_or(|old| old.project != lease.project || old.session != lease.session);
        if different_session {
            self.debugger_ui.breakpoint_offset = 0;
            self.debugger_ui.selected_breakpoint = None;
        }
        let offset = self
            .debugger_ui
            .breakpoint_offset
            .min(configuration.len().saturating_sub(1) / MAX_PAGE_RECORDS * MAX_PAGE_RECORDS);
        if previous == Some(lease)
            && self
                .debugger_ui
                .breakpoint_page
                .as_ref()
                .is_some_and(|page| page.offset == offset)
        {
            return false;
        }
        self.debugger_ui.breakpoint_offset = offset;
        match configuration.page(lease.project, lease.generation, offset, MAX_PAGE_RECORDS) {
            Ok(page) => {
                if !page
                    .records
                    .iter()
                    .any(|record| Some(record.target) == self.debugger_ui.selected_breakpoint)
                {
                    self.debugger_ui.selected_breakpoint = None;
                }
                self.debugger_ui.breakpoint_lease = Some(lease);
                self.debugger_ui.breakpoint_page = Some(page);
            }
            Err(error) => {
                self.debugger_ui.breakpoint_lease = None;
                self.debugger_ui.breakpoint_page = None;
                self.debugger_ui.status = error.to_string();
            }
        }
        true
    }

    fn validate_breakpoint_list(&self) -> Result<BreakpointListLease, String> {
        let lease = self
            .debugger_ui
            .breakpoint_lease
            .ok_or("个人断点配置尚未就绪")?;
        lease.validate(
            self.project_controller.current_project_id(),
            self.project_controller.application_session_generation(),
            self.project_controller.breakpoint_configuration()?,
        )?;
        Ok(lease)
    }

    fn breakpoint_list_model(&self) -> BreakpointListModel {
        let status = self.project_controller.breakpoint_persistence_status();
        let Some(page) = &self.debugger_ui.breakpoint_page else {
            return BreakpointListModel {
                summary: format!(
                    "配置状态：{:?} · {}",
                    status.phase,
                    status.error.as_deref().unwrap_or("等待项目个人配置")
                ),
                ..Default::default()
            };
        };
        let live_matches = self.application_run_ui.bound_session_generation
            == Some(status.session_generation)
            && self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.authorized
                        && live.run.frozen_input().project == page.project
                        && matches!(
                            live.run.observe().state,
                            cell_runtime::RunState::Running | cell_runtime::RunState::Paused
                        )
                });
        let bindings = self
            .breakpoint_binding
            .bindings
            .as_ref()
            .filter(|bindings| {
                live_matches
                    && bindings.generation == page.generation
                    && self.breakpoint_binding.error.is_none()
            });
        let author = (!live_matches)
            .then(|| self.project_controller.blueprint_snapshot())
            .flatten();
        let records = page
            .records
            .iter()
            .map(|record| {
                let binding = bindings.and_then(|bindings| {
                    bindings
                        .records
                        .iter()
                        .find(|bound| bound.target == record.target)
                });
                let state = if !record.enabled {
                    "已停用"
                } else if let Some(binding) = binding {
                    if binding.bound_sources.is_empty() {
                        "未绑定"
                    } else if binding.unbound_sources.is_empty() {
                        "已绑定"
                    } else {
                        "部分绑定"
                    }
                } else if self.breakpoint_binding.error.is_some() && live_matches {
                    "绑定失败"
                } else if live_matches {
                    "待绑定"
                } else {
                    "已启用"
                };
                let target = record.target;
                // A frozen location must never borrow a label from a newer author graph.
                let name = if live_matches {
                    self.debugger_ui.inspection.breakpoint_name(target)
                } else {
                    author
                        .filter(|snapshot| {
                            snapshot.project == target.project
                                && snapshot.asset == target.asset
                                && snapshot.graph
                                    == blueprint_editor::GraphTarget::Definition {
                                        definition: target.definition,
                                        graph: target.graph,
                                    }
                        })
                        .and_then(|snapshot| snapshot.document.node(target.node))
                        .map(|node| node.title.as_str())
                };
                let label = name
                    .filter(|name| !name.is_empty())
                    .map(|name| {
                        name.chars()
                            .filter(|ch| !ch.is_control())
                            .take(24)
                            .collect::<String>()
                    })
                    .unwrap_or_else(|| format!("图 {}", short_id(target.graph)));
                format!("{state} · {label} · {}", short_id(target.node))
            })
            .collect();
        let mut summary = if page.total == page.records.len() {
            let enabled = page.records.iter().filter(|r| r.enabled).count();
            format!("共 {} 个 · 已启用 {enabled} 个", page.total)
        } else {
            format!(
                "共 {} 个 · 第 {}–{} 个",
                page.total,
                page.offset + 1,
                page.offset + page.records.len()
            )
        };
        if let Some(error) = &status.error {
            summary.push_str(&format!("\n保存错误：{error}"));
        }
        if live_matches && let Some(error) = &self.breakpoint_binding.error {
            summary.push_str(&format!("\n运行绑定错误：{error}"));
        }
        let selected = page
            .records
            .iter()
            .position(|record| Some(record.target) == self.debugger_ui.selected_breakpoint);
        BreakpointListModel {
            summary,
            records,
            selected,
            selected_enabled: selected.map(|index| page.records[index].enabled),
            available: self.validate_breakpoint_list().is_ok(),
            has_records: page.total > 0,
            previous: page.offset > 0,
            next: page.next_offset.is_some(),
            can_retry: status.error.is_some() && status.saved_generation != status.generation,
        }
    }

    fn execute_breakpoint_intent(&mut self, intent: DebuggerIntent) -> Result<(), String> {
        let lease = self.validate_breakpoint_list()?;
        match intent {
            DebuggerIntent::SelectBreakpoint(index) => {
                self.debugger_ui.selected_breakpoint = Some(
                    self.debugger_ui
                        .breakpoint_page
                        .as_ref()
                        .and_then(|page| page.records.get(index))
                        .ok_or("断点列表项已退休")?
                        .target,
                );
            }
            DebuggerIntent::ToggleSelectedBreakpoint | DebuggerIntent::RemoveSelectedBreakpoint => {
                let target = self
                    .debugger_ui
                    .selected_breakpoint
                    .ok_or("请先选择个人断点")?;
                let record = self
                    .debugger_ui
                    .breakpoint_page
                    .as_ref()
                    .and_then(|page| page.records.iter().find(|record| record.target == target))
                    .copied()
                    .ok_or("断点列表项已退休")?;
                if intent == DebuggerIntent::RemoveSelectedBreakpoint {
                    self.project_controller
                        .remove_breakpoint(lease.generation, target)?;
                } else {
                    self.project_controller.set_breakpoint(
                        lease.generation,
                        BreakpointRecord {
                            enabled: !record.enabled,
                            ..record
                        },
                    )?;
                }
            }
            DebuggerIntent::ClearBreakpoints => {
                self.project_controller
                    .clear_breakpoints(lease.project, lease.generation)?;
            }
            DebuggerIntent::RetryBreakpointPersistence => {
                self.project_controller.retry_breakpoint_persistence()?
            }
            DebuggerIntent::PreviousBreakpoints => {
                self.debugger_ui.breakpoint_offset = self
                    .debugger_ui
                    .breakpoint_offset
                    .saturating_sub(MAX_PAGE_RECORDS);
            }
            DebuggerIntent::NextBreakpoints => {
                self.debugger_ui.breakpoint_offset = self
                    .debugger_ui
                    .breakpoint_page
                    .as_ref()
                    .and_then(|page| page.next_offset)
                    .ok_or("没有下一页")?;
            }
            DebuggerIntent::ToggleBreakpoint => {
                let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
                if self.debugger_ui.proof != Some(proof) {
                    return Err("调试来源已变化".into());
                }
                let task_lease = self.debugger_ui.lease.as_ref().ok_or("请先暂停调用")?;
                let target = {
                    let shared = self.application_run_ui.shared.borrow();
                    let live = shared.as_ref().ok_or("运行已退休")?;
                    if live.run.session().debug_selection().as_ref() != Some(task_lease) {
                        return Err("暂停位置已变化".into());
                    }
                    let frame = live
                        .run
                        .session()
                        .debug_frames(
                            task_lease,
                            ::blueprint::DebugSnapshotLimits {
                                frames: 1,
                                values: 1,
                                bytes: 1024,
                            },
                        )
                        .map_err(|error| error.to_string())?;
                    let source = live
                        .run
                        .session()
                        .debug_code_source(task_lease.task.instance)
                        .map_err(|error| error.to_string())?
                        .ok_or("暂停调用缺少冻结代码来源")?;
                    personal_breakpoint_target(source, &frame.pause.cursor.source)?
                };
                if target.project != lease.project {
                    return Err("暂停代码属于其他项目".into());
                }
                let configuration = self.project_controller.breakpoint_configuration()?;
                let mut offset = 0;
                let existing = loop {
                    let page = configuration
                        .page(lease.project, lease.generation, offset, MAX_PAGE_RECORDS)
                        .map_err(|error| error.to_string())?;
                    if let Some(record) = page.records.iter().find(|record| record.target == target)
                    {
                        break Some(*record);
                    }
                    let Some(next) = page.next_offset else {
                        break None;
                    };
                    offset = next;
                };
                if existing.is_some_and(|record| record.enabled) {
                    self.project_controller
                        .remove_breakpoint(lease.generation, target)?;
                } else {
                    self.project_controller.set_breakpoint(
                        lease.generation,
                        BreakpointRecord {
                            target,
                            enabled: true,
                        },
                    )?;
                }
            }
            _ => return Err("不是个人断点操作".into()),
        }
        self.sync_runtime_debugger();
        Ok(())
    }

    /// Resolve the current tool container and its actual TabView source. Mount in
    /// this action frame, rather than waiting for another input to poll selection.
    pub(super) fn handle_runtime_debugger_tab_action(&mut self, action: &eui::UiAction) -> bool {
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(selected)),
            ..
        } = &action.value
        else {
            return false;
        };
        if action.kind != UiActionKind::SelectionChanged {
            return false;
        }
        let current = self
            .tool_view_owner("debugger")
            .is_some_and(|(_, id, container)| {
                selected == &container
                    && self
                        .declarative
                        .runtime()
                        .scene()
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui_components::SideBarHost>()
                                .is_some_and(|host| {
                                    host.tab_id() == action.source
                                        && host.active_key() == Some(container.as_str())
                                })
                        })
                        .unwrap_or(false)
            });
        if !current {
            return false;
        }
        if let Err(error) = self.open_runtime_debugger() {
            self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
        }
        true
    }

    pub(super) fn open_runtime_debugger(&mut self) -> Result<(), String> {
        // This is an explicit open intent, unlike ordinary runtime polling.
        // Reveal first so the same call projects the current authorized model.
        if !self.runtime_debugger_visible() {
            self.show_runtime_debugger_panel();
        }
        if self.application_run_ui.shared.borrow().is_none() {
            self.debugger_ui.status = "从顶部工具栏启动调试，或选择「运行 → 调试项目」。".into();
            if self.debugger_ui.view.is_none() {
                self.mount_runtime_debugger()?;
            }
            self.sync_runtime_debugger();
            Ok(())
        } else {
            self.refresh_runtime_debugger(true)
        }
    }
    fn refresh_runtime_debugger(&mut self, force: bool) -> Result<(), String> {
        self.refresh_runtime_debugger_checking_changes(force)
            .map(|_| ())
    }
    fn refresh_runtime_debugger_checking_changes(&mut self, force: bool) -> Result<bool, String> {
        let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
        // List positions are presentation only. A retired call must not silently
        // select a different task that moves into the same position.
        let selected_call = (self.debugger_ui.proof == Some(proof))
            .then(|| {
                self.debugger_ui
                    .selected
                    .and_then(|index| self.debugger_ui.targets.get(index))
                    .map(|target| (target.task, target.scope))
            })
            .flatten();
        let (targets, lease, run_state) = {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("运行已退休")?;
            let session = live.run.session();
            (
                session
                    .debug_targets(session.limits().tasks.min(1024))
                    .map_err(|e| e.to_string())?,
                session.debug_selection(),
                live.run.observe().state,
            )
        };
        let changed = self.debugger_ui.proof != Some(proof)
            || self.debugger_ui.lease != lease
            || self.debugger_ui.last_run_state != Some(run_state)
            || self
                .debugger_ui
                .targets
                .iter()
                .map(|t| (t.task, t.scope, std::mem::discriminant(&t.state)))
                .ne(targets
                    .iter()
                    .map(|t| (t.task, t.scope, std::mem::discriminant(&t.state))));
        self.debugger_ui.proof = Some(proof);
        self.debugger_ui.lease = lease;
        self.debugger_ui.last_run_state = Some(run_state);
        self.debugger_ui.targets = targets;
        self.debugger_ui.selected = selected_call.and_then(|(task, scope)| {
            self.debugger_ui
                .targets
                .iter()
                .position(|target| target.task == task && target.scope == scope)
        });
        if let Some(lease) = &self.debugger_ui.lease {
            self.debugger_ui.selected = self
                .debugger_ui
                .targets
                .iter()
                .position(|target| target.task == lease.task && target.scope == lease.scope);
        }
        if force || changed {
            self.debugger_ui.status = self
                .debugger_ui
                .inspection
                .terminal_status()
                .or_else(|| {
                    self.debugger_ui
                        .selected
                        .and_then(|index| self.debugger_ui.targets.get(index))
                        .map(|target| {
                            if matches!(target.state, cell_runtime::DebugTargetState::Waiting) {
                                self.debug_waiting_status(target.scope)
                                    .unwrap_or("当前调用正在等待回执；运行仍暂停。")
                            } else {
                                selected_debug_status(&target.state)
                            }
                        })
                })
                .unwrap_or({
                    if self.debugger_ui.targets.is_empty() {
                        "当前没有活动调试调用。"
                    } else {
                        "请选择一个调试调用。"
                    }
                })
                .into();
        }
        let mounted = self.debugger_ui.view.is_none();
        self.debugger_ui.projection_stale |= force || changed;
        if mounted {
            self.mount_runtime_debugger()?;
        }
        let should_sync = force
            || changed
            || mounted
            || self.debugger_ui.projection_stale
            || self.debugger_ui.inspection.retire_widgets;
        if should_sync {
            self.sync_runtime_debugger();
        }
        Ok(should_sync)
    }
    fn mount_runtime_debugger(&mut self) -> Result<(), String> {
        self.refresh_breakpoint_page();
        let layout = self
            .debugger_ui
            .view
            .as_ref()
            .map(|view| view.layout(self.declarative.runtime().scene()));
        // Retire intent routing before replacing widgets. A failed mount must
        // not bind events from the previous panel to a new debug lease.
        self.debugger_ui.projection_stale = true;
        let (root, mut view) = DebuggerView::new(&self.declarative.theme());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.debugger_panel, |w| {
                let panel = w
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .ok_or("调试面板挂载点类型不匹配")?;
                let old = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .ok_or("调试面板挂载点不可用")??;
        if let Some(layout) = layout {
            view.restore_layout(self.declarative.runtime_mut().scene_mut(), layout);
        }
        self.debugger_ui.view = Some(view);
        self.debugger_ui.projection_stale = false;
        self.debugger_ui.start_graph = self.project_controller.blueprint_edit_context();
        self.debugger_ui.start_session = self.project_controller.application_session_generation();
        Ok(())
    }
    pub(super) fn runtime_debugger_visible(&self) -> bool {
        let Some((region, host_id, container)) = self.tool_view_owner("debugger") else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let region_visible = scene
            .with_widget(self.ids.workbench, |widget| {
                let Some(workbench) = widget.as_any().downcast_ref::<eui_components::Workbench>()
                else {
                    return false;
                };
                if workbench.has_exclusive_body() {
                    return workbench.exclusive_auxiliary_region() == Some(region);
                }
                let state = workbench.layout_state();
                if state.panel_maximized {
                    return region == eui_components::WorkbenchRegion::Panel;
                }
                match region {
                    eui_components::WorkbenchRegion::PrimarySideBar => {
                        state.primary_side_bar_visible
                    }
                    eui_components::WorkbenchRegion::SecondarySideBar => {
                        state.secondary_side_bar_visible
                    }
                    eui_components::WorkbenchRegion::Panel => state.panel_visible,
                    _ => false,
                }
            })
            .unwrap_or(false);
        region_visible
            && scene
                .with_widget(host_id, |widget| {
                    let Some(host) = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                    else {
                        return false;
                    };
                    host.active_key() == Some(container.as_str())
                        && (host.view_count(&container) == Some(1)
                            || host.view_expanded(&container, "debugger") == Some(true))
                })
                .unwrap_or(false)
    }

    pub(super) fn runtime_debugger_can_control(&self) -> bool {
        self.debugger_ui.pending_install.is_none()
            && self.authorize_debug_access(DebugAccess::Control).is_ok()
    }

    pub(super) fn titlebar_debugger_control_enabled(&self, intent: DebuggerIntent) -> bool {
        match intent {
            DebuggerIntent::StartGraph => {
                self.explicit_run_command_enabled(CellEditorCommand::TryCurrentGraph) == Some(true)
            }
            DebuggerIntent::StartProject => {
                self.project_controller.current_project_id().is_some()
                    && !self.application_run_ui.running()
                    && !self.application_run_ui.tasks.is_pending()
            }
            DebuggerIntent::Pause => {
                self.debugger_ui.lease.is_none()
                    && self
                        .debugger_ui
                        .selected
                        .and_then(|index| self.debugger_ui.targets.get(index))
                        .is_some_and(|target| {
                            matches!(
                                target.state,
                                cell_runtime::DebugTargetState::Active
                                    | cell_runtime::DebugTargetState::Yielded
                            )
                        })
                    && self.runtime_debugger_can_control()
            }
            DebuggerIntent::Continue
            | DebuggerIntent::Into
            | DebuggerIntent::Over
            | DebuggerIntent::Out => {
                let selection = self
                    .application_run_ui
                    .shared
                    .borrow()
                    .as_ref()
                    .and_then(|live| live.run.session().debug_selection());
                selection.is_some_and(|lease| {
                    (intent == DebuggerIntent::Continue || lease.core_pause_generation.is_some())
                        && self.runtime_debugger_can_control()
                })
            }
            _ => false,
        }
    }

    pub(super) fn execute_titlebar_debugger_intent(
        &mut self,
        intent: DebuggerIntent,
    ) -> Result<(), String> {
        if !self.titlebar_debugger_control_enabled(intent) {
            return Err("调试目标或运行状态已变化，请重新选择。".into());
        }
        // The toolbar validates its own document/run owner. Starting must not
        // depend on the last document presented by a hidden debugger panel.
        match intent {
            DebuggerIntent::StartProject => return self.start_application_run_debug(),
            DebuggerIntent::StartGraph => {
                let graph = self
                    .project_controller
                    .blueprint_edit_context()
                    .ok_or("当前没有可调试的逻辑图")?;
                return self.start_application_graph_debug(graph);
            }
            _ => {}
        }
        // Resolve the current runtime selection even when the debugger panel is hidden.
        self.refresh_runtime_debugger(false)?;
        self.execute_debugger_intent(intent)?;
        self.application_run_ui.request_runtime_progress();
        Ok(())
    }

    pub(super) fn continue_from_titlebar(&mut self) -> Result<(), String> {
        let has_debug_selection = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .is_some_and(|live| live.run.session().debug_selection().is_some());
        if has_debug_selection {
            self.execute_titlebar_debugger_intent(DebuggerIntent::Continue)
        } else {
            self.resume_application_run()
        }
    }

    pub(super) fn sync_runtime_debugger(&mut self) {
        // Maintain the authoritative leases and consume runtime observations
        // even while hidden; defer only the retained Widget projection.
        self.debugger_ui.projection_stale |= self.refresh_breakpoint_page();
        self.poll_runtime_breakpoint_binding();
        let inspection = self.debug_inspection_model();
        if !self.runtime_debugger_visible() {
            return;
        }
        if self.debugger_ui.projection_stale || self.debugger_ui.inspection.retire_widgets {
            if let Err(error) = self.mount_runtime_debugger() {
                self.debugger_ui.status = error;
                return;
            }
            self.debugger_ui.inspection.retire_widgets = false;
        }
        let inspect_current = self.authorize_debug_access(DebugAccess::Inspect).ok()
            == self.debugger_ui.proof
            && self.debugger_ui.proof.is_some();
        let run = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .map(|live| live.run.observe().state);
        let model = DebuggerModel {
            run: match run {
                Some(cell_runtime::RunState::Preparing) => "准备中",
                Some(cell_runtime::RunState::Running) => "运行中",
                Some(cell_runtime::RunState::Paused) => "已暂停",
                Some(cell_runtime::RunState::Completed) => "已完成",
                Some(cell_runtime::RunState::Faulted) => "运行故障",
                Some(cell_runtime::RunState::Stopped) | None => "未运行",
            }
            .into(),
            targets: self
                .debugger_ui
                .targets
                .iter()
                .filter(|_| inspect_current)
                .map(|t| {
                    format!(
                        "实例 {} · 调用 {}",
                        short_id(t.scope.instance.instance),
                        short_id(t.scope.invocation)
                    )
                })
                .collect(),
            selected: self.debugger_ui.selected,
            status: self
                .debugger_ui
                .inspection
                .limit_status()
                .unwrap_or_else(|| self.debugger_ui.status.clone()),
            stack: String::new(),
            variables: String::new(),
            inspection,
            can_control: self.runtime_debugger_can_control(),
            can_continue: self.debugger_ui.lease.is_some(),
            paused: self
                .debugger_ui
                .lease
                .as_ref()
                .is_some_and(|l| l.core_pause_generation.is_some()),
            breakpoints: self.breakpoint_list_model(),
            can_toggle_cursor_breakpoint: inspect_current
                && self
                    .debugger_ui
                    .lease
                    .as_ref()
                    .is_some_and(|lease| lease.core_pause_generation.is_some())
                && self.validate_breakpoint_list().is_ok(),
        };
        if let Some(view) = &mut self.debugger_ui.view {
            view.sync(&mut self.declarative, &model);
        }
    }
    pub(super) fn handle_debugger_action(&mut self, action: &eui::UiAction) -> bool {
        if self.debugger_ui.projection_stale || self.debugger_ui.inspection.retire_widgets {
            // A hidden stale view cannot reinterpret a delayed Widget action
            // against the replacement lease/page that has not been presented.
            return false;
        }
        let Some(intent) = self
            .debugger_ui
            .view
            .as_mut()
            .and_then(|v| v.intent(action))
        else {
            return false;
        };
        let result = self.execute_debugger_intent(intent);
        if let Err(error) = result {
            self.debugger_ui.status = error;
            self.sync_runtime_debugger();
        }
        true
    }
    fn execute_debugger_intent(&mut self, intent: DebuggerIntent) -> Result<(), String> {
        if let Some(result) = self.execute_debug_inspection_intent(intent) {
            result?;
            if matches!(
                intent,
                DebuggerIntent::SelectHistory(_) | DebuggerIntent::InspectLive
            ) {
                self.refresh_runtime_debugger(true)?;
            } else {
                self.sync_runtime_debugger();
            }
            return Ok(());
        }
        if matches!(
            intent,
            DebuggerIntent::SelectBreakpoint(_)
                | DebuggerIntent::ToggleSelectedBreakpoint
                | DebuggerIntent::RemoveSelectedBreakpoint
                | DebuggerIntent::ClearBreakpoints
                | DebuggerIntent::PreviousBreakpoints
                | DebuggerIntent::NextBreakpoints
                | DebuggerIntent::RetryBreakpointPersistence
                | DebuggerIntent::ToggleBreakpoint
        ) {
            return self.execute_breakpoint_intent(intent);
        }
        if intent == DebuggerIntent::Refresh && self.application_run_ui.shared.borrow().is_none() {
            self.sync_runtime_debugger();
            return Ok(());
        }
        let proof = self.authorize_debug_access(
            if matches!(intent, DebuggerIntent::Refresh | DebuggerIntent::Select(_)) {
                DebugAccess::Inspect
            } else {
                DebugAccess::Control
            },
        )?;
        if self.debugger_ui.proof != Some(proof) {
            self.debugger_ui.lease = None;
            self.debugger_ui.selected = None;
            self.refresh_runtime_debugger(true)?;
            return Err("调试来源已变化，请重新选择调用".into());
        }
        if intent == DebuggerIntent::Refresh {
            return self.refresh_runtime_debugger(true);
        }
        if self.debugger_ui.pending_install.is_some() {
            return Err("当前调试效果仍在准备，请等待确切安装结果".into());
        }
        if let DebuggerIntent::Select(index) = intent {
            if index >= self.debugger_ui.targets.len() {
                return Err("调用已退休".into());
            }
            self.debugger_ui.selected = Some(index);
            self.debugger_ui.lease = None;
            self.mount_runtime_debugger()?;
            self.sync_runtime_debugger();
            return Ok(());
        }
        let index = self.debugger_ui.selected.ok_or("请先选择调用")?;
        let task = self
            .debugger_ui
            .targets
            .get(index)
            .ok_or("调用已退休")?
            .task;
        match intent {
            DebuggerIntent::Pause => {
                self.debug_pause_task(proof, task)?;
            }
            _ => {
                let lease = self.debugger_ui.lease.clone().ok_or("请先暂停调用")?;
                let command = match intent {
                    DebuggerIntent::Continue => ::blueprint::DebugCommand::Continue,
                    DebuggerIntent::Into => ::blueprint::DebugCommand::StepInto,
                    DebuggerIntent::Over => ::blueprint::DebugCommand::StepOver,
                    DebuggerIntent::Out => ::blueprint::DebugCommand::StepOut,
                    _ => unreachable!(),
                };
                let granularity = matches!(
                    intent,
                    DebuggerIntent::Into | DebuggerIntent::Over | DebuggerIntent::Out
                )
                .then_some(::blueprint::DebugGranularity::Node);
                self.debug_control_with_lease_request(proof, &lease, command, granularity)?;
            }
        }
        self.debugger_ui.status = "调试控制已接受；作品和主入口未改变。".into();
        self.refresh_runtime_debugger(true)
    }
    fn accept_debug_report(
        &mut self,
        report: cell_runtime::DebugAdvanceReport,
    ) -> Result<(), String> {
        self.debugger_ui.lease = report.lease;
        self.debugger_ui.advancing = self
            .debugger_ui
            .lease
            .as_ref()
            .is_some_and(|l| l.core_pause_generation.is_none())
            && matches!(
                report.state,
                cell_runtime::DebugTargetState::Active
                    | cell_runtime::DebugTargetState::Queued
                    | cell_runtime::DebugTargetState::Yielded
            );
        if let Some(permit) = report.install {
            self.debugger_ui.pending_install = Some(permit);
        }
        Ok(())
    }
    fn refresh_debug_driver_lease(&mut self) -> Result<(), String> {
        if self.debugger_ui.view.is_some() {
            return self.refresh_runtime_debugger(true);
        }
        let shared = self.application_run_ui.shared.borrow();
        self.debugger_ui.lease = shared
            .as_ref()
            .and_then(|live| live.run.session().debug_selection());
        Ok(())
    }
    pub(super) fn poll_runtime_debugger(&mut self) -> bool {
        if self.poll_debug_inspection_fault() {
            return true;
        }
        // Observe ordinary-run hits before the no-view fast path. This never drives the VM.
        let selection = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .and_then(|live| live.run.session().debug_selection());
        let new_pause = selection
            .as_ref()
            .filter(|lease| lease.core_pause_generation.is_some())
            .filter(|lease| {
                self.debugger_ui.surfaced_pause.as_ref().is_none_or(|old| {
                    old.scope != lease.scope
                        || old.core_pause_generation != lease.core_pause_generation
                })
            });
        if let Some(lease) = new_pause.cloned()
            && let Ok(proof) = self.authorize_debug_access(DebugAccess::Inspect)
            && lease.scope.run == proof.run
        {
            // Remember the actual pause, not query/policy generations: rebinding
            // the same pause must not steal focus for a second time.
            self.debugger_ui.surfaced_pause = Some(lease.clone());
            self.debugger_ui.proof = Some(proof);
            self.debugger_ui.lease = Some(lease.clone());
            self.debugger_ui.advancing = false;
            // An effect's runtime viewport is also a debugging surface. Keep it
            // visible so that stepping immediately shows the new sample.
            let watching_effect = !self.application_run_ui.graph_trial_canvas_visible()
                && self
                    .application_run_ui
                    .graph_trial_canvas
                    .as_ref()
                    .is_some_and(|trial| trial.effect_targets.is_some());
            if !watching_effect {
                self.show_runtime_debugger_panel();
            }
            if let Err(error) = self.refresh_runtime_debugger(true) {
                self.report_breakpoint_error(error);
            }
            if !watching_effect && let Err(error) = self.focus_debugger_pause(&lease) {
                self.report_breakpoint_error(error);
            }
            return true;
        }
        if self.debugger_ui.view.is_none() && !self.debugger_ui.needs_frame() {
            if self.runtime_debugger_visible() {
                if let Err(error) = self.open_runtime_debugger() {
                    self.debugger_ui.status = error;
                }
                return self.debugger_ui.view.is_some();
            }
            return false;
        }
        // A policy rebind/query can retire a lease without creating a new VM
        // pause. Refresh controls, but do not navigate or reopen a closed modal.
        // Ordinary scheduling can replace a task or change its state without
        // changing the task count or selection. Compare the bounded official
        // directory in refresh_runtime_debugger; unchanged rows keep their
        // widgets. This observation does not advance the VM, clock or Host.
        let has_live_run = self.application_run_ui.shared.borrow().is_some();
        let mut synced = false;
        if self.debugger_ui.view.is_some() && has_live_run {
            match self.refresh_runtime_debugger_checking_changes(false) {
                Ok(did_sync) => synced |= did_sync,
                Err(error) => {
                    self.report_breakpoint_error(error);
                    synced = true;
                }
            }
        }
        if self.debugger_ui.view.is_some()
            && (self.debugger_ui.start_graph != self.project_controller.blueprint_edit_context()
                || self.debugger_ui.start_session
                    != self.project_controller.application_session_generation())
        {
            self.debugger_ui.projection_stale = true;
            self.sync_runtime_debugger();
            synced = true;
        }
        if self.debugger_ui.proof.is_none() {
            if has_live_run {
                match self.refresh_runtime_debugger_checking_changes(true) {
                    Ok(did_sync) => synced |= did_sync,
                    Err(error) => {
                        self.debugger_ui.status = error;
                        self.sync_runtime_debugger();
                        synced = true;
                    }
                }
            }
            if !synced && self.debugger_ui.needs_frame() {
                self.sync_runtime_debugger();
            }
            return self.debugger_ui.needs_frame();
        }
        let result = (|| -> Result<(), String> {
            let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
            if self.debugger_ui.proof != Some(proof) {
                return Err("调试运行已退休".into());
            }
            if self.debugger_ui.needs_frame()
                && let Err(error) = self.authorize_debug_access(DebugAccess::Control)
            {
                self.debugger_ui.status = error;
                self.sync_runtime_debugger();
                return Ok(());
            }
            if let Some(permit) = self.debugger_ui.pending_install.as_ref() {
                if !self.application_debug_install_ready(permit)? {
                    return Ok(());
                }
                let permit = self
                    .debugger_ui
                    .pending_install
                    .take()
                    .expect("checked permit");
                self.with_application_debug_install(permit)?;
                self.refresh_debug_driver_lease()?;
                self.debugger_ui.advancing = self
                    .debugger_ui
                    .lease
                    .as_ref()
                    .is_some_and(|lease| lease.core_pause_generation.is_none());
                return Ok(());
            }
            if self.debugger_ui.advancing {
                let lease = self.debugger_ui.lease.clone().ok_or("调试租约已退休")?;
                let report = {
                    let mut shared = self.application_run_ui.shared.borrow_mut();
                    let live = shared.as_mut().ok_or("运行已退休")?;
                    if live.run.session().debug_selection().as_ref() != Some(&lease) {
                        return Err("调试暂停租约已过期".into());
                    }
                    let epoch = self
                        .application_run_ui
                        .library_advance
                        .work_epoch()
                        .ok_or("运行驱动预算代次耗尽")?;
                    live.host.begin_library_advance_for_epoch(epoch);
                    live.run
                        .session_mut()
                        .debug_advance(&lease, &mut live.host)
                        .map_err(|e| e.to_string())?
                };
                self.accept_debug_report(report)?;
                self.refresh_debug_driver_lease()?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            let same_run = self.debugger_ui.proof.is_some_and(|proof| {
                self.project_controller.application_session_generation() == proof.session_generation
                    && self
                        .application_run_ui
                        .shared
                        .borrow()
                        .as_ref()
                        .is_some_and(|live| {
                            live.run.observe().run == proof.run
                                && matches!(
                                    live.run.observe().state,
                                    cell_runtime::RunState::Running
                                        | cell_runtime::RunState::Paused
                                )
                        })
            });
            if self.debugger_ui.needs_frame() && same_run {
                // Retain the sealed outstanding effect across temporary author/authorization
                // Busy. The application authority loop retires revoked runs; no debug work
                // or private reads run until the exact proof is available again.
                self.debugger_ui.status = error;
                self.sync_runtime_debugger();
                return true;
            }
            self.debugger_ui.advancing = false;
            self.debugger_ui.pending_install = None;
            self.debugger_ui.lease = None;
            self.debugger_ui.proof = None;
            self.debugger_ui.targets.clear();
            self.debugger_ui.selected = None;
            self.debugger_ui.status = error;
            self.sync_runtime_debugger();
        }
        let _ = synced;
        self.debugger_ui.needs_frame()
    }

    pub(super) fn show_runtime_debugger_panel(&mut self) {
        if let Some((region, host, container)) = self.tool_view_owner("debugger") {
            self.remember_graph_trial_auxiliary(region, host);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(host, |widget| {
                    let host = widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .expect("debugger view host");
                    host.set_active_key(&container);
                    host.set_view_expanded(&container, "debugger", true);
                });
            self.with_workbench_mut(|workbench| {
                workbench.set_region_visible(region, true);
                if workbench.has_exclusive_body() {
                    workbench.set_exclusive_auxiliary_region(Some(region));
                }
            });
        }
    }

    pub(super) fn toggle_graph_trial_debugger(&mut self) -> Result<(), String> {
        if self.runtime_debugger_visible() {
            self.with_workbench_mut(|workbench| {
                workbench.set_exclusive_auxiliary_region(None);
            });
            Ok(())
        } else {
            self.open_runtime_debugger()
        }
    }
}

impl CellEditor {
    /// GUI and explicitly granted automation share this one invocation driver.
    pub(super) fn debug_pause_task(
        &mut self,
        proof: DebugHostProof,
        task: ::blueprint::TaskHandle,
    ) -> Result<cell_runtime::DebugTaskLease, String> {
        if self.authorize_debug_access(DebugAccess::Control)? != proof {
            return Err("调试授权租约已过期".into());
        }
        if self.debugger_ui.pending_install.is_some() {
            return Err("等待当前效果的确切安装结果".into());
        }
        let lease = {
            let mut shared = self.application_run_ui.shared.borrow_mut();
            let live = shared.as_mut().ok_or("运行已退休")?;
            live.run
                .session_mut()
                .debug_pause(task, proof.host_generation)
                .map_err(|e| e.to_string())?
        };
        self.debugger_ui.proof = Some(proof);
        self.debugger_ui.lease = Some(lease.clone());
        self.debugger_ui.advancing = lease.core_pause_generation.is_none();
        Ok(lease)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn debug_control_with_lease(
        &mut self,
        proof: DebugHostProof,
        lease: &cell_runtime::DebugTaskLease,
        command: ::blueprint::DebugCommand,
    ) -> Result<Option<cell_runtime::DebugTaskLease>, String> {
        self.debug_control_with_lease_request(proof, lease, command, None)
    }
    fn debug_control_with_lease_request(
        &mut self,
        proof: DebugHostProof,
        lease: &cell_runtime::DebugTaskLease,
        command: ::blueprint::DebugCommand,
        granularity: Option<::blueprint::DebugGranularity>,
    ) -> Result<Option<cell_runtime::DebugTaskLease>, String> {
        if self.authorize_debug_access(DebugAccess::Control)? != proof
            || (lease.host_generation != proof.host_generation && lease.host_generation != 0)
            || lease.scope.run != proof.run
        {
            return Err("调试授权租约已过期".into());
        }
        if self.debugger_ui.pending_install.is_some() {
            return Err("等待当前效果的确切安装结果".into());
        }
        let report = {
            let mut shared = self.application_run_ui.shared.borrow_mut();
            let live = shared.as_mut().ok_or("运行已退休")?;
            // Ordinary hits precede an explicit debugger Host claim. Adopt only
            // the exact current pause on a user control action, never while polling.
            let adopted;
            let lease = if lease.host_generation == 0 && proof.host_generation != 0 {
                if live.run.session().debug_selection().as_ref() != Some(lease)
                    || lease.core_pause_generation.is_none()
                {
                    return Err("调试暂停租约已过期".into());
                }
                adopted = live
                    .run
                    .session_mut()
                    .debug_pause(lease.task, proof.host_generation)
                    .map_err(|error| error.to_string())?;
                &adopted
            } else {
                lease
            };
            if live.run.session().debug_selection().as_ref() != Some(lease) {
                return Err("调试暂停租约已过期".into());
            }
            if !matches!(
                command,
                ::blueprint::DebugCommand::Cancel | ::blueprint::DebugCommand::Continue
            ) {
                let epoch = self
                    .application_run_ui
                    .library_advance
                    .work_epoch()
                    .ok_or("运行驱动预算代次耗尽")?;
                live.host.begin_library_advance_for_epoch(epoch);
            }
            let report = match granularity {
                Some(granularity) => live.run.session_mut().debug_control_with_granularity(
                    lease,
                    command,
                    granularity,
                    &mut live.host,
                ),
                None => live
                    .run
                    .session_mut()
                    .debug_control(lease, command, &mut live.host),
            }
            .map_err(|e| e.to_string())?;
            if let Some(effect) = live.effect_presentation.as_mut() {
                effect.mark_dirty();
            }
            report
        };
        self.application_run_ui.request_runtime_progress();
        self.debugger_ui.proof = Some(proof);
        self.accept_debug_report(report)?;
        Ok(self.debugger_ui.lease.clone())
    }

    /// Advance the frozen 120Hz EffectClock by 1 frame (1/60s = 2 ticks) while paused at a breakpoint.
    pub(crate) fn step_effect_frame(&mut self) -> Result<bool, String> {
        let advanced = {
            let mut shared = self.application_run_ui.shared.borrow_mut();
            let Some(live) = shared.as_mut() else {
                return Ok(false);
            };
            let moved = live
                .host
                .effect_host
                .step_frame_while_paused(live.run.session_mut(), 1.0 / 60.0)?;
            if moved && let Some(effect) = live.effect_presentation.as_mut() {
                effect.mark_dirty();
            }
            moved
        };
        if advanced {
            self.application_run_ui.request_runtime_progress();
        }
        Ok(advanced)
    }
}

fn personal_breakpoint_target(
    source: ::blueprint::DefinitionSourceKey,
    location: &::blueprint::SourceLocation,
) -> Result<BreakpointTarget, String> {
    if location.owner.project != source.resource.project
        || location.owner.resource != source.resource.resource
        || location.owner.definition != source.definition
    {
        return Err("暂停节点与冻结代码身份不一致".into());
    }
    Ok(BreakpointTarget {
        project: db::ProjectId::from_raw(source.resource.project),
        asset: db::AssetId::from_raw(source.resource.resource),
        definition: source.definition,
        graph: location.graph,
        node: location.node.ok_or("暂停位置不是真实作者节点")?,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "debugger_breakpoints_tests.rs"]
mod breakpoint_tests;

impl CellEditor {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn debug_set_policy_with_proof(
        &mut self,
        proof: DebugHostProof,
        instance: ::blueprint::InstanceHandle,
        policy: ::blueprint::DebugPolicy,
    ) -> Result<Option<cell_runtime::DebugTaskLease>, String> {
        if self.authorize_debug_access(DebugAccess::Control)? != proof
            || instance.owner.run != proof.run
        {
            return Err("调试策略来源已过期".into());
        }
        if self.debugger_ui.pending_install.is_some() {
            return Err("当前调试效果仍在等待安装".into());
        }
        let lease = {
            let mut shared = self.application_run_ui.shared.borrow_mut();
            let live = shared.as_mut().ok_or("运行已退休")?;
            live.run
                .session_mut()
                .set_debug_policy(instance, policy.clone())
                .map_err(|e| e.to_string())?;
            live.run.session().debug_selection()
        };
        self.debugger_ui.proof = Some(proof);
        self.debugger_ui.lease = lease.clone();
        self.debugger_ui.advancing = self.debugger_ui.advancing
            && lease
                .as_ref()
                .is_some_and(|l| l.core_pause_generation.is_none());
        if self.debugger_ui.view.is_some() {
            self.refresh_runtime_debugger(true)?;
        }
        Ok(lease)
    }
}

impl CellEditor {
    pub(super) fn adopt_debug_start(
        &mut self,
        lease: Option<cell_runtime::DebugTaskLease>,
    ) -> Result<(), String> {
        let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
        if lease.as_ref().is_some_and(|lease| {
            lease.scope.run != proof.run || lease.host_generation != proof.host_generation
        }) {
            return Err("调试启动租约来源已变化".into());
        }
        self.debugger_ui.proof = Some(proof);
        self.debugger_ui.lease = lease;
        self.debugger_ui.advancing = self
            .debugger_ui
            .lease
            .as_ref()
            .is_some_and(|lease| lease.core_pause_generation.is_none());
        self.debugger_ui.status = if self.debugger_ui.lease.is_some() {
            "已在启动调用的真实节点边界暂停。"
        } else {
            "此运行没有可调试的启动调用，可从运行工具栏继续或停止。"
        }
        .into();
        self.refresh_runtime_debugger(true)
    }
}

#[cfg(test)]
mod status_tests {
    use super::selected_debug_status;
    use cell_runtime::DebugTargetState;

    #[test]
    fn debugger_status_tracks_selected_task_after_external_steps() {
        assert_eq!(
            selected_debug_status(&DebugTargetState::Paused),
            "当前调用已在真实节点边界暂停。"
        );
        assert_eq!(
            selected_debug_status(&DebugTargetState::Waiting),
            "当前调用正在等待异步结果；运行仍暂停。"
        );
        assert_eq!(
            selected_debug_status(&DebugTargetState::Faulted),
            "当前调用已发生故障。"
        );
    }
}
