//! Host 投影的操作能力；它不是新的授权源，最终校验仍归 ProjectSession。
use crate::blueprint_actions::BlueprintEditContext;
use std::collections::BTreeMap;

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
        Create { .. } => "blueprint.node_create",
        CreateLibraryCall { .. } => "blueprint.library_call_create",
        RebindLibraryCall { .. } => "blueprint.library_call_rebind",
        SetLibraryErrorMode { .. } => "blueprint.library_error_mode",
        Move { .. } => "blueprint.nodes_move",
        MoveMany { .. } => "blueprint.nodes_move",
        Clone { .. } => "blueprint.node_clone",
        DuplicateMany { .. } => "blueprint.nodes_duplicate",
        Delete { .. } => "blueprint.node_delete",
        DeleteMany { .. } => "blueprint.nodes_delete",
        Paste { .. } => "blueprint.fragment_paste",
        Connect { .. } => "blueprint.pin_connect",
        Disconnect { .. } => "blueprint.pin_disconnect",
        SetProperty { .. } => "blueprint.property_set",
        Organize { .. } => "blueprint.organize",
        ExtractFunction { .. } => "behavior.function_extract",
        Save => "project.save",
    }
}
