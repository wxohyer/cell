//! Static saved publication uses the existing resource-package file handoff.
use super::*;

impl ProjectController {
    pub(crate) fn export_saved_run_package(
        &mut self,
        target: cell_blueprint_function::LibraryTarget,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation()
            || self.has_pending_publication()
            || self.package_export.is_some()
        {
            return outcome("项目操作正在进行，请稍后导出已保存运行包");
        }
        let Some(session) = self.session.clone() else {
            return outcome("请先打开项目");
        };
        let project = session.manifest().project_id;
        let revision = match session.current_explorer_snapshot() {
            Ok(snapshot) => cell_project::ProjectRevision::new(snapshot.generation),
            Err(error) => return scene_port_outcome(error),
        };
        self.dispatch_task(
            move || async move {
                let specs = blueprint::builtin_operation_specs();
                let result = crate::run_release::publish_saved_main(
                    session.as_ref(),
                    revision,
                    target,
                    &specs,
                    OperationContext::default(),
                )
                .await;
                ProjectTaskEvent::SavedRunExported {
                    project,
                    session,
                    result,
                }
            },
            "正在核验已保存的主入口、函数实现与完整依赖…".into(),
        )
    }
}
