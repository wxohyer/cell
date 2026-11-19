//! Actual auxiliary entry calls and original-budget accounting. The probes do
//! not stand in for a document opener or claim a sandbox for arbitrary adapters.
use super::verify_auxiliary;
use crate::reference_format::{Budget, BudgetAllowance, ObjectBatch, invalid};
use crate::{
    ImportDocumentContext, ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainPreparationBudget, ProjectErrorCode, ProjectImportBlobValidator,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{AssetId, AssetKind, AssetRevisionId, BlobReference, ProjectId};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

type Result<T> = std::result::Result<T, ProjectCommandError>;

const ENVIRONMENT: BudgetAllowance = BudgetAllowance {
    visits: 0,
    logical_io: 0,
    work: 7,
    stage: 11,
    resident: 13,
};
const BLOCK: &[u8] = b"payload";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    None,
    Some,
    BeginError,
    FinishError,
    PrepareError,
}

#[derive(Default)]
struct Calls {
    prepare: AtomicUsize,
    prepared: AtomicBool,
    begin: AtomicUsize,
    validate: AtomicUsize,
    push: AtomicUsize,
    finish: AtomicUsize,
    drop_validator: AtomicUsize,
    eligibility: AtomicUsize,
    eligible: AtomicBool,
}

struct Fixture {
    storage: MemoryStorage,
    project: ProjectId,
    owner: AssetId,
    revision: AssetRevisionId,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(0xa11c_0001);
        Self {
            storage: MemoryStorage::default(),
            project: ids.generate(),
            owner: ids.generate(),
            revision: ids.generate(),
        }
    }

    fn run(
        &self,
        document: &[u8],
        auxiliary: &[BlobReference],
        adapter: &dyn ProjectDomainAdapter,
        budget: &mut Budget,
    ) -> Result<()> {
        let pending = ObjectBatch::default();
        pollster::block_on(verify_auxiliary(
            &self.storage,
            &pending,
            self.project,
            self.owner,
            Some(self.revision),
            &AssetKind::Binary,
            document,
            auxiliary,
            adapter,
            budget,
        ))
    }
}

struct Probe {
    calls: Arc<Calls>,
    mode: Mode,
    exact_environment: bool,
    change_eligibility: bool,
    document_pointer: usize,
    document_length: usize,
    auxiliary_length: usize,
    project: ProjectId,
    owner: AssetId,
    revision: AssetRevisionId,
}
impl Probe {
    fn new(fixture: &Fixture, document: &[u8], auxiliary_length: usize, mode: Mode) -> Self {
        Self {
            calls: Arc::new(Calls {
                eligible: AtomicBool::new(true),
                ..Calls::default()
            }),
            mode,
            exact_environment: false,
            change_eligibility: false,
            document_pointer: document.as_ptr() as usize,
            document_length: document.len(),
            auxiliary_length,
            project: fixture.project,
            owner: fixture.owner,
            revision: fixture.revision,
        }
    }

    fn prepare(&self, budget: &mut dyn ProjectDomainPreparationBudget) -> Result<()> {
        assert_eq!(self.calls.prepare.fetch_add(1, Ordering::SeqCst), 0);
        assert_eq!(self.calls.begin.load(Ordering::SeqCst), 0);
        if self.exact_environment {
            // The tight fixture leaves exactly these allowances after the old
            // document peak and auxiliary overhead. Probe each axis separately
            // so a rejected probe consumes no preceding nonzero axis.
            for (work, stage, resident) in [
                (ENVIRONMENT.work + 1, 0, 0),
                (0, ENVIRONMENT.stage + 1, 0),
                (0, 0, ENVIRONMENT.resident + 1),
            ] {
                assert_eq!(
                    budget.reserve(work, stage, resident).unwrap_err().code,
                    ProjectErrorCode::BudgetExceeded
                );
            }
        }
        budget.reserve(ENVIRONMENT.work, ENVIRONMENT.stage, ENVIRONMENT.resident)?;
        self.calls.prepared.store(true, Ordering::SeqCst);
        if self.mode == Mode::PrepareError {
            return Err(invalid("prepare sentinel"));
        }
        Ok(())
    }

    fn begin(
        &self,
        kind: &AssetKind,
        document: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>> {
        assert!(self.calls.prepared.load(Ordering::SeqCst));
        assert_eq!(self.calls.begin.fetch_add(1, Ordering::SeqCst), 0);
        assert_eq!(*kind, AssetKind::Binary);
        assert_eq!(context.kind, kind);
        assert_eq!(context.destination_project, Some(self.project));
        assert_eq!(context.identity.asset, self.owner);
        assert_eq!(context.identity.revision, Some(self.revision));
        assert_eq!(context.blobs.len(), self.auxiliary_length);
        assert!(context.bindings.is_empty());
        assert_eq!(document.as_ptr() as usize, self.document_pointer);
        assert_eq!(document.len(), self.document_length);
        if self.change_eligibility {
            self.calls.eligible.store(false, Ordering::SeqCst);
        }
        match self.mode {
            Mode::None => Ok(None),
            Mode::BeginError => Err(invalid("begin sentinel")),
            Mode::Some | Mode::FinishError => Ok(Some(Box::new(Validator {
                calls: self.calls.clone(),
                reject_finish: self.mode == Mode::FinishError,
            }))),
            Mode::PrepareError => panic!("failed preparation must prevent begin"),
        }
    }

    fn validate(&self, kind: &AssetKind, document: &[u8], role: &str, bytes: &[u8]) -> Result<()> {
        assert_eq!(self.calls.begin.load(Ordering::SeqCst), 1);
        assert_eq!(*kind, AssetKind::Binary);
        assert_eq!(document.as_ptr() as usize, self.document_pointer);
        assert_eq!(role, "payload");
        assert_eq!(bytes, BLOCK);
        self.calls.validate.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct Validator {
    calls: Arc<Calls>,
    reject_finish: bool,
}
impl ProjectImportBlobValidator for Validator {
    fn push(&mut self, reference: &BlobReference, bytes: &[u8]) -> Result<()> {
        assert_eq!(self.calls.validate.load(Ordering::SeqCst), 1);
        assert_eq!(reference.role, "payload");
        assert_eq!(reference.len, BLOCK.len() as u64);
        assert_eq!(bytes, BLOCK);
        self.calls.push.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<()> {
        self.calls.finish.fetch_add(1, Ordering::SeqCst);
        if self.reject_finish {
            Err(invalid("finish sentinel"))
        } else {
            Ok(())
        }
    }
}
impl Drop for Validator {
    fn drop(&mut self) {
        self.calls.drop_validator.fetch_add(1, Ordering::SeqCst);
    }
}

struct Legacy<'a>(&'a Probe);
struct Opted<'a>(&'a Probe);

// The legacy adapter intentionally has no opt-in override. Both adapters run
// exactly the same observable domain hooks; only Opted declares the new contract.
macro_rules! adapter {
    ($name:ident, { $($extra:tt)* }) => {
        impl ProjectDomainAdapter for $name<'_> {
            $($extra)*
            fn domain(&self) -> SemanticName {
                "qa.auxiliary".parse().unwrap()
            }
            fn supports(&self, kind: &AssetKind) -> bool {
                *kind == AssetKind::Binary
            }
            fn create_document(&self, _: AssetId) -> Result<Vec<u8>> {
                panic!("auxiliary validation must not create a document")
            }
            fn validate_document(&self, _: &[u8]) -> Result<()> {
                panic!("this helper must not substitute a document opener")
            }
            fn apply_action(
                &self,
                _: AssetId,
                _: &[u8],
                _: u64,
                _: &SemanticActionRequest,
            ) -> Result<ProjectDomainApplyResult> {
                panic!("auxiliary validation must not edit")
            }
            fn prepare_environment(&self, budget: &mut dyn ProjectDomainPreparationBudget) -> Result<()> {
                self.0.prepare(budget)
            }
            fn begin_import_blob_validation(
                &self,
                kind: &AssetKind,
                document: &[u8],
                context: &ImportDocumentContext<'_>,
            ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>> {
                self.0.begin(kind, document, context)
            }
            fn validate_import_blob(
                &self,
                kind: &AssetKind,
                document: &[u8],
                role: &str,
                bytes: &[u8],
            ) -> Result<()> {
                self.0.validate(kind, document, role, bytes)
            }
        }
    };
}
adapter!(Legacy, {});
adapter!(Opted, {
    fn supports_allocation_free_empty_import_blob_validation(&self) -> bool {
        self.0.calls.eligibility.fetch_add(1, Ordering::SeqCst);
        self.0.calls.eligible.load(Ordering::SeqCst)
    }
});

fn document_peak(document: &[u8]) -> u64 {
    document.len() as u64 * 32 + 65536
}

fn empty_allowance(document: &[u8]) -> BudgetAllowance {
    let base = document_peak(document) + 4096;
    BudgetAllowance {
        visits: 0,
        logical_io: 0,
        work: base + ENVIRONMENT.work,
        stage: base + ENVIRONMENT.stage,
        resident: base + ENVIRONMENT.resident,
    }
}

fn limited(allowance: BudgetAllowance) -> Budget {
    Budget::cold()
        .take_allowance(
            allowance.visits,
            allowance.logical_io,
            allowance.work,
            allowance.stage,
            allowance.resident,
        )
        .unwrap()
}

fn spent(before: BudgetAllowance, after: BudgetAllowance) -> BudgetAllowance {
    BudgetAllowance {
        visits: before.visits - after.visits,
        logical_io: before.logical_io - after.logical_io,
        work: before.work - after.work,
        stage: before.stage - after.stage,
        resident: before.resident - after.resident,
    }
}

#[test]
fn empty_auxiliary_explicit_none_consumes_only_actual_stage_and_resident() {
    let f = Fixture::new();
    let mut document = vec![b'x'; 1 << 20];
    document[0] = b'"';
    *document.last_mut().unwrap() = b'"';
    let mut probe = Probe::new(&f, &document, 0, Mode::None);
    probe.exact_environment = true;
    let needed = empty_allowance(&document);
    let initial = BudgetAllowance {
        work: needed.work + 17,
        stage: needed.stage + 19,
        resident: needed.resident + 23,
        ..needed
    };
    let mut budget = limited(initial);
    budget.work(17).unwrap();
    budget.stage(19).unwrap();
    budget.resident(23).unwrap();
    let before = budget.remaining_allowance();
    f.run(&document, &[], &Opted(&probe), &mut budget).unwrap();
    let after = budget.remaining_allowance();
    assert_eq!(
        spent(before, after),
        BudgetAllowance {
            stage: 4096 + ENVIRONMENT.stage,
            resident: 4096 + ENVIRONMENT.resident,
            ..needed
        }
    );
    assert_eq!(after.stage, document_peak(&document));
    assert_eq!(after.resident, document_peak(&document));
    assert_eq!(initial.stage - after.stage, 19 + 4096 + ENVIRONMENT.stage);
    assert_eq!(
        initial.resident - after.resident,
        23 + 4096 + ENVIRONMENT.resident
    );
    assert_eq!(probe.calls.prepare.load(Ordering::SeqCst), 1);
    assert_eq!(probe.calls.begin.load(Ordering::SeqCst), 1);
    assert_eq!(probe.calls.eligibility.load(Ordering::SeqCst), 2);
    assert_eq!(probe.calls.finish.load(Ordering::SeqCst), 0);
}

#[test]
fn empty_auxiliary_default_adapter_keeps_full_charge_for_none_and_some() {
    let f = Fixture::new();
    let document = b"{}";
    for mode in [Mode::None, Mode::Some] {
        let mut probe = Probe::new(&f, document, 0, mode);
        probe.exact_environment = true;
        let adapter = Legacy(&probe);
        assert!(!adapter.supports_allocation_free_empty_import_blob_validation());
        let needed = empty_allowance(document);
        let mut budget = limited(needed);
        f.run(document, &[], &adapter, &mut budget).unwrap();
        assert_eq!(spent(needed, budget.remaining_allowance()), needed);
        assert_eq!(probe.calls.prepare.load(Ordering::SeqCst), 1);
        assert_eq!(probe.calls.begin.load(Ordering::SeqCst), 1);
        let some = usize::from(mode == Mode::Some);
        assert_eq!(probe.calls.finish.load(Ordering::SeqCst), some);
        assert_eq!(probe.calls.drop_validator.load(Ordering::SeqCst), some);
        assert_eq!(probe.calls.eligibility.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn empty_auxiliary_opt_in_some_or_error_consumes_full_document_reservation() {
    let f = Fixture::new();
    let document = b"{}";
    for mode in [
        Mode::Some,
        Mode::BeginError,
        Mode::FinishError,
        Mode::PrepareError,
    ] {
        let mut probe = Probe::new(&f, document, 0, mode);
        probe.exact_environment = true;
        let needed = empty_allowance(document);
        let mut budget = limited(needed);
        let error = f
            .run(document, &[], &Opted(&probe), &mut budget)
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert_eq!(spent(needed, budget.remaining_allowance()), needed);
        assert_eq!(probe.calls.prepare.load(Ordering::SeqCst), 1);
        assert_eq!(
            probe.calls.begin.load(Ordering::SeqCst),
            usize::from(mode != Mode::PrepareError)
        );
        let some = usize::from(matches!(mode, Mode::Some | Mode::FinishError));
        assert_eq!(probe.calls.finish.load(Ordering::SeqCst), some);
        assert_eq!(probe.calls.drop_validator.load(Ordering::SeqCst), some);
        assert_eq!(probe.calls.push.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn empty_auxiliary_opt_in_change_cannot_return_unused_document_reservation() {
    let f = Fixture::new();
    let document = b"{}";
    let mut probe = Probe::new(&f, document, 0, Mode::None);
    probe.change_eligibility = true;
    let needed = empty_allowance(document);
    let mut budget = limited(needed);
    let error = f
        .run(document, &[], &Opted(&probe), &mut budget)
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
    assert!(error.message.contains("opt-in changed"));
    assert_eq!(spent(needed, budget.remaining_allowance()), needed);
    assert_eq!(probe.calls.begin.load(Ordering::SeqCst), 1);
    assert_eq!(probe.calls.eligibility.load(Ordering::SeqCst), 2);
}

#[test]
fn empty_auxiliary_short_axes_match_legacy_before_begin() {
    let f = Fixture::new();
    let document = b"{}";
    let peak = document_peak(document);
    for phase in 0..3 {
        for axis in 0..3 {
            let mut allowance = empty_allowance(document);
            let environment_axis =
                [ENVIRONMENT.work, ENVIRONMENT.stage, ENVIRONMENT.resident][axis];
            let limit = match phase {
                0 => peak - 1,
                1 => peak + 4096 - 1,
                _ => peak + 4096 + environment_axis - 1,
            };
            match axis {
                0 => allowance.work = limit,
                1 => allowance.stage = limit,
                _ => allowance.resident = limit,
            }
            let mut costs = Vec::new();
            for opt_in in [false, true] {
                let probe = Probe::new(&f, document, 0, Mode::None);
                let legacy = Legacy(&probe);
                let opted = Opted(&probe);
                let adapter: &dyn ProjectDomainAdapter = if opt_in { &opted } else { &legacy };
                let mut budget = limited(allowance);
                let error = f.run(document, &[], adapter, &mut budget).unwrap_err();
                assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
                let expected = ["object pass work", "staging", "decoded resident"][axis];
                assert!(error.message.starts_with(expected), "{error:?}");
                assert_eq!(probe.calls.begin.load(Ordering::SeqCst), 0);
                assert_eq!(
                    probe.calls.prepare.load(Ordering::SeqCst),
                    usize::from(phase == 2)
                );
                assert_eq!(
                    probe.calls.eligibility.load(Ordering::SeqCst),
                    usize::from(opt_in && (phase != 0 || axis == 2))
                );
                costs.push(spent(allowance, budget.remaining_allowance()));
            }
            assert_eq!(costs[0], costs[1], "phase={phase} axis={axis}");
        }
    }
}

#[test]
fn nonempty_auxiliary_opt_in_preserves_raw_blob_validation_and_finish() {
    let f = Fixture::new();
    let document = b"{}";
    let mut batch = ObjectBatch::default();
    let raw = batch
        .raw(f.project, Arc::from(BLOCK), &mut Budget::cold())
        .unwrap();
    pollster::block_on(batch.persist(&f.storage, &mut Budget::cold())).unwrap();
    let auxiliary = [BlobReference {
        role: "payload".into(),
        blob: raw.digest,
        len: raw.length,
    }];
    let mut costs = Vec::new();
    for opt_in in [false, true] {
        let probe = Probe::new(&f, document, 1, Mode::Some);
        let legacy = Legacy(&probe);
        let opted = Opted(&probe);
        let adapter: &dyn ProjectDomainAdapter = if opt_in { &opted } else { &legacy };
        let mut budget = Budget::cold();
        let before = budget.remaining_allowance();
        f.run(document, &auxiliary, adapter, &mut budget).unwrap();
        costs.push(spent(before, budget.remaining_allowance()));
        for counter in [
            &probe.calls.prepare,
            &probe.calls.begin,
            &probe.calls.validate,
            &probe.calls.push,
            &probe.calls.finish,
            &probe.calls.drop_validator,
        ] {
            assert_eq!(counter.load(Ordering::SeqCst), 1);
        }
        assert_eq!(probe.calls.eligibility.load(Ordering::SeqCst), 0);
    }
    assert_eq!(costs[0], costs[1]);
    let base = document_peak(document) + BLOCK.len() as u64 * 2 + 4096;
    assert_eq!(
        costs[0],
        BudgetAllowance {
            visits: 1,
            logical_io: BLOCK.len() as u64,
            work: base + ENVIRONMENT.work + BLOCK.len() as u64,
            stage: base + ENVIRONMENT.stage + BLOCK.len() as u64,
            resident: base + ENVIRONMENT.resident + BLOCK.len() as u64,
        }
    );

    // A same-length physical replacement must fail the original RawBody hash
    // check after begin, before per-block validation/push/finish, and drop state.
    let path = crate::publication::resource_object_path(raw.digest).unwrap();
    f.storage
        .write_atomic(&path, b"payloae", &OperationContext::default())
        .unwrap();
    let probe = Probe::new(&f, document, 1, Mode::Some);
    assert!(
        f.run(document, &auxiliary, &Opted(&probe), &mut Budget::cold())
            .is_err()
    );
    assert_eq!(probe.calls.begin.load(Ordering::SeqCst), 1);
    assert_eq!(probe.calls.validate.load(Ordering::SeqCst), 0);
    assert_eq!(probe.calls.push.load(Ordering::SeqCst), 0);
    assert_eq!(probe.calls.finish.load(Ordering::SeqCst), 0);
    assert_eq!(probe.calls.drop_validator.load(Ordering::SeqCst), 1);
    assert_eq!(probe.calls.eligibility.load(Ordering::SeqCst), 0);
}
