//! Read-only Blueprint projections loaded through the project author-document boundary.
use super::*;
use cell_project::{ProjectAuthorDocumentRequest, ProjectRevision};
use editor::{BlueprintEditor, BlueprintProjectAdapter, NodeId};

pub struct BlueprintAuthorSnapshot {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document: Arc<BlueprintEditor>,
    pub dirty: bool,
}
#[derive(Default)]
pub(super) struct BlueprintControllerState {
    snapshot: Option<Arc<BlueprintAuthorSnapshot>>,
    selected: Option<NodeId>,
    attempted: Option<(ProjectId, AssetId, u64)>,
    error: Option<String>,
}
pub(super) struct BlueprintTaskEvent {
    key: (ProjectId, AssetId, u64),
    result: Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError>,
}
impl ProjectController {
    fn blueprint_key(&self) -> Option<(ProjectId, AssetId, u64)> {
        let (asset, kind) = self.active_document()?;
        if kind != EditorKind::Blueprint {
            return None;
        }
        Some((
            self.current_project_id()?,
            asset,
            self.document_revision?.value(),
        ))
    }
    pub fn blueprint_snapshot(&self) -> Option<&BlueprintAuthorSnapshot> {
        let key = self.blueprint_key()?;
        self.blueprint_author
            .snapshot
            .as_deref()
            .filter(|s| (s.project, s.asset, s.project_revision.value()) == key)
    }
    pub fn blueprint_selected_node(&self) -> Option<NodeId> {
        self.blueprint_snapshot()
            .and(self.blueprint_author.selected)
    }
    pub fn blueprint_select_node(&mut self, node: Option<NodeId>) -> ProjectControllerOutcome {
        if node.is_some_and(|id| {
            !self
                .blueprint_snapshot()
                .is_some_and(|s| s.document.node(id).is_some())
        }) {
            return outcome("蓝图节点已不可用");
        }
        self.blueprint_author.selected = node;
        outcome("已选择蓝图节点")
    }
    pub fn blueprint_status(&self) -> String {
        if self.blueprint_key().is_none() {
            return "从 Projects 打开 Blueprint 资源".into();
        }
        if self.blueprint_author.attempted == self.blueprint_key() {
            if let Some(error) = &self.blueprint_author.error {
                return error.clone();
            }
        }
        match self.blueprint_snapshot() {
            Some(s) => format!(
                "{} 个节点 · {} 条连接{}",
                s.document.nodes.len(),
                s.document.connections.len(),
                if s.dirty { " · 未保存" } else { "" }
            ),
            None => "正在读取 Blueprint…".into(),
        }
    }
    pub(super) fn start_blueprint_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        let key = self.blueprint_key()?;
        if self.tasks.is_pending() || self.blueprint_author.attempted == Some(key) {
            return None;
        }
        let session = self.session.as_ref()?.clone();
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.error = None;
        self.blueprint_author.selected = None;
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let author = session
                        .read_author_document(
                            ProjectAuthorDocumentRequest {
                                project: key.0,
                                asset: key.1,
                                expected_project_revision: ProjectRevision::new(key.2),
                                max_bytes: 8 * 1024 * 1024,
                            },
                            OperationContext::default(),
                        )
                        .await?;
                    let fail = |message: String| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::InvalidRequest,
                            "Blueprint display",
                            message,
                        )
                    };
                    if author.project != key.0
                        || author.asset != key.1
                        || author.project_revision.value() != key.2
                        || author.document.domain != "cell.blueprint"
                    {
                        return Err(fail("Blueprint 作者文档身份不一致".into()));
                    }
                    let document = BlueprintProjectAdapter::new()
                        .decode(&author.document.bytes)
                        .map_err(|e| fail(e.to_string()))?;
                    if document.nodes.len() > 4096 || document.connections.len() > 16384 {
                        return Err(fail("Blueprint 超出当前显示预算".into()));
                    }
                    Ok(Arc::new(BlueprintAuthorSnapshot {
                        project: key.0,
                        asset: key.1,
                        project_revision: author.project_revision,
                        document: Arc::new(document),
                        dirty: author.document.dirty,
                    }))
                }
                .await;
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent { key, result })
            },
            "正在读取 Blueprint…".into(),
        );
        if result.error_code.is_some() {
            self.blueprint_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(super) fn apply_blueprint_event(
        &mut self,
        event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        if self.blueprint_key() != Some(event.key) {
            // A tab/project change invalidates the old in-flight document.
            self.blueprint_author.attempted = None;
            return outcome("蓝图文档已切换");
        }
        match event.result {
            Ok(snapshot) => {
                self.blueprint_author.snapshot = Some(snapshot);
                self.blueprint_author.error = None;
            }
            Err(error) => {
                self.blueprint_author.snapshot = None;
                self.blueprint_author.error = Some(error.to_string());
            }
        }
        outcome(self.blueprint_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn completion_after_document_close_does_not_install_old_snapshot() {
        let mut controller = ProjectController::new();
        controller.active_document = None;
        let project: ProjectId = cell_id::SystemIdGenerator.generate();
        let asset: AssetId = cell_id::SystemIdGenerator.generate();
        let key = (project, asset, 4);
        controller.blueprint_author.attempted = Some(key);
        controller.apply_blueprint_event(BlueprintTaskEvent {
            key,
            result: Ok(Arc::new(BlueprintAuthorSnapshot {
                project,
                asset,
                project_revision: ProjectRevision::new(4),
                document: Arc::new(BlueprintEditor::new()),
                dirty: false,
            })),
        });
        assert!(controller.blueprint_author.snapshot.is_none());
        assert!(controller.blueprint_author.attempted.is_none());
    }
    #[test]
    fn unknown_node_cannot_become_active_selection_without_loaded_document() {
        let mut controller = ProjectController::new();
        controller.active_document = None;
        let node: NodeId = cell_id::SystemIdGenerator.generate();
        controller.blueprint_select_node(Some(node));
        assert_eq!(controller.blueprint_author.selected, None);
    }
}
