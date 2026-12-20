//! Bounded Native function-package source preparation and explicit local permission intents.
use super::import_engine::{ImportCleanup, ImportPreparationFailure, ImportStatus};
use super::*;
use crate::function_package_execution::{
    FunctionPackageExecutionIntent, verify_function_package_execution,
};
use cell_project::{ProjectEntryRef, ProjectRevision};
use cell_storage::OperationContext;

const PREPARE: &str = "resource.function_package.prepare";
const ARCHIVE_BYTES: u64 = 16 * 1024 * 1024;

impl Automation {
    fn function_request_source(
        &self,
        operation: &str,
        id: &str,
        ctx: &HostContext<'_>,
        project: Option<db::ProjectId>,
        revision: ProjectRevision,
    ) -> Result<SourceLease, BridgeError> {
        ctx.admission
            .check(if operation == "function_package.catalog" {
                OperationClass::AuthorQuery
            } else {
                OperationClass::AuthorWrite
            })?;
        // Authorization precedes any external FD acquisition or source parsing.
        if !(ctx.authorize)(operation, &[]) {
            return Err(BridgeError::new(
                "permission_denied",
                "function package operation is outside the explicit Host grant",
            ));
        }
        self.ensure_operation_slot(id)?;
        self.ensure_idle_for_operation(ctx)?;
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "no project session"))?;
        let source = SourceLease::capture(session, ctx.session_generation)?;
        if project.is_some_and(|project| source.project != project) {
            return Err(BridgeError::new(
                "invalid_target",
                "function package source belongs to another project",
            ));
        }
        if source.published_revision != revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "function package request requires its original project revision",
            ));
        }
        Ok(source)
    }
    fn begin_function_receipt(&mut self, id: &str, generation: u64, mutating: bool) {
        self.insert_pending_receipt(id.into(), generation);
        self.in_flight = true;
        self.mutating = mutating;
    }
    #[cfg(test)]
    pub(super) fn start_function_import(
        &mut self,
        path: String,
        destination: ProjectEntryRef,
        resource_path: db::AssetPath,
        display_name: String,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        let source = self.function_request_source(PREPARE, &id, ctx, None, revision)?;
        self.start_function_import_with_source(
            path,
            destination,
            resource_path,
            display_name,
            revision,
            id,
            ctx,
            source,
        )
    }
    pub(super) fn start_function_import_with_source(
        &mut self,
        path: String,
        destination: ProjectEntryRef,
        resource_path: db::AssetPath,
        display_name: String,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
        source: SourceLease,
    ) -> Reply {
        super::super::import_protocol::validate_function_source(
            &path,
            &destination,
            &resource_path,
            &display_name,
        )?;
        let current = self.function_request_source(PREPARE, &id, ctx, None, revision)?;
        source.check(ctx)?;
        if current.context(&self.instance().instance) != source.context(&self.instance().instance) {
            return Err(BridgeError::new(
                "revision_conflict",
                "function preparation differs from original checked source",
            ));
        }
        if matches!(&destination, ProjectEntryRef::Project { id } if *id != source.project) {
            return Err(BridgeError::new(
                "invalid_target",
                "function package destination belongs to another project",
            ));
        }
        self.ensure_import_staging_capacity(ARCHIVE_BYTES)?;
        self.imports.insert(
            id.clone(),
            ImportLease {
                operation: PREPARE,
                failed_preparation: false,
                apply_operation: None,
                source: source.clone(),
                session: source.session.clone(),
                generation: source.generation,
                cleanup: None,
                budget: ARCHIVE_BYTES,
                created: Instant::now(),
                status: ImportStatus::Preparing,
            },
        );
        self.begin_function_receipt(&id, source.generation, true);
        let generation = source.generation;
        let project = source.project;
        let panic_source = source.clone();
        self.spawn_completion(
            id.clone(),
            project,
            generation,
            PREPARE.into(),
            move || {
                let result = (|| {
                    let bytes = super::function_package_source::read_native(&path)?;
                    pollster::block_on(blueprint_editor::prepare_function_package_import_retained(
                        source.session.as_ref(),
                        &bytes,
                        destination,
                        resource_path,
                        display_name,
                        source.asset_revision()?,
                        OperationContext::default(),
                    ))
                    .map_err(|failure| ImportPreparationFailure {
                        error: BridgeError::from(failure.error),
                        cleanup: failure.run.map(ImportCleanup::FunctionPackage),
                    })
                })();
                Finished::FunctionImportPrepared { source, result }
            },
            move || Finished::FunctionImportPrepared {
                source: panic_source,
                result: Err(BridgeError::new(
                    "unknown",
                    "function import worker panicked; staging reservation retained",
                )
                .into()),
            },
        );
        Self::pending_reply(&id, generation)
    }
    pub(super) fn complete_function_import(
        &mut self,
        id: &str,
        source: SourceLease,
        result: Result<blueprint_editor::FunctionPackageImportCandidate, ImportPreparationFailure>,
        ctx: &HostContext<'_>,
    ) -> OperationState {
        let Some(mut lease) = self.imports.remove(id) else {
            return OperationState::Failed {
                error: BridgeError::new("unknown", "function staging reservation disappeared"),
            };
        };
        let candidate = match result {
            Ok(candidate) => candidate,
            Err(failure) => {
                let error = failure.error;
                if let Some(cleanup) = failure.cleanup {
                    lease.cleanup = Some(cleanup);
                    lease.failed_preparation = true;
                    lease.status = ImportStatus::CleanupFailed;
                    self.imports.insert(id.into(), lease);
                } else if is_uncertain_code(&error.code) {
                    lease.status = ImportStatus::Unknown;
                    self.imports.insert(id.into(), lease);
                }
                return OperationState::Failed { error };
            }
        };
        let plan = if let Some(run) = candidate.run {
            lease.cleanup = Some(ImportCleanup::FunctionPackage(run));
            PreparedPlan::Import {
                plan: candidate.prepared,
                expected_edit: source.author_cursor,
            }
        } else {
            lease.cleanup = Some(ImportCleanup::Document);
            let Some(from) = source.author_cursor else {
                return OperationState::Failed {
                    error: BridgeError::new("invalid_target", "missing document author cursor"),
                };
            };
            PreparedPlan::Document {
                plan: candidate.prepared,
                from,
                published_revision: source.published_revision,
            }
        };
        let checked = (|| {
            source.check(ctx)?;
            ctx.admission.check(OperationClass::AuthorWrite)?;
            if ctx.busy {
                return Err(BridgeError::new(
                    "busy",
                    "Host became busy while function package was preparing",
                ));
            }
            if plan.preview().expected_revision != source.asset_revision()? {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "function plan has a different original revision",
                ));
            }
            if self.prepared.len() >= MAX_PREPARED {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "function prepared capacity is full",
                ));
            }
            if !(ctx.authorize)(PREPARE, plan.authorization_requirements()?) {
                return Err(BridgeError::new(
                    "permission_denied",
                    "function import requirements exceed Host delegation",
                ));
            }
            let review = plan.encode_review(&source)?;
            if self.prepared.values().map(|p| p.bytes).sum::<usize>() + review.len()
                > MAX_PREPARED_BYTES
            {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "function review registry is full",
                ));
            }
            Ok(review)
        })();
        match checked {
            Err(error) => {
                lease.status = if is_uncertain_code(&error.code) {
                    ImportStatus::Unknown
                } else {
                    ImportStatus::CleanupQueued
                };
                self.imports.insert(id.into(), lease);
                OperationState::Failed { error }
            }
            Ok(review) => {
                let handle = uuid::Uuid::new_v4().to_string();
                let bytes = review.len();
                let review: Value =
                    serde_json::from_slice(&review).expect("encoded formal function review");
                self.prepared.insert(
                    handle.clone(),
                    Prepared {
                        generation: source.generation,
                        bytes,
                        operation: PREPARE.into(),
                        source: source.clone(),
                        plan,
                        created: Instant::now(),
                    },
                );
                lease.status = ImportStatus::Prepared;
                lease.created = Instant::now();
                self.imports.insert(handle.clone(), lease);
                OperationState::Completed {
                    result: json!({"prepared":handle,"review":review,"context":source.context(&self.instance().instance),"expires_in_seconds":300,"execution_granted":false}),
                }
            }
        }
    }
    pub(super) fn start_function_execution(
        &mut self,
        intent: FunctionPackageExecutionIntent,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        intent.validate().map_err(BridgeError::from)?;
        let operation = intent.operation();
        let source = self.function_request_source(
            operation,
            &id,
            ctx,
            Some(intent.project),
            intent.expected_revision,
        )?;
        if intent.session_generation != ctx.session_generation {
            return Err(BridgeError::new(
                "instance_changed",
                "execution permission request belongs to a retired session",
            ));
        }
        // The bridge request binds the published lease. The exact document read
        // and its delivery proof must bind the author cursor captured with it.
        let intent = FunctionPackageExecutionIntent {
            expected_revision: source.asset_revision()?,
            ..intent
        };
        self.begin_function_receipt(&id, source.generation, false);
        let generation = source.generation;
        let project = source.project;
        let panic_source = source.clone();
        self.spawn_completion(
            id.clone(),
            project,
            generation,
            operation.into(),
            move || {
                let result = pollster::block_on(verify_function_package_execution(
                    source.session.clone(),
                    intent,
                    OperationContext::default(),
                ))
                .map_err(BridgeError::from);
                Finished::FunctionExecution { source, result }
            },
            move || Finished::FunctionExecution {
                source: panic_source,
                result: Err(BridgeError::new(
                    "operation_failed",
                    "function execution verification failed before granting permission",
                )),
            },
        );
        Self::pending_reply(&id, generation)
    }
    pub(super) fn start_function_catalog(
        &mut self,
        project: db::ProjectId,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        let operation = "function_package.catalog";
        let source = self.function_request_source(operation, &id, ctx, Some(project), revision)?;
        self.begin_function_receipt(&id, source.generation, false);
        let generation = source.generation;
        let panic_source = source.clone();
        self.spawn_completion(
            id.clone(),
            project,
            generation,
            operation.into(),
            move || {
                let result = (|| {
                    let packages = pollster::block_on(
                        crate::function_library_catalog::read_project_function_catalog(
                            source.session.as_ref(),
                            project,
                            source.asset_revision()?,
                            OperationContext::default(),
                        ),
                    )
                    .map_err(BridgeError::from)?;
                    // Contracts appear once per package. Duplicating LibrarySpec for each entry
                    // would multiply bounded author descriptors into an unbounded response.
                    let packages: Vec<_> = packages.into_iter().map(|package| json!({
                        "name":package.name,"source":package.source,"descriptor":package.descriptor,
                    })).collect();
                    let value =
                        json!({"project":project,"project_revision":revision,"packages":packages});
                    encode_bounded(&value, MAX_RESULT_BYTES - 4096)?;
                    Ok(value)
                })();
                Finished::FunctionCatalog { source, result }
            },
            move || Finished::FunctionCatalog {
                source: panic_source,
                result: Err(BridgeError::new(
                    "operation_failed",
                    "function catalog read failed",
                )),
            },
        );
        Self::pending_reply(&id, generation)
    }
}

