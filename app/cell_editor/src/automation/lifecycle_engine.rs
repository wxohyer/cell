//! One expected Provider transition can transfer its own minimal lifecycle receipt.
//! Other retired generation payloads are never rebound or disclosed.
use super::*;
impl Automation {
    pub(super) fn start_lifecycle(
        &mut self,
        intent: super::super::ProjectIntent,
        id: String,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        intent.validate()?;
        if intent.generation() != ctx.session_generation {
            return Err(BridgeError::new(
                "instance_changed",
                "project lifecycle expected_session_generation has retired",
            ));
        }
        if self.receipts.contains_key(&id) || self.tombstones.contains_key(&id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original operation; never replay lifecycle create",
            )
            .with_operation(id));
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new(
                "busy",
                "a Host or project operation is active",
            ));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|r| r.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        let operation = intent.operation().to_owned();
        if !(ctx.authorize)(&operation, &[]) {
            return denied();
        }
        if self.has_unresolved_project_results() {
            return Err(BridgeError::new(
                "unknown",
                "retain and reconcile original import/publication before switching this Session",
            ));
        }
        if !self.imports.is_empty() {
            self.queue_prepared_import_cleanup();
            self.schedule_import_cleanup();
            return Err(BridgeError::new(
                "busy",
                "original import cleanup must drain before a Provider transition",
            ));
        }
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: ctx.session_generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            host(ViewIntent::Project {
                operation: id.clone(),
                control: intent,
            })
        }))
        .unwrap_or_else(|_| {
            Err(BridgeError::new(
                "unknown",
                "lifecycle Host panicked; inspect original target, never retry Create",
            ))
        });
        if let Ok(value) = &result {
            if value["project_pending"] == true {
                let sequence=value["sequence"].as_u64().filter(|s|*s>0).ok_or_else(||BridgeError::new("unknown","Host accepted lifecycle without a definite tracking sequence; do not retry"));
                match sequence {
                    Ok(sequence) => {
                        self.lifecycle_pending
                            .insert(id.clone(), (ctx.session_generation, sequence, operation));
                    }
                    Err(error) => {
                        self.receipts.get_mut(&id).unwrap().state = OperationState::Failed { error }
                    }
                }
            } else {
                self.receipts.get_mut(&id).unwrap().state = terminal(result);
            }
        } else {
            self.receipts.get_mut(&id).unwrap().state = terminal(result);
        }
        Ok(
            json!({"operation":id,"session_generation":ctx.session_generation,"receipt":self.receipts[&id].state}),
        )
    }
    pub(super) fn poll_lifecycle(
        &mut self,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        if self.in_flight || ctx.busy {
            return;
        }
        for (id, (origin, sequence, operation)) in self.lifecycle_pending.clone() {
            let result = if !(ctx.authorize)(&operation, &[]) {
                denied()
            } else {
                host(ViewIntent::ProjectPoll { sequence })
            };
            if matches!(&result,Ok(v) if v["project_pending"]==true)
                || matches!(&result,Err(e) if e.code=="busy")
            {
                continue;
            }
            self.lifecycle_pending.remove(&id);
            let (generation, result) = if ctx.session_generation == origin {
                (origin, result)
            } else {
                // Only the original Host sequence may prove this exact expected switch.
                match result {
                    Ok(value)
                        if value["sequence"].as_u64() == Some(sequence)
                            && value["session_generation"].as_u64()
                                == Some(ctx.session_generation)
                            && serde_json::from_value::<db::ProjectId>(
                                value["project"].clone(),
                            )
                            .ok()
                                == ctx.session.as_ref().map(|s| s.manifest().project_id)
                            && matches!(value["status"].as_str(), Some("created" | "opened")) =>
                    {
                        // A rebind authorizes only this transition's minimal metadata.
                        (
                            ctx.session_generation,
                            Ok(
                                json!({"sequence":sequence,"session_generation":ctx.session_generation,"project":value["project"],"status":value["status"]}),
                            ),
                        )
                    }
                    Err(error)
                        if matches!(
                            error.code.as_str(),
                            "unknown" | "transport" | "storage_unavailable"
                        ) =>
                    {
                        (origin, Err(error))
                    }
                    _ => (
                        origin,
                        Err(BridgeError::new(
                            "instance_changed",
                            "lifecycle result could not prove the expected project transition; no old payload disclosed",
                        )),
                    ),
                }
            };
            let state = terminal(result);
            let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                .map(|b| b.len())
                .unwrap_or(MAX_RESULT_BYTES);
            self.receipts.insert(
                id,
                Receipt {
                    generation,
                    state,
                    bytes,
                    changed: Instant::now(),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    fn context(session: &ProjectSessionHandle, generation: u64) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: generation,
            runtime_access: None,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            authorize: &|_, _| true,
        }
    }
    #[test]
    fn only_expected_provider_transition_rebinds_its_receipt_and_remains_single_consumption() {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let old = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Old".into(),
            locator: Some(ProjectLocator::DesktopPath(temp.path().join("Old.cell"))),
        }))
        .unwrap();
        let new = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "New".into(),
            locator: Some(ProjectLocator::DesktopPath(temp.path().join("New.cell"))),
        }))
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let intent = super::super::super::ProjectIntent::Open {
            locator: ProjectLocator::DesktopPath(temp.path().join("New.cell")),
            access: cell_project::ProjectAccessMode::Writable,
            expected_session_generation: 0,
        };
        app.start_lifecycle(intent.clone(), id.clone(), &context(&old, 0), &mut |view| {
            assert!(matches!(view, ViewIntent::Project { .. }));
            Ok(json!({"project_pending":true,"sequence":3}))
        })
        .unwrap();
        assert!(app.acknowledge(&id, 0).is_err());
        assert_eq!(
            app.start_project(
                Request::Catalog {
                    query: cell_project::ProjectAssetQuery::new(old.manifest().project_id)
                },
                uuid::Uuid::new_v4().to_string(),
                &context(&old, 0),
                None
            )
            .unwrap_err()
            .code,
            "busy",
            "same Host pump must not schedule work against the retiring project before ctx refresh"
        );
        app.pump(context(&new,1),&mut |view|{assert!(matches!(view,ViewIntent::ProjectPoll{sequence:3}));Ok(json!({"sequence":3,"session_generation":1,"project":new.manifest().project_id,"status":"opened","private_old_payload":"must not transfer"}))});
        assert_eq!(app.receipts[&id].generation, 1);
        assert!(
            !serde_json::to_string(&app.receipts[&id].state)
                .unwrap()
                .contains("must not transfer")
        );
        assert!(matches!(
            app.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        let mut next = intent;
        match &mut next {
            super::super::super::ProjectIntent::Open {
                expected_session_generation,
                ..
            } => *expected_session_generation = 1,
            _ => unreachable!(),
        }
        assert_eq!(
            app.start_lifecycle(next, id.clone(), &context(&new, 1), &mut |_| panic!(
                "duplicate lifecycle must not reexecute"
            ))
            .unwrap_err()
            .code,
            "already_submitted"
        );
        app.acknowledge(&id, 1).unwrap();
        app.acknowledge(&id, 1).unwrap();
    }
    #[test]
    fn wrong_sequence_cannot_rebind_old_payload_to_an_unrelated_project() {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "P".into(),
                    locator: Some(ProjectLocator::DesktopPath(temp.path().join("P.cell"))),
                }),
        )
        .unwrap();
        let mut app = Automation::start(Arc::new(|| {})).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        app.lifecycle_pending
            .insert(id.clone(), (0, 7, "project.open".into()));
        app.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        app.pump(context(&session,1),&mut |_|Ok(json!({"sequence":8,"session_generation":1,"project":session.manifest().project_id,"private_old_payload":"must not be retained"})));
        assert_eq!(app.receipts[&id].generation, 0);
        assert!(
            !serde_json::to_string(&app.receipts[&id].state)
                .unwrap()
                .contains("must not be retained")
        );
        assert!(app.acknowledge(&id, 1).is_err());
    }
}
