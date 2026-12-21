//! 蓝图会话投影、游标推进、内容/几何回执与失效回收逻辑。

use super::*;

impl ProjectController {
    pub(crate) fn blueprint_declaration_semantics_current(&self) -> bool {
        {
            self.blueprint_snapshot().is_some()
        }
    }
    pub(crate) fn request_blueprint_declaration_read(&mut self) {
        self.clear_blueprint_snapshot_qualification();
        self.authoring.blueprint_author.attempted = None;
        self.authoring.blueprint_author.error = Some("正在从当前作品读取声明与函数正文…".into());
    }









    pub(in crate::project_controller) fn retire_blueprint_projection(&mut self) {
        self.clear_blueprint_snapshot_qualification();
        self.authoring.blueprint_author.attempted = None;
        self.authoring.blueprint_author.snapshot = None;
    }

    /// A second click may recover an exhausted discovery but must not restart
    /// an in-flight read, a submitted write or a qualified, editable graph.
    pub(crate) fn retry_effect_blueprint_open(&mut self) -> bool {
        let Some((asset, EditorKind::Effect)) = self.active_document() else {
            return false;
        };
        if self.blueprint_edit_context().is_some()
            || self.blueprint_author_admission_pending()
            || self.session_save_pending()
        {
            return false;
        }
        // A removed/restored attachment may have a different definition ID.
        // A failed selection cannot be reused as the canonical discovery key.
        if let Some(project) = self.current_project_id() {
            self.authoring.blueprint_author
                .graph_targets
                .remove(&(project, asset));
        }
        self.open_owned_blueprint_graph();
        true
    }

    /// Retire only an unsent initialization intent. Never cancel a submitted
    /// author command or create a new one from a passive view refresh.
    pub(crate) fn cancel_effect_blueprint_discovery(&mut self) {
        if let Some((project, (asset, EditorKind::Effect))) =
            self.current_project_id().zip(self.active_document())
            && self.authoring.blueprint_author.initialize_owner_graph == Some((project, asset))
        {
            self.authoring.blueprint_author.initialize_owner_graph = None;
        }
    }

    /// An explicit Logic transition may initialize an owner once, after discovery.
    /// Passive projection refreshes do not grant that intent.
    pub fn open_owned_blueprint_graph(&mut self) {
        self.request_owned_blueprint_graph();
        let Some((
            project,
            (asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect),
        )) = self.current_project_id().zip(self.active_document())
        else {
            return;
        };
        if self.blueprint_snapshot().is_none() || self.authoring.blueprint_author.error.is_some() {
            self.authoring.blueprint_author.initialize_owner_graph = Some((project, asset));
            self.authoring.blueprint_author.attempted = None;
        }
    }

    /// View-only request to discover the canonical graph from the complete owner body.
    /// Prefab reads its definition asset, never a projected Scene instance.
    pub fn request_owned_blueprint_graph(&mut self) {
        if let Some((
            project,
            (asset, EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect),
        )) = self.current_project_id().zip(self.active_document())
        {
            self.authoring.blueprint_author
                .owner_graph_requested
                .insert((project, asset));
        }
    }
}
