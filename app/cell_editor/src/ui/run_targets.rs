//! Explicit execution targets. These intents never rewrite main or publish author state.
use super::*;
use crate::blueprint_actions::BlueprintEditContext;
use ui_editor_frontend::author_view::{UiAuthorMode, UiAuthorSurface};
impl CellEditor {
    pub(super) fn current_graph_trial(&self) -> Option<(BlueprintEditContext, u64)> {
        let current = self.project_controller.blueprint_edit_context()?;
        self.application_graph_target().filter(|(frozen, _)| {
            current.project == frozen.project
                && current.asset == frozen.asset
                && current.graph == frozen.graph
        })
    }
    pub(super) fn explicit_run_start_guard(&self) -> Result<(), String> {
        if !self.editor_area_visible() {
            return Err("请先显示当前资源的编辑区".into());
        }

        if self.project_settings.blocks_author_action() {
            return Err("请先完成或关闭项目设置".into());
        }
        match self.author_start_gate() {
            super::application_run::AuthorStartGate::Ready => {}
            super::application_run::AuthorStartGate::DraftActive => {
                return Err("请先确认或取消当前编辑，再启动运行".into());
            }
            super::application_run::AuthorStartGate::Pending => {
                return Err("请等待作者操作的确切回执，再启动运行".into());
            }
        }
        if self.application_run_ui.running() || self.application_run_ui.tasks.is_pending() {
            return Err("请先终止当前项目运行或图试跑".into());
        }
        Ok(())
    }
    pub(super) fn try_current_graph(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        if !self.author_surface_is_blueprint() {
            return Err("请先打开要试跑的逻辑图".into());
        }
        let context = self
            .project_controller
            .blueprint_edit_context()
            .ok_or("当前逻辑图尚未就绪")?;
        self.start_application_graph(context)
    }
    pub(super) fn test_current_ui(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        let (_, asset, kind, ..) = self
            .editor_documents
            .titlebar_document_with_auxiliary(&self.declarative, None)
            .ok_or("请先打开要测试的界面")?;
        if kind != EditorKind::Ui
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return Err("测试当前界面只适用于当前UI资源".into());
        }
        self.start_application_ui_test(asset)
    }
    pub(super) fn stop_current_graph_trial(&mut self) -> Result<(), String> {
        self.current_graph_trial()
            .ok_or("当前图没有正在进行的试跑")?;
        self.stop_application_run();
        Ok(())
    }
    pub(super) fn preview_current_resource(&mut self) -> Result<(), String> {
        self.explicit_run_start_guard()?;
        let (project, asset, kind, ..) = self
            .editor_documents
            .active_titlebar_document(&self.declarative)
            .ok_or("请先打开要预览的资源")?;
        if self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return Err("资源预览目标已经改变".into());
        }
        match kind {
            EditorKind::Ui => {
                if self.ui_author_surface() != Some(UiAuthorSurface::Layout) {
                    self.set_ui_author_surface(UiAuthorSurface::Layout)?;
                }
                let views = self
                    .editor_documents
                    .active_ui_views()
                    .ok_or("界面资源视图已关闭")?;
                views.activate_titlebar_mode(UiAuthorMode::Preview);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                self.sync_editor_titlebar();
                Ok(())
            }
            EditorKind::Scene => self.start_scene_behavior_preview(asset),
            EditorKind::Prefab => self.set_spatial_author_surface(
                crate::spatial_author_document::SceneAuthorSurface::Layout,
            ),
            _ => Err("此资源没有独立预览，请使用试跑当前图".into()),
        }
    }
    pub(super) fn handle_explicit_run_command(
        &mut self,
        command: CellEditorCommand,
    ) -> Option<Result<(), String>> {
        match command {
            CellEditorCommand::TestCurrentUi => Some(self.test_current_ui()),
            CellEditorCommand::PreviewCurrentResource => Some(self.preview_current_resource()),
            CellEditorCommand::TryCurrentGraph => Some(self.try_current_graph()),
            _ => None,
        }
    }
    pub(super) fn explicit_run_command_enabled(&self, command: CellEditorCommand) -> Option<bool> {
        self.explicit_run_command_enabled_with_gate(command, &std::cell::OnceCell::new())
    }

    /// A menu projection may share this read-only gate for one synchronous pass.
    /// Actual execution still rechecks `explicit_run_start_guard` at action time.
    pub(super) fn explicit_run_command_enabled_with_gate(
        &self,
        command: CellEditorCommand,
        ready: &std::cell::OnceCell<bool>,
    ) -> Option<bool> {
        let applicable = match command {
            CellEditorCommand::TestCurrentUi => self
                .project_controller
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Ui),
            CellEditorCommand::PreviewCurrentResource => matches!(
                self.project_controller.active_document(),
                Some((_, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab))
            ),
            CellEditorCommand::TryCurrentGraph => {
                self.author_surface_is_blueprint()
                    && self.project_controller.blueprint_edit_context().is_some()
            }
            _ => return None,
        };
        Some(applicable && *ready.get_or_init(|| self.explicit_run_start_guard().is_ok()))
    }
}
