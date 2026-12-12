//! The trusted composition root wires exact local event IDs to one sealed object.
//! An input event invokes a method. Replies carry business outputs, notifications
//! carry the final snapshot. Hidden ABI slots never become graph pins.
use super::*;
use blueprint::{EntryPort, InstanceHandle, NamedValues, Value, ValueType};
use blueprint_definition::{EventId, PortId};
use cell_blueprint_function::{
    ScalarType,
    node_v2::*,
    object::{Field, ObjectApi, Receiver},
};
use cell_runtime::{RunSession, SnapshotHandle};

#[derive(Default)]
pub struct ObjectRoutes {
    /// Instance event -> declared method ID.
    pub calls: BTreeMap<EventId, String>,
    /// Method ID -> optional reply event, with the method's output fields.
    pub replies: BTreeMap<String, EventId>,
    /// Method ID -> optional business error event. Only the declared code is exposed.
    pub failures: BTreeMap<String, EventId>,
    /// Object event key -> subscriber event with all snapshot fields.
    pub notifications: BTreeMap<String, EventId>,
}

struct Route {
    event: EventId,
    ports: Vec<PortId>,
}
struct Call {
    index: usize,
    ports: Vec<PortId>,
    reply: Option<Route>,
    failure: Option<Route>,
}
type Candidate = (u64, Result<NodeCallOutcome, String>);

#[must_use = "retain the binding to service calls, or release it before closing the owner"]
pub struct BoundObject<'a> {
    host: &'a UnifiedNodeV2Host,
    module: &'a ValidatedNodeV2Module,
    handle: SnapshotHandle,
    calls: BTreeMap<EventId, Call>,
    notifications: BTreeMap<String, Route>,
    candidate: Option<Candidate>,
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn matches_field(port: &EntryPort, field: &Field) -> bool {
    port.name == field.key
        && matches!(
            (&port.ty, field.ty),
            (ValueType::Float, ScalarType::Number)
                | (ValueType::Int, ScalarType::Integer)
                | (ValueType::Bool, ScalarType::Boolean)
                | (ValueType::Str, ScalarType::String)
        )
}
fn route(
    run: &RunSession,
    instance: InstanceHandle,
    event: EventId,
    fields: &[Field],
) -> Result<Route, String> {
    let ports = run.local_event_ports(instance, event).map_err(error)?;
    if ports.len() != fields.len() {
        return Err("object event field count mismatch".into());
    }
    let ports = fields
        .iter()
        .map(|field| {
            ports
                .iter()
                .find(|p| matches_field(p, field))
                .map(|p| p.id)
                .ok_or_else(|| format!("missing or mismatched object field {}", field.key))
        })
        .collect::<Result<_, _>>()?;
    Ok(Route { event, ports })
}
fn scalar(value: &FrameValue) -> Result<Value, String> {
    Ok(match value {
        FrameValue::Float(v) => Value::Float(*v),
        FrameValue::Int(v) => Value::Int(*v),
        FrameValue::Bool(v) => Value::Bool(*v),
        FrameValue::String(v) => Value::Str(v.clone()),
        _ => return Err("unexpected compound object output".into()),
    })
}
impl Route {
    fn output<'v>(
        &self,
        values: impl Iterator<Item = &'v FrameValue>,
    ) -> Result<(EventId, NamedValues), String> {
        Ok((
            self.event,
            self.ports
                .iter()
                .zip(values)
                .map(|(id, v)| Ok((*id, scalar(v)?)))
                .collect::<Result<_, String>>()?,
        ))
    }
}

impl UnifiedNodeV2Host {
    #[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    fn object_call(
        &self,
        module: &ValidatedNodeV2Module,
        index: usize,
        args: &[FrameValue],
    ) -> Result<NodeCallOutcome, String> {
        self.grant.validate_node_host()?;
        let result = self
            .executor
            .invoke_host_free(
                module,
                index as u32,
                args,
                cell_blueprint_function_wasm::unified_v2::native_executor::DEFAULT_FUEL,
            )
            .map_err(error)?;
        self.grant.validate_node_host()?;
        Ok(result)
    }

    #[cfg(any(target_arch = "wasm32", not(feature = "native-wasm-runtime")))]
    fn object_call(
        &self,
        _: &ValidatedNodeV2Module,
        _: usize,
        _: &[FrameValue],
    ) -> Result<NodeCallOutcome, String> {
        Err("snapshot execution requires the native Wasm runtime".into())
    }

    pub fn create_object(
        &self,
        run: &mut RunSession,
        instance: InstanceHandle,
        digest: &str,
        initial: &[FrameValue],
        routes: ObjectRoutes,
    ) -> Result<BoundObject<'_>, String> {
        let target = run.observe_instance(instance).map_err(error)?;
        if target.faulted
            || target.owner_state != cell_runtime::OwnerState::Ready
            || run.state() != cell_runtime::RunState::Running
        {
            return Err("object creation requires a live, running instance".into());
        }
        let module = self
            .libraries
            .objects
            .get(digest)
            .ok_or("object module not registered")?;
        let api = module.object_api().ok_or("missing object API")?;
        let mut calls = BTreeMap::new();
        let mut notifications = BTreeMap::new();
        if routes.calls.len() > api.methods.len()
            || routes
                .replies
                .keys()
                .chain(routes.failures.keys())
                .any(|k| !routes.calls.values().any(|v| k == v))
        {
            return Err("unbound object method or reply".into());
        }
        let mut bound = std::collections::BTreeSet::new();
        for (event, id) in routes.calls {
            let (index, method) = api
                .methods
                .iter()
                .enumerate()
                .find(|(_, m)| m.id == id)
                .ok_or("undeclared object method")?;
            if !bound.insert(index) {
                return Err("method bound twice".into());
            }
            let ports = route(run, instance, event, &method.inputs)?.ports;
            let reply = routes
                .replies
                .get(&id)
                .map(|e| route(run, instance, *e, &method.outputs))
                .transpose()?;
            let failure = if let Some(event) = routes.failures.get(&id) {
                if method.errors.is_empty() {
                    return Err("method declares no business errors".into());
                }
                let code =
                    cell_blueprint_function::object::scalar_field("code", PortValueKind::String)
                        .map_err(error)?;
                Some(route(run, instance, *event, &[code])?)
            } else {
                None
            };
            calls.insert(
                event,
                Call {
                    index: index + 1,
                    ports,
                    reply,
                    failure,
                },
            );
        }
        for (name, event) in routes.notifications {
            if !api.events.contains(&name) {
                return Err("undeclared object event".into());
            }
            notifications.insert(name, route(run, instance, event, &api.fields)?);
        }
        let NodeCallOutcome::Ok(state) = self.object_call(module, 0, initial)? else {
            return Err("object creation failed".into());
        };
        let bytes = encode_request_frame(&state, FrameLimits::default()).map_err(error)?;
        let handle = run
            .install_snapshot(
                instance,
                bytes.into_boxed_slice(),
                calls.keys().copied().collect(),
            )
            .map_err(error)?;
        Ok(BoundObject {
            host: self,
            module,
            handle,
            calls,
            notifications,
            candidate: None,
        })
    }
}

impl BoundObject<'_> {
    pub fn api(&self) -> &ObjectApi {
        self.module.object_api().expect("validated object binding")
    }
    pub fn release(&mut self, run: &mut RunSession) -> Result<(), String> {
        run.release_snapshot(&self.handle).map_err(error)?;
        self.candidate = None;
        Ok(())
    }

    fn read(&self, run: &RunSession) -> Result<Vec<FrameValue>, String> {
        self.host.grant.validate_node_host()?;
        let bytes = run.snapshot_state(&self.handle).map_err(error)?;
        decode_request_frame(bytes, FrameLimits::default()).map_err(error)
    }
    pub fn property(&self, run: &RunSession, key: &str) -> Result<Value, String> {
        let state = self.read(run)?;
        let [FrameValue::Struct(fields)] = state.as_slice() else {
            return Err("invalid snapshot".into());
        };
        let (_, value) = fields
            .iter()
            .find(|(k, _)| k == key)
            .ok_or("undeclared object property")?;
        scalar(value)
    }

    fn invoke(
        &self,
        run: &RunSession,
        call: &Call,
        inputs: &NamedValues,
    ) -> Result<NodeCallOutcome, String> {
        let mut args = self.read(run)?;
        for id in &call.ports {
            args.push(match inputs.get(id) {
                Some(Value::Int(v)) => FrameValue::Int(*v),
                Some(Value::Float(v)) => FrameValue::Float(*v),
                Some(Value::Bool(v)) => FrameValue::Bool(*v),
                Some(Value::Str(v)) => FrameValue::String(v.clone()),
                _ => return Err("invalid object input".into()),
            });
        }
        self.host.object_call(self.module, call.index, &args)
    }

    /// Service one FIFO entry outside the VM. A full output queue retains the
    /// exact candidate. Re-entering never runs that guest invocation twice.
    pub fn service_one(&mut self, run: &mut RunSession) -> Result<Option<NodeCallOutcome>, String> {
        let Some((seq, event, inputs)) = run.snapshot_request(&self.handle).map_err(error)? else {
            return Ok(None);
        };
        let call = &self.calls[&event];
        if self.candidate.is_none() {
            self.candidate = Some((seq, self.invoke(run, call, inputs)));
        }
        let (ticket, result) = self.candidate.as_ref().unwrap();
        if *ticket != seq {
            return Err("stale object receipt".into());
        }
        let mut next = None;
        let mut messages = vec![];
        let mut reply = vec![];
        if let Ok(NodeCallOutcome::Ok(values)) = result
            && self.host.grant.is_active()
        {
            let method = &self.api().methods[call.index - 1];
            let start = usize::from(method.receiver == Receiver::Write);
            reply.extend_from_slice(&values[start..start + method.outputs.len()]);
            if let Some(route) = &call.reply {
                messages.push(route.output(reply.iter())?);
            }
            if start != 0 {
                next = Some(
                    encode_request_frame(&values[..1], FrameLimits::default())
                        .map_err(error)?
                        .into_boxed_slice(),
                );
                if let (FrameValue::Struct(fields), Some(FrameValue::Array(events))) =
                    (&values[0], values.last())
                {
                    for index in events {
                        let FrameValue::Int(index) = index else {
                            return Err("invalid object event".into());
                        };
                        if let Some(route) = self.notifications.get(&method.emits[*index as usize])
                        {
                            messages.push(route.output(fields.iter().map(|(_, v)| v))?);
                        }
                    }
                }
            }
        }
        if let (Ok(NodeCallOutcome::BusinessError(failure)), Some(route)) = (result, &call.failure)
        {
            messages.push(route.output([FrameValue::String(failure.code.clone())].iter())?);
        }
        if !self.host.grant.is_active() {
            run.complete_snapshot(&self.handle, seq, None, vec![])
                .map_err(error)?;
            self.candidate = None;
            return Err("object execution grant revoked".into());
        }
        run.complete_snapshot(&self.handle, seq, next, messages)
            .map_err(error)?;
        match self.candidate.take().unwrap().1? {
            NodeCallOutcome::Ok(_) => Ok(Some(NodeCallOutcome::Ok(reply))),
            failure => Ok(Some(failure)),
        }
    }
}
