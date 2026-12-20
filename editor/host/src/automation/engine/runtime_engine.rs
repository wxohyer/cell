//! Runtime preflight runs off the GUI thread. Widgets are touched only by the Host callback.
use super::*;
impl Automation {
    pub(super) fn start_runtime(
        &mut self,
        intent: RuntimeIntent,
        request_id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        self.start_runtime_with_source(intent, request_id, ctx, None)
    }

    pub(super) fn start_runtime_with_source(
        &mut self,
        intent: RuntimeIntent,
        request_id: String,
        ctx: &HostContext<'_>,
        original_source: Option<SourceLease>,
    ) -> Reply {
        intent.validate()?;
        let freezes_author = matches!(
            intent,
            RuntimeIntent::Start { .. }
                | RuntimeIntent::TestUi { .. }
                | RuntimeIntent::HeadlessGraphTrial { .. }
        );
        if original_source.is_some() && !freezes_author {
            return Err(BridgeError::new(
                "invalid_request",
                "runtime controls cannot be bound to an author context",
            ));
        }
        if let Some(source) = &original_source {
            source.check(ctx)?;
        }
        if matches!(
            intent,
            RuntimeIntent::Start { .. }
                | RuntimeIntent::TestUi { .. }
                | RuntimeIntent::HeadlessGraphTrial { .. }
        ) {
            ctx.admission.check(OperationClass::AuthorFreeze)?;
        }
        self.ensure_operation_slot(&request_id)?;
        self.ensure_idle_for_operation(ctx)?;
        let operation = intent.operation();
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        if intent.run().is_some_and(|run| {
            ctx.runtime_access
                .as_ref()
                .is_none_or(|access| access.run != run)
        }) {
            return Err(BridgeError::new(
                "stale_run",
                "the exact requested run has retired",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "editor has no project"))?;
        let revision = match &original_source {
            Some(source) => source.published_revision,
            None => cell_project::ProjectRevision::new(
                session
                    .current_explorer_snapshot()
                    .map_err(BridgeError::from)?
                    .generation,
            ),
        };
        if matches!(intent,RuntimeIntent::Start{expected_revision,..} | RuntimeIntent::TestUi{expected_revision,..} if expected_revision!=revision)
        {
            return Err(BridgeError::new(
                "revision_conflict",
                "start requires the exact current project revision",
            ));
        }
        if let RuntimeIntent::HeadlessGraphTrial { selection } = &intent {
            if selection.project != session.manifest().project_id
                || selection.project_revision != revision
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "trial selection differs from original project baseline",
                ));
            }
        }
        let access = ctx.runtime_access.clone();
        if access
            .as_ref()
            .is_some_and(|a| a.assets.is_empty() || a.assets.len() > 4096)
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "invalid frozen runtime closure",
            ));
        }
        // A checked start retains the exact lease validated by dispatch. Do not
        // recapture a later author cursor even if Published Revision is unchanged.
        let source = match original_source {
            Some(source) => {
                source.check(ctx)?;
                source
            }
            None => SourceLease::capture(session.clone(), ctx.session_generation)?,
        };
        let project = source.project;
        let generation = ctx.session_generation;
        let operation_context = cell_storage::OperationContext::default()
            .with_priority(cell_storage::OperationPriority::High);
        self.runtime_preflights.insert(
            request_id.clone(),
            (
                generation,
                access.as_ref().map(|access| access.run),
                project,
                operation_context.clone(),
            ),
        );
        self.insert_pending_receipt(request_id.clone(), generation);
        if let RuntimeIntent::Debug { control } = &intent {
            self.private_debug_receipts.insert(
                request_id.clone(),
                PrivateDebugReceipt {
                    run: control.run(),
                    generation,
                    host_generation: control.lease().map(|lease| lease.host_generation),
                },
            );
        }
        self.in_flight = true;
        self.mutating = false; // Runtime effects never hold author writer/History busy.
        let panic_source = source.clone();
        let panic_intent = intent.clone();
        let panic_access = access.clone();
        self.spawn_completion(
            request_id.clone(),
            project,
            generation,
            operation.to_owned(),
            move || {
                let check = (|| {
                    let source_deadline = Instant::now() + Duration::from_secs(30);
                    if freezes_author {
                        source.check_state_on_worker(&operation_context, source_deadline)?;
                    }
                    pollster::block_on(async {
                        operation_context
                            .check(0)
                            .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                        if let Some(access) = &access {
                            let assets = access
                                .assets
                                .iter()
                                .copied()
                                .collect::<std::collections::BTreeSet<_>>()
                                .into_iter()
                                .collect::<Vec<_>>();
                            if session.document_session().is_some() {
                                crate::run_input::read_with_backoff(&operation_context, || {
                                    std::future::ready(
                                        session.authorize_asset_views(project, &assets, revision),
                                    )
                                })
                                .await
                                .map_err(BridgeError::from)?;
                            } else if !assets.is_empty() {
                                let entries =
                                    crate::run_input::read_with_backoff(&operation_context, || {
                                        session.read_asset_metadata_batch(
                                            project,
                                            assets.clone(),
                                            revision,
                                        )
                                    })
                                    .await
                                    .map_err(BridgeError::from)?;
                                let returned = entries
                                    .iter()
                                    .map(|entry| entry.asset)
                                    .collect::<std::collections::BTreeSet<_>>();
                                if entries.len() != assets.len()
                                    || returned.len() != entries.len()
                                    || returned.iter().copied().ne(assets.iter().copied())
                                {
                                    return Err(BridgeError::new(
                                        "runtime_rejected",
                                        "runtime authorization batch returned an incomplete or different asset set",
                                    ));
                                }
                            }
                            operation_context
                                .check(0)
                                .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                        } else if let RuntimeIntent::HeadlessGraphTrial { selection } = &intent {
                            crate::run_input::read_with_backoff(&operation_context, || {
                                session.read_asset_metadata(project, selection.asset, revision)
                            })
                            .await
                            .map_err(BridgeError::from)?;
                        } else if let RuntimeIntent::TestUi { asset, .. } = &intent {
                            crate::run_input::read_with_backoff(&operation_context, || {
                                session.read_asset_metadata(project, *asset, revision)
                            })
                            .await
                            .map_err(BridgeError::from)?;
                        } else {
                            // No live run. Query main policy and assignment via the formal authorized port.
                            let query = cell_project::ProjectEntrypointQuery {
                                project,
                                expected_revision: revision,
                                role: "main".into(),
                            };
                            crate::run_input::read_with_backoff(&operation_context, || {
                                session.query_entrypoint(query.clone())
                            })
                            .await
                            .map_err(BridgeError::from)?;
                        }
                        operation_context
                            .check(0)
                            .map_err(|error| BridgeError::new("cancelled", error.to_string()))?;
                        Ok(())
                    })?;
                    if freezes_author {
                        source.check_state_on_worker(&operation_context, source_deadline)?;
                    }
                    Ok(())
                })();
                Finished::Runtime {
                    source,
                    intent,
                    access,
                    expected_revision: revision,
                    check,
                }
            },
            move || Finished::Runtime {
                source: panic_source,
                intent: panic_intent,
                access: panic_access,
                expected_revision: revision,
                check: Err(BridgeError::new(
                    "internal",
                    "runtime authorization provider panicked",
                )),
            },
        );
        Self::pending_reply(&request_id, generation)
    }
}


