use super::wire::{self, BusinessError, Failure, Request, Response, Values, WireValue};
use super::*;
use crate::BlueprintScalar;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{self, Read, Write},
    rc::Rc,
    sync::Arc,
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Direction {
    Input,
    Output,
}
/// Call-local marker and slot. No payload, serialization or Runtime authority.
#[derive(Clone)]
pub struct Bytes {
    marker: Arc<()>,
    slot: u32,
    direction: Direction,
}
impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bytes")
            .field("direction", &self.direction)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Debug)]
pub enum FieldValue {
    Scalar(ScalarValue),
    Bytes(Bytes),
}
mod sealed {
    pub trait Field {}
    pub trait Outputs {}
}
pub trait BlueprintBufferField: sealed::Field + Sized {
    const TYPE: ScalarType;
    const INTEGER_BOUNDS: Option<(i64, i64)> = None;
    fn from_field(value: &FieldValue) -> NodeResult<Self>;
    fn into_field(self) -> NodeResult<FieldValue>;
}
macro_rules! scalar_fields{($($ty:ty),+) => {$ (impl sealed::Field for $ty{}impl BlueprintBufferField for $ty{const TYPE:ScalarType=<$ty as BlueprintScalar>::TYPE;const INTEGER_BOUNDS:Option<(i64,i64)>=<$ty as BlueprintScalar>::INTEGER_BOUNDS;fn from_field(v:&FieldValue)->NodeResult<Self>{match v{FieldValue::Scalar(v)=><$ty as BlueprintScalar>::from_value(v),_=>Err(NodeError::invalid_input("expected scalar field"))}}fn into_field(self)->NodeResult<FieldValue>{Ok(FieldValue::Scalar(<$ty as BlueprintScalar>::into_value(self)?))}})+};}
scalar_fields!(bool, i64, i8, i16, i32, u8, u16, u32, f32, f64, String);
impl sealed::Field for Bytes {}
impl BlueprintBufferField for Bytes {
    const TYPE: ScalarType = ScalarType::Bytes;
    fn from_field(v: &FieldValue) -> NodeResult<Self> {
        match v {
            FieldValue::Bytes(v) => Ok(v.clone()),
            _ => Err(NodeError::invalid_input("expected buffer field")),
        }
    }
    fn into_field(self) -> NodeResult<FieldValue> {
        Ok(FieldValue::Bytes(self))
    }
}
pub trait BlueprintBufferOutputs: sealed::Outputs + Sized {
    const TYPES: &'static [ScalarType];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>];
    fn into_fields(self) -> NodeResult<Vec<FieldValue>>;
}
impl<T: BlueprintBufferField> sealed::Outputs for T {}
impl<T: BlueprintBufferField> BlueprintBufferOutputs for T {
    const TYPES: &'static [ScalarType] = &[T::TYPE];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = &[T::INTEGER_BOUNDS];
    fn into_fields(self) -> NodeResult<Vec<FieldValue>> {
        Ok(vec![self.into_field()?])
    }
}
impl sealed::Outputs for () {}
impl BlueprintBufferOutputs for () {
    const TYPES: &'static [ScalarType] = &[];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = &[];
    fn into_fields(self) -> NodeResult<Vec<FieldValue>> {
        Ok(vec![])
    }
}
impl<T: BlueprintBufferOutputs> sealed::Outputs for NodeResult<T> {}
impl<T: BlueprintBufferOutputs> BlueprintBufferOutputs for NodeResult<T> {
    const TYPES: &'static [ScalarType] = T::TYPES;
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = T::INTEGER_BOUNDS;
    fn into_fields(self) -> NodeResult<Vec<FieldValue>> {
        self?.into_fields()
    }
}
macro_rules! tuples{($($ty:ident:$idx:tt),+) => {impl<$($ty:BlueprintBufferField),+>sealed::Outputs for ($($ty,)+){}impl<$($ty:BlueprintBufferField),+>BlueprintBufferOutputs for ($($ty,)+){const TYPES:&'static[ScalarType]=&[$($ty::TYPE),+];const INTEGER_BOUNDS:&'static[Option<(i64,i64)>]=&[$($ty::INTEGER_BOUNDS),+];fn into_fields(self)->NodeResult<Vec<FieldValue>>{Ok(vec![$(self.$idx.into_field()?),+])}}};}
tuples!(A:0);
tuples!(A:0,B:1);
tuples!(A:0,B:1,C:2);
tuples!(A:0,B:1,C:2,D:3);
tuples!(A:0,B:1,C:2,D:3,E:4);
tuples!(A:0,B:1,C:2,D:3,E:4,F:5);
tuples!(A:0,B:1,C:2,D:3,E:4,F:5,G:6);
tuples!(A:0,B:1,C:2,D:3,E:4,F:5,G:6,H:7);
#[derive(Default, Debug)]
pub struct PreparedInputs {
    values: BTreeMap<String, FieldValue>,
}
impl PreparedInputs {
    pub fn get<T: BlueprintBufferField>(&self, key: &str) -> NodeResult<T> {
        T::from_field(
            self.values.get(key).ok_or_else(|| {
                NodeError::invalid_input("missing prepared field").with_field(key)
            })?,
        )
        .map_err(|e| e.with_field(key))
    }
}
#[derive(Default, Debug)]
pub struct OwnedOutputs {
    values: BTreeMap<String, FieldValue>,
}
impl OwnedOutputs {
    pub fn from_return<R: BlueprintBufferOutputs>(value: R, keys: &[&str]) -> NodeResult<Self> {
        let values = value.into_fields()?;
        if keys.len() != values.len()
            || keys.iter().collect::<std::collections::BTreeSet<_>>().len() != keys.len()
        {
            return Err(NodeError::invalid_output("output count/keys mismatch"));
        }
        Ok(Self {
            values: keys
                .iter()
                .zip(values)
                .map(|(k, v)| ((*k).to_string(), v))
                .collect(),
        })
    }
}
struct OutputInfo {
    length: usize,
    capacity: usize,
    sealed: bool,
}
enum Backend<'a> {
    Host(&'a mut HostCall),
    #[cfg(target_arch = "wasm32")]
    Guest,
}
struct State<'a> {
    backend: Backend<'a>,
    inputs: BTreeMap<u32, usize>,
    outputs: BTreeMap<u32, OutputInfo>,
    limits: BufferLimits,
}
/// Finite context with a real per-call marker; never global or thread-local.
pub struct BufferContext<'a> {
    marker: Arc<()>,
    state: Rc<RefCell<State<'a>>>,
}
impl<'a> BufferContext<'a> {
    pub fn for_host(host: &'a mut HostCall) -> NodeResult<(Self, PreparedInputs)> {
        let limits = host.limits();
        let request = wire::decode_request(host.control(), limits)?;
        Self::from_request(Backend::Host(host), request, limits)
    }
    fn from_request(
        backend: Backend<'a>,
        request: Request,
        limits: BufferLimits,
    ) -> NodeResult<(Self, PreparedInputs)> {
        let marker = Arc::new(());
        let mut sizes = BTreeMap::new();
        let mut values = BTreeMap::new();
        for (key, value) in request.inputs.0 {
            let value = match value {
                WireValue::Scalar { value } => FieldValue::Scalar(value),
                WireValue::Bytes { slot, length } => {
                    if slot == 0 || sizes.insert(slot, length).is_some() {
                        return Err(NodeError::invalid_input("invalid/repeated input slot"));
                    }
                    FieldValue::Bytes(Bytes {
                        marker: marker.clone(),
                        slot,
                        direction: Direction::Input,
                    })
                }
            };
            values.insert(key, value);
        }
        for (key, value) in request.parameters.0 {
            if values.insert(key, FieldValue::Scalar(value)).is_some() {
                return Err(NodeError::invalid_input("parameter key shadows input"));
            }
        }
        Ok((
            Self {
                marker,
                state: Rc::new(RefCell::new(State {
                    backend,
                    inputs: sizes,
                    outputs: BTreeMap::new(),
                    limits,
                })),
            },
            PreparedInputs { values },
        ))
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn for_guest(spec: &CallableSpec) -> NodeResult<(Self, PreparedInputs)> {
        let limits = BufferLimits::default();
        let control = super::abi::read_control(limits)?;
        let request = wire::decode_request(&control, limits)?;
        super::wire::validate_guest_request(spec, &request, limits)?;
        let (ctx, inputs) = Self::from_request(Backend::Guest, request, limits)?;
        for (slot, length) in &ctx.state.borrow().inputs {
            if super::abi::input_len(*slot)? != *length {
                return Err(NodeError::invalid_input(
                    "guest input actual length mismatch",
                ));
            }
        }
        Ok((ctx, inputs))
    }
    fn check(&self, b: &Bytes) -> NodeResult<()> {
        if !Arc::ptr_eq(&self.marker, &b.marker) {
            return Err(NodeError::invalid_input(
                "buffer token belongs to another call",
            ));
        }
        Ok(())
    }
    pub fn len(&self, b: &Bytes) -> NodeResult<usize> {
        self.check(b)?;
        let state = self.state.borrow();
        match b.direction {
            Direction::Input => state.inputs.get(&b.slot).copied(),
            Direction::Output => state.outputs.get(&b.slot).map(|o| o.length),
        }
        .ok_or_else(|| NodeError::invalid_input("unknown buffer token"))
    }
    pub fn read(&self, b: &Bytes, offset: usize, dst: &mut [u8]) -> NodeResult<usize> {
        self.check(b)?;
        if b.direction != Direction::Input {
            return Err(NodeError::invalid_input("only call inputs are readable"));
        }
        let mut state = self.state.borrow_mut();
        if dst.len() > state.limits.chunk_bytes
            || offset
                .checked_add(dst.len())
                .is_none_or(|end| state.inputs.get(&b.slot).is_none_or(|len| end > *len))
        {
            return Err(NodeError::invalid_input(
                "buffer read exceeds input/chunk bound",
            ));
        }
        match &mut state.backend {
            Backend::Host(host) => host.read_input(b.slot, offset, dst),
            #[cfg(target_arch = "wasm32")]
            Backend::Guest => super::abi::read_input(b.slot, offset, dst),
        }
    }
    pub fn create(&mut self, capacity: usize) -> NodeResult<Bytes> {
        let mut state = self.state.borrow_mut();
        if capacity > state.limits.block_bytes
            || state.outputs.len() >= state.limits.slots
            || state
                .outputs
                .values()
                .try_fold(capacity, |n, o| n.checked_add(o.capacity))
                .is_none_or(|n| n > state.limits.output_bytes)
        {
            return Err(budget("context output capacity exceeds finite limit"));
        }
        let slot = match &mut state.backend {
            Backend::Host(host) => host.create_output(capacity)?,
            #[cfg(target_arch = "wasm32")]
            Backend::Guest => super::abi::create_output(capacity)?,
        };
        if slot == 0
            || state
                .outputs
                .insert(
                    slot,
                    OutputInfo {
                        length: 0,
                        capacity,
                        sealed: false,
                    },
                )
                .is_some()
        {
            return Err(NodeError::invalid_output("output host reused/forged slot"));
        }
        Ok(Bytes {
            marker: self.marker.clone(),
            slot,
            direction: Direction::Output,
        })
    }
    pub fn write(&mut self, b: &Bytes, bytes: &[u8]) -> NodeResult<()> {
        self.check(b)?;
        if b.direction != Direction::Output {
            return Err(NodeError::invalid_output("call input is read-only"));
        }
        let mut state = self.state.borrow_mut();
        let info = state
            .outputs
            .get(&b.slot)
            .ok_or_else(|| NodeError::invalid_output("unknown output token"))?;
        if info.sealed
            || bytes.len() > state.limits.chunk_bytes
            || info
                .length
                .checked_add(bytes.len())
                .is_none_or(|n| n > info.capacity)
        {
            return Err(budget("context write exceeds capacity/chunk or is sealed"));
        }
        match &mut state.backend {
            Backend::Host(host) => host.write_output(b.slot, bytes)?,
            #[cfg(target_arch = "wasm32")]
            Backend::Guest => super::abi::write_output(b.slot, bytes)?,
        }
        state.outputs.get_mut(&b.slot).unwrap().length += bytes.len();
        Ok(())
    }
    pub fn seal(&mut self, b: &Bytes) -> NodeResult<()> {
        self.check(b)?;
        if b.direction != Direction::Output {
            return Err(NodeError::invalid_output("input is not an owned output"));
        }
        let mut state = self.state.borrow_mut();
        if state.outputs.get(&b.slot).is_none_or(|info| info.sealed) {
            return Err(NodeError::invalid_output("unknown/already sealed output"));
        }
        match &mut state.backend {
            Backend::Host(host) => host.seal_output(b.slot)?,
            #[cfg(target_arch = "wasm32")]
            Backend::Guest => super::abi::seal_output(b.slot)?,
        }
        state.outputs.get_mut(&b.slot).unwrap().sealed = true;
        Ok(())
    }
    pub fn io(
        &mut self,
        input: &Bytes,
        capacity: usize,
    ) -> NodeResult<(BufferReader<'a>, BufferWriter<'a>)> {
        self.check(input)?;
        if input.direction != Direction::Input {
            return Err(NodeError::invalid_input("stream source must be an input"));
        }
        let output = self.create(capacity)?;
        let clone = || Self {
            marker: self.marker.clone(),
            state: self.state.clone(),
        };
        Ok((
            BufferReader {
                ctx: clone(),
                input: input.clone(),
                offset: 0,
            },
            BufferWriter {
                ctx: clone(),
                output: Some(output),
            },
        ))
    }
    pub(crate) fn encode_result(
        &self,
        spec: &CallableSpec,
        result: NodeResult<OwnedOutputs>,
    ) -> NodeResult<(i32, Vec<u8>)> {
        let limits = self.state.borrow().limits;
        match result {
            Err(error) => {
                let error = crate::native::validate_error(spec, error, limits.scalar());
                if error.kind() != NodeErrorKind::Business || error.code().starts_with("cell.sdk.")
                {
                    return Err(error);
                }
                let control = wire::encode(
                    &Failure {
                        wire_version: 1,
                        error: BusinessError {
                            code: error.code().into(),
                            message: error.message().into(),
                            field: error.field().map(str::to_string),
                        },
                    },
                    limits,
                )?;
                Ok((1, control))
            }
            Ok(outputs) => {
                if outputs.values.len() != spec.outputs.len() {
                    return Err(NodeError::invalid_output(
                        "complete buffer output set mismatch",
                    ));
                }
                let mut values = Values::default();
                for field in &spec.outputs {
                    let value = match outputs
                        .values
                        .get(&field.key)
                        .ok_or_else(|| NodeError::invalid_output("missing complete output"))?
                    {
                        FieldValue::Scalar(v) if field.value_type != ScalarType::Bytes => {
                            WireValue::Scalar {
                                value: field
                                    .constraints
                                    .validate_value(field.value_type, v)
                                    .map_err(|e| NodeError::invalid_output(e.to_string()))?,
                            }
                        }
                        FieldValue::Bytes(b) if field.value_type == ScalarType::Bytes => {
                            self.check(b)?;
                            if b.direction != Direction::Output {
                                return Err(NodeError::invalid_output(
                                    "output must be this call's owned buffer",
                                ));
                            }
                            let state = self.state.borrow();
                            let info = state.outputs.get(&b.slot).filter(|i| i.sealed).ok_or_else(
                                || NodeError::invalid_output("unsealed output token"),
                            )?;
                            if info.length > bound(field, limits) {
                                return Err(budget("output exceeds frozen port bound"));
                            }
                            WireValue::Bytes {
                                slot: b.slot,
                                length: info.length,
                            }
                        }
                        _ => return Err(NodeError::invalid_output("buffer output type mismatch")),
                    };
                    values.0.insert(field.key.clone(), value);
                }
                Ok((
                    0,
                    wire::encode(
                        &Response {
                            wire_version: 1,
                            outputs: values,
                        },
                        limits,
                    )?,
                ))
            }
        }
    }
}
pub struct BufferReader<'a> {
    ctx: BufferContext<'a>,
    input: Bytes,
    offset: usize,
}
impl Read for BufferReader<'_> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let length = self.ctx.len(&self.input).map_err(io_error)?;
        let chunk = self.ctx.state.borrow().limits.chunk_bytes;
        let n = dst.len().min(chunk).min(length.saturating_sub(self.offset));
        if n == 0 {
            return Ok(0);
        }
        self.ctx
            .read(&self.input, self.offset, &mut dst[..n])
            .map_err(io_error)?;
        self.offset += n;
        Ok(n)
    }
}
pub struct BufferWriter<'a> {
    ctx: BufferContext<'a>,
    output: Option<Bytes>,
}
impl BufferWriter<'_> {
    pub fn finish(mut self) -> NodeResult<Bytes> {
        let output = self
            .output
            .take()
            .ok_or_else(|| NodeError::invalid_output("output writer already finished"))?;
        self.ctx.seal(&output)?;
        Ok(output)
    }
}
impl Write for BufferWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let chunk = self.ctx.state.borrow().limits.chunk_bytes;
        let n = bytes.len().min(chunk);
        self.ctx
            .write(
                self.output
                    .as_ref()
                    .ok_or_else(|| io::Error::other("writer finished"))?,
                &bytes[..n],
            )
            .map_err(io_error)?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn io_error(error: NodeError) -> io::Error {
    io::Error::other(error)
}
pub(crate) fn execute(
    callable: &NativeCallable,
    mut host: HostCall,
) -> NodeResult<CompletedOutputs> {
    let NativeInvoker::BufferCompute(invoke) = callable.invoker else {
        return Err(NodeError::invalid_contract(
            "buffer registration requires BufferCompute adapter",
        ));
    };
    let spec = host.spec().clone();
    let (status, control) = {
        let (mut ctx, inputs) = BufferContext::for_host(&mut host)?;
        let result = invoke(&inputs, &mut ctx);
        ctx.encode_result(&spec, result)?
    };
    host.complete(status, &control)
}
