//! Saved runtime publication and session-bound delivery, separate from resource exchange.
use super::*;

impl ProjectController {
    pub(crate) fn export_saved_run_package(
        &mut self,
        target: cell_blueprint_function::LibraryTarget,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation()
            || self.has_pending_publication()
            || self.package_export.is_some()
            || self.runtime_export.is_some()
        {
            return outcome("项目操作正在进行，请稍后发布已保存项目");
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
                let result = publish_runtime_main(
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
    pub(crate) fn take_runtime_export(&mut self) -> Option<Vec<u8>> {
        let (project, session, bytes) = self.runtime_export.take()?;
        (self.current_project_id() == Some(project)
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session)))
        .then_some(bytes)
    }
}

pub(super) async fn publish_runtime_main(
    session: &dyn ProjectSessionPort,
    revision: cell_project::ProjectRevision,
    target: cell_blueprint_function::LibraryTarget,
    specs: &[blueprint::HostOperationSpec],
    context: OperationContext,
) -> Result<cell_publish::build::RuntimePublication, String> {
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry).map_err(|e| e.to_string())?;
    cell_publish::build::publish_saved_main(
        session,
        revision,
        cell_publish::build::PublishOptions {
            title: session.manifest().name.clone(),
            target_profile: match target {
                cell_blueprint_function::LibraryTarget::Native => "native.raster",
                cell_blueprint_function::LibraryTarget::Web => "web.raster",
            }
            .into(),
            target,
            host_specs: specs,
            contracts: crate::run_release::publication_contracts(),
            validate_ui: &|data| {
                cell_ui_eui::lowering::validate_public_slots(
                    &data.nodes,
                    &data.public_slots,
                    &registry,
                )
                .map_err(|error| error.to_string())?;
                cell_ui_eui::lowering::UiTree {
                    root: data.root,
                    nodes: &data.nodes,
                    title: "",
                    stylesheet: &data.stylesheet,
                }
                .validate(&registry, Default::default())
                .map_err(|error| error.to_string())
            },
            limits: Default::default(),
        },
        context,
    )
    .await
}
