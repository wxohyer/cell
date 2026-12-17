//! Host 投影的操作能力；它不是新的授权源，最终校验仍归 ProjectSession。
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::{KEY_EVENT_SET_MODIFIERS_ACTION, inspector_schema::Field};
use std::collections::BTreeMap;

const NODES_MOVE: &str = "blueprint.nodes_move";
pub(crate) const PROPERTY_SET: &str = "blueprint.property_set";
pub(crate) const NODE_CREATE: &str = "blueprint.node_create";
pub(crate) const INPUT_EVENT_CREATE: &str = "blueprint.input_event_create";
const KEY_EVENT_REBIND: &str = "blueprint.key_event_set_input";

pub(crate) fn operation_for_inspector_field(field: Field) -> &'static str {
    match field {
        Field::X | Field::Y => NODES_MOVE,
        Field::InputKey => KEY_EVENT_REBIND,
        Field::InputModifier(_) => KEY_EVENT_SET_MODIFIERS_ACTION,
        _ => PROPERTY_SET,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InspectorEditability {
    pub(crate) position: bool,
    pub(crate) property: bool,
    input_key: bool,
    input_modifiers: bool,
}

impl InspectorEditability {
    pub(crate) fn for_operations(allowed: impl Fn(&str) -> bool) -> Self {
        Self {
            position: allowed(NODES_MOVE),
            property: allowed(PROPERTY_SET),
            input_key: allowed(KEY_EVENT_REBIND),
            input_modifiers: allowed(KEY_EVENT_SET_MODIFIERS_ACTION),
        }
    }

    pub(crate) fn allows(self, field: Field) -> bool {
        match field {
            Field::X | Field::Y => self.position,
            Field::InputKey => self.input_key,
            Field::InputModifier(_) => self.input_modifiers,
            _ => self.property,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlueprintOperationState {
    pub enabled: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlueprintAvailability {
    pub context: Option<BlueprintEditContext>,
    /// 正在处理或核对来源；调用者仍须拒绝操作，静态目录可保留上次稳定外观。
    pub pending: bool,
    pub blocked_reason: Option<String>,
    /// 文档宿主仅支持无折叠组图上的布局操作。其余宿主保留完整组织能力。
    pub layout_only_organization: bool,
    /// 宿主支持在单次 node_create 中绑定原引脚。
    pub connected_create: bool,
    pub operations: BTreeMap<String, BlueprintOperationState>,
}
impl BlueprintAvailability {
    pub fn reason(&self, context: Option<BlueprintEditContext>, operation: &str) -> Option<String> {
        if let Some(reason) = &self.blocked_reason {
            return Some(reason.clone());
        }
        if self.pending {
            return Some("正在核对可用操作，请稍候".into());
        }
        if context.is_none() || self.context != context {
            return Some("操作状态正在刷新，请稍候".into());
        }
        match self.operations.get(operation) {
            Some(state) if state.enabled => None,
            Some(state) => Some(
                state
                    .reason
                    .clone()
                    .unwrap_or_else(|| "当前项目暂不支持此操作".into()),
            ),
            None => Some("当前项目暂不支持此操作".into()),
        }
    }
}

pub(crate) fn operation_for_edit(
    kind: &crate::blueprint_actions::BlueprintEditKind,
) -> &'static str {
    use crate::blueprint_actions::BlueprintEditKind::*;
    match kind {
        CreateConnected {
            binding: blueprint_editor::author_commands::ConnectedBinding::HostTarget(_),
            ..
        } => blueprint_editor::behavior::graph_actions::OPERATION,
        CreateHostCall { .. } => "behavior.host_node_create",
        Create { .. }
        | CreateConnected { .. }
        | CreateVariableAccess { .. }
        | CreateInterfaceCall { .. } => NODE_CREATE,
        CreateKeyEvent { .. } => "blueprint.key_event_create",
        CreateInputEvent { .. } => INPUT_EVENT_CREATE,
        SetKeyEventInput { .. } => KEY_EVENT_REBIND,
        SetKeyEventModifiers { .. } => KEY_EVENT_SET_MODIFIERS_ACTION,
        CreateLibraryCall { .. } => "blueprint.library_call_create",
        RebindLibraryCall { .. } => "blueprint.library_call_rebind",
        SetLibraryErrorMode { .. } => "blueprint.library_error_mode",
        Move { .. } | MoveMany { .. } => NODES_MOVE,
        Clone { .. } => "blueprint.node_clone",
        DuplicateMany { .. } => "blueprint.nodes_duplicate",
        Delete { .. } => "blueprint.node_delete",
        DeleteMany { .. } => "blueprint.nodes_delete",
        Paste { .. } => "blueprint.fragment_paste",
        Rewire { .. } => blueprint_editor::behavior::graph_actions::OPERATION,
        Connect { .. } => "blueprint.pin_connect",
        Disconnect { .. } => "blueprint.pin_disconnect",
        SetProperty { .. } => PROPERTY_SET,
        Organize { .. } => "blueprint.organize",
        ExtractFunction { .. } => "behavior.function_extract",
        Save => "project.save",
    }
}
