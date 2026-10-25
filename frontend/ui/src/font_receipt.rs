//! 保留式作者视图消费的 UI 字体修改接受回执。
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

#[derive(Clone, Debug)]
/// 携带精确项目、资产和前后作者修订号的字体补丁，仅用于同步展示。
pub struct UiFontReceipt {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub before_revision: u64,
    pub after_revision: u64,
    pub patch: ui_editor::LabelFontPatch,
}
