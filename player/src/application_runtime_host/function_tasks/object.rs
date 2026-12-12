//! A slot is private to one behavior generation and exact frozen package.
//! Queue order is dispatch order, never the random HostTaskHandle order.
use super::*;
use cell_blueprint_function::{ScalarValue, node_v2::*, object::Receiver};
use cell_blueprint_function_wasm::ValidatedModule;
use cell_runtime::SnapshotHandle;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct Key {
    instance: InstanceHandle,
    source: [cell_id::CellId; 3],
    package: String,
    module: String,
    slot: String,
}

#[derive(Default)]
pub(super) struct Objects {
    slots: BTreeMap<Key, SnapshotHandle>,
    sequence: u64,
}
impl Objects {
    pub(super) fn retire(&mut self, owner: OwnerHandle) {
        self.slots.retain(|key, _| key.instance.owner != owner);
    }

    pub(super) fn queue(
        &mut self,
        instance: InstanceHandle,
        binding: &CompiledLibraryCall,
        module: Arc<ValidatedModule>,
        arguments: NamedValues,
    ) -> Result<Work, LibraryCallError> {
        let ImplementationRef::Wasm {
            entry_key,
            package_digest,
            module_digest,
            ..
        } = &binding.reference().implementation
        else {
            return Err(protocol("object implementation missing"));
        };
        let source = binding
            .package_source()
            .ok_or_else(|| protocol("object package source missing"))?;
        let id = derive_parameter_id(
            binding.reference().identity.library.namespace,
            &binding.spec().id,
            cell_blueprint_function::OBJECT_SLOT_KEY,
        )
        .map_err(protocol)?;
        let ScalarValue::String(slot) = binding.scalar_parameter(&id)? else {
            return Err(protocol("object slot must be a string"));
        };
        if slot.trim().is_empty() {
            return Err(failure(
                LibraryCallErrorKind::Input,
                "object_slot",
                "object slot is empty",
            ));
        }
        let key = Key {
            instance,
            source: [source.project, source.asset, source.revision],
            package: package_digest.clone(),
            module: module_digest.clone(),
            slot,
        };
        let mut inputs = binding
            .validate_inputs(arguments, 64 * 1024)?
            .into_iter()
            .map(|(id, value)| (binding.inputs()[&id].key.clone(), value))
            .collect::<BTreeMap<_, _>>();
        let mut args = Vec::new();
        for port in &binding.spec().inputs {
            args.push(match inputs.remove(&port.key) {
                Some(Value::Bool(v)) => FrameValue::Bool(v),
                Some(Value::Int(v)) => FrameValue::Int(v),
                Some(Value::Float(v)) => FrameValue::Float(v),
                Some(Value::Str(v)) => FrameValue::String(v),
                _ => return Err(protocol("object scalar input missing")),
            });
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| protocol("object sequence exhausted"))?;
        Ok(Work {
            key,
            sequence: self.sequence,
            entry: *entry_key,
            module,
            args,
            task: None,
            next: None,
        })
    }
    pub(super) fn heads(
        &mut self,
        pending: &BTreeMap<HostTaskHandle, Pending>,
        session: &RunSession,
    ) -> Vec<HostTaskHandle> {
        self.slots.retain(|k, _| {
            session
                .validate_handle(RuntimeHandle::Instance(k.instance))
                .is_ok()
        });
        let mut heads = BTreeMap::new();
        for (ticket, p) in pending {
            if let Some(w) = &p.object {
                let head = heads.entry(&w.key).or_insert((w.sequence, *ticket));
                *head = (*head).min((w.sequence, *ticket));
            }
        }
        heads.into_values().map(|(_, t)| t).collect()
    }
}

pub(super) struct Work {
    key: Key,
    sequence: u64,
    entry: u32,
    module: Arc<ValidatedModule>,
    args: Vec<FrameValue>,
    task: Option<platform::ObjectTask>,
    next: Option<Box<[u8]>>,
}
impl Work {
    pub(super) fn set_wake(&mut self, wake: Option<crate::platform::RuntimeWaker>) {
        if let Some(task) = &mut self.task {
            task.set_completion_waker(wake);
        }
    }
    fn poll(
        &mut self,
        backend: &mut Option<platform::Backend>,
        policy: &BackendPolicy,
        #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
        launch: &mut Option<native::Launch>,
        wake: Option<crate::platform::RuntimeWaker>,
        session: &RunSession,
        slot: Option<&SnapshotHandle>,
        binding: &CompiledLibraryCall,
    ) -> Result<Option<HostValues>, LibraryCallError> {
        let module = self
            .module
            .object_module()
            .ok_or_else(|| protocol("missing object API"))?;
        let api = module
            .object_api()
            .ok_or_else(|| protocol("missing object API"))?;
        let index = self.entry as usize;
        if self.task.is_none() {
            if index != 0 {
                let handle = slot.ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Input,
                        "object_slot",
                        "construct the object before calling a method",
                    )
                })?;
                let state = session.snapshot_state(handle).map_err(protocol)?;
                let mut record = decode_request_frame(state, limits()).map_err(protocol)?;
                self.args
                    .insert(0, record.pop().ok_or_else(|| protocol("missing snapshot"))?);
            }
            api.check_request(index, &self.args).map_err(protocol)?;
            let request = encode_request_frame(&self.args, limits()).map_err(protocol)?;
            if backend.is_none() {
                *backend = Some(policy.create()?);
            }
            let backend = backend.as_mut().unwrap();
            #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
            backend.set_launch(launch.take().ok_or_else(LibraryCallError::unavailable)?);
            let mut task = backend.submit_object(
                self.module.clone(),
                self.entry,
                request.into_boxed_slice().into_vec(),
            )?;
            task.set_completion_waker(wake);
            self.task = Some(task);
        }
        let Some(receipt) = self.task.as_mut().unwrap().poll() else {
            return Ok(None);
        };
        let outcome = receipt?;
        encode_response_frame(&outcome, limits()).map_err(protocol)?;
        module.manifest().nodes[index]
            .validate_outcome(&outcome)
            .map_err(protocol)?;
        let values = match outcome {
            NodeCallOutcome::BusinessError(err) => {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Business,
                    &format!("{}.{}", api.library.id, err.code),
                    err.detail,
                ));
            }
            NodeCallOutcome::Ok(values) => values,
        };
        api.check_success(index, &values).map_err(protocol)?;
        let method = index.checked_sub(1).map(|i| &api.methods[i]);
        let writes = method.is_none_or(|m| m.receiver == Receiver::Write);
        let state = if writes { &values[0] } else { &self.args[0] };
        let FrameValue::Struct(fields) = state else {
            return Err(protocol("object snapshot missing"));
        };
        let mut outputs = fields
            .iter()
            .map(|(_, v)| scalar(v))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(method) = method {
            for value in values
                .iter()
                .skip(usize::from(writes))
                .take(method.outputs.len())
            {
                outputs.push(scalar(value)?);
            }
            if !method.emits.is_empty() {
                let Some(FrameValue::Array(events)) = values.last() else {
                    return Err(protocol("missing events"));
                };
                let mut counts = vec![0i64; method.emits.len()];
                for event in events {
                    if let FrameValue::Int(i) = event {
                        counts[*i as usize] += 1;
                    }
                }
                outputs.extend(counts.into_iter().map(Value::Int));
            }
        }
        if outputs.len() != binding.spec().outputs.len() {
            return Err(protocol("object output projection differs"));
        }
        let ports = binding
            .outputs()
            .iter()
            .map(|(id, p)| (p.key.as_str(), *id))
            .collect::<BTreeMap<_, _>>();
        let named = binding
            .spec()
            .outputs
            .iter()
            .zip(outputs)
            .map(|(port, value)| (ports[port.key.as_str()], value))
            .collect();
        let checked = binding.validate_outputs(named, 64 * 1024)?;
        if writes {
            self.next = Some(
                encode_request_frame(std::slice::from_ref(state), limits())
                    .map_err(protocol)?
                    .into_boxed_slice(),
            );
        }
        Ok(Some(
            checked
                .into_iter()
                .map(|(id, v)| (id.to_string(), v))
                .collect(),
        ))
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.cancel();
        }
    }
}

pub(super) fn limits() -> FrameLimits {
    FrameLimits {
        max_bytes: 64 * 1024,
        max_nodes: 512,
        max_depth: 4,
        ..Default::default()
    }
}
pub(super) fn protocol(e: impl std::fmt::Display) -> LibraryCallError {
    failure(LibraryCallErrorKind::Protocol, "object", e.to_string())
}
fn scalar(value: &FrameValue) -> Result<Value, LibraryCallError> {
    Ok(match value {
        FrameValue::Int(v) => Value::Int(*v),
        FrameValue::Float(v) => Value::Float(*v),
        FrameValue::Bool(v) => Value::Bool(*v),
        FrameValue::String(v) => Value::Str(v.clone()),
        _ => return Err(protocol("object scalar output missing")),
    })
}

pub(super) fn drain(
    ticket: HostTaskHandle,
    pending: &mut Pending,
    objects: &mut Objects,
    backend: &mut Option<platform::Backend>,
    policy: &BackendPolicy,
    session: &mut RunSession,
) -> Result<bool, String> {
    if session
        .validate_handle(RuntimeHandle::Instance(ticket.instance))
        .is_err()
    {
        return Ok(true);
    }
    let work = pending.object.as_mut().unwrap();
    let slot = objects.slots.get(&work.key);
    if pending.grant.is_active() && pending.completed.is_none() {
        match work.poll(
            backend,
            policy,
            #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
            &mut pending.launch,
            pending.wake.clone(),
            session,
            slot,
            &pending.binding,
        ) {
            Ok(None) => return Ok(false),
            Ok(Some(values)) => pending.completed = Some(Ok(values)),
            Err(e) => pending.completed = Some(Err(e)),
        }
    }
    if !pending.grant.is_active() {
        if let Some(task) = work.task.take() {
            task.cancel();
        }
        pending.completed = Some(Err(failure(
            LibraryCallErrorKind::Permission,
            "execution_grant",
            "object execution grant revoked",
        )));
    }
    let result = pending.completed.as_mut().unwrap();
    if completion_bytes(result) > session.limits().event_bytes
        || completion_bytes(result) > session.limits().live_bytes
        || work
            .next
            .as_ref()
            .is_some_and(|s| s.len() > session.limits().event_bytes)
    {
        *result = Err(failure(
            LibraryCallErrorKind::Budget,
            "object",
            "object exceeds run limits",
        ));
    }
    if completion_bytes(result) > session.limits().event_bytes
        || completion_bytes(result) > session.limits().live_bytes
    {
        return Err("Run cannot admit a bounded object task error".to_owned());
    }
    let admitted = match (&*result, &work.next) {
        (Ok(values), Some(state)) => session
            .complete_snapshot_task(ticket, slot, state.clone(), values.clone())
            .map(|(_, handle)| handle),
        _ => session
            .complete_library_task(ticket, result.clone())
            .map(|_| None),
    };
    match admitted {
        Ok(handle) => {
            if let Some(handle) = handle {
                objects.slots.insert(work.key.clone(), handle);
            }
            Ok(true)
        }
        Err(e) if e.kind == RuntimeErrorKind::Budget => Ok(false),
        Err(e) if e.kind == RuntimeErrorKind::InvalidHandle => Ok(true),
        Err(e) => Err(e.to_string()),
    }
}
