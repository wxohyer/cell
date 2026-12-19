//! UI 编辑控制器入口模块：控制器仅持有瞬时选择与展示投影，所有文档变更通过 ProjectSession 事务执行。
//!
//! 子模块职责划分：
//! - `state`：控制器状态、快照结构、任务事件、资源提交源与通用解码辅助；
//! - `session_projection`：会话投影、游标推进、嵌套内容/属性/字体回执与快照查询；
//! - `editing`：节点选择、控件增删改、剪贴板操作、事件处理器绑定与资源作者请求；
//! - `session_execution`：会话命令执行、接收字段增量投影、几何重绑与保存；
//! - `refresh_and_events`：快照刷新调度、资格轮询、异步事件回填与文档结果应用。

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

mod editing;
mod refresh_and_events;
mod session_execution;
mod session_projection;
mod state;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui_clipboard_tests.rs"]
mod clipboard_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui_publication_handoff_tests.rs"]
mod publication_handoff_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "ui_snapshot_qualification_tests.rs"]
mod snapshot_qualification_tests;
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "ui_accepted_readwork_tests.rs"]
mod accepted_readwork_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod deferred_delivery_tests;

pub use state::UiAuthorSnapshot;
pub(crate) use state::UiResourceAuthorContext;
pub(super) use state::{
    UiControllerState, UiRequestKey, UiResourceSubmitResult, UiResourceSubmitSource, UiTaskEvent,
};
#[cfg(feature = "memory-authoring-test")]
pub(super) use state::{ordinary_ui_node_update, ordinary_ui_target};

// 子模块内部共享状态与辅助函数，仅对 `ui_author::*` 可见。
use state::*;
