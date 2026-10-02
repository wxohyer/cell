//! UI authoring owns transient selection only; all document changes use ProjectSession.
use super::*;
use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocumentRequest, ProjectRevision};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use std::collections::{BTreeMap, BTreeSet};
use ui_editor::{
    UiNodeId,
    author_commands::{UiAuthorCommandPlan, UiAuthorPlanError},
    layout_document::{LayoutBudget, LayoutDocument, StoredSlot},
};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui_clipboard_tests.rs"]
mod clipboard_tests;

#[derive(Clone, Debug)]
pub struct UiAuthorSnapshot {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub document: Option<LayoutDocument>,
    pub dirty: bool,
    pub migration_required: bool,
    #[cfg(feature = "memory-authoring-test")]
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
}
/// Immutable lease for a resource-composition form over the real UI document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiResourceAuthorContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub session_generation: u64,
    pub node: UiNodeId,
    pub edit_cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Default)]
pub(super) struct UiControllerState {
    pub asset: Option<AssetId>,
    selected: Option<UiNodeId>,
    selected_nodes: Vec<UiNodeId>,
    snapshot: Option<Arc<UiAuthorSnapshot>>,
    error: Option<String>,
    generation: Arc<AtomicU64>,
    pub(super) refresh_requested: bool,
    pending: Option<UiRequestKey>,
    select_created: Option<UiCreatedSelection>,
    font_receipt: Option<UiFontReceipt>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) session_edits: bool,
}
struct UiCreatedSelection {
    key: UiRequestKey,
    applied: Option<(ProjectRevision, std::collections::BTreeSet<UiNodeId>)>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct UiRequestKey {
    project: ProjectId,
    asset: AssetId,
    generation: u64,
}
pub(super) enum UiTaskEvent {
    Loaded {
        key: UiRequestKey,
        result: Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>,
    },
    Edited {
        key: UiRequestKey,
        label: String,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionEdited {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
        delivery: Option<Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError>>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionSaved {
        key: UiRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    },
}
fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static UI semantic name")
}
fn failure(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "UI author", message)
}

fn decode_ui_author_snapshot(
    project: ProjectId,
    asset: AssetId,
    project_revision: ProjectRevision,
    document: cell_project::ProjectWorkingCopy,
    #[cfg(feature = "memory-authoring-test")] edit_cursor: Option<cell_project::ProjectEditCursor>,
) -> Result<Arc<UiAuthorSnapshot>, ProjectSessionPortError> {
    if document.domain != "cell.ui" {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "UI 作者文档领域不一致",
        ));
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let schema: serde_json::Value = serde_json::from_slice(&document.bytes)
        .map_err(|error| failure(ProjectSessionErrorCode::InvalidRequest, error.to_string()))?;
    let legacy = schema["schema_version"].as_u64() == Some(2);
    let layout =
        if legacy {
            adapter.decode(&document.bytes).map_err(|error| {
                failure(ProjectSessionErrorCode::InvalidRequest, error.to_string())
            })?;
            None
        } else {
            Some(adapter.decode_layout(&document.bytes).map_err(|error| {
                failure(ProjectSessionErrorCode::InvalidRequest, error.to_string())
            })?)
        };
    Ok(Arc::new(UiAuthorSnapshot {
        project,
        asset,
        project_revision,
        document_revision: document.revision,
        document: layout,
        dirty: document.dirty,
        migration_required: legacy,
        #[cfg(feature = "memory-authoring-test")]
        edit_cursor,
    }))
}

fn added_ui_nodes(changes: &[cell_project::ProjectChange], asset: AssetId) -> BTreeSet<UiNodeId> {
    let mut added = BTreeSet::new();
    for change in changes {
        let cell_project::ProjectChange::Semantic {
            asset: changed_asset,
            diff,
            ..
        } = change
        else {
            continue;
        };
        if *changed_asset != asset {
            continue;
        }
        for change in &diff.changes {
            let cell_semantics::SemanticChange::NodeAdded { node } = change else {
                continue;
            };
            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                &node.reference.identity
            else {
                continue;
            };
            if node.reference.kind.as_str() == "ui.widget"
                && *document == asset.into_raw()
                && let Some(id) = path
                    .as_str()
                    .strip_prefix("ui/widget/")
                    .and_then(|id| id.parse::<UiNodeId>().ok())
                && path.as_str() == format!("ui/widget/{id}")
            {
                added.insert(id);
            }
        }
    }
    added
}
#[cfg(test)]
impl UiControllerState {
    pub(super) fn set_test_snapshot(&mut self, snapshot: UiAuthorSnapshot) {
        self.snapshot = Some(Arc::new(snapshot));
    }
}
impl ProjectController {
    #[cfg(all(feature = "memory-authoring-test", test))]
    pub fn enable_ui_session_edits_for_test(&mut self) {
        self.ui_author.session_edits = true;
        self.invalidate_ui_snapshot();
    }
    pub fn ui_editor_active(&self) -> bool {
        !self.author_surface_suspended && self.active_editor == EditorKind::Ui
    }
    pub fn active_ui_asset(&self) -> Option<AssetId> {
        self.ui_editor_active()
            .then_some(self.ui_author.asset)
            .flatten()
    }
    pub fn ui_snapshot(&self) -> Option<&UiAuthorSnapshot> {
        self.ui_author
            .snapshot
            .as_deref()
            .filter(|s| Some(s.asset) == self.active_ui_asset())
    }
    #[cfg(test)]
    pub(super) fn ui_view_generation_for_test(&self) -> u64 {
        self.ui_author.generation.load(Ordering::Acquire)
    }
    /// Return to a retained UI document after a proven unrelated Blueprint/Scene
    /// author edit. The document revision and retained preview stay unchanged;
    /// only the ProjectSession-verified project baseline advances.
    pub(super) fn try_rebase_retained_ui(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if self.ui_author.pending.is_some()
            || self.ui_author.error.is_some()
            || self.ui_author.refresh_requested
        {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        if snapshot.project_revision == target_revision {
            return snapshot.project == current.project_id && snapshot.asset == asset;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog.assets.get(&asset).is_none_or(|record| {
                record.id != asset || record.kind != AssetKind::Custom("ui".into())
            })
            || changed_assets.iter().any(|changed| {
                catalog.assets.get(changed).is_none_or(|record| {
                    record.id != *changed
                        || !matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                })
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let old_revision = snapshot.project_revision;
        Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"))
            .project_revision = target_revision;
        self.ui_author.font_receipt = self.ui_author.font_receipt.take().and_then(|mut receipt| {
            if receipt.project == current.project_id
                && receipt.asset == asset
                && receipt.project_revision == old_revision
            {
                receipt.project_revision = target_revision;
                Some(receipt)
            } else {
                None
            }
        });
        true
    }
    pub(crate) fn ui_font_receipt(&self) -> Option<&UiFontReceipt> {
        self.ui_author.font_receipt.as_ref()
    }
    pub fn ui_selected_node(&self) -> Option<UiNodeId> {
        self.active_ui_asset().and(self.ui_author.selected)
    }
    pub fn ui_error(&self) -> Option<&str> {
        self.ui_author.error.as_deref()
    }
    pub fn ui_status(&self) -> String {
        if let Some(error) = self.ui_error() {
            return error.into();
        }
        match self.ui_snapshot() {
            Some(s) if s.migration_required => "旧版 UI：请明确迁移到容器布局后编辑".into(),
            Some(s) => format!(
                "UI · Revision {}{}",
                s.project_revision.value(),
                if s.dirty {
                    " · 未保存"
                } else {
                    " · 已保存"
                }
            ),
            None => "请从 Project 打开 UI 资源".into(),
        }
    }
    fn current_ui_snapshot(&self) -> Result<&UiAuthorSnapshot, ProjectControllerOutcome> {
        if self.ui_author.error.is_some() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                self.ui_status(),
            ));
        }
        let s = self.ui_snapshot().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "UI 快照尚未加载")
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if s.project != session.manifest().project_id
            || current.project_id != s.project
            || current.generation != s.project_revision.value()
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 快照已过期，请刷新",
            ));
        }
        Ok(s)
    }
    pub fn ui_clear_selection(&mut self) -> ProjectControllerOutcome {
        if self.author_surface_suspended() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 作者表面当前未激活",
            );
        }
        self.ui_author.selected = None;
        self.ui_author.selected_nodes.clear();
        outcome("已清除 UI 选择")
    }
    pub fn ui_select_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if !snapshot
            .document
            .as_ref()
            .is_some_and(|d| d.nodes.contains_key(&node))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前文档",
            );
        }
        self.ui_author.selected = Some(node);
        self.ui_author.selected_nodes = vec![node];
        outcome("已选择 UI 节点")
    }
    pub fn ui_selected_nodes(&self) -> &[UiNodeId] {
        if self.active_ui_asset().is_some() {
            &self.ui_author.selected_nodes
        } else {
            &[]
        }
    }
    pub fn ui_select_nodes(
        &mut self,
        primary: Option<UiNodeId>,
        mut nodes: Vec<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        nodes.sort();
        nodes.dedup();
        if primary.is_some_and(|id| !nodes.contains(&id))
            || primary.is_none() != nodes.is_empty()
            || !snapshot
                .document
                .as_ref()
                .is_some_and(|doc| nodes.iter().all(|id| doc.nodes.contains_key(id)))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 选择与当前文档不一致",
            );
        }
        self.ui_author.selected = primary;
        self.ui_author.selected_nodes = nodes;
        outcome("已更新 UI 选择")
    }
    #[cfg(test)]
    fn ui_node_reference(&self, node: UiNodeId) -> Option<SemanticValue> {
        Some(SemanticValue::Reference(Box::new(
            SemanticRef::document_path(
                name("ui.widget"),
                self.active_ui_asset()?.into_raw(),
                SemanticPath::new(format!("ui/widget/{node}")).ok()?,
            ),
        )))
    }
    pub fn ui_set_layouts(
        &mut self,
        edits: Vec<(UiNodeId, StoredSlot)>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::layout_set(
            self.active_ui_asset(),
            edits,
        ))
    }
    pub fn ui_delete_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::delete_nodes(
            self.active_ui_asset(),
            nodes,
        ))
    }
    fn ui_apply_plan(
        &mut self,
        plan: Result<UiAuthorCommandPlan, UiAuthorPlanError>,
    ) -> ProjectControllerOutcome {
        match plan {
            Ok(plan) if self.active_ui_asset() == Some(plan.asset) => {
                self.ui_action(plan.operation, Some(plan.target), plan.arguments)
            }
            Ok(_) => scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 命令目标资源已改变",
            ),
            Err(error) => scene_controller_error(error.code, error.message),
        }
    }
    /// Existing handlers navigate without author writes; missing handlers use
    /// the same atomic owner-document behavior command as Agent authoring.
    pub fn ui_ensure_event_handler(
        &mut self,
        intent: &ui_editor_frontend::author_view::UiEventHandlerIntent,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        if snapshot.project != intent.project
            || snapshot.asset != intent.asset
            || snapshot.project_revision != intent.project_revision
            || snapshot.document_revision != intent.revision
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "事件入口的所属资源或原版本已变化",
            );
        }
        let Some(document) = &snapshot.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请先显式迁移 UI 作者格式",
            );
        };
        if document.root != intent.root
            || intent
                .target
                .is_some_and(|target| !document.nodes.contains_key(&target))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "事件入口目标不属于当前界面",
            );
        }
        if intent.action == ui_editor_frontend::author_view::UiEventHandlerAction::Ensure
            && document
                .attachment
                .as_ref()
                .is_some_and(|a| a.inline_definition().is_none())
        {
            return ProjectControllerOutcome {
                status: "读取共享事件来源".into(),
                ..Default::default()
            };
        }
        use ui_editor_frontend::author_view::UiEventHandlerAction;
        if intent.action != UiEventHandlerAction::Ensure {
            let definition = document
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .or_else(|| document.behavior.as_ref().map(|b| &b.definition));
            let Some(definition) = definition else {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    "共享来源的事件属于蓝图库；请打开来源配置，不删除其他实例的处理器",
                );
            };
            let (target, operation, arguments) = match &intent.action {
                UiEventHandlerAction::Unbind => {
                    let Some((_, entry)) = ui_editor::behavior::event_handler_entry(
                        document,
                        &intent.host_event,
                        intent.target,
                    ) else {
                        return scene_controller_error(
                            ProjectSessionErrorCode::InvalidTarget,
                            "事件绑定已变化",
                        );
                    };
                    let slot = document
                        .attachment
                        .as_ref()
                        .map(|a| &a.slot)
                        .or_else(|| document.behavior.as_ref().map(|b| &b.slot))
                        .unwrap();
                    let handler = definition
                        .handlers
                        .iter()
                        .find(|h| {
                            h.entry == entry
                                && h.host_event == intent.host_event
                                && match (h.target, intent.target) {
                                    (None, None) => true,
                                    (Some(binding), Some(node)) => slot
                                        .targets
                                        .get(&binding)
                                        .is_some_and(|target| target.node() == node),
                                    _ => false,
                                }
                        })
                        .unwrap();
                    (
                        blueprint_editor::behavior::member_ref(
                            intent.asset.into_raw(),
                            definition.id,
                            "handlers",
                            handler.id,
                        ),
                        "behavior.handler_remove",
                        BTreeMap::new(),
                    )
                }
                UiEventHandlerAction::Bind(handler)
                | UiEventHandlerAction::BindEntry { event: handler, .. } => {
                    let mut args = BTreeMap::from([
                        (
                            name("behavior.host_event"),
                            SemanticValue::Text(intent.host_event.clone()),
                        ),
                        (
                            name("behavior.handler"),
                            SemanticValue::Reference(Box::new(handler.clone())),
                        ),
                    ]);
                    if let UiEventHandlerAction::BindEntry { event, entry } = &intent.action {
                        args.remove(&name("behavior.handler"));
                        args.insert(
                            name("behavior.event"),
                            SemanticValue::Reference(Box::new(event.clone())),
                        );
                        args.insert(
                            name("behavior.entry"),
                            SemanticValue::Reference(Box::new(entry.clone())),
                        );
                    }
                    if let Some(node) = intent.target {
                        args.insert(
                            name("behavior.target"),
                            SemanticValue::Reference(Box::new(SemanticRef::document_path(
                                name("ui.widget"),
                                intent.asset.into_raw(),
                                SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
                            ))),
                        );
                    }
                    (
                        blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                        "behavior.event_handler_bind",
                        args,
                    )
                }
                UiEventHandlerAction::Ensure => unreachable!(),
            };
            return self.execute_ui_command(
                ProjectCommand::ApplySemanticAction {
                    asset: intent.asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target,
                        operation: name(operation),
                        arguments,
                        expected_revision: Some(intent.revision),
                        dry_run: false,
                    },
                },
                "修改 UI 事件绑定",
            );
        }
        if ui_editor::behavior::event_handler_graph(document, &intent.host_event, intent.target)
            .is_some()
        {
            return ProjectControllerOutcome {
                status: "打开已有事件处理逻辑".into(),
                ..Default::default()
            };
        }
        let mut arguments = BTreeMap::from([
            (
                name("behavior.host_event"),
                SemanticValue::Text(intent.host_event.clone()),
            ),
            (name("behavior.event_outputs"), SemanticValue::Bool(true)),
        ]);
        if let Some(target) = intent.target {
            if let Some(widget) = document.nodes.get(&target) {
                let label = match intent.host_event.as_str() {
                    "ui.activate" => "点击 Click",
                    "ui.value_changed" => "值变化 ValueChanged",
                    "ui.submitted" => "提交 Submitted",
                    _ => intent.host_event.as_str(),
                };
                let default_name = format!("{}-{}", widget.tag.to_ascii_lowercase(), widget.id);
                let widget_name = if widget.name == default_name {
                    &widget.tag
                } else {
                    &widget.name
                };
                arguments.insert(
                    name("behavior.name"),
                    SemanticValue::Text(format!("{label} ({widget_name})")),
                );
            }
            arguments.insert(
                name("behavior.target"),
                SemanticValue::Reference(Box::new(SemanticRef::document_path(
                    name("ui.widget"),
                    intent.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{target}")).expect("UI widget path"),
                ))),
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: intent.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::behavior_owner_ref(intent.asset.into_raw()),
                operation: name("behavior.event_handler_ensure"),
                arguments,
                expected_revision: Some(intent.revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "创建 UI 事件处理逻辑")
    }
    pub(crate) fn ui_resource_author_context(&self) -> Option<UiResourceAuthorContext> {
        self.ui_resource_author_context_result().ok().flatten()
    }
    pub(crate) fn ui_resource_author_context_result(
        &self,
    ) -> Result<Option<UiResourceAuthorContext>, ProjectSessionPortError> {
        let Some(snapshot) = self.ui_snapshot() else {
            return Ok(None);
        };
        let Some(document) = snapshot.document.as_ref() else {
            return Ok(None);
        };
        if document.schema_version != 5 {
            return Ok(None);
        }
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        session.authorize_asset_views(
            snapshot.project,
            &[snapshot.asset],
            snapshot.project_revision,
        )?;
        let node = self.ui_selected_node().unwrap_or(document.root);
        if !document.nodes.contains_key(&node) {
            return Ok(None);
        }
        let edit_cursor = session.author_cursor()?;
        Ok(Some(UiResourceAuthorContext {
            project: snapshot.project,
            asset: snapshot.asset,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
            session_generation: self.application_session_generation(),
            node,
            edit_cursor,
        }))
    }

    /// Source reads are independent of the run-start Draft/read gate. The
    /// formal query port still authorizes every asset and preserves this lease.
    pub(crate) fn ui_resource_author_source(
        &self,
        context: UiResourceAuthorContext,
    ) -> Result<ProjectSessionHandle, String> {
        if self.ui_resource_author_context() != Some(context) {
            return Err("UI 资源读取的作者来源已过期".into());
        }
        let session = self.session.as_ref().ok_or("项目已关闭")?;
        session
            .authorize_asset_views(context.project, &[context.asset], context.project_revision)
            .map_err(|error| error.to_string())?;
        if self.application_session_generation() != context.session_generation {
            return Err("UI 资源读取的项目或会话已变化".into());
        }
        Ok(session.clone())
    }

    pub(crate) fn apply_ui_resource_author_request(
        &mut self,
        context: UiResourceAuthorContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.ui_resource_author_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 资源组合表单来源已过期，请重新读取",
            );
        }
        let owns_target = matches!(&request.target.identity,
            cell_semantics::SemanticIdentity::DocumentPath { document, .. }
                if *document == context.asset.into_raw());
        if !owns_target
            || !matches!(
                request.operation.as_str(),
                "ui.resource_instance_create"
                    | "ui.resource_instance_rebind"
                    | "ui.constructor_property_set"
                    | "ui.public_slot_declare"
                    | "ui.public_slot_remove"
                    | "ui.slot_content_attach"
                    | "ui.slot_content_detach"
            )
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "资源组合表单操作或完整作者目标身份无效",
            );
        }
        if self.has_pending_author_operation() || !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目未就绪或没有写权限");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        let label = label.to_string();
        self.dispatch_task(
            move || async move {
                let result = async {
                    if session.author_cursor()? != context.edit_cursor {
                        return Err(failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "资源查询后作者会话已变化",
                        ));
                    }
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request,
                            },
                            label.clone(),
                            context.project_revision,
                        )
                        .await?;
                    if session.author_cursor()? != context.edit_cursor {
                        return Err(failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "资源准备期间作者会话已变化",
                        ));
                    }
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在校验 UI 资源组合…".into(),
        )
    }

    #[cfg(test)]
    pub fn ui_behavior_graph(
        &self,
        host_event: &str,
        target: Option<UiNodeId>,
    ) -> Option<blueprint_editor::GraphTarget> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        ui_editor::behavior::event_handler_graph(document, host_event, target)
    }

    pub fn ui_behavior_entry(
        &self,
        host_event: &str,
        target: Option<ui_editor::UiNodeId>,
    ) -> Option<(u64, blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
        let snapshot = self.current_ui_snapshot().ok()?;
        let document = snapshot.document.as_ref()?;
        let (graph, node) = ui_editor::behavior::event_handler_entry(document, host_event, target)?;
        Some((snapshot.document_revision, graph, node))
    }

    pub fn ui_create_widget(
        &mut self,
        tag: &str,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let kind = match tag {
            "AnchorPanel" => "anchor_panel",
            "OverlayPanel" => "overlay_panel",
            "Canvas" => "canvas",
            "Panel" => "panel",
            "VBox" => "vbox",
            "HBox" => "hbox",
            "Label" => "label",
            "Button" => "button",
            "TextInput" => "text_input",
            "Slider" => "slider",
            v => v,
        };
        self.ui_action(
            "ui.widget_create",
            parent,
            BTreeMap::from([(name("ui.widget_kind"), SemanticValue::Text(kind.into()))]),
        )
    }
    pub fn ui_clone_node(&mut self, node: UiNodeId) -> ProjectControllerOutcome {
        self.ui_action("ui.widget_clone", Some(node), BTreeMap::new())
    }
    /// Copy only the current authorized snapshot; no command or history is produced.
    pub fn ui_copy_fragment(&self, nodes: &[UiNodeId]) -> Result<String, String> {
        let snapshot = self.current_ui_snapshot().map_err(|error| error.status)?;
        let document = snapshot.document.as_ref().ok_or("请先显式迁移旧版 UI")?;
        let registry = eui::WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        document
            .copy_fragment(nodes, &registry, budget)
            .and_then(|fragment| fragment.encode(&registry, budget))
            .map_err(|error| error.to_string())
    }
    /// Parent defaults to a selected container, the primary selection's parent, or root.
    pub fn ui_paste_fragment(
        &mut self,
        payload: String,
        parent: Option<UiNodeId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        let Some(document) = snapshot.document.as_ref() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请先显式迁移旧版 UI",
            );
        };
        let registry = eui::WidgetFactoryRegistry::default();
        let parent = parent
            .or_else(|| {
                self.ui_selected_node().map(|selected| {
                    let container = document
                        .nodes
                        .get(&selected)
                        .and_then(|node| registry.descriptor(&node.tag))
                        .is_some_and(|descriptor| {
                            descriptor.child_policy != eui::WidgetChildPolicy::None
                        });
                    if container {
                        selected
                    } else {
                        document.parent_of(selected).unwrap_or(document.root)
                    }
                })
            })
            .unwrap_or(document.root);
        let result = self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.fragment"), SemanticValue::Text(payload))]),
        );
        if result.error_code.is_none() {
            self.ui_author.select_created = self
                .ui_author
                .pending
                .map(|key| UiCreatedSelection { key, applied: None });
        }
        result
    }
    pub fn ui_duplicate_nodes(&mut self, nodes: Vec<UiNodeId>) -> ProjectControllerOutcome {
        let root = self
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .map(|d| d.root);
        let result = self.ui_apply_plan(UiAuthorCommandPlan::duplicate_nodes(
            self.active_ui_asset(),
            root,
            nodes,
        ));
        if result.error_code.is_none() {
            self.ui_author.select_created = self
                .ui_author
                .pending
                .map(|key| UiCreatedSelection { key, applied: None });
        }
        result
    }
    #[cfg(test)]
    pub fn ui_paste_node(
        &mut self,
        source: UiNodeId,
        parent: UiNodeId,
    ) -> ProjectControllerOutcome {
        let Some(source) = self.ui_node_reference(source) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 剪贴板来源已失效",
            );
        };
        self.ui_action(
            "ui.widget_paste",
            Some(parent),
            BTreeMap::from([(name("ui.source"), source)]),
        )
    }
    pub fn ui_reorder_node(&mut self, node: UiNodeId, index: usize) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reorder(
            self.active_ui_asset(),
            node,
            index,
        ))
    }
    pub fn ui_reparent_node(
        &mut self,
        node: UiNodeId,
        parent: UiNodeId,
        index: usize,
        reset_layout: bool,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::reparent(
            self.active_ui_asset(),
            node,
            parent,
            index,
            reset_layout,
        ))
    }
    pub fn ui_delete_selected(&mut self) -> ProjectControllerOutcome {
        self.ui_delete_nodes(self.ui_selected_nodes().to_vec())
    }

    pub fn ui_set_layout(&mut self, slot: StoredSlot) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        let value = match ui_editor::UiProjectAdapter::slot_value(&slot) {
            Ok(value) => value,
            Err(e) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    e.to_string(),
                );
            }
        };
        self.ui_action(
            "ui.layout_set",
            Some(node),
            BTreeMap::from([(name("ui.slot"), value)]),
        )
    }
    pub fn ui_set_properties(
        &mut self,
        edits: Vec<ui_editor::author_commands::UiPropertyEdit>,
    ) -> ProjectControllerOutcome {
        self.ui_apply_plan(UiAuthorCommandPlan::properties_set(
            self.active_ui_asset(),
            edits,
        ))
    }

    pub fn ui_set_property(
        &mut self,
        property: &str,
        value: SemanticValue,
    ) -> ProjectControllerOutcome {
        let Some(node) = self.ui_selected_node() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择 UI 节点",
            );
        };
        self.ui_action(
            "ui.property_set",
            Some(node),
            BTreeMap::from([
                (
                    name("ui.property_name"),
                    SemanticValue::Text(property.into()),
                ),
                (name("ui.property_value"), value),
            ]),
        )
    }
    fn ui_action(
        &mut self,
        operation: &str,
        node: Option<UiNodeId>,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        let Some(d) = &s.document else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请先显式迁移旧版 UI",
            );
        };
        let node = node.unwrap_or(d.root);
        if !d.nodes.contains_key(&node) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "UI 节点不属于当前资源",
            );
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: s.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    name("ui.widget"),
                    s.asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{node}")).expect("UI path"),
                ),
                operation: name(operation),
                arguments,
                expected_revision: Some(s.document_revision),
                dry_run: false,
            },
        };
        self.execute_ui_command(command, "编辑 UI")
    }
    pub fn ui_save(&mut self) -> ProjectControllerOutcome {
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if s.migration_required {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请先显式迁移旧版 UI",
            );
        }
        if !s.dirty {
            return outcome("UI 已保存");
        }
        self.execute_ui_command(
            ProjectCommand::CommitWorkingCopy {
                asset: s.asset,
                message: "Save UI layout".into(),
            },
            "保存 UI",
        )
    }
    pub fn ui_migrate_layout(&mut self) -> ProjectControllerOutcome {
        let s = match self.current_ui_snapshot() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if !s.migration_required {
            return outcome("UI 已使用容器布局");
        }
        self.execute_ui_command(
            ProjectCommand::MigrateDomains {
                assets: vec![s.asset],
            },
            "迁移 UI 容器布局",
        )
    }
    fn execute_ui_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits {
            return match command {
                ProjectCommand::ApplySemanticAction { .. } => {
                    self.execute_ui_session_edit(command, label)
                }
                ProjectCommand::CommitWorkingCopy { .. } => self.save_ui_session_edits(label),
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此 UI 命令",
                ),
            };
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_ui_snapshot() {
            Ok(s) => s.project_revision,
            Err(e) => return e,
        };
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let check = || {
                        if generation.load(Ordering::Acquire) == key.generation {
                            Ok(())
                        } else {
                            Err(failure(
                                ProjectSessionErrorCode::Cancelled,
                                "UI 资源已切换，取消未发布操作",
                            ))
                        }
                    };
                    check()?;
                    // The format barrier uses the same opaque prepare/apply port as Agent;
                    // its backup/history archive is separate from ordinary author Undo.
                    if let ProjectCommand::MigrateDomains { assets } = command {
                        let prepared = session
                            .prepare_domain_migration(assets, label.clone(), revision)
                            .await?;
                        check()?;
                        return session.apply_domain_migration(prepared).await;
                    }
                    let prepared = session
                        .prepare_command(command, label.clone(), revision)
                        .await?;
                    check()?;
                    session.apply_prepared(prepared).await
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::Edited { key, label, result })
            },
            "正在更新 UI…".into(),
        );
        if result.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        result
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn execute_ui_session_edit(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let outcome = self.dispatch_task(
            move || async move {
                let result = if generation.load(Ordering::Acquire) != key.generation {
                    Err(failure(
                        ProjectSessionErrorCode::Cancelled,
                        "UI 资源已切换，未发出的编辑已取消",
                    ))
                } else {
                    session
                        .accept_session_edit(
                            cell_id::SystemIdGenerator.generate(),
                            command,
                            label.clone(),
                            revision,
                            cursor,
                        )
                        .await
                };
                let delivery = match &result {
                    Ok(accepted)
                        if accepted.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        Some(
                            session
                                .session_author_image(
                                    key.project,
                                    key.asset,
                                    revision,
                                    accepted.to,
                                    LayoutBudget::default().max_bytes as u64,
                                )
                                .and_then(|image| {
                                    if image.project != key.project
                                        || image.asset != key.asset
                                        || image.published_revision != revision
                                        || image.cursor != accepted.to
                                    {
                                        return Err(failure(
                                            ProjectSessionErrorCode::InvalidTarget,
                                            "UI 会话作者映像身份不一致",
                                        ));
                                    }
                                    decode_ui_author_snapshot(
                                        key.project,
                                        key.asset,
                                        revision,
                                        image.document,
                                        Some(accepted.to),
                                    )
                                }),
                        )
                    }
                    _ => None,
                };
                ProjectTaskEvent::Ui(UiTaskEvent::SessionEdited {
                    key,
                    session: session.clone(),
                    label,
                    result,
                    delivery,
                })
            },
            "正在接受 UI 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(outcome.status.clone());
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn save_ui_session_edits(&mut self, label: &str) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let snapshot = match self.current_ui_snapshot() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let revision = snapshot.project_revision;
        let key = self.ui_request_key().expect("validated UI target");
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.ui_author.pending = Some(key);
        self.ui_author.error = Some(format!("{label}…"));
        let outcome = self.dispatch_task(
            move || async move {
                let result = session
                    .save_all_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        label.clone(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::Ui(UiTaskEvent::SessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
            },
            "正在保存 UI 会话…".into(),
        );
        if outcome.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(outcome.status.clone());
        }
        outcome
    }
    fn ui_request_key(&self) -> Option<UiRequestKey> {
        Some(UiRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            asset: self.active_ui_asset()?,
            generation: self.ui_author.generation.load(Ordering::Acquire),
        })
    }
    pub(super) fn reset_ui_state(&mut self) {
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        self.ui_author = UiControllerState {
            generation: self.ui_author.generation.clone(),
            #[cfg(feature = "memory-authoring-test")]
            session_edits,
            ..Default::default()
        };
    }
    pub(super) fn invalidate_ui_snapshot(&mut self) {
        self.ui_author.font_receipt = None;
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        self.ui_author.refresh_requested =
            self.active_ui_asset().is_some() && self.session.is_some();
        self.ui_author.error = self
            .ui_author
            .refresh_requested
            .then(|| "正在读取 UI…".into());
    }
    pub fn ui_refresh(&mut self) -> ProjectControllerOutcome {
        self.invalidate_ui_snapshot();
        self.start_ui_refresh()
            .unwrap_or_else(|| outcome(self.ui_status()))
    }
    pub(super) fn start_ui_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.background_read_in_flight() {
            return None;
        }
        if !self.ui_author.refresh_requested || self.tasks.is_pending() {
            return None;
        }
        self.ui_author.refresh_requested = false;
        let key = self.ui_request_key()?;
        let session = self.session.as_ref()?.clone();
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        let current = match session.current_explorer_snapshot() {
            Ok(s) => s,
            Err(e) => {
                self.ui_author.error = Some(e.to_string());
                return Some(scene_port_outcome(e));
            }
        };
        if current.project_id != key.project
            || !current.entries.iter().any(|e| {
                e.key == (ProjectEntryRef::Asset { id: key.asset })
                    && e.kind
                        == (ProjectEntryKind::Asset {
                            asset_kind: AssetKind::Custom("ui".into()),
                        })
            })
        {
            self.ui_author.snapshot = None;
            self.ui_author.asset = None;
            self.ui_author.selected = None;
            self.ui_author.error = Some("打开的 UI 资源已不存在".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 UI 资源已不存在",
            ));
        }
        self.ui_author.pending = Some(key);
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let revision = ProjectRevision::new(current.generation);
                    #[cfg(feature = "memory-authoring-test")]
                    let cursor = if session_edits {
                        Some(session.edit_cursor()?)
                    } else {
                        None
                    };
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(cursor) = cursor {
                        match session.session_author_image(
                            key.project,
                            key.asset,
                            revision,
                            cursor,
                            LayoutBudget::default().max_bytes as u64,
                        ) {
                            Ok(image) => {
                                if image.project != key.project
                                    || image.asset != key.asset
                                    || image.published_revision != revision
                                    || image.cursor != cursor
                                {
                                    return Err(failure(
                                        ProjectSessionErrorCode::InvalidTarget,
                                        "UI 会话作者映像身份不一致",
                                    ));
                                }
                                return decode_ui_author_snapshot(
                                    key.project,
                                    key.asset,
                                    revision,
                                    image.document,
                                    Some(cursor),
                                );
                            }
                            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {}
                            Err(error) => return Err(error),
                        }
                    }
                    let author = session
                        .read_author_document(
                            ProjectAuthorDocumentRequest {
                                project: key.project,
                                asset: key.asset,
                                expected_project_revision: revision,
                                max_bytes: LayoutBudget::default().max_bytes as u64,
                            },
                            OperationContext::default(),
                        )
                        .await?;
                    if author.project != key.project
                        || author.asset != key.asset
                        || author.project_revision != revision
                    {
                        return Err(failure(
                            ProjectSessionErrorCode::InvalidTarget,
                            "UI 快照身份不一致",
                        ));
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(cursor) = cursor {
                        if session.edit_cursor()? != cursor {
                            return Err(failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "UI 读取期间会话编辑序列已变化",
                            ));
                        }
                    }
                    decode_ui_author_snapshot(
                        key.project,
                        key.asset,
                        revision,
                        author.document,
                        #[cfg(feature = "memory-authoring-test")]
                        cursor,
                    )
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::Loaded { key, result })
            },
            "正在读取 UI…".into(),
        );
        if result.error_code.is_some() {
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(super) fn apply_ui_event(&mut self, event: UiTaskEvent) -> ProjectControllerOutcome {
        match event {
            UiTaskEvent::Loaded { key, result } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                if self.ui_request_key() != Some(key) {
                    return outcome(self.ui_status());
                }
                match result {
                    Ok(s) => {
                        let current =
                            match self.session.as_ref().unwrap().current_explorer_snapshot() {
                                Ok(v) => v,
                                Err(e) => {
                                    self.ui_author.error = Some(e.to_string());
                                    return scene_port_outcome(e);
                                }
                            };
                        if s.project != key.project
                            || s.asset != key.asset
                            || current.project_id != key.project
                            || current.generation != s.project_revision.value()
                        {
                            self.invalidate_ui_snapshot();
                            return outcome("UI 版本已变化，正在重新读取…");
                        }
                        if self.ui_author.selected.is_some_and(|id| {
                            !s.document
                                .as_ref()
                                .is_some_and(|d| d.nodes.contains_key(&id))
                        }) {
                            self.ui_author.selected = None;
                        }
                        self.ui_author.selected_nodes.retain(|id| {
                            s.document
                                .as_ref()
                                .is_some_and(|d| d.nodes.contains_key(id))
                        });
                        if self.ui_author.selected.is_none() {
                            self.ui_author.selected =
                                self.ui_author.selected_nodes.first().copied();
                        }
                        if let Some(UiCreatedSelection {
                            key,
                            applied: Some((revision, added)),
                        }) = self.ui_author.select_created.take()
                            && key.project == s.project
                            && key.asset == s.asset
                            && revision == s.project_revision
                            && let Some(document) = s.document.as_ref()
                        {
                            let roots: Vec<_> = document
                                .nodes
                                .keys()
                                .copied()
                                .filter(|id| {
                                    added.contains(id)
                                        && document
                                            .parent_of(*id)
                                            .is_some_and(|parent| !added.contains(&parent))
                                })
                                .collect();
                            if !roots.is_empty() {
                                self.ui_author.selected = roots.first().copied();
                                self.ui_author.selected_nodes = roots;
                            }
                        }
                        self.ui_author.font_receipt = None;
                        self.ui_author.snapshot = Some(s);
                        self.ui_author.error = None;
                        outcome(self.ui_status())
                    }
                    Err(e) => {
                        self.ui_author.error = Some(e.to_string());
                        scene_port_outcome(e)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionEdited {
                key,
                session,
                label,
                result,
                delivery,
            } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                let accepted = match result {
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(result) => {
                        self.ui_author.select_created = None;
                        self.ui_author.refresh_requested = current;
                        return scene_controller_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                    }
                    Err(error) => {
                        self.ui_author.select_created = None;
                        self.ui_author.refresh_requested = current;
                        return scene_port_outcome(error);
                    }
                };
                self.record_session_accepted(key.project, session, &accepted);
                if self.current_project_id() != Some(key.project) {
                    return outcome("原项目 UI 编辑已被会话接受");
                }
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(item) = self
                    .model
                    .items
                    .iter_mut()
                    .find(|item| item.key == key.asset.to_string())
                {
                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                }
                if !current {
                    return outcome("UI 编辑已接受；切回时重新投影");
                }
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = Some(UiCreatedSelection {
                        key,
                        applied: Some((
                            accepted.published_revision,
                            added_ui_nodes(&accepted.changes, key.asset),
                        )),
                    });
                }
                return match delivery {
                    Some(Ok(snapshot)) if snapshot.edit_cursor == Some(accepted.to) => {
                        self.ui_author.font_receipt = None;
                        self.ui_author.error = None;
                        self.ui_author.refresh_requested = false;
                        self.apply_ui_event(UiTaskEvent::Loaded {
                            key,
                            result: Ok(snapshot),
                        });
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        self.ui_author.error = Some("UI 已接受，回显等待重新读取".into());
                        self.ui_author.refresh_requested = true;
                        outcome("UI 已接受，回显等待重新读取")
                    }
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionSaved {
                key,
                session,
                label,
                result,
            } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                return match result {
                    Ok(saved) => {
                        if saved.command.status == cell_project::ProjectCommandStatus::Applied {
                            self.record_session_published(
                                key.project,
                                session,
                                saved.saved_through,
                            );
                        }
                        if self.current_project_id() == Some(key.project) {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result: saved.command,
                                label,
                                effects: CommandCompletionEffects::default(),
                            })
                        } else {
                            outcome("原项目 UI 会话保存已完成")
                        }
                    }
                    Err(error) => scene_port_outcome(error),
                };
            }
            UiTaskEvent::Edited { key, label, result } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = match result.as_ref() {
                        Ok(result)
                            if current
                                && result.status == cell_project::ProjectCommandStatus::Applied =>
                        {
                            let added = added_ui_nodes(&result.diff.changes, key.asset);
                            Some(UiCreatedSelection {
                                key,
                                applied: Some((result.revision, added)),
                            })
                        }
                        _ => None,
                    };
                }
                match result {
                    Ok(result)
                        if self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.manifest().project_id == key.project) =>
                    {
                        if self.try_apply_ui_local_result(key, &result) {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::preserve_ui_snapshot(),
                            })
                        } else {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::default(),
                            })
                        }
                    }
                    Ok(_) => outcome("原项目 UI 操作已完成"),
                    Err(e) if current => {
                        self.ui_author.select_created = None;
                        self.invalidate_ui_snapshot();
                        self.ui_author.error = Some(e.to_string());
                        scene_port_outcome(e)
                    }
                    Err(_) => outcome(self.ui_status()),
                }
            }
        }
    }

    fn try_apply_ui_local_result(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        self.ui_author.font_receipt = None;
        if result.status != cell_project::ProjectCommandStatus::Applied
            || self.ui_request_key() != Some(key)
        {
            return false;
        }
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || result.diff.from_revision != snapshot.project_revision
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let Some(document) = snapshot.document.as_ref() else {
            return false;
        };
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.asset
            || *dirty_asset != key.asset
            || *before != snapshot.document_revision
            || before.checked_add(1) != Some(*after)
        {
            return false;
        }
        let Ok(patch) = ui_editor::LabelFontPatch::prepare(key.asset, document, diff) else {
            return false;
        };
        let snapshot = Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"));
        patch
            .apply(snapshot.document.as_mut().expect("checked document"))
            .expect("validated patch");
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.dirty = *dirty;
        self.ui_author.font_receipt = Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: result.revision,
            before_revision: *before,
            after_revision: *after,
            patch,
        });
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        true
    }

    pub(super) fn ui_task_failed(&mut self) {
        self.ui_author.select_created = None;
        if self.ui_author.pending.take().is_some() {
            self.invalidate_ui_snapshot();
        }
    }
}
