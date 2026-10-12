//! Private runtime inspection is a separate Host capability from public observation.
//! It rechecks the current principal and the frozen source closure on every use.
use super::debugger::{DebugAccess, DebugHostProof};
use super::*;
use std::collections::BTreeSet;

impl CellEditor {
    /// Metadata only: a Function receipt may wait behind an earlier target Owner
    /// FIFO item. Reading it never advances that predecessor.
    pub(super) fn debug_waiting_status(
        &self,
        scope: ::blueprint::InvocationScope,
    ) -> Option<&'static str> {
        self.authorize_debug_access(DebugAccess::Inspect).ok()?;
        let shared = self.application_run_ui.shared.borrow();
        let session = shared.as_ref()?.run.session();
        let lease = session
            .debug_selection()
            .filter(|lease| lease.scope == scope)?;
        let wait = session.debug_wait(&lease).ok()??;
        let cell_runtime::DebugWaitKind::HostTask { ticket } = wait.kind else {
            return None;
        };
        let relation = session
            .observe_public_calls()
            .into_iter()
            .find(|call| call.caller == lease.scope && call.ticket == ticket)?;
        match relation.kind {
            blueprint_editor::InterfaceKind::Function => {
                Some("当前 Function 正在等待目标 Owner 的同步队列／返回；运行仍暂停。")
            }
            blueprint_editor::InterfaceKind::Task => {
                Some("当前调用正在等待独立 Task 的异步回执；运行仍暂停。")
            }
            _ => None,
        }
    }
    pub(super) fn application_debug_host_generation(&self) -> u64 {
        self.application_run_ui.next_sequence
    }

    pub(super) fn authorize_debug_access(
        &self,
        access: DebugAccess,
    ) -> Result<DebugHostProof, String> {
        // GUI requests come from the explicit debugger intent. Native agent
        // requests additionally pass the existing explicit automation grant.
        if matches!(access, DebugAccess::Control)
            && self.current_live_gate() != super::application_run::AuthorStartGate::Ready
        {
            return Err("请先确认或取消作者编辑并等待确切回执，再调试运行".into());
        }
        if self.project_controller.has_pending_author_operation() {
            return Err("作者操作正在执行，请等待确切回执".into());
        }
        let generation = self.project_controller.application_session_generation();
        if self.application_run_ui.bound_session_generation != Some(generation) {
            return Err("调试会话的项目来源已退休".into());
        }
        let (session, revision, _) = self.project_controller.application_run_source()?;
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref().ok_or("没有已安装的应用运行")?;
        let input = live.run.frozen_input();
        if session.manifest().project_id != input.project || !live.authorized {
            return Err("调试运行的来源身份或授权已失效".into());
        }
        let assets = input
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if assets.is_empty() || assets.len() > 4096 {
            return Err("调试授权来源闭包超出预算".into());
        }
        session
            .authorize_asset_views(input.project, &assets, revision)
            .map_err(|error| error.to_string())?;
        Ok(DebugHostProof {
            run: live.run.observe().run,
            session_generation: generation,
            host_generation: self.application_debug_host_generation(),
        })
    }

    pub(super) fn with_application_debug_install(
        &mut self,
        permit: cell_runtime::DebugInstallPermit,
    ) -> Result<(), String> {
        let proof = self.authorize_debug_access(DebugAccess::Control)?;
        if permit.lease().scope.run != proof.run
            || permit.lease().host_generation != proof.host_generation
        {
            return Err("调试安装许可来自旧运行或旧宿主代际".into());
        }
        let identity = permit.identity().clone();
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().ok_or("调试运行已退休")?;
        live.run
            .session_mut()
            .with_debug_install(permit, |session| {
                live.host
                    .pump_debug_install(session, &identity)
                    .map_err(cell_runtime::RuntimeError::host_failure)
            })
            .map_err(|error| error.to_string())
    }

    /// Probe a move-only permit without consuming it while asynchronous source
    /// preparation is pending. A definite failed plan is ready for rejection.
    pub(super) fn application_debug_install_ready(
        &self,
        permit: &cell_runtime::DebugInstallPermit,
    ) -> Result<bool, String> {
        let proof = self.authorize_debug_access(DebugAccess::Control)?;
        if permit.lease().scope.run != proof.run
            || permit.lease().host_generation != proof.host_generation
        {
            return Err("调试安装许可来自旧运行或旧宿主代际".into());
        }
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref().ok_or("调试运行已退休")?;
        live.host
            .debug_install_ready(live.run.session(), permit.identity())
    }
}
