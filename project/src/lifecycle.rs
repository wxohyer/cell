//! Host-bound commands for operations which precede a ProjectSession.
//! The Host supplies authority once. Requests cannot impersonate another principal.

use crate::{
    ProjectCommandId, ProjectCreateRequest, ProjectSessionHandle, ProjectStoreError,
    ProjectStoreErrorCode, ProjectStoreProvider, ProjectStoreRecord,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{
    AuthorizationRequest, Effect, PolicyRule, PolicySet, PrincipalContext, ScopePath,
    SubjectSelector,
};
use serde::{Deserialize, Serialize};

const CREATE: &str = "project.lifecycle.create";
const IMPORT: &str = "project.lifecycle.import";
const RECOVER_CREATION: &str = "project.lifecycle.recover_creation";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ProjectLifecycleCommand {
    Create(ProjectCreateRequest),
    CreateWithProfile {
        request: ProjectCreateRequest,
        profile: String,
    },
    Import(crate::ProjectImportRequest),
    RecoverCreation(crate::ProjectCreationRecoveryRequest),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectLifecycleRequest {
    /// Create/Import use correlation only. Recovery binds the original publication.
    pub command_id: ProjectCommandId,
    pub command: ProjectLifecycleCommand,
}
impl ProjectLifecycleRequest {
    /// 恢复绑定原durable publication CID；它不是旧Create仅作correlation的外层ID。
    pub fn recover_creation(request: crate::ProjectCreationRecoveryRequest) -> Self {
        Self {
            command_id: request.context.publication().publication(),
            command: ProjectLifecycleCommand::RecoverCreation(request),
        }
    }
    pub fn import(request: crate::ProjectImportRequest) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::Import(request),
        }
    }
    pub fn create_with_profile(request: ProjectCreateRequest, profile: String) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::CreateWithProfile { request, profile },
        }
    }
    pub fn create(request: ProjectCreateRequest) -> Self {
        Self {
            command_id: SystemIdGenerator.generate(),
            command: ProjectLifecycleCommand::Create(request),
        }
    }
}

pub enum ProjectLifecycleOutcome {
    Created(ProjectSessionHandle),
    CreatedNeedsOpen {
        record: ProjectStoreRecord,
        error: ProjectStoreError,
    },
    Rejected(ProjectStoreError),
    /// A provider without a conclusive publication receipt must not encourage a blind retry.
    Unknown(ProjectStoreError),
}
pub struct ProjectLifecycleResult {
    pub command_id: ProjectCommandId,
    pub outcome: ProjectLifecycleOutcome,
}
impl ProjectLifecycleResult {
    /// Convenience for existing Host tasks. Published/unknown results retain their explicit type.
    pub fn into_session(self) -> Result<ProjectSessionHandle, ProjectStoreError> {
        match self.outcome {
            ProjectLifecycleOutcome::Created(session) => Ok(session),
            ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
                Err(ProjectStoreError::PublishedNeedsOpen {
                    record,
                    error: Box::new(error),
                })
            }
            ProjectLifecycleOutcome::Rejected(error) => Err(error),
            ProjectLifecycleOutcome::Unknown(error) => {
                Err(ProjectStoreError::OutcomeUnknown(Box::new(error)))
            }
        }
    }
}

/// A narrow capability handed to GUI, CLI or an authenticated agent by its trusted Host.
/// Provider storage and no-overwrite publication remain the only creation implementation.
pub struct ProjectLifecycleCommands<'a> {
    provider: &'a dyn ProjectStoreProvider,
    principal: PrincipalContext,
    policies: PolicySet,
    scope: ScopePath,
}
impl<'a> ProjectLifecycleCommands<'a> {
    pub async fn create_empty_document_project(
        &self,
        request: ProjectCreateRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        self.create_empty_document_project_for_request(ProjectLifecycleRequest::create(request))
            .await
    }

    /// Preserve the original lifecycle command identity when publishing the
    /// project's initial checkpoint.
    pub async fn create_empty_document_project_for_request(
        &self,
        original: ProjectLifecycleRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let ProjectLifecycleCommand::Create(request) = original.command else {
            return Err(ProjectStoreError::Unsupported {
                operation: "create empty document project",
            });
        };
        self.create_document_project_for_command(
            request,
            crate::ProjectDocumentInitialState {
                main: None,
                assets: Vec::new(),
            },
            original.command_id,
        )
        .await
    }

    /// Create an independently versioned document project under the same
    /// trusted lifecycle capability used for ordinary project creation.
    pub async fn create_document_project(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        self.create_document_project_for_command(request, initial, SystemIdGenerator.generate())
            .await
    }

    async fn create_document_project_for_command(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
        command: ProjectCommandId,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "create document project";
        if !self.authorizes(CREATE) {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                "project creation is not authorized",
            ));
        }
        if request.name.trim().is_empty()
            || request.name.len() > 255
            || request.name.chars().any(char::is_control)
        {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                operation,
                "project name is empty, invalid or too long",
            ));
        }
        self.provider
            .create_document_project(request, initial, command)
            .await
    }

    pub async fn import_document_project_for_request(
        &self,
        original: ProjectLifecycleRequest,
    ) -> Result<crate::ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "import document project";
        let ProjectLifecycleCommand::Import(request) = original.command else {
            return Err(ProjectStoreError::Unsupported { operation });
        };
        if !self.authorizes(IMPORT) {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                "project import is not authorized",
            ));
        }
        if !self.provider.capabilities().create {
            return Err(ProjectStoreError::Unsupported { operation });
        }
        self.provider.import_document_project(request).await
    }

    fn authorizes(&self, capability: &str) -> bool {
        let capability = capability.parse().expect("static capability");
        self.policies
            .authorize(AuthorizationRequest::new(
                &self.principal,
                &capability,
                &self.scope,
            ))
            .is_allowed()
    }
    /// Construct only at a trusted composition boundary, never from request-supplied identity.
    pub fn new(
        provider: &'a dyn ProjectStoreProvider,
        principal: PrincipalContext,
        policies: PolicySet,
        scope: ScopePath,
    ) -> Self {
        Self {
            provider,
            principal,
            policies,
            scope,
        }
    }

    /// Local desktop/browser owner authority. This is not remote authentication.
    /// Remote Hosts must use `new` with their authenticated subject and policy.
    pub fn trusted_local(provider: &'a dyn ProjectStoreProvider) -> Self {
        let mut ids = SystemIdGenerator;
        let principal = PrincipalContext::new(ids.generate());
        let scope: ScopePath = "project-store/local".parse().expect("static scope");
        let mut policies = PolicySet::new();
        for operation in [CREATE, IMPORT, RECOVER_CREATION] {
            policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    operation.parse().expect("static capability"),
                    scope.clone(),
                    Effect::Allow,
                ))
                .expect("unique policy");
        }
        Self::new(provider, principal, policies, scope)
    }

    pub async fn execute(&self, request: ProjectLifecycleRequest) -> ProjectLifecycleResult {
        let reject = |code, message| {
            ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                code,
                "project lifecycle command",
                message,
            ))
        };
        let capability = match &request.command {
            ProjectLifecycleCommand::Create(_)
            | ProjectLifecycleCommand::CreateWithProfile { .. } => CREATE,
            ProjectLifecycleCommand::Import(_) => IMPORT,
            ProjectLifecycleCommand::RecoverCreation(_) => RECOVER_CREATION,
        };
        let outcome = if !self.authorizes(capability) {
            reject(
                ProjectStoreErrorCode::PermissionDenied,
                "project lifecycle operation is not authorized",
            )
        } else if matches!(
            &request.command,
            ProjectLifecycleCommand::Create(_)
                | ProjectLifecycleCommand::CreateWithProfile { .. }
                | ProjectLifecycleCommand::Import(_)
        ) && !self.provider.capabilities().create
        {
            reject(
                ProjectStoreErrorCode::Unsupported,
                "provider cannot create projects",
            )
        } else if matches!(&request.command, ProjectLifecycleCommand::Create(create) | ProjectLifecycleCommand::CreateWithProfile { request: create, .. } if
            create.name.trim().is_empty()
            || create.name.len() > 255
            || create.name.chars().any(char::is_control))
        {
            reject(
                ProjectStoreErrorCode::InvalidRequest,
                "project name is empty, invalid or too long",
            )
        } else if matches!(&request.command, ProjectLifecycleCommand::RecoverCreation(recover) if recover.context.publication().publication() != request.command_id)
        {
            reject(
                ProjectStoreErrorCode::InvalidRequest,
                "creation recovery identity differs from original publication",
            )
        } else if let ProjectLifecycleCommand::RecoverCreation(recover) = &request.command
            && let Err(error) = recover.validate()
        {
            reject(ProjectStoreErrorCode::InvalidRequest, &error.message)
        } else {
            let result = match request.command {
                ProjectLifecycleCommand::Create(create) => {
                    self.provider.create_project(create).await
                }
                ProjectLifecycleCommand::CreateWithProfile { request, profile } => {
                    self.provider
                        .create_project_with_profile(request, profile)
                        .await
                }
                ProjectLifecycleCommand::Import(import) => {
                    self.provider.import_project(import).await
                }
                ProjectLifecycleCommand::RecoverCreation(recover) => {
                    self.provider.recover_project_creation(recover).await
                }
            };
            match result {
                Ok(session) => ProjectLifecycleOutcome::Created(session),
                Err(ProjectStoreError::PublishedNeedsOpen { record, error }) => {
                    ProjectLifecycleOutcome::CreatedNeedsOpen {
                        record,
                        error: *error,
                    }
                }
                Err(error) => match error.code() {
                    ProjectStoreErrorCode::InvalidRequest
                    | ProjectStoreErrorCode::InvalidLocator
                    | ProjectStoreErrorCode::AlreadyExists
                    | ProjectStoreErrorCode::PermissionDenied
                    | ProjectStoreErrorCode::AuthenticationRequired
                    | ProjectStoreErrorCode::Unsupported => {
                        ProjectLifecycleOutcome::Rejected(error)
                    }
                    _ => ProjectLifecycleOutcome::Unknown(error),
                },
            }
        };
        ProjectLifecycleResult {
            command_id: request.command_id,
            outcome,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{ProjectAccessMode, ProjectLocator, ProjectStoreCapabilities, ProjectStoreFuture};
    use std::cell::Cell;
    struct Probe(Cell<usize>);
    impl ProjectStoreProvider for Probe {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                create: true,
                ..Default::default()
            }
        }
        fn create_project(
            &self,
            _: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            self.0.set(self.0.get() + 1);
            Box::pin(async {
                Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Transport,
                    "create",
                    "lost receipt",
                ))
            })
        }
        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            unreachable!()
        }
        fn open_project(
            &self,
            _: ProjectLocator,
            _: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            unreachable!()
        }
        fn read_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            unreachable!()
        }
        fn write_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
            _: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            unreachable!()
        }
    }

    #[test]
    fn authority_is_bound_before_request_and_unknown_results_are_not_retried() {
        let provider = Probe(Cell::new(0));
        let denied = ProjectLifecycleCommands::new(
            &provider,
            PrincipalContext::new(SystemIdGenerator.generate()),
            PolicySet::new(),
            "project-store/local".parse().unwrap(),
        );
        let request = || {
            ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "Example".into(),
                locator: None,
            })
        };
        assert!(matches!(
            pollster::block_on(denied.execute(request())).outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.0.get(), 0);
        assert!(matches!(
            pollster::block_on(denied.execute(ProjectLifecycleRequest::import(crate::ProjectImportRequest { files: Vec::new() }))).outcome,
            ProjectLifecycleOutcome::Rejected(error) if error.code() == ProjectStoreErrorCode::PermissionDenied
        ));
        assert_eq!(provider.0.get(), 0);
        let allowed = ProjectLifecycleCommands::trusted_local(&provider);
        let r = request();
        let id = r.command_id;
        let result = pollster::block_on(allowed.execute(r));
        assert_eq!(result.command_id, id);
        assert!(matches!(
            result.outcome,
            ProjectLifecycleOutcome::Unknown(_)
        ));
        assert_eq!(provider.0.get(), 1);
        assert!(matches!(
            pollster::block_on(allowed.execute(ProjectLifecycleRequest::create(
                ProjectCreateRequest {
                    name: "\n".into(),
                    locator: None,
                }
            )))
            .outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.0.get(), 1);
    }
}
