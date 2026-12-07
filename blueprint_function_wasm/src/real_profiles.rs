//! Real three-profile child adapter over the single parent process supervisor.
//! Only the parent validates candidates against its original immutable module.
use crate::{
    ValidatedModule,
    native::{NativeBackend, NativeError, NativeErrorKind},
    process::{self, Admission, ProcessError, ProcessOutput, ProcessTask, Request, Supervisor},
    process_protocol as p,
};
use cell_blueprint_function::{
    NodeError, NodeErrorKind, OwnedOutputs,
    buffer::{self, BufferLimits, HostCall},
    typed, wire,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    sync::Arc,
    thread,
    time::Duration,
};

fn spec(
    module: &ValidatedModule,
    entry: u32,
) -> io::Result<&cell_blueprint_function::CallableSpec> {
    let binding = module
        .section()
        .entries
        .iter()
        .find(|e| e.entry_key == entry)
        .ok_or_else(|| p::invalid("entry missing"))?;
    module
        .section()
        .library
        .functions
        .iter()
        .find(|s| s.id == binding.function_id)
        .ok_or_else(|| p::invalid("callable missing"))
}
fn protocol(message: &'static str) -> ProcessError {
    ProcessError {
        kind: process::ErrorKind::Protocol,
        message,
        node_error: None,
    }
}
/// Caller supplies original admission and both already-reserved parent credit guards.
/// IPC copies and parsed outputs must be included in those original reservations.
pub struct ProcessBackend {
    supervisor: Supervisor,
}

struct SubmitSpec {
    admission: Admission,
    nonce: [u8; 16],
    module: Arc<ValidatedModule>,
    entry: u32,
    package_digest: [u8; 32],
    source: [u8; 48],
    request_wire: Vec<u8>,
    inputs: BTreeMap<u32, Vec<u8>>,
    execution_credit: Box<dyn Send>,
    output_credit: Box<dyn Send>,
    host: Option<crate::controlled_host::Context>,
}
impl ProcessBackend {
    pub fn new(supervisor: Supervisor) -> Self {
        Self { supervisor }
    }
    /// Observe the same original supervisor; this never starts or prepares work.
    pub fn drain_state(&self) -> process::SupervisorDrainState {
        self.supervisor.drain_state()
    }
    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &self,
        admission: Admission,
        nonce: [u8; 16],
        module: Arc<ValidatedModule>,
        entry: u32,
        package_digest: [u8; 32],
        source: [u8; 48],
        request_wire: Vec<u8>,
        inputs: BTreeMap<u32, Vec<u8>>,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
    ) -> Result<ProcessCall, ProcessError> {
        self.submit_inner(SubmitSpec {
            admission,
            nonce,
            module,
            entry,
            package_digest,
            source,
            request_wire,
            inputs,
            execution_credit,
            output_credit,
            host: None,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn submit_host(
        &self,
        admission: Admission,
        nonce: [u8; 16],
        module: Arc<ValidatedModule>,
        entry: u32,
        package_digest: [u8; 32],
        source: [u8; 48],
        request_wire: Vec<u8>,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
        context: crate::controlled_host::Context,
    ) -> Result<ProcessCall, ProcessError> {
        if module.section().profile != crate::section::HOST_TASK_PROFILE {
            return Err(protocol("progress Host Task profile required"));
        }
        self.submit_inner(SubmitSpec {
            admission,
            nonce,
            module,
            entry,
            package_digest,
            source,
            request_wire,
            inputs: BTreeMap::new(),
            execution_credit,
            output_credit,
            host: Some(context),
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn submit_number(
        &self,
        admission: Admission,
        nonce: [u8; 16],
        module: Arc<ValidatedModule>,
        entry: u32,
        package_digest: [u8; 32],
        source: [u8; 48],
        request_wire: Vec<u8>,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
        context: crate::controlled_host::Context,
    ) -> Result<ProcessCall, ProcessError> {
        if module.section().profile != crate::section::PUBLIC_NUMBER_TASK_PROFILE {
            return Err(protocol("public Number Task profile required"));
        }
        self.submit_inner(SubmitSpec {
            admission,
            nonce,
            module,
            entry,
            package_digest,
            source,
            request_wire,
            inputs: BTreeMap::new(),
            execution_credit,
            output_credit,
            host: Some(context),
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn submit_animator(
        &self,
        admission: Admission,
        nonce: [u8; 16],
        module: Arc<ValidatedModule>,
        entry: u32,
        package_digest: [u8; 32],
        source: [u8; 48],
        request_wire: Vec<u8>,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
        context: crate::controlled_host::Context,
    ) -> Result<ProcessCall, ProcessError> {
        if module.section().profile != crate::section::ANIMATOR_TASK_PROFILE {
            return Err(protocol("Scene Animator Task profile required"));
        }
        self.submit_inner(SubmitSpec {
            admission,
            nonce,
            module,
            entry,
            package_digest,
            source,
            request_wire,
            inputs: BTreeMap::new(),
            execution_credit,
            output_credit,
            host: Some(context),
        })
    }
    fn submit_inner(&self, submit: SubmitSpec) -> Result<ProcessCall, ProcessError> {
        let SubmitSpec {
            admission,
            nonce,
            module,
            entry,
            package_digest,
            source,
            request_wire,
            inputs,
            execution_credit,
            output_credit,
            host,
        } = submit;
        if matches!(
            module.section().profile.as_str(),
            crate::section::HOST_TASK_PROFILE
                | crate::section::PUBLIC_NUMBER_TASK_PROFILE
                | crate::section::ANIMATOR_TASK_PROFILE
        ) != host.is_some()
        {
            return Err(protocol("explicit Host profile/context mismatch"));
        }
        let callable = spec(&module, entry).map_err(|_| protocol("exact entry missing"))?;
        let (control, payloads, output_bytes, output_slots) =
            match module.section().profile.as_str() {
                crate::section::PUBLIC_NUMBER_TASK_PROFILE => {
                    if !inputs.is_empty() {
                        return Err(protocol("public Number payload slots forbidden"));
                    }
                    cell_blueprint_function::public_number_host::decode_request(
                        callable,
                        &request_wire,
                        Default::default(),
                    )
                    .map_err(|_| protocol("invalid public Number input Wire"))?;
                    (request_wire, inputs, 0, 0)
                }
                crate::section::ANIMATOR_TASK_PROFILE => {
                    if !inputs.is_empty() {
                        return Err(protocol("Scene Animator payload slots forbidden"));
                    }
                    cell_blueprint_function::animator_host::decode_request(
                        callable,
                        &request_wire,
                        Default::default(),
                    )
                    .map_err(|_| protocol("invalid Scene Animator input Wire"))?;
                    (request_wire, inputs, 0, 0)
                }
                crate::section::HOST_TASK_PROFILE => {
                    if !inputs.is_empty() {
                        return Err(protocol("Host Task payloads forbidden"));
                    }
                    cell_blueprint_function::host_task::decode_request(
                        callable,
                        &request_wire,
                        Default::default(),
                    )
                    .map_err(|_| protocol("invalid Host Task scalar request"))?;
                    (request_wire, inputs, 0, 0)
                }
                crate::section::PROFILE => {
                    if !inputs.is_empty() {
                        return Err(protocol("scalar payloads forbidden"));
                    }
                    wire::decode_request(callable, &request_wire, Default::default())
                        .map_err(|_| protocol("invalid scalar request"))?;
                    (request_wire, inputs, 0, 0)
                }
                crate::section::TYPED_PROFILE => {
                    if !inputs.is_empty() || request_wire.capacity() > 1024 * 1024 {
                        return Err(protocol("typed raw wire budget exceeded"));
                    }
                    typed::wire::decode_request(
                        &module.section().library,
                        callable,
                        &request_wire,
                        Default::default(),
                    )
                    .map_err(|_| protocol("invalid typed request"))?;
                    (
                        Vec::new(),
                        BTreeMap::from([(1, request_wire)]),
                        1024 * 1024,
                        1,
                    )
                }
                crate::section::BUFFER_PROFILE => {
                    let lengths = inputs
                        .iter()
                        .map(|(slot, bytes)| (*slot, bytes.len()))
                        .collect();
                    buffer::validate_request_lengths(
                        callable,
                        &request_wire,
                        &lengths,
                        BufferLimits::default(),
                    )
                    .map_err(|_| protocol("invalid buffer request"))?;
                    let output_bytes = callable
                        .outputs
                        .iter()
                        .filter(|port| {
                            port.value_type == cell_blueprint_function::ScalarType::Bytes
                        })
                        .try_fold(0usize, |sum, port| {
                            let bytes = match port.constraints {
                                cell_blueprint_function::ScalarConstraints::Bytes { max_bytes } => {
                                    max_bytes as usize
                                }
                                _ => BufferLimits::default().block_bytes,
                            };
                            sum.checked_add(bytes)
                                .filter(|n| *n <= BufferLimits::default().output_bytes)
                        })
                        .ok_or_else(|| {
                            protocol("buffer contract output capacity exceeds transport ceiling")
                        })?;
                    (request_wire, inputs, output_bytes.max(1), 256)
                }
                _ => return Err(protocol("unsupported profile")),
            };
        let mut request = Request::new(
            nonce,
            module.clone(),
            entry,
            package_digest,
            source,
            control,
        )?
        .with_payload_slots(payloads, output_bytes, output_slots)?;
        if let Some(context) = host {
            request = if module.section().profile == crate::section::ANIMATOR_TASK_PROFILE {
                request.with_animator_context(context)?
            } else if module.section().profile == crate::section::PUBLIC_NUMBER_TASK_PROFILE {
                request.with_number_context(context)?
            } else {
                request.with_host(context)?
            };
        }
        let task = self
            .supervisor
            .launch(admission, request, execution_credit, output_credit)?;
        Ok(ProcessCall {
            module,
            entry,
            task,
        })
    }
}
pub enum CheckedOutcome {
    Scalar(OwnedOutputs),
    Typed(typed::OwnedOutputs),
    Buffer(buffer::CompletedControl),
    Business(NodeError),
}
/// Cannot detach raw payloads from the transport guard; it survives FIFO retry.
pub struct ValidatedProcessOutput {
    outcome: CheckedOutcome,
    transport: ProcessOutput,
}
impl ValidatedProcessOutput {
    pub fn outcome(&self) -> &CheckedOutcome {
        &self.outcome
    }
    pub fn control(&self) -> &[u8] {
        self.transport.control()
    }
    pub fn payloads(&self) -> &BTreeMap<u32, Vec<u8>> {
        self.transport.payloads()
    }
    pub fn pid(&self) -> u32 {
        self.transport.pid()
    }
}
pub struct ProcessCall {
    module: Arc<ValidatedModule>,
    entry: u32,
    task: ProcessTask,
}
impl ProcessCall {
    pub fn try_number_request(&self) -> Option<crate::controlled_number::Request> {
        self.task.try_number_request()
    }
    pub fn reply_number(
        &self,
        request: crate::controlled_number::Request,
        response: crate::controlled_number::Response,
    ) -> Result<(), ProcessError> {
        self.task.reply_number(request, response)
    }

    pub fn try_animator_request(&self) -> Option<crate::controlled_animator::Request> {
        self.task.try_animator_request()
    }
    pub fn reply_animator(
        &self,
        request: crate::controlled_animator::Request,
        response: crate::controlled_animator::Response,
    ) -> Result<(), ProcessError> {
        self.task.reply_animator(request, response)
    }

    pub fn try_host_request(&self) -> Option<crate::controlled_host::Request> {
        self.task.try_host_request()
    }
    pub fn reply_host(
        &self,
        request: crate::controlled_host::Request,
        response: crate::controlled_host::Response,
    ) -> Result<(), ProcessError> {
        self.task.reply_host(request, response)
    }

    pub fn set_completion_waker(&self, wake: Option<Arc<dyn Fn() + Send + Sync + 'static>>) {
        self.task.set_completion_waker(wake);
    }
    pub fn cancel(&self) {
        self.task.cancel();
    }
    pub fn phase(&self) -> process::Phase {
        self.task.phase()
    }
    pub fn pid(&self) -> Option<u32> {
        self.task.pid()
    }
    /// Once-only actual-reap receipt. Backpressure callers retain this same output.
    pub fn try_recv(&self) -> Option<Result<ValidatedProcessOutput, ProcessError>> {
        self.task.try_recv().map(|result| {
            result.and_then(|transport| {
                let callable =
                    spec(&self.module, self.entry).map_err(|_| protocol("exact entry missing"))?;
                let status = transport.status();
                let outcome = match self.module.section().profile.as_str() {
                    crate::section::PUBLIC_NUMBER_TASK_PROFILE
                        if transport.payloads().is_empty() =>
                    {
                        check(
                            cell_blueprint_function::public_number_host::decode_response(
                                callable,
                                status,
                                transport.control(),
                                Default::default(),
                            ),
                            CheckedOutcome::Scalar,
                        )?
                    }
                    crate::section::ANIMATOR_TASK_PROFILE if transport.payloads().is_empty() => {
                        check(
                            cell_blueprint_function::animator_host::decode_response(
                                callable,
                                status,
                                transport.control(),
                                Default::default(),
                            ),
                            CheckedOutcome::Scalar,
                        )?
                    }
                    crate::section::HOST_TASK_PROFILE if transport.payloads().is_empty() => check(
                        cell_blueprint_function::host_task::decode_response(
                            callable,
                            status,
                            transport.control(),
                            Default::default(),
                        ),
                        CheckedOutcome::Scalar,
                    )?,
                    crate::section::PROFILE if transport.payloads().is_empty() => check(
                        wire::decode_response(
                            callable,
                            status,
                            transport.control(),
                            Default::default(),
                        ),
                        CheckedOutcome::Scalar,
                    )?,
                    crate::section::TYPED_PROFILE
                        if status == 1 && transport.payloads().is_empty() =>
                    {
                        check(
                            typed::wire::decode_response(
                                &self.module.section().library,
                                callable,
                                status,
                                transport.control(),
                                Default::default(),
                            ),
                            CheckedOutcome::Typed,
                        )?
                    }
                    crate::section::TYPED_PROFILE
                        if transport.control().is_empty()
                            && transport.payloads().len() == 1
                            && transport.payloads().contains_key(&1) =>
                    {
                        check(
                            typed::wire::decode_response(
                                &self.module.section().library,
                                callable,
                                status,
                                &transport.payloads()[&1],
                                Default::default(),
                            ),
                            CheckedOutcome::Typed,
                        )?
                    }
                    crate::section::BUFFER_PROFILE => {
                        let lengths = transport
                            .payloads()
                            .iter()
                            .map(|(slot, bytes)| (*slot, bytes.len()))
                            .collect();
                        check(
                            buffer::validate_completed_lengths(
                                callable,
                                status,
                                transport.control(),
                                &lengths,
                                Default::default(),
                            ),
                            CheckedOutcome::Buffer,
                        )?
                    }
                    _ => return Err(protocol("candidate profile shape differs")),
                };
                Ok(ValidatedProcessOutput { outcome, transport })
            })
        })
    }
}
fn check<T>(
    result: Result<T, NodeError>,
    success: impl FnOnce(T) -> CheckedOutcome,
) -> Result<CheckedOutcome, ProcessError> {
    match result {
        Ok(value) => Ok(success(value)),
        Err(error) if error.kind() == NodeErrorKind::Business => {
            Ok(CheckedOutcome::Business(error))
        }
        Err(error) => Err(ProcessError {
            kind: process::ErrorKind::Protocol,
            message: "parent rejected candidate Wire/contract",
            node_error: Some(error),
        }),
    }
}

/// Dedicated binary entry. No guest-selected paths, CLI, Runtime issuer or grants.
pub fn helper_main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let (kind, nonce, bytes) = p::read_frame(&mut input)?;
    if kind != p::Kind::Job {
        return Err(p::invalid("expected Job"));
    }
    let job = p::JobHeader::decode(&bytes)?;
    p::write_frame(&mut output, p::Kind::Ready, nonce, &bytes)?;
    let result = run_child(&mut input, &mut output, nonce, job);
    if let Err(error) = result {
        // System failures remain system failures. Business only travels full Wire.
        let tag: u16 = match error.kind {
            NativeErrorKind::Budget | NativeErrorKind::Fuel => 2,
            NativeErrorKind::Trap => 3,
            NativeErrorKind::Deadline | NativeErrorKind::PreparationDeadline => 4,
            _ => 1,
        };
        p::write_frame(&mut output, p::Kind::Failed, nonce, &tag.to_le_bytes())?;
    }
    Ok(())
}
fn native_protocol(error: impl std::fmt::Display) -> NativeError {
    NativeError {
        kind: NativeErrorKind::Abi,
        message: error.to_string(),
        node_error: None,
    }
}
fn frame(
    input: &mut impl Read,
    expected: p::Kind,
    nonce: [u8; 16],
) -> Result<Vec<u8>, NativeError> {
    let (kind, got, body) = p::read_frame(input).map_err(native_protocol)?;
    if kind != expected || got != nonce {
        return Err(native_protocol("input frame identity/order differs"));
    }
    Ok(body)
}
fn send(
    output: &mut impl Write,
    kind: p::Kind,
    nonce: [u8; 16],
    bytes: &[u8],
) -> Result<(), NativeError> {
    p::write_frame(output, kind, nonce, bytes).map_err(native_protocol)
}
fn send_payload(
    output: &mut impl Write,
    nonce: [u8; 16],
    slot: u32,
    bytes: &[u8],
) -> Result<(), NativeError> {
    if bytes.is_empty() {
        return send(
            output,
            p::Kind::OutputChunk,
            nonce,
            &p::chunk_body(slot, 0, 0, &[]).map_err(native_protocol)?,
        );
    }
    for (index, chunk) in bytes.chunks(p::MAX_CONTROL - 12).enumerate() {
        let body = p::chunk_body(
            slot,
            (index * (p::MAX_CONTROL - 12)) as u32,
            bytes.len() as u32,
            chunk,
        )
        .map_err(native_protocol)?;
        send(output, p::Kind::OutputChunk, nonce, &body)?;
    }
    Ok(())
}
fn run_child(
    input: &mut impl Read,
    output: &mut impl Write,
    nonce: [u8; 16],
    job: p::JobHeader,
) -> Result<(), NativeError> {
    let module = frame(input, p::Kind::Module, nonce)?;
    if module.len() != job.module_bytes as usize
        || <[u8; 32]>::from(Sha256::digest(&module)) != job.module_digest
    {
        return Err(native_protocol("module exact digest/length differs"));
    }
    let module = Arc::new(ValidatedModule::validate(module.into()).map_err(native_protocol)?);
    let expected = match job.profile {
        p::Profile::Scalar => crate::section::PROFILE,
        p::Profile::Typed => crate::section::TYPED_PROFILE,
        p::Profile::Buffer => crate::section::BUFFER_PROFILE,
        p::Profile::HostTask => crate::section::HOST_TASK_PROFILE,
        p::Profile::PublicNumberTask => crate::section::PUBLIC_NUMBER_TASK_PROFILE,
        p::Profile::AnimatorTask => crate::section::ANIMATOR_TASK_PROFILE,
    };
    if module.section().profile != expected {
        return Err(native_protocol("module profile differs"));
    }
    let callable = spec(&module, job.entry).map_err(native_protocol)?;
    let control = frame(input, p::Kind::Control, nonce)?;
    if control.len() != job.control_bytes as usize {
        return Err(native_protocol("control length differs"));
    }
    if matches!(
        job.profile,
        p::Profile::HostTask | p::Profile::PublicNumberTask | p::Profile::AnimatorTask
    ) {
        let token = p::read_fixed::<{ crate::controlled_host::TOKEN_BYTES }>(
            &mut *input,
            p::Kind::HostContext,
            nonce,
        )
        .map_err(native_protocol)?;
        let context = crate::controlled_host::Context::new(token).map_err(native_protocol)?;
        if !frame(input, p::Kind::InputsEnd, nonce)?.is_empty() {
            return Err(native_protocol("Host Task InputsEnd must be empty"));
        }
        let (status, response) = crate::controlled_native::run(
            &module, job.entry, &control, context, nonce, input, output,
        )?;
        return send(
            output,
            if status == 1 {
                p::Kind::CandidateStatus1
            } else {
                p::Kind::Candidate
            },
            nonce,
            &response,
        );
    }
    let mut payloads = p::Payloads::default();
    loop {
        let (kind, got, body) = p::read_frame(&mut *input).map_err(native_protocol)?;
        if got != nonce {
            return Err(native_protocol("input nonce differs"));
        }
        if kind == p::Kind::InputsEnd && body.is_empty() {
            break;
        }
        if kind != p::Kind::InputChunk {
            return Err(native_protocol("expected input chunk"));
        }
        payloads
            .ingest(&body, job.input_bytes as usize, job.input_slots as usize)
            .map_err(native_protocol)?;
    }
    if !payloads.complete()
        || payloads.values().len() != job.input_slots as usize
        || payloads.values().values().map(Vec::len).sum::<usize>() != job.input_bytes as usize
    {
        return Err(native_protocol("incomplete input payload"));
    }
    let mut payloads = payloads.into_values();
    let backend = NativeBackend::new()?;
    let preparation = backend.prepare(module.clone())?;
    loop {
        if let Some(result) = preparation.try_recv() {
            result?;
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    send(output, p::Kind::Prepared, nonce, &[])?;
    if job.profile == p::Profile::Buffer {
        let host = HostCall::from_wire(
            callable,
            &control,
            payloads,
            BufferLimits {
                output_bytes: (job.output_bytes as usize).max(1),
                ..Default::default()
            },
        )
        .map_err(native_protocol)?;
        let task = backend.submit_child_buffer_candidate(module.clone(), job.entry, host)?;
        let candidate = loop {
            if let Some(result) = task.try_recv() {
                break result?;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let status = candidate.candidate_status();
        if status == 0 {
            // Native already strictly checked this bounded control. Recover original
            // sparse slot identities without copying payloads or rewriting control.
            let control: serde_json::Value =
                serde_json::from_slice(candidate.control()).map_err(native_protocol)?;
            let mut lengths = BTreeMap::new();
            for (key, value) in &candidate.outputs().buffers {
                let slot = control["outputs"][key]["slot"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| native_protocol("validated buffer slot missing"))?;
                lengths.insert(slot, value.len());
            }
            let checked = buffer::validate_completed_lengths(
                callable,
                status,
                candidate.control(),
                &lengths,
                Default::default(),
            )
            .map_err(native_protocol)?;
            for (key, (slot, _)) in checked.buffers {
                send_payload(output, nonce, slot, &candidate.outputs().buffers[&key])?;
            }
        }
        send(
            output,
            if status == 1 {
                p::Kind::CandidateStatus1
            } else {
                p::Kind::Candidate
            },
            nonce,
            candidate.control(),
        )?;
    } else {
        let request = if job.profile == p::Profile::Typed {
            if !control.is_empty() || payloads.len() != 1 {
                return Err(native_protocol("typed input shape differs"));
            }
            payloads
                .remove(&1)
                .ok_or_else(|| native_protocol("typed slot1 missing"))?
        } else {
            if !payloads.is_empty() {
                return Err(native_protocol("scalar payload forbidden"));
            }
            control
        };
        let task = backend.submit_child_candidate(module, job.entry, request)?;
        let candidate = loop {
            if let Some(result) = task.try_recv() {
                break result?;
            }
            thread::sleep(Duration::from_millis(1));
        };
        let status = candidate.candidate_status();
        let terminal = if status == 1 {
            p::Kind::CandidateStatus1
        } else {
            p::Kind::Candidate
        };
        if job.profile == p::Profile::Typed && status == 0 {
            send_payload(output, nonce, 1, &candidate.wire)?;
            send(output, terminal, nonce, &[])?;
        } else {
            send(output, terminal, nonce, &candidate.wire)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod parent_validation_tests {
    use super::*;
    use cell_blueprint_function::{CallableErrorSpec, CallableKind, LibrarySpec};

    #[test]
    fn parent_sdk_errors_keep_identity_and_business_requires_declaration() {
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        let callable = &mut library.functions[0];
        callable.call_kind = CallableKind::Task;
        let mut other = callable.outputs[0].clone();
        other.key = "other".into();
        callable.outputs.push(other);
        let partial = br#"{"wire_version":1,"outputs":{"result":{"kind":"number","value":1}}}"#;
        let business = br#"{"wire_version":1,"error":{"code":"org.example.math.invalid_input","message":"invalid input","field":"a"}}"#;
        for (status, bytes, code) in [
            (0, partial.as_slice(), "cell.sdk.invalid_output"),
            (1, &[0xff][..], "cell.sdk.invalid_output"),
            (1, business.as_slice(), "cell.sdk.undeclared_error"),
        ] {
            let failure = check(
                wire::decode_response(callable, status, bytes, Default::default()),
                CheckedOutcome::Scalar,
            )
            .err()
            .expect("invalid candidate must remain a system failure");
            let node = failure.node_error().expect("parent SDK error retained");
            assert_ne!(node.kind(), NodeErrorKind::Business);
            assert_eq!(node.code(), code);
            assert_eq!(node.field(), None);
        }
        callable.errors.push(CallableErrorSpec {
            code: "org.example.math.invalid_input".into(),
            name: "Invalid".into(),
            description: String::new(),
            retryable: false,
        });
        let outcome = check(
            wire::decode_response(callable, 1, business, Default::default()),
            CheckedOutcome::Scalar,
        )
        .expect("only frozen-contract declared Business may pass");
        let CheckedOutcome::Business(node) = outcome else {
            panic!("declared error lost Business identity");
        };
        assert_eq!(node.code(), "org.example.math.invalid_input");
        assert_eq!(node.field(), Some("a"));
        assert!(protocol("transport failure").node_error().is_none());
    }
}
