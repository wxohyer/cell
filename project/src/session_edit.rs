//! Session-local author edits. These receipts do not claim a durable Head publication.
use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    ProjectChange, ProjectCommandId, ProjectCommandRequest, ProjectDiagnostic, ProjectHistoryState,
    ProjectRevision, ProjectWorkingCopy,
};

/// Complete import Diff plus bounded surrounding receipt fits the existing wire budget.


cell_id::define_id!(pub struct ProjectEditSessionId("projectedit"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectEditCursor {
    pub session: ProjectEditSessionId,
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditRequest {
    pub command: ProjectCommandRequest,
    pub expected: ProjectEditCursor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectSessionEditStatus {
    /// Original accepted fact survives, but the complete changes retired.
    ResultDetailsExpired,
    AcceptedInSession,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionEditResult {
    pub command_id: ProjectCommandId,
    pub status: ProjectSessionEditStatus,
    pub published_revision: ProjectRevision,
    pub from: ProjectEditCursor,
    pub to: ProjectEditCursor,
    pub changes: Vec<ProjectChange>,
    pub history: ProjectHistoryState,
    pub diagnostics: Vec<ProjectDiagnostic>,
}

/// A bounded, read-only projection input from the accepted session working set.
/// It is never evidence of a published or externally verified Head.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSessionAuthorImage {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub published_revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub document: ProjectWorkingCopy,
}

/// An opaque read credential created by the owning Session. Its body keeps the
/// exact old root alive, while the weak lifecycle cannot keep a closed Session alive.
#[derive(Clone, Debug)]
pub struct ProjectAuthorRootLease {
    image: ProjectSessionAuthorImage,
    principal: cell_permission::PrincipalContext,
    lifecycle: std::sync::Weak<()>,
}
impl ProjectAuthorRootLease {
    /// 仅供 crate 内测试构造受控根；生产凭证仍只能由原 Session 签发。
    #[cfg(test)]
    pub(crate) fn for_test(
        image: ProjectSessionAuthorImage,
        principal: cell_permission::PrincipalContext,
        lifecycle: std::sync::Weak<()>,
    ) -> Self {
        Self {
            image,
            principal,
            lifecycle,
        }
    }

    pub fn project(&self) -> db::ProjectId {
        self.image.project
    }
    pub fn asset(&self) -> db::AssetId {
        self.image.asset
    }
    pub fn published_revision(&self) -> ProjectRevision {
        self.image.published_revision
    }
    pub fn cursor(&self) -> ProjectEditCursor {
        self.image.cursor
    }
    pub fn author_revision(&self) -> u64 {
        self.image.document.revision
    }
    pub fn dirty(&self) -> bool {
        self.image.document.dirty
    }
    pub fn domain(&self) -> &str {
        &self.image.document.domain
    }
    pub fn working_schema(&self) -> Option<&str> {
        self.image
            .document
            .bytes
            .working_state()
            .map(|body| body.schema())
    }
    pub fn root_identity(&self) -> crate::ProjectDocumentRootId {
        self.image.document.bytes.root_identity()
    }
    /// 原正文的保守编码上界；不是完整 typed 根的驻留内存计量。
    pub fn encoded_size_upper_bound(&self) -> usize {
        self.image.document.bytes.size_upper_bound()
    }
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub fn edit_cursor(&self) -> ProjectEditCursor {
        ProjectEditCursor {
            session: self.edit_session,
            seq: self.edit_seq,
        }
    }

    pub(crate) fn has_dirty_author_copies(&self) -> bool {
        if self.reference.is_some() {
            // Archive保留删除时的dirty事实；当前作者正文只属于活动working copy。
            // 墓碑本身未选择或未发布，由资源/Archive根比较继续判定。
            self.state.working_copies.values().any(|copy| copy.dirty)
        } else {
            self.state.has_dirty_author_copies()
        }
    }

    /// 原作者Settings相对logical Saved选择的dirty；不把物理发布回滚成作者。
    pub fn has_unpublished_settings(&self) -> bool {
        self.reference
            .as_ref()
            .is_some_and(|reference| reference.settings != reference.selected_settings)
    }

    pub fn has_unpublished_folders(&self) -> bool {
        self.reference
            .as_ref()
            .is_some_and(|runtime| runtime.folders_ref != runtime.selected_folders_ref)
    }

    pub fn has_unpublished_edits(&self) -> bool {
        if let Some(reference) = &self.reference {
            let logical = !super::reference_resources::same_resource_metadata(
                &self.state.catalog,
                reference.selected_resource_catalog_value.as_ref(),
            ) || reference.folders_ref != reference.selected_folders_ref
                || reference.archive != reference.selected_archive
                || reference.settings != reference.selected_settings
                || !reference.owners.keys().eq(reference.selections.keys())
                || reference.owners.iter().any(|(id, owner)| {
                    reference.selections.get(id).is_none_or(|saved| {
                        saved.image != owner.image || saved.author_revision != owner.revision
                    })
                });
            let physical = self.published_state.as_ref().is_none_or(|published| {
                !super::reference_resources::same_resource_metadata(
                    &self.state.catalog,
                    &published.catalog,
                )
            }) || reference.folders_ref != reference.physical_folders
                || reference.archive != reference.physical_archive
                || reference.settings != reference.physical_settings
                || !reference
                    .owners
                    .keys()
                    .eq(reference.physical_selections.keys())
                || reference.owners.iter().any(|(id, owner)| {
                    reference
                        .physical_selections
                        .get(id)
                        .is_none_or(|physical| {
                            physical.image != owner.image
                                || physical.author_revision != owner.revision
                                || reference.selections.get(id).is_some_and(|logical| {
                                    logical.image == owner.image
                                        && logical.author_revision == owner.revision
                                        && logical.revision != physical.revision
                                })
                        })
                });
            return logical || physical;
        }
        self.published_state.is_some()
    }

    pub fn saved_through_seq(&self) -> u64 {
        self.saved_through_seq
    }
}
