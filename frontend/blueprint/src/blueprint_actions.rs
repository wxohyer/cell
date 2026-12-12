//! 节点库、画布与项目控制器共用的身份绑定作者意图。
use crate::blueprint_surface::CanvasGeometry;
pub use blueprint_editor::organization::{Alignment, OrganizationAxis, OrganizationOperation};
pub use blueprint_editor::{BlueprintEditKind, GraphTarget};
use cell_project::ProjectRevision;
use cell_semantics::SemanticRef;
use db::{AssetId, ProjectId};
use math::Vec2;

/// 作者编辑的完整项目、资产、目标图与项目/文档修订基线。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintEditContext {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: GraphTarget,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
}

/// Display qualification only. A suspended view receives no author baseline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlueprintPresentationState {
    Qualified(BlueprintEditContext),
    BusySuspended,
    #[default]
    Invalid,
}
impl BlueprintPresentationState {
    pub fn context(self) -> Option<BlueprintEditContext> {
        match self {
            Self::Qualified(context) => Some(context),
            Self::BusySuspended | Self::Invalid => None,
        }
    }
    pub fn is_suspended(self) -> bool {
        self == Self::BusySuspended
    }
}

/// 仅在 Applied 写入完成且局部投影或完整作者交付核验后签发的精确前驱回执。
/// 排队的指针意图可据此建立重新校验的草稿；不能用它替换已构造 Command 的修订基线。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintAppliedReceipt {
    pub before: BlueprintEditContext,
    pub after: BlueprintEditContext,
}

/// 携带冻结上下文的单个核心编辑意图，供 Host 排入正式命令路径。
#[derive(Clone, Debug)]
pub struct BlueprintEditAction {
    pub context: BlueprintEditContext,
    pub kind: BlueprintEditKind,
}

/// The choice already interpreted by the input adapter when the drag ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlueprintVariableDropMode {
    Choose,
    Get,
    Set,
}

/// A member variable dropped at a logical screen point under the original canvas lease.
#[derive(Clone, Debug, PartialEq)]
pub struct BlueprintVariableDrop {
    pub context: BlueprintEditContext,
    pub geometry: CanvasGeometry,
    pub variable: SemanticRef,
    pub label: String,
    pub point: Vec2,
    pub mode: BlueprintVariableDropMode,
}

/// 每个图的导航键；修订变化不创建新的视图偏好。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlueprintGraphViewKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: GraphTarget,
}
impl BlueprintEditContext {
    pub fn view_key(self) -> BlueprintGraphViewKey {
        BlueprintGraphViewKey {
            project: self.project,
            asset: self.asset,
            graph: self.graph,
        }
    }
    pub fn same_graph(self, other: Self) -> bool {
        self.view_key() == other.view_key()
    }
}
