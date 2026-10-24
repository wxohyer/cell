//! Receipt-specific unit tests: accepted result fixture, not an acceptance-path substitute.
use super::*;
use crate::{ProjectDocumentBytes, ProjectWorkingCopy};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::MemoryStorage;
#[test]
fn oversized_receipt_pages_exact_result_and_frozen_roots_then_reauthorizes_every_read() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(982_900_000);
        let project = ids.generate();
        let asset: db::AssetId = ids.generate();
        let principal = cell_permission::PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Receipt unit fixture");
        let scope = db::project_scope(&catalog).unwrap();
        let rule = ids.generate();
        catalog
            .policies
            .insert(PolicyRule::new(
                rule,
                SubjectSelector::Principal(principal.principal()),
                "project.view".parse().unwrap(),
                scope,
                Effect::Allow,
            ))
            .unwrap();
        let asset_scope = db::project_scope(&catalog).unwrap();
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "asset.view".parse().unwrap(),
                asset_scope,
                Effect::Allow,
            ))
            .unwrap();
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Custom("qa".into()),
                path: db::AssetPath::new("Documents/QA.asset").unwrap(),
                display_name: "QA".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "qa".into(),
                revision: 0,
                dirty: true,
                bytes: b"old".to_vec().into(),
            },
        );
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        let cid = ids.generate();
        let cursor = session.edit_cursor();
        let request = ProjectSessionEditRequest {
            expected: cursor,
            command: ProjectCommandRequest {
                command_id: cid,
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "receipt unit".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::Undo,
            },
        };
        let result = ProjectSessionEditResult {
            command_id: cid,
            status: ProjectSessionEditStatus::AcceptedInSession,
            published_revision: session.revision(),
            from: cursor,
            to: cursor,
            changes: vec![
                ProjectChange::WorkingCopyChanged { asset, dirty: true },
                ProjectChange::EntrypointChanged {
                    role: "界".repeat(30_000),
                    before: None,
                    after: None,
                },
            ],
            history: ProjectHistoryState::default(),
            diagnostics: vec![],
        };
        let old_root = session.state.working_copies[&asset].bytes.root_identity();
        session.freeze_session_delivery_reference(&result);
        session.state.working_copies.get_mut(&asset).unwrap().bytes =
            b"late new root".to_vec().into();
        session
            .edit_receipts
            .insert(cid, (request, result.clone(), None));
        let receipt = session.compact_session_edit_result(result.clone());
        assert!(
            serde_json::to_vec(&receipt).unwrap().len() <= PROJECT_SESSION_INLINE_RECEIPT_BYTES
        );
        let ProjectSessionChangeDelivery::Reference { reference } = receipt.changes else {
            panic!("oversized result must have exact reference")
        };
        let page = session
            .session_edit_change_page(&principal, &reference, 0, 4096, 1024 * 1024)
            .unwrap();
        assert_eq!(
            page.roots[0].root, old_root,
            "late read must retain accepted root metadata"
        );
        assert_ne!(
            page.roots[0].root,
            session.state.working_copies[&asset].bytes.root_identity()
        );
        let mut bytes = vec![];
        let mut offset = 0;
        loop {
            let page = session
                .session_edit_result_byte_page(&principal, &reference, offset, 997, 8192)
                .unwrap();
            assert_eq!(page.offset, offset);
            assert!(serde_json::to_vec(&page).unwrap().len() <= 8192);
            bytes.extend(page.bytes);
            offset = page.next_offset;
            if page.complete {
                break;
            }
        }
        assert_eq!(bytes.len(), reference.result_bytes);
        assert_eq!(db::BlobId::for_bytes(&bytes), reference.result_digest);
        assert_eq!(
            serde_json::from_slice::<ProjectSessionEditResult>(&bytes).unwrap(),
            result
        );
        let mut forged = reference.clone();
        forged.command_id = ids.generate();
        assert!(
            session
                .session_edit_result_byte_page(&principal, &forged, 0, 997, 8192)
                .is_err()
        );
        forged = reference.clone();
        forged.digest = db::BlobId::for_bytes(b"wrong digest");
        assert!(
            session
                .session_edit_result_byte_page(&principal, &forged, 0, 997, 8192)
                .is_err()
        );
        assert!(
            session
                .session_edit_result_byte_page(
                    &principal,
                    &reference,
                    reference.result_bytes + 1,
                    997,
                    8192
                )
                .is_err()
        );
        assert!(
            session
                .session_edit_result_byte_page(&principal, &reference, 0, 997, 1)
                .is_err()
        );
        let other = cell_permission::PrincipalContext::new(ids.generate());
        assert!(
            session
                .session_edit_result_byte_page(&other, &reference, 0, 997, 8192)
                .is_err()
        );
        let mut large_result = result.clone();
        large_result.changes = vec![ProjectChange::WorkingCopyChanged { asset, dirty: true }];
        session.state.working_copies.get_mut(&asset).unwrap().bytes =
            ProjectDocumentBytes::from_working_state(Arc::new(BoundedUnmaterializedRoot));
        let weak_old = session.state.working_copies[&asset].bytes.downgrade();
        large_result.command_id = ids.generate();
        session.freeze_session_delivery_reference(&large_result);
        session
            .edit_receipt_order
            .push_back(large_result.command_id);
        session.state.working_copies.get_mut(&asset).unwrap().bytes =
            ProjectDocumentBytes::from_working_state(Arc::new(BoundedUnmaterializedRoot));
        large_result.command_id = ids.generate();
        session.freeze_session_delivery_reference(&large_result);
        session
            .edit_receipt_order
            .push_back(large_result.command_id);
        assert!(weak_old.upgrade().is_some());
        session.prune_retained_result_documents();
        assert!(
            weak_old.upgrade().is_none(),
            "logical 64MiB result-root cap must release an older strong root without encoding"
        );
        let mut small_result = result.clone();
        small_result.command_id = ids.generate();
        small_result.changes = vec![ProjectChange::WorkingCopyChanged { asset, dirty: true }];
        let mut small_request = session.edit_receipts[&cid].0.clone();
        small_request.command.command_id = small_result.command_id;
        session.freeze_session_delivery_reference(&small_result);
        session.edit_receipts.insert(
            small_result.command_id,
            (small_request, small_result.clone(), None),
        );
        assert!(matches!(
            session
                .compact_session_edit_result(small_result.clone())
                .changes,
            ProjectSessionChangeDelivery::Inline { .. }
        ));
        session.state.catalog.policies.remove(rule).unwrap();
        let denied = session.compact_session_edit_result(small_result.clone());
        assert_eq!(denied.status, small_result.status);
        assert_eq!(denied.from, small_result.from);
        assert_eq!(denied.to, small_result.to);
        assert_eq!(denied.history, small_result.history);
        assert!(denied.roots.is_empty());
        assert!(denied.diagnostics.is_empty());
        assert!(
            matches!(
                denied.changes,
                ProjectSessionChangeDelivery::Reference { .. }
            ),
            "revoked reads must preserve accepted header without exposing retained inline details"
        );
        assert!(
            session
                .session_edit_result_byte_page(&principal, &reference, 0, 997, 8192)
                .is_err()
        );
    });
}

struct BoundedUnmaterializedRoot;
impl crate::ProjectDomainWorkingState for BoundedUnmaterializedRoot {
    fn schema(&self) -> &str {
        "qa.bound.v1"
    }
    fn encoded_size_upper_bound(&self) -> usize {
        40 * 1024 * 1024
    }
    fn prepare_action(
        &self,
        _: db::AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, crate::ProjectCommandError> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, crate::ProjectCommandError> {
        Err(crate::ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "unused",
        ))
    }
    fn encode(&self) -> Vec<u8> {
        panic!("result root bookkeeping must not encode a body")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
