//! Declaration forms are disposable Drafts. All accepted author edits use Project.
use super::*;
use crate::project_controller::BehaviorSourceContext;
use blueprint_editor_frontend::author_members::{
    BlueprintAuthorForm, DeclarationContext, LibrarySourceView, MemberFormEvent,
};
use cell_id::IdGeneratorExt;
use eui::UiAction;
#[path = "behavior_declarations.rs"]
mod declarations;
#[path = "behavior_slots.rs"]
mod slots;
#[derive(Default)]
pub(super) struct BehaviorReuseUi {
    declarations: declarations::DeclarationReader,
    slot_ui: Option<blueprint_editor_frontend::slot_inspector::SlotInspector>,
    slot_tasks: cell_project::task_host::ProjectTaskHost<(
        slots::SlotLease,
        Result<slots::SlotReply, cell_project::ProjectSessionPortError>,
    )>,
    slot_read: Option<slots::SlotRead>,
    slot_lease: Option<slots::SlotLease>,
    slot_sequence: u64,
    slot_status: String,
    shared_library: Option<cell_project::ProjectDomainAssetReference>,
    slot_projection: Option<slots::SlotRead>,
    source_parameter_asset: Option<db::AssetId>,
    source_parameters: std::collections::BTreeMap<
        cell_semantics::SemanticRef,
        blueprint_editor_frontend::slot_inspector::SlotRequest,
    >,
    form: Option<BlueprintAuthorForm>,
    source_view: Option<LibrarySourceView>,
    owner_context: Option<BehaviorSourceContext>,
    status: String,
    opened: bool,
    session_generation: u64,
    library_tasks: cell_project::task_host::ProjectTaskHost<(
        LibraryLease,
        Result<LibraryReply, cell_project::ProjectSessionPortError>,
    )>,
    library_read: Option<LibraryRead>,
    library_completion: Option<(
        LibraryLease,
        Result<LibraryReply, cell_project::ProjectSessionPortError>,
    )>,
    slot_completion: Option<(
        slots::SlotLease,
        Result<slots::SlotReply, cell_project::ProjectSessionPortError>,
    )>,
    library_retry: Option<(web_time::Instant, bool)>,
    slot_retry: Option<(web_time::Instant, bool)>,
    library_ready: Option<LibraryLease>,
    pending_library_refresh: Option<BehaviorSourceContext>,
    library_sequence: u64,
    library_choices: Vec<LibraryChoice>,
    library_selected: Option<usize>,
    library_name: String,
    library_status: String,
}
impl BehaviorReuseUi {
    pub(super) fn needs_frame(&self) -> bool {
        self.declarations.needs_frame()
            || self.library_retry.is_some()
            || self.slot_retry.is_some()
            || self.library_tasks.is_pending()
            || self.slot_tasks.is_pending()
            || self.library_completion.is_some()
            || self.slot_completion.is_some()
    }
    pub(super) fn set_completion_waker(&self, waker: eui_winit::HostWaker) {
        self.declarations.set_waker(waker.clone());
        self.library_tasks.set_completion_waker(Some(waker.clone()));
        self.slot_tasks.set_completion_waker(Some(waker));
    }
    pub(super) fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut outputs = self
            .form
            .as_mut()
            .map_or_else(Vec::new, BlueprintAuthorForm::outputs_mut);
        if let Some(view) = self.source_view.as_mut() {
            outputs.push(view.output_mut());
        }
        if let Some(slot) = self.slot_ui.as_mut() {
            outputs.push(slot.output_mut());
        }
        outputs
    }
    pub(super) fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        self.form.as_ref().is_some_and(|form| form.has_draft(scene))
            || self
                .slot_ui
                .as_ref()
                .is_some_and(|slot| slot.has_draft(scene))
            || !self.source_parameters.is_empty()
            || self.source_parameter_asset.is_some()
            || self
                .form
                .as_ref()
                .is_some_and(|form| form.source_has_composition(scene))
            || self
                .source_view
                .as_ref()
                .is_some_and(|view| view.source_has_composition(scene))
    }
}
impl CellEditor {
    /// This older form path has no per-request submitted/unknown marker. A
    /// drained task alone cannot prove that its source model was never sent.
    /// Keep that original model/lease and retire only unconfirmed composition;
    /// the existing user Cancel and matched Project result remain authoritative.
    pub(super) fn retire_unconfirmed_behavior_reuse_drafts(&mut self) {
        if let Some(form) = self.behavior_reuse.form.as_mut() {
            form.retire_input_composition(&mut self.declarative);
            form.retire_source_composition(self.declarative.runtime_mut().scene_mut());
        }
        if let Some(view) = self.behavior_reuse.source_view.as_ref() {
            view.retire_source_composition(self.declarative.runtime_mut().scene_mut());
        }
        if let Some(slot) = self.behavior_reuse.slot_ui.as_mut() {
            slot.retire_input_composition(&mut self.declarative);
        }
    }

    pub(super) fn open_behavior_reuse(&mut self) -> Result<(), String> {
        self.behavior_reuse.opened = true;
        if self.behavior_reuse.library_name.is_empty() {
            self.behavior_reuse.library_name = "Reusable.blueprint_library".into();
        }
        let host = self
            .project_controller
            .behavior_source_owner_result()
            .map_err(|e| e.to_string())?;
        if host.is_some() && self.current_behavior_owner_context().is_none() {
            let (root, view) = LibrarySourceView::new(&self.declarative.theme());
            self.install_behavior_form(root)?;
            self.behavior_reuse.source_view = Some(view);
            self.behavior_reuse.form = None;
            self.behavior_reuse.session_generation =
                self.project_controller.application_session_generation();
            return self.start_behavior_slots_read();
        }
        self.refresh_behavior_reuse(true)
    }
    pub(super) fn refresh_behavior_reuse(&mut self, force: bool) -> Result<(), String> {
        if !self.behavior_reuse.opened {
            return Ok(());
        }
        if self.project_controller.blueprint_snapshot().is_some()
            && !self
                .project_controller
                .blueprint_declaration_semantics_current()
        {
            let has_draft = self
                .behavior_reuse
                .form
                .as_ref()
                .is_some_and(|form| form.has_draft(self.declarative.runtime().scene()));
            if force && !has_draft {
                self.project_controller.request_blueprint_declaration_read();
            }
            self.behavior_reuse.status =
                "节点内容已改变；草稿已保留，取消草稿后重新打开以读取最新正文。".into();
            self.sync_behavior_form();
            return Err(self.behavior_reuse.status.clone());
        }
        let owner = self.current_behavior_owner_context();
        let host = if let Some(owner) = &owner {
            Some((owner.project, owner.asset, owner.project_revision))
        } else {
            self.project_controller
                .behavior_source_owner_result()
                .map_err(|e| e.to_string())?
        };
        if host.is_some() && owner.is_none() {
            return Err("宿主作者读取尚未稳定；保留当前草稿，请等待读取完成".into());
        }
        if owner.is_none()
            && self
                .behavior_reuse
                .owner_context
                .as_ref()
                .is_some_and(|old| {
                    self.project_controller
                        .active_document()
                        .is_some_and(|(asset, _)| asset == old.asset)
                })
            && self.behavior_reuse.session_generation
                == self.project_controller.application_session_generation()
        {
            return Err("来源读取暂不可用；保留当前声明草稿，等待同一租约恢复".into());
        }
        let graph_author = self
            .project_controller
            .blueprint_snapshot()
            .and_then(|snapshot| {
                let context = self.project_controller.blueprint_edit_context()?;
                (self
                    .project_controller
                    .active_document()
                    .is_some_and(|(asset, _)| asset == context.asset)
                    && owner.as_ref().is_none_or(|owner| {
                        context.asset == owner.asset && context.project == owner.project
                    }))
                .then(|| {
                    snapshot
                        .author_definition
                        .as_ref()
                        .map(|d| (DeclarationContext::from_graph(context, d.id), d.clone()))
                })
                .flatten()
            });
        let author = if host.is_none() {
            self.library_declaration_projection(force)?
        } else {
            graph_author
        };
        if owner.is_none() && author.is_none() {
            return Err("作者来源未就绪，请读取实例参数或选择蓝图库".into());
        }
        let changed = self.behavior_reuse.session_generation
            != self.project_controller.application_session_generation()
            || self
                .behavior_reuse
                .owner_context
                .as_ref()
                .zip(owner.as_ref())
                .is_some_and(|(previous, current)| previous != current)
            || self.behavior_reuse.form.is_some() != author.is_some()
            || self
                .behavior_reuse
                .form
                .as_ref()
                .zip(author.as_ref())
                .is_some_and(|(form, (context, _))| form.context() != *context);
        // Keep the current source/read qualification above, but rebuild a hidden
        // retained form only when it becomes visible again. Drafts keep their lease.
        if !force && !self.blueprint_declaration_visible("behavior-reuse") {
            return Ok(());
        }
        if changed || force {
            self.behavior_reuse.session_generation =
                self.project_controller.application_session_generation();
            self.behavior_reuse.shared_library = None;
            self.behavior_reuse.slot_projection = None;
            self.behavior_reuse.source_parameter_asset = None;
            self.behavior_reuse.source_parameters.clear();
            self.behavior_reuse.slot_ui = None;
            self.behavior_reuse.slot_lease = None;
            self.behavior_reuse.library_ready = None;
            self.behavior_reuse.library_choices.clear();
            self.behavior_reuse.library_selected = None;
            if let Some((context, definition)) = author {
                let (root, form) = BlueprintAuthorForm::new_declaration_shared(
                    context,
                    definition,
                    &self.declarative.theme(),
                );
                self.install_behavior_form(root)?;
                self.behavior_reuse.source_view = None;
                self.behavior_reuse.form = Some(form);
                self.behavior_reuse
                    .form
                    .as_mut()
                    .unwrap()
                    .install_rows(&mut self.declarative);
            } else {
                let (root, view) = LibrarySourceView::new(&self.declarative.theme());
                self.install_behavior_form(root)?;
                self.behavior_reuse.form = None;
                self.behavior_reuse.source_view = Some(view);
            }
            self.behavior_reuse.owner_context = owner;
            self.behavior_reuse.status = "表单确认后提交一次作品事务；来源切换不隐式保存。".into();
            if self.behavior_reuse.owner_context.is_some()
                && !self.behavior_reuse.slot_tasks.is_pending()
                && let Err(error) = self.start_behavior_slots_read()
            {
                self.behavior_reuse.slot_status = error;
            }
        }
        if self.behavior_reuse.owner_context.is_none() {
            self.behavior_reuse.owner_context = self.current_behavior_owner_context();
        }
        self.sync_behavior_form();
        Ok(())
    }
    fn install_behavior_form(&mut self, root: eui::WidgetRef) -> Result<(), String> {
        let mut result = Ok(());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.behavior_reuse_panel,
            |w| {
                let panel = w
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .expect("behavior member slot");
                let ids = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in ids {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(root, eui::OverlaySlot::default())
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            },
        );
        result
    }
    fn sync_behavior_form(&mut self) {
        if !self.blueprint_declaration_visible("behavior-reuse") {
            return;
        }
        let enabled = !self.behavior_reuse.library_tasks.is_pending()
            && (self.project_controller.blueprint_snapshot().is_none()
                || self
                    .project_controller
                    .blueprint_declaration_semantics_current())
            && !self.behavior_reuse.slot_tasks.is_pending()
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation()
            && self.behavior_reuse.owner_context.as_ref()
                == self.current_behavior_owner_context().as_ref();
        let ready = enabled
            && self
                .behavior_reuse
                .library_ready
                .as_ref()
                .is_some_and(|lease| self.library_lease_current(lease));
        let can_extract = enabled
            && self
                .project_controller
                .behavior_extraction_context()
                .is_some();
        let can_open = !self.project_controller.has_pending_operation()
            && self.behavior_reuse.shared_library.is_some()
            && self
                .behavior_reuse
                .slot_lease
                .as_ref()
                .is_some_and(|lease| self.slot_lease_current(lease));
        let host_controls = self.behavior_reuse.owner_context.is_some();
        if let Some(form) = &self.behavior_reuse.form {
            form.sync(&mut self.declarative, enabled, &self.behavior_reuse.status);
            form.sync_library(
                &mut self.declarative,
                blueprint_editor_frontend::author_members::LibraryFormState {
                    choices: &self
                        .behavior_reuse
                        .library_choices
                        .iter()
                        .map(|c| c.label.clone())
                        .collect::<Vec<_>>(),
                    selected: self.behavior_reuse.library_selected,
                    asset_name: &self.behavior_reuse.library_name,
                    status: &self.behavior_reuse.library_status,
                    ready,
                    can_extract,
                    can_open,
                    host_controls,
                },
            );
        }
        if let Some(view) = &self.behavior_reuse.source_view {
            view.sync_controls(
                &mut self.declarative,
                blueprint_editor_frontend::author_members::LibraryFormState {
                    choices: &self
                        .behavior_reuse
                        .library_choices
                        .iter()
                        .map(|c| c.label.clone())
                        .collect::<Vec<_>>(),
                    selected: self.behavior_reuse.library_selected,
                    asset_name: &self.behavior_reuse.library_name,
                    status: &self.behavior_reuse.library_status,
                    ready,
                    can_extract: false,
                    can_open,
                    host_controls: true,
                },
            );
        }
        self.sync_behavior_slots();
    }
    pub(super) fn poll_behavior_reuse(&mut self) {
        self.poll_library_declarations();
        self.poll_behavior_slots();
        self.resume_library_refresh_after_slots();
        self.poll_library_read();
        // Do not contend with our own freshly dispatched provider read by immediately
        // rebuilding the same trusted catalog on the UI thread. Completion verifies
        // the original lease before any metadata is installed.
        if self.behavior_reuse.library_tasks.is_pending()
            || self.behavior_reuse.slot_tasks.is_pending()
        {
            return;
        }
        if !self.behavior_reuse.opened {
            return;
        }
        if let Err(error) = self.refresh_behavior_reuse(false) {
            self.behavior_reuse.status = error;
            if self.blueprint_declaration_visible("behavior-reuse")
                && let Some(form) = &self.behavior_reuse.form
            {
                form.sync(&mut self.declarative, false, &self.behavior_reuse.status);
            }
        }
    }
    pub(super) fn handle_behavior_reuse_action(&mut self, action: &UiAction) -> bool {
        if self.behavior_reuse.session_generation
            != self.project_controller.application_session_generation()
        {
            return false;
        }
        if self.handle_behavior_slot_action(action) {
            return true;
        }
        let library_intent = self
            .behavior_reuse
            .form
            .as_ref()
            .and_then(|f| f.library_intent(action))
            .or_else(|| {
                self.behavior_reuse
                    .source_view
                    .as_ref()
                    .and_then(|v| v.intent(action))
            });
        if let Some(intent) = library_intent {
            let readonly = matches!(
                intent,
                blueprint_editor_frontend::author_members::LibraryFormIntent::Slots
                    | blueprint_editor_frontend::author_members::LibraryFormIntent::Refresh
                    | blueprint_editor_frontend::author_members::LibraryFormIntent::OpenSource
                    | blueprint_editor_frontend::author_members::LibraryFormIntent::CancelSource
            );
            if !readonly
                && ((!self
                    .project_controller
                    .blueprint_declaration_semantics_current()
                    && self.project_controller.blueprint_snapshot().is_some())
                    || self.behavior_reuse.owner_context.as_ref()
                        != self.current_behavior_owner_context().as_ref()
                    || self.project_controller.has_pending_operation())
            {
                return true;
            }
            if let Err(error) = self.handle_library_intent(intent) {
                self.behavior_reuse.library_status = error;
                self.sync_behavior_form();
            }
            return true;
        }
        let Some(form) = self.behavior_reuse.form.as_ref() else {
            return false;
        };
        let context = form.context();
        if self.project_controller.blueprint_snapshot().is_some()
            && !self
                .project_controller
                .blueprint_declaration_semantics_current()
            && !form.is_navigation(action)
        {
            return false;
        }
        let library_lease = match self.library_declaration_lease(context) {
            Ok(lease) => lease,
            Err(error) => {
                self.behavior_reuse.status = error;
                self.sync_behavior_form();
                return true;
            }
        };
        if (library_lease.is_none()
            && (self.is_library_declaration(context)
                || self.project_controller.blueprint_edit_context() != context.graph_context()))
            || !self.author_surface_is_blueprint()
            || (!self.project_controller.can_modify_project() && !form.is_navigation(action))
            || self.project_controller.has_pending_operation()
        {
            return false;
        }
        let result = self.behavior_reuse.form.as_mut().unwrap().action(action);
        match result {
            Ok(None) => false,
            Ok(Some(MemberFormEvent::OpenGraph(graph))) => {
                self.project_controller.select_blueprint_graph_target(graph);
                true
            }
            Err(error) => {
                self.behavior_reuse.status = error;
                self.sync_behavior_form();
                true
            }
            Ok(Some(MemberFormEvent::Changed)) => true,
            Ok(Some(MemberFormEvent::Rebuild)) => {
                let root = self
                    .behavior_reuse
                    .form
                    .as_mut()
                    .unwrap()
                    .rebuild(&self.declarative.theme());
                if let Err(error) = self.install_behavior_form(root) {
                    self.behavior_reuse.status = error;
                } else {
                    self.behavior_reuse
                        .form
                        .as_mut()
                        .unwrap()
                        .install_rows(&mut self.declarative);
                }
                self.sync_behavior_form();
                true
            }
            Ok(Some(MemberFormEvent::Submit(intent))) => {
                if self
                    .behavior_reuse
                    .form
                    .as_ref()
                    .is_some_and(|form| form.has_composition(self.declarative.runtime().scene()))
                {
                    self.behavior_reuse.status = "请先结束输入法组合再确认声明".into();
                    self.sync_behavior_form();
                    return true;
                }
                let request = cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                };
                let outcome = if let Some(lease) = library_lease {
                    self.project_controller
                        .apply_declaration_request(lease, request)
                } else {
                    self.project_controller.apply_behavior_author_request(
                        context.graph_context().expect("verified graph context"),
                        request,
                        "修改蓝图声明",
                    )
                };
                self.behavior_reuse.status = outcome.status.clone();
                self.apply_project_outcome(outcome);
                self.sync_behavior_form();
                true
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct LibraryLease {
    context: BehaviorSourceContext,
    session: u64,
    sequence: u64,
}
#[derive(Clone)]
struct LibraryChoice {
    asset: db::AssetId,
    label: String,
    definition: cell_semantics::SemanticRef,
}
#[derive(Clone)]
enum LibraryPhase {
    Navigate(db::AssetId),
    Parameters {
        asset: db::AssetId,
        query: cell_project::ProjectDomainQuery,
    },
    Assets(cell_project::ProjectAssetQuery),
    Definition(cell_project::AuthorizedAssetEntry),
}
enum LibraryReply {
    Navigate(cell_project::AuthorizedAssetEntry),
    Parameters(cell_project::ProjectDomainView),
    Assets(cell_project::ProjectAssetPage),
    Definition(cell_project::ProjectDomainView),
}
struct LibraryRead {
    lease: LibraryLease,
    session: cell_project::ProjectSessionHandle,
    phase: LibraryPhase,
    assets: std::collections::VecDeque<cell_project::AuthorizedAssetEntry>,
    choices: Vec<LibraryChoice>,
    pages: usize,
    bytes: usize,
    retries: u8,
    nodes: Vec<cell_semantics::SemanticNode>,
}
impl CellEditor {
    fn start_library_picker_read(&mut self) -> Result<(), String> {
        if self.behavior_reuse.library_tasks.is_pending() {
            return Err("来源读取仍在执行".into());
        }
        let context = self
            .current_behavior_owner_context()
            .ok_or("作者宿主未就绪")?;
        if !self.has_slot_projection_for(&context)? {
            self.behavior_reuse.library_choices.clear();
            self.behavior_reuse.library_selected = None;
            self.behavior_reuse.library_ready = None;
            self.behavior_reuse.pending_library_refresh = Some(context);
            if !self.behavior_reuse.slot_tasks.is_pending()
                && self.behavior_reuse.slot_completion.is_none()
                && let Err(error) = self.start_behavior_slots_read()
            {
                self.behavior_reuse.pending_library_refresh = None;
                return Err(error);
            }
            self.behavior_reuse.library_status =
                "正在读取当前宿主参数；完成后读取授权蓝图库…".into();
            return Ok(());
        }
        let (session, revision, generation) = self.behavior_read_source()?;
        if context.project_revision != revision
            || self.current_behavior_owner_context().as_ref() != Some(&context)
        {
            return Err("来源租约已改变，请刷新作者文档".into());
        }
        self.behavior_reuse.library_sequence = self
            .behavior_reuse
            .library_sequence
            .checked_add(1)
            .ok_or("来源读取代际已耗尽")?;
        let lease = LibraryLease {
            context: context.clone(),
            session: generation,
            sequence: self.behavior_reuse.library_sequence,
        };
        let mut query = cell_project::ProjectAssetQuery::new(context.project);
        query.expected_revision = Some(revision);
        query.kinds = vec![blueprint_editor::library_document::library_asset_kind()];
        query.limit = 128;
        self.behavior_reuse.library_completion = None;
        self.behavior_reuse.library_retry = None;
        self.behavior_reuse.library_choices.clear();
        self.behavior_reuse.library_selected = None;
        self.behavior_reuse.library_read = Some(LibraryRead {
            lease,
            session,
            phase: LibraryPhase::Assets(query),
            assets: Default::default(),
            choices: vec![],
            pages: 0,
            bytes: 0,
            retries: 0,
            nodes: vec![],
        });
        self.behavior_reuse.library_status = "正在读取授权蓝图库…".into();
        self.dispatch_library_read()
    }
    fn resume_library_refresh_after_slots(&mut self) {
        if self.behavior_reuse.slot_tasks.is_pending()
            || self.behavior_reuse.slot_completion.is_some()
            || self.behavior_reuse.slot_retry.is_some()
        {
            return;
        }
        let Some(context) = self.behavior_reuse.pending_library_refresh.take() else {
            return;
        };
        let result = (|| -> Result<(), String> {
            if self.current_behavior_owner_context().as_ref() != Some(&context) {
                return Err("宿主来源已变化，请重新读取蓝图库".into());
            }
            if !self.has_slot_projection_for(&context)? {
                return Err(format!(
                    "宿主参数尚未就绪：{}；点击读取授权蓝图库重试",
                    self.behavior_reuse.slot_status
                ));
            }
            self.start_library_picker_read()
        })();
        if let Err(error) = result {
            self.behavior_reuse.library_status = error;
            self.sync_behavior_form();
        }
    }
    fn dispatch_library_read(&self) -> Result<(), String> {
        let read = self
            .behavior_reuse
            .library_read
            .as_ref()
            .ok_or("来源读取已取消")?;
        let session = read.session.clone();
        let phase = read.phase.clone();
        let lease = read.lease.clone();
        self.behavior_reuse
            .library_tasks
            .dispatch(move || async move {
                let result = match phase {
                    LibraryPhase::Parameters { query, .. } => session
                        .query_domain(query)
                        .await
                        .map(LibraryReply::Parameters),
                    LibraryPhase::Navigate(asset) => session
                        .read_asset_metadata(
                            lease.context.project,
                            asset,
                            lease.context.project_revision,
                        )
                        .await
                        .map(LibraryReply::Navigate),
                    LibraryPhase::Assets(query) => {
                        session.query_assets(query).await.map(LibraryReply::Assets)
                    }
                    LibraryPhase::Definition(asset) => {
                        let mut query = cell_project::ProjectDomainQuery::new(asset.asset);
                        query
                            .query
                            .kinds
                            .insert("blueprint.definition".parse().unwrap());
                        query.query.limit = Some(2);
                        session
                            .query_domain(query)
                            .await
                            .map(LibraryReply::Definition)
                    }
                };
                (lease, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn library_lease_current(&self, lease: &LibraryLease) -> bool {
        self.behavior_reuse.owner_context.as_ref() == Some(&lease.context)
            && self
                .behavior_read_epoch(
                    lease.context.project,
                    lease.context.asset,
                    lease.context.project_revision,
                    lease.session,
                    lease.context.edit_cursor,
                )
                .unwrap_or(false)
    }
    fn poll_library_read(&mut self) {
        if let Some((at, dispatch)) = self.behavior_reuse.library_retry {
            if web_time::Instant::now() < at {
                return;
            }
            self.behavior_reuse.library_retry = None;
            if dispatch {
                if let Err(error) = self.dispatch_library_read() {
                    self.behavior_reuse.library_status = error;
                    self.behavior_reuse.library_read = None;
                }
                return;
            }
        }
        let event = if let Some(reply) = self.behavior_reuse.library_completion.take() {
            Some(Ok(reply))
        } else {
            self.behavior_reuse.library_tasks.poll()
        };
        let Some(event) = event else {
            return;
        };
        let result = (|| -> Result<(), String> {
            let (lease, result) = event.map_err(|e| e.to_string())?;
            if self
                .behavior_reuse
                .library_read
                .as_ref()
                .is_none_or(|read| read.lease != lease)
            {
                return Ok(());
            }

            match self.behavior_read_epoch(
                lease.context.project,
                lease.context.asset,
                lease.context.project_revision,
                lease.session,
                lease.context.edit_cursor,
            ) {
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    if let Some(read) = self
                        .behavior_reuse
                        .library_read
                        .as_mut()
                        .filter(|read| read.lease == lease && read.retries < 8)
                    {
                        read.retries += 1;
                        self.behavior_reuse.library_retry =
                            Some((read_retry_at(read.retries), false));
                        self.behavior_reuse.library_completion = Some((lease, result));
                        return Ok(());
                    }
                    return Err(error.to_string());
                }
                Err(error) => return Err(error.to_string()),
                Ok(false) => return Err("来源读取已过期，请重新读取".into()),
                Ok(true) => {}
            }
            if self.behavior_reuse.owner_context.as_ref() != Some(&lease.context)
                || self
                    .behavior_reuse
                    .library_read
                    .as_ref()
                    .is_none_or(|r| r.lease != lease)
            {
                return Err("来源读取已过期，请重新读取".into());
            }
            if let Err(error) = &result
                && error.code() == cell_project::ProjectSessionErrorCode::Busy
            {
                let read = self.behavior_reuse.library_read.as_mut().unwrap();
                if read.retries < 8 {
                    read.retries += 1;
                    self.behavior_reuse.library_retry = Some((read_retry_at(read.retries), true));
                    return Ok(());
                }
            }
            let reply = result.map_err(|e| e.to_string())?;
            let read = self.behavior_reuse.library_read.as_mut().unwrap();
            read.retries = 0;
            match reply {
                LibraryReply::Parameters(view) => {
                    let LibraryPhase::Parameters { asset, query } = &mut read.phase else {
                        return Err("来源参数阶段错误".into());
                    };
                    if view.asset != *asset
                        || view.project != lease.context.project
                        || view.project_revision != lease.context.project_revision
                    {
                        return Err("来源参数身份/版本已变化".into());
                    }
                    if self
                        .behavior_reuse
                        .library_selected
                        .and_then(|i| self.behavior_reuse.library_choices.get(i))
                        .is_none_or(|choice| choice.asset != *asset)
                    {
                        return Err("来源选择已改变，忽略旧参数读取".into());
                    }
                    read.pages += 1;
                    read.bytes += serde_json::to_vec(&view.snapshot)
                        .map_err(|e| e.to_string())?
                        .len();
                    read.nodes.extend(view.snapshot.nodes);
                    if read.pages > 16 || read.nodes.len() > 4096 || read.bytes > 4 * 1024 * 1024 {
                        return Err("来源参数超过 4096 项 / 4 MiB 预算".into());
                    }
                    if let Some(cursor) = view.snapshot.next_cursor {
                        query.query.cursor = Some(cursor);
                        return self.dispatch_library_read();
                    }
                    let asset = *asset;
                    let nodes = std::mem::take(&mut read.nodes);
                    self.behavior_reuse.library_read = None;
                    self.install_source_parameters(asset, nodes)?;
                    return Ok(());
                }

                LibraryReply::Navigate(entry) => {
                    let LibraryPhase::Navigate(asset) = read.phase else {
                        return Err("来源导航阶段错误".into());
                    };
                    if entry.asset != asset
                        || entry.kind != blueprint_editor::library_document::library_asset_kind()
                    {
                        return Err("来源资源身份或类型已改变".into());
                    }
                    self.behavior_reuse.library_read = None;
                    let outcome = self
                        .project_controller
                        .open_document(lease.context.project, entry.asset);
                    self.apply_project_outcome(outcome);
                    return Ok(());
                }
                LibraryReply::Assets(page) => {
                    if page.project != lease.context.project
                        || page.project_revision != lease.context.project_revision
                    {
                        return Err("来源目录版本改变".into());
                    }
                    read.pages += 1;
                    read.bytes += page
                        .assets
                        .iter()
                        .map(|a| a.display_name.len() + a.relative_path.as_str().len() + 128)
                        .sum::<usize>();
                    if read.pages > 8
                        || read.bytes > 2 * 1024 * 1024
                        || read.assets.len() + page.assets.len() > 1024
                    {
                        return Err("授权来源列表超出 1024 项 / 2 MiB 预算".into());
                    }
                    read.assets.extend(page.assets);
                    if let Some(cursor) = page.next_cursor {
                        let LibraryPhase::Assets(query) = &mut read.phase else {
                            return Err("来源分页阶段错误".into());
                        };
                        query.cursor = Some(cursor);
                        return self.dispatch_library_read();
                    }
                }
                LibraryReply::Definition(view) => {
                    let LibraryPhase::Definition(asset) = &read.phase else {
                        return Err("来源定义读取阶段错误".into());
                    };
                    if view.project != lease.context.project
                        || view.project_revision != lease.context.project_revision
                        || view.asset != asset.asset
                        || view.snapshot.nodes.len() != 1
                        || view.snapshot.next_cursor.is_some()
                    {
                        return Err("蓝图库定义身份或版本不一致".into());
                    }
                    let node = &view.snapshot.nodes[0];
                    if node.kind.as_str() != "blueprint.definition" {
                        return Err("蓝图库缺少正式定义".into());
                    }
                    read.bytes += node.label.len() + asset.display_name.len() + 256;
                    if read.bytes > 2 * 1024 * 1024 {
                        return Err("来源列表超出响应预算".into());
                    }
                    read.choices.push(LibraryChoice {
                        asset: asset.asset,
                        label: format!("{} · {}（当前已确认版本）", asset.display_name, node.label),
                        definition: node.reference.clone(),
                    });
                }
            }
            if let Some(asset) = read.assets.pop_front() {
                read.phase = LibraryPhase::Definition(asset);
                self.dispatch_library_read()
            } else {
                let read = self.behavior_reuse.library_read.take().unwrap();
                self.behavior_reuse.library_choices = read.choices;
                self.behavior_reuse.library_ready = Some(lease);
                self.behavior_reuse.library_status = format!(
                    "已授权读取 {} 个蓝图库；选择后明确应用。",
                    self.behavior_reuse.library_choices.len()
                );
                Ok(())
            }
        })();
        if let Err(error) = result {
            self.behavior_reuse.library_read = None;
            self.behavior_reuse.library_completion = None;
            self.behavior_reuse.library_retry = None;
            self.behavior_reuse.library_ready = None;
            self.behavior_reuse.library_choices.clear();
            self.behavior_reuse.library_selected = None;
            self.behavior_reuse.library_status = format!("{error}；可点击「读取蓝图库」重试。");
        }
        self.sync_behavior_form();
    }
    fn handle_library_intent(
        &mut self,
        intent: blueprint_editor_frontend::author_members::LibraryFormIntent,
    ) -> Result<(), String> {
        use blueprint_editor_frontend::author_members::LibraryFormIntent as I;
        if matches!(intent, I::Use | I::Extract)
            && (self.behavior_reuse.form.as_ref().is_some_and(|form| {
                form.source_has_composition(self.declarative.runtime().scene())
            }) || self
                .behavior_reuse
                .source_view
                .as_ref()
                .is_some_and(|view| {
                    view.source_has_composition(self.declarative.runtime().scene())
                }))
        {
            return Err("请先结束输入法组合再确认来源".into());
        }
        if matches!(intent, I::Use | I::Extract)
            && self
                .behavior_reuse
                .form
                .as_ref()
                .is_some_and(|form| form.has_draft(self.declarative.runtime().scene()))
        {
            return Err("请先确认或取消声明修改，再改变行为来源".into());
        }
        if matches!(intent, I::Use | I::Extract)
            && self
                .behavior_reuse
                .slot_ui
                .as_ref()
                .is_some_and(|slot| slot.has_draft(self.declarative.runtime().scene()))
        {
            return Err("请先暂存或取消当前参数修改，再确认来源".into());
        }
        match intent {
            I::CancelSource => {
                self.behavior_reuse.source_parameters.clear();
                self.behavior_reuse.source_parameter_asset = None;
                self.behavior_reuse.library_selected = None;
                self.start_behavior_slots_read()
            }
            I::OpenSource => {
                let context = self
                    .current_behavior_owner_context()
                    .ok_or("作者宿主已退休")?;
                let lease = self
                    .behavior_reuse
                    .slot_lease
                    .as_ref()
                    .ok_or("请先读取实例参数与共享来源")?;
                if !self.slot_lease_current(lease) {
                    return Err("共享来源已过期，请重新读取".into());
                }
                let source = self
                    .behavior_reuse
                    .shared_library
                    .clone()
                    .ok_or("当前宿主不是共享来源")?;
                if let Some(pin) = source.pinned_revision {
                    self.behavior_reuse.library_status = format!(
                        "实例使用固定版本 {pin}；此操作明确打开共享库当前版本，查看原事件请用 Inspector 来源入口"
                    );
                }
                if self.behavior_reuse.library_tasks.is_pending() {
                    return Err("来源读取尚未完成".into());
                }
                let (session, revision, generation) = self.behavior_read_source()?;
                if context.project_revision != revision {
                    return Err("来源已过期".into());
                }
                self.behavior_reuse.library_sequence = self
                    .behavior_reuse
                    .library_sequence
                    .checked_add(1)
                    .ok_or("来源代际耗尽")?;
                let lease = LibraryLease {
                    context,
                    session: generation,
                    sequence: self.behavior_reuse.library_sequence,
                };
                self.behavior_reuse.library_read = Some(LibraryRead {
                    lease,
                    session,
                    phase: LibraryPhase::Navigate(source.asset),
                    assets: Default::default(),
                    choices: vec![],
                    pages: 0,
                    bytes: 0,
                    retries: 0,
                    nodes: vec![],
                });
                self.dispatch_library_read()
            }
            I::Slots => self.start_behavior_slots_read(),
            I::Refresh => self.start_library_picker_read(),
            I::Select(index) => {
                if index >= self.behavior_reuse.library_choices.len() {
                    return Err("来源选择已失效".into());
                }
                self.behavior_reuse.library_selected = Some(index);
                self.behavior_reuse.source_parameters.clear();
                self.behavior_reuse.source_parameter_asset = None;
                self.retire_behavior_slot_view("正在读取所选库的参数…");
                self.start_source_parameters_read()
            }
            I::Name(value) => {
                if value.len() > 240 {
                    return Err("资源名称过长".into());
                }
                self.behavior_reuse.library_name = value;
                Ok(())
            }
            I::Use => {
                let lease = self
                    .behavior_reuse
                    .library_ready
                    .clone()
                    .ok_or("请先读取授权来源")?;
                if !self.library_lease_current(&lease) {
                    return Err("来源列表已过期，请重新读取".into());
                }
                let choice = self
                    .behavior_reuse
                    .library_selected
                    .and_then(|i| self.behavior_reuse.library_choices.get(i))
                    .ok_or("请选择蓝图库")?
                    .clone();
                let context = self
                    .current_behavior_owner_context()
                    .ok_or("当前没有可设置来源的作者宿主")?;
                let target = context.target.clone();
                if context != lease.context {
                    return Err("宿主已改变".into());
                }
                let mut args: std::collections::BTreeMap<_, _> = [
                    (
                        "behavior.resource".parse().unwrap(),
                        cell_semantics::SemanticValue::Object(
                            [
                                (
                                    "behavior.asset".parse().unwrap(),
                                    cell_semantics::SemanticValue::Text(choice.asset.to_string()),
                                ),
                                (
                                    "behavior.expected_kind".parse().unwrap(),
                                    cell_semantics::SemanticValue::Text("blueprint_library".into()),
                                ),
                            ]
                            .into(),
                        ),
                    ),
                    (
                        "behavior.definition".parse().unwrap(),
                        cell_semantics::SemanticValue::Reference(Box::new(choice.definition)),
                    ),
                ]
                .into();
                if self.behavior_reuse.source_parameter_asset != Some(choice.asset) {
                    return Err("请等待所选蓝图库参数读取完成".into());
                }
                args.insert(
                    "behavior.rebind".parse().unwrap(),
                    cell_semantics::SemanticValue::Bool(true),
                );
                for (list, operation, symbol, valuekey) in [
                    (
                        "behavior.targets",
                        "behavior.local_bind",
                        "behavior.binding",
                        "behavior.target",
                    ),
                    (
                        "behavior.resources",
                        "behavior.resource_bind",
                        "behavior.binding",
                        "behavior.resource",
                    ),
                    (
                        "behavior.initial_values",
                        "behavior.slot_initial_set",
                        "behavior.variable",
                        "behavior.value",
                    ),
                ] {
                    let rows = self
                        .behavior_reuse
                        .source_parameters
                        .values()
                        .filter(|request| request.operation.as_str() == operation)
                        .map(|request| {
                            cell_semantics::SemanticValue::Object(
                                [
                                    (
                                        symbol.parse().unwrap(),
                                        cell_semantics::SemanticValue::Reference(Box::new(
                                            request.target.clone(),
                                        )),
                                    ),
                                    (
                                        valuekey.parse().unwrap(),
                                        request.arguments[&valuekey
                                            .parse::<cell_semantics::SemanticName>()
                                            .unwrap()]
                                            .clone(),
                                    ),
                                ]
                                .into(),
                            )
                        })
                        .collect();
                    args.insert(
                        list.parse().unwrap(),
                        cell_semantics::SemanticValue::List(rows),
                    );
                }
                let request = cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target,
                    operation: "behavior.source_set".parse().unwrap(),
                    arguments: args,
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                };
                let outcome = self
                    .project_controller
                    .apply_behavior_source_request(context, request);
                self.behavior_reuse.library_status = outcome.status.clone();
                self.apply_project_outcome(outcome);
                self.sync_behavior_form();
                Ok(())
            }
            I::Extract => {
                let (context, target) = self
                    .project_controller
                    .behavior_extraction_context()
                    .ok_or("当前宿主没有可提取的内嵌定义")?;
                if self
                    .behavior_reuse
                    .form
                    .as_ref()
                    .is_none_or(|f| f.context().graph_context() != Some(context))
                {
                    return Err("提取目标已改变".into());
                }
                let request = cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target,
                    operation: "behavior.extract_shared".parse().unwrap(),
                    arguments: Default::default(),
                    expected_revision: Some(context.document_revision),
                    dry_run: false,
                };
                let outcome = self.project_controller.extract_behavior_to_library(
                    context,
                    request,
                    cell_project::ProjectEntryRef::Project {
                        id: context.project,
                    },
                    self.behavior_reuse.library_name.clone(),
                    true,
                );
                self.behavior_reuse.library_status = outcome.status.clone();
                self.apply_project_outcome(outcome);
                self.sync_behavior_form();
                Ok(())
            }
        }
    }
}

#[cfg(all(
    test,
    not(target_arch = "wasm32"),
    not(feature = "memory-authoring-test")
))]
#[path = "behavior_reuse_tests.rs"]
mod tests;

fn read_retry_at(attempt: u8) -> web_time::Instant {
    web_time::Instant::now()
        + std::time::Duration::from_millis(16u64 << attempt.saturating_sub(1).min(3))
}
