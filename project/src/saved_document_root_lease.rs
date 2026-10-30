//! 原 Session 签发的 exact Saved 观察凭证。正文不在凭证里，不提供磁盘 pin。
use super::*;
use crate::document_read_meter::{budget_error, buffer_bound};
use crate::saved_document_root_reader::error;
use crate::{
    ProjectExactSavedSource, ProjectFullSavedReadRequest, ProjectResourceBlob,
    ProjectSavedDocumentReadMeter, ProjectSessionErrorCode, ProjectSessionPortError,
};
use cell_storage::OperationContext;

/// 凭证不能由调用方构造、Clone、序列化或转移到其它 Session。
#[derive(Debug)]
pub struct ProjectSavedRootLease {
    request: ProjectFullSavedReadRequest,
    record: db::AssetRevision,
    kind: db::AssetKind,
    domain: String,
    profile: crate::ProjectDomainPersistenceDescriptor,
    principal: PrincipalContext,
    lifecycle: std::sync::Weak<()>,
}
impl ProjectSavedRootLease {
    pub fn source(&self) -> ProjectExactSavedSource<'_> {
        let content = &self.record.blobs[0];
        ProjectExactSavedSource {
            project: self.request.project,
            asset: self.request.asset,
            revision: self.request.revision,
            observed_published_revision: self.request.expected_published,
            kind: &self.kind,
            domain: &self.domain,
            canonical_codec: self.profile.canonical_codec,
            canonical_version: self.profile.canonical_version,
            working_schema: self.profile.working_schema,
            content_hash: content.blob,
            content_length: content.len,
        }
    }
    /// 受控 Core fixture；生产仍只能从已授权的原 Session 签发。
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn for_test(
        request: ProjectFullSavedReadRequest,
        record: db::AssetRevision,
        kind: db::AssetKind,
        domain: String,
        profile: crate::ProjectDomainPersistenceDescriptor,
        principal: PrincipalContext,
        lifecycle: std::sync::Weak<()>,
    ) -> Self {
        Self {
            request,
            record,
            kind,
            domain,
            profile,
            principal,
            lifecycle,
        }
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub fn session_saved_root_lease(
        &self,
        principal: &PrincipalContext,
        request: ProjectFullSavedReadRequest,
        max_retained_bytes: u64,
    ) -> Result<ProjectSavedRootLease, ProjectSessionPortError> {
        let (record, kind, domain, profile) = self.saved_reader_metadata(principal, &request)?;
        if buffer_bound(record.blobs[0].len)? > max_retained_bytes {
            return Err(budget_error(
                "saved retained buffer projection exceeds budget",
            ));
        }
        Ok(ProjectSavedRootLease {
            request,
            record: record.clone(),
            kind: kind.clone(),
            domain,
            profile,
            principal: principal.clone(),
            lifecycle: Arc::downgrade(&self.author_lease_lifecycle),
        })
    }
    fn saved_reader_metadata<'a>(
        &'a self,
        principal: &PrincipalContext,
        request: &ProjectFullSavedReadRequest,
    ) -> Result<
        (
            &'a db::AssetRevision,
            &'a db::AssetKind,
            String,
            crate::ProjectDomainPersistenceDescriptor,
        ),
        ProjectSessionPortError,
    > {
        if self.recovery_required() {
            return Err(error(
                ProjectSessionErrorCode::RecoveryRequired,
                "recover before exact Saved read",
            ));
        }
        crate::external_plan::authorize(self.state(), principal, "project.view", None)
            .map_err(port_error)?;
        crate::external_plan::authorize(self.state(), principal, "asset.view", Some(request.asset))
            .map_err(port_error)?;
        if request.project != self.state.catalog.project_id {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "saved reader belongs to another project",
            ));
        }
        if request.expected_published != self.revision {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "saved reader publication baseline changed",
            ));
        }
        self.saved_reader_idle()?;
        let asset = self
            .state
            .catalog
            .assets
            .get(&request.asset)
            .or_else(|| self.state.catalog.retired_assets.get(&request.asset))
            .ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::NotFound,
                    "saved reader owner is no longer known",
                )
            })?;
        if asset.kind != db::AssetKind::Blueprint {
            return Err(error(
                ProjectSessionErrorCode::Unsupported,
                "exact Saved reader currently supports Blueprint Full profile",
            ));
        }
        let record = self
            .state
            .catalog
            .revisions
            .get(&request.revision)
            .ok_or_else(|| {
                error(
                    ProjectSessionErrorCode::NotFound,
                    "saved exact revision does not exist",
                )
            })?;
        if record.id != request.revision || record.asset_id != request.asset {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "saved exact revision belongs to another owner",
            ));
        }
        let [content] = record.blobs.as_slice() else {
            return Err(error(
                ProjectSessionErrorCode::InvalidRequest,
                "saved exact revision requires unique content",
            ));
        };
        if content.role != "content" || content.len == 0 {
            return Err(error(
                ProjectSessionErrorCode::InvalidRequest,
                "saved exact revision has invalid content anchor",
            ));
        }
        let adapter = self.known_adapter_for(request.asset).map_err(port_error)?;
        let profile = adapter.persistence_descriptor().ok_or_else(|| {
            error(
                ProjectSessionErrorCode::Unsupported,
                "saved reader has no trusted canonical Full profile",
            )
        })?;
        // descriptor 校验复用原注册规则；不硬编码 editor codec/schema 字面。
        crate::reference_format::descriptor(adapter.as_ref()).map_err(port_error)?;
        if content.len > profile.max_body_bytes {
            return Err(budget_error(
                "saved exact content exceeds registered domain bound",
            ));
        }
        buffer_bound(content.len)?;
        Ok((
            record,
            &asset.kind,
            adapter.domain().as_str().to_owned(),
            profile,
        ))
    }
    /// 只读观察原 lane，不取得 writer、完成回执或推进 publication。
    fn saved_reader_idle(&self) -> Result<(), ProjectSessionPortError> {
        let reference = self.reference.as_ref().ok_or_else(|| {
            error(
                ProjectSessionErrorCode::Unsupported,
                "exact Saved reader requires reference-format Session",
            )
        })?;
        let lane = reference
            .lane
            .try_lock()
            .map_err(|_| error(ProjectSessionErrorCode::Busy, "publication lane is busy"))?;
        if lane.occupied() || lane.uncertain() || lane.sealed() || reference.unknown.is_some() {
            return Err(error(
                ProjectSessionErrorCode::Busy,
                "publication lane is occupied or uncertain",
            ));
        }
        Ok(())
    }
    fn saved_reader_credential(
        &self,
        principal: &PrincipalContext,
        lease: &ProjectSavedRootLease,
    ) -> Result<(), ProjectSessionPortError> {
        if self.recovery_required() {
            return Err(error(
                ProjectSessionErrorCode::RecoveryRequired,
                "recover before exact Saved read",
            ));
        }
        if lease.principal != *principal
            || lease.lifecycle.upgrade().is_none()
            || !std::sync::Weak::ptr_eq(
                &lease.lifecycle,
                &Arc::downgrade(&self.author_lease_lifecycle),
            )
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "saved credential has another Principal or Session lifecycle",
            ));
        }
        let (record, kind, domain, profile) =
            self.saved_reader_metadata(principal, &lease.request)?;
        if record != &lease.record
            || kind != &lease.kind
            || domain != lease.domain
            || profile != lease.profile
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "saved immutable record or registered profile changed",
            ));
        }
        Ok(())
    }
    pub async fn validate_saved_root_lease(
        &self,
        principal: &PrincipalContext,
        lease: &ProjectSavedRootLease,
        context: &OperationContext,
        meter: &mut ProjectSavedDocumentReadMeter,
    ) -> Result<(), ProjectSessionPortError> {
        context.check(0).map_err(storage_error)?;
        self.saved_reader_credential(principal, lease)?;
        let storage = meter.storage(self.storage(), context);
        meter.source_phase()?;
        self.verify_read_authority_with_storage(&storage, context, Some(&mut meter.budget))
            .await?;
        context.check(0).map_err(storage_error)?;
        self.saved_reader_credential(principal, lease)
    }
    pub async fn read_saved_root_full(
        &self,
        principal: &PrincipalContext,
        lease: &ProjectSavedRootLease,
        context: &OperationContext,
        meter: &mut ProjectSavedDocumentReadMeter,
    ) -> Result<ProjectResourceBlob, ProjectSessionPortError> {
        context.check(0).map_err(storage_error)?;
        self.saved_reader_credential(principal, lease)?;
        let storage = meter.storage(self.storage(), context);
        let source = lease.source();
        let read = self
            .read_resource_blob_with_storage(
                principal,
                &crate::ProjectResourceBlobRequest {
                    project: source.project,
                    asset: source.asset,
                    revision: source.revision,
                    role: "content".to_owned(),
                    max_bytes: source.content_length,
                    expected_project_revision: Some(source.observed_published_revision),
                },
                context,
                false,
                &storage,
                Some(&mut meter.budget),
                Some(&mut meter.usage.source_check_attempts),
            )
            .await?;
        context.check(0).map_err(storage_error)?;
        self.saved_reader_credential(principal, lease)?;
        Ok(read)
    }
}
fn port_error(cause: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("read full exact saved root", cause.code, cause.message)
}
fn storage_error(cause: cell_storage::StorageError) -> ProjectSessionPortError {
    crate::session_port::storage_port_error("read full exact saved root", &cause)
}
