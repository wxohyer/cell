use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticRef, SemanticValue,
};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{AssetId, AssetKind, AssetPath, BlobId, HistoryLimits};

struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.extract".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"source".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == b"source" || bytes == b"artifact" || bytes.starts_with(b"shared:") {
            Ok(())
        } else {
            Err(invalid("invalid fixture body"))
        }
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn prepare_extraction(
        &self,
        context: &crate::ProjectDomainExtractionContext,
        input: crate::ProjectDomainExtractionInput<'_>,
        _: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainExtraction, ProjectCommandError> {
        if input.request.target
            != SemanticRef::persistent(
                "test.extract.slot".parse().unwrap(),
                context.owner.into_raw(),
            )
        {
            return Err(invalid("wrong fixture target"));
        }
        let body = format!("shared:{}", context.new_asset).into_bytes();
        let change = |before, after| SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: input.request.target.clone(),
                property: "test.extract.source".parse().unwrap(),
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            }],
        };
        Ok(crate::ProjectDomainExtraction {
            owner_diff: change(
                String::from_utf8(input.current.to_vec()).unwrap(),
                String::from_utf8(body.clone()).unwrap(),
            ),
            owner_reverse_diff: change(
                String::from_utf8(body.clone()).unwrap(),
                String::from_utf8(input.current.to_vec()).unwrap(),
            ),
            owner_current: body,
            owner_saved: input.saved.map(<[u8]>::to_vec),
            artifact: crate::ProjectDomainArtifact {
                asset: context.new_asset,
                kind: AssetKind::Binary,
                domain: "test.extract".into(),
                current: b"artifact".to_vec(),
                saved: Some(b"artifact".to_vec()),
            },
            references: vec![],
            semantic_mapping: Default::default(),
        })
    }
}

async fn fixture() -> (
    ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    PrincipalContext,
    AssetId,
) {
    let mut ids = SequenceIdGenerator::new(98_000_000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Atomic extraction");
    for capability in [
        "asset.view",
        "project.domain.edit",
        "project.domain.commit",
        "project.resource.create",
        "project.resource.delete",
        "project.resource.restore",
    ] {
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
    let asset = ids.generate();
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        db::AssetRecord {
            id: asset,
            kind: AssetKind::Binary,
            path: AssetPath::new("Owner.bin").unwrap(),
            display_name: "Owner".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        },
    );
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    state.working_copies.insert(
        asset,
        crate::ProjectWorkingCopy {
            domain: "test.extract".into(),
            revision: 0,
            bytes: Arc::new(b"source".to_vec()),
            dirty: true,
        },
    );
    let mut session = ProjectResourceSession::create(
        MemoryStorage::default(),
        state,
        ProjectAccessMode::Writable,
        ids,
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    session.register_domain_adapter(Arc::new(Adapter)).unwrap();
    let save = command(
        &session,
        &principal,
        ProjectCommand::CommitWorkingCopy {
            asset,
            message: "baseline".into(),
        },
    );
    assert_eq!(
        session.execute(&save).await.status,
        ProjectCommandStatus::Applied
    );
    (session, principal, asset)
}
fn command(
    session: &ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "原子提取测试".into(),
        merge_key: None,
        dry_run: false,
        command,
    }
}
fn extraction(
    session: &ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    asset: AssetId,
) -> ProjectCommandRequest {
    command(
        session,
        principal,
        ProjectCommand::ExtractDomainArtifact {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: SemanticRef::persistent(
                    "test.extract.slot".parse().unwrap(),
                    asset.into_raw(),
                ),
                operation: "test.extract".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(session.state().working_copies[&asset].revision),
                dry_run: false,
            },
            destination: crate::ProjectEntryRef::Project {
                id: session.state().catalog.project_id,
            },
            name: "Extracted.bin".into(),
            pin_new_reference: true,
        },
    )
}

#[test]
fn preparation_is_readonly_and_apply_undo_redo_share_one_atomic_artifact_identity() {
    pollster::block_on(async {
        let (mut session, principal, owner) = fixture().await;
        let before = session.state().clone();
        let history = session.history_state();
        let source_saved = before.catalog.current_revision(owner).unwrap().clone();
        let request = extraction(&session, &principal, owner);
        let prepared = session.prepare_command(&request).await.unwrap();
        assert_eq!(session.state(), &before);
        assert_eq!(session.history_state(), history);
        let result = session.apply_prepared(prepared).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.history.undo_len, history.undo_len + 1);
        let artifact = session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("Extracted.bin").unwrap())
            .unwrap()
            .id;
        let artifact_revision = session.state().catalog.assets[&artifact]
            .current_revision
            .unwrap();
        assert_eq!(
            session.state().catalog.current_revision(owner).unwrap(),
            &source_saved
        );
        assert_eq!(
            session.state().working_copies[&owner].bytes.as_ref(),
            format!("shared:{artifact}").as_bytes()
        );
        let expected = session.state().clone();
        let undo = command(&session, &principal, ProjectCommand::Undo);
        assert_eq!(
            session.execute(&undo).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            session.state().catalog.assets.len(),
            before.catalog.assets.len()
        );
        assert_eq!(
            session.state().working_copies[&owner],
            before.working_copies[&owner]
        );
        let redo = command(&session, &principal, ProjectCommand::Redo);
        let redo_result = session.execute(&redo).await;
        assert_eq!(
            redo_result.status,
            ProjectCommandStatus::Applied,
            "{redo_result:?}"
        );
        assert_eq!(
            session.state().catalog.assets[&artifact].current_revision,
            Some(artifact_revision)
        );
        assert_eq!(session.state().working_copies, expected.working_copies);
        let snapshot = session.into_storage();
        let reopened = ProjectResourceSession::open(
            snapshot,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(99_000_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state().working_copies, expected.working_copies);
        let record = reopened.state().catalog.current_revision(artifact).unwrap();
        let bytes = reopened
            .storage()
            .read(
                &crate::publication::resource_object_path(record.blobs[0].blob).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        assert_eq!(BlobId::for_bytes(&bytes), record.blobs[0].blob);
        assert_eq!(bytes, b"artifact");
    });
}

#[test]
fn stale_source_and_occupied_destination_fail_without_any_empty_artifact() {
    pollster::block_on(async {
        let (session, principal, owner) = fixture().await;
        let before = session.state().clone();
        let history = session.history_state();
        let mut request = extraction(&session, &principal, owner);
        if let ProjectCommand::ExtractDomainArtifact { request, .. } = &mut request.command {
            request.expected_revision = Some(999);
        }
        assert!(session.prepare_command(&request).await.is_err());
        let mut request = extraction(&session, &principal, owner);
        if let ProjectCommand::ExtractDomainArtifact { name, .. } = &mut request.command {
            *name = "Owner.bin".into();
        }
        assert!(session.prepare_command(&request).await.is_err());
        assert_eq!(session.state(), &before);
        assert_eq!(session.history_state(), history);
    });
}

#[test]
fn extraction_rechecks_create_permission_on_apply_and_denies_untrusted_principal() {
    pollster::block_on(async {
        let (mut session, principal, owner) = fixture().await;
        let stranger = PrincipalContext::new(SystemIdGenerator.generate());
        let rejected = extraction(&session, &stranger, owner);
        assert!(session.prepare_command(&rejected).await.is_err());
        let request = extraction(&session, &principal, owner);
        let prepared = session.prepare_command(&request).await.unwrap();
        assert!(
            prepared
                .authorization_requirements()
                .iter()
                .any(|r| r.capability.as_str() == "project.resource.create")
        );
        // Simulate a delegated policy revocation after preparation. The opaque
        // candidate cannot retain its former permission when applied.
        session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                SystemIdGenerator.generate(),
                SubjectSelector::Principal(principal.principal()),
                "project.resource.create".parse().unwrap(),
                db::project_scope(&session.state.catalog).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        let before = session.state().clone();
        let history = session.history_state();
        let result = session.apply_prepared(prepared).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert_eq!(session.state(), &before);
        assert_eq!(session.history_state(), history);
        assert!(
            session
                .state()
                .catalog
                .asset_by_path(&AssetPath::new("Extracted.bin").unwrap())
                .is_none()
        );
    });
}

#[test]
fn corrupt_saved_source_is_rejected_before_any_artifact_is_created() {
    pollster::block_on(async {
        let (session, principal, owner) = fixture().await;
        let before = session.state().clone();
        let blob = session
            .state()
            .catalog
            .current_revision(owner)
            .unwrap()
            .blobs[0]
            .blob;
        let path = crate::publication::resource_object_path(blob).unwrap();
        session
            .storage()
            .write_atomic(
                &path,
                b"corrupt longer source",
                &OperationContext::default(),
            )
            .unwrap();
        let request = extraction(&session, &principal, owner);
        assert!(session.prepare_command(&request).await.is_err());
        assert_eq!(session.state(), &before);
        assert!(
            session
                .state()
                .catalog
                .asset_by_path(&AssetPath::new("Extracted.bin").unwrap())
                .is_none()
        );
    });
}
