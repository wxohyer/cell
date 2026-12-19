//! 桌面端项目存储提供者：负责本地工作区创建、恢复、打开、最近项目列表与用户状态持久化。

use std::sync::{Arc, OnceLock};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use db::{ProjectLayoutError, ProjectManifest, ProjectWorkspace};

use super::*;
use crate::{DesktopProjectOpenError, DesktopProjectSessionRegistry, ProjectLeaseError};

const CREATION_LOCATION_BYTES: u64 = 16 * 1024;
const CREATION_LOCATION_PATH: &str = ".cell/creation-location.json";

// Provider coordinates only. This is neither author state nor a substitute
// for Lifecycle authority, the writer lease or original-plan validation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeCreationLocation {
    format: String,
    version: u32,
    project: ProjectId,
    target: PathBuf,
    retained_origin: PathBuf,
}

fn canonical_creation_target(root: &std::path::Path) -> Result<PathBuf, ProjectStoreError> {
    if root.as_os_str().as_encoded_bytes().len() as u64 > CREATION_LOCATION_BYTES {
        return Err(ProjectStoreError::InvalidLocator(
            ProjectLocator::DesktopPath(root.to_owned()),
        ));
    }
    db::ProjectLayout::new(root.to_owned())
        .map_err(|error| desktop_layout_error("creation target", error))?;
    let parent = root
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let parent = std::fs::canonicalize(parent).map_err(|error| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            "creation target parent",
            error,
        )
    })?;
    let name = root.file_name().ok_or_else(|| {
        ProjectStoreError::InvalidLocator(ProjectLocator::DesktopPath(root.to_owned()))
    })?;
    Ok(parent.join(name))
}

fn read_creation_location(
    root: &std::path::Path,
) -> Result<NativeCreationLocation, ProjectStoreError> {
    use std::io::Read;
    let path = root.join(CREATION_LOCATION_PATH);
    let invalid = |error: String| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            "original creation location",
            error,
        )
    };
    let unavailable = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            invalid("original creation location record is missing; it is never guessed".into())
        } else {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                "read original creation location",
                error,
            )
        }
    };
    let metadata = std::fs::symlink_metadata(&path).map_err(&unavailable)?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > CREATION_LOCATION_BYTES
    {
        return Err(invalid("creation location type/size".into()));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::fs::File::open(&path)
        .map_err(&unavailable)?
        .take(CREATION_LOCATION_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(&unavailable)?;
    if bytes.len() as u64 > CREATION_LOCATION_BYTES {
        return Err(invalid("creation location exceeds budget".into()));
    }
    let record: NativeCreationLocation =
        serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
    if record.format != "cell-native-creation-location"
        || record.version != 1
        || serde_json::to_vec(&record).map_err(|error| invalid(error.to_string()))? != bytes
        || !record.target.is_absolute()
        || !record.retained_origin.is_absolute()
        || canonical_creation_target(&record.target)? != record.target
        || record.retained_origin.parent() != record.target.parent()
        || !record
            .retained_origin
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".cell-project-") && name.len() > 14)
    {
        return Err(invalid("creation location format/coordinates".into()));
    }
    Ok(record)
}

fn retain_creation_error(
    context: crate::ProjectCreationRecoveryContext,
    error: ProjectStoreError,
) -> ProjectStoreError {
    let known_rejection = matches!(
        error.code(),
        ProjectStoreErrorCode::InvalidRequest
            | ProjectStoreErrorCode::InvalidLocator
            | ProjectStoreErrorCode::PermissionDenied
            | ProjectStoreErrorCode::AuthenticationRequired
            | ProjectStoreErrorCode::Unsupported
    );
    let retained = ProjectStoreError::CreationRecovery {
        context,
        error: Box::new(error),
    };
    if known_rejection {
        retained
    } else {
        ProjectStoreError::OutcomeUnknown(Box::new(retained))
    }
}

pub struct DesktopProjectStoreProvider {
    registry: DesktopProjectSessionRegistry,
    user_state_root: Option<PathBuf>,
    user_state_storage: OnceLock<Arc<DesktopFsStorage>>,
    read_admission: Option<crate::ProjectReadAdmissionHandle>,
    creation: crate::reference_format::CreationRegistry,
}

impl DesktopProjectStoreProvider {
    /// Opens the explicitly selected retained predecessor, on a read-only mount.
    /// This never replaces current HEAD or silently changes ordinary Saved reads.
    /// An older writer/collector may not retain this optional V3 recovery point.
    pub fn open_document_recovery(
        &self,
        locator: ProjectLocator,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            crate::document_session::native::open_recovery(root, self.creation.domains()?).await
        })
    }

    /// Shared platform user-state location, including CELL_USER_DATA_PATH override.
    pub fn default_user_state_root() -> Option<PathBuf> {
        platform_data_root()
    }

    pub fn new() -> Self {
        Self::new_inner(None)
    }
    fn new_inner(read_admission: Option<crate::ProjectReadAdmissionHandle>) -> Self {
        Self {
            registry: DesktopProjectSessionRegistry::new(),
            user_state_root: platform_data_root(),
            user_state_storage: OnceLock::new(),
            read_admission,
            creation: Default::default(),
        }
    }
    /// Known inline provider/registry plus conservative caller Arc controls.
    /// Platform path discovery/allocator/runtime heaps remain outside this witness.
    pub fn read_admission_control_layout_bytes() -> Result<u64, crate::ProjectReadAdmissionError>
    {
        (std::mem::size_of::<Self>() as u64)
            .checked_add(4 * std::mem::size_of::<usize>() as u64)
            .ok_or(crate::ProjectReadAdmissionError::Overflow)
    }
    pub fn new_with_read_admission(
        admission: crate::ProjectReadAdmissionHandle,
    ) -> Result<Self, ProjectStoreError> {
        admission.reserve_known_layout(
            crate::ProjectReadAdmissionPhase::ProviderControl,
            Self::read_admission_control_layout_bytes()?,
        )?;
        Ok(Self::new_inner(Some(admission)))
    }

    pub fn with_user_state_root(root: impl Into<PathBuf>) -> Self {
        Self {
            registry: DesktopProjectSessionRegistry::new(),
            user_state_root: Some(root.into()),
            user_state_storage: OnceLock::new(),
            read_admission: None,
            creation: Default::default(),
        }
    }

    fn user_state_storage(&self) -> Result<Arc<DesktopFsStorage>, ProjectStoreError> {
        if let Some(storage) = self.user_state_storage.get() {
            return Ok(Arc::clone(storage));
        }

        let storage = Arc::new(build_user_state_storage(self.user_state_root.as_deref())?);
        match self.user_state_storage.set(Arc::clone(&storage)) {
            Ok(()) => Ok(storage),
            Err(_) => Ok(Arc::clone(self.user_state_storage.get().expect(
                "a failed OnceLock set means another caller initialized storage",
            ))),
        }
    }

    async fn recover_creation_transaction(
        &self,
        mut context: crate::ProjectCreationRecoveryContext,
    ) -> Result<ProjectSessionHandle, ProjectStoreError> {
        let result = async {
            crate::ProjectCreationRecoveryRequest::new(context.clone())
                .validate().map_err(creation_command_store_error)?;
            let invalid = |message: &str| ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest, "recover original project creation", message);
            let ProjectLocator::DesktopPath(target_hint) = &context.target.locator else {
                return Err(ProjectStoreError::InvalidLocator(context.target.locator.clone()));
            };
            if context.browser_database.is_some()
                || context.target.project_id != context.publication.project()
            {
                return Err(invalid("creation platform/project binding"));
            }
            let target = canonical_creation_target(target_hint)?;
            let retained = match &context.retained_locator {
                Some(ProjectLocator::DesktopPath(path)) => {
                    if path.as_os_str().as_encoded_bytes().len() as u64 > CREATION_LOCATION_BYTES {
                        return Err(invalid("retained creation locator exceeds original record bound"));
                    }
                    let parent = path.parent().filter(|path| !path.as_os_str().is_empty())
                        .unwrap_or_else(|| std::path::Path::new("."));
                    let parent = std::fs::canonicalize(parent)
                        .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::InvalidLocator, "retained creation parent", error))?;
                    let name = path.file_name().ok_or_else(|| invalid("retained creation filename"))?;
                    Some(parent.join(name))
                }
                Some(other) => return Err(ProjectStoreError::InvalidLocator(other.clone())),
                None => None,
            };
            let target_present = std::fs::symlink_metadata(&target).is_ok();
            let staging = retained.as_ref().filter(|path| **path != target);
            let staging_present = staging.is_some_and(|path| std::fs::symlink_metadata(path).is_ok());
            if target_present && staging_present {
                return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::Conflict,
                    "recover original project creation", "both retained and target workspaces exist; neither is overwritten or removed"));
            }
            let at_staging = !target_present && staging_present;
            let actual_root = if at_staging {
                staging.cloned().ok_or_else(|| invalid("missing retained creation"))?
            } else if target_present {
                target.clone()
            } else {
                return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::NotFound,
                    "recover original project creation", "original retained and target workspaces are absent"));
            };
            if self.registry.current(&target).is_some()
                || self.registry.current(&actual_root).is_some()
            {
                return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::LeaseBusy,
                    "recover original project creation", "an active Session owns this creation; recovery never replaces it"));
            }
            let project = context.publication.project();
            let workspace = if at_staging {
                ProjectWorkspace::open_retained_creation(actual_root.clone(), &target, project)
            } else {
                ProjectWorkspace::open_creation_target(actual_root.clone(), project)
            }.map_err(|error| desktop_layout_error("validate original creation workspace", error))?;
            let location = read_creation_location(&actual_root)?;
            if location.project != project || location.target != target
                || at_staging && location.retained_origin != actual_root
                || retained.as_ref().is_some_and(|path| *path != location.retained_origin && *path != location.target)
            {
                return Err(invalid("creation request does not match durable original location"));
            }
            let lease = Arc::new(std::sync::Mutex::new(
                crate::ProjectWriteLease::acquire(workspace.layout(), project)
                    .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::LeaseBusy, "acquire creation recovery writer", error))?
            ));
            let guard = crate::ProjectReferenceWriterGuard::native(lease.clone());
            if read_creation_location(&actual_root)? != location {
                return Err(invalid("creation location changed while acquiring writer"));
            }
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &actual_root).build()
                .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "mount original creation", error))?;
            #[cfg(test)]
            let storage = creation_test_storage::wrap(storage, &target, &actual_root);
            if !at_staging {
                let head = VirtualPath::new(StorageScheme::Project, crate::publication::PROJECT_HEAD_PATH)
                    .map_err(|error| invalid(&error.to_string()))?;
                storage.metadata(&head).map_err(|error| {
                    if matches!(&error, StorageError::NotFound(_)) {
                        invalid("published creation target has no HEAD; initial Source is staging-only")
                    } else {
                        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "read published creation HEAD", error)
                    }
                })?;
            }
            let proof = crate::creation_recovery::recover_publication(
                &storage, &context.publication, &guard, &self.creation.domains()?, db::HistoryLimits::default(), at_staging, &context.target.name
            ).await.map_err(creation_command_store_error)?;
            // Locator metadata never supplies the project name authority.
            // The actual validated publication supplies the returned record.
            context.target.name = proof.name().to_owned();
            context.publication = proof.publication().clone();
            context.index_registered = false;
            context.target.locator = ProjectLocator::DesktopPath(target.clone());
            if at_staging {
                let published = lease.lock().map_err(|_| invalid("creation lease poisoned"))?
                    .publish_creation_workspace(workspace, &target);
                if let Err(error) = &published {
                    if let ProjectLayoutError::PublicationUncertain { phase, rename_confirmed, retained, .. } = error {
                        context.stage = match phase {
                            db::project_layout::WorkspacePublicationPhase::StagingSync => crate::ProjectCreationRecoveryStage::WorkspaceStagingSync,
                            db::project_layout::WorkspacePublicationPhase::Rename => crate::ProjectCreationRecoveryStage::WorkspaceRename,
                            db::project_layout::WorkspacePublicationPhase::ParentSync => crate::ProjectCreationRecoveryStage::WorkspaceParentSync,
                        };
                        context.rename_confirmed = *rename_confirmed;
                        context.retained_locator = Some(ProjectLocator::DesktopPath(retained.clone()));
                    }
                }
                published.map_err(|error| desktop_layout_error("publish retained original creation", error))?;
            } else {
                workspace.sync_creation_parent()
                    .map_err(|error| desktop_layout_error("ack original creation parent sync", error))?;
            }
            context.rename_confirmed = true;
            context.retained_locator = Some(ProjectLocator::DesktopPath(target));
            context.stage = crate::ProjectCreationRecoveryStage::Open;
            // Consume the exact validated graph and remaining budget;
            // ordinary open could instead finish a different Intent.
            let opened = async {
                let ProjectLocator::DesktopPath(target) = &context.target.locator else {
                    return Err(invalid("confirmed desktop target missing"));
                };
                let storage = DesktopFsStorage::builder().mount(StorageScheme::Project, target).build()
                    .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "mount confirmed creation", error))?;
                let authority = crate::ProjectResourceSession::open_confirmed_creation(storage, proof, SystemIdGenerator).await
                    .map_err(|error| desktop_open_error("open exact confirmed creation", error.into()))?;
                let session = crate::DesktopProjectSession::adopt_confirmed_creation(target, authority, lease.clone())
                    .map_err(|error| desktop_open_error("adopt confirmed creation", error))?;
                let session = self.registry.adopt_confirmed_creation(session)
                    .map_err(|error| desktop_open_error("register confirmed creation", error))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            }.await;
            opened
                .map_err(|error| ProjectStoreError::PublishedNeedsOpen {
                    record: context.target.clone(),
                    error: Box::new(ProjectStoreError::CreationRecovery { context: context.clone(), error: Box::new(error) }),
                })
        }.await;
        match result {
            Err(error @ ProjectStoreError::PublishedNeedsOpen { .. }) => Err(error),
            Err(error) => Err(retain_creation_error(context, error)),
            Ok(session) => Ok(session),
        }
    }

    async fn create_project_transaction(
        &self,
        request: ProjectCreateRequest,
        fail_at: Option<DesktopProjectCreatePhase>,
    ) -> Result<ProjectSessionHandle, ProjectStoreError> {
        self.create_project_transaction_profile(request, fail_at, None)
            .await
    }
    async fn create_project_transaction_profile(
        &self,
        request: ProjectCreateRequest,
        fail_at: Option<DesktopProjectCreatePhase>,
        profile: Option<String>,
    ) -> Result<ProjectSessionHandle, ProjectStoreError> {
        let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
            return Err(ProjectStoreError::Unsupported {
                operation: "create without a desktop path",
            });
        };
        let name = request.name.trim();
        if name.is_empty() {
            return Err(ProjectStoreError::Provider {
                code: ProjectStoreErrorCode::InvalidRequest,
                operation: "create project",
                message: "project name cannot be empty".into(),
            });
        }
        let template = self.creation.resolve(profile.as_deref())?;
        let domains = self.creation.domains()?;
        let mut ids = SystemIdGenerator;
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, name);
        let settings = manifest.settings();
        let staging = ProjectWorkspace::stage(&root, manifest)
            .map_err(|error| desktop_layout_error("stage workspace", error))?;
        let root = canonical_creation_target(&root)?;
        inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterWorkspace)?;
        let root_storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, staging.layout().root())
            .build()
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "mount new project authority",
                    error,
                )
            })?;
        #[cfg(test)]
        let root_storage =
            creation_test_storage::wrap(root_storage, &root, staging.layout().root());
        let location = NativeCreationLocation {
            format: "cell-native-creation-location".into(),
            version: 1,
            project,
            target: root.clone(),
            retained_origin: std::fs::canonicalize(staging.layout().root()).map_err(
                |error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "creation staging location",
                        error,
                    )
                },
            )?,
        };
        let bytes = serde_json::to_vec(&location).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "encode creation location",
                error,
            )
        })?;
        if bytes.len() as u64 > CREATION_LOCATION_BYTES {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "creation location",
                "location exceeds 16 KiB",
            ));
        }
        root_storage
            .write_atomic(
                &VirtualPath::new(StorageScheme::Project, CREATION_LOCATION_PATH).map_err(
                    |error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::InvalidRequest,
                            "creation location path",
                            error,
                        )
                    },
                )?,
                &bytes,
                &OperationContext::default().with_budget(CREATION_LOCATION_BYTES),
            )
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "persist creation location",
                    error,
                )
            })?;
        #[cfg(unix)]
        std::fs::File::open(staging.layout().resource_storage_root())
            .and_then(|file| file.sync_all())
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "sync creation location directory",
                    error,
                )
            })?;
        let principal = crate::host::local_principal(project, "desktop");
        let mut catalog = db::ResourceCatalog::new(project, name);
        catalog.project_metadata = Some(settings.metadata());
        crate::host::bootstrap_local_permissions(&mut catalog, &principal, "desktop").map_err(
            |error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::PermissionDenied,
                    "bootstrap local owner",
                    error,
                )
            },
        )?;
        let mut initial_state = crate::ProjectResourceState::new(catalog, Default::default())
            .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "initial project state",
                error,
            )
        })?;
        let mut creation_budget = crate::reference_format::Budget::cold();
        crate::reference_format::populate_template(
            &mut initial_state,
            template.as_ref(),
            &domains,
            &principal,
            &mut ids,
            &mut creation_budget,
        )
        .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "trusted creation template",
                error,
            )
        })?;
        inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterCatalog)?;
        let staging_owner = Arc::new(std::sync::Mutex::new(staging));
        let guard =
            crate::ProjectReferenceWriterGuard::unpublished_workspace(staging_owner.clone());
        let created = crate::ProjectResourceSession::create_with_domains_budgeted(
            root_storage,
            initial_state,
            settings,
            ids,
            db::HistoryLimits::default(),
            domains,
            principal,
            guard,
            creation_budget,
        )
        .await;
        let publication = match created {
            Ok(session) => {
                let context = session.creation_publication_context().ok_or_else(|| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::Internal,
                        "creation publication context",
                        "confirmed initialization omitted original plan",
                    )
                })?;
                drop(session);
                context
            }
            Err(error) => {
                if let crate::ProjectResourceSessionError::CreationPublication {
                    recovery,
                    ..
                } = &error
                {
                    // Disable TempDir cleanup under the actual owned guard,
                    // even if another strong owner or poisoning prevents unwrap.
                    let _retained = staging_owner
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .preserve_on_drop();
                    let context = crate::ProjectCreationRecoveryContext {
                        publication: recovery.clone(),
                        stage: crate::ProjectCreationRecoveryStage::HeadPublication,
                        rename_confirmed: false,
                        target: ProjectStoreRecord {
                            project_id: project,
                            name: name.to_owned(),
                            locator: ProjectLocator::DesktopPath(root.clone()),
                        },
                        retained_locator: Some(ProjectLocator::DesktopPath(
                            location.retained_origin.clone(),
                        )),
                        browser_database: None,
                        index_registered: false,
                    };
                    return Err(ProjectStoreError::OutcomeUnknown(Box::new(
                        ProjectStoreError::CreationRecovery {
                            context,
                            error: Box::new(ProjectStoreError::provider_with_code(
                                ProjectStoreErrorCode::StorageUnavailable,
                                "reconcile original project creation",
                                error,
                            )),
                        },
                    )));
                }
                return Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "initialize new project authority",
                    error,
                ));
            }
        };
        let staging = Arc::try_unwrap(staging_owner)
            .map_err(|_| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Internal,
                    "finish creation ownership",
                    "outstanding creation guard",
                )
            })?
            .into_inner()
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Internal,
                    "finish creation ownership",
                    error,
                )
            })?;
        inject_create_failure(fail_at, DesktopProjectCreatePhase::BeforePublish)?;

        let workspace = staging.publish().map_err(|error| {
            if let ProjectLayoutError::PublicationUncertain {
                phase,
                rename_confirmed,
                ..
            } = &error
            {
                let stage = match phase {
                    db::project_layout::WorkspacePublicationPhase::StagingSync => {
                        crate::ProjectCreationRecoveryStage::WorkspaceStagingSync
                    }
                    db::project_layout::WorkspacePublicationPhase::Rename => {
                        crate::ProjectCreationRecoveryStage::WorkspaceRename
                    }
                    db::project_layout::WorkspacePublicationPhase::ParentSync => {
                        crate::ProjectCreationRecoveryStage::WorkspaceParentSync
                    }
                };
                ProjectStoreError::OutcomeUnknown(Box::new(
                    ProjectStoreError::CreationRecovery {
                        context: crate::ProjectCreationRecoveryContext {
                            publication: publication.clone(),
                            stage,
                            rename_confirmed: *rename_confirmed,
                            target: ProjectStoreRecord {
                                project_id: project,
                                name: name.to_owned(),
                                locator: ProjectLocator::DesktopPath(root.clone()),
                            },
                            retained_locator: Some(ProjectLocator::DesktopPath(
                                if *rename_confirmed {
                                    root.clone()
                                } else {
                                    location.retained_origin.clone()
                                },
                            )),
                            browser_database: None,
                            index_registered: false,
                        },
                        error: Box::new(desktop_layout_error("publish workspace", error)),
                    },
                ))
            } else {
                desktop_layout_error("publish workspace", error)
            }
        })?;
        debug_assert_eq!(workspace.manifest().project_id, project);
        let record = ProjectStoreRecord {
            project_id: project,
            name: name.to_owned(),
            locator: ProjectLocator::DesktopPath(root),
        };
        let opened = async {
            inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterPublish)?;
            self.open_project(record.locator.clone(), ProjectAccessMode::Writable)
                .await
        }
        .await;
        opened.map_err(|error| ProjectStoreError::PublishedNeedsOpen {
            record: record.clone(),
            error: Box::new(ProjectStoreError::CreationRecovery {
                context: crate::ProjectCreationRecoveryContext {
                    publication,
                    stage: crate::ProjectCreationRecoveryStage::Open,
                    rename_confirmed: true,
                    retained_locator: Some(record.locator.clone()),
                    target: record,
                    browser_database: None,
                    index_registered: false,
                },
                error: Box::new(error),
            }),
        })
    }
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DesktopProjectCreatePhase {
    AfterWorkspace,
    AfterCatalog,
    BeforePublish,
    AfterPublish,
}

fn inject_create_failure(
    fail_at: Option<DesktopProjectCreatePhase>,
    phase: DesktopProjectCreatePhase,
) -> Result<(), ProjectStoreError> {
    if fail_at == Some(phase) {
        Err(ProjectStoreError::Provider {
            code: ProjectStoreErrorCode::Internal,
            operation: "create project",
            message: format!("injected failure at {phase:?}"),
        })
    } else {
        Ok(())
    }
}

impl Default for DesktopProjectStoreProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectStoreProvider for DesktopProjectStoreProvider {
    fn create_document_project(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
        command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
                return Err(ProjectStoreError::Unsupported {
                    operation: "create document project without a desktop path",
                });
            };
            let root = canonical_creation_target(&root)?;
            crate::document_session::native::create(
                root,
                request.name,
                initial,
                self.creation.domains()?,
                command,
            )
            .await
        })
    }

    fn create_document_project_from_snapshot(
        &self,
        request: ProjectCreateRequest,
        snapshot: crate::ProjectDocumentSnapshotState,
        command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
                return Err(ProjectStoreError::Unsupported {
                    operation: "save project as without a desktop path",
                });
            };
            let root = canonical_creation_target(&root)?;
            crate::document_session::native::create_from_snapshot(
                root,
                request.name,
                snapshot,
                self.creation.domains()?,
                command,
            )
            .await
        })
    }
    fn open_document_project(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            crate::document_session::native::open(root, access_mode, self.creation.domains()?)
                .await
        })
    }
    fn recover_project_creation(
        &self,
        request: crate::ProjectCreationRecoveryRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(self.recover_creation_transaction(request.context))
    }

    fn register_domain_adapters(
        &self,
        domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<(), ProjectStoreError> {
        self.creation.register_domains(domains)
    }
    fn register_creation_template(
        &self,
        template: std::sync::Arc<dyn ProjectCreationTemplate>,
    ) -> Result<(), ProjectStoreError> {
        self.creation.register_template(template)
    }

    fn open_project_readonly_recovery(
        &self,
        locator: ProjectLocator,
        expected_project: ProjectId,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            // Normal open retains its one-session-per-project registry contract.
            // This explicit view uses the same validated, permission-bound Project
            // reader, without registering a second writer or downgrading the first.
            let session =
                crate::DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                    .await
                    .map_err(|error| {
                        desktop_open_error("open read-only recovery view", error)
                    })?;
            if session.manifest().project_id != expected_project {
                return Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidLocator,
                    "open read-only recovery view",
                    "selected project does not match the recovery evidence",
                ));
            }
            let session: ProjectSessionHandle = Arc::new(session);
            Ok(session)
        })
    }

    fn capabilities(&self) -> ProjectStoreCapabilities {
        ProjectStoreCapabilities {
            create: true,
            open: true,
            list: false,
            delete: false,
            persistent_user_state: self.user_state_root.is_some(),
        }
    }

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async { self.read_recent_projects() })
    }

    fn remember_recent_project(
        &self,
        record: ProjectStoreRecord,
    ) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.recent_index_lock()?;
            let mut records = self.read_recent_projects()?;
            let ProjectLocator::DesktopPath(path) = &record.locator else {
                return Err(ProjectStoreError::InvalidLocator(record.locator));
            };
            if !path.is_absolute() {
                return Err(ProjectStoreError::InvalidLocator(record.locator));
            }
            records.retain(|old| old.locator != record.locator);
            records.insert(0, record);
            records.truncate(10);
            let bytes = serde_json::to_vec(&RecentProjects {
                schema_version: 1,
                projects: records,
            })
            .map_err(recent_error)?;
            if bytes.len() > 65536 {
                return Err(recent_error("recent project index exceeds 64 KiB"));
            }
            self.user_state_storage()?
                .write_atomic(&recent_path()?, &bytes, &OperationContext::default())
                .map_err(recent_error)
        })
    }

    fn create_project_with_profile(
        &self,
        request: ProjectCreateRequest,
        profile: String,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(self.create_project_transaction_profile(request, None, Some(profile)))
    }
    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(self.create_project_transaction(request, None))
    }

    fn read_saved_open_preview(
        &self,
        locator: ProjectLocator,
    ) -> ProjectStoreFuture<'_, Option<crate::ProjectSavedOpenPreview>> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Ok(None);
            };
            if self.read_admission.is_some() || self.registry.current(&root).is_some() {
                return Ok(None);
            }
            crate::reference_format::open_preview::read(root).await
        })
    }

    fn open_project(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            let session = self
                .registry
                .open_with_domains(root, access_mode, None, self.creation.domains()?)
                .await
                .map_err(|error| desktop_open_error("open project", error))?;
            let session: ProjectSessionHandle = session;
            Ok(session)
        })
    }

    fn open_project_with_read_admission(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
        admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError> {
        let Some(admission) = admission else {
            return Ok(self.open_project(locator, access_mode));
        };
        if access_mode != ProjectAccessMode::ReadOnly {
            return Err(ProjectStoreError::Unsupported {
                operation: "admitted writable project open",
            });
        }
        if !self
            .read_admission
            .as_ref()
            .is_some_and(|own| own.same_handle(&admission))
        {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
        // The future is constructed inline, its actual layout is admitted,
        // and only then allocated. On refusal there is no error-future Box.
        let retained = admission.clone();
        let future = async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            let session = self
                .registry
                .open_with_domains(root, access_mode, Some(retained), self.creation.domains()?)
                .await
                .map_err(|error| desktop_open_error("open admitted project", error))?;
            let session: ProjectSessionHandle = session;
            Ok(session)
        };
        let upper = (std::mem::size_of_val(&future) as u64)
            .checked_add(
                std::mem::size_of::<ProjectStoreFuture<'_, ProjectSessionHandle>>() as u64,
            )
            .ok_or(crate::ProjectReadAdmissionError::Overflow)?;
        admission
            .reserve_known_layout(crate::ProjectReadAdmissionPhase::ProviderControl, upper)?;
        Ok(Box::pin(future))
    }

    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        let key = key.to_owned();
        Box::pin(async move {
            let storage = self.user_state_storage()?;
            let path = user_state_path(project, &key)?;
            match storage.read(&path, &OperationContext::default()) {
                Ok(bytes) => decode_user_state(&bytes).map(Some),
                Err(StorageError::NotFound(_)) => Ok(None),
                Err(error) => Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "read user state",
                    error,
                )),
            }
        })
    }

    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        let key = key.to_owned();
        Box::pin(async move {
            let storage = self.user_state_storage()?;
            let bytes = encode_user_state(bytes)?;
            storage
                .write_atomic(
                    &user_state_path(project, &key)?,
                    &bytes,
                    &OperationContext::default(),
                )
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "write user state",
                        error,
                    )
                })
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecentProjects {
    schema_version: u32,
    projects: Vec<ProjectStoreRecord>,
}
fn recent_error(error: impl std::fmt::Display) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::StorageUnavailable,
        "recent projects",
        error,
    )
}
fn recent_path() -> Result<VirtualPath, ProjectStoreError> {
    VirtualPath::new(StorageScheme::User, "recent-projects.json").map_err(recent_error)
}
impl DesktopProjectStoreProvider {
    fn recent_index_lock(&self) -> Result<std::fs::File, ProjectStoreError> {
        let root = self
            .user_state_root
            .as_ref()
            .ok_or(ProjectStoreError::Unsupported {
                operation: "persistent recent projects",
            })?;
        std::fs::create_dir_all(root).map_err(recent_error)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("recent-projects.lock"))
            .map_err(recent_error)?;
        let started = std::time::Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock)
                    if started.elapsed() < std::time::Duration::from_secs(2) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(10))
                }
                Err(error) => return Err(recent_error(error)),
            }
        }
    }
    fn read_recent_projects(&self) -> Result<Vec<ProjectStoreRecord>, ProjectStoreError> {
        let storage = self.user_state_storage()?;
        let path = recent_path()?;
        let size = match storage.metadata(&path) {
            Ok(meta) => meta.len,
            Err(StorageError::NotFound(_)) => return Ok(Vec::new()),
            Err(error) => return Err(recent_error(error)),
        };
        if size > 65536 {
            return Err(recent_error("recent project index exceeds 64 KiB"));
        }
        let bytes = storage
            .read_range(
                &path,
                cell_storage::ByteRange::new(0, size),
                &OperationContext::default(),
            )
            .map_err(recent_error)?;
        if bytes.len() > 65536 {
            return Err(recent_error("recent project index exceeds 64 KiB"));
        }
        let index: RecentProjects = serde_json::from_slice(&bytes).map_err(recent_error)?;
        if index.schema_version != 1
            || index.projects.len() > 10
            || index.projects.iter().any(
                |r| !matches!(&r.locator, ProjectLocator::DesktopPath(p) if p.is_absolute()),
            )
        {
            return Err(recent_error("invalid recent project index"));
        }
        Ok(index.projects)
    }
}

fn build_user_state_storage(
    root: Option<&std::path::Path>,
) -> Result<DesktopFsStorage, ProjectStoreError> {
    let root = root.ok_or(ProjectStoreError::Unsupported {
        operation: "persistent desktop user state",
    })?;
    DesktopFsStorage::builder()
        .mount(StorageScheme::User, root)
        .build()
        .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                "mount user state",
                error,
            )
        })
}

pub(crate) fn desktop_layout_error(
    operation: &'static str,
    error: ProjectLayoutError,
) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(layout_error_code(&error), operation, error)
}

fn layout_error_code(error: &ProjectLayoutError) -> ProjectStoreErrorCode {
    match error {
        ProjectLayoutError::InvalidWorkspacePath(_)
        | ProjectLayoutError::InvalidManifest(_)
        | ProjectLayoutError::Json(_) => ProjectStoreErrorCode::InvalidRequest,
        ProjectLayoutError::AlreadyExists(_) => ProjectStoreErrorCode::AlreadyExists,
        ProjectLayoutError::MissingRequiredPath(_) => ProjectStoreErrorCode::NotFound,
        ProjectLayoutError::UnsupportedFormat(_)
        | ProjectLayoutError::UnsupportedVersion { .. } => ProjectStoreErrorCode::Unsupported,
        ProjectLayoutError::Io(_)
        | ProjectLayoutError::ExpectedDirectory(_)
        | ProjectLayoutError::PublicationUncertain { .. } => {
            ProjectStoreErrorCode::StorageUnavailable
        }
    }
}

fn desktop_open_error(
    operation: &'static str,
    error: DesktopProjectOpenError,
) -> ProjectStoreError {
    let code = match &error {
        DesktopProjectOpenError::Layout(error) => layout_error_code(error),
        DesktopProjectOpenError::Lease(ProjectLeaseError::Busy(_)) => {
            ProjectStoreErrorCode::LeaseBusy
        }
        DesktopProjectOpenError::Storage(StorageError::MountBusy(StorageScheme::Project)) => {
            ProjectStoreErrorCode::LeaseBusy
        }
        DesktopProjectOpenError::Permission(_) => ProjectStoreErrorCode::PermissionDenied,
        DesktopProjectOpenError::ReadAdmission(
            crate::ProjectReadAdmissionError::BudgetExceeded
            | crate::ProjectReadAdmissionError::Overflow,
        ) => ProjectStoreErrorCode::BudgetExceeded,
        DesktopProjectOpenError::ReadAdmission(
            crate::ProjectReadAdmissionError::Unavailable,
        ) => ProjectStoreErrorCode::Unsupported,
        DesktopProjectOpenError::ResourceSession(
            crate::ProjectResourceSessionError::Commit(
                crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::BudgetExceeded
                    | crate::ProjectReadAdmissionError::Overflow,
                ),
            ),
        ) => ProjectStoreErrorCode::BudgetExceeded,
        DesktopProjectOpenError::ResourceSession(
            crate::ProjectResourceSessionError::Commit(
                crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::Unavailable,
                ),
            ),
        ) => ProjectStoreErrorCode::Unsupported,
        DesktopProjectOpenError::ExistingSessionReadOnly
        | DesktopProjectOpenError::ProjectIdentityMismatch { .. } => {
            ProjectStoreErrorCode::Conflict
        }
        DesktopProjectOpenError::Storage(_)
        | DesktopProjectOpenError::Resource(_)
        | DesktopProjectOpenError::ResourceSession(_)
        | DesktopProjectOpenError::ResourceOperation(_)
        | DesktopProjectOpenError::External(_)
        | DesktopProjectOpenError::Canonicalize(_)
        | DesktopProjectOpenError::Lease(_) => ProjectStoreErrorCode::StorageUnavailable,
    };
    ProjectStoreError::provider_with_code(code, operation, error)
}

fn user_state_path(project: ProjectId, key: &str) -> Result<VirtualPath, ProjectStoreError> {
    VirtualPath::new(
        StorageScheme::User,
        format!("cell-baseline-1/projects/{}/{key}.json", project.as_raw()),
    )
    .map_err(|error| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            "resolve user state path",
            error,
        )
    })
}

fn platform_data_root() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CELL_USER_DATA_PATH") {
        return Some(path.into());
    }
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|path| path.join("Library/Application Support/Cell"))
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|path| path.join("Cell"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|path| path.join(".local/share"))
            })
            .map(|path| path.join("Cell"))
    }
}

#[cfg(test)]
mod creation_test_storage {
    include!("../creation_recovery_test_storage.rs");
}

#[cfg(test)]
mod creation_recovery_native_tests {
    include!("../creation_recovery_native_tests.rs");
}


#[cfg(test)]
mod tests;
