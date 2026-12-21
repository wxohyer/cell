//! Cancellation ownership for disposable reads only. TaskHost/pending keys still own admission
//! until the completion is drained; cancelling this control never releases a task slot.
use cell_storage::{CancellationToken, OperationContext, OperationPriority};

#[derive(Default)]
pub(super) struct ReadTaskControl {
    token: Option<CancellationToken>,
}
impl ReadTaskControl {
    pub fn begin(&mut self, priority: OperationPriority) -> OperationContext {
        assert!(
            self.token.is_none(),
            "read receipt must be consumed before replacing its token"
        );
        let context = OperationContext::default().with_priority(priority);
        self.token = Some(context.cancellation.clone());
        context
    }
    /// Reattach a progressive generation token after the previous batch receipt was drained.
    pub fn attach(&mut self, context: OperationContext) -> OperationContext {
        assert!(
            self.token.is_none(),
            "read receipt must be consumed before reattaching"
        );
        self.token = Some(context.cancellation.clone());
        context
    }
    pub fn cancel(&self) {
        if let Some(token) = &self.token {
            token.cancel();
        }
    }
    pub fn finish(&mut self) -> bool {
        self.token.take().is_some_and(|token| token.is_cancelled())
    }
    pub fn is_cancelled(&self) -> bool {
        self.token.as_ref().is_some_and(|t| t.is_cancelled())
    }
    #[cfg(test)]
    pub fn token(&self) -> Option<CancellationToken> {
        self.token.clone()
    }
}
impl Drop for ReadTaskControl {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(super) fn checkpoint(
    context: &OperationContext,
) -> Result<(), cell_project::ProjectSessionPortError> {
    context.check(0).map_err(|error| {
        cell_project::ProjectSessionPortError::new(
            cell_project::ProjectSessionErrorCode::Cancelled,
            "preview read",
            error.to_string(),
        )
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadLane {
    Model,
    Recipe,
    AuthorMaterial,
    DraftMaterial,
    Material,
    Image,
    Thumbnail,
}

pub(super) struct CancelledReadDrain {
    pub drained: bool,
    pub pixels: Option<super::PreviewPixelsChange>,
}

impl CancelledReadDrain {
    fn from_lanes(other: bool, images: bool, thumbnails: bool) -> Self {
        Self {
            drained: other || images || thumbnails,
            pixels: if other {
                None
            } else if images {
                Some(super::PreviewPixelsChange::Images)
            } else if thumbnails {
                Some(super::PreviewPixelsChange::Thumbnails)
            } else {
                None
            },
        }
    }
}
impl super::ProjectController {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn advance_external_catalog_for_pixel_read_for_test(&self) {
        let session = self.session.as_ref().unwrap();
        let result = pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateFolder {
                parent: cell_project::ProjectEntryRef::Project {
                    id: self.current_project_id().unwrap(),
                },
                name: "External actor during cancelled read".into(),
            },
            "external catalog actor".into(),
        ))
        .unwrap();
        assert_eq!(
            result.status,
            cell_project::ProjectCommandStatus::AcceptedInSession
        );
    }

    #[cfg(test)]
    pub(crate) fn image_read_revisions_for_test(
        &self,
    ) -> (
        Option<cell_project::ProjectRevision>,
        Option<cell_project::ProjectRevision>,
    ) {
        (
            self.document_revision,
            self.previews.images.qualified_scope().map(|scope| scope.revision),
        )
    }

    #[cfg(test)]
    pub(crate) fn observe_actual_pixel_read_for_test(
        &self,
        thumbnail: bool,
    ) -> std::sync::mpsc::Receiver<()> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let wake = std::sync::Arc::new(move || {
            let _ = sender.send(());
        });
        if thumbnail {
            self.previews.asset_thumbnails.set_host_waker(wake);
        } else {
            self.previews.images.set_host_waker(wake);
        }
        receiver
    }

    #[cfg(test)]
    pub(crate) fn cancel_actual_pixel_read_for_test(&self, thumbnail: bool) {
        if thumbnail {
            assert!(
                self.previews.asset_thumbnails.read_in_flight(),
                "actual thumbnail read must be dispatched before cancellation"
            );
            self.previews.asset_thumbnails.cancel_read();
        } else {
            assert!(
                self.previews.images.read_in_flight(),
                "actual image read must be dispatched before cancellation"
            );
            self.previews.images.cancel_read();
        }
    }

    pub(super) fn author_read_requested(&self) -> bool {
        self.material_author_read_requested()
            || self.render_recipe_author_read_requested()
            || self.scene.refresh_requested
            || self.ui_refresh_needed()
            || self.blueprint_refresh_needed()
    }
    pub(super) fn background_read_in_flight(&self) -> bool {
        // Recovery freezes/acks the same resource Session as author observations.
        // Wait for actual exact-source work, not a dirty state or future timer,
        // before spending the existing cursor-read retry budget.
        #[cfg(feature = "pathtrace")]
        if self.previews.model_traces.read_in_flight() {
            return true;
        }
        self.authoring.blueprint_capabilities.worker_pending()
            || self.authoring.asset_creation.worker_pending()
            || self.previews.model_previews.read_in_flight()
            || self.previews.author_material_previews.read_in_flight()
            || self.previews.material_draft_previews.read_in_flight()
            || self.previews.material_previews.read_in_flight()
            || self.previews.images.read_in_flight()
            || self.previews.asset_thumbnails.read_in_flight()
            || self.previews.recipe_previews.read_in_flight()
    }
    pub(super) fn cancel_background_reads(&self) {
        #[cfg(feature = "pathtrace")]
        self.previews.recipe_traces.cancel_work();
        #[cfg(feature = "pathtrace")]
        self.previews.model_traces.cancel_work();
        self.previews.model_previews.cancel_read();
        self.previews.recipe_previews.cancel_read();
        self.previews.author_material_previews.cancel_read();
        self.previews.material_draft_previews.cancel_read();
        self.previews.material_previews.cancel_read();
        self.previews.images.cancel_read();
        self.previews.asset_thumbnails.cancel_read();
    }
    /// Queries may run after their own worker completes, even while the completion's key
    /// remains held against duplicate dispatch (notably Image). Other lanes remain excluded.
    pub(super) fn read_metadata_admitted(&self, lane: ReadLane) -> bool {
        if self.authoring.blueprint_capabilities.worker_pending() || self.authoring.asset_creation.worker_pending() {
            return false;
        }
        if self.has_pending_operation()
            || self.material_author_read_requested()
            || self.render_recipe_author_read_requested()
        {
            return false;
        }
        #[cfg(feature = "pathtrace")]
        if self.previews.model_traces.read_in_flight() {
            return false;
        }
        let others = (lane == ReadLane::DraftMaterial
            || !self.previews.material_draft_previews.read_in_flight())
            && (lane == ReadLane::Recipe || !self.previews.recipe_previews.read_in_flight())
            && (lane == ReadLane::Model || !self.previews.model_previews.read_in_flight())
            && (lane == ReadLane::AuthorMaterial
                || !self.previews.author_material_previews.read_in_flight())
            && (lane == ReadLane::Material || !self.previews.material_previews.read_in_flight())
            && (lane == ReadLane::Image || !self.previews.images.read_in_flight())
            && (lane == ReadLane::Thumbnail || !self.previews.asset_thumbnails.read_in_flight());
        let own = match lane {
            ReadLane::Model => self.previews.model_previews.worker_pending(),
            ReadLane::Recipe => self.previews.recipe_previews.worker_pending(),
            ReadLane::AuthorMaterial => self.previews.author_material_previews.worker_pending(),
            ReadLane::DraftMaterial => self.previews.material_draft_previews.worker_pending(),
            ReadLane::Material => self.previews.material_previews.worker_pending(),
            ReadLane::Image => self.previews.images.worker_pending(),
            ReadLane::Thumbnail => self.previews.asset_thumbnails.worker_pending(),
        };
        let priority = match lane {
            ReadLane::Model => true,
            ReadLane::Recipe => !self.previews.model_previews.is_pending(),
            ReadLane::DraftMaterial => {
                !self.previews.model_previews.is_pending() && !self.previews.recipe_previews.is_pending()
            }
            ReadLane::AuthorMaterial => {
                !self.previews.model_previews.is_pending()
                    && !self.previews.recipe_previews.is_pending()
                    && !self.previews.material_draft_previews.is_pending()
            }
            ReadLane::Material => {
                !self.previews.model_previews.is_pending()
                    && !self.previews.recipe_previews.is_pending()
                    && !self.previews.author_material_previews.is_pending()
                    && !self.previews.material_draft_previews.is_pending()
            }
            ReadLane::Image => {
                !self.previews.model_previews.is_pending()
                    && !self.previews.recipe_previews.is_pending()
                    && !self.previews.author_material_previews.is_pending()
                    && !self.previews.material_draft_previews.is_pending()
                    && !self.previews.material_previews.is_pending()
            }
            ReadLane::Thumbnail => {
                !self.previews.model_previews.is_pending()
                    && !self.previews.recipe_previews.is_pending()
                    && !self.previews.author_material_previews.is_pending()
                    && !self.previews.material_draft_previews.is_pending()
                    && !self.previews.material_previews.is_pending()
                    && !self.previews.images.is_pending()
            }
        };
        others && !own && priority
    }
    /// Pure cancellation/drain. Never query metadata, start another task, or touch root writes.
    pub(super) fn schedule_read_priority(&mut self) -> CancelledReadDrain {
        if self.has_pending_operation()
            || self.material_author_read_requested()
            || self.render_recipe_author_read_requested()
        {
            self.cancel_background_reads();
        } else if self.previews.model_previews.is_pending() {
            self.previews.material_draft_previews.cancel_read();
            self.previews.recipe_previews.cancel_read();
            self.previews.author_material_previews.cancel_read();
            self.previews.material_previews.cancel_read();
            self.previews.images.cancel_read();
            self.previews.asset_thumbnails.cancel_read();
        } else if self.previews.recipe_previews.is_pending() {
            self.previews.material_draft_previews.cancel_read();
            self.previews.author_material_previews.cancel_read();
            self.previews.material_previews.cancel_read();
            self.previews.images.cancel_read();
            self.previews.asset_thumbnails.cancel_read();
        } else if self.previews.material_draft_previews.is_pending() {
            self.previews.author_material_previews.cancel_read();
            self.previews.material_previews.cancel_read();
            self.previews.images.cancel_read();
            self.previews.asset_thumbnails.cancel_read();
        } else if self.previews.author_material_previews.is_pending() {
            self.previews.material_previews.cancel_read();
            self.previews.images.cancel_read();
            self.previews.asset_thumbnails.cancel_read();
        } else if self.previews.material_previews.is_pending() {
            self.previews.images.cancel_read();
            self.previews.asset_thumbnails.cancel_read();
        } else if self.previews.images.is_pending() {
            self.previews.asset_thumbnails.cancel_read();
        }
        // A mixed read batch keeps the full projection even when a slower
        // non-pixel cancellation has not reached its receipt yet.
        let mixed = self.previews.model_previews.read_in_flight()
            || self.previews.recipe_previews.read_in_flight()
            || self.previews.author_material_previews.read_in_flight()
            || self.previews.material_previews.read_in_flight()
            || self.previews.material_draft_previews.read_in_flight();
        let a = self.previews.model_previews.drain_cancelled_read();
        let b = self.previews.material_previews.drain_cancelled_read();
        let c = self.previews.images.drain_cancelled_read();
        let d = self.previews.asset_thumbnails.drain_cancelled_read();
        let e = self.previews.recipe_previews.drain_cancelled_read();
        let f = self.previews.author_material_previews.drain_cancelled_read();
        let g = self.previews.material_draft_previews.drain_cancelled_read();
        let mut drain = CancelledReadDrain::from_lanes(a || b || e || f || g, c, d);
        if mixed {
            drain.pixels = None;
        }
        drain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_read_classification_keeps_mixed_lanes_full_and_images_cover_both_pixel_consumers()
    {
        use super::super::PreviewPixelsChange::{Images, Thumbnails};
        for (other, images, thumbnails, expected) in [
            (false, false, false, None),
            (false, true, false, Some(Images)),
            (false, false, true, Some(Thumbnails)),
            (false, true, true, Some(Images)),
            (true, false, false, None),
            (true, true, false, None),
            (true, false, true, None),
            (true, true, true, None),
        ] {
            let drain = CancelledReadDrain::from_lanes(other, images, thumbnails);
            assert_eq!(drain.drained, other || images || thumbnails);
            assert_eq!(drain.pixels, expected);
        }
    }

    #[test]
    fn cancelled_read_keeps_control_until_receipt_and_next_read_gets_a_fresh_token() {
        let mut read = ReadTaskControl::default();
        let context = read.begin(OperationPriority::High);
        let limited = context.clone().with_budget(10);
        read.cancel();
        assert!(read.token().is_some());
        assert!(matches!(
            limited.check(0),
            Err(cell_storage::StorageError::Cancelled)
        ));
        assert!(read.finish());
        let next = read.begin(OperationPriority::Low);
        assert!(next.check(0).is_ok());
        assert_eq!(next.priority, OperationPriority::Low);
        assert!(!read.finish());
    }
    #[test]
    fn dropping_read_owner_cancels_the_disposable_worker() {
        let context = {
            let mut read = ReadTaskControl::default();
            read.begin(OperationPriority::Normal)
        };
        assert!(context.cancellation.is_cancelled());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) mod test_support {
    use cell_project::*;
    use cell_storage::OperationContext;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    /// A real authorized port with one deterministic cancellation point after the first blob.
    pub struct CancelAfterBlob {
        pub inner: ProjectSessionHandle,
        pub reads: Arc<AtomicUsize>,
    }
    impl ProjectSessionQueryPort for CancelAfterBlob {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            self.inner.current_explorer_snapshot()
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn read_author_document(
            &self,
            request: ProjectAuthorDocumentRequest,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
            self.inner.read_author_document(request, context)
        }
        fn read_resource_blob(
            &self,
            request: ProjectResourceBlobRequest,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
            Box::pin(async move {
                let result = self
                    .inner
                    .read_resource_blob(request, context.clone())
                    .await;
                if result.is_ok() && self.reads.fetch_add(1, Ordering::SeqCst) == 0 {
                    context.cancellation.cancel();
                }
                result
            })
        }
    }
    impl ProjectSessionAdapterPort for CancelAfterBlob {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for CancelAfterBlob {
        fn execute_command<'a>(
            &'a self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ReadOnly,
                    "probe",
                    "read-only cancellation probe",
                ))
            })
        }
    }
    impl ProjectSessionExternalPort for CancelAfterBlob {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ReadOnly,
                    "probe",
                    "read-only cancellation probe",
                ))
            })
        }
    }
}
