//! HDR 贴图导入门面：定义导入请求、保留状态与任务回执类型，并拆分控制器方法、异步任务与测试子模块。

//! Device-independent HDR Texture import orchestration. GUI and headless callers use this path.
use super::*;
use cell_3d::provenance::{SourceIdentity, SourceObjectIdentity};
use cell_3d_tools::HdrTextureOptions;
use cell_id::IdGeneratorExt;
use scene_editor::{HdrImportError, HdrImportTarget, ProjectHdrTextureImport};
#[path = "hdr_recovery.rs"]
pub(super) mod recovery;
pub(super) use recovery::HdrVerificationReply;
use recovery::{HdrVerified, HdrWitness};

#[derive(Debug)]
pub struct HdrTextureImportRequest {
    pub project: ProjectId,
    pub revision: cell_project::ProjectRevision,
    pub author_cursor: Option<cell_project::ProjectEditCursor>,
    pub options: HdrTextureOptions,
    pub target: HdrImportTarget,
    pub bytes: Vec<u8>,
}
#[derive(Default)]
pub(super) struct HdrImportState {
    retained: Option<Arc<RetainedHdrImport>>,
    active_cancel: Option<cell_storage::CancellationToken>,
}
pub(super) struct RetainedHdrImport {
    project: ProjectId,
    session: ProjectSessionHandle,
    generation: u64,
    job: ProjectHdrTextureImport,
    command: Option<cell_project::ProjectCommandId>,
    message: String,
    unknown_write: bool,
    witness: Option<HdrWitness>,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    author_query: Option<cell_project::ProjectCommandResultQuery>,
}
pub(super) enum HdrReply {
    #[cfg(feature = "memory-authoring-test")]
    SessionCompleted(cell_project::ProjectSessionEditResult),
    Completed(cell_project::ProjectCommandResult),
    NotApplied(cell_project::ProjectCommandResult),
    Failed(HdrImportError),
    Retained {
        job: Box<ProjectHdrTextureImport>,
        command: Option<cell_project::ProjectCommandId>,
        message: String,
        unknown_write: bool,
        witness: Option<HdrWitness>,
        author_cursor: Option<cell_project::ProjectEditCursor>,
        #[cfg(feature = "memory-authoring-test")]
        author_query: Option<cell_project::ProjectCommandResultQuery>,
    },
}
pub(super) struct HdrTaskReply {
    project: ProjectId,
    session: ProjectSessionHandle,
    generation: u64,
    reply: HdrReply,
}

mod async_tasks;
mod controller_methods;

use async_tasks::run_hdr_import;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod reference_receipt_fixture;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod recovery_tests;
