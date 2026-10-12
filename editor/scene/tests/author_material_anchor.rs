#![cfg(not(target_arch = "wasm32"))]
#[path = "support/material_proof_project.rs"]
mod support;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectSessionErrorCode as Code, ProjectSessionQueryPort};
use cell_storage::OperationContext;
use scene_editor::{AuthorMaterialAnchor, MaterialDefinitionEdit};
use support::*;

#[test]
fn real_core_anchor_ignores_bad_old_texture_and_retains_no_author_body_or_history() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let key = port.root_key().await;
        let before = port.core.borrow().state().clone();
        let history = port.history_state().unwrap();
        let anchor = AuthorMaterialAnchor::load(&port, key.clone(), OperationContext::default())
            .await
            .unwrap();
        assert_eq!(anchor.key(), &key);
        assert_eq!(anchor.material().textures.len(), 1);
        assert_eq!(port.payload_reads.get(), 0);
        assert_eq!(port.author_reads.get(), 2);
        let mut repaired = MaterialDefinitionEdit::from_material(anchor.material()).unwrap();
        repaired.textures.clear();
        repaired
            .validate_against_material(anchor.material())
            .unwrap();
        assert_eq!(port.core.borrow().state(), &before);
        assert_eq!(port.history_state().unwrap(), history);
        anchor
            .reauthorize(&port, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(port.payload_reads.get(), 0);
        port.use_denied.set(true);
        assert_eq!(
            anchor
                .reauthorize(&port, OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied
        );
    });
}

#[test]
fn anchor_rejects_forged_keys_cancel_budget_false_response_and_read_races() {
    pollster::block_on(async {
        let port = Port::new(false).await;
        let key = port.root_key().await;
        let bytes = port.core.borrow().state().working_copies[&port.root]
            .bytes
            .len() as u64;
        // Each individual root fits, but the smaller caller budget covers both reads together.
        assert_eq!(
            AuthorMaterialAnchor::load(
                &port,
                key.clone(),
                OperationContext::default().with_budget(bytes + bytes / 2)
            )
            .await
            .unwrap_err()
            .code(),
            Code::BudgetExceeded
        );
        AuthorMaterialAnchor::load(
            &port,
            key.clone(),
            OperationContext::default().with_budget(bytes * 2),
        )
        .await
        .unwrap();
        let mut ids = SequenceIdGenerator::new(182771);
        for case in 0..7 {
            let mut wrong = key.clone();
            match case {
                0 => wrong.project = ids.generate(),
                1 => wrong.asset = ids.generate(),
                2 => wrong.author_revision += 1,
                3 => wrong.author_fingerprint = db::BlobId::for_bytes(b"forged"),
                4 => wrong.dirty = !wrong.dirty,
                5 => wrong.saved_revision = Some(ids.generate()),
                _ => wrong.author_cursor.as_mut().unwrap().seq += 1,
            };
            assert!(
                AuthorMaterialAnchor::load(&port, wrong, OperationContext::default())
                    .await
                    .is_err(),
                "case{case}"
            );
        }
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            AuthorMaterialAnchor::load(&port, key.clone(), cancelled)
                .await
                .unwrap_err()
                .code(),
            Code::Cancelled
        );
        assert_eq!(
            AuthorMaterialAnchor::load(
                &port,
                key.clone(),
                OperationContext::default().with_budget(1)
            )
            .await
            .unwrap_err()
            .code(),
            Code::BudgetExceeded
        );
        port.corrupt_response.set(true);
        assert!(
            AuthorMaterialAnchor::load(&port, key.clone(), OperationContext::default())
                .await
                .is_err()
        );
        port.corrupt_response.set(false);
        port.deny_after_read.set(true);
        assert_eq!(
            AuthorMaterialAnchor::load(&port, key.clone(), OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied
        );
        port.use_denied.set(false);
        port.change_after_read.set(true);
        assert_eq!(
            AuthorMaterialAnchor::load(&port, key, OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            Code::RevisionConflict
        );
        assert!(port.core.borrow().state().working_copies[&port.root].dirty);
    });
}
