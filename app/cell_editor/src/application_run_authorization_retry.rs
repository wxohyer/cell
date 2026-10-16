//! One paced, cancellable read waiter for an already running builtin call.
//! A completion only wakes the original Host lane; it never grants permission.
use blueprint::RunId;
use cell_project::task_host::{ProjectTaskHost, ProjectTaskHostError};
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionHandle,
    ProjectSessionPortError as Error,
};
use cell_storage::{CancellationToken, OperationContext};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetryKey {
    pub run: RunId,
    pub session_generation: u64,
}
#[derive(Default)]
pub(crate) struct AuthorizationRetry {
    tasks: ProjectTaskHost<RetryKey>,
    requested: Option<RetryKey>,
    cancellation: Option<(RetryKey, CancellationToken)>,
}
impl AuthorizationRetry {
    pub(crate) fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(crate) fn request(
        &mut self,
        key: RetryKey,
        session: ProjectSessionHandle,
        project: db::ProjectId,
        revision: ProjectRevision,
        assets: Vec<db::AssetId>,
    ) -> Result<(), ProjectTaskHostError> {
        // At most one worker/result slot. A newer explicit request may wait on
        // an older cancelled read's completion, but a late receipt cannot
        // invent a request for a new Run.
        self.requested = Some(key);
        if self.tasks.is_pending() {
            return Ok(());
        }
        let context = OperationContext::default();
        self.cancellation = Some((key, context.cancellation.clone()));
        self.tasks.dispatch(move || async move {
            // The foreground has already observed a typed unavailable/raced
            // read. Continue its retry on the worker with the existing minimum
            // 16ms backoff, including when that read becomes available before
            // the worker starts. No sleep or promise wait runs on Native UI.
            let mut first = true;
            let _ = cell_project::retry_immutable_session_read(
                &context,
                "wait for live runtime authorization",
                || {
                    let result = if std::mem::take(&mut first) {
                        Err(Error::new(
                            Code::Busy,
                            "wait for live runtime authorization",
                            "foreground authorization read is temporarily unavailable",
                        ))
                    } else {
                        session
                            .author_cursor()
                            .and_then(|_| session.authorize_asset_views(project, &assets, revision))
                    };
                    async move { result }
                },
            )
            .await;
            key
        })?;
        Ok(())
    }
    pub(crate) fn poll(&mut self) -> Option<(RetryKey, Result<(), ProjectTaskHostError>)> {
        let completed = self.tasks.poll()?;
        let active = self.cancellation.take();
        let requested = self.requested.take();
        match (completed, requested) {
            (Ok(_), Some(key)) => Some((key, Ok(()))),
            (Err(error), Some(key)) if active.is_some_and(|(active, _)| active == key) => {
                Some((key, Err(error)))
            }
            (Err(_), Some(key)) => Some((key, Ok(()))),
            (_, None) => None,
        }
    }
    pub(crate) fn clear(&mut self) {
        self.requested = None;
        if let Some((_, token)) = self.cancellation.take() {
            token.cancel();
        }
    }
}
impl Drop for AuthorizationRetry {
    fn drop(&mut self) {
        self.clear();
    }
}
