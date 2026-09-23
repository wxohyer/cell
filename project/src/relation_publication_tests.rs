use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference};
use std::collections::BTreeMap;

struct MemberAdapter(AssetId);
impl ProjectDomainAdapter for MemberAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.member".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"a".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!("this fixture only renames a resource")
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == b"a" || bytes == b"owner:a" {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid member fixture",
            ))
        }
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptions: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        if bytes != b"owner:a" {
            return Ok(crate::ProjectDomainRelationCheck::Complete);
        }
        let Some(dependency) = descriptions.get(self.0, None) else {
            return Ok(crate::ProjectDomainRelationCheck::Require(vec![
                crate::ProjectDomainAssetReference {
                    asset: self.0,
                    expected_kind: Some(AssetKind::Binary),
                    pinned_revision: None,
                },
            ]));
        };
        if dependency.bytes.as_ref() != b"a" {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "missing member",
            ));
        }
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}

#[test]
fn unchanged_relation_descriptors_guard_publication_and_incomplete_recovery() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(1_420_000);
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Relation publication");
        let principal = PrincipalContext::new(ids.generate());
        for capability in ["asset.view", "project.resource.rename"] {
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
        let owner: AssetId = ids.generate();
        let dependency: AssetId = ids.generate();
        let storage = crate::test_support::CrashStorage::default();
        let now = chrono::Utc::now();
        let mut copies = BTreeMap::new();
        for (asset, name, bytes) in [
            (owner, "owner.bin", b"owner:a".as_slice()),
            (dependency, "dependency.bin", b"a".as_slice()),
        ] {
            let revision = ids.generate();
            let hash = BlobId::for_bytes(bytes);
            storage
                .write_atomic(
                    &crate::publication::resource_object_path(hash).unwrap(),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            storage
                .write_atomic(
                    &path(&format!("Content/{name}")),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(name).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
            catalog.revisions.insert(
                revision,
                AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: now,
                    message: "fixture".into(),
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
            copies.insert(
                asset,
                crate::ProjectWorkingCopy {
                    domain: "test.member".into(),
                    revision: 0,
                    bytes: bytes.to_vec().into(),
                    dirty: false,
                },
            );
        }
        // No dependency index: this guard must come from authoritative domain validation.
        assert!(catalog.dependencies.is_empty());
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies = copies;
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(MemberAdapter(dependency)))
            .unwrap();
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision,
            principal,
            label: "Rename owner".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: crate::ProjectEntryRef::Asset { id: owner },
                name: "renamed.bin".into(),
            },
        };
        let prepared = session.prepare_command(&request).await.unwrap();
        let before = session.state.clone();
        let revision = session.revision;
        let history = session.history_state();
        let dependency_path =
            crate::publication::resource_object_path(BlobId::for_bytes(b"a")).unwrap();
        // The object changes after every prepare/apply relation check, while mutable
        // Content is being installed. Only the journal's retained guard can detect this.
        *session.storage.after_write.lock().unwrap() = Some((
            path("Content/renamed.bin"),
            dependency_path.clone(),
            b"x".to_vec(),
        ));
        let result = session.apply_prepared(prepared).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(session.state, before);
        assert_eq!(session.revision, revision);
        assert_eq!(session.history_state(), history);
        assert!(session.recovery_required());
        assert!(session.storage.after_write.lock().unwrap().is_none());
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &session.storage,
        ));
        assert_eq!(
            publisher.head().await.unwrap().unwrap().generation,
            revision.value()
        );
        assert!(publisher.recover().await.is_err());
        assert_eq!(
            publisher.head().await.unwrap().unwrap().generation,
            revision.value()
        );
        // Restore only the injected damage. Recovery resumes the exact reviewed
        // publication; it must never manufacture an alternative dependency/member.
        session
            .storage
            .write_atomic(&dependency_path, b"a", &OperationContext::default())
            .unwrap();
        session.reload_from_storage().await.unwrap();
        assert_eq!(session.revision.value(), revision.value() + 1);
        assert_eq!(
            session.state.catalog.assets[&owner].path.as_str(),
            "renamed.bin"
        );
        assert!(!session.recovery_required());
        assert_eq!(
            session
                .read_domain_document(&request.principal, owner)
                .await
                .unwrap()
                .bytes
                .as_slice(),
            b"owner:a"
        );
    });
}
