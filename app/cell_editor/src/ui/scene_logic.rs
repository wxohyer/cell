//! Scene/Prefab face navigation: content projection and author graph share only the owner.
use super::*;
use crate::spatial_author_document::SceneAuthorSurface;
impl CellEditor {
    pub(super) fn set_spatial_author_surface(
        &mut self,
        surface: SceneAuthorSurface,
    ) -> Result<(), String> {
        let (project, asset, kind, ..) = self
            .editor_documents
            .active_titlebar_document(&self.declarative)
            .ok_or("活动文档组已改变")?;
        if !matches!(
            kind,
            EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
        ) || self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return Err("所属 Scene/Prefab/Effect 文档已改变".into());
        }
        let same_surface = self.editor_documents.spatial_author_surface() == Some(surface);
        let effect_logic = kind == EditorKind::Effect && surface == SceneAuthorSurface::Logic;
        if same_surface && !effect_logic {
            return Ok(());
        }
        if self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
        {
            return Err("请先关闭弹层再切换作者表面".into());
        }
        if same_surface {
            // Explicit retry of *discovery*. A new write still needs the real
            // owner's missing-attachment result, not a gray/empty canvas.
            if self.project_controller.retry_effect_blueprint_open() {
                self.refresh_scene_ui();
                self.sync_editor_titlebar();
            }
            return Ok(());
        }
        if effect_logic && self.particle_workbench.has_open_draft() {
            return Err("请先应用或取消粒子属性修改，再打开蓝图".into());
        }
        if let Some(views) = self.editor_documents.active_blueprint_views() {
            self.inspector_host
                .blueprint
                .cancel_focused_draft(&mut self.declarative, &views);
            views.cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        }
        if kind == EditorKind::Scene {
            self.scene_ui.cancel_author_drafts(&mut self.declarative);
        }
        if !self
            .editor_documents
            .set_spatial_author_surface(&mut self.declarative, surface)
        {
            return Err("作者表面已经改变".into());
        }
        if surface == SceneAuthorSurface::Logic {
            self.project_controller.open_owned_blueprint_graph();
        } else if kind == EditorKind::Effect {
            self.project_controller.cancel_effect_blueprint_discovery();
            self.leave_blueprint_sidebar();
        }
        self.basic_edits.retire_view_offers();
        self.inspector_owner = InspectorOwner::Editor;
        self.refresh_scene_ui();
        self.refresh_inspector_binding();
        self.show_hierarchy(if surface == SceneAuthorSurface::Logic {
            EditorKind::Blueprint
        } else {
            kind
        });
        if effect_logic {
            self.show_blueprint_sidebar_view("blueprint-variables");
        }
        let focus = if surface == SceneAuthorSurface::Logic {
            self.editor_documents
                .active_blueprint_views()
                .and_then(|views| views.canvas_widget_id(self.declarative.runtime().scene()))
        } else {
            self.editor_documents
                .active_scene_ids()
                .map(|ids| ids.viewport)
        };
        if let Some(focus) = focus {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(focus);
        }
        self.sync_editor_titlebar();
        Ok(())
    }
}
