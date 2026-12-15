//! Current Blueprint declaration view. The form holds only a disposable Draft;
//! accepted edits use the same Project Command path as the declaration page.
use super::*;
use blueprint_editor_frontend::author_members::{
    AuthorMemberRequest, BlueprintAuthorForm, DeclarationContext, MemberFormEvent,
};
use cell_id::IdGeneratorExt;

#[path = "blueprint_functions/tree.rs"]
mod tree;
pub(super) use tree::FunctionTree;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum MemberPage {
    Functions,
    Variables,
    FunctionTree,
    VariableTree,
}
#[derive(Clone, Copy, PartialEq)]
enum MemberTerminal {
    Accepted,
    Unchanged,
    Rejected,
}
pub(super) struct MemberSubmission {
    request: cell_semantics::SemanticRequestId,
    page: MemberPage,
    source: cell_project::ProjectSessionHandle,
    generation: u64,
    before: DeclarationContext,
    cursor: Option<cell_project::ProjectEditCursor>,
    terminal: Option<MemberTerminal>,
    rejection: Option<String>,
    receipt: Option<crate::blueprint_actions::BlueprintAppliedReceipt>,
    accepted: Option<(
        crate::blueprint_actions::BlueprintEditContext,
        Option<cell_project::ProjectEditCursor>,
    )>,
    #[cfg(test)]
    projection_gate: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl CellEditor {
    pub(super) fn submit_blueprint_member(
        &mut self,
        page: MemberPage,
        context: DeclarationContext,
        intent: AuthorMemberRequest,
    ) {
        if matches!(page, MemberPage::Functions | MemberPage::FunctionTree)
            && !self
                .project_controller
                .blueprint_declaration_semantics_current()
        {
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left =
                    "函数正文已改变；请保留或取消草稿后重新读取，再确认修改。".into()
            });
            return;
        }
        if matches!(
            page,
            MemberPage::Functions | MemberPage::FunctionTree | MemberPage::VariableTree
        ) && (self.project_controller.blueprint_edit_context() != context.graph_context()
            || !self
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    snapshot.project == context.project
                        && snapshot.asset == context.asset
                        && snapshot
                            .author_definition
                            .as_ref()
                            .is_some_and(|definition| definition.id == context.definition)
                })
            || !self.author_surface_is_blueprint()
            || self
                .project_controller
                .active_document()
                .is_none_or(|(asset, _)| asset != context.asset))
        {
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left =
                    "蓝图声明来源已改变，请重新核对当前作者上下文。".into()
            });
            return;
        }
        if self.blueprint_member_submission.is_some() {
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left = "等待原声明提交结果，不能重复确认".into()
            });
            return;
        }
        let origin =
            self.project_controller
                .application_run_source()
                .and_then(|(source, _, generation)| {
                    let cursor = source.author_cursor().map_err(|error| error.to_string())?;
                    Ok(MemberSubmission {
                        request: cell_id::SystemIdGenerator.generate(),
                        page,
                        source,
                        generation,
                        before: context,
                        cursor,
                        terminal: None,
                        rejection: None,
                        receipt: None,
                        accepted: None,
                        #[cfg(test)]
                        projection_gate: None,
                    })
                });
        let submission = match origin {
            Ok(origin) => origin,
            Err(error) => {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                return;
            }
        };
        match page {
            MemberPage::Functions => self
                .blueprint_functions
                .as_mut()
                .unwrap()
                .mark_submitted(&intent),
            MemberPage::Variables => self
                .blueprint_variables
                .as_mut()
                .unwrap()
                .mark_submitted(&intent),
            // The tree panels freeze their own Draft and submission token before dispatch.
            MemberPage::FunctionTree | MemberPage::VariableTree => {}
        }
        let request_id = submission.request;
        self.blueprint_member_submission = Some(submission);
        let request = cell_semantics::SemanticActionRequest {
            request_id,
            target: intent.target,
            operation: intent.operation,
            arguments: intent.arguments,
            expected_revision: Some(context.document_revision),
            dry_run: false,
        };
        let label = match page {
            MemberPage::Functions | MemberPage::FunctionTree => "修改蓝图函数",
            MemberPage::Variables | MemberPage::VariableTree => "修改蓝图变量",
        };
        let outcome = self.project_controller.apply_behavior_author_request(
            context.graph_context().expect("verified declaration graph"),
            request,
            label,
        );
        self.apply_project_outcome(outcome);
    }

    pub(super) fn consume_blueprint_member_outcome(&mut self, outcome: &ProjectControllerOutcome) {
        let Some(pending) = self.blueprint_member_submission.as_mut() else {
            return;
        };
        // This is a receipt for an already-issued author command, not a new Run
        // installation. A fresh revision query can be Busy and would discard
        // the one terminal notification. Check the bound source without I/O.
        if !self
            .project_controller
            .application_source_is_current(&pending.source, pending.generation)
            || pending.source.manifest().project_id != pending.before.project
        {
            return;
        }
        // Only the original command can acknowledge this Draft. Presentation
        // failure, unrelated warnings and unknown write results are not rejection.
        if let Some(receipt) = outcome
            .blueprint_submission
            .as_deref()
            .filter(|receipt| receipt.request == pending.request)
        {
            match receipt.result {
                crate::project_controller::BlueprintSubmissionResult::Accepted {
                    before,
                    cursor,
                } => {
                    pending.terminal = Some(MemberTerminal::Accepted);
                    pending.accepted = Some((before, cursor));
                    pending.receipt = pending
                        .receipt
                        .or_else(|| self.project_controller.blueprint_applied_receipt());
                }
                crate::project_controller::BlueprintSubmissionResult::Unchanged { before }
                    if pending.terminal.is_none()
                        && receipt.binding_generation == pending.generation
                        && pending.before.graph_context() == Some(before) =>
                {
                    pending.terminal = Some(MemberTerminal::Unchanged);
                }
                crate::project_controller::BlueprintSubmissionResult::Rejected
                    if pending.terminal.is_none() =>
                {
                    pending.terminal = Some(MemberTerminal::Rejected);
                    pending.rejection = Some(outcome.status.clone());
                }
                _ => {}
            }
        }
        self.finish_blueprint_member_submission();
    }

    pub(super) fn finish_blueprint_member_submission(&mut self) {
        let Some(pending) = self.blueprint_member_submission.as_ref() else {
            return;
        };
        if pending.generation != self.project_controller.application_session_generation()
            && matches!(
                pending.page,
                MemberPage::FunctionTree | MemberPage::VariableTree
            )
        {
            // The controller owns late command results. A retired panel token
            // cannot be delivered to a new session or block its edits.
            self.blueprint_member_submission = None;
            return;
        }
        if !self
            .project_controller
            .application_source_is_current(&pending.source, pending.generation)
            || pending.source.manifest().project_id != pending.before.project
            || self.project_controller.has_pending_author_operation()
        {
            return;
        }
        #[cfg(test)]
        if pending
            .projection_gate
            .as_ref()
            .is_some_and(|gate| !gate.load(std::sync::atomic::Ordering::SeqCst))
        {
            return;
        }
        let Some(terminal) = pending.terminal else {
            return;
        };
        // The panel correlates this receipt with its frozen submission. Its row data
        // still waits for set_author, including when the active graph has since changed.
        if matches!(
            pending.page,
            MemberPage::FunctionTree | MemberPage::VariableTree
        ) {
            let result = match terminal {
                MemberTerminal::Rejected => Err(pending.rejection.clone().unwrap_or_default()),
                MemberTerminal::Unchanged => Ok(()),
                MemberTerminal::Accepted => {
                    let Some((before, _)) = pending.accepted else {
                        return;
                    };
                    if before.project != pending.before.project
                        || before.asset != pending.before.asset
                        || Some(before.graph)
                            != pending.before.graph_context().map(|scope| scope.graph)
                        || before.document_revision != pending.before.document_revision
                    {
                        return;
                    }
                    Ok(())
                }
            };
            let page = pending.page;
            self.blueprint_member_submission = None;
            if page == MemberPage::FunctionTree {
                self.finish_function_tree_submission(result);
            } else {
                self.finish_variable_tree_submission(result);
            }
            return;
        }
        if matches!(
            terminal,
            MemberTerminal::Rejected | MemberTerminal::Unchanged
        ) {
            let page = pending.page;
            let before = pending.before;
            self.blueprint_member_submission = None;
            let form = match page {
                MemberPage::Functions => self.blueprint_functions.as_mut(),
                MemberPage::Variables => self.blueprint_variables.as_mut(),
                MemberPage::FunctionTree | MemberPage::VariableTree => unreachable!(),
            };
            if let Some(form) = form {
                if terminal == MemberTerminal::Unchanged {
                    form.finish_unchanged_submission(before);
                } else {
                    form.reject_submission();
                }
            }
            return;
        }
        let Some(snapshot) = self.project_controller.blueprint_snapshot() else {
            return;
        };
        let Some(definition) = snapshot.author_definition.as_ref() else {
            return;
        };
        let Some((accepted_before, accepted_cursor)) = pending.accepted else {
            return;
        };
        #[cfg(feature = "memory-authoring-test")]
        if accepted_cursor.is_some() && snapshot.edit_cursor != accepted_cursor {
            return;
        }
        let Some(after_context) = self.project_controller.blueprint_edit_context() else {
            return;
        };
        let receipt = crate::blueprint_actions::BlueprintAppliedReceipt {
            before: accepted_before,
            after: after_context,
        };
        let before = DeclarationContext::from_graph(receipt.before, definition.id);
        let after = DeclarationContext::from_graph(receipt.after, definition.id);
        if before.project != pending.before.project
            || before.asset != pending.before.asset
            || before.definition != pending.before.definition
            || before.graph != pending.before.graph
            || before.document_revision != pending.before.document_revision
        {
            return;
        }
        if after.project != before.project
            || after.asset != before.asset
            || after.definition != before.definition
            || after.graph != before.graph
            || after.document_revision != before.document_revision.saturating_add(1)
            || snapshot.project != receipt.after.project
            || snapshot.asset != receipt.after.asset
            || snapshot.graph != receipt.after.graph
            || snapshot.document_revision != receipt.after.document_revision
            || snapshot.project_revision != receipt.after.project_revision
        {
            return;
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(cursor) = pending.cursor {
            if snapshot.edit_cursor.is_none_or(|after| {
                after.session != cursor.session || after.seq != cursor.seq.saturating_add(1)
            }) {
                return;
            }
        } else if before.project_revision != pending.before.project_revision {
            return;
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        if before.project_revision != pending.before.project_revision {
            return;
        }
        let page = pending.page;
        let definition = definition.clone();
        let form = match page {
            MemberPage::Functions => self.blueprint_functions.as_mut(),
            MemberPage::Variables => self.blueprint_variables.as_mut(),
            MemberPage::FunctionTree | MemberPage::VariableTree => unreachable!(),
        };
        if form.is_some_and(|form| form.accept_submission(before, after, definition)) {
            self.blueprint_member_submission = None;
        }
    }

    #[cfg(test)]
    pub(super) fn blueprint_member_pending_request_for_test(
        &self,
    ) -> Option<cell_semantics::SemanticRequestId> {
        self.blueprint_member_submission
            .as_ref()
            .map(|pending| pending.request)
    }
    #[cfg(test)]
    pub(super) fn pause_blueprint_member_projection_for_test(
        &mut self,
    ) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        let gate = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.blueprint_member_submission
            .as_mut()
            .expect("real submitted declaration")
            .projection_gate = Some(gate.clone());
        gate
    }

    pub(super) fn attach_declaration_editor(&mut self, key: &str) {
        if let Some(index) = self
            .detached_declarations
            .iter()
            .position(|item| item.key == key)
        {
            let editor = self.detached_declarations.remove(index);
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.secondary_side_bar,
                |widget| {
                    let host = widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::SideBarHost>()
                        .unwrap();
                    host.insert_page(host.pages().len(), editor);
                },
            );
        }
    }

    pub(super) fn show_declaration_editor(&mut self, page: MemberPage) {
        if !self.author_surface_is_blueprint() {
            self.set_status_left("请先打开蓝图资源或进入资源 Logic 视图".into());
            return;
        }
        let result = match page {
            MemberPage::Functions => self
                .open_blueprint_functions()
                .map(|()| "function-declarations"),
            MemberPage::Variables => self
                .open_blueprint_variables()
                .map(|()| "variable-declarations"),
            MemberPage::FunctionTree => Ok("blueprint-functions"),
            MemberPage::VariableTree => Ok("blueprint-variables"),
        };
        match result {
            Ok(key) => self.show_blueprint_sidebar_view(key),
            Err(error) => self.set_status_left(error),
        }
    }

    fn open_blueprint_functions(&mut self) -> Result<(), String> {
        if self.project_controller.blueprint_snapshot().is_some()
            && !self
                .project_controller
                .blueprint_declaration_semantics_current()
        {
            if self
                .blueprint_functions
                .as_ref()
                .is_some_and(|form| form.has_draft(self.declarative.runtime().scene()))
            {
                return Err(
                    "节点内容已改变；函数草稿保持原样，请先取消草稿再重新打开函数。".into(),
                );
            }
            self.attach_declaration_editor("function-declarations");
            self.project_controller.request_blueprint_declaration_read();
            self.sync_blueprint_functions();
            // Keep the explicit open intent in the existing visible-tab state.
            // Its normal poll installs the form after the exact read completes.
            return Ok(());
        }
        self.refresh_blueprint_functions(self.blueprint_functions.is_none())
    }

    pub(super) fn refresh_blueprint_functions(&mut self, mut force: bool) -> Result<(), String> {
        // Metadata validation/read completion need not carry the original label.
        // Only a retained terminal plus matching authoritative projection can finish.
        self.finish_blueprint_member_submission();
        if !force
            && self.blueprint_functions.is_none()
            && !self.blueprint_declaration_visible("function-declarations")
        {
            return Ok(());
        }
        if !self
            .project_controller
            .blueprint_declaration_semantics_current()
        {
            self.sync_blueprint_functions();
            return Err("节点内容已改变；保留函数草稿，重新打开函数后读取最新正文。".into());
        }
        if !self.author_surface_is_blueprint() {
            self.sync_blueprint_functions();
            return Err("请先打开蓝图资源或进入资源 Logic 视图".into());
        }
        let Some(context) = self.project_controller.blueprint_edit_context() else {
            self.sync_blueprint_functions();
            return Err("当前蓝图尚未加载".into());
        };
        if !self
            .project_controller
            .active_document()
            .is_some_and(|(asset, _)| asset == context.asset)
        {
            self.sync_blueprint_functions();
            return Err("当前资源与蓝图作者读取未对齐".into());
        }
        let Some(definition) = self
            .project_controller
            .blueprint_snapshot()
            .and_then(|snapshot| snapshot.author_definition.as_ref())
        else {
            self.sync_blueprint_functions();
            return Err("当前蓝图没有可编辑定义".into());
        };
        let definition = definition.clone();
        let declaration = DeclarationContext::from_graph(context, definition.id);
        let mut changed = self
            .blueprint_functions
            .as_ref()
            .is_none_or(|form| form.context() != declaration);
        let has_draft = self
            .blueprint_functions
            .as_ref()
            .is_some_and(|form| form.has_draft(self.declarative.runtime().scene()));
        if (changed || force && has_draft)
            && (!force || has_draft)
            && let Some(form) = self.blueprint_functions.as_mut()
        {
            match form.refresh_unchanged_context(declaration, definition.clone()) {
                Ok(true) => {
                    changed = false;
                    if has_draft {
                        force = false;
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    if form.has_draft(self.declarative.runtime().scene()) {
                        return Err(error);
                    }
                }
            }
        }
        if force || changed {
            let (root, mut form) = BlueprintAuthorForm::new_functions_shared(
                declaration,
                definition.clone(),
                &self.declarative.theme(),
            );
            self.install_blueprint_functions(root)?;
            form.install_rows(&mut self.declarative);
            self.blueprint_functions = Some(form);
        }
        self.sync_blueprint_functions();
        Ok(())
    }

    fn install_blueprint_functions(&mut self, root: eui::WidgetRef) -> Result<(), String> {
        self.attach_declaration_editor("function-declarations");
        let mut result = Ok(());
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.function_declarations_panel,
            |widget| {
                let panel = widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .expect("blueprint functions slot");
                let old_ids = panel.children().map(|child| child.id()).collect::<Vec<_>>();
                for id in old_ids {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map(|_| ())
                    .map_err(|error| error.to_string());
            },
        );
        result
    }

    fn sync_blueprint_functions(&mut self) {
        let availability = self.project_controller.blueprint_member_availability();
        let context = self.project_controller.blueprint_edit_context();
        if let Some(form) = &self.blueprint_functions {
            let unavailable = availability.reason(context, form.declaration_operation(false));
            let enabled = unavailable.is_none()
                && self.project_controller.can_modify_project()
                && self
                    .project_controller
                    .blueprint_declaration_semantics_current()
                && self.blueprint_member_submission.is_none()
                && !self.project_controller.has_pending_operation()
                && self.project_controller.blueprint_edit_context()
                    == form.context().graph_context()
                && self
                    .project_controller
                    .active_document()
                    .is_some_and(|(asset, _)| asset == form.context().asset)
                && self.author_surface_is_blueprint();
            form.sync(
                &mut self.declarative,
                enabled,
                if let Some(reason) = unavailable.as_deref() {
                    reason
                } else if self
                    .project_controller
                    .blueprint_declaration_semantics_current()
                {
                    "修改只保存在当前表单；确认后提交一次作品事务。"
                } else {
                    "节点内容已改变；草稿已保留，请取消草稿后重新打开函数。"
                },
            );
        }
    }

    pub(super) fn handle_blueprint_functions_action(&mut self, action: &eui::UiAction) -> bool {
        let Some(form) = self.blueprint_functions.as_ref() else {
            return false;
        };
        let context = form.context();
        let navigation = form.is_navigation(action);
        if !self
            .project_controller
            .blueprint_declaration_semantics_current()
            && !navigation
        {
            return false;
        }
        let same_scope = self
            .project_controller
            .blueprint_edit_context()
            .is_some_and(|current| {
                current.project == context.project
                    && current.asset == context.asset
                    && context
                        .graph_context()
                        .is_some_and(|original| original.graph == current.graph)
            });
        if (self.project_controller.blueprint_edit_context() != context.graph_context()
            && !(navigation && same_scope))
            || !self
                .project_controller
                .active_document()
                .is_some_and(|(asset, _)| asset == context.asset)
            || !self.author_surface_is_blueprint()
            || self.project_controller.has_pending_operation()
            || (!self.project_controller.can_modify_project() && !form.is_navigation(action))
        {
            return false;
        }
        match self.blueprint_functions.as_mut().unwrap().action(action) {
            Ok(None) => false,
            Ok(Some(MemberFormEvent::OpenGraph(graph))) => {
                if self.project_controller.select_blueprint_graph_target(graph) {
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = "正在打开蓝图函数图".into()
                    });
                }
                true
            }
            Ok(Some(MemberFormEvent::Changed)) => true,
            Ok(Some(MemberFormEvent::Rebuild)) => {
                let root = self
                    .blueprint_functions
                    .as_mut()
                    .unwrap()
                    .rebuild(&self.declarative.theme());
                if let Err(error) = self.install_blueprint_functions(root) {
                    self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                } else {
                    self.blueprint_functions
                        .as_mut()
                        .unwrap()
                        .install_rows(&mut self.declarative);
                }
                self.sync_blueprint_functions();
                true
            }
            Err(error) => {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
                self.sync_blueprint_functions();
                true
            }
            Ok(Some(MemberFormEvent::Submit(intent))) => {
                if self
                    .blueprint_functions
                    .as_ref()
                    .unwrap()
                    .has_composition(self.declarative.runtime().scene())
                {
                    self.with_workbench_mut(|workbench| {
                        workbench.chrome_mut().status_left = "请先结束输入法组合再确认声明".into()
                    });
                    return true;
                }
                self.submit_blueprint_member(MemberPage::Functions, context, intent);
                self.sync_blueprint_functions();
                true
            }
        }
    }
}
