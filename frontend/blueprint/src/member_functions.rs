//! Independently mounted author view of a Blueprint's functions and tasks.

use std::{cell::Cell, collections::BTreeMap, sync::Arc};

use blueprint_editor::{
    BlueprintDefinition, ExportId, FunctionPurity, GraphId, InterfaceDeclaration, InterfaceKind,
    InterfaceVisibility, NodeProperty, PortDeclaration, behavior::member_ref,
};
use cell_semantics::SemanticValue;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Align, BoundedSemanticsWidget, DeclarativeUi, Message, Modal, OverlayPanel, OverlaySlot, Theme,
    TreeGrid, TreeGridColumn, TreeGridRow, TreeGridRowId, UiAction, UiActionKind, UiActionValue,
    UiScene, WidgetExt, WidgetFactoryRegistry, WidgetId, WidgetRef, WidgetVisibility,
};

use crate::{
    author_members::{
        AuthorMemberRequest, BlueprintAuthorForm, DeclarationContext, FUNCTION_CREATE,
        INTERFACE_DELETE, MemberCategory, MemberFormEvent, PANEL_TYPES, TASK_CREATE,
    },
    blueprint_availability::BlueprintAvailability,
    blueprint_theme::BlueprintTypePalette,
    form_projection as projection,
};

mod dragging;
pub use dragging::FunctionDrop;
#[cfg(test)]
mod tests;

const ADD_INPUT: &str = "function-add-input";
const INTERFACE_SET: &str = "behavior.interface_set";
const PUBLIC_FUNCTION_LIMIT: &str = "公开函数仅可修改名称和纯度";
const PUBLIC_TASK_LIMIT: &str = "公开任务仅可修改名称";

thread_local! {
    static PANEL: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "member-functions", 3, include_str!("../ui/member-functions.eui.xml"),
        include_str!("../ui/member-tools.eui.css"),
    ).expect("member functions panel");
    static DELETE: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "member-function-delete", 1, include_str!("../ui/member-function-delete.eui.xml"), "",
    ).expect("member function confirmation");
}

/// The host delivers the authorized author projection and operation availability.
#[derive(Clone)]
pub struct MemberFunctionsAuthor {
    pub context: DeclarationContext,
    pub definition: Arc<BlueprintDefinition>,
    pub availability: BlueprintAvailability,
}

/// Execute this request under its frozen author context. Report the result with
/// this same submission and deliver the authoritative projection separately.
#[derive(Clone, PartialEq)]
pub struct MemberFunctionsSubmission {
    token: WidgetId,
    pub context: DeclarationContext,
    pub request: AuthorMemberRequest,
}

pub enum MemberFunctionsEvent {
    Ignored,
    Handled,
    Navigate(DeclarationContext, GraphId),
    Submit(MemberFunctionsSubmission),
}

pub enum MemberFunctionsOutcome {
    Changed,
    Unchanged,
}

enum DialogContent {
    Signature {
        form: Box<BlueprintAuthorForm>,
        existing: bool,
    },
    Delete {
        target: ExportId,
        template: TemplateInstance,
    },
}

impl DialogContent {
    fn operation(&self) -> &'static str {
        match self {
            Self::Signature { form, .. } => form.declaration_operation(false),
            Self::Delete { .. } => INTERFACE_DELETE,
        }
    }

    fn id(&self, key: &str) -> Option<WidgetId> {
        match self {
            Self::Signature { form, .. } => form.member_function_control_id(key),
            Self::Delete { template, .. } => template.id(key),
        }
    }
}

struct Dialog {
    error: Option<String>,
    baseline: DeclarationContext,
    content: DialogContent,
}

struct Pending {
    submission: MemberFunctionsSubmission,
    accepted: bool,
    before: Arc<BlueprintDefinition>,
}

/// The host mounts the root, delivers author state before routing actions and
/// handles navigation and Project Commands. The panel owns only view state.
pub struct MemberFunctionsPanel {
    drag: dragging::DragSource,
    template: TemplateInstance,
    author: Option<MemberFunctionsAuthor>,
    rows: BTreeMap<TreeGridRowId, ExportId>,
    ports: BTreeMap<TreeGridRowId, (bool, usize)>,
    total: usize,
    task_count: usize,
    visible_count: usize,
    grid_width: Cell<f32>,
    searching: bool,
    selected: Option<TreeGridRowId>,
    query: String,
    dialog: Option<Dialog>,
    pending: Option<Pending>,
}

impl MemberFunctionsPanel {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut registry = WidgetFactoryRegistry::new();
        registry
            .register("MemberFunctionsGrid", |_, _| {
                Ok(Box::new(TreeGrid::new(columns(328.))))
            })
            .expect("function tree grid registration");
        let mut template = PANEL.with(|p| {
            p.instantiate(&registry, theme)
                .expect("member functions panel")
        });
        // 动态挂载发生在 Scene 初始化之后，自定义工厂创建的控件也需取得首帧主题。
        let mut root = template.take_root();
        theme.apply_to_subtree(root.as_mut());
        (
            root,
            Self {
                drag: dragging::DragSource::default(),
                template,
                author: None,
                rows: BTreeMap::new(),
                ports: BTreeMap::new(),
                total: 0,
                task_count: 0,
                visible_count: 0,
                grid_width: Cell::new(0.),
                searching: false,
                selected: None,
                query: String::new(),
                dialog: None,
                pending: None,
            },
        )
    }

    pub fn context(&self) -> Option<DeclarationContext> {
        self.author.as_ref().map(|author| author.context)
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut outputs = vec![self.template.output_mut()];
        if let Some(dialog) = self.dialog.as_mut() {
            match &mut dialog.content {
                DialogContent::Signature { form, .. } => outputs.extend(form.outputs_mut()),
                DialogContent::Delete { template, .. } => outputs.push(template.output_mut()),
            }
        }
        outputs
    }

    pub fn has_draft(&self, scene: &UiScene) -> bool {
        self.dialog.as_ref().is_some_and(|dialog| {
            matches!(&dialog.content, DialogContent::Signature { form, .. } if form.has_draft(scene))
        })
    }

    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.pending.is_some() || self.dialog.is_none() {
            return false;
        }
        if let Err(error) = self.close_dialog(ui) {
            self.show_error(ui, &error);
            return false;
        }
        self.sync(ui);
        true
    }

    /// Retain unsubmitted text across a temporary author read gap. Never
    /// permit confirmation without the matching live author projection.
    pub fn suspend(&mut self, ui: &mut DeclarativeUi) {
        if let Some(author) = self.author.as_mut() {
            author.availability.pending = true;
        }
        self.sync(ui);
    }

    /// Preserve definition-level navigation while the new graph is loading.
    /// The host still owns the command receipt, but it must not retarget this tree.
    pub fn suspend_for_graph_change(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        self.close_dialog(ui)?;
        self.pending = None;
        self.suspend(ui);
        Ok(())
    }

    pub fn control_id(&self, key: &str) -> Option<WidgetId> {
        self.template
            .id(key)
            .or_else(|| self.dialog.as_ref()?.content.id(key))
    }

    /// Returns a field widget from a currently mounted signature row.
    pub fn port_control_id(&self, output: bool, index: usize, key: &str) -> Option<WidgetId> {
        let DialogContent::Signature { form, .. } = &self.dialog.as_ref()?.content else {
            return None;
        };
        form.port_control_id(output, index, key)
    }

    /// Returns the stable function row if the current filter includes it.
    pub fn row_id(&self, function: ExportId) -> Option<TreeGridRowId> {
        let id = function_row(self.author.as_ref()?.context, function);
        self.rows.contains_key(&id).then_some(id)
    }

    pub fn set_author(
        &mut self,
        ui: &mut DeclarativeUi,
        author: Option<MemberFunctionsAuthor>,
    ) -> Result<(), String> {
        if let Some(author) = &author
            && (author.context.definition != author.definition.id
                || author
                    .context
                    .graph
                    .is_some_and(|graph| author.definition.graph(graph).is_none()))
        {
            self.set_author(ui, None)?;
            return Err("当前蓝图与函数声明来源不一致".into());
        }
        if self.author.is_none() && author.is_none() {
            self.sync(ui);
            return Ok(());
        }
        let pair = self.author.as_ref().zip(author.as_ref());
        let same_document = pair.is_some_and(|(a, b)| {
            a.context.project == b.context.project
                && a.context.asset == b.context.asset
                && a.context.definition == b.context.definition
        });
        let refresh = !same_document
            || pair.is_some_and(|(a, b)| {
                !Arc::ptr_eq(&a.definition, &b.definition)
                    && (a.definition.interfaces != b.definition.interfaces
                        || a.definition.types != b.definition.types
                        || a.definition.imports != b.definition.imports
                        || a.definition.library_imports != b.definition.library_imports)
            });
        let switched_graph = pair.is_some_and(|(a, b)| a.context.graph != b.context.graph);
        if self.author.is_some() && (!same_document || switched_graph) {
            self.close_dialog(ui)?;
            self.pending = None;
        }
        if self.author.is_some() && !same_document {
            self.selected = None;
            self.searching = false;
            self.clear_search(ui);
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.id("function-feedback"), |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Message>()
                        .unwrap()
                        .destroy(None);
                });
        }
        self.author = author;
        if self.complete_accepted(ui) || refresh {
            self.refresh_rows(ui)?;
        }
        self.sync(ui);
        Ok(())
    }

    /// A rejection leaves the draft in place. While an outcome is unknown the
    /// host must keep its submission in flight and resolve the original request.
    pub fn finish_submission(
        &mut self,
        ui: &mut DeclarativeUi,
        submission: &MemberFunctionsSubmission,
        result: Result<MemberFunctionsOutcome, String>,
    ) {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| &pending.submission == submission && !pending.accepted)
        else {
            return;
        };
        match result {
            Ok(outcome) => {
                if matches!(outcome, MemberFunctionsOutcome::Changed) {
                    pending.accepted = true;
                } else {
                    self.pending = None;
                }
                if let Err(error) = self.close_dialog(ui) {
                    self.show_error(ui, &error);
                }
                if self.complete_accepted(ui)
                    && let Err(error) = self.refresh_rows(ui)
                {
                    self.show_error(ui, &error);
                }
            }
            Err(error) => {
                self.pending = None;
                self.show_error(ui, &error);
            }
        }
        self.sync(ui);
    }

    pub fn action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> MemberFunctionsEvent {
        match self.handle_action(ui, action) {
            Ok(event) => event,
            Err(error) => {
                self.show_error(ui, &error);
                self.sync(ui);
                MemberFunctionsEvent::Handled
            }
        }
    }

    fn handle_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Result<MemberFunctionsEvent, String> {
        use MemberFunctionsEvent::{Handled, Ignored};
        if self.dialog.is_some() {
            return self.dialog_action(ui, action);
        }
        if action.source == self.id("function-toggle-search")
            && action.kind == UiActionKind::Activated
        {
            self.searching = !self.searching;
            if !self.searching {
                self.clear_search(ui);
                self.refresh_rows(ui)?;
            }
            self.sync(ui);
            if self.searching {
                ui.runtime_mut()
                    .scene_mut()
                    .request_focus(self.id("function-search"));
            }
            return Ok(Handled);
        }
        if action.source == self.id("function-pure")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(pure) = action.value
        {
            if let Some(reason) = self.operation_reason(INTERFACE_SET) {
                return Err(reason);
            }
            let selected = self
                .selected_function()
                .filter(|item| item.kind == InterfaceKind::Function)
                .ok_or("请先选择函数")?;
            if pure == (selected.purity == FunctionPurity::Pure) {
                return Ok(Handled);
            }
            let author = self.author.as_ref().unwrap();
            let (_, mut form) = BlueprintAuthorForm::new_member_function(
                author.context,
                author.definition.clone(),
                MemberCategory::Function,
                Some(selected.id),
                &ui.theme(),
            )?;
            return Ok(self.submit(ui, form.function_purity_request(pure)?));
        }
        if action.source == self.id("function-search")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Text(text) = &action.value
        {
            let query = text.trim().to_lowercase();
            if self.query != query {
                self.query = query;
                self.refresh_rows(ui)?;
                self.sync(ui);
            }
            return Ok(Handled);
        }
        if action.source == self.id("function-grid")
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
            && let UiActionValue::Item { id, ref key, .. } = action.value
        {
            if action.kind == UiActionKind::Activated && key.as_deref() == Some(ADD_INPUT) {
                let Some(author) = &self.author else {
                    return Ok(Handled);
                };
                let Some(owner) = self.rows.get(&id) else {
                    return Ok(Handled);
                };
                let row = function_row(author.context, *owner);
                if id != TreeGridRowId::new_v5(&row, "输入".as_bytes()) {
                    return Ok(Handled);
                }
                self.selected = Some(id);
                self.open_dialog(ui, INTERFACE_SET, Some(false))?;
                self.sync(ui);
                return Ok(Handled);
            }
            self.selected = self.rows.contains_key(&id).then_some(id);
            self.sync(ui);
            if action.kind == UiActionKind::Activated && self.selected.is_some() {
                if self.ports.contains_key(&id) && self.operation_reason(INTERFACE_SET).is_none() {
                    self.open_dialog(ui, INTERFACE_SET, None)?;
                    return Ok(Handled);
                }
                return self.navigate();
            }
            return Ok(Handled);
        }
        if action.kind != UiActionKind::Activated {
            return Ok(Ignored);
        }
        if action.source == self.id("function-open") {
            return self.navigate();
        }
        if action.source == self.id("function-add") {
            self.open_dialog(ui, FUNCTION_CREATE, None)?;
        } else if action.source == self.id("function-add-task") {
            self.open_dialog(ui, TASK_CREATE, None)?;
        } else if action.source == self.id("function-remove") {
            self.open_dialog(ui, INTERFACE_DELETE, None)?;
        } else if action.source == self.id("function-edit") {
            self.open_dialog(ui, INTERFACE_SET, None)?;
        } else if action.source == self.id("function-add-input")
            || action.source == self.id("function-add-output")
        {
            self.open_dialog(
                ui,
                INTERFACE_SET,
                Some(action.source == self.id("function-add-output")),
            )?;
        } else {
            return Ok(Ignored);
        }
        self.sync(ui);
        Ok(Handled)
    }

    fn dialog_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Result<MemberFunctionsEvent, String> {
        use MemberFunctionsEvent::{Handled, Ignored};
        let content = &self.dialog.as_ref().unwrap().content;
        let inline = content.operation() == FUNCTION_CREATE;
        let enter = matches!(content, DialogContent::Signature { form, .. } if form.is_inline_submit(action));
        let activated = action.kind == UiActionKind::Activated;
        let cancel = inline
            && action.source == self.id("function-grid")
            && action.kind == UiActionKind::EditCancelled
            || activated && Some(action.source) == self.control_id("member-cancel")
            || !inline
                && action.source == self.id("function-modal")
                && action.kind == UiActionKind::Dismissed;
        let apply = enter
            || activated
                && ["member-apply", "function-confirm-delete"]
                    .iter()
                    .any(|key| self.control_id(key) == Some(action.source));
        if self.pending.is_some() {
            return Ok(if apply || cancel || !inline {
                Handled
            } else {
                Ignored
            });
        }
        if cancel {
            self.close_dialog(ui)?;
            self.sync(ui);
            return Ok(Handled);
        }
        if let Some(reason) = self.dialog_reason() {
            return if apply {
                Err(reason)
            } else {
                Ok(if inline { Ignored } else { Handled })
            };
        }
        if apply
            && let Some(Dialog {
                content: DialogContent::Signature { form, .. },
                ..
            }) = &self.dialog
            && !form.has_composition(ui.runtime().scene())
            && form.unchanged_member_function()
        {
            self.close_dialog(ui)?;
            self.sync(ui);
            return Ok(Handled);
        }
        let dialog = self.dialog.as_mut().expect("active dialog");
        let event = match &mut dialog.content {
            DialogContent::Signature { form, .. } => {
                if apply && form.has_composition(ui.runtime().scene()) {
                    return Err("请先结束输入法组合再确认".into());
                }
                if form.public_function_signature()
                    && !apply
                    && !["member-name", "member-pure"]
                        .iter()
                        .any(|key| form.member_function_control_id(key) == Some(action.source))
                {
                    return Ok(Ignored);
                }
                let action = if enter {
                    Some(MemberFormEvent::Submit(form.request(false)?))
                } else {
                    form.action(action)?
                };
                if matches!(action, Some(MemberFormEvent::Rebuild)) {
                    form.rebuild_port_rows(ui);
                }
                action
            }
            DialogContent::Delete { target, .. } => apply.then(|| {
                MemberFormEvent::Submit(AuthorMemberRequest {
                    operation: INTERFACE_DELETE.parse().unwrap(),
                    target: member_ref(
                        dialog.baseline.asset.into_raw(),
                        dialog.baseline.definition,
                        "interfaces",
                        *target,
                    ),
                    arguments: Default::default(),
                })
            }),
        };
        match event {
            Some(MemberFormEvent::Submit(request)) => Ok(self.submit(ui, request)),
            Some(MemberFormEvent::Changed | MemberFormEvent::Rebuild) => {
                dialog.error = None;
                self.sync(ui);
                Ok(Handled)
            }
            _ => Ok(Ignored),
        }
    }

    fn submit(
        &mut self,
        ui: &mut DeclarativeUi,
        request: AuthorMemberRequest,
    ) -> MemberFunctionsEvent {
        let author = self.author.as_ref().expect("checked declaration source");
        let submission = MemberFunctionsSubmission {
            token: WidgetId::new_v4(),
            context: self
                .dialog
                .as_ref()
                .map_or(author.context, |dialog| dialog.baseline),
            request,
        };
        self.pending = Some(Pending {
            submission: submission.clone(),
            accepted: false,
            before: author.definition.clone(),
        });
        self.sync(ui);
        MemberFunctionsEvent::Submit(submission)
    }

    fn navigate(&self) -> Result<MemberFunctionsEvent, String> {
        if self.pending.is_some() {
            return Err("正在等待声明命令的结果".into());
        }
        let author = self.author.as_ref().ok_or("请先打开蓝图")?;
        let graph = self.selected_graph().ok_or("所选声明没有可打开的实现图")?;
        Ok(MemberFunctionsEvent::Navigate(author.context, graph))
    }

    fn open_dialog(
        &mut self,
        ui: &mut DeclarativeUi,
        operation: &'static str,
        append: Option<bool>,
    ) -> Result<(), String> {
        if let Some(reason) = self.operation_reason(operation) {
            return Err(reason);
        }
        if (operation == INTERFACE_DELETE || append.is_some())
            && let Some(item) = self.selected_function()
            && item.visibility == InterfaceVisibility::Public
        {
            return Err(public_limit(item.kind == InterfaceKind::Task).into());
        }
        let author = self.author.as_ref().expect("enabled operation has author");
        let baseline = author.context;
        let mut focus = self.selected.and_then(|id| self.ports.get(&id)).copied();
        let (title, content) = if operation == INTERFACE_DELETE {
            let function = self.selected_function().ok_or("请先选择函数或任务")?;
            let target = function.id;
            let mut template = DELETE.with(|p| {
                p.instantiate(&WidgetFactoryRegistry::new(), &ui.theme())
                    .expect("member function confirmation")
            });
            let root = template.take_root();
            let title = if function.kind == InterfaceKind::Task {
                "删除任务"
            } else {
                "删除函数"
            };
            let description = format!("{title}「{}」？", function.name);
            let body = function
                .graph
                .and_then(|graph| {
                    author
                        .definition
                        .graphs
                        .iter()
                        .find(|item| item.id == graph)
                })
                .map(|graph| {
                    format!(
                        "同时删除实现图「{}」\n{} 个节点，{} 条连线",
                        graph.name,
                        graph.data.nodes.len(),
                        graph.data.connections.len()
                    )
                })
                .unwrap_or_else(|| "此声明没有可读取的实现图。".into());
            let uses = reference_summary(author, function);
            self.mount_dialog(ui, Some(root))?;
            let scene = ui.runtime_mut().scene_mut();
            for (key, text) in [
                ("function-delete-description", description),
                ("function-delete-graph", body),
                ("function-delete-usages", uses),
            ] {
                projection::label(scene, template.id(key).unwrap(), &text);
            }
            (title, DialogContent::Delete { target, template })
        } else {
            let existing = operation == INTERFACE_SET;
            let (task, target) = if existing {
                let selected = self.selected_function().ok_or("请先选择函数或任务")?;
                (selected.kind == InterfaceKind::Task, Some(selected.id))
            } else {
                focus = None;
                (operation == TASK_CREATE, None)
            };
            let category = if task {
                MemberCategory::Task
            } else {
                MemberCategory::Function
            };
            let (root, mut form) = BlueprintAuthorForm::new_member_function(
                baseline,
                author.definition.clone(),
                category,
                target,
                &ui.theme(),
            )?;
            if let Some(output) = append {
                let selected = self.selected_function().ok_or("请先选择函数或任务")?;
                focus = Some((
                    output,
                    if output {
                        selected.outputs.len()
                    } else {
                        selected.inputs.len()
                    },
                ));
                form.append_member_row(output)?;
            }
            if form.public_function_signature() {
                focus = None;
            }
            if operation == FUNCTION_CREATE {
                projection::inline_editor(ui, self.id("function-grid"), None, Some(root))?;
            } else {
                self.mount_dialog(ui, Some(root))?;
            }
            form.install_rows(ui);
            if task {
                let scene = ui.runtime_mut().scene_mut();
                projection::update::<eui::Visibility>(
                    scene,
                    form.member_function_control_id("member-pure-visible")
                        .unwrap(),
                    |w| w.visibility() != WidgetVisibility::Collapsed,
                    |w| w.set_visibility(WidgetVisibility::Collapsed),
                );
                projection::update::<eui::TextInput>(
                    scene,
                    form.member_function_control_id("member-name").unwrap(),
                    |_| true,
                    |w| w.set_placeholder("输入任务名"),
                );
            }
            let title = match append {
                Some(true) => "添加输出参数",
                Some(false) => "添加输入参数",
                None if task && existing => "编辑任务",
                None if task => "新建任务",
                None if existing => "编辑函数",
                _ => "新建函数",
            };
            (
                title,
                DialogContent::Signature {
                    form: Box::new(form),
                    existing,
                },
            )
        };
        self.dialog = Some(Dialog {
            baseline,
            content,
            error: None,
        });
        if operation != FUNCTION_CREATE {
            projection::label(
                ui.runtime_mut().scene_mut(),
                self.id("function-dialog-title"),
                title,
            );
        }
        self.sync_dialog(ui);
        if let Some(field) = focus
            .and_then(|(output, index)| self.port_control_id(output, index, "row-name"))
            .or_else(|| self.control_id("member-name"))
        {
            ui.runtime_mut().scene_mut().request_focus(field);
        }
        Ok(())
    }

    fn close_dialog(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        if let Some(dialog) = self.dialog.take() {
            if let DialogContent::Signature { mut form, .. } = dialog.content {
                form.retire_input_composition(ui);
                if form.declaration_operation(false) == FUNCTION_CREATE {
                    return projection::inline_editor(ui, self.id("function-grid"), None, None);
                }
            }
            self.mount_dialog(ui, None)?;
            projection::update::<Modal>(
                ui.runtime_mut().scene_mut(),
                self.id("function-modal"),
                Modal::is_visible,
                |modal| modal.set_visible(false),
            );
        }
        Ok(())
    }

    fn mount_dialog(&self, ui: &mut DeclarativeUi, root: Option<WidgetRef>) -> Result<(), String> {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.id("function-dialog-content"), |widget| {
                let holder = widget.as_any_mut().downcast_mut::<OverlayPanel>().unwrap();
                let old: Vec<_> = holder.children().map(|child| child.id()).collect();
                for id in old {
                    holder.remove_child(id);
                }
                if let Some(root) = root {
                    holder
                        .add_child(
                            root,
                            OverlaySlot {
                                horizontal: Align::Stretch,
                                vertical: Align::Stretch,
                                ..OverlaySlot::default()
                            },
                        )
                        .map_err(|error| error.to_string())?;
                }
                Ok(())
            })
            .ok_or("请先挂载蓝图函数面板")?
    }

    fn complete_accepted(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(author) = &self.author else {
            return false;
        };
        let Some(pending) = self.pending.as_ref().filter(|p| p.accepted) else {
            return false;
        };
        let baseline = pending.submission.context.document_revision;
        if author.context.document_revision <= baseline {
            return false;
        }
        let request = &pending.submission.request;
        let kind = match request.operation.as_str() {
            FUNCTION_CREATE => Some(InterfaceKind::Function),
            TASK_CREATE => Some(InterfaceKind::Task),
            _ => None,
        };
        if let Some(kind) = kind
            && baseline.checked_add(1) == Some(author.context.document_revision)
            && let Some(function) = author.definition.interfaces.iter().find(|function| {
                function.kind == kind
                    && request.arguments.get("behavior.name")
                        == Some(&SemanticValue::Text(function.name.clone()))
                    && !pending
                        .before
                        .interfaces
                        .iter()
                        .any(|old| old.id == function.id)
            })
        {
            self.selected = Some(function_row(author.context, function.id));
            self.clear_search(ui);
        }
        self.pending = None;
        true
    }

    fn refresh_rows(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        let mut rows = Vec::new();
        let mut draggable = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let mut ports = BTreeMap::new();
        let mut first = None;
        let mut selected_owner = None;
        let mut total = 0;
        let mut task_count = 0;
        let mut visible_count = 0;
        if let Some(author) = self.author.as_ref() {
            let ty = |port: &PortDeclaration| {
                PANEL_TYPES
                    .iter()
                    .find(|(_, ty)| *ty == port.data_type)
                    .map(|(name, _)| *name)
                    .or_else(|| {
                        author
                            .definition
                            .type_declaration(port.data_type)
                            .ok()
                            .map(|declaration| declaration.name.as_str())
                    })
                    .unwrap_or_else(|| port.data_type.label())
            };
            for (index, function) in author
                .definition
                .interfaces
                .iter()
                .enumerate()
                .filter(|(_, item)| is_callable(item.kind))
            {
                total += 1;
                task_count += usize::from(function.kind == InterfaceKind::Task);
                use cell_icons::builtin::editor::{FUNCTION_ASYNC, FUNCTION_IMPURE, FUNCTION_PURE};
                let (kind, icon) = match (function.kind, function.purity) {
                    (InterfaceKind::Task, _) => ("异步任务", FUNCTION_ASYNC),
                    (_, FunctionPurity::Pure) => ("纯函数", FUNCTION_PURE),
                    _ => ("非纯函数", FUNCTION_IMPURE),
                };
                if !self.query.is_empty()
                    && !function.name.to_lowercase().contains(&self.query)
                    && kind != self.query
                    && !(function.kind == InterfaceKind::Task && kind.contains(&self.query))
                    && !signature_caption(function, ty)
                        .to_lowercase()
                        .contains(&self.query)
                {
                    continue;
                }
                visible_count += 1;
                let id = function_row(author.context, function.id);
                draggable.insert(id, index);
                first.get_or_insert(id);
                if self.selected.and_then(|row| self.rows.get(&row)) == Some(&function.id) {
                    selected_owner = Some(id);
                }
                ids.insert(id, function.id);
                rows.push(
                    TreeGridRow::new(id, [function.name.as_str(), kind])
                        .with_icon(icon)
                        .with_expanded(
                            first == Some(id)
                                || !self.query.is_empty()
                                || self.selected == Some(id),
                        ),
                );
                for (output, side, parameters) in [
                    (false, "输入", &function.inputs),
                    (true, "输出", &function.outputs),
                ] {
                    let group = TreeGridRowId::new_v5(&id, side.as_bytes());
                    ids.insert(group, function.id);
                    let mut row =
                        TreeGridRow::new(group, [format!("{side}  {}", parameters.len())])
                            .with_parent(id)
                            .with_expanded(true);
                    if !output
                        && function.visibility != InterfaceVisibility::Public
                        && parameters.len() < 256
                    {
                        row = row.with_hover_action(ADD_INPUT, cell_icons::builtin::actions::ADD);
                    }
                    rows.push(row);
                    for (index, port) in parameters.iter().enumerate() {
                        let port_id = TreeGridRowId::new_v5(&group, port.id.to_string().as_bytes());
                        ids.insert(port_id, function.id);
                        ports.insert(port_id, (output, index));
                        rows.push(
                            TreeGridRow::new(port_id, [port.name.as_str(), ty(port)])
                                .with_cell_marker(1, BlueprintTypePalette::marker(port.data_type))
                                .with_parent(group),
                        );
                    }
                }
            }
        }
        // Removing a selected port should leave its function selected. Jumping
        // to a different function would retarget the next toolbar action.
        let selected = self
            .selected
            .filter(|id| ids.contains_key(id))
            .or(selected_owner)
            .or(first);
        let search_result = selected_owner.or(first).filter(|_| !self.query.is_empty());
        self.selected = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.id("function-grid"), |widget| {
                let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
                grid.set_rows(rows).map_err(|error| error.to_string())?;
                // set_rows preserves a user's collapsed branches, even if the
                // only match of a new query is a parameter inside one of them.
                if let Some(id) = search_result {
                    grid.set_expanded(id, true);
                    for side in ["输入", "输出"] {
                        grid.set_expanded(TreeGridRowId::new_v5(&id, side.as_bytes()), true);
                    }
                }
                if grid.selected() != selected {
                    grid.set_selected(selected);
                }
                Ok::<_, String>(grid.selected())
            })
            .ok_or("请先挂载蓝图函数面板")??;
        self.reset_drag_rows(ui, draggable);
        self.rows = ids;
        self.ports = ports;
        self.visible_count = visible_count;
        self.total = total;
        self.task_count = task_count;
        Ok(())
    }

    fn selected_function(&self) -> Option<&InterfaceDeclaration> {
        function(
            &self.author.as_ref()?.definition,
            *self.rows.get(&self.selected?)?,
        )
    }

    fn selected_graph(&self) -> Option<GraphId> {
        let graph = self.selected_function()?.graph?;
        self.author.as_ref()?.definition.graph(graph)?;
        Some(graph)
    }

    fn operation_reason(&self, operation: &str) -> Option<String> {
        let Some(author) = &self.author else {
            return Some("打开蓝图后查看函数和任务".into());
        };
        if self.pending.is_some() {
            return Some("正在等待声明命令的结果".into());
        }
        author
            .availability
            .reason(author.context.graph_context(), operation)
    }

    fn dialog_reason(&self) -> Option<String> {
        let dialog = self.dialog.as_ref()?;
        if self.pending.is_none()
            && self.author.as_ref().map(|author| author.context) != Some(dialog.baseline)
        {
            return Some("作者版本已变化，请取消后重新打开".into());
        }
        self.operation_reason(dialog.content.operation())
    }

    fn sync(&mut self, ui: &mut DeclarativeUi) {
        self.sync_drag_source(ui);
        let create = self.operation_reason(FUNCTION_CREATE);
        let create_task = self.operation_reason(TASK_CREATE);
        let delete = self.operation_reason(INTERFACE_DELETE);
        let selected = self.selected_function();
        let task = selected.is_some_and(|item| item.kind == InterfaceKind::Task);
        let update = self.operation_reason(INTERFACE_SET);
        let idle = !self
            .dialog
            .as_ref()
            .is_some_and(|d| d.content.operation() == FUNCTION_CREATE);
        let editable = idle && selected.is_some() && update.is_none();
        let public = selected.is_some_and(|item| item.visibility == InterfaceVisibility::Public);
        let scene = ui.runtime_mut().scene_mut();
        let grid = self.id("function-grid");
        let width = scene
            .with_widget(grid, |widget| widget.bounds().width().round())
            .unwrap_or_default();
        if width > 0. && width != self.grid_width.replace(width) {
            scene.with_widget_mut_preserving_structure(grid, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_columns(columns(width));
            });
        }
        let heading = if self.task_count == 0 {
            "函数"
        } else if self.task_count == self.total {
            "任务"
        } else {
            "共"
        };
        let count = if self.query.is_empty() {
            format!("{heading}  {}", self.total)
        } else {
            format!("{heading}  {}/{}", self.visible_count, self.total)
        };
        projection::label(scene, self.id("function-count"), &count);
        let pure = !task && selected.is_some_and(|item| item.purity == FunctionPurity::Pure);
        let can_toggle = editable && !task;
        projection::update::<eui::Checkbox>(
            scene,
            self.id("function-pure"),
            |w| w.is_checked() != pure || w.is_enabled() != can_toggle,
            |w| {
                w.set_checked(pure);
                w.set_enabled(can_toggle);
            },
        );
        projection::button(scene, self.id("function-edit"), editable);
        projection::button(
            scene,
            self.id("function-add-input"),
            editable && !public && selected.is_some_and(|item| item.inputs.len() < 256),
        );
        projection::button(
            scene,
            self.id("function-add-output"),
            editable && !public && selected.is_some_and(|item| item.outputs.len() < 256),
        );
        projection::button(scene, self.id("function-toggle-search"), idle);
        projection::button(scene, self.id("function-add"), idle && create.is_none());
        projection::button(
            scene,
            self.id("function-add-task"),
            idle && create_task.is_none(),
        );
        projection::button(
            scene,
            self.id("function-open"),
            idle && self.pending.is_none() && self.selected_graph().is_some(),
        );
        projection::button(
            scene,
            self.id("function-remove"),
            idle && selected.is_some() && !public && delete.is_none(),
        );
        let remove = if task {
            "删除选中任务"
        } else {
            "删除选中函数"
        };
        for (key, text) in [
            ("function-edit", if task { "编辑任务" } else { "编辑函数" }),
            ("function-remove", remove),
        ] {
            projection::update::<eui::Button>(
                scene,
                self.id(key),
                |w| w.semantics().label.as_deref() != Some(text),
                |w| w.set_semantics_label(Some(text.into())),
            );
        }
        projection::update::<eui::Tooltip>(
            scene,
            self.id("function-remove-tip"),
            |w| w.title() != remove,
            |w| {
                w.set_title(remove);
            },
        );
        let status = if self.rows.is_empty() && !self.query.is_empty() {
            "没有匹配的函数或任务"
        } else {
            selected
                .and(update.as_deref())
                .or(create.as_deref().and(create_task.as_deref()))
                .unwrap_or(if self.total == 0 {
                    "暂无函数或任务，点击 + 新建"
                } else if public {
                    public_limit(task)
                } else {
                    ""
                })
        };
        projection::label(scene, self.id("function-panel-status"), status);
        for (key, show) in [
            ("function-search-visible", idle && self.searching),
            ("function-signature-visible", idle && selected.is_some()),
            ("function-pure-visible", !task),
            ("function-panel-status-visible", idle && !status.is_empty()),
        ] {
            let visibility = if show {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
            };
            projection::update::<eui::Visibility>(
                scene,
                self.id(key),
                |w| w.visibility() != visibility,
                |w| w.set_visibility(visibility),
            );
        }
        self.sync_dialog(ui);
    }

    fn sync_dialog(&self, ui: &mut DeclarativeUi) {
        let Some(dialog) = &self.dialog else {
            return;
        };
        let reason = self.dialog_reason();
        let pending = self.pending.is_some();
        let inline = dialog.content.operation() == FUNCTION_CREATE;
        let status = reason
            .as_deref()
            .or(dialog.error.as_deref())
            .unwrap_or(if inline {
                "Enter 创建 · Esc 取消"
            } else {
                ""
            });
        match &dialog.content {
            DialogContent::Signature { form, existing } => {
                let hint = if status.is_empty() && form.public_function_signature() {
                    public_limit(form.is_task())
                } else {
                    status
                };
                form.sync(ui, reason.is_none(), hint);
                let text = if *existing { "确认修改" } else { "创建" };
                projection::update::<eui::Button>(
                    ui.runtime_mut().scene_mut(),
                    form.member_function_control_id("member-apply").unwrap(),
                    |button| button.label() != text,
                    |button| button.set_label(text),
                );
            }
            DialogContent::Delete { template, .. } => {
                let scene = ui.runtime_mut().scene_mut();
                projection::label(
                    scene,
                    template.id("function-delete-status").unwrap(),
                    status,
                );
                projection::button(
                    scene,
                    template.id("function-confirm-delete").unwrap(),
                    reason.is_none(),
                );
            }
        }
        let scene = ui.runtime_mut().scene_mut();
        projection::button(scene, dialog.content.id("member-cancel").unwrap(), !pending);
        if inline {
            return;
        }
        projection::update::<Modal>(
            scene,
            self.id("function-modal"),
            |modal| !modal.is_visible() || modal.style().dismiss_on_escape == pending,
            |modal| {
                modal.set_visible(true);
                modal.set_dismiss_on_escape(!pending);
            },
        );
    }

    fn clear_search(&mut self, ui: &mut DeclarativeUi) {
        self.query.clear();
        let search = self.id("function-search");
        let scene = ui.runtime_mut().scene_mut();
        scene.retire_widget_edit_session(search, true);
        projection::input(scene, search, "", false);
    }

    fn show_error(&mut self, ui: &mut DeclarativeUi, error: &str) {
        if let Some(dialog) = &mut self.dialog
            && dialog.content.operation() == FUNCTION_CREATE
        {
            dialog.error = Some(error.into());
            return;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.id("function-feedback"), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Message>()
                    .unwrap()
                    .error(error);
            });
    }

    fn id(&self, key: &str) -> WidgetId {
        self.template.id(key).expect("function panel control")
    }
}

fn columns(width: f32) -> Vec<TreeGridColumn> {
    let usable = (width - 10.).max(0.);
    let name = (usable * 0.55).round();
    vec![
        TreeGridColumn::new("名称", name),
        TreeGridColumn::new("类型", usable - name),
    ]
}

fn function(definition: &BlueprintDefinition, id: ExportId) -> Option<&InterfaceDeclaration> {
    definition
        .interfaces
        .iter()
        .find(|item| item.id == id && is_callable(item.kind))
}

fn is_callable(kind: InterfaceKind) -> bool {
    matches!(kind, InterfaceKind::Function | InterfaceKind::Task)
}

fn public_limit(task: bool) -> &'static str {
    if task {
        PUBLIC_TASK_LIMIT
    } else {
        PUBLIC_FUNCTION_LIMIT
    }
}

fn function_group(context: DeclarationContext) -> TreeGridRowId {
    TreeGridRowId::new_v5(
        &TreeGridRowId::NAMESPACE_OID,
        format!(
            "{}/{}/{}/functions",
            context.project, context.asset, context.definition
        )
        .as_bytes(),
    )
}

fn function_row(context: DeclarationContext, function: ExportId) -> TreeGridRowId {
    TreeGridRowId::new_v5(&function_group(context), function.to_string().as_bytes())
}

fn signature_caption<'a>(
    function: &InterfaceDeclaration,
    ty: impl Fn(&PortDeclaration) -> &'a str,
) -> String {
    let caption = |ports: &[PortDeclaration]| {
        ports
            .iter()
            .map(|port| format!("{}: {}", port.name, ty(port)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "({}) → ({})",
        caption(&function.inputs),
        caption(&function.outputs)
    )
}

fn reference_summary(author: &MemberFunctionsAuthor, function: &InterfaceDeclaration) -> String {
    let mut total = 0;
    let mut locations = Vec::new();
    for graph in &author.definition.graphs {
        if function.graph == Some(graph.id) {
            continue;
        }
        for node in &graph.data.nodes {
            let references = match &node.property {
                NodeProperty::Export(id) => *id == Some(function.id),
                NodeProperty::Collection(property) => property.body == Some(function.id),
                NodeProperty::Parameter(id) => {
                    function.inputs.iter().any(|port| Some(port.id) == *id)
                }
                _ => false,
            };
            if references {
                total += 1;
                if locations.len() < 4 {
                    locations.push(format!("{} / {}", graph.name, node.title));
                }
            }
        }
    }
    if total == 0 {
        "当前蓝图的其他图未发现调用；确认时将验证依赖。".into()
    } else {
        format!(
            "当前蓝图的其他图有 {total} 处引用：\n{}",
            locations.join("\n")
        )
    }
}
