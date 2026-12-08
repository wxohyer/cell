//! 蓝图编辑控制器入口模块：通过 ProjectSession 事务维护作者态，控制器仅持有瞬时选择与展示投影。
//!
//! 子模块职责划分：
//! - `state`：控制器状态、快照结构、回执记录与任务事件定义；
//! - `session_projection`：会话投影、游标推进、内容/几何回执与失效回收；
//! - `spatial_ready`：空间就绪事件处理器与局部目标引用创建；
//! - `selection_and_retain`：目标图切换、节点选择、复制、快照保留与文档结果应用；
//! - `refresh`：快照刷新调度、资格轮询与本地投影延迟队列；
//! - `event_apply`：异步任务事件回填与状态机收敛；
//! - `patch_projection`：图切片读取与几何/内容差异补丁校验；
//! - `scalar_delivery`：标量字段交付、别名证明与属性/元数据投影；
//! - `editing`：展示态分类、行为编辑/提取与蓝图命令执行保存。

use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditContext, BlueprintEditKind};
use blueprint_editor::author_commands::blueprint_ref;
use blueprint_editor::{BlueprintEditor, BlueprintProjectAdapter, GraphTarget, NodeId};
use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocumentRequest, ProjectRevision};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticName, SemanticValue};
use std::collections::{BTreeMap, BTreeSet};

mod editing;
mod event_apply;
mod patch_projection;
mod refresh;
mod scalar_delivery;
mod selection_and_retain;
mod session_projection;
mod spatial_ready;
mod state;

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "p1_busy_projection_qa_tests.rs"]
mod p1_busy_projection_independent_qa;
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "p1_delivery_qa_tests.rs"]
mod p1_independent_qa;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "blueprint_read_lease_tests.rs"]
mod read_lease_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_edit_tests.rs"]
mod edit_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "spatial_session_scope_tests.rs"]
mod spatial_session_scope_tests;

pub use state::BlueprintAuthorSnapshot;
pub(crate) use state::{BehaviorSourceContext, behavior_source_edit_cursor};
pub(super) use patch_projection::BlueprintEditDelivery;
#[cfg(feature = "memory-authoring-test")]
pub(super) use scalar_delivery::{SessionBlueprintDelivery, session_blueprint_field_delivery};
#[cfg(feature = "memory-authoring-test")]
pub(super) use state::{
    SpatialReadyCompletion, SpatialReadySource, read_accepted_result_page,
};
pub(super) use state::{BlueprintControllerState, BlueprintTaskEvent};

// 子模块内部共享辅助与状态类型，仅对 `blueprint_author::*` 可见。
use patch_projection::*;
use scalar_delivery::*;
use state::*;
