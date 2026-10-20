//! Resource exchange is an original sealed import or readonly export task.
use super::import_engine::{ImportCleanup, ImportPreparationFailure, ImportStatus};
use super::*;
use crate::resource_exchange_delivery::{self, DeliveryCheckError, DeliveryError};
const PREPARE: &str = "resource.package.prepare";
const RESERVATION: u64 = cell_project::RESOURCE_PACKAGE_MAX_BYTES;

impl Automation {
    pub(super) fn start_resource_package_import(
        &mut self,
        path: String,
        destination: cell_project::ProjectEntryRef,
        expected: cell_project::ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
        source: SourceLease,
    ) -> Reply {
        super::super::import_protocol::validate_resource_package_source(&path, &destination)?;
        ctx.admission.check(OperationClass::AuthorWrite)?;
        if !(ctx.authorize)(PREPARE, &[]) {
            return denied();
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new("busy", "a project operation is active"));
        }
        if self.receipts.contains_key(&id) || self.tombstones.contains_key(&id) {
            return Err(
                BridgeError::new("already_submitted", "query original package operation")
                    .with_operation(id),
            );
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.values().map(|r| r.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
            || self.prepared.len() >= MAX_PREPARED
            || self.imports.len() >= 2
            || self.imports.values().map(|lease| lease.budget).sum::<u64>() + RESERVATION
                > 512 * 1024 * 1024
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "resource import staging or receipt budget is full",
            ));
        }
        source.check(ctx)?;
        if source.published_revision != expected {
            return Err(BridgeError::new(
                "revision_conflict",
                "package revision differs from original checked context",
            ));
        }
        if matches!(&destination,cell_project::ProjectEntryRef::Project{id} if *id!=source.project)
        {
            return Err(BridgeError::new(
                "invalid_target",
                "package destination belongs to another project",
            ));
        }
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
                budget: RESERVATION,
                created: Instant::now(),
                status: ImportStatus::Preparing,
            },
        );
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: source.generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = true;
        let (tx, wake, operation_id, generation) = (
            self.tx.clone(),
            self.wake.clone(),
            id.clone(),
            source.generation,
        );
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let bytes = super::function_package_source::read_resource_package(&path)?;
                pollster::block_on(crate::resource_exchange_service::prepare_import_retained(
                    source.session.as_ref(),
                    &bytes,
                    destination,
                    expected,
                    cell_storage::OperationContext::default(),
                ))
                .map_err(|failure| ImportPreparationFailure {
                    error: BridgeError::from(failure.error),
                    cleanup: failure.run.map(ImportCleanup::ResourcePackage),
                })
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "unknown",
                    "package preparation panicked; retain original staging reservation",
                )
                .into())
            });
            let _ = tx.send(Completion {
                id: operation_id,
                project: source.project,
                generation,
                operation: PREPARE.into(),
                result: Finished::ResourcePackagePrepared { source, result },
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
    pub(super) fn complete_resource_package_import(
        &mut self,
        id: &str,
        source: SourceLease,
        result: Result<(cell_project::ImportRun, ProjectPreparedCommand), ImportPreparationFailure>,
        ctx: &HostContext<'_>,
    ) -> OperationState {
        let Some(mut lease) = self.imports.remove(id) else {
            return terminal(Err(BridgeError::new(
                "unknown",
                "original package staging reservation is missing",
            )));
        };
        let (run, prepared) = match result {
            Ok(candidate) => candidate,
            Err(failure) => {
                if let Some(cleanup) = failure.cleanup {
                    lease.cleanup = Some(cleanup);
                    lease.failed_preparation = true;
                    lease.status = ImportStatus::CleanupFailed;
                    self.imports.insert(id.into(), lease);
                } else if is_uncertain_code(&failure.error.code) {
                    lease.status = ImportStatus::Unknown;
                    self.imports.insert(id.into(), lease);
                }
                return terminal(Err(failure.error));
            }
        };
        lease.cleanup = Some(ImportCleanup::ResourcePackage(run));
        let plan = PreparedPlan::Import {
            plan: prepared,
            expected_edit: source.author_cursor,
        };
        let review = (|| {
            source.check(ctx)?;
            ctx.admission.check(OperationClass::AuthorWrite)?;
            if ctx.busy {
                return Err(BridgeError::new("busy", "Host has pending local work"));
            }
            if plan.preview().expected_revision != source.published_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "package plan belongs to a different source",
                ));
            }
            if !(ctx.authorize)(PREPARE, plan.authorization_requirements()?) {
                return Err(BridgeError::new(
                    "permission_denied",
                    "package requirements exceed the current grant",
                ));
            }
            let encoded = plan.encode_review(&source)?;
            if self.prepared.len() >= MAX_PREPARED
                || self.prepared.values().map(|p| p.bytes).sum::<usize>() + encoded.len()
                    > MAX_PREPARED_BYTES
            {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "complete package review exceeds prepared budget",
                ));
            }
            Ok(encoded)
        })();
        match review {
            Err(error) => {
                lease.status = if is_uncertain_code(&error.code) {
                    ImportStatus::Unknown
                } else {
                    ImportStatus::CleanupQueued
                };
                self.imports.insert(id.into(), lease);
                terminal(Err(error))
            }
            Ok(encoded) => {
                let handle = uuid::Uuid::new_v4().to_string();
                let review: Value =
                    serde_json::from_slice(&encoded).expect("original bounded package review");
                self.prepared.insert(
                    handle.clone(),
                    Prepared {
                        bytes: encoded.len(),
                        generation: source.generation,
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
    pub(super) fn finish_resource_exchange(
        &mut self,
        mut completion: Completion,
        ctx: &HostContext<'_>,
    ) {
        let Finished::ResourceExchange { source, result } = &mut completion.result else {
            unreachable!()
        };
        let state = match result {
            Err(error) => terminal(Err(error.clone())),
            Ok(built) => {
                let verify = || -> Result<(), DeliveryCheckError> {
                    let checked = (|| -> Result<(), BridgeError> {
                        if ctx.busy {
                            return Err(BridgeError::new("busy", "Host has pending local work"));
                        }
                        source.check_binding(ctx)?;
                        let evidence = &built.candidate.source;
                        if evidence.project() != source.project
                            || evidence.project_revision() != source.published_revision
                            || evidence.author_cursor() != source.author_cursor
                        {
                            return Err(BridgeError::new(
                                "revision_conflict",
                                "package export differs from original checked source",
                            ));
                        }
                        evidence
                            .verify_current(source.session.as_ref())
                            .map_err(BridgeError::from)?;
                        let scope = "project"
                            .parse::<cell_permission::ScopePath>()
                            .expect("scope")
                            .child(source.project.to_string())
                            .expect("typed project");
                        let requirements = evidence
                            .assets()
                            .iter()
                            .map(|asset| AuthorizationRequirement {
                                capability: "asset.view".parse().expect("capability"),
                                scope: scope
                                    .child("asset")
                                    .expect("scope")
                                    .child(asset.to_string())
                                    .expect("typed asset"),
                            })
                            .collect::<Vec<_>>();
                        if !(ctx.authorize)("resource.package.export", &requirements) {
                            return Err(BridgeError::new(
                                "permission_denied",
                                "export closure exceeds current grant",
                            ));
                        }
                        Ok(())
                    })();
                    checked.map_err(DeliveryCheckError::from_bridge)
                };
                let delivery = match &mut built.staged {
                    Ok(Some(stage)) => stage.install(verify).map(Some),
                    Ok(None) => verify().map(|_| None).map_err(DeliveryError::from_check),
                    Err(error) => Err(error.clone()),
                };
                if matches!(&delivery,Err(error) if error.is_busy()) {
                    self.publication_pending = Some(completion);
                    (self.wake)();
                    return;
                }
                let mut value =
                    resource_exchange_delivery::result_value(&built.candidate.report, delivery);
                value["context"] = serde_json::to_value(source.context(&self.instance().instance))
                    .expect("typed source context");
                terminal(Ok(value))
            }
        };
        self.in_flight = false;
        self.mutating = false;
        self.publication_active = None;
        if let Some(receipt) = self.receipts.get_mut(&completion.id) {
            receipt.bytes =
                encode_bounded(&state, MAX_RESULT_BYTES).map_or(MAX_RESULT_BYTES, |b| b.len());
            receipt.state = state;
            receipt.changed = Instant::now();
        }
    }
}
pub(super) fn build_exchange(
    source: SourceLease,
    selection: Vec<cell_project::ProjectEntryRef>,
    policy: crate::resource_exchange_service::ResourcePackageSource,
    expected: cell_project::ProjectRevision,
    output: resource_exchange_delivery::NativeOutput,
    context: cell_storage::OperationContext,
) -> Finished {
    let result = (|| {
        if expected != source.published_revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "export revision differs from checked context",
            ));
        }
        source.check_state_on_worker(
            &context,
            Instant::now() + std::time::Duration::from_secs(30),
        )?;
        pollster::block_on(resource_exchange_delivery::build_and_stage(
            source.session.as_ref(),
            &selection,
            expected,
            policy,
            Some(output),
            context,
        ))
        .map_err(BridgeError::from)
    })();
    Finished::ResourceExchange { source, result }
}
