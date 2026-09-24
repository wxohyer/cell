//! Accepted UI font edit receipt consumed by the retained author view.
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};

#[derive(Clone, Debug)]
pub struct UiFontReceipt {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub before_revision: u64,
    pub after_revision: u64,
    pub patch: ui_editor::LabelFontPatch,
}
