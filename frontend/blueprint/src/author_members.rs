//! 蓝图成员作者表单（`author_members`）门面：整合生命周期、表单同步、库源码视图与单元测试子模块。

//! 受预算约束的声明草稿；确认后向 Project 产生类型化请求。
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
 static MEMBER_VARIABLE:ParsedTemplate=ParsedTemplate::parse("blueprint","member-variable",1,include_str!("../ui/member-variable.eui.xml"),"").expect("member variable form");
 static MEMBER_DEFAULT:ParsedTemplate=ParsedTemplate::parse("blueprint","member-default",1,include_str!("../ui/member-default.eui.xml"),"").expect("member default form");
 static MEMBER_FUNCTION_INLINE:ParsedTemplate=ParsedTemplate::parse("blueprint","member-function-inline",1,include_str!("../ui/member-function-inline.eui.xml"),"").expect("inline function creation");
 static MEMBER_FUNCTION:ParsedTemplate=ParsedTemplate::parse("blueprint","member-function",2,include_str!("../ui/member-function.eui.xml"),"").expect("member function form");
 static ROW:ParsedTemplate=ParsedTemplate::parse("blueprint","author-member-row",1,include_str!("../ui/author-member-row.eui.xml"),"#row-type { width: 80; }").expect("members row");
 static MEMBER_FUNCTION_ROW: ParsedTemplate = ParsedTemplate::parse(
     "blueprint", "member-function-row", 1, include_str!("../ui/member-function-row.eui.xml"),
     "",
 ).expect("member function row");
}
/// 编辑 Definition 声明不需要虚构画布图。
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
/// 声明输入、输出或字段的一行本地候选，保留名称、类型及原语义引用。
#[derive(Clone, PartialEq)]
struct RowDraft {
    name: String,
    ty: PinType,
    reference: Option<SemanticRef>,
}
/// 尚未确认的声明候选，保存接口、默认值和成员行，不直接修改作者定义。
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
/// 声明确认后交给 Host 的类型化领域请求，包含目标、操作和参数。
#[derive(Clone, PartialEq)]
pub struct AuthorMemberRequest {
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
}

/// 声明树选择携带精确作者租约与已有身份。
#[derive(Clone)]
pub struct AuthorMemberSelection {
    pub context: DeclarationContext,
    pub category: MemberCategory,
    pub target: Option<SemanticRef>,
    /// Host 导航可以打开函数或任务正文；仅查看属性不触发导航。
    pub graph: Option<GraphTarget>,
}
pub enum MemberFormEvent {
    OpenGraph(GraphTarget),
    Changed,
    Rebuild,
    Submit(AuthorMemberRequest),
}

pub(crate) const LOCAL_CREATE: &str = "behavior.local_create";
pub(crate) const LOCAL_SET: &str = "behavior.local_set";
pub(crate) const LOCAL_DELETE: &str = "behavior.local_delete";
pub(crate) const VARIABLE_CREATE: &str = "behavior.variable_create";
pub(crate) const VARIABLE_SET: &str = "behavior.variable_set";
pub(crate) const VARIABLE_DELETE: &str = "behavior.variable_delete";
pub(crate) const FUNCTION_CREATE: &str = "behavior.function_create";
pub(crate) const TASK_CREATE: &str = "behavior.task_create";
pub(crate) const INTERFACE_DELETE: &str = "behavior.interface_delete";

/// The two member panels use the same display names and author types.
pub const PANEL_TYPES: &[(&str, PinType)] = &[
    ("Bool", PinType::Boolean),
    ("Int", PinType::Integer),
    ("Float", PinType::Number),
    ("String", PinType::String),
    ("Text", PinType::Text),
    ("Name", PinType::Name),
    ("Color", PinType::Color),
    ("Vector3", PinType::Vector),
    ("Object", PinType::Object),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormLayout {
    Declaration,
    Variables,
    Functions,
    MemberVariable,
    MemberDefault,
    MemberFunction { inline: bool },
}
impl FormLayout {
    fn template(self) -> &'static std::thread::LocalKey<ParsedTemplate> {
        match self {
            Self::Declaration => &FORM,
            Self::Variables => &VARIABLES,
            Self::Functions => &FUNCTIONS,
            Self::MemberVariable => &MEMBER_VARIABLE,
            Self::MemberDefault => &MEMBER_DEFAULT,
            Self::MemberFunction { inline: true } => &MEMBER_FUNCTION_INLINE,
            Self::MemberFunction { inline: false } => &MEMBER_FUNCTION,
        }
    }
    fn categories(self) -> &'static [MemberCategory] {
        match self {
            Self::Declaration => &MemberCategory::ALL,
            Self::Variables => &[
                MemberCategory::Variable,
                MemberCategory::Local,
                MemberCategory::Function,
            ],
            Self::Functions | Self::MemberFunction { .. } => {
                &[MemberCategory::Function, MemberCategory::Task]
            }
            Self::MemberVariable | Self::MemberDefault => {
                &[MemberCategory::Variable, MemberCategory::Local]
            }
        }
    }
}
/// 持有共享声明投影、控件和本地草稿的声明编辑器；确认产生请求，正式执行归 Host。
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
    layout: FormLayout,
    member_tree: Vec<TreeNode>,
    complex: Option<crate::slot_inspector::SlotInspector>,
    complex_error: Option<String>,
}
/// 冻结已发送声明请求及其原定义和候选，等待匹配的接受结果，不把分派当成功。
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
pub(crate) fn scalar_text(value: &AuthorValue) -> Option<String> {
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

mod default_value;
mod form_lifecycle;
mod form_sync_and_actions;
mod function_tree;
mod library_source;

pub use library_source::{LibraryFormIntent, LibraryFormState, LibrarySourceView};

#[cfg(test)]
#[path = "author_function_layout_tests.rs"]
mod function_layout_tests;

#[cfg(test)]
#[path = "author_library_type_tests.rs"]
mod library_type_tests;

#[cfg(test)]
mod tests;
