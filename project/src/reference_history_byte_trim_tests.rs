//! 独立严格码字域：真实历史闭包加正式64KiB可逆headroom触发finisher Continue/restart。
use super::*;

// NUL和SOH各自严格参与语义与delta验证；JSON每字符编码为六字节。
// 12*N = 33,529,848，即32MiB-24,584；两entry在db估算内保留，
// 实际闭包加正式64KiB可逆余量触发精确准入。不是裸Delta之和超过64MiB。
const WIDE_PROFILE: &str = "qa.near_boundary_history.v1";
const WIDE_DOMAIN: &str = "qa.near_boundary_scalar";
const WIDE_WORKING: &str = "qa.near_boundary_working.v1";
const WIDE_OP: &str = "scalar.set_codeword";
const CODEWORD_BYTES: usize = (32 * 1024 * 1024 / 12) - 2048;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WideBody {
    schema: String,
    version: u32,
    owner: AssetId,
    value: u64,
}
impl WideBody {
    fn initial(owner: AssetId) -> Self {
        Self {
            schema: WIDE_DOMAIN.into(),
            version: 1,
            owner,
            value: 0,
        }
    }
    fn checked(bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        if bytes.len() > MAX as usize {
            return Err(bad());
        }
        let body: Self = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if body.schema != WIDE_DOMAIN || body.version != 1 || body.value > 1 {
            return Err(bad());
        }
        Ok(body)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WideDelta {
    schema: String,
    version: u32,
    owner: AssetId,
    before: u64,
    after: u64,
    before_code: String,
    after_code: String,
}
fn wide_target(owner: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        WIDE_DOMAIN.parse().unwrap(),
        *owner.as_raw(),
        SemanticPath::new("value").unwrap(),
    )
}
fn wide_diff(owner: AssetId, before: u64, after: u64) -> SemanticDiff {
    SemanticDiff {
        changes: if before == after {
            vec![]
        } else {
            vec![SemanticChange::PropertyChanged {
                target: wide_target(owner),
                property: "scalar.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(before as i64)),
                after: Some(SemanticValue::Integer(after as i64)),
            }]
        },
    }
}
fn checked_wide_delta(
    owner: AssetId,
    value: &serde_json::Value,
) -> Result<WideDelta, ProjectCommandError> {
    let delta: WideDelta = serde_json::from_value(value.clone()).map_err(|_| bad())?;
    let valid = |scalar: u64, code: &str| {
        scalar <= 1
            && code.len() == CODEWORD_BYTES
            && code
                .as_bytes()
                .iter()
                .all(|byte| u64::from(*byte) == scalar)
    };
    if delta.schema != WIDE_WORKING
        || delta.version != 1
        || delta.owner != owner
        || !valid(delta.before, &delta.before_code)
        || !valid(delta.after, &delta.after_code)
    {
        return Err(bad());
    }
    Ok(delta)
}
impl ProjectDomainWorkingState for WideBody {
    fn schema(&self) -> &str {
        WIDE_WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        REDUCER_INVOCATIONS.with(|calls| calls.set(calls.get().checked_add(1).unwrap()));
        if owner != self.owner
            || request.target != wide_target(owner)
            || request.operation.as_str() != WIDE_OP
            || request.expected_revision != Some(revision)
            || request.dry_run
            || request.arguments.len() != 2
        {
            return Err(bad());
        }
        let scalar = |key: &str| match request
            .arguments
            .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
        {
            Some(SemanticValue::Integer(value)) if (0..=1).contains(value) => Ok(*value as u64),
            _ => Err(bad()),
        };
        if scalar("scalar.before")? != self.value {
            return Err(bad());
        }
        let after = scalar("scalar.after")?;
        let delta = WideDelta {
            schema: WIDE_WORKING.into(),
            version: 1,
            owner,
            before: self.value,
            after,
            before_code: std::iter::repeat_n(char::from(self.value as u8), CODEWORD_BYTES)
                .collect(),
            after_code: std::iter::repeat_n(char::from(after as u8), CODEWORD_BYTES).collect(),
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(delta).unwrap(),
            diff: wide_diff(owner, self.value, after),
            reverse_diff: wide_diff(owner, after, self.value),
        }))
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let delta = checked_wide_delta(self.owner, value)?;
        let (from, to) = if reverse {
            (delta.after, delta.before)
        } else {
            (delta.before, delta.after)
        };
        if self.value != from {
            return Err(bad());
        }
        Ok(Arc::new(Self {
            value: to,
            ..self.clone()
        }))
    }
}
struct WideDeltaAdapter;
impl ProjectDomainAdapter for WideDeltaAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        WIDE_DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(WideBody::initial(owner).encode())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        WideBody::checked(bytes).map(|_| ())
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WIDE_WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(body)))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        let prepared = body
            .prepare_action(owner, revision, request)?
            .ok_or_else(bad)?;
        Ok(ProjectDomainApplyResult {
            bytes: body.transition(&prepared.delta, false)?.encode(),
            diff: prepared.diff,
            reverse_diff: prepared.reverse_diff,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: WIDE_DOMAIN,
            canonical_version: 1,
            working_schema: WIDE_WORKING,
            delta_version: 1,
            operations: &[WIDE_OP],
            max_body_bytes: MAX,
            max_delta_bytes: refs::DATA_BYTES,
            max_paired_diff_bytes: MAX,
        })
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(body.encode())
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if schema != WIDE_WORKING {
            return Err(bad());
        }
        checked_wide_delta(owner, value)?;
        Ok(())
    }
}
struct WideDeltaTemplate;
impl ProjectCreationTemplate for WideDeltaTemplate {
    fn profile_id(&self) -> &'static str {
        WIDE_PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        ["A", "B"]
            .into_iter()
            .map(|name| ProjectTemplateAsset {
                kind: AssetKind::Binary,
                path: AssetPath::new(format!("{name}.bin")).unwrap(),
                display_name: name.into(),
            })
            .collect()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(WideDeltaAdapter)]
    }
    fn create_document(
        &self,
        index: usize,
        owner: AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if index >= 2 {
            return Err(bad());
        }
        WideDeltaAdapter.create_document(owner)
    }
}

async fn wide_fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("near-boundary.cell");
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user-state"));
    provider
        .register_domain_adapters(vec![Arc::new(WideDeltaAdapter)])
        .unwrap();
    provider
        .register_creation_template(Arc::new(WideDeltaTemplate))
        .unwrap();
    let created = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "R1c near-boundary reversible history headroom".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            },
            WIDE_PROFILE.into(),
        ))
        .await
        .into_session()
        .expect("real formal lifecycle create");
    let catalog = created.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let find = |path: &str| {
        catalog
            .assets
            .values()
            .find(|asset| asset.path.as_str() == path)
            .unwrap()
            .id
    };
    let a = find("A.bin");
    let b = find("B.bin");
    assert_ne!(a, b);
    let principal = local_owner_of_our_formal_fixture(&catalog);
    let project = catalog.project_id;
    drop(created);
    drop(provider);
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    assert_eq!(workspace.manifest().project_id, project);
    let lease = Arc::new(Mutex::new(
        ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
    ));
    assert_eq!(lease.lock().unwrap().record().project_id, project);
    assert!(lease.lock().unwrap().health_error().is_none());
    let guard = ProjectReferenceWriterGuard::native(lease);
    let storage = FaultFs::new(&root);
    let session = ProjectResourceSession::open_with_domains(
        storage,
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(WideDeltaAdapter)],
        Some(guard),
    )
    .await
    .unwrap();
    let original_b = session
        .read_domain_document(&principal, b)
        .await
        .unwrap()
        .bytes
        .materialize(MAX as usize)
        .unwrap()
        .to_vec();
    Fixture {
        _temp: temp,
        root,
        session,
        principal,
        a,
        b,
        original_b,
    }
}

fn wide_request(f: &Fixture, owner: AssetId) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "R1c real history byte trim".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset: owner,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: wide_target(owner),
                    operation: WIDE_OP.parse().unwrap(),
                    arguments: BTreeMap::from([
                        ("scalar.before".parse().unwrap(), SemanticValue::Integer(0)),
                        ("scalar.after".parse().unwrap(), SemanticValue::Integer(1)),
                    ]),
                    expected_revision: Some(0),
                    dry_run: false,
                },
            },
        },
    }
}
fn remaining_never_grows(a: refs::BudgetAllowance, b: refs::BudgetAllowance) {
    assert!(
        b.visits <= a.visits
            && b.logical_io <= a.logical_io
            && b.work <= a.work
            && b.stage <= a.stage
            && b.resident <= a.resident
    );
}
#[test]
fn real_history_byte_trim_resumes_original_b_candidate_without_deleting_author_a() {
    pollster::block_on(async {
        use super::super::super::ReferencePrepareStep;
        let mut f = wide_fixture().await;
        let first = wide_request(&f, f.a);
        let accepted_a = f.session.accept_in_session(&first).await;
        assert_eq!(
            accepted_a.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted_a:?}"
        );
        f.session.flush_recovery().await.unwrap();
        assert!(reservations(&f.session).is_empty());
        let old_entry = f
            .session
            .history
            .next_undo()
            .unwrap()
            .reference_entry()
            .unwrap()
            .reference
            .clone();
        let selected =
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap();
        let original = wide_request(&f, f.b);
        let source_history = f.session.history.clone();
        let source = serde_json::to_value(&f.session.state).unwrap();
        let head = physical_head(&f.session);
        let ReferencePrepareStep::History { candidate, task } =
            f.session.reference_prepare_step(&original).unwrap()
        else {
            panic!("B must expose original history candidate")
        };
        let entry = candidate
            .entry_reference_for_test()
            .expect("original B entry");
        assert_ne!(entry, old_entry);
        let calls = reducer_invocations();
        let mut step = ReferencePrepareStep::History { candidate, task };
        let mut remaining = None;
        let mut trimmed = false;
        let mut rounds = 0;
        let plan = loop {
            rounds += 1;
            assert!(rounds < 32);
            step = match step {
                ReferencePrepareStep::Resource { task } => {
                    let storage = f.session.storage.clone();
                    let completion = task.run(&storage).await;
                    f.session.continue_reference_resource(completion).unwrap()
                }
                ReferencePrepareStep::History { candidate, task } => {
                    assert_eq!(candidate.request, original);
                    assert_eq!(candidate.entry_reference_for_test(), Some(entry.clone()));
                    let before = task.probe_for_test().unwrap();
                    if let Some(previous) = remaining {
                        remaining_never_grows(previous, before.remaining);
                    }
                    trimmed |= before.trim_rounds > 0;
                    let mut more = 0;
                    loop {
                        let before_step = task.probe_for_test().unwrap();
                        let progress = task.step().unwrap();
                        let after = task.probe_for_test().unwrap();
                        remaining_never_grows(before_step.remaining, after.remaining);
                        assert_eq!(reducer_invocations(), calls);
                        if progress == refs::ProjectionStep::Ready {
                            remaining = Some(after.remaining);
                            break;
                        }
                        more += 1;
                        assert!(more < 100_000);
                    }
                    assert!(more > 0);
                    if before.trim_rounds == 0 {
                        let logical = task.logical_bytes().unwrap();
                        assert!(
                            logical >= (24 * CODEWORD_BYTES) as u128,
                            "first exact closure must still contain both independently owned codeword deltas; db count/estimate trim cannot substitute for finisher trim"
                        );
                        assert!(
                            logical <= refs::HISTORY_BYTES as u128,
                            "fixture must remain below the bare history byte cap before headroom"
                        );
                        assert!(
                            logical + 64 * 1024 > refs::HISTORY_BYTES as u128,
                            "first complete closure plus formal reversible headroom must trigger finisher Continue"
                        );
                    }
                    assert_same_history(&source_history, &f.session.history);
                    assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
                    assert_eq!(physical_head(&f.session), head);
                    assert!(f.session.reference_cached_edit(&original).is_none());
                    f.session.continue_reference_candidate(candidate).unwrap()
                }
                ReferencePrepareStep::Project { prepared, task } => {
                    task.drive().await.unwrap();
                    f.session.continue_reference_prepared(prepared).unwrap()
                }
                ReferencePrepareStep::Ready(plan) => break plan,
                ReferencePrepareStep::Maintenance { .. } => panic!(
                    "A was flushed; byte trim must continue the same B candidate without maintenance reprepare"
                ),
            };
        };
        assert!(
            trimmed,
            "near-boundary closure plus 64KiB headroom must trigger finisher Continue/restart"
        );
        let facts = plan.reference_event_for_test().unwrap().facts.clone();
        assert_eq!(facts.entry, Some(entry.clone()));
        assert_eq!(facts.command_id, original.command.command_id);
        let terminal = facts.terminal.clone();
        let result = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        let terminal_bytes = facts.objects.objects.get(&facts.terminal.digest).unwrap();
        let envelope: refs::Envelope<refs::TerminalResult> = refs::decode_object_for_test(
            terminal_bytes,
            refs::Role::TerminalResult,
            &mut refs::Budget::cold(),
        )
        .unwrap();
        assert_eq!(envelope.payload.history_summary, result.history);
        let root_bytes = facts.objects.objects.get(&facts.history.digest).unwrap();
        let root: refs::Envelope<refs::HistoryRoot> = refs::decode_object_for_test(
            root_bytes,
            refs::Role::HistoryRoot,
            &mut refs::Budget::cold(),
        )
        .unwrap();
        assert_eq!((root.payload.undo_count, root.payload.redo_count), (1, 0));
        assert_eq!(result.command_id, original.command.command_id);
        assert_eq!(result.from, original.expected);
        assert_eq!(result.to.seq, original.expected.seq + 1);
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(f.session.history.undo_len(), 1);
        assert_eq!(f.session.history.redo_len(), 0);
        assert_eq!(
            f.session
                .history
                .next_undo()
                .unwrap()
                .reference_entry()
                .unwrap()
                .reference,
            entry
        );
        let tickets = reservations(&f.session);
        let installed = tickets.last().unwrap();
        if let Some(facts) = installed.facts() {
            assert_eq!(facts.terminal, terminal);
            assert_eq!(facts.entry, Some(entry.clone()));
            assert_eq!(facts.command_id, original.command.command_id);
        } else {
            // Exact票据持已编码输出，不额外保留四root/facts；按实际帧核原身份。
            let projected = installed.projected().unwrap();
            let frame_bytes = projected
                .objects
                .objects
                .get(&projected.frame.digest)
                .unwrap();
            let frame: refs::Envelope<refs::WalFrame> = refs::decode_object_for_test(
                frame_bytes,
                refs::Role::WalFrame,
                &mut refs::Budget::cold(),
            )
            .unwrap();
            assert_eq!(frame.payload.terminal, terminal);
            assert_eq!(frame.payload.entry, Some(entry.clone()));
            assert_eq!(frame.payload.command_id, original.command.command_id);
        }
        assert_eq!(
            serde_json::to_value(&f.session.reference.as_ref().unwrap().selections).unwrap(),
            selected
        );
        f.session.flush_recovery().await.unwrap();
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(WideDeltaAdapter)],
            None,
        )
        .await
        .unwrap();
        for session in [&f.session, &cold] {
            for owner in [f.a, f.b] {
                let body = session
                    .read_domain_document(&f.principal, owner)
                    .await
                    .unwrap();
                assert_eq!(
                    WideBody::checked(body.bytes.materialize(MAX as usize).unwrap())
                        .unwrap()
                        .value,
                    1
                );
            }
            assert_eq!(session.edit_cursor(), result.to);
            assert_eq!(session.history.undo_len(), 1);
            assert_eq!(session.history.redo_len(), 0);
            assert_eq!(
                session
                    .history
                    .next_undo()
                    .unwrap()
                    .reference_entry()
                    .unwrap()
                    .reference,
                entry
            );
            assert_eq!(
                serde_json::to_value(&session.reference.as_ref().unwrap().selections).unwrap(),
                selected
            );
        }
    });
}
