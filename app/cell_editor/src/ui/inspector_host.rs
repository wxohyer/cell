//! 工作台属性页的挂载和路由。各前端从当前文档取得上下文，自行管理属性行及编辑草稿。
use super::InspectorOwner;
use crate::project_controller::ProjectController;
use asset_preview::material_inspector::MaterialDefinitionInspector;
use blueprint_editor_frontend::{
    blueprint_surface::BlueprintViews, inspector::BlueprintNodeInspector,
};
use eui::{BuildOutput, DeclarativeError, DeclarativeUi, UiValue};
use ui_editor_frontend::{UiAuthorViews, inspector::UiWidgetInspector};

pub(super) struct InspectorHost {
    pub(super) blueprint: BlueprintNodeInspector,
    pub(super) ui: UiWidgetInspector,
    pub(super) material: MaterialDefinitionInspector,
    blueprint_owner: Option<(db::ProjectId, db::AssetId)>,
}

impl InspectorHost {
    pub(super) fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        Ok(Self {
            blueprint: BlueprintNodeInspector::new(output)?,
            ui: UiWidgetInspector::new(output)?,
            material: MaterialDefinitionInspector::new(output)?,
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
        // 读取后展示值可能相同。只有内容、布局或挂载变化才需要宿主刷新。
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

impl super::CellEditor {
    /// 折叠记忆变化时写入全局偏好（load-modify-save，不覆盖其他设置）。
    pub(super) fn persist_inspector_collapse_memory(&mut self) {
        let text = self.inspector_host.ui.collapse_memory_text();
        if text == self.global_settings.preferences.inspector_collapse_memory {
            return;
        }
        let result =
            crate::global_preferences::GlobalPreferences::load().and_then(|mut preferences| {
                preferences.inspector_collapse_memory = text.clone();
                preferences.save()?;
                Ok(preferences)
            });
        match result {
            Ok(preferences) => {
                self.global_settings.preferences.inspector_collapse_memory =
                    preferences.inspector_collapse_memory;
            }
            Err(error) => {
                // 失败只提示一次量级：保留内存态，下帧文本仍不同会重试；
                // 为避免每帧刷状态栏，仅在状态栏为空时提示。
                log::warn!("属性面板折叠偏好保存失败：{error}");
                self.global_settings.preferences.inspector_collapse_memory = text;
            }
        }
    }

    pub(super) fn blueprint_inspector_active(&self) -> bool {
        self.inspector_owner == InspectorOwner::Editor && self.author_surface_is_blueprint()
    }

    pub(super) fn sync_blueprint_inspector_group_interaction(&mut self) -> bool {
        self.blueprint_inspector_active()
            && self.inspector_host.blueprint.sync_group_interaction(
                self.declarative.runtime_mut().scene_mut(),
                &self.blueprint_views,
            )
    }

    pub(super) fn sync_scene_inspector(&mut self) {
        let visible = self.inspector_owner == InspectorOwner::Editor
            && !self.author_surface_is_blueprint()
            && self.project_controller.active_scene_asset().is_some();
        let viewport_transform = self.editor_documents.scene_visual_transform();
        let gizmo_hint = self.editor_documents.scene_gizmo_hint();
        self.scene_ui.sync(
            &mut self.declarative,
            &self.project_controller,
            visible,
            self.preview_error.as_deref(),
            viewport_transform,
            gizmo_hint.as_deref(),
        );
        let hint =
            UiValue::Text(gizmo_hint.unwrap_or_else(|| "松开提交 · Enter 确认 · Esc 取消".into()));
        if self.declarative.view_model().get("scene.transform-hint") != Some(&hint) {
            self.declarative
                .view_model_mut()
                .insert("scene.transform-hint".into(), hint);
        }
    }

    /// Reveal covered properties only for a qualified, explicit author selection.
    /// Projection refreshes and debug source navigation never call this path.
    pub(super) fn select_blueprint_nodes_from_ui(
        &mut self,
        nodes: Vec<blueprint_editor::NodeId>,
        primary: Option<blueprint_editor::NodeId>,
    ) {
        self.inspector_owner = InspectorOwner::Editor;
        let reveal = !nodes.is_empty()
            && self.author_surface_is_blueprint()
            && self
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    nodes
                        .iter()
                        .all(|node| snapshot.document.node(*node).is_some())
                });
        let outcome = self
            .project_controller
            .blueprint_select_nodes(nodes, primary);
        let reveal = reveal
            && outcome.error_code.is_none()
            && self.project_controller.blueprint_selected_node().is_some();
        self.apply_project_outcome(outcome);
        if self.particle_scope_asset().is_some()
            && self.blueprint_views.selected_binding_id().is_some()
        {
            self.sync_particle_workbench();
            return;
        }
        if !reveal || !self.author_surface_is_blueprint() {
            return;
        }
        self.show_blueprint_sidebar_view("properties");
    }

    pub(super) fn select_inspector_tab(&mut self) {
        use crate::editor_registry::EditorKind;
        let key = if self.audio_asset_version().is_some() {
            "audio-asset"
        } else if self.inspector_owner != InspectorOwner::Editor {
            "other"
        } else if self.author_surface_is_blueprint() {
            "blueprint"
        } else {
            match self
                .project_controller
                .active_document()
                .map(|(_, kind)| kind)
            {
                Some(EditorKind::Material) => "material",
                Some(EditorKind::RenderRecipe) => "render-recipe",
                Some(EditorKind::Ui) if self.project_controller.ui_editor_active() => "ui",
                Some(EditorKind::Scene | EditorKind::Prefab)
                    if self.project_controller.active_scene_asset().is_some() =>
                {
                    "scene"
                }
                _ => "other",
            }
        };
        let Some(id) = self.declarative.output().id("scene-properties-tabs") else {
            return;
        };
        let scene = self.declarative.runtime_mut().scene_mut();
        let selected = scene.with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<eui::TabView>()
                .unwrap()
                .active_key()
                == Some(key)
        });
        if selected == Some(false) {
            scene.with_widget_mut(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(key)
            });
        }
    }
}
