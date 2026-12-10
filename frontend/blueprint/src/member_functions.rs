//! Independently mounted author view of a Blueprint's functions.

use std::{collections::BTreeMap, sync::Arc};

use blueprint_editor::{
    BlueprintDefinition, ExportId, GraphId, InterfaceDeclaration, InterfaceKind, NodeProperty,
    PortDeclaration, behavior::member_ref,
};
use cell_semantics::SemanticValue;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Align, DeclarativeUi, Message, Modal, OverlayPanel, OverlaySlot, Theme, TreeGrid,
    TreeGridColumn, TreeGridRow, TreeGridRowId, UiAction, UiActionKind, UiActionValue,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
};

use crate::{
    author_members::{
        AuthorMemberRequest, BlueprintAuthorForm, DeclarationContext, FUNCTION_CREATE,
        INTERFACE_DELETE, MemberFormEvent,
    },
    blueprint_availability::BlueprintAvailability,
    form_projection as projection,
};

#[cfg(test)]
mod tests;

thread_local! {
    static PANEL: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "member-functions", 1, include_str!("../ui/member-functions.eui.xml"), "",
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
    Create(Box<BlueprintAuthorForm>),
    Delete {
        target: ExportId,
        template: TemplateInstance,
    },
}

impl DialogContent {
    fn operation(&self) -> &'static str {
        match self {
            Self::Create(_) => FUNCTION_CREATE,
            Self::Delete { .. } => INTERFACE_DELETE,
        }
    }

    fn id(&self, key: &str) -> Option<WidgetId> {
        match self {
            Self::Create(form) => form.member_function_control_id(key),
            Self::Delete { template, .. } => template.id(key),
        }
    }
}

struct Dialog {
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
    template: TemplateInstance,
    author: Option<MemberFunctionsAuthor>,
    rows: BTreeMap<TreeGridRowId, ExportId>,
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
                Ok(Box::new(TreeGrid::new(vec![
                    TreeGridColumn::new("名称", 172.0),
                    TreeGridColumn::new("声明", 488.0),
                ])))
            })
            .expect("function tree grid registration");
        let mut template = PANEL.with(|p| {
            p.instantiate(&registry, theme)
                .expect("member functions panel")
        });
        let root = template.take_root();
        (
            root,
            Self {
                template,
                author: None,
                rows: BTreeMap::new(),
                selected: None,
                query: String::new(),
                dialog: None,
                pending: None,
            },
        )
    }

    pub fn control_id(&self, key: &str) -> Option<WidgetId> {
        self.template
            .id(key)
            .or_else(|| self.dialog.as_ref()?.content.id(key))
    }

    /// Returns a field widget from a currently mounted signature row.
    pub fn port_control_id(&self, output: bool, index: usize, key: &str) -> Option<WidgetId> {
        let DialogContent::Create(form) = &self.dialog.as_ref()?.content else {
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
        }
        if self.author.is_some() && !same_document {
            self.pending = None;
            self.selected = None;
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
            && let UiActionValue::Item { id, .. } = action.value
        {
            self.selected = self.rows.contains_key(&id).then_some(id);
            self.sync(ui);
            if action.kind == UiActionKind::Activated && self.selected.is_some() {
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
            self.open_dialog(ui, None)?;
        } else if action.source == self.id("function-remove") {
            let selected = self.selected_function().ok_or("请先选择函数")?;
            self.open_dialog(ui, Some(selected.id))?;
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
        if self.pending.is_some() {
            return Ok(Handled);
        }
        let activated = action.kind == UiActionKind::Activated;
        let cancel = activated && Some(action.source) == self.control_id("member-cancel")
            || action.source == self.id("function-modal") && action.kind == UiActionKind::Dismissed;
        if cancel {
            self.close_dialog(ui)?;
            self.sync(ui);
            return Ok(Handled);
        }
        let apply = activated
            && ["member-apply", "function-confirm-delete"]
                .iter()
                .any(|key| self.control_id(key) == Some(action.source));
        if let Some(reason) = self.dialog_reason() {
            return if apply { Err(reason) } else { Ok(Handled) };
        }
        let dialog = self.dialog.as_mut().expect("active dialog");
        let event = match &mut dialog.content {
            DialogContent::Create(form) => {
                if apply && form.has_composition(ui.runtime().scene()) {
                    return Err("请先结束输入法组合再创建函数".into());
                }
                let action = form.action(action)?;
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
            Some(MemberFormEvent::Submit(request)) => {
                let submission = MemberFunctionsSubmission {
                    token: WidgetId::new_v4(),
                    context: dialog.baseline,
                    request,
                };
                self.pending = Some(Pending {
                    submission: submission.clone(),
                    accepted: false,
                    before: self
                        .author
                        .as_ref()
                        .expect("current author")
                        .definition
                        .clone(),
                });
                self.sync(ui);
                Ok(MemberFunctionsEvent::Submit(submission))
            }
            Some(MemberFormEvent::Changed | MemberFormEvent::Rebuild) => {
                self.sync(ui);
                Ok(Handled)
            }
            _ => Ok(Ignored),
        }
    }

    fn navigate(&self) -> Result<MemberFunctionsEvent, String> {
        if self.pending.is_some() {
            return Err("正在等待函数命令的结果".into());
        }
        let author = self.author.as_ref().ok_or("请先打开蓝图")?;
        let graph = self.selected_graph().ok_or("所选函数没有可打开的实现图")?;
        Ok(MemberFunctionsEvent::Navigate(author.context, graph))
    }

    fn open_dialog(
        &mut self,
        ui: &mut DeclarativeUi,
        target: Option<ExportId>,
    ) -> Result<(), String> {
        let operation = if target.is_some() {
            INTERFACE_DELETE
        } else {
            FUNCTION_CREATE
        };
        if let Some(reason) = self.operation_reason(operation) {
            return Err(reason);
        }
        let author = self.author.as_ref().expect("enabled operation has author");
        let baseline = author.context;
        let (title, content) = if let Some(target) = target {
            let function = function(&author.definition, target).ok_or("函数已从当前蓝图移除")?;
            let mut template = DELETE.with(|p| {
                p.instantiate(&WidgetFactoryRegistry::new(), &ui.theme())
                    .expect("member function confirmation")
            });
            let root = template.take_root();
            let description = format!("删除函数「{}」？", function.name);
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
                        "将删除声明、实现图「{}」及其中的 {} 个节点、{} 条连线。",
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
            ("删除函数", DialogContent::Delete { target, template })
        } else {
            let (root, mut form) = BlueprintAuthorForm::new_member_function(
                baseline,
                author.definition.clone(),
                &ui.theme(),
            );
            self.mount_dialog(ui, Some(root))?;
            form.install_rows(ui);
            ("添加函数", DialogContent::Create(Box::new(form)))
        };
        self.dialog = Some(Dialog { baseline, content });
        projection::label(
            ui.runtime_mut().scene_mut(),
            self.id("function-dialog-title"),
            title,
        );
        self.sync_dialog(ui);
        if let Some(field) = self.control_id("member-name") {
            ui.runtime_mut().scene_mut().request_focus(field);
        }
        Ok(())
    }

    fn close_dialog(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        if let Some(dialog) = self.dialog.take() {
            if let DialogContent::Create(mut form) = dialog.content {
                form.retire_input_composition(ui);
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
        if request.operation.as_str() == FUNCTION_CREATE
            && baseline.checked_add(1) == Some(author.context.document_revision)
            && let Some(function) = author.definition.interfaces.iter().find(|function| {
                function.kind == InterfaceKind::Function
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
        let mut ids = BTreeMap::new();
        let mut kind_rows = BTreeMap::new();
        let group = self.author.as_ref().map(|author| {
            let group = function_group(author.context);
            rows.push(TreeGridRow::new(group, ["函数"]).with_expanded(true));
            let ty = |port: &PortDeclaration| {
                author
                    .definition
                    .type_declaration(port.data_type)
                    .map(|declaration| declaration.name.as_str())
                    .unwrap_or_else(|_| port.data_type.label())
            };
            for function in author
                .definition
                .interfaces
                .iter()
                .filter(|item| item.kind == InterfaceKind::Function)
            {
                let signature = signature_caption(function, ty);
                if !self.query.is_empty()
                    && !function.name.to_lowercase().contains(&self.query)
                    && !signature.to_lowercase().contains(&self.query)
                {
                    continue;
                }
                let id = function_row(author.context, function.id);
                ids.insert(id, function.id);
                rows.push(
                    TreeGridRow::new(id, [function.name.clone(), signature]).with_parent(group),
                );
                for (side, ports) in [("输入", &function.inputs), ("返回", &function.outputs)] {
                    for port in ports {
                        let port_id =
                            TreeGridRowId::new_v5(&id, format!("{side}/{}", port.id).as_bytes());
                        ids.insert(port_id, function.id);
                        kind_rows.insert(port_id, id);
                        rows.push(
                            TreeGridRow::new(
                                port_id,
                                [format!("{side} · {}", port.name), ty(port).to_owned()],
                            )
                            .with_parent(id),
                        );
                    }
                }
            }
            group
        });
        let selected = self.selected.filter(|id| ids.contains_key(id));
        self.selected = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.id("function-grid"), |widget| {
                let grid = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
                grid.set_rows(rows).map_err(|error| error.to_string())?;
                if let Some(group) = group {
                    if selected.is_some() || !self.query.is_empty() {
                        grid.set_expanded(group, true);
                    }
                    if let Some(parent) = selected.and_then(|id| kind_rows.get(&id)) {
                        grid.set_expanded(*parent, true);
                    }
                }
                if grid.selected() != selected {
                    grid.set_selected(selected);
                }
                Ok::<_, String>(grid.selected())
            })
            .ok_or("请先挂载蓝图函数面板")??;
        self.rows = ids;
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
            return Some("打开蓝图后查看其函数".into());
        };
        if self.pending.is_some() {
            return Some("正在等待函数命令的结果".into());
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

    fn sync(&self, ui: &mut DeclarativeUi) {
        let create = self.operation_reason(FUNCTION_CREATE);
        let delete = self.operation_reason(INTERFACE_DELETE);
        let selected = self.selected_function().is_some();
        let scene = ui.runtime_mut().scene_mut();
        projection::button(scene, self.id("function-add"), create.is_none());
        projection::button(
            scene,
            self.id("function-open"),
            self.pending.is_none() && self.selected_graph().is_some(),
        );
        projection::button(
            scene,
            self.id("function-remove"),
            selected && delete.is_none(),
        );
        let status = if self.rows.is_empty() && !self.query.is_empty() {
            "没有匹配的函数"
        } else {
            if selected { delete.as_deref() } else { None }
                .or(create.as_deref())
                .unwrap_or("")
        };
        projection::label(scene, self.id("function-panel-status"), status);
        self.sync_dialog(ui);
    }

    fn sync_dialog(&self, ui: &mut DeclarativeUi) {
        let Some(dialog) = &self.dialog else {
            return;
        };
        let reason = self.dialog_reason();
        let pending = self.pending.is_some();
        let status = reason.as_deref().unwrap_or("");
        match &dialog.content {
            DialogContent::Create(form) => form.sync(ui, reason.is_none(), status),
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

    fn show_error(&self, ui: &mut DeclarativeUi, error: &str) {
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

fn function(definition: &BlueprintDefinition, id: ExportId) -> Option<&InterfaceDeclaration> {
    definition
        .interfaces
        .iter()
        .find(|item| item.id == id && item.kind == InterfaceKind::Function)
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
