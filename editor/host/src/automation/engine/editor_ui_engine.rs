//! Independent input lane: EUI consumption is not a Project author receipt.
use super::*;
use crate::automation::editor_ui_protocol::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorUiAccess {
    Observe,
    Perform,
    SelectNode,
}
impl EditorUiAccess {
    fn operation(self) -> &'static str {
        match self {
            Self::Observe => "editor.ui.observe",
            Self::Perform => "editor.ui.perform",
            Self::SelectNode => "editor.ui.select_node",
        }
    }
}
#[derive(Clone)]
/// Opaque Host authority carried by the public routing enum. Only Engine can mint it.
pub struct FrozenEditorUiSource {
    source: SourceLease,
    context: EditorUiContext,
    access: EditorUiAccess,
    deadline: Option<Instant>,
    live: Arc<AtomicBool>,
    authorized: Arc<AtomicBool>,
}
impl std::fmt::Debug for FrozenEditorUiSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrozenEditorUiSource")
            .field("context", &self.context)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}
impl FrozenEditorUiSource {
    pub fn context(&self) -> &EditorUiContext {
        &self.context
    }
    pub fn request_deadline(&self) -> Option<Instant> {
        self.deadline
    }
    pub fn retire(&self) {
        self.live.store(false, Ordering::Release);
    }
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Acquire) && self.authorized.load(Ordering::Acquire)
    }
    pub fn is_perform(&self) -> bool {
        self.access == EditorUiAccess::Perform
    }
    /// Fresh write authority supplements, and never refreshes, an observed baseline.
    pub fn same_origin_scope(&self, other: &Self) -> bool {
        self.context == other.context
            && self.source.project == other.source.project
            && self.source.generation == other.source.generation
            && self.source.published_revision == other.source.published_revision
            && self.source.author_cursor == other.source.author_cursor
            && ProjectSessionHandle::ptr_eq(&self.source.session, &other.source.session)
    }
    pub fn is_bound_to(&self, session: Option<&ProjectSessionHandle>, generation: u64) -> bool {
        self.source.generation == generation
            && session.is_some_and(|s| {
                ProjectSessionHandle::ptr_eq(s, &self.source.session)
                    && s.manifest().project_id == self.source.project
            })
    }
    fn check_origin(&self, ctx: &HostContext<'_>) -> Result<(), BridgeError> {
        if self.source.generation != ctx.session_generation
            || ctx.session.as_ref().is_none_or(|s| {
                !ProjectSessionHandle::ptr_eq(s, &self.source.session)
                    || s.manifest().project_id != self.source.project
            })
        {
            return Err(editor_error("instance_changed"));
        }
        Ok(())
    }
    fn check_live_source(&self) -> Result<(), BridgeError> {
        if !self.is_live() {
            return Err(editor_error("stale_observation"));
        }
        self.source.check_state_port().map_err(|error| {
            if error.code() == cell_project::ProjectSessionErrorCode::RevisionConflict {
                editor_error("revision_conflict")
            } else {
                editor_authorization_error(error)
            }
        })
    }
    pub fn validate_before_dispatch(&self, now: &EditorUiGuardState) -> Result<(), BridgeError> {
        if !now.live
            || now.session_generation != self.source.generation
            || now
                .session
                .as_ref()
                .is_none_or(|s| !ProjectSessionHandle::ptr_eq(s, &self.source.session))
            || now.context != Some(self.context)
        {
            self.retire();
            return Err(editor_error("instance_changed"));
        }
        self.check_live_source()?;
        // Observe admission is checked by the Host pending request. Once it
        // captures a view, that observation has its own capture-time lease;
        // its later readback must not expire at the earlier admission limit.
        if self.access != EditorUiAccess::Observe
            && self.deadline.is_some_and(|d| Instant::now() >= d)
        {
            self.retire();
            return Err(editor_error("timeout"));
        }
        if now.foreign_author_pending {
            return Err(editor_error("busy"));
        }
        self.source
            .session
            .authorize_asset_views(
                self.context.project,
                &[self.context.asset],
                self.source.asset_revision()?,
            )
            .map_err(editor_authorization_error)?;
        if self.access == EditorUiAccess::Perform
            && (!now.project_writable
                || !now.perform_authorized_now
                || !writes_enabled()
                || self
                    .source
                    .session
                    .access_mode()
                    .map_err(editor_authorization_error)?
                    != cell_project::ProjectAccessMode::Writable)
        {
            return Err(editor_error("permission_denied"));
        }
        self.check_live_source()
    }
}
fn editor_authorization_error(error: cell_project::ProjectSessionPortError) -> BridgeError {
    // A contended resource lock is a transient read failure, not revocation.
    // Keep all other authorization failures private and fail closed.
    editor_error(
        if error.code() == cell_project::ProjectSessionErrorCode::Busy {
            "busy"
        } else {
            "permission_denied"
        },
    )
}
fn writes_enabled() -> bool {
    std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|s| s == "1")
}
pub(super) fn editor_error(code: &str) -> BridgeError {
    let message = match code {
        "busy" => "editor UI is busy",
        "instance_changed" => "editor UI source retired",
        "revision_conflict" => "editor UI source changed",
        "permission_denied" => {
            "editor UI permission unavailable; original input may already be consumed; read only the original operation, never replay"
        }
        "stale_observation" => "editor UI observation is no longer valid",
        "timeout" => "editor UI input expired without a settled frame",
        "input_unhandled" => {
            "editor UI input did not complete; focus or scroll may have changed; read original operation, never replay"
        }
        "budget_exceeded" => "editor UI budget exceeded",
        _ => "editor UI request was rejected",
    };
    BridgeError::new(code, message)
}
fn requirement(c: EditorUiContext) -> AuthorizationRequirement {
    let scope = "project"
        .parse::<cell_permission::ScopePath>()
        .expect("constant scope")
        .child(c.project.to_string())
        .expect("typed project")
        .child("asset")
        .expect("constant segment")
        .child(c.asset.to_string())
        .expect("typed asset");
    AuthorizationRequirement {
        capability: "asset.view".parse().unwrap(),
        scope,
    }
}

#[derive(Clone)]
pub(super) struct EditorUiPrivateReceipt {
    source: Option<FrozenEditorUiSource>,
    access: EditorUiAccess,
    observation: Option<String>,
}
pub(super) struct EditorUiLane {
    operation: String,
    generation: u64,
    sequence: Option<u64>,
    deadline: Instant,
    source: FrozenEditorUiSource,
    retiring: bool,
}

impl Automation {
    pub(super) fn start_editor_ui(
        &mut self,
        intent: EditorUiHostIntent,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        intent.validate()?;
        if self.receipts.contains_key(&id) || self.tombstones.contains_key(&id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query the original editor UI operation",
            )
            .with_operation(id));
        }
        if self.editor_ui_lane.is_some()
            || self.in_flight
            || ctx.busy
            || !self.lifecycle_pending.is_empty()
        {
            return Err(editor_error("busy"));
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.values().map(|r| r.bytes).sum::<usize>() + EDITOR_UI_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(editor_error("budget_exceeded"));
        }
        let c = intent.context();
        let operation = intent.operation();
        let access = match intent {
            EditorUiHostIntent::Observe { .. } => EditorUiAccess::Observe,
            EditorUiHostIntent::Perform { .. } => EditorUiAccess::Perform,
            EditorUiHostIntent::SelectNode { .. } => EditorUiAccess::SelectNode,
        };
        if !(ctx.authorize)(operation, &[requirement(c)])
            || (access == EditorUiAccess::Perform && !writes_enabled())
        {
            return denied();
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| editor_error("instance_changed"))?;
        let source = SourceLease::capture(session, ctx.session_generation)?;
        source.check(ctx)?;
        if c.project != source.project || c.project_revision != source.asset_revision()? {
            return Err(editor_error("revision_conflict"));
        }
        let proof = FrozenEditorUiSource {
            source: source.clone(),
            context: c,
            access,
            deadline: Some(
                Instant::now()
                    + match access {
                        EditorUiAccess::Observe => EDITOR_UI_OBSERVE_TTL,
                        _ => EDITOR_UI_INPUT_TTL,
                    },
            ),
            live: Arc::new(AtomicBool::new(true)),
            authorized: Arc::new(AtomicBool::new(false)),
        };
        self.private_editor_ui_receipts.insert(
            id.clone(),
            EditorUiPrivateReceipt {
                source: Some(proof.clone()),
                access,
                observation: None,
            },
        );
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: ctx.session_generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        // An observation may await the next ordinary frame while the semantics
        // index is dirty. It shares the single Host lane, without an author lock
        // or an EUI input; only actual observation completion mints generation.
        self.editor_ui_lane = Some(EditorUiLane {
            operation: id.clone(),
            generation: ctx.session_generation,
            sequence: None,
            deadline: proof
                .deadline
                .expect("Engine proof keeps the original request deadline"),
            source: proof.clone(),
            retiring: false,
        });
        self.in_flight = true;
        self.mutating = false;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        let generation = ctx.session_generation;
        let worker_id = id.clone();
        std::thread::spawn(move || {
            let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(source.session.read_asset_metadata(
                    source.project,
                    c.asset,
                    source.asset_revision()?,
                ))
                .map(|_| ())
                .map_err(|e| editor_error(&BridgeError::from(e).code))
            }))
            .unwrap_or_else(|_| Err(editor_error("permission_denied")));
            let _ = tx.send(Completion {
                id: worker_id,
                project: source.project,
                generation,
                operation: operation.into(),
                result: Finished::EditorUi {
                    proof,
                    intent,
                    check,
                },
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
    pub(super) fn finish_editor_ui(
        &mut self,
        c: Completion,
        ctx: &HostContext<'_>,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        self.in_flight = false;
        self.mutating = false;
        let Finished::EditorUi {
            proof,
            intent,
            check,
        } = c.result
        else {
            unreachable!()
        };
        if !matches!(
            self.receipts.get(&c.id).map(|r| &r.state),
            Some(OperationState::Pending)
        ) {
            return;
        }
        let result = (|| {
            check?;
            proof.check_origin(ctx)?;
            proof.source.check(ctx)?;
            if ctx.busy {
                return Err(editor_error("busy"));
            }
            if !(ctx.authorize)(intent.operation(), &[requirement(proof.context)]) {
                return Err(editor_error("permission_denied"));
            }
            proof.authorized.store(true, Ordering::Release);
            view(ViewIntent::EditorUi {
                operation: c.id.clone(),
                source: proof.clone(),
                intent,
            })
        })();
        self.record_editor_ui_result(&c.id, c.generation, result);
    }
    fn record_editor_ui_result(&mut self, id: &str, generation: u64, result: Reply) {
        if let Err(error) = &result {
            log::debug!(target: "cell_editor_bridge", "Inspector operation rejected: {} ({})", error.code, error.message);
        }
        if let Ok(v) = &result {
            if v.get("editor_ui_pending") == Some(&Value::Bool(true)) {
                if let (Some(lane), Some(sequence)) =
                    (self.editor_ui_lane.as_mut(), v["sequence"].as_u64())
                {
                    if lane.operation == id {
                        lane.sequence = Some(sequence);
                        return;
                    }
                }
                self.finish_editor_ui_terminal(id, generation, Err(editor_error("internal")));
                return;
            }
        }
        let result = result.and_then(|v| {
            encode_bounded(&v, EDITOR_UI_RESULT_BYTES)?;
            let Some(h) = self.private_editor_ui_receipts.get_mut(id) else {
                return Err(editor_error("instance_changed"));
            };
            match h.access {
                EditorUiAccess::Observe => {
                    let g = v["generation"]
                        .as_str()
                        .ok_or_else(|| editor_error("internal"))?;
                    validate_generation(g)?;
                    if v["observation_kind"] != "blueprint_inspector"
                        || v["context"]
                            != json!(
                                h.source
                                    .as_ref()
                                    .ok_or_else(|| editor_error("instance_changed"))?
                                    .context
                            )
                    {
                        return Err(editor_error("internal"));
                    }
                    h.observation = Some(g.into());
                }
                EditorUiAccess::Perform => {
                    if v["status"] != "ui_consumed"
                        || v["dispatched"] != true
                        || v["author_acceptance"] != "not_reported"
                    {
                        return Err(editor_error("internal"));
                    }
                    return EditorUiHostReply::ui_consumed().into_reply();
                }
                EditorUiAccess::SelectNode => {
                    if v["status"] != "selected" { return Err(editor_error("internal")); }
                    let target:cell_semantics::SemanticRef=serde_json::from_value(v["selected"].clone()).map_err(|_|editor_error("internal"))?;
                    let (owner,graph,_)=blueprint_editor::parse_node_target(&target).ok_or_else(||editor_error("internal"))?;
                    let context=h.source.as_ref().ok_or_else(||editor_error("instance_changed"))?.context;
                    if owner!=context.asset.into_raw() || graph!=context.graph {return Err(editor_error("internal"));}
                    return Ok(json!({"status":"selected","selected":target,"author_acceptance":"not_reported","retry_safe":false}));
                }
            }
            Ok(v)
        });
        self.finish_editor_ui_terminal(id, generation, result.map_err(|e| editor_error(&e.code)));
    }
    fn finish_editor_ui_terminal(&mut self, id: &str, generation: u64, result: Reply) {
        let mut state = terminal(result.map_err(|e| e.with_operation(id.to_owned())));
        #[derive(serde::Serialize)]
        struct Delivery<'a> {
            operation: &'a str,
            session_generation: u64,
            receipt: &'a OperationState,
            retry_safe: bool,
        }
        let mut encoded = encode_bounded(
            &Delivery {
                operation: id,
                session_generation: generation,
                receipt: &state,
                retry_safe: false,
            },
            EDITOR_UI_RESULT_BYTES,
        );
        if encoded.is_err() {
            state = terminal(Err(
                editor_error("budget_exceeded").with_operation(id.to_owned())
            ));
            encoded = encode_bounded(
                &Delivery {
                    operation: id,
                    session_generation: generation,
                    receipt: &state,
                    retry_safe: false,
                },
                EDITOR_UI_RESULT_BYTES,
            );
        }
        let bytes = encoded.map(|b| b.len()).unwrap_or(EDITOR_UI_RESULT_BYTES);
        self.receipts.insert(
            id.into(),
            Receipt {
                generation,
                bytes,
                state,
                changed: Instant::now(),
            },
        );
        if self
            .editor_ui_lane
            .as_ref()
            .is_some_and(|l| l.operation == id)
        {
            self.editor_ui_lane = None;
        }
    }
    pub(super) fn poll_editor_ui(
        &mut self,
        ctx: &HostContext<'_>,
        view: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        for (id, h) in self.private_editor_ui_receipts.iter_mut() {
            if h.source
                .as_ref()
                .is_some_and(|s| s.check_origin(ctx).is_err())
            {
                if let Some(s) = h.source.take() {
                    s.retire();
                }
                if h.access == EditorUiAccess::Observe {
                    if let Some(receipt) = self.receipts.get_mut(id) {
                        if !matches!(receipt.state, OperationState::Pending) {
                            receipt.state = terminal(Err(editor_error("instance_changed")));
                            receipt.bytes = encode_bounded(&receipt.state, EDITOR_UI_RESULT_BYTES)
                                .map(|b| b.len())
                                .unwrap_or(EDITOR_UI_RESULT_BYTES);
                        }
                    }
                }
            }
        }
        self.private_editor_ui_receipts
            .retain(|id, _| self.receipts.contains_key(id));
        let Some(mut lane) = self.editor_ui_lane.take() else {
            return;
        };
        let result = if let Some(sequence) = lane.sequence {
            view(ViewIntent::EditorUiPoll {
                operation: lane.operation.clone(),
                sequence,
            })
        } else {
            Ok(json!({"editor_ui_pending":true}))
        };
        if matches!(&result,Ok(v) if v["editor_ui_pending"]==true) {
            if !lane.retiring
                && (Instant::now() >= lane.deadline || lane.source.check_origin(ctx).is_err())
            {
                lane.source.retire();
                if let Some(sequence) = lane.sequence {
                    // A cancelled ticket may still occupy Runtime's queue. Keep
                    // the input lane until Host confirms consumption/drop.
                    lane.retiring = true;
                    let _ = view(ViewIntent::EditorUiRetire {
                        operation: lane.operation.clone(),
                        sequence,
                    });
                    // Retirement acknowledgement is not a drain acknowledgement.
                    // Only subsequent Poll can release this lane.
                } else {
                    self.finish_editor_ui_terminal(
                        &lane.operation,
                        lane.generation,
                        Err(editor_error("timeout")),
                    );
                    return;
                }
            }
            self.editor_ui_lane = Some(lane);
        } else {
            let id = lane.operation;
            self.record_editor_ui_result(&id, lane.generation, result);
        }
    }
}
#[path = "editor_ui_readback.rs"]
mod readback;

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator,
    };
    fn fixture() -> (
        tempfile::TempDir,
        ProjectSessionHandle,
        Automation,
        EditorUiContext,
    ) {
        let tmp = tempfile::tempdir().unwrap();
        let session = {
            let _path = tmp.path().join("Lease.cell");
            let _provider = DesktopProjectStoreProvider::with_user_state_root(tmp.path().join("state"));
            let _source = pollster::block_on(
                cell_project::ProjectLifecycleCommands::trusted_local(&_provider)
                    .create_document_project(
                        ProjectCreateRequest {
                            name: "Editor UI lease".into(),
                            locator: Some(ProjectLocator::DesktopPath(_path.clone())),
                        },
                        cell_project::ProjectDocumentInitialState { main: None, assets: Vec::new() },
                    ),
            )
            .unwrap();
            let _session: ProjectSessionHandle = std::sync::Arc::new(crate::document_port::SelectedDocumentPort::mount(
                _source,
                None,
                Some(_path),
                std::time::Instant::now(),
            )
            .unwrap());
            _session
        };
        let source = SourceLease::capture(session.clone(), 0).unwrap();
        let c = EditorUiContext {
            project: source.project,
            asset: cell_id::SystemIdGenerator.generate(),
            graph: blueprint_editor::GraphTarget::Definition {
                definition: cell_id::SystemIdGenerator.generate(),
                graph: cell_id::SystemIdGenerator.generate(),
            },
            project_revision: source.published_revision,
            document_revision: 1,
        };
        (tmp, session, Automation::start(Arc::new(|| {})).unwrap(), c)
    }
    fn context(s: &ProjectSessionHandle) -> HostContext<'_> {
        HostContext {
            session: Some(s.clone()),
            session_generation: 0,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            runtime_access: None,
            authorize: &|_, _| true,
        }
    }
    fn source(
        s: &ProjectSessionHandle,
        c: EditorUiContext,
        access: EditorUiAccess,
    ) -> FrozenEditorUiSource {
        FrozenEditorUiSource {
            source: SourceLease::capture(s.clone(), 0).unwrap(),
            context: c,
            access,
            deadline: Some(
                Instant::now()
                    + match access {
                        EditorUiAccess::Observe => EDITOR_UI_OBSERVE_TTL,
                        _ => EDITOR_UI_INPUT_TTL,
                    },
            ),
            live: Arc::new(AtomicBool::new(true)),
            authorized: Arc::new(AtomicBool::new(true)),
        }
    }
    fn register(a: &mut Automation, id: &str, p: FrozenEditorUiSource) {
        a.private_editor_ui_receipts.insert(
            id.into(),
            EditorUiPrivateReceipt {
                access: p.access,
                source: Some(p),
                observation: None,
            },
        );
        a.receipts.insert(
            id.into(),
            Receipt {
                generation: 0,
                bytes: 0,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
    }
    #[test]
    fn editor_ui_proofs_compare_origin_but_require_fresh_perform_access() {
        let (_tmp, s, _a, c) = fixture();
        let read = source(&s, c, EditorUiAccess::Observe);
        let write = source(&s, c, EditorUiAccess::Perform);
        assert!(read.same_origin_scope(&write));
        assert!(!read.is_perform());
        assert!(write.is_perform());
        assert!(!Arc::ptr_eq(&read.live, &write.live));
        let mut altered = write.clone();
        altered.context.document_revision += 1;
        assert!(!read.same_origin_scope(&altered));
        let mut altered = write.clone();
        altered.source.generation += 1;
        assert!(!read.same_origin_scope(&altered));
        let (_other, tmp_session, _, _) = fixture();
        let mut altered = write.clone();
        altered.source.session = tmp_session;
        assert!(!read.same_origin_scope(&altered));
        read.retire();
        assert!(!read.is_live());
        assert!(write.is_live());
    }
    #[test]
    fn editor_ui_ack_releases_receipt_without_revoking_host_observation() {
        let (_tmp, s, mut a, c) = fixture();
        let p = source(&s, c, EditorUiAccess::Observe);
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, p.clone());
        a.record_editor_ui_result(&id,0,Ok(json!({"observation_kind":"blueprint_inspector","context":c,"generation":"opaque-host-lease","nodes":[],"options":[]})));
        assert!(matches!(
            a.receipts[&id].state,
            OperationState::Completed { .. }
        ));
        a.acknowledge(&id, 0).unwrap();
        assert!(!a.private_editor_ui_receipts.contains_key(&id));
        assert!(p.is_live());
        assert!(
            !serde_json::to_string(&a.tombstones[&id].summary)
                .unwrap()
                .contains("opaque-host-lease")
        );
    }
    #[test]
    fn editor_ui_terminal_consumption_whitelists_metadata_and_private_errors() {
        let (_tmp, s, mut a, c) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, source(&s, c, EditorUiAccess::Perform));
        a.record_editor_ui_result(&id,0,Ok(json!({"status":"ui_consumed","dispatched":true,"author_acceptance":"not_reported","value":"private-input","untrusted":"do-not-echo"})));
        let OperationState::Completed { result } = &a.receipts[&id].state else {
            panic!()
        };
        assert_eq!(
            result,
            &EditorUiHostReply::ui_consumed().into_reply().unwrap()
        );
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, source(&s, c, EditorUiAccess::Perform));
        a.record_editor_ui_result(
            &id,
            0,
            Err(BridgeError::new("input_conflict", "private-input")),
        );
        assert!(
            !serde_json::to_string(&a.receipts[&id].state)
                .unwrap()
                .contains("private-input")
        );
    }
    #[test]
    fn editor_ui_expired_queued_lane_stays_reserved_until_host_drain_without_replay() {
        let (_tmp, s, mut a, c) = fixture();
        let p = source(&s, c, EditorUiAccess::Perform);
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, p.clone());
        a.editor_ui_lane = Some(EditorUiLane {
            operation: id.clone(),
            generation: 0,
            sequence: Some(41),
            deadline: Instant::now() - Duration::from_secs(1),
            source: p.clone(),
            retiring: false,
        });
        let mut polls = 0;
        let mut retires = 0;
        a.poll_editor_ui(&context(&s), &mut |intent| match intent {
            ViewIntent::EditorUiPoll { sequence: 41, .. } => {
                polls += 1;
                Ok(json!({"editor_ui_pending":true,"sequence":41}))
            }
            ViewIntent::EditorUiRetire { sequence: 41, .. } => {
                retires += 1;
                Ok(json!({"retired":true}))
            }
            _ => panic!("input was replayed"),
        });
        assert_eq!((polls, retires), (1, 1));
        assert!(a.editor_ui_lane.as_ref().unwrap().retiring);
        assert!(!p.is_live());
        assert!(!a.is_mutating());
        assert!(a.has_work());
        a.poll_editor_ui(&context(&s), &mut |intent| match intent {
            ViewIntent::EditorUiPoll { .. } => Ok(json!({"editor_ui_pending":true,"sequence":41})),
            _ => panic!("retirement or input replayed"),
        });
        assert!(a.editor_ui_lane.is_some());
        assert!(matches!(a.receipts[&id].state, OperationState::Pending));
        a.poll_editor_ui(&context(&s), &mut |intent| match intent {
            ViewIntent::EditorUiPoll { .. } => Err(editor_error("timeout")),
            _ => panic!(),
        });
        assert!(a.editor_ui_lane.is_none());
        assert!(matches!(
            a.receipts[&id].state,
            OperationState::Failed { .. }
        ));
        assert_eq!(
            a.start_editor_ui(
                EditorUiHostIntent::Observe {
                    context: c,
                    expected_generation: None
                },
                id,
                &context(&s)
            )
            .unwrap_err()
            .code,
            "already_submitted"
        );
    }
    #[test]
    fn editor_ui_dirty_index_observe_waits_normal_frame_before_minting_generation() {
        let (_tmp, s, mut a, c) = fixture();
        let p = source(&s, c, EditorUiAccess::Observe);
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, p.clone());
        a.editor_ui_lane = Some(EditorUiLane {
            operation: id.clone(),
            generation: 0,
            sequence: None,
            deadline: Instant::now() + EDITOR_UI_OBSERVE_TTL,
            source: p,
            retiring: false,
        });
        a.record_editor_ui_result(&id, 0, Ok(json!({"editor_ui_pending":true,"sequence":8})));
        assert_eq!(a.editor_ui_lane.as_ref().unwrap().sequence, Some(8));
        assert!(a.private_editor_ui_receipts[&id].observation.is_none());
        assert!(matches!(a.receipts[&id].state, OperationState::Pending));
        assert!(!a.is_mutating());
        a.poll_editor_ui(&context(&s),&mut |intent|match intent {ViewIntent::EditorUiPoll{sequence:8,..}=>Ok(json!({"observation_kind":"blueprint_inspector","context":c,"generation":"actual-frame-observation","nodes":[],"options":[]})),_=>panic!("observation must not replay an input")});
        assert!(a.editor_ui_lane.is_none());
        assert_eq!(
            a.private_editor_ui_receipts[&id].observation.as_deref(),
            Some("actual-frame-observation")
        );
    }
    #[test]
    fn editor_ui_source_retirement_removes_private_origin_and_pending_lane_cancels_once() {
        let (_tmp, s, mut a, c) = fixture();
        let p = source(&s, c, EditorUiAccess::Observe);
        let id = uuid::Uuid::new_v4().to_string();
        register(&mut a, &id, p.clone());
        let mut ctx = context(&s);
        ctx.session_generation = 1;
        a.poll_editor_ui(&ctx, &mut |_| panic!());
        assert!(!p.is_live());
        assert!(a.private_editor_ui_receipts[&id].source.is_none());
    }
}
