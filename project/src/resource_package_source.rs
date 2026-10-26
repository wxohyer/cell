//! In-process evidence for the actual resource-exchange closure. No package decoder,
//! author bytes, execution grant or independent source authority lives here.
use super::*;
use cell_storage::OperationContext;
use db::{AssetId, AssetRecord, BlobId, ProjectId};
use std::{collections::BTreeSet, sync::Weak};

const OPERATION: &str = "verify resource package source";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourcePackageSourcePolicy {
    ConfirmedAuthor,
    Saved,
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    use cell_storage::MemoryStorage;
    #[test]
    fn resource_package_source_current_policy_checks_only_actual_closure_and_project_view() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(27_100_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(ids.generate(), "source policy");
            for capability in ["project.view", "asset.view"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let actual = ids.generate();
            let unrelated = ids.generate();
            let now = catalog.created_at;
            for (index, asset) in [actual, unrelated].into_iter().enumerate() {
                catalog.assets.insert(
                    asset,
                    AssetRecord {
                        id: asset,
                        kind: db::AssetKind::Binary,
                        path: db::AssetPath::new(format!("{index}.bin")).unwrap(),
                        display_name: "selected metadata".into(),
                        tags: Default::default(),
                        current_revision: None,
                        created_at: now,
                        updated_at: now,
                    },
                );
            }
            let mut session = ProjectResourceSession::create(
                MemoryStorage::default(),
                ProjectResourceState::new(catalog, Default::default()).unwrap(),
                ProjectAccessMode::Writable,
                ids.clone(),
                db::HistoryLimits::default(),
            )
            .await
            .unwrap();
            let cursor = Some(session.edit_cursor());
            let project = session.state.catalog.project_id;
            let head = session
                .capture_resource_package_source(
                    &principal,
                    project,
                    session.revision(),
                    cursor,
                    &Default::default(),
                )
                .await
                .unwrap();
            let source = ResourcePackageSourceEvidence::new(
                head,
                ResourcePackageSourcePolicy::ConfirmedAuthor,
                vec![ResourcePackageAssetSource {
                    record: session.state.catalog.assets[&actual].clone(),
                    author: false,
                    content: BlobId::for_bytes(b""),
                    bytes: 0,
                    versions: vec![],
                }],
            );
            let before = (
                session.state.clone(),
                session.revision(),
                session.edit_cursor(),
                session.history_state(),
            );
            session
                .verify_resource_package_source(&principal, &source)
                .unwrap();
            assert_eq!(
                (
                    session.state.clone(),
                    session.revision(),
                    session.edit_cursor(),
                    session.history_state()
                ),
                before
            );
            let allow = session.state.catalog.policies.clone();
            for (capability, asset, expected) in [
                ("asset.view", Some(unrelated), true),
                ("asset.view", Some(actual), false),
                ("project.view", None, false),
            ] {
                session.state.catalog.policies = allow.clone();
                let scope = asset
                    .map(|asset| db::asset_scope(&session.state.catalog, asset).unwrap())
                    .unwrap_or_else(|| db::project_scope(&session.state.catalog).unwrap());
                session
                    .state
                    .catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        scope,
                        Effect::Deny,
                    ))
                    .unwrap();
                let result = session.verify_resource_package_source(&principal, &source);
                if expected {
                    result.unwrap();
                } else {
                    assert_eq!(
                        result.unwrap_err().code(),
                        crate::ProjectSessionErrorCode::PermissionDenied
                    );
                }
            }
            session.state.catalog.policies = allow;
            session
                .state
                .catalog
                .assets
                .get_mut(&actual)
                .unwrap()
                .display_name = "changed after export".into();
            assert_eq!(
                session
                    .verify_resource_package_source(&principal, &source)
                    .unwrap_err()
                    .code(),
                crate::ProjectSessionErrorCode::RevisionConflict
            );
        });
    }
}

/// Original authoritative Head and Session identity, never constructible from wire.
#[derive(Clone, Debug)]
pub struct ResourcePackageSourceHead {
    binding: Weak<()>,
    project: ProjectId,
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    authority: crate::history::ReferenceReadAuthority,
    image: BlobId,
}
#[derive(Clone, Debug)]
pub(crate) struct ResourcePackageAssetSource {
    pub record: AssetRecord,
    pub author: bool,
    pub content: BlobId,
    pub bytes: u64,
    pub versions: Vec<ResourcePackageVersionSource>,
}
/// Exact bytes/pins used by the package; author/message/timestamps are not exported.
#[derive(Clone, Debug)]
pub(crate) struct ResourcePackageVersionSource {
    pub id: db::AssetRevisionId,
    pub asset: AssetId,
    pub blobs: Vec<db::BlobReference>,
}
impl ResourcePackageVersionSource {
    pub(crate) fn new(revision: &db::AssetRevision) -> Self {
        Self {
            id: revision.id,
            asset: revision.asset_id,
            blobs: revision.blobs.clone(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct ResourcePackageSourceEvidence {
    head: ResourcePackageSourceHead,
    policy: ResourcePackageSourcePolicy,
    assets: Vec<AssetId>,
    sources: Vec<ResourcePackageAssetSource>,
}
fn error(code: crate::ProjectSessionErrorCode, message: &str) -> crate::ProjectSessionPortError {
    crate::ProjectSessionPortError::new(code, OPERATION, message)
}
fn check(context: &OperationContext, bytes: u64) -> Result<(), crate::ProjectSessionPortError> {
    context
        .check(bytes)
        .map_err(|e| crate::session_port::storage_port_error(OPERATION, &e))
}
impl ResourcePackageSourceEvidence {
    pub(crate) fn new(
        head: ResourcePackageSourceHead,
        policy: ResourcePackageSourcePolicy,
        sources: Vec<ResourcePackageAssetSource>,
    ) -> Self {
        Self {
            assets: sources.iter().map(|s| s.record.id).collect(),
            head,
            policy,
            sources,
        }
    }
    pub fn project(&self) -> ProjectId {
        self.head.project
    }
    pub fn project_revision(&self) -> ProjectRevision {
        self.head.revision
    }
    pub fn author_cursor(&self) -> Option<ProjectEditCursor> {
        self.head.cursor
    }
    pub fn assets(&self) -> &[AssetId] {
        &self.assets
    }
    pub fn policy(&self) -> ResourcePackageSourcePolicy {
        self.policy
    }
    /// Nonblocking provider guard for the original Host's final install point.
    /// Both policies keep the resource exchange's CURRENT metadata/selection contract.
    pub fn verify_current(
        &self,
        session: &dyn crate::ProjectSessionPort,
    ) -> Result<(), crate::ProjectSessionPortError> {
        session.verify_resource_package_source(self)
    }
    /// Recheck the original Head and actual content/pins after output staging,
    /// through existing authorized readers. No second export or closure expansion.
    pub async fn verify_fresh(
        &self,
        session: &dyn crate::ProjectSessionPort,
        context: &OperationContext,
    ) -> Result<(), crate::ProjectSessionPortError> {
        check(context, 0)?;
        self.verify_current(session)?;
        let current = session
            .capture_resource_package_source(
                self.project(),
                self.project_revision(),
                self.author_cursor(),
                context.clone(),
            )
            .await?;
        if !current.authority.same_source(&self.head.authority)
            || current.image != self.head.image
            || !current.binding.ptr_eq(&self.head.binding)
        {
            return Err(error(
                crate::ProjectSessionErrorCode::RevisionConflict,
                "original resource package Head changed",
            ));
        }
        let mut total = 0u64;
        let mut read_versions = BTreeSet::new();
        for source in &self.sources {
            if source.author {
                let read = session
                    .read_author_document(
                        crate::ProjectAuthorDocumentRequest {
                            project: self.project(),
                            asset: source.record.id,
                            expected_project_revision: self.project_revision(),
                            // This reader also validates saved/author relation
                            // descriptors cumulatively. Use the SAME bounded
                            // descriptor allowance as the original export, not
                            // the exact returned-body length. Identity/len/hash
                            // below still bind the original individual body.
                            max_bytes: crate::IMPORT_DESCRIPTOR_BYTES as u64,
                        },
                        context.clone(),
                    )
                    .await?;
                if read.asset != source.record.id
                    || read.project != self.project()
                    || read.project_revision != self.project_revision()
                    || read.document.bytes.len() as u64 != source.bytes
                    || BlobId::for_bytes(&read.document.bytes) != source.content
                {
                    return Err(error(
                        crate::ProjectSessionErrorCode::RevisionConflict,
                        "original author package content changed",
                    ));
                }
                total = total.checked_add(source.bytes).ok_or_else(|| {
                    error(
                        crate::ProjectSessionErrorCode::BudgetExceeded,
                        "package source verification budget",
                    )
                })?;
                check(context, total)?;
            }
            for version in &source.versions {
                for blob in &version.blobs {
                    // Every owner/pin/role was checked by verify_current. The CAS
                    // is content addressed, so shared immutable bytes need one
                    // physical read, matching the package's object budget.
                    if !read_versions.insert((blob.blob, blob.len)) {
                        continue;
                    }
                    total = total.checked_add(blob.len).ok_or_else(|| {
                        error(
                            crate::ProjectSessionErrorCode::BudgetExceeded,
                            "package source verification budget",
                        )
                    })?;
                    if total > crate::RESOURCE_PACKAGE_MAX_BYTES {
                        return Err(error(
                            crate::ProjectSessionErrorCode::BudgetExceeded,
                            "package source verification budget",
                        ));
                    }
                    check(context, total)?;
                    let read = session
                        .read_resource_blob(
                            crate::ProjectResourceBlobRequest {
                                project: self.project(),
                                asset: source.record.id,
                                revision: version.id,
                                role: blob.role.clone(),
                                max_bytes: blob.len.max(1),
                                expected_project_revision: Some(self.project_revision()),
                            },
                            context.clone(),
                        )
                        .await?;
                    if read.project != self.project()
                        || read.project_revision != self.project_revision()
                        || read.asset != source.record.id
                        || read.revision != version.id
                        || read.role != blob.role
                        || read.blob != blob.blob
                        || read.bytes.len() as u64 != blob.len
                        || BlobId::for_bytes(&read.bytes) != blob.blob
                    {
                        return Err(error(
                            crate::ProjectSessionErrorCode::RevisionConflict,
                            "original exact package block changed",
                        ));
                    }
                }
            }
        }
        check(context, total)?;
        let current = session
            .capture_resource_package_source(
                self.project(),
                self.project_revision(),
                self.author_cursor(),
                context.clone(),
            )
            .await?;
        if !current.authority.same_source(&self.head.authority) || current.image != self.head.image
        {
            return Err(error(
                crate::ProjectSessionErrorCode::RevisionConflict,
                "resource package Head changed during verification",
            ));
        }
        self.verify_current(session)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod shared_source_tests {
    use super::*;
    use crate::{
        ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionExternalPort,
        ProjectSessionFuture, ProjectSessionPortError, ProjectSessionQueryPort,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    use cell_storage::{MemoryStorage, Storage, StorageScheme, VirtualPath};
    use std::cell::Cell;

    struct Bound {
        inner: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
        principal: PrincipalContext,
        manifest: db::ProjectManifest,
        reads: Cell<usize>,
    }
    impl ProjectSessionQueryPort for Bound {
        fn manifest(&self) -> &db::ProjectManifest {
            &self.manifest
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<crate::ProjectExplorerSnapshot, ProjectSessionPortError> {
            panic!("fresh verification cannot re-query all metadata")
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            panic!("fresh verification cannot expand Catalog")
        }
        fn history_state(&self) -> Result<crate::ProjectHistoryState, ProjectSessionPortError> {
            panic!("no history observation needed")
        }
        fn capture_resource_package_source(
            &self,
            project: ProjectId,
            revision: ProjectRevision,
            cursor: Option<ProjectEditCursor>,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ResourcePackageSourceHead> {
            Box::pin(async move {
                self.inner
                    .capture_resource_package_source(
                        &self.principal,
                        project,
                        revision,
                        cursor,
                        &context,
                    )
                    .await
            })
        }
        fn verify_resource_package_source(
            &self,
            source: &ResourcePackageSourceEvidence,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner
                .verify_resource_package_source(&self.principal, source)
        }
        fn read_resource_blob(
            &self,
            request: crate::ProjectResourceBlobRequest,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
            Box::pin(async move {
                self.reads.set(self.reads.get() + 1);
                self.inner
                    .read_resource_blob(&self.principal, &request, &context)
                    .await
            })
        }
    }
    impl ProjectSessionAdapterPort for Bound {
        fn register_domain_adapter(
            &self,
            _: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            panic!("no adapter mutation")
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            Ok(0)
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            Ok(vec![])
        }
    }
    impl ProjectSessionCommandPort for Bound {
        fn execute_command<'a>(
            &'a self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            panic!("no Commands")
        }
    }
    impl ProjectSessionExternalPort for Bound {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            panic!("no source reload")
        }
    }
    #[test]
    fn resource_package_source_shared_cas_once_preserves_every_owner_pin_inventory_and_permission()
    {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(27_200_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog =
                db::ResourceCatalog::new(ids.generate(), "shared exact package bytes");
            for capability in ["project.view", "asset.view"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let bytes = b"same immutable bytes for several historical pins";
            let hash = BlobId::for_bytes(bytes);
            let hex = hash.hex();
            let storage = MemoryStorage::default();
            storage
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{hex}", &hex[..2]),
                    )
                    .unwrap(),
                    bytes,
                    &Default::default(),
                )
                .unwrap();
            let mut sources = Vec::new();
            let now = catalog.created_at;
            for index in 0..2 {
                let asset = ids.generate();
                let mut versions = Vec::new();
                let mut parent = None;
                for _ in 0..2 {
                    let id = ids.generate();
                    let version = db::AssetRevision {
                        id,
                        asset_id: asset,
                        parent,
                        author: principal.principal(),
                        created_at: now,
                        message: "metadata absent from source evidence".into(),
                        blobs: vec![db::BlobReference {
                            role: "content".into(),
                            blob: hash,
                            len: bytes.len() as u64,
                        }],
                    };
                    versions.push(ResourcePackageVersionSource::new(&version));
                    catalog.revisions.insert(id, version);
                    parent = Some(id);
                }
                let record = AssetRecord {
                    id: asset,
                    kind: db::AssetKind::Binary,
                    path: db::AssetPath::new(format!("{index}.bin")).unwrap(),
                    display_name: "shared source".into(),
                    tags: Default::default(),
                    current_revision: parent,
                    created_at: now,
                    updated_at: now,
                };
                storage
                    .write_atomic(
                        &VirtualPath::new(StorageScheme::Project, format!("Content/{index}.bin"))
                            .unwrap(),
                        bytes,
                        &Default::default(),
                    )
                    .unwrap();
                catalog.assets.insert(asset, record.clone());
                sources.push(ResourcePackageAssetSource {
                    record,
                    author: false,
                    content: hash,
                    bytes: bytes.len() as u64,
                    versions,
                });
            }
            let project = catalog.project_id;
            let inner = ProjectResourceSession::create(
                storage,
                ProjectResourceState::new(catalog, Default::default()).unwrap(),
                ProjectAccessMode::Writable,
                ids.clone(),
                db::HistoryLimits::default(),
            )
            .await
            .unwrap();
            let mut bound = Bound {
                inner,
                principal,
                manifest: db::ProjectManifest::new(project, "shared source"),
                reads: Cell::new(0),
            };
            let head = bound
                .inner
                .capture_resource_package_source(
                    &bound.principal,
                    project,
                    bound.inner.revision(),
                    Some(bound.inner.edit_cursor()),
                    &Default::default(),
                )
                .await
                .unwrap();
            let source = ResourcePackageSourceEvidence::new(
                head,
                ResourcePackageSourcePolicy::Saved,
                sources,
            );
            source
                .verify_fresh(
                    &bound,
                    &OperationContext::default().with_budget(bytes.len() as u64),
                )
                .await
                .unwrap();
            assert_eq!(
                bound.reads.get(),
                1,
                "one CAS object across two assets and four exact versions"
            );
            let old = source.sources[1].versions[0].id;
            bound
                .inner
                .state
                .catalog
                .revisions
                .get_mut(&old)
                .unwrap()
                .blobs[0]
                .len += 1;
            assert_eq!(
                source
                    .verify_fresh(&bound, &Default::default())
                    .await
                    .unwrap_err()
                    .code(),
                crate::ProjectSessionErrorCode::RevisionConflict
            );
            assert_eq!(
                bound.reads.get(),
                1,
                "dedup cannot skip historical metadata validation"
            );
            bound
                .inner
                .state
                .catalog
                .revisions
                .get_mut(&old)
                .unwrap()
                .blobs[0]
                .len -= 1;
            let denied = source.assets()[1];
            bound
                .inner
                .state
                .catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(bound.principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::asset_scope(&bound.inner.state.catalog, denied).unwrap(),
                    Effect::Deny,
                ))
                .unwrap();
            assert_eq!(
                source
                    .verify_fresh(&bound, &Default::default())
                    .await
                    .unwrap_err()
                    .code(),
                crate::ProjectSessionErrorCode::PermissionDenied
            );
            assert_eq!(
                bound.reads.get(),
                1,
                "sharing bytes never shares asset authorization"
            );
        });
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub async fn capture_resource_package_source(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<ProjectEditCursor>,
        context: &OperationContext,
    ) -> Result<ResourcePackageSourceHead, crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        check(context, 0)?;
        crate::external_plan::authorize(&self.state, principal, "project.view", None).map_err(
            |e| crate::ProjectSessionPortError::from_command(OPERATION, e.code, e.message),
        )?;
        if project != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "package project identity differs",
            ));
        }
        if revision != self.revision || cursor.is_some_and(|cursor| cursor != self.edit_cursor()) {
            return Err(error(Code::RevisionConflict, "package baseline differs"));
        }
        if self.recovery_required {
            return Err(error(
                Code::RecoveryRequired,
                "recover before package export",
            ));
        }
        let authority = self
            .read_authority_receipt()
            .await
            .map_err(|_| error(Code::RevisionConflict, "package Head changed"))?;
        check(context, 0)?;
        Ok(ResourcePackageSourceHead {
            binding: self.prepared_outcomes.source_binding(),
            project,
            revision,
            cursor,
            image: authority
                .receipt
                .head_storage_image
                .ok_or_else(|| error(Code::RevisionConflict, "package Head image absent"))?,
            authority,
        })
    }
    pub fn verify_resource_package_source(
        &self,
        principal: &PrincipalContext,
        source: &ResourcePackageSourceEvidence,
    ) -> Result<(), crate::ProjectSessionPortError> {
        use crate::ProjectSessionErrorCode as Code;
        if !source
            .head
            .binding
            .ptr_eq(&self.prepared_outcomes.source_binding())
        {
            return Err(error(
                Code::InvalidTarget,
                "resource package belongs to another Session",
            ));
        }
        if source.project() != self.state.catalog.project_id {
            return Err(error(
                Code::InvalidTarget,
                "resource package belongs to another Project",
            ));
        }
        if source.project_revision() != self.revision
            || source
                .author_cursor()
                .is_some_and(|c| c != self.edit_cursor())
        {
            return Err(error(
                Code::RevisionConflict,
                "original package source baseline changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                Code::RecoveryRequired,
                "recover before package delivery",
            ));
        }
        // Current catalog is intentional for Saved exchange too: paths/names/tags
        // and selection were read from that same current metadata authority.
        self.authorize_resource_package_asset_views(
            principal,
            source.project(),
            source.assets(),
            source.project_revision(),
        )?;
        if self
            .last_publication
            .as_ref()
            .and_then(|r| r.head_storage_image)
            != Some(source.head.image)
        {
            return Err(error(
                Code::RevisionConflict,
                "original confirmed package Head differs",
            ));
        }
        for asset in &source.sources {
            if self.state.catalog.assets.get(&asset.record.id) != Some(&asset.record)
                || asset.versions.iter().any(|version| {
                    self.state
                        .catalog
                        .revisions
                        .get(&version.id)
                        .is_none_or(|current| {
                            current.asset_id != version.asset || current.blobs != version.blobs
                        })
                })
            {
                return Err(error(
                    Code::RevisionConflict,
                    "original package metadata or exact revision changed",
                ));
            }
        }
        Ok(())
    }
}
