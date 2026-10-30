//! 正式Full资源准备：未ACK Delta谱系、Archive及外来完成仍走真实来源/材料门。
use super::*;
use crate::reference_format as refs;
use cell_storage::{OperationContext, Storage};

async fn author_bytes(f: &Fixture) -> Vec<u8> {
    f.author(f.a)
        .await
        .bytes
        .materialize(MAX as usize)
        .unwrap()
        .to_vec()
}
fn initial_image_ref(f: &Fixture, owner: AssetId) -> refs::ObjectRef {
    let runtime = f.session.reference.as_ref().unwrap();
    let image = runtime.owners[&owner].image;
    runtime
        .images
        .get(&image.to_string(), &mut refs::Budget::cold())
        .unwrap()
        .unwrap()
        .clone()
}

#[test]
fn warm_full_uses_actual_unacked_delta_paths_without_early_head_ack_and_cold_reopens() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let head = f.session.reference.as_ref().unwrap().head.bytes.clone();
        let typed = f.request(f.a, 1).await;
        f.accept(&typed).await;
        let full = full_request(&f, 2).await;
        f.accept(&full).await;
        assert_eq!(
            f.session.reference.as_ref().unwrap().head.bytes,
            head,
            "source path reads must not ACK or publish the pending prefix"
        );
        assert_eq!(f.session.history_state().undo_len, 2);
        f.session.flush_recovery().await.unwrap();
        assert!(matches!(
            persisted_effect(&f).await,
            refs::Effect::DomainFull { .. }
        ));
        let expected = author_bytes(&f).await;
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(FullAdapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            cold.read_domain_document(&f.principal, f.a)
                .await
                .unwrap()
                .bytes
                .materialize(MAX as usize)
                .unwrap(),
            expected
        );
        assert_eq!(cold.history_state(), f.session.history_state());
        f.assert_b_unchanged().await;
    });
}

#[test]
fn warm_full_missing_real_delta_base_image_cannot_be_repaired_from_the_ram_author() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let base = initial_image_ref(&f, f.a);
        let typed = f.request(f.a, 1).await;
        f.accept(&typed).await;
        f.session.flush_recovery().await.unwrap();
        let before = (
            author_bytes(&f).await,
            f.session.edit_cursor(),
            f.session.history_state(),
        );
        let history = f.session.history.clone();
        let path = crate::publication::resource_object_path(base.digest).unwrap();
        let original = f
            .session
            .storage
            .read(&path, &OperationContext::default())
            .unwrap();
        f.session.storage.remove(&path).unwrap();
        let full = full_request(&f, 2).await;
        let result = f.session.accept_in_session(&full).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Rejected,
            "{result:?}"
        );
        assert_eq!(
            (
                author_bytes(&f).await,
                f.session.edit_cursor(),
                f.session.history_state()
            ),
            before
        );
        assert!(f.session.history.shares_root_with(&history));
        assert!(
            !f.session
                .accepted_edit_ids
                .contains(&full.command.command_id)
        );
        f.session
            .storage
            .write_atomic(&path, &original, &OperationContext::default())
            .unwrap();
        let retry_with_new_id = full_request(&f, 2).await;
        f.accept(&retry_with_new_id).await;
        f.assert_b_unchanged().await;
    });
}

#[test]
fn warm_full_resolves_actual_archive_image_paths_and_rejects_missing_archived_material() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let archived = initial_image_ref(&f, f.b);
        let mut deletion = f.request(f.a, 1).await;
        deletion.command.command = ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: f.b }],
        };
        f.accept(&deletion).await;
        f.session.flush_recovery().await.unwrap();
        assert!(
            !f.session
                .reference
                .as_ref()
                .unwrap()
                .archive_value
                .entries
                .is_empty()
        );
        let before = (
            author_bytes(&f).await,
            f.session.edit_cursor(),
            f.session.history_state(),
        );
        let archive = f.session.reference.as_ref().unwrap().archive.clone();
        let path = crate::publication::resource_object_path(archived.digest).unwrap();
        let original = f
            .session
            .storage
            .read(&path, &OperationContext::default())
            .unwrap();
        f.session.storage.remove(&path).unwrap();
        let full = full_request(&f, 1).await;
        let result = f.session.accept_in_session(&full).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Rejected,
            "{result:?}"
        );
        assert_eq!(
            (
                author_bytes(&f).await,
                f.session.edit_cursor(),
                f.session.history_state()
            ),
            before
        );
        assert_eq!(f.session.reference.as_ref().unwrap().archive, archive);
        f.session
            .storage
            .write_atomic(&path, &original, &OperationContext::default())
            .unwrap();
        let full = full_request(&f, 1).await;
        f.accept(&full).await;
        assert_eq!(Body::checked(&author_bytes(&f).await).unwrap().value, 1);
        assert_eq!(f.session.reference.as_ref().unwrap().archive, archive);
    });
}

#[test]
fn warm_full_actual_source_paths_do_not_authorize_a_foreign_completed_prefix() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let other = full_fixture().await;
        let original = full_request(&other, 1).await;
        let completion = other
            .session
            .capture_reference_resource_task(&original)
            .unwrap()
            .run(&other.session.storage)
            .await;
        assert!(completion.result.is_ok());
        let before = (
            author_bytes(&f).await,
            f.session.edit_cursor(),
            f.session.history_state(),
        );
        assert!(f.session.continue_reference_resource(completion).is_err());
        assert_eq!(
            (
                author_bytes(&f).await,
                f.session.edit_cursor(),
                f.session.history_state()
            ),
            before
        );
    });
}
