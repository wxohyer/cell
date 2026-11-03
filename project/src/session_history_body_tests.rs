//! Mixed byte/delta history must reopen the current author body, without replacing history.
use super::*;
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticRef, SemanticValue};
use cell_storage::MemoryStorage;
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const SCHEMA: &str = "history.counter.v1";
const DOMAIN: &str = "test.history.counter";

#[derive(Default)]
struct Checks {
    opens: AtomicUsize,
    encodes: AtomicUsize,
    invalid_relations: AtomicBool,
    wrong_schema: AtomicBool,
}

struct Body {
    value: u64,
    checks: Arc<Checks>,
}

fn value(request: &SemanticActionRequest) -> u64 {
    let SemanticValue::Integer(value) = request.arguments[&"test.value"
        .parse::<cell_semantics::SemanticName>()
        .unwrap()]
    else {
        panic!("integer counter action")
    };
    u64::try_from(value).unwrap()
}

impl crate::ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        if self.checks.wrong_schema.load(Ordering::Relaxed) {
            "history.counter.changed"
        } else {
            SCHEMA
        }
    }
    fn encoded_size_upper_bound(&self) -> usize {
        20
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.target != SemanticRef::persistent(DOMAIN.parse().unwrap(), *asset.as_raw())
            || request.expected_revision != Some(revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "identity",
            ));
        }
        if request.operation.as_str() == "test.bytes" {
            return Ok(None);
        }
        Ok(Some(crate::ProjectDomainDeltaResult {
            delta: serde_json::json!({"before": self.value, "after": value(request)}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>, ProjectCommandError> {
        let (old, new) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        if delta[old].as_u64() != Some(self.value) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "old value",
            ));
        }
        Ok(Arc::new(Self {
            value: delta[new].as_u64().unwrap(),
            checks: self.checks.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.checks.encodes.fetch_add(1, Ordering::Relaxed);
        self.value.to_string().into_bytes()
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}

struct Adapter(Arc<Checks>);

impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"0".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
            .map(|_| ())
            .ok_or_else(|| ProjectCommandError::new(ProjectErrorCode::InvalidRequest, "bad body"))
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        Ok(crate::ProjectDomainApplyResult {
            bytes: value(request).to_string().into_bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(SCHEMA)
    }
    fn open_working_state(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn crate::ProjectDomainWorkingState>>, ProjectCommandError> {
        self.0.opens.fetch_add(1, Ordering::Relaxed);
        self.validate_document(bytes)?;
        Ok(Some(Arc::new(Body {
            value: std::str::from_utf8(bytes).unwrap().parse().unwrap(),
            checks: self.0.clone(),
        })))
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        _: &[u8],
        _: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        if self.0.invalid_relations.load(Ordering::Relaxed) {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "bad relation",
            ))
        } else {
            Ok(crate::ProjectDomainRelationCheck::Complete)
        }
    }
}

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

struct Fixture {
    session: Session,
    principal: cell_permission::PrincipalContext,
    ids: SequenceIdGenerator,
    target: AssetId,
    other: AssetId,
    checks: Arc<Checks>,
}

impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(19_710_000);
        let project = ids.generate();
        let target = ids.generate();
        let other = ids.generate();
        let principal = cell_permission::PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Mixed history body");
        for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        for (asset, name) in [(target, "target"), (other, "other")] {
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("Blueprints/{name}.bin")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for asset in [target, other] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: DOMAIN.into(),
                    revision: 0,
                    bytes: b"0".to_vec().into(),
                    dirty: true,
                },
            );
        }
        let checks = Arc::new(Checks::default());
        let mut session = pollster::block_on(Session::create(
            MemoryStorage::new(Default::default()),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(19_720_000),
            HistoryLimits::default(),
        ))
        .unwrap();
        session
            .register_domain_adapter(Arc::new(Adapter(checks.clone())))
            .unwrap();
        Self {
            session,
            principal,
            ids,
            target,
            other,
            checks,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Mixed history".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn submit(&mut self, command: ProjectCommand) -> ProjectSessionEditResult {
        let command = self.request(command);
        pollster::block_on(self.session.accept_in_session(&ProjectSessionEditRequest {
            command,
            expected: self.session.edit_cursor(),
        }))
    }
    fn accept(&mut self, command: ProjectCommand) {
        let cursor = self.session.edit_cursor();
        let result = self.submit(command);
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.from, cursor);
        assert_eq!(result.to.seq, cursor.seq + 1);
    }
    fn edit(&mut self, asset: AssetId, value: i64, typed: bool) {
        let request = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: SemanticRef::persistent(DOMAIN.parse().unwrap(), *asset.as_raw()),
            operation: if typed { "test.delta" } else { "test.bytes" }
                .parse()
                .unwrap(),
            arguments: [("test.value".parse().unwrap(), SemanticValue::Integer(value))].into(),
            expected_revision: Some(self.session.state.working_copies[&asset].revision),
            dry_run: false,
        };
        self.accept(ProjectCommand::ApplySemanticAction { asset, request });
    }
    fn image(&self, asset: AssetId, value: &[u8], revision: u64, dirty: bool) {
        let copy = &self.session.state.working_copies[&asset];
        assert_eq!(copy.bytes.as_slice(), value);
        assert_eq!(copy.revision, revision);
        assert_eq!(copy.dirty, dirty);
    }
    fn assert_failed_unchanged(&mut self, command: ProjectCommand) {
        let before = self.session.state.clone();
        let body = before.working_copies[&self.target].bytes.clone();
        let cursor = self.session.edit_cursor();
        let history = self.session.history_state();
        let epoch = self.session.state_epoch;
        let result = self.submit(command);
        assert_ne!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(self.session.state, before);
        assert!(
            self.session.state.working_copies[&self.target]
                .bytes
                .ptr_eq(&body)
        );
        assert_eq!(self.session.edit_cursor(), cursor);
        assert_eq!(self.session.history_state(), history);
        assert_eq!(self.session.state_epoch, epoch);
    }
}

#[test]
fn scoped_save_full_rewind_reopens_byte_redo_body_for_delta() {
    let mut f = Fixture::new();
    f.edit(f.target, 1, false);
    f.edit(f.target, 2, false);
    f.edit(f.target, 3, true);
    f.edit(f.other, 20, false);
    let other = f.session.state.working_copies[&f.other].clone();
    let request = f.request(ProjectCommand::CommitWorkingCopy {
        asset: f.target,
        message: "Scoped save".into(),
    });
    let cursor = f.session.edit_cursor();
    let saved = pollster::block_on(f.session.save_document_in_session(&request, cursor));
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_eq!(f.session.state.working_copies[&f.other], other);
    let saved_revision = f.session.state.catalog.assets[&f.target].current_revision;
    assert!(saved_revision.is_some());
    f.accept(ProjectCommand::Undo);
    f.accept(ProjectCommand::Redo);
    for _ in 0..5 {
        f.accept(ProjectCommand::Undo);
    }
    f.image(f.target, b"0", 0, true);
    f.image(f.other, b"0", 0, true);
    f.accept(ProjectCommand::Redo);
    f.accept(ProjectCommand::Redo);
    assert!(
        f.session.state.working_copies[&f.target]
            .bytes
            .working_state()
            .is_none()
    );
    let opens = f.checks.opens.load(Ordering::Relaxed);
    f.accept(ProjectCommand::Redo);
    assert_eq!(f.checks.opens.load(Ordering::Relaxed), opens + 1);
    assert!(
        f.session.state.working_copies[&f.target]
            .bytes
            .working_state()
            .is_some()
    );
    assert!(
        !f.session.state.working_copies[&f.target]
            .bytes
            .is_materialized()
    );
    let encodes = f.checks.encodes.load(Ordering::Relaxed);
    f.accept(ProjectCommand::Undo);
    f.accept(ProjectCommand::Redo);
    assert_eq!(f.checks.opens.load(Ordering::Relaxed), opens + 1);
    assert_eq!(f.checks.encodes.load(Ordering::Relaxed), encodes);
    f.image(f.target, b"3", 3, true);
    f.accept(ProjectCommand::Redo);
    f.accept(ProjectCommand::Redo);
    f.image(f.target, b"3", 3, false);
    f.image(f.other, b"20", 1, true);
    assert_eq!(
        f.session.state.catalog.assets[&f.target].current_revision,
        saved_revision
    );
    assert_eq!(f.session.history_state().undo_len, 5);
    assert_eq!(f.session.history_state().redo_len, 0);
}

#[test]
fn cold_history_body_preserves_validation_and_failed_delta_state() {
    let mut f = Fixture::new();
    f.edit(f.target, 1, false);
    f.edit(f.target, 2, true);
    f.accept(ProjectCommand::Undo);
    f.accept(ProjectCommand::Undo);
    f.accept(ProjectCommand::Redo);
    assert!(
        f.session.state.working_copies[&f.target]
            .bytes
            .working_state()
            .is_none()
    );
    f.checks.invalid_relations.store(true, Ordering::Relaxed);
    f.assert_failed_unchanged(ProjectCommand::Redo);
    f.checks.invalid_relations.store(false, Ordering::Relaxed);
    f.checks.wrong_schema.store(true, Ordering::Relaxed);
    f.assert_failed_unchanged(ProjectCommand::Redo);
    f.checks.wrong_schema.store(false, Ordering::Relaxed);
    // Same metadata, different old value: initialization cannot make the delta valid.
    f.session
        .state
        .working_copies
        .get_mut(&f.target)
        .unwrap()
        .bytes = b"9".to_vec().into();
    f.assert_failed_unchanged(ProjectCommand::Redo);
    f.session
        .state
        .working_copies
        .get_mut(&f.target)
        .unwrap()
        .bytes = b"1".to_vec().into();
    f.accept(ProjectCommand::Redo);
    // Serialization preserves author bytes/metadata but does not preserve typed bodies.
    let copy = &f.session.state.working_copies[&f.target];
    let serialized = serde_json::to_vec(copy).unwrap();
    let copy = serde_json::from_slice(&serialized).unwrap();
    f.session.state.working_copies.insert(f.target, copy);
    let opens = f.checks.opens.load(Ordering::Relaxed);
    f.accept(ProjectCommand::Undo);
    assert_eq!(f.checks.opens.load(Ordering::Relaxed), opens + 1);
    f.image(f.target, b"1", 1, true);
    f.accept(ProjectCommand::Redo);
    f.image(f.target, b"2", 2, true);
    let scope = db::project_scope(&f.session.state.catalog).unwrap();
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.domain.edit".parse().unwrap(),
            scope,
            Effect::Deny,
        ))
        .unwrap();
    let opens = f.checks.opens.load(Ordering::Relaxed);
    f.assert_failed_unchanged(ProjectCommand::Undo);
    assert_eq!(f.checks.opens.load(Ordering::Relaxed), opens);
}

#[path = "session_noop_tests.rs"]
mod noop_tests;

#[path = "session_history_body_diagnostics_tests.rs"]
mod diagnostics_tests;
