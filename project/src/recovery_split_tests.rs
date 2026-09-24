use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticRef};
use cell_storage::MemoryStorage;
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};

struct ByteAdapter;

impl ProjectDomainAdapter for ByteAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.bytes".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        revision: u64,
        _: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Ok(crate::ProjectDomainApplyResult {
            bytes: (revision + 1).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

#[test]
fn frozen_recovery_batch_acknowledges_only_its_prefix() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(1_200_000);
        let project = ids.generate();
        let asset: AssetId = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Recovery split");
        for capability in ["asset.view", "project.domain.edit"] {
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
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("Blueprints/recovery.bin").unwrap(),
                display_name: "Recovery".into(),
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
                domain: "test.bytes".into(),
                revision: 0,
                bytes: b"0".to_vec().into(),
                dirty: false,
            },
        );
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(1_300_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(ByteAdapter))
            .unwrap();
        let edit = |ids: &mut SequenceIdGenerator, revision, expected| ProjectSessionEditRequest {
            expected,
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: ProjectRevision::INITIAL,
                principal: principal.clone(),
                label: "Edit".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        target: SemanticRef::persistent(
                            "test.document".parse().unwrap(),
                            *asset.as_raw(),
                        ),
                        operation: "test.edit".parse().unwrap(),
                        arguments: Default::default(),
                        expected_revision: Some(revision),
                        dry_run: false,
                    },
                },
            },
        };
        let first = edit(&mut ids, 0, session.edit_cursor());
        assert_eq!(
            session.accept_in_session(&first).await.status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        let frozen = session.freeze_recovery_batch().unwrap().unwrap();
        let second = edit(&mut ids, 1, session.edit_cursor());
        assert_eq!(
            session.accept_in_session(&second).await.status,
            crate::ProjectSessionEditStatus::AcceptedInSession
        );
        let prepared = frozen.prepare().unwrap();
        prepared.persist(session.storage()).await.unwrap();
        assert_eq!(session.ack_recovery_batch(prepared).unwrap(), 1);
        assert_eq!(session.edit_cursor().seq, 2);
        assert_eq!(session.flush_recovery().await.unwrap(), 2);
        let candidates = session.recovery_candidates().await.unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].paths.len(), 2);
        assert_eq!(candidates[0].last_seq, 2);
    });
}
