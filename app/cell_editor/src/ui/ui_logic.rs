//! Author surface navigation for one UI resource. No Project command is issued here.
use super::*;
use ui_editor_frontend::author_view::UiAuthorSurface;

impl CellEditor {
    // A previously submitted graph scalar can be accepted after Layout was
    // activated. Use the same current-surface check for navigation and late
    // receipts, so the deferred host image resumes once in either ordering.
    pub(super) fn resume_active_ui_projection(&mut self) {
        if self.ui_author_surface() == Some(UiAuthorSurface::Layout)
            && let Some(outcome) = self.project_controller.resume_deferred_ui_projection()
        {
            self.apply_project_outcome(outcome);
        }
    }

    pub(super) fn ui_author_surface(&self) -> Option<UiAuthorSurface> {
        if self.project_controller.active_document()?.1 != EditorKind::Ui {
            return None;
        }
        Some(self.editor_documents.active_ui_views()?.surface())
    }

    pub(super) fn author_surface_is_blueprint(&self) -> bool {
        self.project_controller
            .active_document()
            .is_some_and(|(_, kind)| {
                kind == EditorKind::Blueprint
                    || (kind == EditorKind::Ui
                        && self.ui_author_surface() == Some(UiAuthorSurface::Logic))
                    || (matches!(
                        kind,
                        EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                    ) && self.editor_documents.spatial_author_surface()
                        == Some(crate::spatial_author_document::SceneAuthorSurface::Logic))
            })
    }

    pub(super) fn set_ui_author_surface(&mut self, surface: UiAuthorSurface) -> Result<(), String> {
        let (project, asset, kind, ..) = self
            .editor_documents
            .titlebar_document_with_auxiliary(&self.declarative, None)
            .ok_or("当前活动文档组已改变")?;
        if kind != EditorKind::Ui
            || self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, EditorKind::Ui))
        {
            return Err("UI 作者目标已改变，请重新操作".into());
        }
        let current = self.ui_author_surface().ok_or("当前没有 UI 作者文档")?;
        if current == surface {
            return Ok(());
        }
        if self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .any(|owner| owner != self.ids.ui_test_layer)
        {
            return Err("请先关闭当前弹层再切换作者表面".into());
        }
        let views = self
            .editor_documents
            .active_ui_views()
            .ok_or("UI 作者视图已失效")?;
        // Restore local buffers and suppress the following blur before moving focus.
        // Submitted requests remain owned by ProjectController and their original views.
        self.inspector_host
            .ui
            .cancel_focused_draft_for_transition(&mut self.declarative, &views);
        if let Some(blueprint) = self.editor_documents.active_blueprint_views() {
            self.inspector_host
                .blueprint
                .cancel_focused_draft(&mut self.declarative, &blueprint);
            blueprint.cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
        }
        views.cancel_canvas_drafts(self.declarative.runtime_mut().scene_mut());
        if !self
            .editor_documents
            .set_ui_author_surface(&mut self.declarative, surface)
        {
            return Err("UI 作者文档已切换，请重新操作".into());
        }
        if surface == UiAuthorSurface::Logic {
            self.project_controller.open_owned_blueprint_graph();
        }
        self.basic_edits.retire_view_offers();
        self.inspector_owner = InspectorOwner::Editor;
        self.refresh_scene_ui();
        self.refresh_author_ui();
        self.refresh_inspector_binding();
        self.show_author_hierarchy(EditorKind::Ui);
        let canvas = if surface == UiAuthorSurface::Logic {
            self.editor_documents
                .active_blueprint_views()
                .and_then(|views| views.canvas_widget_id(self.declarative.runtime().scene()))
        } else {
            views.canvas_widget_id(self.declarative.runtime().scene())
        };
        if let Some(canvas) = canvas {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .request_focus(canvas);
        }
        self.sync_editor_titlebar();
        Ok(())
    }
}
