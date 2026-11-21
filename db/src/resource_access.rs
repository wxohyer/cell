use cell_id::IdGenerator;
use cell_permission::{
    AuthorizationAuditEvent, AuthorizationRequest, CapabilityId, Decision, PermissionError,
    PolicySet, PrincipalContext, ScopePath,
};
use cell_storage::{AsyncStorage, OperationContext};

use crate::{
    AssetId, AssetImport, AssetKind, AssetPath, AssetRevisionId, ProjectCheckpointId,
    ResourceCatalog, ResourceError, ResourceRepository,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceCapability {
    ViewProject,
    ViewAsset,
    CreateAsset,
    ModifyContent,
    RollbackAsset,
    ImportProject,
    CreateCheckpoint,
    ManagePermissions,
}

impl ResourceCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ViewProject => "project.view",
            Self::ViewAsset => "asset.view",
            Self::CreateAsset => "asset.create",
            Self::ModifyContent => "asset.modify_content",
            Self::RollbackAsset => "asset.rollback",
            Self::ImportProject => "project.import",
            Self::CreateCheckpoint => "project.checkpoint",
            Self::ManagePermissions => "permission.manage",
        }
    }

    fn id(self) -> CapabilityId {
        self.as_str()
            .parse()
            .expect("built-in resource capabilities are valid")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ResourceAccessError {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error(transparent)]
    Permission(#[from] PermissionError),
    #[error("permission denied for {capability} on {scope}: {decision:?}")]
    PermissionDenied {
        capability: CapabilityId,
        scope: ScopePath,
        decision: Decision,
    },
}

/// Permission-enforcing facade for user- or remote-originated resource requests.
///
/// `ResourceRepository` remains the trusted persistence primitive used by importers and host
/// composition code. Requests from an untrusted principal should use this facade.
pub struct AuthorizedResourceRepository<S, G> {
    repository: ResourceRepository<S, G>,
    principal: PrincipalContext,
    audit: Vec<AuthorizationAuditEvent>,
}

impl<S, G> AuthorizedResourceRepository<S, G>
where
    S: AsyncStorage,
    G: IdGenerator,
{
    pub fn new(repository: ResourceRepository<S, G>, principal: PrincipalContext) -> Self {
        Self {
            repository,
            principal,
            audit: Vec::new(),
        }
    }

    pub fn principal(&self) -> &PrincipalContext {
        &self.principal
    }

    pub fn audit_events(&self) -> &[AuthorizationAuditEvent] {
        &self.audit
    }

    pub fn into_inner(self) -> ResourceRepository<S, G> {
        self.repository
    }

    pub fn catalog(&mut self) -> Result<&ResourceCatalog, ResourceAccessError> {
        let scope = project_scope(self.repository.catalog())?;
        self.authorize(ResourceCapability::ViewProject, scope)?;
        Ok(self.repository.catalog())
    }

    pub async fn create_asset(
        &mut self,
        kind: AssetKind,
        path: AssetPath,
        display_name: impl Into<String>,
    ) -> Result<AssetId, ResourceAccessError> {
        let scope = project_scope(self.repository.catalog())?;
        self.authorize(ResourceCapability::CreateAsset, scope)?;
        Ok(self
            .repository
            .create_asset(kind, path, display_name)
            .await?)
    }

    pub async fn commit_revision(
        &mut self,
        asset: AssetId,
        bytes: &[u8],
        message: impl Into<String>,
        context: &OperationContext,
    ) -> Result<AssetRevisionId, ResourceAccessError> {
        let scope = asset_scope(self.repository.catalog(), asset)?;
        self.authorize(ResourceCapability::ModifyContent, scope)?;
        Ok(self
            .repository
            .commit_revision(asset, bytes, self.principal.principal(), message, context)
            .await?)
    }

    pub async fn load_current(
        &mut self,
        asset: AssetId,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceAccessError> {
        let scope = asset_scope(self.repository.catalog(), asset)?;
        self.authorize(ResourceCapability::ViewAsset, scope)?;
        Ok(self.repository.load_current(asset, context).await?)
    }

    pub async fn load_revision(
        &mut self,
        asset: AssetId,
        revision: AssetRevisionId,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceAccessError> {
        self.authorize_revision(asset, revision)?;
        Ok(self.repository.load_revision(revision, context).await?)
    }

    /// Reads a named blob after authorizing its owning asset and full revision identity.
    pub async fn load_revision_blob(
        &mut self,
        asset: AssetId,
        revision: AssetRevisionId,
        role: &str,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ResourceAccessError> {
        self.authorize_revision(asset, revision)?;
        Ok(self
            .repository
            .load_revision_blob(revision, role, context)
            .await?)
    }

    fn authorize_revision(
        &mut self,
        asset: AssetId,
        revision: AssetRevisionId,
    ) -> Result<(), ResourceAccessError> {
        let scope = asset_scope(self.repository.catalog(), asset)?;
        self.authorize(ResourceCapability::ViewAsset, scope)?;
        let stored = self
            .repository
            .catalog()
            .revisions
            .get(&revision)
            .ok_or(ResourceError::RevisionNotFound(revision))?;
        if stored.asset_id != asset {
            return Err(ResourceError::RevisionAssetMismatch { asset, revision }.into());
        }
        Ok(())
    }

    pub async fn set_current_revision(
        &mut self,
        asset: AssetId,
        revision: AssetRevisionId,
    ) -> Result<(), ResourceAccessError> {
        let scope = asset_scope(self.repository.catalog(), asset)?;
        self.authorize(ResourceCapability::RollbackAsset, scope)?;
        Ok(self
            .repository
            .set_current_revision(asset, revision)
            .await?)
    }

    pub async fn import_assets_atomically(
        &mut self,
        imports: Vec<AssetImport>,
        context: &OperationContext,
    ) -> Result<Vec<(AssetId, AssetRevisionId)>, ResourceAccessError> {
        let scope = project_scope(self.repository.catalog())?;
        self.authorize(ResourceCapability::ImportProject, scope)?;
        Ok(self
            .repository
            .import_assets_atomically(imports, self.principal.principal(), context)
            .await?)
    }

    pub async fn create_checkpoint(
        &mut self,
        message: impl Into<String>,
    ) -> Result<ProjectCheckpointId, ResourceAccessError> {
        let scope = project_scope(self.repository.catalog())?;
        self.authorize(ResourceCapability::CreateCheckpoint, scope)?;
        Ok(self
            .repository
            .create_checkpoint(self.principal.principal(), message)
            .await?)
    }

    pub async fn replace_policies(
        &mut self,
        policies: PolicySet,
    ) -> Result<(), ResourceAccessError> {
        let scope = project_scope(self.repository.catalog())?;
        self.authorize(ResourceCapability::ManagePermissions, scope)?;
        Ok(self.repository.replace_policies(policies).await?)
    }

    fn authorize(
        &mut self,
        capability: ResourceCapability,
        scope: ScopePath,
    ) -> Result<(), ResourceAccessError> {
        let capability = capability.id();
        let request = AuthorizationRequest::new(&self.principal, &capability, &scope);
        let decision = self.repository.catalog().policies.authorize(request);
        self.audit.push(AuthorizationAuditEvent::from_request(
            request,
            decision.clone(),
        ));
        if decision.is_allowed() {
            Ok(())
        } else {
            Err(ResourceAccessError::PermissionDenied {
                capability,
                scope,
                decision,
            })
        }
    }
}

pub fn project_scope(catalog: &ResourceCatalog) -> Result<ScopePath, PermissionError> {
    project_scope_for(catalog.project_id)
}

pub fn project_scope_for(project: crate::ProjectId) -> Result<ScopePath, PermissionError> {
    "project".parse::<ScopePath>()?.child(project.to_string())
}

pub fn asset_scope(
    catalog: &ResourceCatalog,
    asset: AssetId,
) -> Result<ScopePath, PermissionError> {
    asset_scope_for(catalog.project_id, asset)
}

pub fn asset_scope_for(
    project: crate::ProjectId,
    asset: AssetId,
) -> Result<ScopePath, PermissionError> {
    project_scope_for(project)?
        .child("asset")?
        .child(asset.to_string())
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyId, PolicyRule, SubjectSelector};
    use cell_storage::MemoryStorage;

    use super::*;

    fn allow(
        ids: &mut SequenceIdGenerator,
        principal: &PrincipalContext,
        capability: ResourceCapability,
        scope: ScopePath,
    ) -> PolicyRule {
        let id: PolicyId = ids.generate();
        PolicyRule::new(
            id,
            SubjectSelector::Principal(principal.principal()),
            capability.id(),
            scope,
            Effect::Allow,
        )
    }

    #[test]
    fn named_blob_reads_authorize_before_lookup_and_check_revision_owner() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(10_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Blob access",
            )
            .await
            .unwrap();
            let a = repository
                .create_asset(AssetKind::Model, AssetPath::new("a.model").unwrap(), "A")
                .await
                .unwrap();
            let b = repository
                .create_asset(AssetKind::Model, AssetPath::new("b.model").unwrap(), "B")
                .await
                .unwrap();
            let context = OperationContext::default();
            let a_revision = repository
                .commit_revision(a, b"A", principal.principal(), "fixture", &context)
                .await
                .unwrap();
            let b_revision = repository
                .commit_revision(b, b"B", principal.principal(), "fixture", &context)
                .await
                .unwrap();
            let mut policies = PolicySet::new();
            policies
                .insert(allow(
                    &mut ids,
                    &principal,
                    ResourceCapability::ViewAsset,
                    asset_scope(repository.catalog(), a).unwrap(),
                ))
                .unwrap();
            repository.replace_policies(policies).await.unwrap();
            let mut authorized = AuthorizedResourceRepository::new(repository, principal);
            assert!(matches!(
                authorized
                    .load_revision_blob(b, ids.generate(), "unknown", &context)
                    .await,
                Err(ResourceAccessError::PermissionDenied { .. })
            ));
            assert!(
                matches!(authorized.load_revision_blob(a, b_revision, "content", &context).await,
                Err(ResourceAccessError::Resource(ResourceError::RevisionAssetMismatch { asset, revision })) if asset == a && revision == b_revision)
            );
            assert_eq!(
                authorized
                    .load_revision_blob(a, a_revision, "content", &context)
                    .await
                    .unwrap(),
                b"A"
            );
            assert_eq!(authorized.audit_events().len(), 3);
        });
    }

    #[test]
    fn denied_writes_are_audited_and_do_not_mutate_the_repository() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(10_000);
            let principal = PrincipalContext::new(ids.generate());
            let repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Course",
            )
            .await
            .unwrap();
            let mut authorized = AuthorizedResourceRepository::new(repository, principal);

            let result = authorized
                .create_asset(
                    AssetKind::Binary,
                    AssetPath::new("files/a.bin").unwrap(),
                    "A",
                )
                .await;

            assert!(matches!(
                result,
                Err(ResourceAccessError::PermissionDenied { .. })
            ));
            assert_eq!(authorized.audit_events().len(), 1);
            assert!(!authorized.audit_events()[0].decision.is_allowed());
            assert!(authorized.into_inner().catalog().assets.is_empty());
        });
    }

    #[test]
    fn project_and_asset_capabilities_are_independently_enforced() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(10_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Course",
            )
            .await
            .unwrap();
            let project = project_scope(repository.catalog()).unwrap();
            let mut policies = PolicySet::new();
            policies
                .insert(allow(
                    &mut ids,
                    &principal,
                    ResourceCapability::CreateAsset,
                    project,
                ))
                .unwrap();
            repository.replace_policies(policies).await.unwrap();
            let mut authorized = AuthorizedResourceRepository::new(repository, principal.clone());
            let asset = authorized
                .create_asset(
                    AssetKind::Blueprint,
                    AssetPath::new("lessons/a.bp").unwrap(),
                    "A",
                )
                .await
                .unwrap();

            assert!(matches!(
                authorized
                    .commit_revision(asset, b"body", "edit", &OperationContext::default(),)
                    .await,
                Err(ResourceAccessError::PermissionDenied { .. })
            ));
            assert_eq!(authorized.into_inner().catalog().revisions.len(), 0);
        });
    }

    #[test]
    fn persisted_policy_allows_authorized_content_write_after_reopen() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(10_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                "Course",
            )
            .await
            .unwrap();
            let asset = repository
                .create_asset(
                    AssetKind::Blueprint,
                    AssetPath::new("lessons/a.bp").unwrap(),
                    "A",
                )
                .await
                .unwrap();
            let mut policies = PolicySet::new();
            policies
                .insert(allow(
                    &mut ids,
                    &principal,
                    ResourceCapability::ModifyContent,
                    asset_scope(repository.catalog(), asset).unwrap(),
                ))
                .unwrap();
            repository.replace_policies(policies).await.unwrap();
            let repository = ResourceRepository::open(
                repository.into_storage(),
                SequenceIdGenerator::new(50_000),
            )
            .await
            .unwrap();
            let mut authorized = AuthorizedResourceRepository::new(repository, principal);

            authorized
                .commit_revision(asset, b"body", "edit", &OperationContext::default())
                .await
                .unwrap();
            assert!(authorized.audit_events()[0].decision.is_allowed());
            assert_eq!(authorized.into_inner().catalog().revisions.len(), 1);
        });
    }
}
