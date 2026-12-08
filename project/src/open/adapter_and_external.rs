//! `DesktopProjectSession` 的领域适配器端口、外部变更监听端口与错误映射。

use super::*;

impl ProjectSessionAdapterPort for DesktopProjectSession {
    fn configure_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.resource
            .lock()
            .map_err(|_| {
                desktop_port_error(
                    "configure domain adapter",
                    DesktopProjectCommandError::Poisoned,
                )
            })?
            .configure_domain_adapter(adapter)
            .map_err(|e| {
                ProjectSessionPortError::from_command("configure domain adapter", e.code, e.message)
            })
    }
    fn register_entrypoint_policy(
        &self,
        policy: crate::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        self.resource
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "register entrypoint policy",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "register entrypoint policy",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?
            .register_entrypoint_policy(policy)
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "register entrypoint policy",
                    error.code,
                    error.message,
                )
            })
    }

    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.resource
            .lock()
            .map(|resource| resource.domain_adapter_names())
            .map_err(|_| {
                ProjectSessionPortError::new(
                    crate::ProjectSessionErrorCode::FaultedSession,
                    "list adapter domains",
                    "resource session poisoned",
                )
            })
    }

    fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        DesktopProjectSession::register_domain_adapter(self, adapter)
            .map_err(|error| desktop_port_error("register adapter", error))
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(DesktopProjectSession::registered_domain_adapter_count(self))
    }
}


impl ProjectSessionExternalPort for DesktopProjectSession {
    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        DesktopProjectSession::poll_external_changes(self)
            .map(|state| match state {
                ProjectExternalChangeState::Unchanged => ProjectSessionExternalState::Unchanged,
                ProjectExternalChangeState::ReloadAvailable { paths } => {
                    ProjectSessionExternalState::ReloadAvailable {
                        paths: paths.into_iter().map(|path| path.to_string()).collect(),
                    }
                }
                ProjectExternalChangeState::Conflict { paths } => {
                    ProjectSessionExternalState::Conflict {
                        paths: paths.into_iter().map(|path| path.to_string()).collect(),
                    }
                }
            })
            .map_err(|error| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "poll external changes",
                    error.to_string(),
                )
            })
    }

    fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, crate::ExternalChangePlan> {
        Box::pin(async move {
            DesktopProjectSession::prepare_external_changes(self)
                .map_err(|error| desktop_port_error("prepare external changes", error))
        })
    }
    fn apply_external_changes(
        &self,
        plan: crate::ExternalChangePlan,
        resolutions: std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::apply_external_changes(self, plan, &resolutions)
                .map_err(|error| desktop_port_error("apply external changes", error))
        })
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            DesktopProjectSession::reload_external_changes(self)
                .map_err(|error| desktop_port_error("reload external changes", error))
        })
    }

    fn recover_failed_publication_and_reset_history(
        &self,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            if self.access_mode == ProjectAccessMode::ReadOnly {
                return Err(desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::ReadOnly,
                ));
            }
            if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
                Ok(held) => held.health_error(),
                Err(_) => Some("writer lease poisoned".into()),
            }) {
                return Err(desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::LeaseUnhealthy(message),
                ));
            }
            let mut resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "recover failed publication and reset history",
                    "another operation owns the original writer",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            // Acquire every fallible guard before recovery can install state or
            // reset history. A watcher-lock error must not disguise known success.
            let mut external = self.external.lock().map_err(|_| {
                desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            pollster::block_on(
                resource.recover_failed_publication_and_reset_history(expected_revision),
            )
            .map_err(|e| {
                desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::ResourceSession(e),
                )
            })?;
            external.acknowledge(
                resource
                    .last_publication()
                    .expect("validated recovered publication"),
            );
            Ok(())
        })
    }
}

pub(super) fn desktop_port_error(
    operation: &'static str,
    error: DesktopProjectCommandError,
) -> ProjectSessionPortError {
    match error {
        DesktopProjectCommandError::LeaseUnhealthy(message) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::FaultedSession,
            operation,
            message,
        ),
        DesktopProjectCommandError::ReadOnly => ProjectSessionPortError::new(
            ProjectSessionErrorCode::ReadOnly,
            operation,
            "project session is read-only",
        ),
        DesktopProjectCommandError::Poisoned => ProjectSessionPortError::new(
            ProjectSessionErrorCode::Internal,
            operation,
            "project session state lock is poisoned",
        ),
        DesktopProjectCommandError::Command(error) => {
            ProjectSessionPortError::from_command(operation, error.code, error.message)
        }
        DesktopProjectCommandError::External(error) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::StorageUnavailable,
            operation,
            error.to_string(),
        ),
        DesktopProjectCommandError::ExternalChangesPending(state) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::ExternalConflict,
            operation,
            format!("external project changes require resolution: {state:?}"),
        ),
        DesktopProjectCommandError::ResourceSession(error) => {
            let code = match &error {
                ProjectResourceSessionError::Command(error)
                | ProjectResourceSessionError::CreationPublication { error, .. } => {
                    return ProjectSessionPortError::from_command(
                        operation,
                        error.code,
                        error.message.clone(),
                    );
                }
                ProjectResourceSessionError::Storage(error)
                | ProjectResourceSessionError::Commit(crate::ProjectCommitError::Storage(error)) => {
                    return crate::session_port::storage_port_error(operation, error);
                }
                ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::BudgetExceeded
                    | crate::ProjectReadAdmissionError::Overflow,
                )) => ProjectSessionErrorCode::BudgetExceeded,
                ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::Unavailable,
                )) => ProjectSessionErrorCode::Unsupported,
                ProjectResourceSessionError::DirtyExternalReload => {
                    ProjectSessionErrorCode::ExternalConflict
                }
                ProjectResourceSessionError::UnsupportedSchema { .. }
                | ProjectResourceSessionError::AtomicReplaceRequired => {
                    ProjectSessionErrorCode::Unsupported
                }
                ProjectResourceSessionError::Commit(_)
                | ProjectResourceSessionError::Json(_)
                | ProjectResourceSessionError::Operation(_) => ProjectSessionErrorCode::Internal,
            };
            ProjectSessionPortError::new(code, operation, error.to_string())
        }
    }
}

