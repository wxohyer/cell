//! Bounded declaration Drafts. Confirmation produces a typed request for Project.
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::*;
use cell_semantics::{SemanticName, SemanticRef, SemanticValue};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    DeclarativeUi, SelectOption, TextInput, Theme, TreeNode, TreeView, UiAction, UiActionKind,
    UiActionValue, UiSelectionKey, WidgetRef,
};
use std::collections::BTreeMap;
use std::sync::Arc;
thread_local! {
 static FORM:ParsedTemplate=ParsedTemplate::parse("blueprint","author-members",1,include_str!("../ui/author-members.eui.xml"),"").expect("members form");
 static VARIABLES:ParsedTemplate=ParsedTemplate::parse("blueprint","author-variables",1,include_str!("../ui/author-variables.eui.xml"),"").expect("variables form");
 static FUNCTIONS:ParsedTemplate=ParsedTemplate::parse("blueprint","author-functions",1,include_str!("../ui/author-functions.eui.xml"),"").expect("functions form");
 static ROW:ParsedTemplate=ParsedTemplate::parse("blueprint","author-member-row",1,include_str!("../ui/author-member-row.eui.xml"),"").expect("members row");
}
/// Definition authoring does not require inventing a canvas graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclarationContext {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub definition: DefinitionId,
    pub graph: Option<GraphId>,
    pub project_revision: cell_project::ProjectRevision,
    pub document_revision: u64,
}
impl DeclarationContext {
    pub fn from_graph(context: BlueprintEditContext, definition: DefinitionId) -> Self {
        Self {
            project: context.project,
            asset: context.asset,
            definition,
            graph: match context.graph {
                GraphTarget::Definition { graph, .. } => Some(graph),
            },
            project_revision: context.project_revision,
            document_revision: context.document_revision,
        }
    }
    pub fn graph_context(self) -> Option<BlueprintEditContext> {
        Some(BlueprintEditContext {
            project: self.project,
            asset: self.asset,
            graph: GraphTarget::Definition {
                definition: self.definition,
                graph: self.graph?,
            },
            project_revision: self.project_revision,
            document_revision: self.document_revision,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberCategory {
    Variable,
    Function,
    Task,
    Local,
    Array,
    Struct,
    Enum,
}
impl MemberCategory {
    pub const ALL: [Self; 7] = [
        Self::Function,
        Self::Task,
        Self::Local,
        Self::Array,
        Self::Struct,
        Self::Enum,
        Self::Variable,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Variable => "变量",
            Self::Function => "函数",
            Self::Task => "异步任务",
            Self::Local => "图局部变量",
            Self::Array => "数组类型",
            Self::Struct => "结构体类型",
            Self::Enum => "枚举类型",
        }
    }
}
#[derive(Clone, PartialEq)]
struct RowDraft {
    name: String,
    ty: PinType,
    reference: Option<SemanticRef>,
}
#[derive(Clone, PartialEq)]
struct Draft {
    pure: bool,
    visibility: InterfaceVisibility,
    target: Option<SemanticRef>,
    name: String,
    ty: PinType,
    capacity: String,
    initial: String,
    original: Option<AuthorValue>,
    inputs: Vec<RowDraft>,
    outputs: Vec<RowDraft>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            pure: false,
            visibility: InterfaceVisibility::Public,
            target: None,
            name: String::new(),
            ty: PinType::Integer,
            capacity: "64".into(),
            initial: "0".into(),
            original: None,
            inputs: vec![],
            outputs: vec![],
        }
    }
}
#[derive(Clone, PartialEq)]
pub struct AuthorMemberRequest {
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
}

/// A declaration tree choice carries its exact author lease and existing identity.
#[derive(Clone)]
pub struct AuthorMemberSelection {
    pub context: DeclarationContext,
    pub category: MemberCategory,
    pub target: Option<SemanticRef>,
    /// Host navigation may open the function/task body; inspecting does not navigate.
    pub graph: Option<GraphTarget>,
}
pub enum MemberFormEvent {
    OpenGraph(GraphTarget),
    Changed,
    Rebuild,
    Submit(AuthorMemberRequest),
}
pub struct BlueprintAuthorForm {
    pub context: DeclarationContext,
    definition: Arc<BlueprintDefinition>,
    category: MemberCategory,
    draft: Draft,
    dirty: bool,
    submitted: Option<SubmittedDraft>,
    selected: usize,
    template: TemplateInstance,
    rows: Vec<(bool, usize, TemplateInstance)>,
    types: Vec<(String, PinType)>,
    choices: Vec<(String, Draft)>,
    variables_page: bool,
    functions_page: bool,
    member_tree: Vec<TreeNode>,
    complex: Option<crate::slot_inspector::SlotInspector>,
    complex_error: Option<String>,
}
struct SubmittedDraft {
    context: DeclarationContext,
    definition: Arc<BlueprintDefinition>,
    request: AuthorMemberRequest,
    category: MemberCategory,
    draft: Draft,
}
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn tree_icon_equal(a: &Option<eui::TreeNodeIcon>, b: &Option<eui::TreeNodeIcon>) -> bool {
    use eui::TreeNodeIcon;
    match (a, b) {
        (None, None) => true,
        (Some(TreeNodeIcon::Ref(a)), Some(TreeNodeIcon::Ref(b))) => a == b,
        (Some(TreeNodeIcon::Glyph(a)), Some(TreeNodeIcon::Glyph(b))) => a == b,
        (Some(TreeNodeIcon::Svg(a)), Some(TreeNodeIcon::Svg(b))) => Arc::ptr_eq(a, b),
        (
            Some(TreeNodeIcon::SvgStroke { icon: a, width: aw }),
            Some(TreeNodeIcon::SvgStroke { icon: b, width: bw }),
        ) => Arc::ptr_eq(a, b) && aw == bw,
        _ => false,
    }
}
fn tree_rows_equal(a: &[TreeNode], b: &[TreeNode]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.key == b.key
                && a.label == b.label
                && a.secondary == b.secondary
                && tree_icon_equal(&a.icon, &b.icon)
                && tree_icon_equal(&a.expanded_icon, &b.expanded_icon)
                && tree_rows_equal(&a.children, &b.children)
        })
}
fn scalar_text(value: &AuthorValue) -> Option<String> {
    Some(match value {
        AuthorValue::Boolean(v) => v.to_string(),
        AuthorValue::Integer(v) => v.to_string(),
        AuthorValue::Number(v) => v.to_string(),
        AuthorValue::String(v) | AuthorValue::Text(v) | AuthorValue::Name(v) => v.clone(),
        AuthorValue::Color(v) => v
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        AuthorValue::Vector(v) => v
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        _ => return None,
    })
}
fn parse_scalar(ty: PinType, text: &str) -> Result<Option<AuthorValue>, String> {
    Ok(Some(match ty {
        PinType::Boolean => {
            AuthorValue::Boolean(text.parse().map_err(|_| "布尔默认值填写 true 或 false")?)
        }
        PinType::Integer => AuthorValue::Integer(text.parse().map_err(|_| "默认值需要整数")?),
        PinType::Number => {
            let value: f64 = text.parse().map_err(|_| "默认值需要数值")?;
            if !value.is_finite() {
                return Err("默认值需要有限数值".into());
            }
            AuthorValue::Number(value)
        }
        PinType::String => AuthorValue::String(text.into()),
        PinType::Text => AuthorValue::Text(text.into()),
        PinType::Name => AuthorValue::Name(text.into()),
        PinType::Color => {
            let values = text
                .split(',')
                .map(|s| s.trim().parse::<f32>().map_err(|_| "颜色需要四个有限数值"))
                .collect::<Result<Vec<_>, _>>()?;
            if values.len() != 4 || values.iter().any(|v| !v.is_finite()) {
                return Err("颜色需要四个有限数值".into());
            }
            AuthorValue::Color(values.try_into().unwrap())
        }
        PinType::Vector => {
            let values = text
                .split(',')
                .map(|s| s.trim().parse::<f64>().map_err(|_| "向量需要三个有限数值"))
                .collect::<Result<Vec<_>, _>>()?;
            if values.len() != 3 || values.iter().any(|v| !v.is_finite()) {
                return Err("向量需要三个有限数值".into());
            }
            AuthorValue::Vector(values.try_into().unwrap())
        }
        _ => return Ok(None),
    }))
}
fn convert_default(value: &AuthorValue, from: PinType, to: PinType) -> Option<AuthorValue> {
    if from == to {
        return Some(value.clone());
    }
    match (value, from, to) {
        (AuthorValue::Integer(value), PinType::Integer, PinType::Number) => {
            let number = *value as f64;
            (number as i128 == i128::from(*value)).then_some(AuthorValue::Number(number))
        }
        (AuthorValue::Number(value), PinType::Number, PinType::Integer)
            if value.is_finite()
                && value.fract() == 0.
                && *value >= i64::MIN as f64
                && *value < -(i64::MIN as f64) =>
        {
            Some(AuthorValue::Integer(*value as i64))
        }
        (
            AuthorValue::String(text) | AuthorValue::Text(text) | AuthorValue::Name(text),
            PinType::String | PinType::Text | PinType::Name,
            PinType::String | PinType::Text | PinType::Name,
        ) => Some(match to {
            PinType::String => AuthorValue::String(text.clone()),
            PinType::Text => AuthorValue::Text(text.clone()),
            PinType::Name => AuthorValue::Name(text.clone()),
            _ => unreachable!(),
        }),
        (
            AuthorValue::None,
            _,
            PinType::Any | PinType::Object | PinType::Handle | PinType::Resource,
        ) => Some(AuthorValue::None),
        _ => None,
    }
}
impl BlueprintAuthorForm {
    /// Freeze only this disposable Draft. The Host supplies the original-source
    /// acceptance receipt separately; dispatch alone never clears the Draft.
    pub fn mark_submitted(&mut self, request: &AuthorMemberRequest) {
        self.submitted = Some(SubmittedDraft {
            context: self.context,
            definition: self.definition.clone(),
            request: request.clone(),
            category: self.category,
            draft: self.draft.clone(),
        });
    }

    pub fn reject_submission(&mut self) {
        self.submitted = None;
    }

    /// Called only with a matched Core delivery. Validate the declared member
    /// against that shared image; never infer acceptance from a repaint or Save.
    pub fn accept_submission(
        &mut self,
        before: DeclarationContext,
        after: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
    ) -> bool {
        let Some(submitted) = self.submitted.as_ref() else {
            return false;
        };
        let same_author = |a: DeclarationContext, b: DeclarationContext| {
            a.project == b.project
                && a.asset == b.asset
                && a.definition == b.definition
                && a.graph == b.graph
                && a.document_revision == b.document_revision
        };
        if !same_author(submitted.context, before)
            || definition.id != after.definition
            || before.project != after.project
            || before.asset != after.asset
            || before.definition != after.definition
            || before.graph != after.graph
            || after.document_revision != before.document_revision.saturating_add(1)
        {
            return false;
        }
        let request = &submitted.request;
        let expected_name = request.arguments.get(&name("behavior.name"));
        let member = |group: &str, id: &dyn std::fmt::Display| {
            blueprint_editor::behavior::member_ref(
                after.asset.into_raw(),
                after.definition,
                group,
                id,
            )
        };
        let operation = request.operation.as_str();
        let matched = match operation {
            "behavior.function_create" | "behavior.task_create" | "behavior.interface_set" => {
                definition.interfaces.iter().any(|item| {
                    let existing = submitted.definition.interfaces.iter().find(|old| old.id == item.id);
                    let identity = if operation == "behavior.interface_set" {
                        member("interfaces", &item.id) == request.target
                    } else { existing.is_none() };
                    let expected_kind = if operation == "behavior.task_create"
                        || submitted.category == MemberCategory::Task { InterfaceKind::Task }
                        else { InterfaceKind::Function };
                    identity && item.kind == expected_kind
                        && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                        && request.arguments.get(&name("behavior.pure"))
                            == Some(&SemanticValue::Bool(item.purity == FunctionPurity::Pure))
                        && request.arguments.get(&name("behavior.visibility"))
                            == Some(&SemanticValue::Text(if item.visibility == InterfaceVisibility::Public { "public" } else { "private" }.into()))
                        && [(&item.inputs, "behavior.inputs"), (&item.outputs, "behavior.outputs")].into_iter().all(|(ports, key)| {
                            let Some(SemanticValue::List(rows)) = request.arguments.get(&name(key)) else { return false; };
                            rows.len() == ports.len() && rows.iter().zip(ports).all(|(row, port)| {
                                let SemanticValue::Object(row) = row else { return false; };
                                row.get(&name("behavior.name")) == Some(&SemanticValue::Text(port.name.clone()))
                                    && row.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(port.data_type))
                                    && row.get(&name("behavior.port")).is_none_or(|reference| {
                                        reference == &SemanticValue::Reference(Box::new(blueprint_editor::behavior::declaration_port_ref(
                                            after.asset.into_raw(), after.definition, "interfaces", item.id, port.id)))
                                    })
                            })
                        })
                })
            }
            "behavior.variable_create" | "behavior.variable_set" => definition.variables.iter().any(|item| {
                let identity = if operation == "behavior.variable_set" { member("variables", &item.id) == request.target }
                    else { !submitted.definition.variables.iter().any(|old| old.id == item.id) };
                identity && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                    && request.arguments.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(item.data_type))
                    && request.arguments.get(&name("behavior.value")) == Some(&blueprint_editor::behavior::author_value_semantic(&item.default))
            }),
            "behavior.interface_delete" => submitted.definition.interfaces.iter().any(|item|
                member("interfaces", &item.id) == request.target && !definition.interfaces.iter().any(|after| after.id == item.id)),
            "behavior.variable_delete" => submitted.definition.variables.iter().any(|item|
                member("variables", &item.id) == request.target && !definition.variables.iter().any(|after| after.id == item.id)),
            "behavior.local_create" | "behavior.local_set" | "behavior.local_delete" => {
                let old = submitted.definition.graphs.iter().find(|graph| Some(graph.id) == before.graph);
                let current = definition.graphs.iter().find(|graph| Some(graph.id) == after.graph);
                match (old, current) {
                    (Some(old), Some(graph)) => {
                        let reference = |id| blueprint_editor::local_authoring::local_ref(after.asset.into_raw(), after.definition, graph.id, id);
                        if operation == "behavior.local_delete" {
                            old.locals.iter().any(|item| reference(item.id) == request.target && !graph.locals.iter().any(|after| after.id == item.id))
                        } else {
                            graph.locals.iter().any(|item| {
                                let identity = if operation == "behavior.local_set" { reference(item.id) == request.target } else { !old.locals.iter().any(|old| old.id == item.id) };
                                identity && expected_name == Some(&SemanticValue::Text(item.name.clone()))
                                    && request.arguments.get(&name("behavior.type")) == Some(&blueprint_editor::public_interface::pin_type_semantic(item.data_type))
                                    && request.arguments.get(&name("behavior.value")).is_none_or(|value| *value == blueprint_editor::behavior::author_value_semantic(&item.default))
                            })
                        }
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !matched {
            return false;
        }
        // A later local Draft must survive even when the earlier submission won.
        let unchanged = self.category == submitted.category && self.draft == submitted.draft;
        self.submitted = None;
        if unchanged {
            self.dirty = false;
            self.complex = None;
            self.complex_error = None;
        }
        true
    }
    pub fn new_functions_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_functions(context, definition, theme)
    }
    pub fn new_variables_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_variables(context, definition, theme)
    }
    pub fn new_declaration_shared(
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_declaration(context, definition, theme)
    }
    /// Renew only after proving the declaration Draft's full read set is unchanged.
    /// Current graph bodies may change; the form always retains the latest shared image.
    pub fn refresh_unchanged_context(
        &mut self,
        context: DeclarationContext,
        definition: Arc<BlueprintDefinition>,
    ) -> Result<bool, String> {
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.context.graph != context.graph
            || definition.id != context.definition
            || context.document_revision < self.context.document_revision
        {
            return Err("声明表单所属资源、图或作者租约已失效".into());
        }
        if Arc::ptr_eq(&self.definition, &definition) {
            self.context = context;
            return Ok(true);
        }
        fn locals(
            definition: &BlueprintDefinition,
            graph: Option<GraphId>,
        ) -> Option<&[LocalVariableDeclaration]> {
            definition
                .graphs
                .iter()
                .find(|g| Some(g.id) == graph)
                .map(|g| g.locals.as_slice())
        }
        let before = &self.definition;
        let purity_sensitive = self.dirty
            && self.category == MemberCategory::Function
            && (self.draft.pure
                || self
                    .choices
                    .iter()
                    .find(|(_, draft)| draft.target == self.draft.target)
                    .is_some_and(|(_, draft)| draft.pure != self.draft.pure));
        if purity_sensitive {
            let bodies_equal = before.graphs.len() == definition.graphs.len()
                && before.graphs.iter().all(|graph| {
                    definition
                        .graphs
                        .iter()
                        .find(|other| other.id == graph.id)
                        .is_some_and(|other| {
                            graph.id == other.id
                                && graph.locals == other.locals
                                && graph.data.nodes == other.data.nodes
                                && graph.data.connections == other.data.connections
                        })
                });
            if !bodies_equal {
                return Err("纯度草稿的函数正文或调用闭包已变化；请取消或重新核对草稿".into());
            }
        }
        let same = before.interfaces == definition.interfaces
            && before.variables == definition.variables
            && before.types == definition.types
            && before.imports == definition.imports
            && before.bindings == definition.bindings
            && before.events == definition.events
            && locals(before, context.graph) == locals(&definition, context.graph);
        if !same {
            if self.dirty {
                return Err("声明读集已变化；保留原草稿，请取消或重新核对后提交".into());
            }
            return Ok(false);
        }
        if context.graph.is_some() && locals(&definition, context.graph).is_none() {
            return Ok(false);
        }
        self.context = context;
        self.definition = definition;
        Ok(true)
    }
    pub fn selected_member(&self) -> AuthorMemberSelection {
        AuthorMemberSelection {
            context: self.context,
            category: self.category,
            target: self.draft.target.clone(),
            graph: self.selected_member_graph(),
        }
    }
    /// Transfer stable selection to a fresh mount; never silently transfer a dirty Draft.
    pub fn selection_for_context(
        &self,
        context: DeclarationContext,
    ) -> Result<AuthorMemberSelection, String> {
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.category == MemberCategory::Local && self.context.graph != context.graph
            || self.dirty && self.context != context
        {
            return Err("声明草稿或所属资源已变化，不能自动转移选择".into());
        }
        Ok(AuthorMemberSelection {
            context,
            ..self.selected_member()
        })
    }
    pub fn selected_member_graph(&self) -> Option<GraphTarget> {
        let target = self.draft.target.as_ref()?;
        self.definition
            .interfaces
            .iter()
            .find(|interface| {
                matches!(
                    interface.kind,
                    InterfaceKind::Function | InterfaceKind::Task
                ) && blueprint_editor::behavior::member_ref(
                    self.context.asset.into_raw(),
                    self.definition.id,
                    "interfaces",
                    interface.id,
                ) == *target
            })?
            .graph
            .map(|graph| GraphTarget::Definition {
                definition: self.definition.id,
                graph,
            })
    }
    /// Reorders Draft rows while carrying the existing Port/Field references unchanged.
    pub fn reorder_port(
        &mut self,
        context: DeclarationContext,
        output: bool,
        from: usize,
        to: usize,
    ) -> Result<MemberFormEvent, String> {
        if self.context != context {
            return Err("参数顺序编辑的作者租约已失效".into());
        }
        let rows = if output {
            &mut self.draft.outputs
        } else {
            &mut self.draft.inputs
        };
        if from >= rows.len() || to >= rows.len() {
            return Err("参数顺序目标已失效".into());
        }
        let row = rows.remove(from);
        rows.insert(to, row);
        self.dirty = true;
        Ok(MemberFormEvent::Rebuild)
    }
    pub fn new_functions(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        let (_, mut form) = Self::new_declaration(context, definition, theme);
        form.functions_page = true;
        form.refresh_choices();
        if let Some(interface) = form.definition.interfaces.iter().find(|interface| {
            interface.graph.is_some()
                && interface.graph == context.graph
                && matches!(
                    interface.kind,
                    InterfaceKind::Function | InterfaceKind::Task
                )
        }) {
            let selection = AuthorMemberSelection {
                context,
                category: if interface.kind == InterfaceKind::Task {
                    MemberCategory::Task
                } else {
                    MemberCategory::Function
                },
                target: Some(blueprint_editor::behavior::member_ref(
                    context.asset.into_raw(),
                    form.definition.id,
                    "interfaces",
                    interface.id,
                )),
                graph: Some(GraphTarget::Definition {
                    definition: form.definition.id,
                    graph: interface.graph.unwrap(),
                }),
            };
            form.select_member(&selection)
                .expect("current graph interface came from this definition");
        }
        let root = form.rebuild(theme);
        (root, form)
    }
    /// Keep mounted controls for irrelevant canvas edits. A stale Draft never rebases.
    /// Returns true only when declaration changes require the existing rebuild/install path.
    pub fn refresh_author(
        &mut self,
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
    ) -> Result<bool, String> {
        let definition = definition.into();
        if self.context.project != context.project
            || self.context.asset != context.asset
            || self.context.definition != context.definition
            || self.context.graph != context.graph
            || definition.id != context.definition
        {
            return Err("声明资源或图已切换，需要重新挂载表单".into());
        }
        if self.dirty && self.context != context {
            return Err("作者版本已变化；请取消旧草稿后重新编辑".into());
        }
        if Arc::ptr_eq(&self.definition, &definition) {
            self.context = context;
            return Ok(false);
        }
        let locals = |definition: &BlueprintDefinition| {
            definition
                .graphs
                .iter()
                .find(|g| Some(g.id) == context.graph)
                .map(|g| g.locals.clone())
        };
        let changed = self.definition.interfaces != definition.interfaces
            || self.definition.variables != definition.variables
            || self.definition.types != definition.types
            || self.definition.imports != definition.imports
            || locals(&self.definition) != locals(&definition);
        let target = self.draft.target.clone();
        self.context = context;
        self.definition = definition;
        if changed {
            self.refresh_choices();
            self.selected = target
                .and_then(|target| {
                    self.choices
                        .iter()
                        .position(|(_, d)| d.target.as_ref() == Some(&target))
                })
                .map_or(0, |index| index + 1);
            self.draft = if self.selected == 0 {
                Draft::default()
            } else {
                self.choices[self.selected - 1].1.clone()
            };
            self.complex = None;
            self.complex_error = None;
        }
        Ok(changed)
    }
    pub fn member_navigation(&self, action: &UiAction) -> Option<GraphTarget> {
        if self.template.id("member-tree") != Some(action.source)
            || action.kind != UiActionKind::Activated
        {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        else {
            return None;
        };
        crate::hierarchy::member_selection(self.context, &self.definition, key)?.graph
    }
    /// Reuse the full declaration editor for a keyed member-tree selection.
    pub fn new_for_member(
        selection: &AuthorMemberSelection,
        definition: BlueprintDefinition,
        theme: &Theme,
    ) -> Result<(WidgetRef, Self), String> {
        if selection.context.definition != definition.id {
            return Err("声明所属定义已改变".into());
        }
        let (_, mut form) = Self::new_declaration(selection.context, definition, theme);
        form.select_member(selection)?;
        let root = form.rebuild(theme);
        Ok((root, form))
    }
    /// Changes only form Draft; callers install rows on Rebuild as for existing forms.
    pub fn select_member(
        &mut self,
        selection: &AuthorMemberSelection,
    ) -> Result<MemberFormEvent, String> {
        if self.context != selection.context
            || !self.categories().contains(&selection.category)
            || selection.category == MemberCategory::Local && self.context.graph.is_none()
        {
            return Err("声明选择的资源、图或作者版本已失效".into());
        }
        let previous_category = self.category;
        self.category = selection.category;
        self.refresh_choices();
        let selected = match &selection.target {
            None => 0,
            Some(target) => match self
                .choices
                .iter()
                .position(|(_, draft)| draft.target.as_ref() == Some(target))
            {
                Some(index) => index + 1,
                None => {
                    self.category = previous_category;
                    self.refresh_choices();
                    return Err("声明引用已失效".into());
                }
            },
        };
        self.selected = selected;
        self.draft = if selected == 0 {
            Draft::default()
        } else {
            self.choices[selected - 1].1.clone()
        };
        self.complex = None;
        self.complex_error = None;
        self.dirty = false;
        Ok(MemberFormEvent::Rebuild)
    }
    pub fn new(
        context: BlueprintEditContext,
        definition: BlueprintDefinition,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        Self::new_declaration(
            DeclarationContext::from_graph(context, definition.id),
            definition,
            theme,
        )
    }
    pub fn new_declaration(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        let definition = definition.into();
        let mut template = FORM.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("members build")
        });
        let root = template.take_root();
        let mut value = Self {
            context,
            definition,
            category: MemberCategory::Function,
            draft: Draft::default(),
            dirty: false,
            submitted: None,
            selected: 0,
            template,
            rows: vec![],
            types: vec![],
            choices: vec![],
            variables_page: false,
            functions_page: false,
            member_tree: vec![],
            complex: None,
            complex_error: None,
        };
        value.refresh_choices();
        (root, value)
    }
    pub fn new_variables(
        context: DeclarationContext,
        definition: impl Into<Arc<BlueprintDefinition>>,
        theme: &Theme,
    ) -> (WidgetRef, Self) {
        let definition = definition.into();
        let mut template = VARIABLES.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("variables build")
        });
        let root = template.take_root();
        let mut value = Self {
            context,
            definition,
            category: MemberCategory::Variable,
            draft: Draft::default(),
            dirty: false,
            submitted: None,
            selected: 0,
            template,
            rows: vec![],
            types: vec![],
            choices: vec![],
            variables_page: true,
            functions_page: false,
            member_tree: vec![],
            complex: None,
            complex_error: None,
        };
        value.refresh_choices();
        (root, value)
    }
    fn categories(&self) -> &'static [MemberCategory] {
        if self.functions_page {
            &[MemberCategory::Function, MemberCategory::Task]
        } else if self.variables_page {
            &[
                MemberCategory::Variable,
                MemberCategory::Local,
                MemberCategory::Function,
            ]
        } else {
            &MemberCategory::ALL
        }
    }
    fn default_types(&self) -> Result<crate::slot_inspector::SlotTypes, String> {
        crate::slot_inspector::SlotTypes::from_definition(&self.definition)
    }
    fn resolved_default(&self) -> Result<AuthorValue, String> {
        if let Some(complex) = &self.complex {
            return complex.value_candidate();
        }
        if let Some(error) = &self.complex_error {
            return Err(error.clone());
        }
        if let Some(value) = parse_scalar(self.draft.ty, &self.draft.initial)? {
            return Ok(value);
        }
        if let Some(original) = &self.draft.original {
            let old_type = self
                .choices
                .iter()
                .find(|(_, draft)| draft.target == self.draft.target)
                .map(|(_, draft)| draft.ty)
                .unwrap_or(self.draft.ty);
            return convert_default(original, old_type, self.draft.ty)
                .ok_or_else(|| "默认值不能安全转换到所选类型；原值未改变".into());
        }
        crate::slot_inspector::default_value(&self.default_types()?, self.draft.ty, 0)
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut values = vec![self.template.output_mut()];
        values.extend(self.rows.iter_mut().map(|(_, _, t)| t.output_mut()));
        if let Some(complex) = &mut self.complex {
            values.push(complex.output_mut());
        }
        values
    }
    pub fn has_draft(&self, scene: &eui::UiScene) -> bool {
        self.dirty
            || self
                .complex
                .as_ref()
                .is_some_and(|complex| complex.has_draft(scene))
            || std::iter::once(self.template.id("member-name"))
                .chain(std::iter::once(self.template.id("member-capacity")))
                .chain(std::iter::once(self.template.id("member-initial")))
                .chain(self.rows.iter().map(|(_, _, row)| row.id("row-name")))
                .flatten()
                .any(|id| {
                    scene
                        .with_widget(id, |w| {
                            w.as_any()
                                .downcast_ref::<TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                })
    }
    /// Input composition is not part of a dispatched semantic request. Retire
    /// only that view buffer while retaining every model/submitted source.
    pub fn retire_input_composition(&mut self, ui: &mut DeclarativeUi) {
        for id in ["member-name", "member-capacity", "member-initial"]
            .into_iter()
            .filter_map(|key| self.template.id(key))
            .chain(
                self.rows
                    .iter()
                    .filter_map(|(_, _, row)| row.id("row-name")),
            )
        {
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
        if let Some(complex) = self.complex.as_mut() {
            complex.retire_input_composition(ui);
        }
    }
    fn cancel_draft_model(&mut self) {
        self.draft = if self.selected == 0 {
            Draft::default()
        } else {
            self.choices[self.selected - 1].1.clone()
        };
        self.dirty = false;
        self.complex = None;
        self.complex_error = None;
    }
    /// Cancel only a disposable declaration buffer. A sent request and its
    /// matched acceptance/unknown result keep the exact original Draft.
    pub fn cancel_unconfirmed_draft(&mut self, ui: &mut DeclarativeUi) -> bool {
        if self.submitted.is_some() || !self.has_draft(ui.runtime().scene()) {
            return false;
        }
        self.retire_input_composition(ui);
        self.cancel_draft_model();
        // Cancel can restore a different input/output count. Recreate only the
        // retained form's local rows; no author reread or whole-Workbench rebuild.
        for key in ["member-inputs", "member-outputs"] {
            if let Some(id) = self.template.id(key) {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    let Some(container) = widget.as_any_mut().downcast_mut::<eui::VBox>() else {
                        return;
                    };
                    let old = container
                        .children()
                        .iter()
                        .map(|child| child.id())
                        .collect::<Vec<_>>();
                    for child in old {
                        container.remove_child(child);
                    }
                });
            }
        }
        if let Some(id) = self.template.id("member-complex-editor") {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                let Some(container) = widget.as_any_mut().downcast_mut::<eui::OverlayPanel>()
                else {
                    return;
                };
                let old = container
                    .children()
                    .map(|child| child.id())
                    .collect::<Vec<_>>();
                for child in old {
                    container.remove_child(child);
                }
            });
        }
        self.rows.clear();
        self.install_rows(ui);
        self.sync(ui, false, "未确认声明草稿已取消");
        true
    }
    pub fn context(&self) -> DeclarationContext {
        self.context
    }
    pub fn rebuild(&mut self, theme: &Theme) -> WidgetRef {
        let template = if self.functions_page {
            &FUNCTIONS
        } else if self.variables_page {
            &VARIABLES
        } else {
            &FORM
        };
        self.template = template.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("members rebuild")
        });
        self.rows.clear();
        self.template.take_root()
    }
    fn refresh_choices(&mut self) {
        self.member_tree = crate::hierarchy::member_roots(self.context, &self.definition);
        let allowed: &[&str] = if self.functions_page {
            &["函数", "异步任务"]
        } else if self.variables_page {
            &["实例变量", "图局部变量", "函数"]
        } else {
            &["函数", "异步任务", "实例变量", "图局部变量"]
        };
        self.member_tree
            .retain(|root| allowed.contains(&root.label.as_str()));
        self.types = [
            ("布尔", PinType::Boolean),
            ("整数", PinType::Integer),
            ("数值", PinType::Number),
            ("字符串", PinType::String),
            ("文本", PinType::Text),
            ("名称", PinType::Name),
            ("颜色", PinType::Color),
            ("向量", PinType::Vector),
            ("对象", PinType::Object),
            ("运行句柄", PinType::Handle),
            ("资源", PinType::Resource),
        ]
        .into_iter()
        .map(|(s, t)| (s.into(), t))
        .collect();
        self.types.extend(
            self.definition
                .types
                .iter()
                .map(|t| (t.name.clone(), PinType::NamedType(t.id))),
        );
        if matches!(
            self.category,
            MemberCategory::Variable
                | MemberCategory::Local
                | MemberCategory::Function
                | MemberCategory::Task
        ) {
            for library in &self.definition.library_imports {
                self.types.extend(library.library.types.iter().map(|ty| {
                    (
                        format!(
                            "{} {} / {}",
                            library.library.name, library.library.version, ty.name
                        ),
                        PinType::LibraryType {
                            import: library.id,
                            type_id: ty.id,
                        },
                    )
                }));
            }
            for outer in &self.definition.imports {
                for library in &outer.signature.required_library_types {
                    self.types.extend(library.library.types.iter().map(|ty| {
                        (
                            format!(
                                "{} / {} {} / {}",
                                outer.name, library.library.name, library.library.version, ty.name
                            ),
                            PinType::ImportedLibraryType {
                                import: outer.id,
                                library: library.id,
                                type_id: ty.id,
                            },
                        )
                    }));
                }
            }
        }
        if matches!(
            self.category,
            MemberCategory::Function | MemberCategory::Task | MemberCategory::Local
        ) {
            for import in &self.definition.imports {
                self.types.extend(
                    import
                        .signature
                        .required_types
                        .iter()
                        .chain(
                            import
                                .signature
                                .required_import_types
                                .iter()
                                .flat_map(|contract| &contract.types),
                        )
                        .map(|ty| {
                            (
                                format!("{} / {}", import.name, ty.name),
                                PinType::ImportedType {
                                    import: import.id,
                                    type_id: ty.id,
                                },
                            )
                        }),
                );
            }
        }
        self.choices.clear();
        let doc = self.context.asset.into_raw();
        let def = self.definition.id;
        match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                for item in &self.definition.interfaces {
                    if item.kind
                        != if self.category == MemberCategory::Function {
                            InterfaceKind::Function
                        } else {
                            InterfaceKind::Task
                        }
                    {
                        continue;
                    }
                    let row = |p: &PortDeclaration| RowDraft {
                        name: p.name.clone(),
                        ty: p.data_type,
                        reference: Some(blueprint_editor::behavior::declaration_port_ref(
                            doc,
                            def,
                            "interfaces",
                            item.id,
                            p.id,
                        )),
                    };
                    self.choices.push((
                        item.name.clone(),
                        Draft {
                            pure: item.purity == FunctionPurity::Pure,
                            visibility: item.visibility,
                            target: Some(blueprint_editor::behavior::member_ref(
                                doc,
                                def,
                                "interfaces",
                                item.id,
                            )),
                            name: item.name.clone(),
                            inputs: item.inputs.iter().map(row).collect(),
                            outputs: item.outputs.iter().map(row).collect(),
                            ..Default::default()
                        },
                    ));
                }
            }
            MemberCategory::Variable => {
                for item in &self.definition.variables {
                    self.choices.push((
                        item.name.clone(),
                        Draft {
                            target: Some(blueprint_editor::behavior::member_ref(
                                doc,
                                def,
                                "variables",
                                item.id,
                            )),
                            name: item.name.clone(),
                            ty: item.data_type,
                            initial: scalar_text(&item.default).unwrap_or_default(),
                            original: Some(item.default.clone()),
                            ..Default::default()
                        },
                    ));
                }
            }
            MemberCategory::Local => {
                if let Some(graph) = self.context.graph
                    && let Some(g) = self.definition.graphs.iter().find(|g| g.id == graph)
                {
                    for item in &g.locals {
                        self.choices.push((
                            item.name.clone(),
                            Draft {
                                target: Some(blueprint_editor::local_authoring::local_ref(
                                    doc, def, graph, item.id,
                                )),
                                name: item.name.clone(),
                                ty: item.data_type,
                                initial: scalar_text(&item.default).unwrap_or_default(),
                                original: Some(item.default.clone()),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            _ => {
                for item in &self.definition.types {
                    let mut draft = Draft {
                        target: Some(blueprint_editor::type_authoring::type_ref(
                            doc, def, item.id,
                        )),
                        name: item.name.clone(),
                        ..Default::default()
                    };
                    match (&item.body, self.category) {
                        (
                            TypeDeclarationKind::Array {
                                element, max_items, ..
                            },
                            MemberCategory::Array,
                        ) => {
                            draft.ty = *element;
                            draft.capacity = max_items.to_string();
                        }
                        (TypeDeclarationKind::Struct { fields }, MemberCategory::Struct) => {
                            draft.inputs = fields
                                .iter()
                                .map(|f| RowDraft {
                                    name: f.name.clone(),
                                    ty: f.data_type,
                                    reference: Some(blueprint_editor::type_authoring::member_ref(
                                        doc, def, item.id, "fields", f.id,
                                    )),
                                })
                                .collect();
                        }
                        (TypeDeclarationKind::Enum { variants }, MemberCategory::Enum) => {
                            draft.inputs = variants
                                .iter()
                                .map(|v| RowDraft {
                                    name: v.name.clone(),
                                    ty: PinType::Integer,
                                    reference: Some(blueprint_editor::type_authoring::member_ref(
                                        doc, def, item.id, "variants", v.id,
                                    )),
                                })
                                .collect();
                        }
                        _ => continue,
                    }
                    self.choices.push((item.name.clone(), draft));
                }
            }
        }
    }
    pub fn install_rows(&mut self, ui: &mut DeclarativeUi) {
        let theme = ui.theme();
        for (output, values) in [(false, &self.draft.inputs), (true, &self.draft.outputs)] {
            for index in 0..values.len() {
                let mut row = ROW.with(|p| {
                    p.instantiate(&eui::WidgetFactoryRegistry::new(), &theme)
                        .expect("member row")
                });
                let root = row.take_root();
                let parent = self
                    .template
                    .id(if output {
                        "member-outputs"
                    } else {
                        "member-inputs"
                    })
                    .unwrap();
                ui.runtime_mut().scene_mut().with_widget_mut(parent, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::VBox>()
                        .unwrap()
                        .add_child(root);
                });
                self.rows.push((output, index, row));
            }
        }
        self.install_complex(ui);
    }
    fn install_complex(&mut self, ui: &mut DeclarativeUi) {
        let is_complex = matches!(
            self.category,
            MemberCategory::Variable | MemberCategory::Local
        ) && matches!(
            self.draft.ty,
            PinType::NamedType(_)
                | PinType::ImportedType { .. }
                | PinType::LibraryType { .. }
                | PinType::ImportedLibraryType { .. }
        );
        if !is_complex {
            self.complex = None;
            self.complex_error = None;
            return;
        }
        if self.category == MemberCategory::Local && self.context.graph.is_none() {
            self.complex_error = Some("局部变量需要选择真实图".into());
            return;
        }
        let theme = ui.theme();
        let root = if let Some(complex) = &mut self.complex {
            complex.rebuild_view(&theme)
        } else {
            let value = match self.resolved_default() {
                Ok(value) => value,
                Err(error) => {
                    self.complex_error = Some(error);
                    return;
                }
            };
            let target = self.draft.target.clone().unwrap_or_else(|| {
                if self.category == MemberCategory::Local {
                    graph_semantic_ref(
                        self.context.asset.into_raw(),
                        GraphTarget::Definition {
                            definition: self.definition.id,
                            graph: self.context.graph.expect("local scope validated"),
                        },
                    )
                } else {
                    blueprint_editor::behavior::definition_ref(
                        self.context.asset.into_raw(),
                        self.definition.id,
                    )
                }
            });
            let entry = crate::slot_inspector::SlotEntry {
                target,
                label: self.draft.name.clone(),
                editor: crate::slot_inspector::SlotEditorKind::Value {
                    ty: self.draft.ty,
                    value,
                    types: match self.default_types() {
                        Ok(types) => types,
                        Err(error) => {
                            self.complex_error = Some(error);
                            return;
                        }
                    },
                },
            };
            match crate::slot_inspector::SlotInspector::new(vec![entry], &theme) {
                Ok((root, mut complex)) => {
                    complex.set_declaration_mode();
                    self.complex = Some(complex);
                    root
                }
                Err(error) => {
                    self.complex_error = Some(error);
                    return;
                }
            }
        };
        self.complex_error = None;
        let Some(panel_id) = self.template.id("member-complex-editor") else {
            return;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(panel_id, |widget| {
                let panel = widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap();
                let old = panel.children().map(|child| child.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                panel
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .expect("validated complex default editor");
            });
    }
    pub fn sync(&self, ui: &mut DeclarativeUi, enabled: bool, status: &str) {
        use crate::form_projection as projection;
        let scene = ui.runtime_mut().scene_mut();
        if let Some(id) = self.template.id("member-open-graph") {
            projection::button(scene, id, self.selected_member_graph().is_some());
        }
        if let Some(id) = self.template.id("member-tree") {
            let selected = self
                .member_tree
                .iter()
                .flat_map(|root| &root.children)
                .find_map(|row| {
                    crate::hierarchy::member_selection(self.context, &self.definition, &row.key)
                        .filter(|choice| {
                            choice.category == self.category && choice.target == self.draft.target
                        })
                        .map(|_| row.key.clone())
                });
            let keys = selected.iter().cloned().collect::<Vec<_>>();
            projection::update::<TreeView>(
                scene,
                id,
                |tree| {
                    !tree_rows_equal(tree.roots(), &self.member_tree)
                        || tree.selected_keys() != keys
                        || tree.primary_key() != selected.as_deref()
                },
                |tree| {
                    if !tree_rows_equal(tree.roots(), &self.member_tree) {
                        tree.set_roots(self.member_tree.clone());
                    }
                    tree.set_selected_keys(&keys, selected.as_deref());
                },
            );
        }
        if let Some(id) = self.template.id("member-pure") {
            let enabled = enabled && self.category == MemberCategory::Function;
            projection::update::<eui::Checkbox>(
                scene,
                id,
                |w| w.is_checked() != self.draft.pure || w.is_enabled() != enabled,
                |w| {
                    w.set_checked(self.draft.pure);
                    w.set_enabled(enabled);
                },
            );
        }
        if let Some(id) = self.template.id("member-visibility") {
            projection::select(
                scene,
                id,
                vec![
                    SelectOption::new("public", "公开"),
                    SelectOption::new("private", "私有"),
                ],
                Some(usize::from(
                    self.draft.visibility == InterfaceVisibility::Private,
                )),
                enabled
                    && matches!(
                        self.category,
                        MemberCategory::Function | MemberCategory::Task
                    ),
            );
        }
        for (key, options, selected) in [
            (
                "member-category",
                self.categories()
                    .iter()
                    .map(|c| c.label().to_string())
                    .collect::<Vec<_>>(),
                self.categories().iter().position(|c| *c == self.category),
            ),
            (
                "member-existing",
                std::iter::once("新建声明".into())
                    .chain(self.choices.iter().map(|(name, _)| name.clone()))
                    .collect(),
                Some(self.selected),
            ),
            (
                "member-type",
                self.types.iter().map(|(name, _)| name.clone()).collect(),
                self.types.iter().position(|(_, ty)| *ty == self.draft.ty),
            ),
        ] {
            let mut options: Vec<_> = options
                .into_iter()
                .enumerate()
                .map(|(i, s)| SelectOption::new(i.to_string(), s))
                .collect();
            if key == "member-category"
                && self.context.graph.is_none()
                && let Some(index) = self
                    .categories()
                    .iter()
                    .position(|c| *c == MemberCategory::Local)
            {
                options[index] = options[index].clone().with_disabled(true);
            }
            projection::select(
                scene,
                self.template.id(key).unwrap(),
                options,
                selected,
                enabled || matches!(key, "member-category" | "member-existing"),
            );
        }
        if let Some(id) = self.template.id("member-scope") {
            let scope = match self.category {
                MemberCategory::Variable => "实例变量 · 属于当前蓝图定义，实例各自持有值",
                MemberCategory::Local => "图局部变量 · 仅在当前图内可见",
                MemberCategory::Function => "函数参数 · 调用时提供输入；签名无作者默认值",
                _ => "蓝图声明 · 当前定义",
            };
            projection::label(scene, id, scope);
        }
        for (key, value) in [
            ("member-name", &self.draft.name),
            ("member-capacity", &self.draft.capacity),
            ("member-initial", &self.draft.initial),
        ] {
            let Some(id) = self.template.id(key) else {
                continue;
            };
            let read_only = !enabled
                || key == "member-initial"
                    && !matches!(
                        self.category,
                        MemberCategory::Variable | MemberCategory::Local
                    )
                || key == "member-initial"
                    && !matches!(
                        self.draft.ty,
                        PinType::Boolean
                            | PinType::Integer
                            | PinType::Number
                            | PinType::String
                            | PinType::Text
                            | PinType::Name
                            | PinType::Color
                            | PinType::Vector
                    );
            projection::input(scene, id, value, read_only);
        }
        for (output, index, row) in &self.rows {
            let draft = if *output {
                &self.draft.outputs[*index]
            } else {
                &self.draft.inputs[*index]
            };
            projection::input(scene, row.id("row-name").unwrap(), &draft.name, !enabled);
            let options = self
                .types
                .iter()
                .enumerate()
                .map(|(i, (n, _))| SelectOption::new(i.to_string(), n))
                .collect();
            projection::select(
                scene,
                row.id("row-type").unwrap(),
                options,
                self.types.iter().position(|(_, t)| *t == draft.ty),
                enabled && self.category != MemberCategory::Enum,
            );
            projection::button(scene, row.id("row-remove").unwrap(), enabled);
            for (key, allowed) in [
                ("row-up", *index > 0),
                (
                    "row-down",
                    *index + 1
                        < if *output {
                            self.draft.outputs.len()
                        } else {
                            self.draft.inputs.len()
                        },
                ),
            ] {
                if let Some(id) = row.id(key) {
                    projection::button(scene, id, enabled && allowed);
                }
            }
        }
        for key in [
            "member-apply",
            "member-delete",
            "member-cancel",
            "member-add-input",
            "member-add-output",
        ] {
            let enabled = (enabled || key == "member-cancel")
                && match key {
                    "member-delete" => self.draft.target.is_some(),
                    "member-add-output" => {
                        matches!(
                            self.category,
                            MemberCategory::Function | MemberCategory::Task
                        ) && self.draft.outputs.len() < 256
                    }
                    "member-add-input" => {
                        matches!(
                            self.category,
                            MemberCategory::Function
                                | MemberCategory::Task
                                | MemberCategory::Struct
                                | MemberCategory::Enum
                        ) && self.draft.inputs.len() < 256
                    }
                    _ => true,
                };
            projection::button(scene, self.template.id(key).unwrap(), enabled);
        }
        projection::label(
            scene,
            self.template.id("member-status").unwrap(),
            self.complex_error.as_deref().unwrap_or(status),
        );
        if let Some(complex) = &self.complex {
            complex.sync(
                ui,
                enabled,
                "在此编辑嵌套值；点击下方“确认修改”一次提交声明。",
            );
        }
    }
    pub fn is_navigation(&self, action: &UiAction) -> bool {
        if self.template.id("member-tree") == Some(action.source)
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
        {
            return true;
        }
        self.complex
            .as_ref()
            .is_some_and(|complex| complex.is_navigation(action))
            || action.kind == UiActionKind::SelectionChanged
                && ["member-category", "member-existing"]
                    .iter()
                    .any(|id| self.template.id(id) == Some(action.source))
            || action.kind == UiActionKind::Activated
                && self.template.id("member-cancel") == Some(action.source)
    }
    pub fn action(&mut self, action: &UiAction) -> Result<Option<MemberFormEvent>, String> {
        if self.template.id("member-open-graph") == Some(action.source)
            && action.kind == UiActionKind::Activated
        {
            return Ok(self.selected_member_graph().map(MemberFormEvent::OpenGraph));
        }
        if action.kind == UiActionKind::Activated {
            let movement = self.rows.iter().find_map(|(output, index, row)| {
                if row.id("row-up") == Some(action.source) {
                    index.checked_sub(1).map(|next| (*output, *index, next))
                } else if row.id("row-down") == Some(action.source) {
                    Some((*output, *index, *index + 1))
                } else {
                    None
                }
            });
            if let Some((output, from, to)) = movement {
                return self.reorder_port(self.context, output, from, to).map(Some);
            }
        }
        if self.template.id("member-pure") == Some(action.source)
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = &action.value
        {
            if self.category != MemberCategory::Function {
                return Err("异步任务不能标记为纯函数".into());
            }
            self.draft.pure = *value;
            self.dirty = true;
            return Ok(Some(MemberFormEvent::Changed));
        }
        if self.template.id("member-visibility") == Some(action.source)
            && action.kind == UiActionKind::SelectionChanged
            && let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } = &action.value
        {
            self.draft.visibility = match value.as_str() {
                "public" => InterfaceVisibility::Public,
                "private" => InterfaceVisibility::Private,
                _ => return Err("函数可见性选项已失效".into()),
            };
            self.dirty = true;
            return Ok(Some(MemberFormEvent::Changed));
        }
        if self.template.id("member-tree") == Some(action.source)
            && matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::Activated
            )
        {
            if let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
                && let Some(selection) =
                    crate::hierarchy::member_selection(self.context, &self.definition, key)
            {
                if action.kind == UiActionKind::Activated
                    && let Some(graph) = selection.graph
                {
                    return Ok(Some(MemberFormEvent::OpenGraph(graph)));
                }
                return self.select_member(&selection).map(Some);
            }
            return Ok(None);
        }
        if let Some(complex) = &mut self.complex
            && let Some(event) = complex.action(action)?
        {
            self.dirty = true;
            return Ok(Some(if complex.needs_rebuild() {
                MemberFormEvent::Rebuild
            } else {
                let _ = event; // Slot confirmation only stages this declaration Draft.
                MemberFormEvent::Changed
            }));
        }
        let choice = match &action.value {
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } if action.kind == UiActionKind::SelectionChanged => key.parse::<usize>().ok(),
            _ => None,
        };
        for (key, value) in [
            ("member-name", &mut self.draft.name),
            ("member-capacity", &mut self.draft.capacity),
            ("member-initial", &mut self.draft.initial),
        ] {
            if self.template.id(key) == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Text(text) = &action.value
            {
                if text.len() > 1024 {
                    return Err("输入超过 1024 字符预算".into());
                }
                *value = text.clone();
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
        }
        if let Some(index) = choice {
            if self.template.id("member-category") == Some(action.source) {
                let category = *self.categories().get(index).ok_or("声明类别已失效")?;
                if category == MemberCategory::Local && self.context.graph.is_none() {
                    return Err("局部变量需要选择真实图".into());
                }
                self.category = category;
                self.refresh_choices();
                self.selected = 0;
                self.draft = Draft::default();
                self.complex = None;
                self.complex_error = None;
                self.dirty = false;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
            if self.template.id("member-existing") == Some(action.source) {
                self.draft = if index == 0 {
                    Draft::default()
                } else {
                    self.choices.get(index - 1).ok_or("声明已失效")?.1.clone()
                };
                self.selected = index;
                self.complex = None;
                self.complex_error = None;
                self.dirty = false;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
            if self.template.id("member-type") == Some(action.source) {
                let next_type = self.types.get(index).ok_or("类型已失效")?.1;
                if next_type == self.draft.ty {
                    return Ok(None);
                }
                let was_complex = self.complex.is_some();
                if matches!(
                    self.category,
                    MemberCategory::Variable | MemberCategory::Local
                ) {
                    let next_value = if self.draft.target.is_some() {
                        let current = self.resolved_default()?;
                        convert_default(&current, self.draft.ty, next_type)
                            .ok_or_else(|| "默认值不能安全转换到所选类型；原值未改变".to_string())?
                    } else {
                        crate::slot_inspector::default_value(&self.default_types()?, next_type, 0)?
                    };
                    self.draft.initial = scalar_text(&next_value).unwrap_or_default();
                }
                self.draft.ty = next_type;
                self.complex = None;
                self.complex_error = None;
                self.dirty = true;
                return Ok(Some(
                    if was_complex
                        || matches!(
                            next_type,
                            PinType::NamedType(_)
                                | PinType::ImportedType { .. }
                                | PinType::LibraryType { .. }
                                | PinType::ImportedLibraryType { .. }
                        )
                    {
                        MemberFormEvent::Rebuild
                    } else {
                        MemberFormEvent::Changed
                    },
                ));
            }
        }
        for (output, index, row) in &self.rows {
            let values = if *output {
                &mut self.draft.outputs
            } else {
                &mut self.draft.inputs
            };
            if row.id("row-name") == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
                && let UiActionValue::Text(text) = &action.value
            {
                if text.len() > 1024 {
                    return Err("成员名称超出预算".into());
                }
                values[*index].name = text.clone();
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
            if row.id("row-type") == Some(action.source)
                && let Some(i) = choice
            {
                values[*index].ty = self.types.get(i).ok_or("类型已失效")?.1;
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Changed));
            }
            if row.id("row-remove") == Some(action.source) && action.kind == UiActionKind::Activated
            {
                values.remove(*index);
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
        }
        if action.kind != UiActionKind::Activated {
            return Ok(None);
        }
        if self.template.id("member-cancel") == Some(action.source) {
            self.cancel_draft_model();
            return Ok(Some(MemberFormEvent::Rebuild));
        }
        for (key, output) in [("member-add-input", false), ("member-add-output", true)] {
            if self.template.id(key) == Some(action.source) {
                let rows = if output {
                    &mut self.draft.outputs
                } else {
                    &mut self.draft.inputs
                };
                if rows.len() >= 256 {
                    return Err("成员最多 256 项".into());
                }
                rows.push(RowDraft {
                    name: format!("value{}", rows.len() + 1),
                    ty: self.draft.ty,
                    reference: None,
                });
                self.dirty = true;
                return Ok(Some(MemberFormEvent::Rebuild));
            }
        }
        if self.template.id("member-apply") == Some(action.source) {
            return self
                .request(false)
                .map(|r| Some(MemberFormEvent::Submit(r)));
        }
        if self.template.id("member-delete") == Some(action.source) {
            return self.request(true).map(|r| Some(MemberFormEvent::Submit(r)));
        }
        Ok(None)
    }
    fn request(&self, delete: bool) -> Result<AuthorMemberRequest, String> {
        if self.category == MemberCategory::Local && self.context.graph.is_none() {
            return Err("局部变量需要选择真实图".into());
        }
        let doc = self.context.asset.into_raw();
        let def = self.definition.id;
        let exists = self.draft.target.is_some();
        let target = self.draft.target.clone().unwrap_or_else(|| {
            if self.category == MemberCategory::Local {
                graph_semantic_ref(
                    doc,
                    GraphTarget::Definition {
                        definition: def,
                        graph: self.context.graph.expect("local graph validated"),
                    },
                )
            } else {
                blueprint_editor::behavior::definition_ref(doc, def)
            }
        });
        let operation = match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                if delete {
                    "behavior.interface_delete"
                } else if exists {
                    "behavior.interface_set"
                } else if self.category == MemberCategory::Task {
                    "behavior.task_create"
                } else {
                    "behavior.function_create"
                }
            }
            MemberCategory::Variable => {
                if delete {
                    "behavior.variable_delete"
                } else if exists {
                    "behavior.variable_set"
                } else {
                    "behavior.variable_create"
                }
            }
            MemberCategory::Local => {
                if delete {
                    "behavior.local_delete"
                } else if exists {
                    "behavior.local_set"
                } else {
                    "behavior.local_create"
                }
            }
            _ => {
                if delete {
                    "behavior.type_delete"
                } else if exists {
                    "behavior.type_set"
                } else {
                    "behavior.type_create"
                }
            }
        };
        if delete {
            if !exists {
                return Err("请先选择现有声明".into());
            }
            return Ok(AuthorMemberRequest {
                target,
                operation: name(operation),
                arguments: Default::default(),
            });
        }
        if self.draft.name.trim().is_empty() {
            return Err("请填写名称".into());
        }
        let mut arguments: BTreeMap<_, _> = [(
            name("behavior.name"),
            SemanticValue::Text(self.draft.name.clone()),
        )]
        .into();
        if matches!(
            self.category,
            MemberCategory::Function | MemberCategory::Task
        ) {
            arguments.insert(
                name("behavior.pure"),
                SemanticValue::Bool(self.category == MemberCategory::Function && self.draft.pure),
            );
            arguments.insert(
                name("behavior.visibility"),
                SemanticValue::Text(
                    match self.draft.visibility {
                        InterfaceVisibility::Public => "public",
                        InterfaceVisibility::Private => "private",
                    }
                    .into(),
                ),
            );
        }
        let row_value = |row: &RowDraft, reference_key: &str, typed: bool| {
            let mut value: BTreeMap<_, _> =
                [(name("behavior.name"), SemanticValue::Text(row.name.clone()))].into();
            if typed {
                value.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(row.ty),
                );
            }
            if let Some(reference) = &row.reference {
                value.insert(
                    name(reference_key),
                    SemanticValue::Reference(Box::new(reference.clone())),
                );
            }
            SemanticValue::Object(value)
        };
        match self.category {
            MemberCategory::Function | MemberCategory::Task => {
                if exists {
                    arguments.insert(
                        name("behavior.kind"),
                        SemanticValue::Text(
                            if self.category == MemberCategory::Task {
                                "task"
                            } else {
                                "function"
                            }
                            .into(),
                        ),
                    );
                }
                arguments.insert(
                    name("behavior.inputs"),
                    SemanticValue::List(
                        self.draft
                            .inputs
                            .iter()
                            .map(|r| row_value(r, "behavior.port", true))
                            .collect(),
                    ),
                );
                arguments.insert(
                    name("behavior.outputs"),
                    SemanticValue::List(
                        self.draft
                            .outputs
                            .iter()
                            .map(|r| row_value(r, "behavior.port", true))
                            .collect(),
                    ),
                );
            }
            MemberCategory::Variable => {
                arguments.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                let value = self.resolved_default()?;
                arguments.insert(
                    name("behavior.value"),
                    blueprint_editor::behavior::author_value_semantic(&value),
                );
            }
            MemberCategory::Local => {
                arguments.insert(
                    name("behavior.type"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                // Existing lexical defaults are loaded by ID; a changed scalar value
                // becomes one Project Command together with any name/type change.
                let type_changed = self
                    .choices
                    .iter()
                    .find(|(_, draft)| draft.target == self.draft.target)
                    .is_some_and(|(_, draft)| draft.ty != self.draft.ty);
                if !exists
                    || type_changed
                    || self.draft.original.as_ref().and_then(scalar_text).as_ref()
                        != Some(&self.draft.initial)
                {
                    let value = self.resolved_default()?;
                    arguments.insert(
                        name("behavior.value"),
                        blueprint_editor::behavior::author_value_semantic(&value),
                    );
                }
            }
            MemberCategory::Array => {
                let capacity = self
                    .draft
                    .capacity
                    .parse::<i64>()
                    .ok()
                    .filter(|v| (1..=4096).contains(v))
                    .ok_or("数组容量必须是 1–4096 的整数")?;
                arguments.insert(name("behavior.kind"), SemanticValue::Text("array".into()));
                arguments.insert(
                    name("behavior.element"),
                    blueprint_editor::public_interface::pin_type_semantic(self.draft.ty),
                );
                arguments.insert(name("behavior.max_items"), SemanticValue::Integer(capacity));
            }
            MemberCategory::Struct => {
                arguments.insert(name("behavior.kind"), SemanticValue::Text("struct".into()));
                arguments.insert(
                    name("behavior.fields"),
                    SemanticValue::List(
                        self.draft
                            .inputs
                            .iter()
                            .map(|r| row_value(r, "behavior.field", true))
                            .collect(),
                    ),
                );
            }
            MemberCategory::Enum => {
                arguments.insert(name("behavior.kind"), SemanticValue::Text("enum".into()));
                arguments.insert(
                    name("behavior.variants"),
                    SemanticValue::List(
                        self.draft
                            .inputs
                            .iter()
                            .map(|r| row_value(r, "behavior.variant", false))
                            .collect(),
                    ),
                );
            }
        }
        Ok(AuthorMemberRequest {
            target,
            operation: name(operation),
            arguments,
        })
    }
}

#[cfg(test)]
#[path = "author_function_layout_tests.rs"]
mod function_layout_tests;

#[cfg(test)]
#[path = "author_library_type_tests.rs"]
mod library_type_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    fn select_type(
        form: &mut BlueprintAuthorForm,
        ty: PinType,
    ) -> Result<Option<MemberFormEvent>, String> {
        let index = form
            .types
            .iter()
            .position(|(_, candidate)| *candidate == ty)
            .unwrap();
        let source = form.template.id("member-type").unwrap();
        form.action(
            &UiAction::new(source, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::Text(index.to_string())),
                },
            ),
        )
    }
    fn fixture() -> (
        BlueprintProjectAdapter,
        Vec<u8>,
        BlueprintAuthorForm,
        SequenceIdGenerator,
    ) {
        let mut ids = SequenceIdGenerator::new(9900100);
        let adapter = BlueprintProjectAdapter::new();
        let asset = ids.generate();
        let bytes = adapter.create_document(asset).unwrap();
        let doc = decode_program(&bytes).unwrap();
        let def = doc.attachment.inline_definition().unwrap().clone();
        let context = BlueprintEditContext {
            project: ids.generate(),
            asset,
            graph: GraphTarget::Definition {
                definition: def.id,
                graph: doc.main_graph,
            },
            project_revision: cell_project::ProjectRevision::new(0),
            document_revision: 0,
        };
        let (_, form) = BlueprintAuthorForm::new(context, def, &Theme::default());
        (adapter, bytes, form, ids)
    }
    #[test]
    fn unchanged_library_source_projection_keeps_mesh_clean() {
        let (root, view) = LibrarySourceView::new(&Theme::default());
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            });
        let choices = vec!["Library".to_string()];
        view.sync(&mut ui, &choices, Some(0), "name", "ready", true);
        let size = math::Vec2::new(480., 600.);
        for _ in 0..2 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..3 {
            view.sync(&mut ui, &choices, Some(0), "name", "ready", true);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(
                !frame.mesh_changed,
                "same library source form must not repaint"
            );
        }
        // Project the final control policy once, including a disabled library
        // owner. Re-enabling then disabling within every sync would still dirty it.
        for host_controls in [true, false] {
            let state = LibraryFormState {
                choices: &choices,
                selected: Some(0),
                asset_name: "draft",
                status: "source current",
                ready: false,
                can_extract: false,
                can_open: false,
                host_controls,
            };
            view.sync_controls(&mut ui, state);
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            for _ in 0..3 {
                view.sync_controls(&mut ui, state);
                let frame = ui
                    .runtime_mut()
                    .scene_mut()
                    .update(size, Default::default());
                assert_eq!(frame.timings.layout_passes, 0);
                assert!(!frame.mesh_changed);
            }
        }
    }
    #[test]
    fn unchanged_declaration_sync_keeps_layout_and_mesh_clean() {
        for variables in [true, false] {
            let (_, _, initial, _) = fixture();
            let context = initial.context();
            let definition = initial.definition.clone();
            let (root, mut form) = if variables {
                BlueprintAuthorForm::new_variables_shared(context, definition, &Theme::default())
            } else {
                BlueprintAuthorForm::new_functions_shared(context, definition, &Theme::default())
            };
            let mut ui = DeclarativeUi::new_with_theme(
                r#"<OverlayPanel id="host"/>"#,
                "",
                &eui::WidgetFactoryRegistry::new(),
                BTreeMap::new(),
                Theme::default(),
                eui::FontAtlas::default(),
            )
            .unwrap();
            let host = ui.output().id("host").unwrap();
            ui.runtime_mut().scene_mut().with_widget_mut(host, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            });
            form.install_rows(&mut ui);
            form.sync(&mut ui, true, "ready");
            let size = math::Vec2::new(480., 600.);
            for _ in 0..2 {
                ui.runtime_mut()
                    .scene_mut()
                    .update(size, Default::default());
            }
            let field = form.template.id("member-name").unwrap();
            form.action(
                &UiAction::new(field, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("local draft".into())),
            )
            .unwrap();
            form.sync(&mut ui, true, "ready");
            assert!(ui.runtime_mut().scene_mut().request_keyboard_focus(field));
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(field, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<TextInput>()
                        .unwrap()
                        .set_cursor(3);
                });
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            for _ in 0..3 {
                form.sync(&mut ui, true, "ready");
                let frame = ui
                    .runtime_mut()
                    .scene_mut()
                    .update(size, Default::default());
                assert_eq!(frame.timings.layout_passes, 0, "variables={variables}");
                assert!(
                    !frame.mesh_changed,
                    "unchanged declaration projection dirtied the window: variables={variables}"
                );
                assert_eq!(ui.runtime().scene().focused_widget(), Some(field));
                ui.runtime()
                    .scene()
                    .with_widget(field, |widget| {
                        let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                        assert_eq!(input.text(), "local draft");
                        assert_eq!(input.cursor(), 3);
                    })
                    .unwrap();
            }
            form.draft.name = "updated draft".into();
            form.sync(&mut ui, false, "permission changed");
            let changed = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert!(
                changed.mesh_changed,
                "meaningful edits must still update controls"
            );
            ui.runtime()
                .scene()
                .with_widget(field, |widget| {
                    let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                    assert_eq!(input.text(), "updated draft");
                    assert!(input.is_read_only());
                })
                .unwrap();
            form.sync(&mut ui, false, "permission changed");
            let stable = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert!(!stable.mesh_changed);
        }
    }

    #[test]
    fn instance_variable_form_creates_typed_default_and_retains_identity_on_edit() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        form.category = MemberCategory::Variable;
        form.draft.name = "速度".into();
        form.draft.ty = PinType::Number;
        form.draft.initial = "1.5".into();
        let intent = form.request(false).unwrap();
        assert_eq!(intent.operation.as_str(), "behavior.variable_create");
        let result = adapter
            .apply_action(
                form.context.asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let definition = decode_program(&result.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        assert_eq!(definition.variables[0].default, AuthorValue::Number(1.5));
        let id = definition.variables[0].id;
        form.definition = definition.into();
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        form.draft.name = "播放速度".into();
        form.draft.initial = "2".into();
        let intent = form.request(false).unwrap();
        let changed = adapter
            .apply_action(
                form.context.asset,
                &result.bytes,
                1,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(1),
                    dry_run: false,
                },
            )
            .unwrap();
        let document = decode_program(&changed.bytes).unwrap();
        let variable = &document.attachment.inline_definition().unwrap().variables[0];
        assert_eq!(variable.id, id);
        assert_eq!(variable.default, AuthorValue::Number(2.));
        form.draft.initial = "NaN".into();
        assert!(form.request(false).is_err());
    }
    #[test]
    fn local_create_has_explicit_literal_and_zero_graph_cannot_create_local() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        form.category = MemberCategory::Local;
        form.draft.name = "counter".into();
        let intent = form.request(false).unwrap();
        assert!(intent.arguments.contains_key(&name("behavior.value")));
        let result = adapter
            .apply_action(
                form.context.asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let def = decode_program(&result.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        assert_eq!(def.graphs.iter().map(|g| g.locals.len()).sum::<usize>(), 1);
        form.context.graph = None;
        assert!(form.request(false).is_err());
        form.category = MemberCategory::Array;
        assert_eq!(
            form.request(false).unwrap().operation.as_str(),
            "behavior.type_create"
        );
    }
    #[test]
    fn current_blueprint_variable_mode_uses_existing_declaration_commands() {
        let (_, _, form, _) = fixture();
        let (_, mut variables) = BlueprintAuthorForm::new_variables(
            form.context,
            form.definition.clone(),
            &Theme::default(),
        );
        assert_eq!(
            variables.categories(),
            &[
                MemberCategory::Variable,
                MemberCategory::Local,
                MemberCategory::Function
            ]
        );
        assert_eq!(variables.category, MemberCategory::Variable);
        assert!(variables.template.id("member-scope").is_some());
        variables.draft.name = "Speed".into();
        assert_eq!(
            variables.request(false).unwrap().operation.as_str(),
            "behavior.variable_create"
        );
        variables.category = MemberCategory::Local;
        assert_eq!(
            variables.request(false).unwrap().operation.as_str(),
            "behavior.local_create"
        );
        variables.category = MemberCategory::Function;
        assert_eq!(
            variables.request(false).unwrap().operation.as_str(),
            "behavior.function_create"
        );
    }
    #[test]
    fn existing_default_type_change_keeps_nonzero_value_and_rejects_incompatible_choice() {
        let (_, _, mut form, mut ids) = fixture();
        Arc::make_mut(&mut form.definition)
            .variables
            .push(VariableDeclaration {
                id: ids.generate(),
                name: "count".into(),
                data_type: PinType::Integer,
                default: AuthorValue::Integer(37),
            });
        form.category = MemberCategory::Variable;
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        select_type(&mut form, PinType::Number).unwrap();
        assert_eq!(form.draft.initial, "37");
        assert_eq!(form.draft.original, Some(AuthorValue::Integer(37)));
        let value = &form.request(false).unwrap().arguments[&name("behavior.value")];
        assert_eq!(
            blueprint_editor::behavior::parse_author_value(value).unwrap(),
            AuthorValue::Number(37.)
        );

        Arc::make_mut(&mut form.definition).variables[0].data_type = PinType::String;
        Arc::make_mut(&mut form.definition).variables[0].default =
            AuthorValue::String("true".into());
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        let error = match select_type(&mut form, PinType::Boolean) {
            Err(error) => error,
            Ok(_) => panic!("incompatible type must retain the current draft"),
        };
        assert!(error.contains("不能安全转换"));
        assert_eq!(form.draft.ty, PinType::String);
        assert_eq!(form.draft.initial, "true");
        assert_eq!(
            form.draft.original,
            Some(AuthorValue::String("true".into()))
        );

        let graph = form.context.graph.unwrap();
        Arc::make_mut(&mut form.definition)
            .graphs
            .iter_mut()
            .find(|value| value.id == graph)
            .unwrap()
            .locals
            .push(LocalVariableDeclaration {
                id: ids.generate(),
                name: "local_count".into(),
                data_type: PinType::Integer,
                default: AuthorValue::Integer(29),
            });
        form.category = MemberCategory::Local;
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        select_type(&mut form, PinType::Number).unwrap();
        assert_eq!(form.draft.initial, "29");
        let value = &form.request(false).unwrap().arguments[&name("behavior.value")];
        assert_eq!(
            blueprint_editor::behavior::parse_author_value(value).unwrap(),
            AuthorValue::Number(29.)
        );
    }
    #[test]
    fn array_default_tree_stays_draft_until_one_formal_variable_set_and_cancel_restores_original() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        let mut document = decode_program(&bytes).unwrap();
        let array_type = ids.generate();
        let variable = ids.generate();
        let definition = document.attachment.inline_definition_mut().unwrap();
        definition.types.push(TypeDeclaration {
            id: array_type,
            name: "Counts".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::Integer,
                max_items: 2,
            },
        });
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: "counts".into(),
            data_type: PinType::NamedType(array_type),
            default: AuthorValue::Array {
                ty: PinType::NamedType(array_type),
                items: vec![],
            },
        });
        let bytes = encode_program(&document).unwrap();
        form.definition = document
            .attachment
            .inline_definition()
            .unwrap()
            .clone()
            .into();
        form.category = MemberCategory::Variable;
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        // The real member-existing selection sets both the Draft and its index.
        // Cancel uses that index to restore the selected declaration.
        form.selected = 1;
        let (_, mut complex) = crate::slot_inspector::SlotInspector::new(
            vec![crate::slot_inspector::SlotEntry {
                target: form.draft.target.clone().unwrap(),
                label: "counts".into(),
                editor: crate::slot_inspector::SlotEditorKind::Value {
                    ty: form.draft.ty,
                    value: form.draft.original.clone().unwrap(),
                    types: form.default_types().unwrap(),
                },
            }],
            &Theme::default(),
        )
        .unwrap();
        complex.set_declaration_mode();
        form.complex = Some(complex);
        let add = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-add")
            .unwrap();
        assert!(matches!(
            form.action(&UiAction::new(add, UiActionKind::Activated))
                .unwrap(),
            Some(MemberFormEvent::Rebuild)
        ));
        form.complex
            .as_mut()
            .unwrap()
            .rebuild_view(&Theme::default());
        let add = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-add")
            .unwrap();
        form.action(&UiAction::new(add, UiActionKind::Activated))
            .unwrap();
        form.complex
            .as_mut()
            .unwrap()
            .rebuild_view(&Theme::default());
        let add = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-add")
            .unwrap();
        let budget_error = match form.action(&UiAction::new(add, UiActionKind::Activated)) {
            Err(error) => error,
            Ok(_) => panic!("array must obey the declared capacity"),
        };
        assert!(budget_error.contains("容量"));
        let remove = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-remove")
            .unwrap();
        form.action(&UiAction::new(remove, UiActionKind::Activated))
            .unwrap();
        form.complex
            .as_mut()
            .unwrap()
            .rebuild_view(&Theme::default());
        let path = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-path")
            .unwrap();
        form.action(
            &UiAction::new(path, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("1".into())),
                },
            ),
        )
        .unwrap();
        form.complex
            .as_mut()
            .unwrap()
            .rebuild_view(&Theme::default());
        let input = form
            .complex
            .as_mut()
            .unwrap()
            .output_mut()
            .id("slot-value")
            .unwrap();
        form.action(
            &UiAction::new(input, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("7".into())),
        )
        .unwrap();
        assert_eq!(
            decode_program(&bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .variables[0]
                .default,
            AuthorValue::Array {
                ty: PinType::NamedType(array_type),
                items: vec![]
            }
        );
        let submit = form
            .action(&UiAction::new(
                form.template.id("member-apply").unwrap(),
                UiActionKind::Activated,
            ))
            .unwrap();
        let Some(MemberFormEvent::Submit(intent)) = submit else {
            panic!("one formal declaration request required")
        };
        assert_eq!(intent.operation.as_str(), "behavior.variable_set");
        let request = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: intent.target,
            operation: intent.operation,
            arguments: intent.arguments,
            expected_revision: Some(0),
            dry_run: false,
        };
        let result = adapter
            .apply_action(form.context.asset, &bytes, 0, &request)
            .unwrap();
        assert!(!result.diff.changes.is_empty());
        assert!(!result.reverse_diff.changes.is_empty());
        let reopened =
            decode_program(&encode_program(&decode_program(&result.bytes).unwrap()).unwrap())
                .unwrap();
        assert_eq!(
            reopened.attachment.inline_definition().unwrap().variables[0].default,
            AuthorValue::Array {
                ty: PinType::NamedType(array_type),
                items: vec![AuthorValue::Integer(7)]
            }
        );

        form.action(&UiAction::new(
            form.template.id("member-cancel").unwrap(),
            UiActionKind::Activated,
        ))
        .unwrap();
        assert!(form.complex.is_none());
        let reset = form.request(false).unwrap();
        assert_eq!(
            blueprint_editor::behavior::parse_author_value(
                &reset.arguments[&name("behavior.value")]
            )
            .unwrap(),
            AuthorValue::Array {
                ty: PinType::NamedType(array_type),
                items: vec![]
            }
        );
    }
    #[test]
    fn local_default_edit_keeps_id_and_rejects_invalid_scalar() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        form.category = MemberCategory::Local;
        form.draft.name = "offset".into();
        form.draft.ty = PinType::Vector;
        form.draft.initial = "1, 2, 3".into();
        let intent = form.request(false).unwrap();
        let created = adapter
            .apply_action(
                form.context.asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let definition = decode_program(&created.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        let graph = definition
            .graphs
            .iter()
            .find(|graph| !graph.locals.is_empty())
            .unwrap();
        let id = graph.locals[0].id;
        assert_eq!(graph.locals[0].default, AuthorValue::Vector([1., 2., 3.]));
        form.definition = definition.into();
        form.refresh_choices();
        form.draft = form.choices[0].1.clone();
        form.draft.initial = "4, 5, 6".into();
        let intent = form.request(false).unwrap();
        assert_eq!(intent.operation.as_str(), "behavior.local_set");
        let changed = adapter
            .apply_action(
                form.context.asset,
                &created.bytes,
                1,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(1),
                    dry_run: false,
                },
            )
            .unwrap();
        let definition = decode_program(&changed.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        let local = definition
            .graphs
            .iter()
            .flat_map(|graph| &graph.locals)
            .find(|local| local.id == id)
            .unwrap();
        assert_eq!(local.default, AuthorValue::Vector([4., 5., 6.]));
        form.draft.initial = "1, NaN, 3".into();
        assert!(form.request(false).is_err());
    }
    #[test]
    fn function_form_builds_one_formal_command_and_port_rename_keeps_identity() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        form.draft.name = "calculate".into();
        form.draft.inputs.push(RowDraft {
            name: "input".into(),
            ty: PinType::Integer,
            reference: None,
        });
        form.draft.outputs.push(RowDraft {
            name: "result".into(),
            ty: PinType::Integer,
            reference: None,
        });
        let intent = form.request(false).unwrap();
        assert_eq!(intent.operation.as_str(), "behavior.function_create");
        let request = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: intent.target,
            operation: intent.operation,
            arguments: intent.arguments,
            expected_revision: Some(0),
            dry_run: false,
        };
        let result = adapter
            .apply_action(form.context.asset, &bytes, 0, &request)
            .unwrap();
        assert!(!result.diff.changes.is_empty());
        assert!(!result.reverse_diff.changes.is_empty());
        assert_eq!(form.definition.interfaces.len(), 0);
        let doc = decode_program(&result.bytes).unwrap();
        let definition = doc.attachment.inline_definition().unwrap().clone();
        assert_eq!(definition.interfaces.len(), 1);
        let port = definition.interfaces[0].inputs[0].id;
        let context = DeclarationContext {
            document_revision: 1,
            ..form.context
        };
        let (_, mut edited) =
            BlueprintAuthorForm::new_declaration(context, definition, &Theme::default());
        edited.refresh_choices();
        edited.draft = edited.choices[0].1.clone();
        edited.draft.inputs[0].name = "renamed".into();
        let intent = edited.request(false).unwrap();
        let request = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: intent.target,
            operation: intent.operation,
            arguments: intent.arguments,
            expected_revision: Some(1),
            dry_run: false,
        };
        let changed = adapter
            .apply_action(context.asset, &result.bytes, 1, &request)
            .unwrap();
        let changed = decode_program(&changed.bytes).unwrap();
        assert_eq!(
            changed.attachment.inline_definition().unwrap().interfaces[0].inputs[0].id,
            port
        );
        assert!(
            adapter
                .apply_action(context.asset, &result.bytes, 2, &request)
                .is_err()
        );
    }
    #[test]
    fn functions_panel_is_restricted_retains_controls_for_canvas_revisions_and_rejects_stale_draft_rebase()
     {
        let (_, _, form, _) = fixture();
        let (_, mut functions) = BlueprintAuthorForm::new_functions(
            form.context,
            form.definition.clone(),
            &Theme::default(),
        );
        assert_eq!(
            functions.categories(),
            &[MemberCategory::Function, MemberCategory::Task]
        );
        let control = functions.template.id("member-name").unwrap();
        let keys: Vec<_> = functions
            .member_tree
            .iter()
            .map(|row| row.key.clone())
            .collect();
        let mut next = functions.context;
        next.document_revision += 1;
        assert!(
            !functions
                .refresh_author(next, functions.definition.clone())
                .unwrap()
        );
        assert_eq!(functions.template.id("member-name"), Some(control));
        assert_eq!(
            functions
                .member_tree
                .iter()
                .map(|row| row.key.clone())
                .collect::<Vec<_>>(),
            keys
        );
        functions.draft.name = "draft".into();
        functions.dirty = true;
        let previous = functions.context;
        next.document_revision += 1;
        assert!(
            functions
                .refresh_author(next, functions.definition.clone())
                .is_err()
        );
        assert_eq!(functions.context, previous);
        assert_eq!(functions.draft.name, "draft");
    }
    #[test]
    fn function_form_flags_are_typed_and_task_cannot_be_pure() {
        let (_, _, form, _) = fixture();
        let (_, mut functions) = BlueprintAuthorForm::new_functions(
            form.context,
            form.definition.clone(),
            &Theme::default(),
        );
        functions.draft.name = "value".into();
        functions
            .action(
                &UiAction::new(
                    functions.template.id("member-pure").unwrap(),
                    UiActionKind::ValueChanged,
                )
                .with_value(UiActionValue::Bool(true)),
            )
            .unwrap();
        functions
            .action(
                &UiAction::new(
                    functions.template.id("member-visibility").unwrap(),
                    UiActionKind::SelectionChanged,
                )
                .with_value(UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text("private".into())),
                }),
            )
            .unwrap();
        let request = functions.request(false).unwrap();
        assert_eq!(
            request.arguments[&name("behavior.pure")],
            SemanticValue::Bool(true)
        );
        assert_eq!(
            request.arguments[&name("behavior.visibility")],
            SemanticValue::Text("private".into())
        );
        functions.category = MemberCategory::Task;
        assert!(
            functions
                .action(
                    &UiAction::new(
                        functions.template.id("member-pure").unwrap(),
                        UiActionKind::ValueChanged
                    )
                    .with_value(UiActionValue::Bool(true))
                )
                .is_err()
        );
    }
    #[test]
    fn function_tree_navigation_and_reordering_keep_exact_graph_and_port_identity() {
        let (adapter, bytes, mut form, mut ids) = fixture();
        form.draft.name = "organized".into();
        for label in ["first", "second"] {
            form.draft.inputs.push(RowDraft {
                name: label.into(),
                ty: PinType::Integer,
                reference: None,
            });
        }
        let intent = form.request(false).unwrap();
        let created = adapter
            .apply_action(
                form.context.asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let definition = decode_program(&created.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        let interface = &definition.interfaces[0];
        let target_graph = GraphTarget::Definition {
            definition: definition.id,
            graph: interface.graph.unwrap(),
        };
        let ports: Vec<_> = interface.inputs.iter().map(|port| port.id).collect();
        let next = DeclarationContext {
            document_revision: 1,
            ..form.context
        };
        let roots = crate::hierarchy::member_roots(next, &definition);
        let selected =
            crate::hierarchy::member_selection(next, &definition, &roots[0].children[1].key)
                .unwrap();
        let (_, mut functions) =
            BlueprintAuthorForm::new_functions(next, definition, &Theme::default());
        functions.select_member(&selected).unwrap();
        let old_source = functions.template.id("member-open-graph").unwrap();
        assert!(
            matches!(functions.action(&UiAction::new(old_source, UiActionKind::Activated)).unwrap(), Some(MemberFormEvent::OpenGraph(graph)) if graph == target_graph)
        );
        functions.reorder_port(next, false, 1, 0).unwrap();
        let changed = functions.request(false).unwrap();
        let result = adapter
            .apply_action(
                next.asset,
                &created.bytes,
                1,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: changed.target,
                    operation: changed.operation,
                    arguments: changed.arguments,
                    expected_revision: Some(1),
                    dry_run: false,
                },
            )
            .unwrap();
        let reopened = decode_program(&result.bytes).unwrap();
        assert_eq!(
            reopened.attachment.inline_definition().unwrap().interfaces[0]
                .inputs
                .iter()
                .map(|port| port.id)
                .collect::<Vec<_>>(),
            vec![ports[1], ports[0]]
        );
        functions.rebuild(&Theme::default());
        assert!(
            functions
                .action(&UiAction::new(old_source, UiActionKind::Activated))
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn display_retirement_cancels_only_unsubmitted_member_drafts() {
        let (_, _, mut form, _) = fixture();
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        form.category = MemberCategory::Struct;
        form.refresh_choices();
        form.draft.name = "PendingPair".into();
        form.draft.inputs.push(RowDraft {
            name: "count".into(),
            ty: PinType::Integer,
            reference: None,
        });
        form.dirty = true;
        let request = form.request(false).unwrap();
        form.mark_submitted(&request);
        let pending_draft = form.draft.clone();
        assert!(!form.cancel_unconfirmed_draft(&mut ui));
        assert!(
            form.draft == pending_draft,
            "submitted draft must be retained"
        );
        assert_eq!(
            form.submitted.as_ref().unwrap().request.operation,
            request.operation
        );
        assert_eq!(
            form.submitted.as_ref().unwrap().request.target,
            request.target
        );
        assert!(form.dirty);
        // A fresh local form without a sent request may discard the same shape.
        let (_, _, mut local, _) = fixture();
        local.category = MemberCategory::Struct;
        local.refresh_choices();
        local.draft = pending_draft;
        local.dirty = true;
        assert!(local.cancel_unconfirmed_draft(&mut ui));
        assert!(!local.has_draft(ui.runtime().scene()));
        assert!(local.submitted.is_none());
    }

    #[test]
    fn typed_members_emit_full_refs_and_cancel_retires_the_old_form_ids() {
        let (_, _, mut form, _) = fixture();
        form.category = MemberCategory::Struct;
        form.refresh_choices();
        form.draft.name = "Pair".into();
        form.draft.inputs.push(RowDraft {
            name: "count".into(),
            ty: PinType::Integer,
            reference: None,
        });
        let request = form.request(false).unwrap();
        assert_eq!(request.operation.as_str(), "behavior.type_create");
        let source = form.template.id("member-apply").unwrap();
        form.rebuild(&Theme::default());
        assert!(
            form.action(&UiAction::new(source, UiActionKind::Activated))
                .unwrap()
                .is_none()
        );
        form.category = MemberCategory::Array;
        form.draft.capacity = "4097".into();
        assert!(form.request(false).is_err());
    }
    #[test]
    fn purity_only_author_delivery_refreshes_mounted_tree_icons_without_replacing_controls() {
        let (adapter, bytes, mut creator, mut ids) = fixture();
        creator.draft.name = "same identity and label".into();
        let intent = creator.request(false).unwrap();
        let applied = adapter
            .apply_action(
                creator.context.asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: intent.target,
                    operation: intent.operation,
                    arguments: intent.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let definition = decode_program(&applied.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .clone();
        assert_eq!(definition.interfaces[0].purity, FunctionPurity::Impure);
        let context = DeclarationContext {
            document_revision: 1,
            ..creator.context()
        };
        let (root, mut form) = BlueprintAuthorForm::new_functions_shared(
            context,
            Arc::new(definition.clone()),
            &Theme::default(),
        );
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap()
            })
            .unwrap();
        form.install_rows(&mut ui);
        form.sync(&mut ui, true, "ready");
        let tree_id = form.template.id("member-tree").unwrap();
        let name_id = form.template.id("member-name").unwrap();
        let before = ui.runtime().scene().with_widget(tree_id, |widget| { let tree = widget.as_any().downcast_ref::<TreeView>().unwrap();let row = &tree.roots()[0].children[1];assert!(matches!(&row.icon, Some(eui::TreeNodeIcon::Ref(icon)) if *icon == cell_icons::builtin::editor::FUNCTION));(row.key.clone(),row.label.clone(),row.secondary.clone()) }).unwrap();
        let mut pure = definition;
        pure.interfaces[0].purity = FunctionPurity::Pure;
        let next = DeclarationContext {
            document_revision: 2,
            ..context
        };
        assert!(form.refresh_author(next, Arc::new(pure)).unwrap());
        form.sync(&mut ui, true, "ready");
        ui.runtime_mut()
            .scene_mut()
            .update(math::Vec2::new(640., 720.), Default::default());
        assert_eq!(form.template.id("member-tree"), Some(tree_id));
        assert_eq!(form.template.id("member-name"), Some(name_id));
        ui.runtime().scene().with_widget(tree_id, |widget| {let tree=widget.as_any().downcast_ref::<TreeView>().unwrap();let row=&tree.roots()[0].children[1];assert_eq!((row.key.clone(),row.label.clone(),row.secondary.clone()),before);assert!(matches!(&row.icon,Some(eui::TreeNodeIcon::Ref(icon)) if *icon==cell_icons::builtin::editor::FUNCTION_PURE),"purity-only change must reach the mounted row, not merely the next DTO");}).unwrap();
        form.member_tree[0].expanded_icon = Some(eui::TreeNodeIcon::reference(
            cell_icons::builtin::editor::FUNCTION_ASYNC,
        ));
        form.sync(&mut ui, true, "ready");
        ui.runtime().scene().with_widget(tree_id, |widget| {let tree=widget.as_any().downcast_ref::<TreeView>().unwrap();assert!(matches!(&tree.roots()[0].expanded_icon,Some(eui::TreeNodeIcon::Ref(icon)) if *icon==cell_icons::builtin::editor::FUNCTION_ASYNC),"expanded-icon-only change must not be skipped by row equality");}).unwrap();
    }
}

#[derive(Debug)]
pub enum LibraryFormIntent {
    CancelSource,
    OpenSource,
    Slots,
    Refresh,
    Select(usize),
    Name(String),
    Use,
    Extract,
}

/// Read-only state shared by the library selection and extraction controls.
#[derive(Clone, Copy)]
pub struct LibraryFormState<'a> {
    pub choices: &'a [String],
    pub selected: Option<usize>,
    pub asset_name: &'a str,
    pub status: &'a str,
    pub ready: bool,
    pub can_extract: bool,
    pub can_open: bool,
    pub host_controls: bool,
}

impl BlueprintAuthorForm {
    pub fn library_intent(&self, action: &UiAction) -> Option<LibraryFormIntent> {
        library_intent_for(&self.template, action)
    }
    pub fn sync_library(&self, ui: &mut DeclarativeUi, state: LibraryFormState<'_>) {
        sync_library_for(&self.template, ui, state)
    }
}
thread_local! {static SOURCE_FORM:ParsedTemplate=ParsedTemplate::parse("blueprint","behavior-source",1,include_str!("../ui/behavior-source.eui.xml"),"").expect("source form");}
pub struct LibrarySourceView {
    template: TemplateInstance,
}
impl LibrarySourceView {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = SOURCE_FORM.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("source build")
        });
        let root = template.take_root();
        (root, Self { template })
    }
    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn intent(&self, action: &UiAction) -> Option<LibraryFormIntent> {
        library_intent_for(&self.template, action)
    }
    pub fn sync_controls(&self, ui: &mut DeclarativeUi, state: LibraryFormState<'_>) {
        sync_library_for(&self.template, ui, state);
    }
    pub fn sync(
        &self,
        ui: &mut DeclarativeUi,
        choices: &[String],
        selected: Option<usize>,
        asset_name: &str,
        status: &str,
        ready: bool,
    ) {
        sync_library_for(
            &self.template,
            ui,
            LibraryFormState {
                choices,
                selected,
                asset_name,
                status,
                ready,
                can_extract: false,
                can_open: true,
                host_controls: true,
            },
        )
    }
}
fn library_intent_for(template: &TemplateInstance, action: &UiAction) -> Option<LibraryFormIntent> {
    if template.id("library-choice") == Some(action.source)
        && action.kind == UiActionKind::SelectionChanged
        && let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
    {
        return key.parse().ok().map(LibraryFormIntent::Select);
    }
    if template.id("library-name") == Some(action.source)
        && action.kind == UiActionKind::ValueChanged
        && let UiActionValue::Text(text) = &action.value
    {
        return Some(LibraryFormIntent::Name(text.clone()));
    }
    if action.kind != UiActionKind::Activated {
        return None;
    }
    [
        ("library-cancel", LibraryFormIntent::CancelSource),
        ("library-open", LibraryFormIntent::OpenSource),
        ("slot-refresh", LibraryFormIntent::Slots),
        ("library-refresh", LibraryFormIntent::Refresh),
        ("library-use", LibraryFormIntent::Use),
        ("library-extract", LibraryFormIntent::Extract),
    ]
    .into_iter()
    .find(|(id, _)| template.id(id) == Some(action.source))
    .map(|(_, intent)| intent)
}
fn sync_library_for(
    template: &TemplateInstance,
    ui: &mut DeclarativeUi,
    state: LibraryFormState<'_>,
) {
    use crate::form_projection as projection;
    let LibraryFormState {
        choices,
        selected,
        asset_name,
        status,
        ready,
        can_extract,
        can_open,
        host_controls,
    } = state;
    let scene = ui.runtime_mut().scene_mut();
    let options = choices
        .iter()
        .enumerate()
        .map(|(i, s)| SelectOption::new(i.to_string(), s))
        .collect();
    projection::select(
        scene,
        template.id("library-choice").unwrap(),
        options,
        selected,
        ready,
    );
    projection::input(
        scene,
        template.id("library-name").unwrap(),
        asset_name,
        !host_controls,
    );
    let status = if host_controls {
        status
    } else {
        "蓝图库仅保存共享代码；实例参数在使用此库的宿主资源中编辑。"
    };
    projection::label(scene, template.id("library-status").unwrap(), status);
    for key in [
        "library-refresh",
        "library-use",
        "library-extract",
        "slot-refresh",
        "library-open",
        "library-cancel",
    ] {
        let enabled = match key {
            "library-cancel" => true,
            _ if !host_controls => false,
            "library-use" => ready && selected.is_some(),
            "library-extract" => can_extract,
            "library-open" => can_open,
            _ => true,
        };
        projection::button(scene, template.id(key).unwrap(), enabled);
    }
}

impl BlueprintAuthorForm {
    pub fn slot_panel(&self) -> eui::WidgetId {
        self.template.id("slot-panel").unwrap()
    }
}
impl LibrarySourceView {
    pub fn slot_panel(&self) -> eui::WidgetId {
        self.template.id("slot-panel").unwrap()
    }
}

fn set_library_navigation(template: &TemplateInstance, ui: &mut DeclarativeUi, enabled: bool) {
    crate::form_projection::button(
        ui.runtime_mut().scene_mut(),
        template.id("library-open").unwrap(),
        enabled,
    );
}

impl BlueprintAuthorForm {
    pub fn set_library_navigation(&self, ui: &mut DeclarativeUi, enabled: bool) {
        set_library_navigation(&self.template, ui, enabled)
    }
}
impl LibrarySourceView {
    pub fn set_library_navigation(&self, ui: &mut DeclarativeUi, enabled: bool) {
        set_library_navigation(&self.template, ui, enabled)
    }
}

impl BlueprintAuthorForm {
    pub fn disable_host_controls(&self, ui: &mut DeclarativeUi) {
        use crate::form_projection as projection;
        let scene = ui.runtime_mut().scene_mut();
        for key in [
            "library-refresh",
            "library-use",
            "library-extract",
            "library-open",
            "slot-refresh",
        ] {
            projection::button(scene, self.template.id(key).unwrap(), false);
        }
        projection::update::<TextInput>(
            scene,
            self.template.id("library-name").unwrap(),
            |w| !w.is_read_only(),
            |w| w.set_read_only(true),
        );
        projection::label(
            scene,
            self.template.id("library-status").unwrap(),
            "蓝图库仅保存共享代码；实例参数在使用此库的宿主资源中编辑。",
        );
    }
}

impl BlueprintAuthorForm {
    pub fn has_composition(&self, scene: &eui::UiScene) -> bool {
        self.complex
            .as_ref()
            .is_some_and(|complex| complex.has_composition(scene))
            || std::iter::once(self.template.id("member-name"))
                .chain(std::iter::once(self.template.id("member-capacity")))
                .chain(std::iter::once(self.template.id("member-initial")))
                .chain(self.rows.iter().map(|(_, _, row)| row.id("row-name")))
                .flatten()
                .any(|id| {
                    scene
                        .with_widget(id, |w| {
                            w.as_any()
                                .downcast_ref::<TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                })
    }
    pub fn source_has_composition(&self, scene: &eui::UiScene) -> bool {
        source_has_composition(&self.template, scene)
    }
    pub fn retire_source_composition(&self, scene: &mut eui::UiScene) {
        retire_source_composition(&self.template, scene);
    }
}
impl LibrarySourceView {
    pub fn source_has_composition(&self, scene: &eui::UiScene) -> bool {
        source_has_composition(&self.template, scene)
    }
    pub fn retire_source_composition(&self, scene: &mut eui::UiScene) {
        retire_source_composition(&self.template, scene);
    }
}
fn source_has_composition(template: &TemplateInstance, scene: &eui::UiScene) -> bool {
    scene
        .with_widget(template.id("library-name").unwrap(), |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .is_some_and(|input| !input.preedit().is_empty())
        })
        .unwrap_or(false)
}

fn retire_source_composition(template: &TemplateInstance, scene: &mut eui::UiScene) {
    if let Some(id) = template.id("library-name") {
        scene.retire_widget_edit_session(id, true);
    }
}
