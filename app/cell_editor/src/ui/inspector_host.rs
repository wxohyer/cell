//! Mount the domain inspectors and supply their active document contexts.
use crate::project_controller::ProjectController;
use blueprint_editor_frontend::{
    blueprint_surface::BlueprintViews, inspector::BlueprintNodeInspector,
};
use eui::{BuildOutput, DeclarativeError, DeclarativeUi};
use ui_editor_frontend::{UiAuthorViews, inspector::UiWidgetInspector};

pub(super) struct InspectorHost {
    pub(super) blueprint: BlueprintNodeInspector,
    pub(super) ui: UiWidgetInspector,
    blueprint_owner: Option<(db::ProjectId, db::AssetId)>,
}
impl InspectorHost {
    pub(super) fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        Ok(Self {
            blueprint: BlueprintNodeInspector::new(output)?,
            ui: UiWidgetInspector::new(output)?,
            blueprint_owner: None,
        })
    }
    pub(super) fn sync_ui(
        &mut self,
        ui: &mut DeclarativeUi,
        project: &ProjectController,
        views: &UiAuthorViews,
    ) -> Result<bool, DeclarativeError> {
        let owner = project.current_project_id().zip(project.active_ui_asset());
        self.ui
            .set_author_project_context(project.ui_snapshot().map(|s| s.project_revision));
        let before = self.ui.work();
        self.ui.sync(ui, views, owner)?;
        let after = self.ui.work();
        Ok(before.writes != after.writes
            || before.layouts != after.layouts
            || before.mounted != after.mounted
            || before.removed != after.removed)
    }
    pub(super) fn sync_blueprint(
        &mut self,
        ui: &mut DeclarativeUi,
        project: &mut ProjectController,
        active: Option<BlueprintViews>,
        views: &mut BlueprintViews,
    ) -> Result<(), DeclarativeError> {
        if let Some(active) = active {
            active.set_operation_availability(project.blueprint_operation_availability());
            if let Some(hierarchy) = ui.output().id("blueprint-hierarchy") {
                active.rebind_sidebars(ui.runtime_mut().scene_mut(), &[hierarchy]);
            }
            *views = active;
            self.blueprint_owner = project
                .current_project_id()
                .zip(project.active_document().map(|(asset, _)| asset));
        } else if self.blueprint_owner.is_some_and(|(id, asset)| {
            project.current_project_id() != Some(id)
                || project
                    .document_catalog()
                    .is_ok_and(|entries| !entries.iter().any(|(id, _, _)| *id == asset))
        }) {
            views.sync(None, None, "从 Projects 打开 Blueprint 资源".into());
            self.blueprint_owner = None;
        }
        self.blueprint.sync(ui, views)
    }
}
