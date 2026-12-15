//! Independently mounted author view of instance and current-graph variables.

use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use blueprint_editor::{
    AuthorValue, BlueprintDefinition, GraphId, GraphTarget, LocalVariableDeclaration,
    LocalVariableId, NodeProperty, PinType, TypeDeclaration, TypeDeclarationKind, VariableId,
    behavior::member_ref,
};
use cell_semantics::SemanticValue;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Align, Button, DeclarativeUi, Message, Modal, OverlayPanel, OverlaySlot, Theme, TreeGrid,
    TreeGridColumn, TreeGridRow, TreeGridRowId, Typography, UiAction, UiActionKind, UiActionValue,
    WidgetExt, WidgetFactoryRegistry, WidgetId, WidgetRef, WidgetVisibility,
};

use crate::{
    author_members::{
        AuthorMemberRequest, AuthorMemberSelection, BlueprintAuthorForm, DeclarationContext,
        LOCAL_CREATE, LOCAL_DELETE, LOCAL_SET, MemberCategory, MemberFormEvent, PANEL_TYPES,
        VARIABLE_CREATE, VARIABLE_DELETE, VARIABLE_SET, scalar_text,
    },
    blueprint_actions::BlueprintVariableDrop,
    blueprint_availability::BlueprintAvailability,
    blueprint_surface::CanvasGeometry,
    blueprint_theme::BlueprintTypePalette,
    form_projection as projection,
};

mod dragging;
mod references;
#[cfg(test)]
mod tests;

const NAME_CELL: &str = "variable-name";
const TYPE_CELL: &str = "variable-type";
const DEFAULT_CELL: &str = "variable-default";

thread_local! {
    static PANEL: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "member-variables", 4, include_str!("../ui/member-variables.eui.xml"),
        include_str!("../ui/member-tools.eui.css"),
    ).expect("member variables panel");
    static DELETE: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "member-variable-delete", 1, include_str!("../ui/member-variable-delete.eui.xml"), "",
    ).expect("member variable confirmation");
}

/// The host's live author projection and operation availability. Update it before
/// routing UI actions when the active document, revision or permissions change.
#[derive(Clone)]
pub struct MemberVariablesAuthor {
    pub context: DeclarationContext,
    pub definition: Arc<BlueprintDefinition>,
    pub availability: BlueprintAvailability,
}

/// The host executes the existing declaration command under this exact author
/// context and reports its outcome with the same submission token.
#[derive(Clone, PartialEq)]
pub struct MemberVariablesSubmission {
    token: WidgetId,
    pub context: DeclarationContext,
    pub request: AuthorMemberRequest,
}

pub enum MemberVariablesEvent {
    Ignored,
    Handled,
    Submit(MemberVariablesSubmission),
}

/// Distinguishes an accepted author edit from a successful no-op receipt.
pub enum MemberVariablesOutcome {
    Changed,
    Unchanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberKey {
    Instance(VariableId),
    Local(GraphId, LocalVariableId),
}

impl MemberKey {
    pub(crate) fn reference(self, context: DeclarationContext) -> cell_semantics::SemanticRef {
        match self {
            Self::Instance(id) => variable_ref(context, id),
            Self::Local(graph, id) => blueprint_editor::local_authoring::local_ref(
                context.asset.into_raw(),
                context.definition,
                graph,
                id,
            ),
        }
    }

    fn row(self, context: DeclarationContext) -> TreeGridRowId {
        match self {
            Self::Instance(id) => row_id(context, id),
            Self::Local(graph, id) => TreeGridRowId::new_v5(
                &group_id(context),
                format!("graphs/{graph}/locals/{id}").as_bytes(),
            ),
        }
    }

    fn name(self, definition: &BlueprintDefinition, context: DeclarationContext) -> Option<&str> {
        match self {
            Self::Instance(id) => definition
                .variables
                .iter()
                .find(|item| item.id == id)
                .map(|v| v.name.as_str()),
            Self::Local(graph, id) if Some(graph) == context.graph => locals(definition, context)
                .iter()
                .find(|item| item.id == id)
                .map(|v| v.name.as_str()),
            _ => None,
        }
    }
}

fn locals(
    definition: &BlueprintDefinition,
    context: DeclarationContext,
) -> &[LocalVariableDeclaration] {
    context
        .graph
        .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
        .map_or(&[], |graph| graph.locals.as_slice())
}

#[derive(Clone, Copy)]
enum Operation {
    Create,
    CreateLocal,
    Edit(MemberKey),
    Delete(MemberKey),
}

impl Operation {
    fn name(self) -> &'static str {
        match self {
            Self::Create => VARIABLE_CREATE,
            Self::CreateLocal => LOCAL_CREATE,
            Self::Edit(MemberKey::Local(..)) => LOCAL_SET,
            Self::Delete(MemberKey::Local(..)) => LOCAL_DELETE,
            Self::Edit(_) => VARIABLE_SET,
            Self::Delete(_) => VARIABLE_DELETE,
        }
    }

    fn variable(self) -> Option<MemberKey> {
        match self {
            Self::Create | Self::CreateLocal => None,
            Self::Edit(id) | Self::Delete(id) => Some(id),
        }
    }

    fn is_local(self) -> bool {
        matches!(self, Self::CreateLocal) || matches!(self.variable(), Some(MemberKey::Local(..)))
    }
}

enum DialogContent {
    Edit {
        form: Box<BlueprintAuthorForm>,
        original: Option<AuthorMemberRequest>,
    },
    Delete {
        template: TemplateInstance,
        request: AuthorMemberRequest,
    },
}

struct Dialog {
    error: Option<String>,
    operation: Operation,
    baseline: DeclarationContext,
    content: DialogContent,
}

struct Pending {
    submission: MemberVariablesSubmission,
    accepted: bool,
}

/// The host mounts the returned root in its EUI scene and forwards semantic
/// actions. The panel only manages selection and disposable declaration drafts.
pub struct MemberVariablesPanel {
    template: TemplateInstance,
    author: Option<MemberVariablesAuthor>,
    visible: Rc<BTreeMap<TreeGridRowId, MemberKey>>,
    selected: Option<MemberKey>,
    selection_before_gap: Option<TreeGridRowId>,
    query: String,
    searching: bool,
    grid_width: f32,
    reference_navigation: bool,
    default_editing_enabled: bool,
    dialog: Option<Dialog>,
    pending: Option<Pending>,
    drag: dragging::DragSource,
}

impl MemberVariablesPanel {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut registry = WidgetFactoryRegistry::new();
        registry
            .register("MemberVariablesGrid", |_, _| {
                Ok(Box::new(TreeGrid::new(columns(328.))))
            })
            .expect("member tree grid registration");
        let mut template = PANEL.with(|p| {
            p.instantiate(&registry, theme)
                .expect("member variables panel")
        });
        // 动态挂载发生在 Scene 初始化之后，自定义工厂创建的控件也需取得首帧主题。
        let mut root = template.take_root();
        theme.apply_to_subtree(root.as_mut());
        (
            root,
            Self {
                template,
                author: None,
                visible: Rc::default(),
                selected: None,
                selection_before_gap: None,
                query: String::new(),
                searching: false,
                grid_width: 328.,
                reference_navigation: false,
                default_editing_enabled: true,
                dialog: None,
                pending: None,
                drag: dragging::DragSource::default(),
            },
        )
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut outputs = vec![self.template.output_mut()];
        if let Some(dialog) = &mut self.dialog {
            match &mut dialog.content {
                DialogContent::Edit { form, .. } => outputs.extend(form.outputs_mut()),
                DialogContent::Delete { template, .. } => outputs.push(template.output_mut()),
            }
        }
        outputs
    }

    pub fn has_draft(&self, scene: &eui::UiScene) -> bool {
        matches!(self.dialog.as_ref().map(|dialog| &dialog.content),
            Some(DialogContent::Edit { form, .. }) if form.has_draft(scene))
    }

    pub fn context(&self) -> Option<DeclarationContext> {
        self.author.as_ref().map(|author| author.context)
    }

    /// Bind drags to the current editable canvas before routing input. Clear the
    /// geometry when either view is unavailable or the host input gate closes.
    pub fn set_drop_geometry(&mut self, ui: &mut DeclarativeUi, geometry: Option<CanvasGeometry>) {
        if self.drag.set_geometry(geometry) {
            self.sync_drag_source(ui);
        }
    }

    /// Discrete releases that crossed the drag threshold. The host checks the
    /// live canvas hit and context before passing them to the canvas.
    pub fn take_variable_drops(&mut self) -> Vec<BlueprintVariableDrop> {
        self.drag.take_drops()
    }

    /// Running or pausing a preview must not turn a default edit into a live-value write.
    /// Only retire unconfirmed cell editors; never discard an in-flight command.
    pub fn set_default_editing_enabled(&mut self, ui: &mut DeclarativeUi, enabled: bool) {
        self.default_editing_enabled = enabled;
        if !enabled
            && matches!(
                self.dialog.as_ref().map(|d| &d.content),
                Some(DialogContent::Edit { .. })
            )
        {
            self.cancel_unconfirmed_draft(ui);
        }
    }

    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) {
        if self.pending.is_none() && self.dialog.is_some() {
            if let Err(error) = self.close_dialog(ui) {
                self.show_error(ui, &error);
            }
            self.sync(ui);
        }
    }

    /// Preserve the current draft and input focus while the host is qualifying
    /// the same source. A suspended view cannot submit a declaration.
    pub fn suspend(&mut self, ui: &mut DeclarativeUi) {
        if let Some(author) = &mut self.author {
            author.availability.pending = true;
            self.sync(ui);
        }
    }

    /// Keep the definition's tree while discarding draft controls and any
    /// selection change awaiting a receipt from the previous graph.
    pub fn suspend_for_graph_change(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        self.close_dialog(ui)?;
        self.pending = None;
        self.suspend(ui);
        Ok(())
    }

    /// Returns the currently mounted widget ID, including the active dialog's fields.
    pub fn control_id(&self, key: &str) -> Option<WidgetId> {
        self.template
            .id(key)
            .or_else(|| match &self.dialog.as_ref()?.content {
                DialogContent::Edit { form, .. } => form.member_variable_control_id(key),
                DialogContent::Delete { template, .. } => template.id(key),
            })
    }

    /// The stable tree row for a variable currently visible under this source and search.
    pub fn row_id(&self, variable: VariableId) -> Option<TreeGridRowId> {
        let row = row_id(self.author.as_ref()?.context, variable);
        self.visible.contains_key(&row).then_some(row)
    }

    /// An unqualified projection must not keep any editable data. Preserve only
    /// the scoped row key and a frozen create receipt for the next authorized
    /// read. No form or author projection survives, and no command is replayed.
    pub fn clear_for_read_gap(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        if let Some(author) = &self.author {
            let selection = self.selected.map(|id| id.row(author.context));
            let create = self.pending.take().filter(|p| {
                matches!(
                    p.submission.request.operation.as_str(),
                    VARIABLE_CREATE | LOCAL_CREATE
                )
            });
            self.set_author(ui, None)?;
            self.selection_before_gap = selection;
            self.pending = create;
        }
        Ok(())
    }

    pub fn set_author(
        &mut self,
        ui: &mut DeclarativeUi,
        author: Option<MemberVariablesAuthor>,
    ) -> Result<(), String> {
        if let Some(author) = &author
            && (author.context.definition != author.definition.id
                || author
                    .context
                    .graph
                    .is_some_and(|graph| author.definition.graph(graph).is_none()))
        {
            self.set_author(ui, None)?;
            return Err("当前蓝图与声明来源不一致".into());
        }
        if author.is_none() {
            // Explicit session reset also retires a receipt between reads.
            self.selection_before_gap = None;
            self.pending = None;
        } else if let (Some(pending), Some(next)) = (&self.pending, &author) {
            let previous = pending.submission.context;
            if !same_document(previous, next.context) || previous.graph != next.context.graph {
                self.pending = None;
            }
        }
        let current = self.author.as_ref();
        if current.is_none() && author.is_none() {
            return Ok(());
        }
        let pair = current.zip(author.as_ref());
        let same_source = pair.is_some_and(|(a, b)| same_document(a.context, b.context));
        let switched_graph = pair.is_some_and(|(a, b)| a.context.graph != b.context.graph);
        let refresh_rows = !same_source
            || switched_graph
            || pair.is_some_and(|(a, b)| {
                !Arc::ptr_eq(&a.definition, &b.definition)
                    && (a.definition.variables != b.definition.variables
                        || locals(&a.definition, a.context) != locals(&b.definition, b.context)
                        || a.definition.bindings != b.definition.bindings
                        || a.definition.types != b.definition.types
                        || a.definition.imports != b.definition.imports
                        || a.definition.library_imports != b.definition.library_imports)
            });
        if current.is_some() && (!same_source || switched_graph) {
            self.close_dialog(ui)?;
            self.pending = None;
        }
        if self.author.is_some() && !same_source {
            self.selected = None;
            self.clear_search(ui);
            let feedback = self.id("member-feedback");
            let scene = ui.runtime_mut().scene_mut();
            scene.with_widget_mut(feedback, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Message>()
                    .unwrap()
                    .destroy(None);
            });
        }
        self.author = author;
        if self.complete_accepted(ui) || refresh_rows {
            self.refresh_rows(ui)?;
        }
        self.sync(ui);
        Ok(())
    }

    /// Reports the Project Command outcome. Only a matching pending operation
    /// can change this panel. The next accepted author projection updates rows.
    /// An error means definite rejection. Keep the submission in flight while
    /// the host resolves an unknown result.
    pub fn finish_submission(
        &mut self,
        ui: &mut DeclarativeUi,
        submission: &MemberVariablesSubmission,
        result: Result<MemberVariablesOutcome, String>,
    ) {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|p| &p.submission == submission && !p.accepted)
        else {
            return;
        };
        match result {
            Ok(outcome) => {
                if matches!(outcome, MemberVariablesOutcome::Changed) {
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

    pub fn action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> MemberVariablesEvent {
        match self.handle_action(ui, action) {
            Ok(event) => event,
            Err(error) => {
                self.show_error(ui, &error);
                self.sync(ui);
                MemberVariablesEvent::Handled
            }
        }
    }

    fn handle_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Result<MemberVariablesEvent, String> {
        use MemberVariablesEvent::{Handled, Ignored};
        let activated = action.kind == UiActionKind::Activated;
        if let Some(dialog) = self.dialog.as_ref() {
            let cancel = action.kind == UiActionKind::EditCancelled
                && action.source == self.id("member-grid")
                && matches!(dialog.content, DialogContent::Edit { .. })
                || matches!(&dialog.content, DialogContent::Edit { form, .. } if form.default_only()
                    && action.kind == UiActionKind::EditCancelled && form.is_default_number(action.source))
                || activated && Some(action.source) == self.control_id("member-cancel")
                || action.source == self.id("member-modal")
                    && action.kind == UiActionKind::Dismissed;
            if cancel && self.pending.is_none() {
                self.close_dialog(ui)?;
                self.sync(ui);
                return Ok(Handled);
            }
            let enter = action.kind == UiActionKind::Submitted
                && ["member-name", "member-initial"]
                    .iter()
                    .any(|key| self.control_id(key) == Some(action.source));
            let operation = dialog.operation;
            let baseline = dialog.baseline;
            let unavailable = self.dialog_reason();
            let apply = enter
                || activated
                    && ["member-apply", "member-confirm-delete"]
                        .iter()
                        .any(|key| self.control_id(key) == Some(action.source));
            if let Some(reason) = unavailable {
                // This inline row must not swallow actions from the other pane.
                return if !apply {
                    Ok(Ignored)
                } else if self.pending.is_some() {
                    Ok(Handled)
                } else {
                    Err(reason)
                };
            }
            let event = match &mut self.dialog.as_mut().expect("active dialog").content {
                DialogContent::Edit { form, .. } => {
                    if (apply || form.default_only() && action.kind == UiActionKind::Submitted)
                        && form.has_composition(ui.runtime().scene())
                    {
                        return Err("请先结束输入法组合再确认声明".into());
                    }
                    if enter {
                        Some(MemberFormEvent::Submit(form.request(false)?))
                    } else {
                        form.action(action)?
                    }
                }
                DialogContent::Delete { request, .. } => {
                    apply.then(|| MemberFormEvent::Submit(request.clone()))
                }
            };
            return match event {
                Some(MemberFormEvent::Submit(request)) => {
                    self.submit(ui, baseline, operation, request)
                }
                Some(MemberFormEvent::Rebuild) => {
                    let Some(Dialog {
                        content: DialogContent::Edit { form, .. },
                        ..
                    }) = self.dialog.as_mut()
                    else {
                        unreachable!("only an edit form rebuilds");
                    };
                    let root = form.rebuild(&ui.theme());
                    self.dialog.as_mut().unwrap().error = None;
                    projection::inline_editor(
                        ui,
                        self.id("member-grid"),
                        operation.variable().map(|key| key.row(baseline)),
                        Some(root),
                    )?;
                    self.sync_dialog(ui, true);
                    if let Some(field) = self.control_id("member-name") {
                        projection::focus_text(ui.runtime_mut().scene_mut(), field);
                    }
                    Ok(Handled)
                }
                Some(MemberFormEvent::Changed) => {
                    self.dialog.as_mut().unwrap().error = None;
                    self.sync(ui);
                    if Some(action.source) == self.control_id("member-type")
                        && let Some(field) = self.control_id("member-name")
                    {
                        ui.runtime_mut().scene_mut().request_focus(field);
                    }
                    Ok(Handled)
                }
                _ => Ok(Ignored),
            };
        }

        if action.source == self.id("member-search")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Text(query) = &action.value
        {
            let query = query.trim().to_lowercase();
            if self.query != query {
                self.query = query;
                self.refresh_rows(ui)?;
                self.sync(ui);
            }
            return Ok(Handled);
        }
        if activated && action.source == self.id("member-toggle-search") {
            if self.searching {
                self.clear_search(ui);
                self.refresh_rows(ui)?;
            } else {
                self.searching = true;
            }
            self.sync(ui);
            if self.searching {
                ui.runtime_mut()
                    .scene_mut()
                    .request_focus(self.id("member-search"));
            }
            return Ok(Handled);
        }
        if action.source == self.id("member-grid")
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
            && let UiActionValue::Item { id, ref key, .. } = action.value
        {
            self.selected = self.visible.get(&id).copied();
            if activated && let Some(variable) = self.selected {
                let operation = Operation::Edit(variable);
                match key.as_deref() {
                    Some(DEFAULT_CELL)
                        if self.default_editing_enabled
                            && self.operation_reason(operation).is_none() =>
                    {
                        self.open_dialog(ui, operation, true)?
                    }
                    None | Some(NAME_CELL | TYPE_CELL)
                        if self.operation_reason(operation).is_none() =>
                    {
                        self.open_dialog(ui, operation, false)?;
                        if key.as_deref() == Some(TYPE_CELL)
                            && let Some(field) = self.control_id("member-type")
                        {
                            let scene = ui.runtime_mut().scene_mut();
                            scene.request_focus(field);
                            projection::edit::<eui::Select, _>(scene, field, |select| {
                                select.set_open(true)
                            });
                        }
                    }
                    _ => {}
                }
            }
            self.sync(ui);
            return Ok(Handled);
        }
        if activated {
            let operation = if action.source == self.id("member-add") {
                Some(Operation::Create)
            } else if action.source == self.id("member-add-local") {
                Some(Operation::CreateLocal)
            } else if action.source == self.id("member-edit") {
                self.selected.map(Operation::Edit)
            } else if action.source == self.id("member-remove") {
                self.selected.map(Operation::Delete)
            } else {
                None
            };
            if let Some(operation) = operation {
                self.open_dialog(ui, operation, false)?;
                self.sync(ui);
                return Ok(Handled);
            }
        }
        Ok(Ignored)
    }

    fn id(&self, name: &str) -> WidgetId {
        self.template.id(name).expect("member variables control")
    }

    fn clear_search(&mut self, ui: &mut DeclarativeUi) {
        self.query.clear();
        self.searching = false;
        let search = self.id("member-search");
        let scene = ui.runtime_mut().scene_mut();
        scene.retire_widget_edit_session(search, true);
        projection::input(scene, search, "", false);
    }

    fn refresh_rows(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        let mut rows = Vec::new();
        let mut visible = BTreeMap::new();
        if let Some(author) = self.author.as_ref() {
            let graph_locals = locals(&author.definition, author.context);
            let instances = author.definition.variables.iter().map(|v| {
                (
                    MemberKey::Instance(v.id),
                    v.name.as_str(),
                    v.data_type,
                    &v.default,
                )
            });
            let scoped = graph_locals.iter().map(|v| {
                (
                    MemberKey::Local(author.context.graph.expect("local owner"), v.id),
                    v.name.as_str(),
                    v.data_type,
                    &v.default,
                )
            });
            let groups = author
                .context
                .graph
                .filter(|_| !graph_locals.is_empty())
                .map(|graph| {
                    let root = group_id(author.context);
                    (
                        root,
                        TreeGridRowId::new_v5(&root, graph.to_string().as_bytes()),
                    )
                });
            let mut group = None;
            for (key, name, data_type, value) in instances.chain(scoped) {
                let declaration = nominal_type(&author.definition, data_type);
                let ty =
                    declaration.map_or_else(|| type_name(data_type), |item| item.name.as_str());
                if !self.query.is_empty()
                    && !name.to_lowercase().contains(&self.query)
                    && !ty.to_lowercase().contains(&self.query)
                    && !data_type.label().to_lowercase().contains(&self.query)
                {
                    continue;
                }
                let summary = default_caption(value, declaration, &author.definition);
                let id = key.row(author.context);
                visible.insert(id, key);
                let mut row = TreeGridRow::new(id, [name, ty, &summary])
                    .with_cell_marker(1, BlueprintTypePalette::marker(data_type));
                if let Some((instances, scoped)) = groups {
                    let (parent, label) = match key {
                        MemberKey::Instance(_) => (instances, "实例变量"),
                        MemberKey::Local(..) => (scoped, "局部变量"),
                    };
                    if group != Some(parent) {
                        rows.push(TreeGridRow::new(parent, [label, "", ""]).with_expanded(true));
                        group = Some(parent);
                    }
                    row = row.with_parent(parent);
                }
                rows.push(row);
                let limit = rows.len().saturating_add(64);
                append_components(&mut rows, id, value, &author.definition, 0, limit);
            }
        }
        let selected = self
            .selected
            .and_then(|id| self.author.as_ref().map(|author| id.row(author.context)))
            .or_else(|| self.selection_before_gap.take())
            .filter(|id| visible.contains_key(id));
        self.selected = selected.and_then(|id| visible.get(&id).copied());
        let grid_id = self.id("member-grid");
        self.drag.retire(ui, grid_id);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(grid_id, |widget| -> Result<(), String> {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .expect("member grid");
                grid.set_rows(rows).map_err(|error| error.to_string())?;
                if grid.selected() != selected {
                    grid.set_selected(selected);
                }
                Ok(())
            })
            .ok_or("请先挂载成员变量面板")??;
        self.visible = Rc::new(visible);
        Ok(())
    }

    fn operation_reason(&self, operation: Operation) -> Option<String> {
        let Some(author) = &self.author else {
            return Some("打开蓝图后查看其成员变量".into());
        };
        if self.pending.is_some() {
            return Some("正在等待声明命令的结果".into());
        }
        if !self.default_editing_enabled && !matches!(operation, Operation::Delete(_)) {
            return Some("运行或试跑期间不能编辑变量声明".into());
        }
        if operation.is_local() && author.context.graph.is_none() {
            return Some("请先打开局部变量所属的图".into());
        }
        if operation
            .variable()
            .is_some_and(|id| id.name(&author.definition, author.context).is_none())
        {
            return Some("变量已从当前蓝图移除".into());
        }
        author
            .availability
            .reason(author.context.graph_context(), operation.name())
    }

    fn dialog_reason(&self) -> Option<String> {
        let dialog = self.dialog.as_ref()?;
        if self.author.as_ref().map(|author| author.context) != Some(dialog.baseline) {
            return Some("作者版本已变化，请取消草稿后重新编辑".into());
        }
        self.operation_reason(dialog.operation)
    }

    fn open_dialog(
        &mut self,
        ui: &mut DeclarativeUi,
        operation: Operation,
        default_only: bool,
    ) -> Result<(), String> {
        if let Some(reason) = self.operation_reason(operation) {
            return Err(reason);
        }
        let author = self.author.as_ref().expect("operation requires author");
        let baseline = author.context;
        let variable = operation
            .variable()
            .and_then(|id| id.name(&author.definition, author.context));
        let selection = AuthorMemberSelection {
            context: baseline,
            category: if operation.is_local() {
                MemberCategory::Local
            } else {
                MemberCategory::Variable
            },
            target: operation.variable().map(|key| key.reference(baseline)),
            graph: None,
        };
        let (edit_root, form) = BlueprintAuthorForm::new_member_variable(
            &selection,
            author.definition.clone(),
            default_only,
            &ui.theme(),
        )?;
        let content = match operation {
            Operation::Delete(id) => {
                let mut template = DELETE.with(|p| {
                    p.instantiate(&WidgetFactoryRegistry::new(), &ui.theme())
                        .expect("member variable confirmation")
                });
                let root = template.take_root();
                let request = form.request(true)?;
                let member = variable.expect("delete target is current");
                let description = format!("删除变量「{member}」？");
                let usages = reference_summary(&author.definition, id);
                self.mount_dialog_content(ui, Some(root))?;
                let scene = ui.runtime_mut().scene_mut();
                for (key, text) in [
                    ("member-delete-description", description),
                    ("member-delete-usages", usages),
                ] {
                    projection::update::<Typography>(
                        scene,
                        template.id(key).unwrap(),
                        |widget| widget.text_content() != text,
                        |widget| widget.set_text(text.as_str()),
                    );
                }
                projection::label(scene, self.id("member-dialog-title"), "删除变量");
                DialogContent::Delete { template, request }
            }
            Operation::Create | Operation::CreateLocal | Operation::Edit(_) => {
                let anchor = operation.variable().map(|key| key.row(baseline));
                projection::inline_editor(ui, self.id("member-grid"), anchor, Some(edit_root))?;
                if default_only {
                    let ty = form.variable_type();
                    let label = nominal_type(&author.definition, ty)
                        .map_or_else(|| type_name(ty), |item| item.name.as_str());
                    let scene = ui.runtime_mut().scene_mut();
                    projection::label(
                        scene,
                        form.member_variable_control_id("member-context-name")
                            .unwrap(),
                        variable.unwrap_or_default(),
                    );
                    projection::label(
                        scene,
                        form.member_variable_control_id("member-context-type")
                            .unwrap(),
                        label,
                    );
                }
                DialogContent::Edit {
                    original: anchor.and_then(|_| form.request(false).ok()),
                    form: Box::new(form),
                }
            }
        };
        self.dialog = Some(Dialog {
            operation,
            baseline,
            content,
            error: None,
        });
        self.sync_dialog(ui, true);
        if default_only
            && let Some(Dialog {
                content: DialogContent::Edit { form, .. },
                ..
            }) = &mut self.dialog
        {
            form.focus_default(ui.runtime_mut().scene_mut());
        } else if let Some(field) = self.control_id("member-name") {
            projection::focus_text(ui.runtime_mut().scene_mut(), field);
        }
        Ok(())
    }

    fn close_dialog(&mut self, ui: &mut DeclarativeUi) -> Result<(), String> {
        if let Some(dialog) = self.dialog.take() {
            if let DialogContent::Edit { mut form, .. } = dialog.content {
                form.retire_input_composition(ui);
                return projection::inline_editor(ui, self.id("member-grid"), None, None);
            }
            self.mount_dialog_content(ui, None)?;
            projection::update::<Modal>(
                ui.runtime_mut().scene_mut(),
                self.id("member-modal"),
                Modal::is_visible,
                |modal| modal.set_visible(false),
            );
        }
        Ok(())
    }

    fn mount_dialog_content(
        &self,
        ui: &mut DeclarativeUi,
        root: Option<WidgetRef>,
    ) -> Result<(), String> {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.id("member-dialog-content"), |widget| {
                let holder = widget
                    .as_any_mut()
                    .downcast_mut::<OverlayPanel>()
                    .expect("member dialog");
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
            .ok_or("请先挂载成员变量面板")?
    }

    fn submit(
        &mut self,
        ui: &mut DeclarativeUi,
        baseline: DeclarationContext,
        operation: Operation,
        request: AuthorMemberRequest,
    ) -> Result<MemberVariablesEvent, String> {
        if let Some(reason) = self.dialog_reason() {
            return Err(reason);
        }
        let target = match operation {
            Operation::Create => blueprint_editor::behavior::definition_ref(
                baseline.asset.into_raw(),
                baseline.definition,
            ),
            Operation::CreateLocal => blueprint_editor::graph_semantic_ref(
                baseline.asset.into_raw(),
                GraphTarget::Definition {
                    definition: baseline.definition,
                    graph: baseline.graph.ok_or("局部变量所属图已关闭")?,
                },
            ),
            Operation::Edit(key) | Operation::Delete(key) => key.reference(baseline),
        };
        if request.operation.as_str() != operation.name() || request.target != target {
            return Err("变量操作或声明身份已变化".into());
        }
        if matches!(self.dialog.as_ref().map(|dialog| &dialog.content),
            Some(DialogContent::Edit { original: Some(original), .. }) if original == &request
        ) {
            self.close_dialog(ui)?;
            self.sync(ui);
            return Ok(MemberVariablesEvent::Handled);
        }
        // Use the exact spelling and scope of the frozen request, including
        // declarations hidden by a search. The command still validates every edit.
        let author = self.author.as_ref().expect("a ready dialog has an author");
        if let Some((key, name)) = matching_variable_row(author, &request)
            && Some(key) != operation.variable()
        {
            if let Some(field) = self.control_id("member-name") {
                projection::focus_text(ui.runtime_mut().scene_mut(), field);
            }
            let scope = if operation.is_local() {
                "局部"
            } else {
                "实例"
            };
            return Err(format!("{scope}变量 {name} 已存在，请换个名称"));
        }
        let submission = MemberVariablesSubmission {
            token: TreeGridRowId::new_v4(),
            context: baseline,
            request,
        };
        self.pending = Some(Pending {
            submission: submission.clone(),
            accepted: false,
        });
        self.sync(ui);
        Ok(MemberVariablesEvent::Submit(submission))
    }

    fn complete_accepted(&mut self, ui: &mut DeclarativeUi) -> bool {
        let Some(author) = &self.author else {
            return false;
        };
        let Some(pending) = &self.pending else {
            return false;
        };
        if !pending.accepted
            || author.context.document_revision <= pending.submission.context.document_revision
        {
            return false;
        }
        let request = &pending.submission.request;
        if matches!(request.operation.as_str(), VARIABLE_CREATE | LOCAL_CREATE)
            && let Some((key, _)) = matching_variable_row(author, request)
        {
            self.selected = Some(key);
            self.selection_before_gap = None;
            self.clear_search(ui);
        }
        self.pending = None;
        true
    }

    fn sync(&mut self, ui: &mut DeclarativeUi) {
        self.sync_drag_source(ui);
        let create_reason = self.operation_reason(Operation::Create);
        let local_reason = self.operation_reason(Operation::CreateLocal);
        let edit_reason = self
            .selected
            .map(|id| self.operation_reason(Operation::Edit(id)));
        let delete_reason = self
            .selected
            .map(|id| self.operation_reason(Operation::Delete(id)));
        let scene = ui.runtime_mut().scene_mut();
        let grid = self.id("member-grid");
        let width = scene
            .with_widget(grid, |widget| widget.bounds().width().round())
            .unwrap_or_default();
        if width > 0. && width != self.grid_width {
            self.grid_width = width;
            scene.with_widget_mut_preserving_structure(grid, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_columns(columns(width));
            });
        }
        let total = self.author.as_ref().map_or(0, |author| {
            author.definition.variables.len() + locals(&author.definition, author.context).len()
        });
        let count = if self.query.is_empty() {
            format!("变量  {total}")
        } else {
            format!("变量  {}/{total}", self.visible.len())
        };
        projection::label(scene, self.id("member-count"), &count);
        let idle = self.dialog.is_none();
        projection::button(scene, self.id("member-toggle-search"), idle);
        projection::button(
            scene,
            self.id("member-references"),
            idle && self.selected.is_some(),
        );
        projection::button(
            scene,
            self.id("member-add"),
            idle && create_reason.is_none(),
        );
        projection::button(
            scene,
            self.id("member-add-local"),
            idle && local_reason.is_none(),
        );
        projection::button(
            scene,
            self.id("member-edit"),
            idle && edit_reason == Some(None),
        );
        projection::button(
            scene,
            self.id("member-remove"),
            idle && delete_reason == Some(None),
        );
        let status = if self.visible.is_empty() && !self.query.is_empty() {
            "没有匹配的成员变量"
        } else {
            edit_reason
                .as_ref()
                .and_then(|reason| reason.as_deref())
                .or_else(|| delete_reason.as_ref().and_then(|reason| reason.as_deref()))
                .or_else(|| local_reason.as_ref().and(create_reason.as_deref()))
                .unwrap_or(if total == 0 {
                    "暂无变量，点击 + 新建"
                } else {
                    ""
                })
        };
        projection::label(scene, self.id("member-panel-status"), status);
        for (key, visible) in [
            ("member-search-visible", self.searching && idle),
            (
                "member-references-visible",
                self.reference_navigation && total > 0 && idle,
            ),
            ("member-panel-status-visible", idle && !status.is_empty()),
        ] {
            let visibility = if visible {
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
        self.sync_dialog(ui, false);
    }

    fn sync_drag_source(&mut self, ui: &mut DeclarativeUi) {
        let grid = self.id("member-grid");
        let available = self.dialog.is_none() && self.pending.is_none();
        self.drag.sync(
            ui,
            grid,
            self.author.as_ref().filter(|_| available),
            &self.visible,
        );
    }

    fn sync_dialog(&mut self, ui: &mut DeclarativeUi, install_rows: bool) {
        let reason = self.dialog_reason();
        let grid = self.id("member-grid");
        let modal_id = self.id("member-modal");
        let pending = self.pending.is_some();
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match &mut dialog.content {
            DialogContent::Edit { form, .. } => {
                if install_rows {
                    form.install_rows(ui);
                }
                let status = reason
                    .as_deref()
                    .or(dialog.error.as_deref())
                    .unwrap_or(match dialog.operation {
                        Operation::CreateLocal => "局部 · Enter 确认",
                        Operation::Create => "实例 · Enter 确认",
                        _ => "Enter 确认 · Esc 取消",
                    });
                form.sync(ui, reason.is_none(), status);
                align_fields(
                    ui.runtime_mut().scene_mut(),
                    grid,
                    form.member_variable_control_id("member-fields").unwrap(),
                );
                let button = form.member_variable_control_id("member-apply").unwrap();
                let label = if dialog.operation.variable().is_none() {
                    "创建"
                } else {
                    "确认"
                };
                let scene = ui.runtime_mut().scene_mut();
                let object = form.member_object_default();
                let visibility = if object.is_some() {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                };
                if let Some(id) = form.member_variable_control_id("member-object-visible") {
                    projection::update::<eui::Visibility>(
                        scene,
                        id,
                        |w| w.visibility() != visibility,
                        |w| w.set_visibility(visibility),
                    );
                }
                if let Some(value) = object {
                    projection::label(
                        scene,
                        form.member_variable_control_id("member-object").unwrap(),
                        value,
                    );
                }
                projection::update::<Button>(
                    scene,
                    button,
                    |w| w.label() != label,
                    |w| w.set_label(label),
                );
                projection::button(
                    scene,
                    form.member_variable_control_id("member-cancel").unwrap(),
                    !pending,
                );
                return;
            }
            DialogContent::Delete { template, .. } => {
                let scene = ui.runtime_mut().scene_mut();
                projection::label(
                    scene,
                    template.id("member-delete-status").unwrap(),
                    reason.as_deref().unwrap_or(""),
                );
                projection::button(
                    scene,
                    template.id("member-confirm-delete").unwrap(),
                    reason.is_none(),
                );
                projection::button(scene, template.id("member-cancel").unwrap(), !pending);
            }
        }
        projection::update::<Modal>(
            ui.runtime_mut().scene_mut(),
            modal_id,
            |modal| !modal.is_visible() || modal.style().dismiss_on_escape == pending,
            |modal| {
                modal.set_visible(true);
                modal.set_dismiss_on_escape(!pending);
            },
        );
    }

    fn show_error(&mut self, ui: &mut DeclarativeUi, error: &str) {
        if let Some(dialog) = &mut self.dialog
            && matches!(dialog.content, DialogContent::Edit { .. })
        {
            dialog.error = Some(error.into());
            return;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.id("member-feedback"), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Message>()
                    .expect("member feedback")
                    .error(error);
            });
    }
}

// Use the actual grid widths (including user-resized dividers), not the
// initial proportions from the XML. A no-op sync must not dirty the layout.
fn align_fields(scene: &mut eui::UiScene, grid: WidgetId, fields: WidgetId) {
    let Some(widths) = projection::read::<TreeGrid, _>(scene, grid, |g| {
        [0, 1, 2].map(|i| g.column_width(i).unwrap_or_default().max(1.))
    }) else {
        return;
    };
    projection::update::<eui::HBox>(
        scene,
        fields,
        |row| {
            row.children()
                .iter()
                .zip(widths)
                .any(|(child, width)| row.slot(child.id()).is_some_and(|s| s.grow != width))
        },
        |row| {
            for (index, grow) in widths.into_iter().enumerate() {
                let id = row.children()[index].id();
                if let Some(mut slot) = row.slot(id).copied() {
                    slot.grow = grow;
                    row.set_slot(id, slot).expect("valid field weight");
                }
            }
        },
    );
}

fn columns(width: f32) -> Vec<TreeGridColumn> {
    let usable = (width - 10.).max(0.);
    // Fit Quaternion in the default 300 px dock; keep both adjacent
    // columns usable in a narrower pane.
    let ty = (usable * 0.27).max(92.).min(usable * 0.34).round();
    let name = ((usable - ty) * 0.53).round();
    vec![
        TreeGridColumn::new("名称", name).with_double_click_key(NAME_CELL),
        TreeGridColumn::new("类型", ty).with_double_click_key(TYPE_CELL),
        TreeGridColumn::new("默认值", usable - name - ty).with_double_click_key(DEFAULT_CELL),
    ]
}

fn type_name(ty: PinType) -> &'static str {
    PANEL_TYPES
        .iter()
        .find_map(|&(label, t)| (t == ty).then_some(label))
        .unwrap_or_else(|| ty.label())
}

fn append_components(
    rows: &mut Vec<TreeGridRow>,
    parent: TreeGridRowId,
    value: &AuthorValue,
    definition: &BlueprintDefinition,
    depth: usize,
    limit: usize,
) {
    if depth >= 4 || rows.len() >= limit {
        return;
    }
    let mut component = |name: &str, value: String| {
        if rows.len() >= limit {
            return;
        }
        let id = TreeGridRowId::new_v5(&parent, name.as_bytes());
        rows.push(
            TreeGridRow::new(id, [name, "Float", &value])
                .with_cell_marker(1, BlueprintTypePalette::marker(PinType::Number))
                .with_parent(parent),
        );
    };
    match value {
        AuthorValue::Vector(values) => {
            for (name, value) in ["X", "Y", "Z"].into_iter().zip(values) {
                component(name, value.to_string());
            }
        }
        AuthorValue::Color(values) => {
            for (name, value) in ["R", "G", "B", "A"].into_iter().zip(values) {
                component(name, value.to_string());
            }
        }
        AuthorValue::Struct { ty, fields } => {
            let Some(TypeDeclarationKind::Struct {
                fields: declarations,
            }) = nominal_type(definition, *ty).map(|item| &item.body)
            else {
                return;
            };
            for field in declarations {
                if rows.len() >= limit {
                    break;
                }
                let Some(child) = fields.get(&field.id) else {
                    continue;
                };
                // The stored child carries its qualified imported/library type.
                let child_ty = match child {
                    AuthorValue::Array { ty, .. }
                    | AuthorValue::Struct { ty, .. }
                    | AuthorValue::Enum { ty, .. } => *ty,
                    _ => field.data_type,
                };
                let declaration = nominal_type(definition, child_ty);
                let label =
                    declaration.map_or_else(|| type_name(child_ty), |item| item.name.as_str());
                let caption = default_caption(child, declaration, definition);
                let id = TreeGridRowId::new_v5(&parent, field.id.to_string().as_bytes());
                rows.push(
                    TreeGridRow::new(id, [field.name.as_str(), label, &caption])
                        .with_cell_marker(1, BlueprintTypePalette::marker(child_ty))
                        .with_parent(parent),
                );
                append_components(rows, id, child, definition, depth + 1, limit);
            }
        }
        _ => {}
    }
}

fn matching_variable_row<'a>(
    author: &MemberVariablesAuthor,
    request: &'a AuthorMemberRequest,
) -> Option<(MemberKey, &'a str)> {
    let SemanticValue::Text(name) = request.arguments.get("behavior.name")? else {
        return None;
    };
    let key = match request.operation.as_str() {
        VARIABLE_CREATE | VARIABLE_SET => author
            .definition
            .variables
            .iter()
            .find(|item| &item.name == name)
            .map(|v| MemberKey::Instance(v.id)),
        LOCAL_CREATE | LOCAL_SET => {
            let graph = author.context.graph?;
            locals(&author.definition, author.context)
                .iter()
                .find(|item| &item.name == name)
                .map(|v| MemberKey::Local(graph, v.id))
        }
        _ => None,
    }?;
    Some((key, name))
}

fn same_document(a: DeclarationContext, b: DeclarationContext) -> bool {
    a.project == b.project && a.asset == b.asset && a.definition == b.definition
}

fn variable_ref(context: DeclarationContext, id: VariableId) -> cell_semantics::SemanticRef {
    member_ref(
        context.asset.into_raw(),
        context.definition,
        "variables",
        id,
    )
}

fn group_id(context: DeclarationContext) -> TreeGridRowId {
    TreeGridRowId::new_v5(
        &TreeGridRowId::NAMESPACE_OID,
        format!(
            "{}/{}/{}/variables",
            context.project, context.asset, context.definition
        )
        .as_bytes(),
    )
}

fn row_id(context: DeclarationContext, variable: VariableId) -> TreeGridRowId {
    TreeGridRowId::new_v5(&group_id(context), variable.to_string().as_bytes())
}

fn nominal_type(definition: &BlueprintDefinition, ty: PinType) -> Option<&TypeDeclaration> {
    match ty {
        PinType::NamedType(_)
        | PinType::ImportedType { .. }
        | PinType::LibraryType { .. }
        | PinType::ImportedLibraryType { .. } => definition.type_declaration(ty).ok(),
        _ => None,
    }
}

fn default_caption(
    value: &AuthorValue,
    declaration: Option<&TypeDeclaration>,
    definition: &BlueprintDefinition,
) -> String {
    match value {
        AuthorValue::Array { items, .. } => format!("[{} 项]", items.len()),
        AuthorValue::Struct { fields, .. } => {
            if let Some(TypeDeclarationKind::Struct {
                fields: declarations,
            }) = declaration.map(|item| &item.body)
                && (2..=4).contains(&declarations.len())
                && let Some(values) = declarations
                    .iter()
                    .map(|field| match fields.get(&field.id) {
                        Some(AuthorValue::Number(value)) => Some(value.to_string()),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
            {
                return format!("({})", values.join(", "));
            }
            format!("{{{} 个字段}}", fields.len())
        }
        AuthorValue::Enum { variant, .. } => {
            if let Some(TypeDeclarationKind::Enum { variants }) = declaration.map(|ty| &ty.body)
                && let Some(item) = variants.iter().find(|item| item.id == *variant)
            {
                item.name.clone()
            } else {
                format!("枚举项 {variant}")
            }
        }
        AuthorValue::Binding(id) => definition
            .bindings
            .iter()
            .find(|binding| binding.id == *id)
            .map(|binding| binding.name.clone())
            .unwrap_or_else(|| format!("绑定 {id}")),
        AuthorValue::None => "None".into(),
        AuthorValue::Vector([x, y, z]) => format!("({x}, {y}, {z})"),
        AuthorValue::Color(values) if values.iter().all(|value| (0.0..=1.0).contains(value)) => {
            let [r, g, b, a] = values.map(|value| (value * 255.).round() as u8);
            if a == 255 {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            }
        }
        AuthorValue::String(text) | AuthorValue::Text(text) | AuthorValue::Name(text) => {
            let mut chars = text.chars();
            let mut preview: String = chars.by_ref().take(80).collect();
            if chars.next().is_some() {
                preview.push('…');
            }
            format!("{preview:?}")
        }
        _ => scalar_text(value).expect("scalar author value"),
    }
}

fn reference_summary(definition: &BlueprintDefinition, id: MemberKey) -> String {
    const PREVIEW_LIMIT: usize = 32;
    let mut total = 0;
    let mut locations = Vec::new();
    for graph in &definition.graphs {
        for node in &graph.data.nodes {
            if MemberKey::from_property(graph.id, &node.property) == Some(id) {
                total += 1;
                if locations.len() < PREVIEW_LIMIT {
                    locations.push(format!("{} / {}", graph.name, node.title));
                }
            }
        }
    }
    for interface in &definition.interfaces {
        if let MemberKey::Instance(id) = id
            && interface.variable == Some(id)
        {
            total += 1;
            if locations.len() < PREVIEW_LIMIT {
                locations.push(format!("属性接口 / {}", interface.name));
            }
        }
    }
    if total == 0 {
        "当前蓝图未发现引用。".into()
    } else {
        if total > PREVIEW_LIMIT {
            locations.push(format!("另有 {} 处引用", total - PREVIEW_LIMIT));
        }
        format!("当前蓝图有 {total} 处引用\n{}", locations.join("\n"))
    }
}
