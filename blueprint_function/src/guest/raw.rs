//! One pointer-free raw record, emitted by a const-evaluated explicit library
//! table. Final package tooling converts this record into the canonical section.

use crate::*;

pub const BUFFER_RAW_SECTION_NAME: &str = "cell.blueprint.functions.raw.buffer.v1";
const BUFFER_MAGIC: &[u8; 8] = b"CELLBBF1";
pub const RAW_SECTION_NAME: &str = "cell.blueprint.functions.raw.v1";
pub const RAW_RECORD_MAX_BYTES: usize = 1024 * 1024;
pub const RAW_RECORD_VERSION: u32 = 1;
const MAGIC: &[u8; 8] = &[
    b'C',
    b'E',
    b'L',
    b'L',
    b'B',
    b'P',
    b'F',
    b'0' + RAW_RECORD_VERSION as u8,
];

/// Source-name alias for the same static author description. Legacy profiles
/// explicitly accept only its primitive variants and keep their raw tags.
pub type StaticScalar = crate::StaticAuthorValue;
#[derive(Clone, Copy)]
pub enum StaticConstraints {
    None,
    Integer { min: Option<i64>, max: Option<i64> },
    Number { min: Option<f64>, max: Option<f64> },
    String { max_bytes: u32 },
    Bytes { max_bytes: u32 },
}
#[derive(Clone, Copy)]
pub struct StaticField {
    pub key: &'static str,
    pub name: &'static str,
    pub value_type: ScalarType,
    pub default: Option<StaticScalar>,
    pub constraints: StaticConstraints,
}
impl StaticConstraints {
    /// Intersect declared limits with the resolved Rust integer type at compile time.
    pub const fn with_integer_bounds(self, bounds: Option<(i64, i64)>) -> Self {
        let Some((low, high)) = bounds else {
            return self;
        };
        let (min, max) = match self {
            Self::None => (low, high),
            Self::Integer { min, max } => (
                match min {
                    Some(v) if v > low => v,
                    _ => low,
                },
                match max {
                    Some(v) if v < high => v,
                    _ => high,
                },
            ),
            _ => panic!("numeric bounds do not match the resolved field type"),
        };
        assert!(
            min <= max,
            "integer constraints have an empty intersection with the Rust type range"
        );
        Self::Integer {
            min: Some(min),
            max: Some(max),
        }
    }
    pub const fn for_max_bytes(ty: ScalarType, max_bytes: u32) -> Self {
        match ty {
            ScalarType::String => Self::String { max_bytes },
            ScalarType::Bytes => {
                assert!(
                    max_bytes <= MAX_FUNCTION_BYTES,
                    "Bytes max_bytes exceeds 8MiB"
                );
                Self::Bytes { max_bytes }
            }
            _ => panic!("max_bytes requires String or Bytes"),
        }
    }
    pub fn to_constraints(self) -> ScalarConstraints {
        match self {
            Self::None => ScalarConstraints::None,
            Self::Integer { min, max } => ScalarConstraints::Integer { min, max },
            Self::Number { min, max } => ScalarConstraints::Number { min, max },
            Self::String { max_bytes } => ScalarConstraints::String { max_bytes },
            Self::Bytes { max_bytes } => ScalarConstraints::Bytes { max_bytes },
        }
    }
}
impl StaticField {
    /// One const validation path for native metadata and the guest raw record.
    /// Float defaults are checked after their declared binary32 rounding.
    /// The scalar raw ABI cannot emit runtime buffers, including manually built metadata.
    ///
    /// ```compile_fail
    /// use cell_blueprint_function::{guest::{StaticField, StaticConstraints}, ScalarType};
    /// const FIELD: StaticField = StaticField {
    ///     key: "bytes", name: "Bytes", value_type: ScalarType::Bytes,
    ///     default: None, constraints: StaticConstraints::None,
    /// }.checked();
    /// ```
    pub const fn checked(mut self) -> Self {
        assert!(
            !matches!(
                self.value_type,
                ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector
            ),
            "named fields are unsupported by the scalar/buffer static/raw profiles"
        );
        assert!(
            !matches!(self.value_type, ScalarType::Bytes),
            "bytes is unsupported by the scalar static/raw profile"
        );
        match self.constraints {
            StaticConstraints::Bytes { .. } => {
                panic!("Bytes constraints unsupported by scalar profile")
            }
            StaticConstraints::None => {}
            StaticConstraints::Integer { min, max } => {
                assert!(
                    matches!(self.value_type, ScalarType::Integer),
                    "numeric bounds do not match the resolved field type"
                );
                if let (Some(min), Some(max)) = (min, max) {
                    assert!(min <= max, "minimum exceeds maximum");
                }
            }
            StaticConstraints::Number { min, max } => {
                assert!(
                    matches!(self.value_type, ScalarType::Number | ScalarType::Number32),
                    "numeric bounds do not match the resolved field type"
                );
                if let Some(min) = min {
                    assert!(min.is_finite(), "number bound must be finite");
                }
                if let Some(max) = max {
                    assert!(max.is_finite(), "number bound must be finite");
                }
                if let (Some(min), Some(max)) = (min, max) {
                    assert!(min <= max, "minimum exceeds maximum");
                }
            }
            StaticConstraints::String { .. } => assert!(
                matches!(self.value_type, ScalarType::String),
                "max_bytes requires a string field"
            ),
        }
        if let Some(default) = self.default {
            let value = match (self.value_type, default) {
                (ScalarType::Boolean, StaticScalar::Boolean(v)) => StaticScalar::Boolean(v),
                (ScalarType::Integer, StaticScalar::Integer(v)) => StaticScalar::Integer(v),
                (ScalarType::String, StaticScalar::String(v)) => StaticScalar::String(v),
                (ScalarType::Number | ScalarType::Number32, StaticScalar::Number(v)) => {
                    assert!(v.is_finite(), "number default must be finite");
                    let rounded = if matches!(self.value_type, ScalarType::Number32) {
                        let rounded = v as f32;
                        assert!(rounded.is_finite(), "number32 default rounding overflow");
                        rounded as f64
                    } else {
                        v
                    };
                    StaticScalar::Number(if rounded == 0.0 { 0.0 } else { rounded })
                }
                _ => panic!("default does not match the resolved field type"),
            };
            match (self.constraints, value) {
                (StaticConstraints::Integer { min, max }, StaticScalar::Integer(v)) => {
                    if let Some(min) = min {
                        assert!(v >= min, "default is below minimum");
                    }
                    if let Some(max) = max {
                        assert!(v <= max, "default is above maximum");
                    }
                }
                (StaticConstraints::Number { min, max }, StaticScalar::Number(v)) => {
                    if let Some(min) = min {
                        assert!(v >= min, "rounded default is below minimum");
                    }
                    if let Some(max) = max {
                        assert!(v <= max, "rounded default is above maximum");
                    }
                }
                (StaticConstraints::String { max_bytes }, StaticScalar::String(v)) => {
                    assert!(v.len() <= max_bytes as usize, "default exceeds max_bytes")
                }
                _ => {}
            }
            self.default = Some(value);
        }
        self
    }
    pub const fn checked_buffer(self, parameter: bool) -> Self {
        if matches!(self.value_type, ScalarType::Bytes) {
            assert!(!parameter, "Bytes cannot be a parameter");
            assert!(
                self.default.is_none(),
                "Bytes cannot have a persistent default"
            );
            match self.constraints {
                StaticConstraints::None => {}
                StaticConstraints::Bytes { max_bytes } => assert!(
                    max_bytes <= MAX_FUNCTION_BYTES,
                    "Bytes max_bytes exceeds 8MiB"
                ),
                _ => panic!("Bytes constraints mismatch"),
            };
            self
        } else {
            self.checked()
        }
    }
    pub fn to_port(self) -> CallablePortSpec {
        CallablePortSpec {
            key: self.key.into(),
            name: self.name.into(),
            value_type: self.value_type,
            default: self.default.map(|v| match v {
                StaticScalar::Boolean(v) => blueprint_definition::AuthorValue::Boolean(v),
                StaticScalar::Integer(v) => blueprint_definition::AuthorValue::Integer(v),
                StaticScalar::Number(v) => blueprint_definition::AuthorValue::Number(v),
                StaticScalar::String(v) => blueprint_definition::AuthorValue::String(v.into()),
                _ => panic!("compound default requires the typed profile"),
            }),
            constraints: self.constraints.to_constraints(),
        }
    }
    pub fn to_parameter(self) -> CallableParameterSpec {
        let port = self.to_port();
        CallableParameterSpec {
            key: port.key,
            name: port.name,
            value_type: port.value_type,
            default: port.default,
            constraints: port.constraints,
        }
    }
}

#[derive(Clone, Copy)]
pub struct StaticError {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}
#[derive(Clone, Copy)]
pub struct StaticCallable {
    pub host_context: Option<HostContextSpec>,
    pub id: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    pub category: Option<&'static str>,
    pub description: &'static str,
    pub effect: CallableEffect,
    pub call_kind: CallableKind,
    pub determinism: CallableDeterminism,
    pub query_epoch: QueryEpoch,
    pub state_model: CallableStateModel,
    pub inputs: &'static [StaticField],
    pub parameters: &'static [StaticField],
    pub outputs: &'static [StaticField],
    pub capabilities: &'static [&'static str],
    pub errors: &'static [StaticError],
}
#[derive(Clone, Copy)]
pub struct StaticLibrary {
    pub id: &'static str,
    pub namespace: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub functions: &'static [StaticCallable],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestEntry {
    pub function_id: String,
    pub entry_key: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GuestLibraryDescription {
    pub library: LibrarySpec,
    pub entries: Vec<GuestEntry>,
}

/// Both measuring and writing validate the contract class and fixed budgets.
pub const fn raw_record_len(library: &StaticLibrary) -> usize {
    record::<0>(library, false, false, false, false).position
}
pub const fn encode_raw_library<const N: usize>(library: &StaticLibrary) -> [u8; N] {
    let writer = record::<N>(library, false, false, false, false);
    assert!(
        N == writer.position,
        "raw guest record length does not match encoded data"
    );
    writer.bytes
}

pub const fn buffer_raw_record_len(library: &StaticLibrary) -> usize {
    record::<0>(library, true, false, false, false).position
}
pub const fn encode_buffer_raw_library<const N: usize>(library: &StaticLibrary) -> [u8; N] {
    let writer = record::<N>(library, true, false, false, false);
    assert!(N == writer.position, "buffer raw record length mismatch");
    writer.bytes
}
pub(crate) struct Writer<const N: usize> {
    pub(crate) bytes: [u8; N],
    pub(crate) position: usize,
    pub(crate) buffer_profile: bool,
}
impl<const N: usize> Writer<N> {
    pub(crate) const fn bytes(&mut self, bytes: &[u8]) {
        let Some(end) = self.position.checked_add(bytes.len()) else {
            panic!("raw record size overflow")
        };
        assert!(
            end <= RAW_RECORD_MAX_BYTES,
            "raw guest record exceeds 1 MiB"
        );
        if N != 0 {
            assert!(end <= N, "raw record destination is too small");
            let mut index = 0;
            while index < bytes.len() {
                self.bytes[self.position + index] = bytes[index];
                index += 1;
            }
        }
        self.position = end;
    }
    pub(crate) const fn u8(&mut self, value: u8) {
        self.bytes(&[value]);
    }
    pub(crate) const fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }
    pub(crate) const fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }
    pub(crate) const fn text(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.bytes(value.as_bytes());
    }
    pub(crate) const fn number(&mut self, value: f64) {
        assert!(value.is_finite(), "static number must be finite");
        self.u64(if value == 0.0 { 0 } else { value.to_bits() });
    }
    pub(crate) const fn optional_integer(&mut self, value: Option<i64>) {
        match value {
            Some(value) => {
                self.u8(1);
                self.u64(value as u64);
            }
            None => self.u8(0),
        }
    }
    pub(crate) const fn optional_number(&mut self, value: Option<f64>) {
        match value {
            Some(value) => {
                self.u8(1);
                self.number(value);
            }
            None => self.u8(0),
        }
    }
    pub(crate) const fn scalar(&mut self, value: StaticScalar) {
        match value {
            StaticScalar::Boolean(value) => {
                self.u8(0);
                self.u8(value as u8);
            }
            StaticScalar::Integer(value) => {
                self.u8(1);
                self.u64(value as u64);
            }
            StaticScalar::Number(value) => {
                self.u8(2);
                self.number(value);
            }
            StaticScalar::String(value) => {
                assert!(
                    value.len() <= 65_536,
                    "static default string exceeds 64 KiB"
                );
                self.u8(3);
                self.text(value);
            }
            _ => panic!("compound default requires the typed raw profile"),
        }
    }
    const fn fields(&mut self, fields: &[StaticField], output: bool, parameter: bool) {
        assert!(fields.len() <= 256, "static field group exceeds 256 fields");
        self.u32(fields.len() as u32);
        let mut index = 0;
        while index < fields.len() {
            let field = if self.buffer_profile {
                fields[index].checked_buffer(parameter)
            } else {
                fields[index].checked()
            };
            self.text(field.key);
            self.text(field.name);
            self.u8(match field.value_type {
                ScalarType::Boolean => 0,
                ScalarType::Integer => 1,
                ScalarType::Number => 2,
                ScalarType::String => 3,
                ScalarType::Number32 => 4,
                ScalarType::Bytes => {
                    assert!(self.buffer_profile, "Bytes unsupported by scalar raw");
                    5
                }
                ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector => {
                    panic!("structured fields require a typed raw profile")
                }
            });
            match field.default {
                Some(value) => {
                    assert!(!output, "guest output cannot have a default");
                    self.u8(1);
                    self.scalar(value);
                }
                None => self.u8(0),
            }
            match field.constraints {
                StaticConstraints::None => self.u8(0),
                StaticConstraints::Integer { min, max } => {
                    self.u8(1);
                    self.optional_integer(min);
                    self.optional_integer(max);
                }
                StaticConstraints::Number { min, max } => {
                    self.u8(2);
                    self.optional_number(min);
                    self.optional_number(max);
                }
                StaticConstraints::Bytes { max_bytes } => {
                    assert!(
                        self.buffer_profile,
                        "Bytes constraints unsupported by scalar raw"
                    );
                    self.u8(4);
                    self.u32(max_bytes);
                }
                StaticConstraints::String { max_bytes } => {
                    self.u8(3);
                    self.u32(max_bytes);
                }
            }
            index += 1;
        }
    }
}

pub(crate) const fn record<const N: usize>(
    library: &StaticLibrary,
    buffer_profile: bool,
    host_task: bool,
    public_number: bool,
    animator: bool,
) -> Writer<N> {
    assert!(
        !library.functions.is_empty() && library.functions.len() <= 256,
        "guest library requires 1 to 256 explicit exports"
    );
    let mut writer = Writer {
        bytes: [0; N],
        position: 0,
        buffer_profile,
    };
    writer.bytes(if animator {
        b"CELLBAF1"
    } else if public_number {
        b"CELLBNF1"
    } else if host_task {
        b"CELLBHF1"
    } else if buffer_profile {
        BUFFER_MAGIC
    } else {
        MAGIC
    });
    writer.u32(0);
    writer.text(library.id);
    writer.text(library.namespace);
    writer.text(library.version);
    writer.text(library.name);
    writer.text(library.description);
    writer.text(library.category);
    writer.u32(library.functions.len() as u32);
    let mut index = 0;
    let mut fields = 0;
    while index < library.functions.len() {
        let function = &library.functions[index];
        assert!(
            if public_number || animator {
                matches!(function.effect, CallableEffect::Write)
            } else {
                matches!(function.effect, CallableEffect::Compute)
            },
            "guest exports must be compute Tasks"
        );
        assert!(
            matches!(function.call_kind, CallableKind::Task),
            "guest exports must be compute Tasks"
        );
        assert!(
            if animator {
                matches!(
                    function.host_context,
                    Some(HostContextSpec::BoundObject {
                        object_kind: HostContextObjectKind::Animator
                    })
                )
            } else if public_number {
                matches!(
                    function.host_context,
                    Some(HostContextSpec::UiPublicPropertyNumber)
                )
            } else {
                function.host_context.is_none()
            },
            "guest raw cannot carry a bound Host context"
        );
        assert!(
            if animator {
                animator_static(function)
            } else if public_number {
                public_number_static(function)
            } else if host_task {
                function.capabilities.len() == 1
                    && same_text(function.capabilities[0], HOST_PROGRESS_CAPABILITY)
            } else {
                function.capabilities.is_empty()
            },
            "guest exports cannot request Host capabilities"
        );
        assert!(
            matches!(function.query_epoch, QueryEpoch::None),
            "guest cannot depend on Host epoch"
        );
        assert!(
            matches!(function.state_model, CallableStateModel::Invocation),
            "guest must use invocation state"
        );
        fields += function.inputs.len() + function.parameters.len() + function.outputs.len();
        assert!(fields <= 4096, "guest library exceeds 4096 fields");
        writer.text(function.id);
        writer.text(function.version);
        writer.text(function.name);
        match function.category {
            Some(value) => {
                writer.u8(1);
                writer.text(value);
            }
            None => writer.u8(0),
        }
        writer.text(function.description);
        writer.u8(if public_number || animator { 2 } else { 0 }); // exact effect
        writer.u8(1); // task
        writer.u8(match function.determinism {
            CallableDeterminism::Unspecified => 0,
            CallableDeterminism::InputDeterministic => 1,
        });
        writer.u8(0); // query epoch none
        writer.u8(0); // invocation state
        writer.fields(function.inputs, false, false);
        writer.fields(function.parameters, false, true);
        writer.fields(function.outputs, true, false);
        if public_number || animator {
            writer.u32(1);
            writer.text(function.capabilities[0]);
        } else if host_task {
            writer.u32(1);
            writer.text(HOST_PROGRESS_CAPABILITY);
        } else {
            writer.u32(0);
        }
        assert!(
            function.errors.len() <= 64,
            "guest function exceeds 64 business errors"
        );
        writer.u32(function.errors.len() as u32);
        let mut error_index = 0;
        while error_index < function.errors.len() {
            let error = &function.errors[error_index];
            writer.text(error.key);
            writer.text(error.name);
            writer.text(error.description);
            error_index += 1;
        }
        index += 1;
    }
    if N != 0 {
        let length = ((writer.position - 12) as u32).to_le_bytes();
        let mut index = 0;
        while index < 4 {
            writer.bytes[8 + index] = length[index];
            index += 1;
        }
    }
    writer
}

fn invalid(message: impl Into<String>) -> NodeError {
    NodeError::invalid_contract(message)
}
pub(crate) struct Reader<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) position: usize,
    pub(crate) fields: usize,
    pub(crate) buffer_profile: bool,
}
impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, length: usize) -> NodeResult<&'a [u8]> {
        let end = self
            .position
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| invalid("truncated or overflowing raw guest record"))?;
        let result = &self.bytes[self.position..end];
        self.position = end;
        Ok(result)
    }
    pub(crate) fn u8(&mut self) -> NodeResult<u8> {
        Ok(self.take(1)?[0])
    }
    pub(crate) fn flag(&mut self) -> NodeResult<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid raw record flag")),
        }
    }
    pub(crate) fn u32(&mut self) -> NodeResult<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub(crate) fn u64(&mut self) -> NodeResult<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    pub(crate) fn count(&mut self, maximum: usize) -> NodeResult<usize> {
        let count = self.u32()? as usize;
        if count > maximum {
            Err(invalid("raw record count exceeds budget"))
        } else {
            Ok(count)
        }
    }
    pub(crate) fn text(&mut self) -> NodeResult<String> {
        self.text_limit(RAW_RECORD_MAX_BYTES)
    }
    pub(crate) fn text_limit(&mut self, maximum: usize) -> NodeResult<String> {
        let length = self.count(maximum)?;
        Ok(std::str::from_utf8(self.take(length)?)
            .map_err(|_| invalid("raw guest text is not UTF-8"))?
            .to_owned())
    }
    pub(crate) fn number(&mut self) -> NodeResult<f64> {
        let number = f64::from_bits(self.u64()?);
        if !number.is_finite() {
            return Err(invalid("raw record number is not finite"));
        }
        Ok(if number == 0.0 { 0.0 } else { number })
    }
    pub(crate) fn optional_integer(&mut self) -> NodeResult<Option<i64>> {
        if self.flag()? {
            Ok(Some(self.u64()? as i64))
        } else {
            Ok(None)
        }
    }
    pub(crate) fn optional_number(&mut self) -> NodeResult<Option<f64>> {
        if self.flag()? {
            Ok(Some(self.number()?))
        } else {
            Ok(None)
        }
    }
    pub(crate) fn scalar(&mut self) -> NodeResult<ScalarValue> {
        match self.u8()? {
            0 => Ok(ScalarValue::Boolean(self.flag()?)),
            1 => Ok(ScalarValue::Integer(self.u64()? as i64)),
            2 => Ok(ScalarValue::Number(self.number()?)),
            3 => Ok(ScalarValue::String(self.text()?)),
            _ => Err(invalid("unknown raw scalar kind")),
        }
    }
    fn fields(&mut self) -> NodeResult<Vec<CallablePortSpec>> {
        let count = self.count(256)?;
        self.fields = self
            .fields
            .checked_add(count)
            .filter(|count| *count <= 4096)
            .ok_or_else(|| invalid("raw library exceeds 4096 fields"))?;
        let mut fields = Vec::with_capacity(count);
        for _ in 0..count {
            let key = self.text_limit(64)?;
            let name = self.text_limit(1024)?;
            let value_type = match self.u8()? {
                0 => ScalarType::Boolean,
                1 => ScalarType::Integer,
                2 => ScalarType::Number,
                3 => ScalarType::String,
                4 => ScalarType::Number32,
                5 if self.buffer_profile => ScalarType::Bytes,
                5 => return Err(invalid("bytes is unsupported by the scalar raw profile")),
                _ => return Err(invalid("unknown raw field type")),
            };
            let default = if self.flag()? {
                Some(self.scalar()?)
            } else {
                None
            };
            let constraints = match self.u8()? {
                0 => ScalarConstraints::None,
                1 => ScalarConstraints::Integer {
                    min: self.optional_integer()?,
                    max: self.optional_integer()?,
                },
                2 => ScalarConstraints::Number {
                    min: self.optional_number()?,
                    max: self.optional_number()?,
                },
                4 if self.buffer_profile => ScalarConstraints::Bytes {
                    max_bytes: self.u32()?,
                },
                3 => ScalarConstraints::String {
                    max_bytes: self.u32()?,
                },
                _ => return Err(invalid("unknown raw constraint kind")),
            };
            let default = default
                .map(|value| {
                    constraints
                        .validate_value(value_type, &value)
                        .map_err(|e| invalid(e.to_string()))
                })
                .transpose()?;
            fields.push(CallablePortSpec {
                key,
                name,
                value_type,
                default: default.map(Into::into),
                constraints,
            });
        }
        Ok(fields)
    }
}

/// Decode exactly one complete compiler-produced raw record. It grants no
/// trust to its contents: normal descriptor validation still runs in full.
pub fn decode_raw_library(bytes: &[u8]) -> NodeResult<GuestLibraryDescription> {
    decode_profile(bytes, false)
}
pub fn decode_buffer_raw_library(bytes: &[u8]) -> NodeResult<GuestLibraryDescription> {
    decode_profile(bytes, true)
}
fn decode_profile(bytes: &[u8], buffer_profile: bool) -> NodeResult<GuestLibraryDescription> {
    decode_profile_host(bytes, buffer_profile, false, false, false)
}
pub(crate) fn decode_profile_host(
    bytes: &[u8],
    buffer_profile: bool,
    host_task: bool,
    public_number: bool,
    animator: bool,
) -> NodeResult<GuestLibraryDescription> {
    if bytes.len() < 12
        || bytes.len() > RAW_RECORD_MAX_BYTES
        || &bytes[..8]
            != if animator {
                b"CELLBAF1"
            } else if public_number {
                b"CELLBNF1"
            } else if host_task {
                b"CELLBHF1"
            } else if buffer_profile {
                BUFFER_MAGIC
            } else {
                MAGIC
            }
    {
        return Err(invalid("invalid raw guest record header or size"));
    }
    let mut reader = Reader {
        bytes,
        position: 8,
        fields: 0,
        buffer_profile,
    };
    if reader.u32()? as usize != bytes.len() - 12 {
        return Err(invalid("raw guest payload length or trailing bytes differ"));
    }
    let id = reader.text_limit(128)?;
    let namespace = reader
        .text_limit(64)?
        .parse::<CellId>()
        .map_err(|error| invalid(error.to_string()))?;
    let version = reader.text_limit(64)?;
    let name = reader.text_limit(1024)?;
    let description = reader.text()?;
    let category = reader.text_limit(1024)?;
    if category.trim().is_empty() {
        return Err(invalid("raw library category is empty"));
    }
    // Validate shared text before repeated qualification/default expansion can
    // amplify an invalid header into many owned function/error strings.
    let mut library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
        id,
        namespace,
        version,
        name,
        description,
        types: Vec::new(),
        functions: Vec::new(),
    };
    library
        .validate(Default::default())
        .map_err(|error| invalid(error.to_string()))?;
    let count = reader.count(256)?;
    if count == 0 {
        return Err(invalid("raw guest library has no explicit exports"));
    }
    let mut functions = Vec::with_capacity(count);
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let function_id = reader.text_limit(64)?;
        let version = reader.text_limit(64)?;
        let name = reader.text_limit(1024)?;
        let category = if reader.flag()? {
            reader.text_limit(1024)?
        } else {
            category.clone()
        };
        let description = reader.text()?;
        let effect = match reader.u8()? {
            0 => CallableEffect::Compute,
            1 => CallableEffect::Query,
            2 => CallableEffect::Write,
            _ => return Err(invalid("unknown raw effect")),
        };
        let call_kind = match reader.u8()? {
            0 => CallableKind::Function,
            1 => CallableKind::Task,
            _ => return Err(invalid("unknown raw call kind")),
        };
        let determinism = match reader.u8()? {
            0 => CallableDeterminism::Unspecified,
            1 => CallableDeterminism::InputDeterministic,
            _ => return Err(invalid("unknown raw determinism")),
        };
        let query_epoch = match reader.u8()? {
            0 => QueryEpoch::None,
            1 => QueryEpoch::HostEpoch,
            _ => return Err(invalid("unknown raw query epoch")),
        };
        if reader.u8()? != 0 {
            return Err(invalid("unknown raw state model"));
        }
        let inputs = reader.fields()?;
        let parameters = reader
            .fields()?
            .into_iter()
            .map(|field| CallableParameterSpec {
                key: field.key,
                name: field.name,
                value_type: field.value_type,
                default: field.default,
                constraints: field.constraints,
            })
            .collect();
        let outputs = reader.fields()?;
        let capability_count = reader.count(64)?;
        let mut capabilities = Vec::with_capacity(capability_count);
        for _ in 0..capability_count {
            capabilities.push(reader.text_limit(128)?);
        }
        let error_count = reader.count(64)?;
        let mut errors = Vec::with_capacity(error_count);
        for _ in 0..error_count {
            let key = reader.text_limit(64)?;
            errors.push(CallableErrorSpec {
                code: format!("{}.{key}", library.id),
                name: reader.text_limit(1024)?,
                description: reader.text()?,
                retryable: false,
            });
        }
        let function = CallableSpec {
            host_context: if animator {
                Some(HostContextSpec::BoundObject {
                    object_kind: HostContextObjectKind::Animator,
                })
            } else if public_number {
                Some(HostContextSpec::UiPublicPropertyNumber)
            } else {
                None
            },
            id: function_id.clone(),
            version,
            name,
            category,
            description,
            effect,
            call_kind,
            determinism,
            query_epoch,
            state_model: CallableStateModel::Invocation,
            inputs,
            parameters,
            outputs,
            capabilities,
            errors,
        };
        if animator {
            crate::animator_host::task_spec(&function)?;
        } else if public_number {
            crate::public_number_host::task_spec(&function)?;
        } else if host_task {
            crate::host_task::task_spec(&function)?;
        } else if buffer_profile {
            crate::buffer::task_spec(&function)?;
        } else {
            crate::wire::task_spec(&function)?;
        }
        entries.push(GuestEntry {
            function_id,
            entry_key: index as u32,
        });
        functions.push(function);
    }
    if reader.position != bytes.len() {
        return Err(invalid("raw guest record has trailing data"));
    }
    library.functions = functions;
    library
        .validate(Default::default())
        .map_err(|error| invalid(error.to_string()))?;
    Ok(GuestLibraryDescription { library, entries })
}

const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn public_number_static(f: &StaticCallable) -> bool {
    if f.capabilities.len() != 1 || !f.parameters.is_empty() || !f.errors.is_empty() {
        return false;
    }
    let read = same_text(f.capabilities[0], "ui.public_property.read")
        && f.inputs.is_empty()
        && f.outputs.len() == 1;
    let write = same_text(f.capabilities[0], "ui.public_property.write")
        && f.inputs.len() == 1
        && f.outputs.is_empty();
    if !(read || write) {
        return false;
    }
    let mut i = 0;
    while i < f.inputs.len() {
        if !matches!(f.inputs[i].value_type, ScalarType::Number) {
            return false;
        }
        i += 1
    }
    i = 0;
    while i < f.outputs.len() {
        if !matches!(f.outputs[i].value_type, ScalarType::Number) {
            return false;
        }
        i += 1
    }
    true
}

const fn animator_static(f: &StaticCallable) -> bool {
    if f.capabilities.len() != 1 || !f.parameters.is_empty() || !f.errors.is_empty() {
        return false;
    }
    let read = same_text(f.capabilities[0], "animator.get_phase")
        && f.inputs.is_empty()
        && f.outputs.len() == 1;
    let write = same_text(f.capabilities[0], "animator.seek")
        && f.inputs.len() == 1
        && f.outputs.is_empty();
    if !(read || write) {
        return false;
    }
    let mut i = 0;
    while i < f.inputs.len() {
        if !matches!(f.inputs[i].value_type, ScalarType::Number) {
            return false;
        }
        i += 1
    }
    i = 0;
    while i < f.outputs.len() {
        if !matches!(f.outputs[i].value_type, ScalarType::Number) {
            return false;
        }
        i += 1
    }
    true
}
