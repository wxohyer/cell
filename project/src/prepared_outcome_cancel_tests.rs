use super::*;
use cell_storage::{
    ByteRange, StorageCapabilities, StorageFuture, StorageMetadata, StorageMutation,
};
use std::future::{Future, pending};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::task::{Context, Poll, Waker};

#[derive(Default)]
struct PauseArchiveRead {
    inner: CrashStorage,
    pause: AtomicBool,
    hits: AtomicUsize,
}
impl AsyncStorage for PauseArchiveRead {
    fn capabilities_async(&self, s: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.inner.capabilities_async(s)
    }
    fn read_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if self.pause.load(Ordering::SeqCst)
                && p.path().starts_with(".cell/publication/archive/")
                && self.inner.metadata(p).is_ok()
            {
                self.hits.fetch_add(1, Ordering::SeqCst);
                pending::<()>().await;
            }
            self.inner.read_async(p, c).await
        })
    }
    fn read_range_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        r: ByteRange,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.inner.read_range_async(p, r, c)
    }
    fn write_atomic_async<'a>(
        &'a self,
        p: &'a VirtualPath,
        b: &'a [u8],
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.write_atomic_async(p, b, c)
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        m: &'a [StorageMutation],
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.apply_batch_atomic_async(m, c)
    }
    fn metadata_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.inner.metadata_async(p)
    }
    fn list_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.inner.list_async(p)
    }
    fn copy_async<'a>(
        &'a self,
        s: &'a VirtualPath,
        d: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.copy_async(s, d, c)
    }
    fn move_path_async<'a>(
        &'a self,
        s: &'a VirtualPath,
        d: &'a VirtualPath,
        c: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.move_path_async(s, d, c)
    }
    fn remove_async<'a>(&'a self, p: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.inner.remove_async(p)
    }
    fn flush_async(&self, s: StorageScheme) -> StorageFuture<'_, ()> {
        self.inner.flush_async(s)
    }
}

#[test]
fn drop_pending_optional_proof_preserves_original_authority_history_and_unknown_then_recovers_once()
{
    pollster::block_on(async {
        let mut selected = None;
        for boundary in 1..=55 {
            let (mut session, principal, mut ids) = fixture_with_storage(
                PauseArchiveRead::default(),
                3_700_000 + boundary as u128 * 1000,
            )
            .await;
            let earlier = session
                .prepare_command(&request(
                    &session,
                    &principal,
                    &mut ids,
                    "Earlier accepted author change",
                ))
                .await
                .unwrap();
            assert_eq!(
                session.apply_prepared(earlier).await.status,
                ProjectCommandStatus::Applied
            );
            assert!(session.history_state().can_undo);
            let plan = session
                .prepare_command(&request(
                    &session,
                    &principal,
                    &mut ids,
                    "Interrupted later command",
                ))
                .await
                .unwrap();
            let ticket = plan.outcome_ticket();
            let original = plan.head.clone();
            session.storage.inner.writes.store(0, Ordering::SeqCst);
            session
                .storage
                .inner
                .fail_at
                .store(boundary, Ordering::SeqCst);
            let result = session.apply_prepared(plan).await;
            session.storage.inner.fail_at.store(0, Ordering::SeqCst);
            if result.status == ProjectCommandStatus::Applied || !session.recovery_required() {
                continue;
            }
            let publisher = crate::publication::ProjectPublisher::new(
                crate::staging::BorrowedStorage(&session.storage),
            );
            if publisher.head().await.unwrap().as_ref() != Some(&original)
                || publisher.load_state().await.is_ok()
            {
                continue;
            }
            assert!(
                session
                    .prepared_outcomes
                    .receipts
                    .iter()
                    .any(|r| r.ticket.same_preparation(&ticket) && r.incomplete_commit.is_some())
            );
            selected = Some((session, principal, ticket));
            break;
        }
        let (mut session, principal, ticket) =
            selected.expect("real Applying-before-HEAD boundary");
        let before = session.state.clone();
        let before_revision = session.revision();
        let before_history = session.history_state();
        session.storage.pause.store(true, Ordering::SeqCst);
        let mut recovery =
            Box::pin(session.recover_failed_publication_and_reset_history(before_revision));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(recovery.as_mut().poll(&mut cx), Poll::Pending));
        drop(recovery);
        assert!(
            session.storage.hits.load(Ordering::SeqCst) > 0,
            "future must pause at optional archived proof"
        );
        assert_eq!(session.state, before);
        assert_eq!(session.revision(), before_revision);
        assert_eq!(session.history_state(), before_history);
        assert!(session.recovery_required());
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        session.storage.pause.store(false, Ordering::SeqCst);
        session
            .recover_failed_publication_and_reset_history(before_revision)
            .await
            .unwrap();
        assert_eq!(session.revision().value(), before_revision.value() + 1);
        assert!(!session.recovery_required());
        assert!(!session.history_state().can_undo);
        assert_eq!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied {
                revision: session.revision()
            }
        );
        let state = session.state.clone();
        let writes = session.storage.inner.writes.load(Ordering::SeqCst);
        assert!(
            session
                .recover_failed_publication_and_reset_history(session.revision())
                .await
                .is_err()
        );
        assert_eq!(session.state, state);
        assert_eq!(session.storage.inner.writes.load(Ordering::SeqCst), writes);
    });
}
