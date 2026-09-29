//! Private application debugger state. Runtime leases remain the only control authority.
use super::*;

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
    pub(super) proof: Option<DebugHostProof>,
    pub(super) lease: Option<cell_runtime::DebugTaskLease>,
    view: Option<DebuggerView>,
    start_graph: Option<crate::blueprint_actions::BlueprintEditContext>,
    start_session: u64,
    targets: Vec<cell_runtime::DebugTarget>,
    selected: Option<usize>,
    status: String,
    advancing: bool,
    pending_install: Option<cell_runtime::DebugInstallPermit>,
}

use blueprint_editor_frontend::debugger::{
    DebuggerIntent, DebuggerModel, DebuggerView, redacted_value,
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
impl DebuggerUi {
    pub(super) fn template_output_mut(&mut self) -> Option<&mut eui::BuildOutput> {
        self.view.as_mut().map(DebuggerView::output_mut)
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.advancing || self.pending_install.is_some()
    }
}
impl CellEditor {
    pub(super) fn open_runtime_debugger(&mut self) -> Result<(), String> {
        if self.application_run_ui.shared.borrow().is_none() {
            self.debugger_ui.status =
                "选择调试项目主入口或当前作者图。短调用将在首个真实节点前暂停。".into();
            self.mount_runtime_debugger()?;
            self.sync_runtime_debugger();
            Ok(())
        } else {
            self.refresh_runtime_debugger(true)
        }
    }
    fn refresh_runtime_debugger(&mut self, force: bool) -> Result<(), String> {
        let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
        let (targets, lease) = {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("运行已退休")?;
            let session = live.run.session();
            (
                session
                    .debug_targets(session.limits().tasks.min(1024))
                    .map_err(|e| e.to_string())?,
                session.debug_selection(),
            )
        };
        let changed = self.debugger_ui.proof != Some(proof)
            || self.debugger_ui.lease != lease
            || self
                .debugger_ui
                .targets
                .iter()
                .map(|t| (t.task, std::mem::discriminant(&t.state)))
                .collect::<Vec<_>>()
                != targets
                    .iter()
                    .map(|t| (t.task, std::mem::discriminant(&t.state)))
                    .collect::<Vec<_>>();
        if self.debugger_ui.proof != Some(proof) {
            self.debugger_ui.selected = None;
        }
        self.debugger_ui.proof = Some(proof);
        self.debugger_ui.lease = lease;
        self.debugger_ui.targets = targets;
        if self
            .debugger_ui
            .selected
            .is_some_and(|i| i >= self.debugger_ui.targets.len())
        {
            self.debugger_ui.selected = None;
        }
        if let Some(lease) = &self.debugger_ui.lease {
            self.debugger_ui.selected = self
                .debugger_ui
                .targets
                .iter()
                .position(|t| t.task == lease.task);
        }
        if force || changed {
            self.debugger_ui.status = self
                .debugger_ui
                .selected
                .and_then(|index| self.debugger_ui.targets.get(index))
                .map(|target| selected_debug_status(&target.state))
                .unwrap_or_else(|| {
                    if self.debugger_ui.targets.is_empty() {
                        "当前没有活动调试调用。"
                    } else {
                        "请选择一个调试调用。"
                    }
                })
                .into();
        }
        if force || changed || self.debugger_ui.view.is_none() {
            self.mount_runtime_debugger()?;
        }
        self.sync_runtime_debugger();
        Ok(())
    }
    fn mount_runtime_debugger(&mut self) -> Result<(), String> {
        let (root, view) = DebuggerView::new(&self.declarative.theme());
        let mut result = Ok(());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.debugger_panel, |w| {
                let panel = w
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .expect("debugger slot");
                let old = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(root, eui::OverlaySlot::default())
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            });
        result?;
        self.debugger_ui.view = Some(view);
        self.debugger_ui.start_graph = self.project_controller.blueprint_edit_context();
        self.debugger_ui.start_session = self.project_controller.application_session_generation();
        Ok(())
    }
    fn sync_runtime_debugger(&mut self) {
        let mut stack = String::from("调用栈（参数 / 局部变量 / 返回 / 临时值）\n");
        let mut variables = String::from("实例变量\n");
        let inspect_current = self.authorize_debug_access(DebugAccess::Inspect).ok()
            == self.debugger_ui.proof
            && self.debugger_ui.proof.is_some();
        if let Some(lease) = self.debugger_ui.lease.as_ref().filter(|_| inspect_current) {
            let shared = self.application_run_ui.shared.borrow();
            if let Some(live) = shared.as_ref() {
                match live.run.session().debug_frames(
                    lease,
                    ::blueprint::DebugSnapshotLimits {
                        frames: 32,
                        values: 128,
                        bytes: 32 * 1024,
                    },
                ) {
                    Ok(snapshot) => {
                        for frame in snapshot.frames {
                            stack.push_str(&format!(
                                "帧 {} · 图 {} · 入口 {:?}\n",
                                frame.frame, frame.graph, frame.entry
                            ));
                            for (label, rows) in [
                                ("参数", frame.arguments),
                                ("返回", frame.outputs),
                                ("临时值", frame.temporaries),
                            ] {
                                for row in rows {
                                    stack.push_str(&format!(
                                        "  {label} {} = {}\n",
                                        row.name.chars().take(128).collect::<String>(),
                                        redacted_value(row.value.as_ref())
                                    ));
                                }
                            }
                            for row in frame.locals {
                                stack.push_str(&format!(
                                    "  局部变量 {} = {}\n",
                                    row.name.chars().take(128).collect::<String>(),
                                    redacted_value(row.value.as_ref())
                                ));
                            }
                        }
                        if snapshot.truncated {
                            stack.push_str("… 达到显示预算\n");
                        }
                    }
                    Err(error) => stack.push_str(&error.to_string()),
                }
                match live.run.session().debug_variables(lease, 0, 128, 32 * 1024) {
                    Ok(page) => {
                        for row in page.values {
                            variables.push_str(&format!(
                                "{} = {}\n",
                                row.id,
                                redacted_value(row.value.as_ref())
                            ));
                        }
                        if page.next_offset.is_some() {
                            variables.push_str("… 达到显示预算\n");
                        }
                    }
                    Err(error) => variables.push_str(&error.to_string()),
                }
            }
        }
        if let Some(target) = self
            .debugger_ui
            .selected
            .and_then(|i| self.debugger_ui.targets.get(i))
            .filter(|_| inspect_current)
        {
            stack.insert_str(
                0,
                &format!(
                    "代码来源：{:?}\n宿主端点：{:?}\n",
                    target.code_source, target.endpoint_source
                ),
            );
        }
        let model = DebuggerModel {
            run: self.debugger_ui.proof.map_or_else(
                || "运行已退休".into(),
                |p| format!("运行 {} · 文本默认隐藏", p.run),
            ),
            targets: self
                .debugger_ui
                .targets
                .iter()
                .filter(|_| inspect_current)
                .map(|t| {
                    format!(
                        "Owner {} / 实例 {} / 调用 {} · {:?}",
                        t.scope.owner.owner, t.scope.instance.instance, t.scope.invocation, t.state
                    )
                })
                .collect(),
            selected: self.debugger_ui.selected,
            status: self.debugger_ui.status.clone(),
            stack,
            variables,
            can_control: self.debugger_ui.pending_install.is_none()
                && self.authorize_debug_access(DebugAccess::Control).is_ok(),
            can_continue: self.debugger_ui.lease.is_some(),
            paused: self
                .debugger_ui
                .lease
                .as_ref()
                .is_some_and(|l| l.core_pause_generation.is_some()),
        };
        if let Some(view) = &self.debugger_ui.view {
            view.sync(&mut self.declarative, &model);
        }
    }
    pub(super) fn handle_debugger_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(intent) = self
            .debugger_ui
            .view
            .as_ref()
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
        if matches!(
            intent,
            DebuggerIntent::StartProject | DebuggerIntent::StartGraph
        ) {
            if self.debugger_ui.start_session
                != self.project_controller.application_session_generation()
            {
                return Err("调试启动来源项目已变化".into());
            }
            return if intent == DebuggerIntent::StartProject {
                self.start_application_run_debug()
            } else {
                self.start_application_graph_debug(
                    self.debugger_ui.start_graph.ok_or("当前没有可试跑作者图")?,
                )
            };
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
            DebuggerIntent::ToggleBreakpoint => {
                let (mut policy, source) = {
                    let shared = self.application_run_ui.shared.borrow();
                    let live = shared.as_ref().ok_or("运行已退休")?;
                    let lease = self.debugger_ui.lease.as_ref().ok_or("请先暂停调用")?;
                    let frame = live
                        .run
                        .session()
                        .debug_frames(
                            lease,
                            ::blueprint::DebugSnapshotLimits {
                                frames: 1,
                                values: 1,
                                bytes: 1024,
                            },
                        )
                        .map_err(|e| e.to_string())?;
                    (
                        live.run
                            .session()
                            .debug_policy(task.instance)
                            .map_err(|e| e.to_string())?,
                        frame.pause.cursor.source,
                    )
                };
                if let Some(index) = policy.breakpoints.iter().position(|point| point == &source) {
                    policy.breakpoints.remove(index);
                } else {
                    policy.breakpoints.push(source);
                }
                self.debug_set_policy_with_proof(proof, task.instance, policy)?;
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
                self.debug_control_with_lease(proof, &lease, command)?;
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
        if self.debugger_ui.view.is_none() && !self.debugger_ui.needs_frame() {
            return false;
        }
        if self.debugger_ui.view.is_some()
            && (self.debugger_ui.start_graph != self.project_controller.blueprint_edit_context()
                || self.debugger_ui.start_session
                    != self.project_controller.application_session_generation())
        {
            if self.mount_runtime_debugger().is_ok() {
                self.sync_runtime_debugger();
            }
        }
        if self.debugger_ui.proof.is_none() {
            if self.application_run_ui.shared.borrow().is_some() {
                if let Err(error) = self.refresh_runtime_debugger(true) {
                    self.debugger_ui.status = error;
                    self.sync_runtime_debugger();
                }
            }
            return self.debugger_ui.needs_frame();
        }
        let result = (|| -> Result<(), String> {
            let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
            if self.debugger_ui.proof != Some(proof) {
                return Err("调试运行已退休".into());
            }
            if self.debugger_ui.needs_frame() {
                if let Err(error) = self.authorize_debug_access(DebugAccess::Control) {
                    self.debugger_ui.status = error;
                    self.sync_runtime_debugger();
                    return Ok(());
                }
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
        self.debugger_ui.needs_frame()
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
    pub(super) fn debug_control_with_lease(
        &mut self,
        proof: DebugHostProof,
        lease: &cell_runtime::DebugTaskLease,
        command: ::blueprint::DebugCommand,
    ) -> Result<Option<cell_runtime::DebugTaskLease>, String> {
        if self.authorize_debug_access(DebugAccess::Control)? != proof
            || lease.host_generation != proof.host_generation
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
            live.run
                .session_mut()
                .debug_control(lease, command, &mut live.host)
                .map_err(|e| e.to_string())?
        };
        self.debugger_ui.proof = Some(proof);
        self.accept_debug_report(report)?;
        Ok(self.debugger_ui.lease.clone())
    }
    pub(super) fn debug_current_lease(&self) -> Option<cell_runtime::DebugTaskLease> {
        self.debugger_ui.lease.clone()
    }
}

impl CellEditor {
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
