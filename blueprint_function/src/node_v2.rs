//! Unified orthogonal Blueprint node contract and compact binary value frame (`cell.node.v2`).
//!
//! Replaces fragmented per-feature profiles with three orthogonal axes:
//! 1. Unified value/type representation (`FrameValue` + binary wire frame, zero JSON round-trips).
//! 2. Unified execution mode (`SyncPure`, `SyncQuery`, `SyncWrite`, `AsyncTask`) with built-in
//!    structured business errors.
//! 3. Declarative host capabilities (`Bytes`, `Progress`, `BoundObject`).

use blueprint_definition::function_library::HostContextObjectKind;
use serde::{Deserialize, Serialize};
use std::fmt;

pub use crate::NODE_V2_WASM_PROFILE as UNIFIED_NODE_V2_PROFILE;
pub const UNIFIED_NODE_V2_ABI_VERSION: i32 = crate::NODE_V2_ABI_VERSION as i32;
pub const BINARY_FRAME_MAGIC: [u8; 8] = *b"CELLNF\x02\x00";

const TAG_REQUEST: u8 = 0x01;
const TAG_RESPONSE_OK: u8 = 0x02;
const TAG_RESPONSE_BUSINESS_ERROR: u8 = 0x03;

const VAL_BOOL: u8 = 0x01;
const VAL_INT: u8 = 0x02;
const VAL_FLOAT: u8 = 0x03;
const VAL_STRING: u8 = 0x04;
const VAL_COLOR: u8 = 0x05;
const VAL_VECTOR: u8 = 0x06;
const VAL_BYTES_HANDLE: u8 = 0x07;
const VAL_ARRAY: u8 = 0x08;
const VAL_STRUCT: u8 = 0x09;
const VAL_ENUM: u8 = 0x0A;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    SyncPure,
    SyncQuery,
    SyncWrite,
    AsyncTask,
}

impl ExecutionMode {
    pub fn is_synchronous(self) -> bool {
        !matches!(self, Self::AsyncTask)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Bytes,
    Progress,
    BoundObject(HostContextObjectKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortValueKind {
    Bool,
    Int,
    Float,
    String,
    Color,
    Vector,
    Bytes,
    Compound,
}

crate::wire::envelope! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub PortDescriptor {
        name: String,
        kind: PortValueKind,
    }
}

crate::wire::envelope! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub NodeContractV2 {
        id: String,
        category: String,
        mode: ExecutionMode,
        capabilities: Vec<Capability>,
        inputs: Vec<PortDescriptor>,
        outputs: Vec<PortDescriptor>,
        error_codes: Vec<String>,
    }
}

impl NodeContractV2 {
    pub fn validate(&self) -> Result<(), FrameError> {
        if self.id.trim().is_empty() || self.id.len() > 128 {
            return Err(FrameError::InvalidContract("node id must be 1..=128 bytes"));
        }
        if self.category.len() > 128 {
            return Err(FrameError::InvalidContract("category exceeds 128 bytes"));
        }
        if self.capabilities.contains(&Capability::Progress) && self.mode.is_synchronous() {
            return Err(FrameError::InvalidContract(
                "progress capability requires async_task execution mode",
            ));
        }
        if self.inputs.len() > 64 || self.outputs.len() > 64 {
            return Err(FrameError::InvalidContract(
                "inputs and outputs cannot exceed 64 ports each",
            ));
        }
        if self.error_codes.len() > 64 {
            return Err(FrameError::InvalidContract(
                "error_codes cannot exceed 64 entries",
            ));
        }
        for ports in [&self.inputs, &self.outputs] {
            validate_names(ports.iter().map(|port| port.name.as_str()))?;
        }
        validate_names(self.error_codes.iter().map(String::as_str))?;
        validate_capabilities(&self.capabilities)
    }

    pub fn validate_inputs(&self, values: &[FrameValue]) -> Result<(), FrameError> {
        if !ports_match(&self.inputs, values) {
            return Err(FrameError::TypeMismatch(
                "inputs differ from declared ports",
            ));
        }
        Ok(())
    }

    pub fn validate_outcome(&self, result: &NodeCallOutcome) -> Result<(), FrameError> {
        match result {
            NodeCallOutcome::Ok(values) if !ports_match(&self.outputs, values) => Err(
                FrameError::TypeMismatch("outputs differ from declared ports"),
            ),
            NodeCallOutcome::BusinessError(error) if !self.error_codes.contains(&error.code) => {
                Err(FrameError::TypeMismatch("undeclared business error"))
            }
            _ => Ok(()),
        }
    }
}

fn validate_names<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), FrameError> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if name.trim().is_empty() || !seen.insert(name) {
            return Err(FrameError::InvalidContract(
                "empty or duplicate port name or error code",
            ));
        }
    }
    Ok(())
}

pub fn validate_capabilities(caps: &[Capability]) -> Result<(), FrameError> {
    // Stop at the first duplicate. The capability alphabet is closed.
    for (index, cap) in caps.iter().enumerate() {
        if caps[..index].contains(cap) {
            return Err(FrameError::InvalidContract("duplicate capability"));
        }
    }
    Ok(())
}

fn ports_match(ports: &[PortDescriptor], values: &[FrameValue]) -> bool {
    ports.len() == values.len()
        && ports.iter().zip(values).all(|(port, value)| {
            port.kind
                == match value {
                    FrameValue::Bool(_) => PortValueKind::Bool,
                    FrameValue::Int(_) => PortValueKind::Int,
                    FrameValue::Float(_) => PortValueKind::Float,
                    FrameValue::String(_) => PortValueKind::String,
                    FrameValue::Color(_) => PortValueKind::Color,
                    FrameValue::Vector(_) => PortValueKind::Vector,
                    FrameValue::BytesHandle(_) => PortValueKind::Bytes,
                    FrameValue::Array(_) | FrameValue::Struct(_) | FrameValue::Enum { .. } => {
                        PortValueKind::Compound
                    }
                }
        })
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Color([f32; 4]),
    Vector([f64; 3]),
    BytesHandle(u32),
    Array(Vec<FrameValue>),
    Struct(Vec<(String, FrameValue)>),
    Enum {
        variant: u32,
        payload: Option<Box<FrameValue>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeBusinessError {
    pub code: String,
    pub detail: String,
}

impl NodeBusinessError {
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for NodeBusinessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            f.write_str(&self.code)
        } else {
            write!(f, "{}: {}", self.code, self.detail)
        }
    }
}

impl std::error::Error for NodeBusinessError {}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeCallOutcome {
    Ok(Vec<FrameValue>),
    BusinessError(NodeBusinessError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameLimits {
    pub max_bytes: usize,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_string_bytes: usize,
    pub max_collection_len: usize,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            max_bytes: 16 * 1024 * 1024,
            max_depth: 32,
            max_nodes: 65_536,
            max_string_bytes: 1024 * 1024,
            max_collection_len: 4096,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    InvalidMagic,
    UnsupportedFrameTag(u8),
    InvalidValueTag(u8),
    UnexpectedEof,
    TrailingBytes,
    InvalidUtf8,
    NonFiniteFloat,
    BudgetExceeded(&'static str),
    TypeMismatch(&'static str),
    InvalidContract(&'static str),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => f.write_str("invalid binary node frame magic"),
            Self::UnsupportedFrameTag(t) => write!(f, "unsupported binary frame tag 0x{t:02x}"),
            Self::InvalidValueTag(t) => write!(f, "invalid binary value tag 0x{t:02x}"),
            Self::UnexpectedEof => f.write_str("unexpected end of binary frame"),
            Self::TrailingBytes => f.write_str("trailing bytes in binary frame"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 in binary frame"),
            Self::NonFiniteFloat => f.write_str("non-finite floating point value in binary frame"),
            Self::BudgetExceeded(msg) => write!(f, "binary frame budget exceeded: {msg}"),
            Self::TypeMismatch(msg) => write!(f, "binary frame type mismatch: {msg}"),
            Self::InvalidContract(msg) => write!(f, "invalid node v2 contract: {msg}"),
        }
    }
}

impl std::error::Error for FrameError {}

pub fn encode_request_frame(
    inputs: &[FrameValue],
    limits: FrameLimits,
) -> Result<Vec<u8>, FrameError> {
    let mut writer = FrameWriter::new(limits);
    writer.write_bytes(&BINARY_FRAME_MAGIC)?;
    writer.write_u8(TAG_REQUEST)?;
    writer.write_value_list(inputs, 0)?;
    Ok(writer.buf)
}

pub fn decode_request_frame(
    bytes: &[u8],
    limits: FrameLimits,
) -> Result<Vec<FrameValue>, FrameError> {
    let mut reader = FrameReader::new(bytes, limits)?;
    reader.expect_magic()?;
    let tag = reader.read_u8()?;
    if tag != TAG_REQUEST {
        return Err(FrameError::UnsupportedFrameTag(tag));
    }
    let values = reader.read_value_list(0)?;
    reader.expect_eof()?;
    Ok(values)
}

pub fn encode_response_frame(
    outcome: &NodeCallOutcome,
    limits: FrameLimits,
) -> Result<Vec<u8>, FrameError> {
    let mut writer = FrameWriter::new(limits);
    writer.write_bytes(&BINARY_FRAME_MAGIC)?;
    match outcome {
        NodeCallOutcome::Ok(outputs) => {
            writer.write_u8(TAG_RESPONSE_OK)?;
            writer.write_value_list(outputs, 0)?;
        }
        NodeCallOutcome::BusinessError(err) => {
            writer.write_u8(TAG_RESPONSE_BUSINESS_ERROR)?;
            writer.write_str(&err.code)?;
            writer.write_str(&err.detail)?;
        }
    }
    Ok(writer.buf)
}

pub fn decode_response_frame(
    bytes: &[u8],
    limits: FrameLimits,
) -> Result<NodeCallOutcome, FrameError> {
    let mut reader = FrameReader::new(bytes, limits)?;
    reader.expect_magic()?;
    let tag = reader.read_u8()?;
    let outcome = match tag {
        TAG_RESPONSE_OK => NodeCallOutcome::Ok(reader.read_value_list(0)?),
        TAG_RESPONSE_BUSINESS_ERROR => {
            let code = reader.read_str()?;
            let detail = reader.read_str()?;
            NodeCallOutcome::BusinessError(NodeBusinessError { code, detail })
        }
        other => return Err(FrameError::UnsupportedFrameTag(other)),
    };
    reader.expect_eof()?;
    Ok(outcome)
}

struct FrameWriter {
    buf: Vec<u8>,
    limits: FrameLimits,
    nodes: usize,
}

impl FrameWriter {
    fn new(limits: FrameLimits) -> Self {
        Self {
            buf: Vec::with_capacity(64),
            limits,
            nodes: 0,
        }
    }

    fn reserve_bytes(&mut self, extra: usize) -> Result<(), FrameError> {
        let next = self
            .buf
            .len()
            .checked_add(extra)
            .ok_or(FrameError::BudgetExceeded("frame byte length overflow"))?;
        if next > self.limits.max_bytes {
            return Err(FrameError::BudgetExceeded("frame exceeds max_bytes"));
        }
        Ok(())
    }

    fn charge_node(&mut self, depth: usize) -> Result<(), FrameError> {
        if depth > self.limits.max_depth {
            return Err(FrameError::BudgetExceeded(
                "value nesting exceeds max_depth",
            ));
        }
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or(FrameError::BudgetExceeded("node count overflow"))?;
        if self.nodes > self.limits.max_nodes {
            return Err(FrameError::BudgetExceeded("value count exceeds max_nodes"));
        }
        Ok(())
    }

    fn write_u8(&mut self, value: u8) -> Result<(), FrameError> {
        self.reserve_bytes(1)?;
        self.buf.push(value);
        Ok(())
    }

    fn write_u32(&mut self, value: u32) -> Result<(), FrameError> {
        self.write_bytes(&value.to_le_bytes())
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), FrameError> {
        self.reserve_bytes(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    fn write_str(&mut self, s: &str) -> Result<(), FrameError> {
        if s.len() > self.limits.max_string_bytes {
            return Err(FrameError::BudgetExceeded(
                "string exceeds max_string_bytes",
            ));
        }
        let len = u32::try_from(s.len())
            .map_err(|_| FrameError::BudgetExceeded("string length exceeds u32"))?;
        self.write_u32(len)?;
        self.write_bytes(s.as_bytes())
    }

    fn write_value_list(&mut self, values: &[FrameValue], depth: usize) -> Result<(), FrameError> {
        if values.len() > self.limits.max_collection_len {
            return Err(FrameError::BudgetExceeded(
                "collection exceeds max_collection_len",
            ));
        }
        let len = u32::try_from(values.len())
            .map_err(|_| FrameError::BudgetExceeded("collection length exceeds u32"))?;
        self.write_u32(len)?;
        for value in values {
            self.write_value(value, depth)?;
        }
        Ok(())
    }

    fn write_value(&mut self, value: &FrameValue, depth: usize) -> Result<(), FrameError> {
        self.charge_node(depth)?;
        match value {
            FrameValue::Bool(v) => {
                self.write_u8(VAL_BOOL)?;
                self.write_u8(u8::from(*v))
            }
            FrameValue::Int(v) => {
                self.write_u8(VAL_INT)?;
                self.write_bytes(&v.to_le_bytes())
            }
            FrameValue::Float(v) => {
                if !v.is_finite() {
                    return Err(FrameError::NonFiniteFloat);
                }
                let normalized = if *v == 0.0 { 0.0f64 } else { *v };
                self.write_u8(VAL_FLOAT)?;
                self.write_bytes(&normalized.to_le_bytes())
            }
            FrameValue::String(v) => {
                self.write_u8(VAL_STRING)?;
                self.write_str(v)
            }
            FrameValue::Color(rgba) => {
                if rgba.iter().any(|c| !c.is_finite()) {
                    return Err(FrameError::NonFiniteFloat);
                }
                self.write_u8(VAL_COLOR)?;
                for component in rgba {
                    let normalized = if *component == 0.0 {
                        0.0f32
                    } else {
                        *component
                    };
                    self.write_bytes(&normalized.to_le_bytes())?;
                }
                Ok(())
            }
            FrameValue::Vector(xyz) => {
                if xyz.iter().any(|c| !c.is_finite()) {
                    return Err(FrameError::NonFiniteFloat);
                }
                self.write_u8(VAL_VECTOR)?;
                for component in xyz {
                    let normalized = if *component == 0.0 {
                        0.0f64
                    } else {
                        *component
                    };
                    self.write_bytes(&normalized.to_le_bytes())?;
                }
                Ok(())
            }
            FrameValue::BytesHandle(handle) => {
                self.write_u8(VAL_BYTES_HANDLE)?;
                self.write_u32(*handle)
            }
            FrameValue::Array(items) => {
                self.write_u8(VAL_ARRAY)?;
                self.write_value_list(items, depth + 1)
            }
            FrameValue::Struct(fields) => {
                if fields.len() > self.limits.max_collection_len {
                    return Err(FrameError::BudgetExceeded(
                        "struct exceeds max_collection_len",
                    ));
                }
                self.write_u8(VAL_STRUCT)?;
                let len = u32::try_from(fields.len())
                    .map_err(|_| FrameError::BudgetExceeded("struct length exceeds u32"))?;
                self.write_u32(len)?;
                for (name, field_value) in fields {
                    self.write_str(name)?;
                    self.write_value(field_value, depth + 1)?;
                }
                Ok(())
            }
            FrameValue::Enum { variant, payload } => {
                self.write_u8(VAL_ENUM)?;
                self.write_u32(*variant)?;
                match payload {
                    Some(inner) => {
                        self.write_u8(1)?;
                        self.write_value(inner, depth + 1)
                    }
                    None => self.write_u8(0),
                }
            }
        }
    }
}

struct FrameReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
    limits: FrameLimits,
    nodes: usize,
}

impl<'a> FrameReader<'a> {
    fn new(bytes: &'a [u8], limits: FrameLimits) -> Result<Self, FrameError> {
        if bytes.len() > limits.max_bytes {
            return Err(FrameError::BudgetExceeded("frame exceeds max_bytes"));
        }
        Ok(Self {
            bytes,
            cursor: 0,
            limits,
            nodes: 0,
        })
    }

    fn charge_node(&mut self, depth: usize) -> Result<(), FrameError> {
        if depth > self.limits.max_depth {
            return Err(FrameError::BudgetExceeded(
                "value nesting exceeds max_depth",
            ));
        }
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or(FrameError::BudgetExceeded("node count overflow"))?;
        if self.nodes > self.limits.max_nodes {
            return Err(FrameError::BudgetExceeded("value count exceeds max_nodes"));
        }
        Ok(())
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], FrameError> {
        let end = self
            .cursor
            .checked_add(len)
            .ok_or(FrameError::UnexpectedEof)?;
        let slice = self
            .bytes
            .get(self.cursor..end)
            .ok_or(FrameError::UnexpectedEof)?;
        self.cursor = end;
        Ok(slice)
    }

    fn expect_magic(&mut self) -> Result<(), FrameError> {
        if self.read_exact(BINARY_FRAME_MAGIC.len())? != BINARY_FRAME_MAGIC {
            return Err(FrameError::InvalidMagic);
        }
        Ok(())
    }

    fn expect_eof(&self) -> Result<(), FrameError> {
        if self.cursor != self.bytes.len() {
            return Err(FrameError::TrailingBytes);
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, FrameError> {
        let bytes = self.read_exact(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, FrameError> {
        let bytes = self.read_exact(8)?;
        Ok(i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn read_f32(&mut self) -> Result<f32, FrameError> {
        let bytes = self.read_exact(4)?;
        let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if !value.is_finite() {
            return Err(FrameError::NonFiniteFloat);
        }
        Ok(if value == 0.0 { 0.0 } else { value })
    }

    fn read_f64(&mut self) -> Result<f64, FrameError> {
        let bytes = self.read_exact(8)?;
        let value = f64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        if !value.is_finite() {
            return Err(FrameError::NonFiniteFloat);
        }
        Ok(if value == 0.0 { 0.0 } else { value })
    }

    fn read_str(&mut self) -> Result<String, FrameError> {
        let len = self.read_u32()? as usize;
        if len > self.limits.max_string_bytes {
            return Err(FrameError::BudgetExceeded(
                "string exceeds max_string_bytes",
            ));
        }
        let bytes = self.read_exact(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| FrameError::InvalidUtf8)
    }

    fn read_value_list(&mut self, depth: usize) -> Result<Vec<FrameValue>, FrameError> {
        let len = self.read_u32()? as usize;
        if len > self.limits.max_collection_len {
            return Err(FrameError::BudgetExceeded(
                "collection exceeds max_collection_len",
            ));
        }
        let mut values = Vec::with_capacity(len.min(256));
        for _ in 0..len {
            values.push(self.read_value(depth)?);
        }
        Ok(values)
    }

    fn read_value(&mut self, depth: usize) -> Result<FrameValue, FrameError> {
        self.charge_node(depth)?;
        match self.read_u8()? {
            VAL_BOOL => match self.read_u8()? {
                0 => Ok(FrameValue::Bool(false)),
                1 => Ok(FrameValue::Bool(true)),
                other => Err(FrameError::InvalidValueTag(other)),
            },
            VAL_INT => Ok(FrameValue::Int(self.read_i64()?)),
            VAL_FLOAT => Ok(FrameValue::Float(self.read_f64()?)),
            VAL_STRING => Ok(FrameValue::String(self.read_str()?)),
            VAL_COLOR => Ok(FrameValue::Color([
                self.read_f32()?,
                self.read_f32()?,
                self.read_f32()?,
                self.read_f32()?,
            ])),
            VAL_VECTOR => Ok(FrameValue::Vector([
                self.read_f64()?,
                self.read_f64()?,
                self.read_f64()?,
            ])),
            VAL_BYTES_HANDLE => Ok(FrameValue::BytesHandle(self.read_u32()?)),
            VAL_ARRAY => Ok(FrameValue::Array(self.read_value_list(depth + 1)?)),
            VAL_STRUCT => {
                let len = self.read_u32()? as usize;
                if len > self.limits.max_collection_len {
                    return Err(FrameError::BudgetExceeded(
                        "struct exceeds max_collection_len",
                    ));
                }
                let mut fields = Vec::with_capacity(len.min(64));
                for _ in 0..len {
                    let name = self.read_str()?;
                    let value = self.read_value(depth + 1)?;
                    fields.push((name, value));
                }
                Ok(FrameValue::Struct(fields))
            }
            VAL_ENUM => {
                let variant = self.read_u32()?;
                let payload = match self.read_u8()? {
                    0 => None,
                    1 => Some(Box::new(self.read_value(depth + 1)?)),
                    other => return Err(FrameError::InvalidValueTag(other)),
                };
                Ok(FrameValue::Enum { variant, payload })
            }
            other => Err(FrameError::InvalidValueTag(other)),
        }
    }
}

/// Typed conversion trait used by `#[blueprint_node]` generated binary-frame wrappers.
pub trait FrameCodec: Sized {
    const PORT_KIND: PortValueKind;
    fn into_frame_value(self) -> FrameValue;
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError>;
}

impl FrameCodec for bool {
    const PORT_KIND: PortValueKind = PortValueKind::Bool;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::Bool(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::Bool(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected Bool")),
        }
    }
}

impl FrameCodec for i64 {
    const PORT_KIND: PortValueKind = PortValueKind::Int;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::Int(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::Int(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected Int")),
        }
    }
}

impl FrameCodec for f64 {
    const PORT_KIND: PortValueKind = PortValueKind::Float;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::Float(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::Float(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected Float")),
        }
    }
}

impl FrameCodec for String {
    const PORT_KIND: PortValueKind = PortValueKind::String;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::String(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::String(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected String")),
        }
    }
}

impl FrameCodec for [f32; 4] {
    const PORT_KIND: PortValueKind = PortValueKind::Color;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::Color(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::Color(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected Color")),
        }
    }
}

impl FrameCodec for [f64; 3] {
    const PORT_KIND: PortValueKind = PortValueKind::Vector;
    fn into_frame_value(self) -> FrameValue {
        FrameValue::Vector(self)
    }
    fn from_frame_value(value: FrameValue) -> Result<Self, FrameError> {
        match value {
            FrameValue::Vector(v) => Ok(v),
            _ => Err(FrameError::TypeMismatch("expected Vector")),
        }
    }
}

/// Return conversion for `#[blueprint_node]` functions (supports both direct `T` and `Result<T, NodeBusinessError>`).
pub trait NodeReturnV2 {
    fn output_descriptors() -> Vec<PortDescriptor>;
    fn into_outcome(self) -> NodeCallOutcome;
}

impl NodeReturnV2 for () {
    fn output_descriptors() -> Vec<PortDescriptor> {
        Vec::new()
    }
    fn into_outcome(self) -> NodeCallOutcome {
        NodeCallOutcome::Ok(Vec::new())
    }
}

impl<T: FrameCodec> NodeReturnV2 for T {
    fn output_descriptors() -> Vec<PortDescriptor> {
        vec![PortDescriptor {
            name: "result".into(),
            kind: T::PORT_KIND,
        }]
    }
    fn into_outcome(self) -> NodeCallOutcome {
        NodeCallOutcome::Ok(vec![self.into_frame_value()])
    }
}

impl<T: NodeReturnV2> NodeReturnV2 for Result<T, NodeBusinessError> {
    fn output_descriptors() -> Vec<PortDescriptor> {
        T::output_descriptors()
    }
    fn into_outcome(self) -> NodeCallOutcome {
        match self {
            Ok(v) => v.into_outcome(),
            Err(err) => NodeCallOutcome::BusinessError(err),
        }
    }
}

/// Static table entry produced by `export_node_v2_guest!` for each `#[blueprint_node]`.
#[derive(Clone, Copy)]
pub struct NodeGuestEntryV2 {
    pub contract: fn() -> NodeContractV2,
    pub invoke: fn(&[u8]) -> Result<Vec<u8>, FrameError>,
}

/// Bounded linear-memory arena used by `cell.node.v2` WASM guests.
#[cfg(target_arch = "wasm32")]
pub mod guest_abi {
    use super::*;
    use std::cell::RefCell;

    struct Allocation {
        ptr: u32,
        bytes: Box<[u8]>,
    }

    struct Arena {
        allocations: Vec<Allocation>,
        input_bytes: usize,
        invoked: bool,
    }

    thread_local! {
        static ARENA: RefCell<Arena> = const {
            RefCell::new(Arena {
                allocations: Vec::new(),
                input_bytes: 0,
                invoked: false,
            })
        };
    }

    pub fn alloc(length: u32) -> u32 {
        let limits = FrameLimits::default();
        let len = length as usize;
        if len == 0 || len > limits.max_bytes {
            return 0;
        }
        ARENA.with(|arena| {
            let Ok(mut arena) = arena.try_borrow_mut() else {
                return 0;
            };
            if arena.invoked
                || arena.allocations.len() >= 2
                || arena
                    .input_bytes
                    .checked_add(len)
                    .is_none_or(|total| total > limits.max_bytes + 8)
            {
                return 0;
            }
            let bytes = vec![0u8; len].into_boxed_slice();
            let Some(ptr) = crate::guest_ptr_u32(bytes.as_ptr()) else {
                return 0;
            };
            arena.input_bytes += len;
            arena.allocations.push(Allocation { ptr, bytes });
            ptr
        })
    }

    pub fn invoke(
        entries: &[NodeGuestEntryV2],
        entry_index: u32,
        req_ptr: u32,
        req_len: u32,
        resp_desc_ptr: u32,
    ) -> i32 {
        let Some(entry) = entries.get(entry_index as usize) else {
            return 1;
        };
        let request = ARENA.with(|arena| {
            let mut arena = arena.try_borrow_mut().ok()?;
            if arena.invoked {
                return None;
            }
            arena.invoked = true;
            let req_alloc = arena
                .allocations
                .iter()
                .find(|a| a.ptr == req_ptr && a.bytes.len() == req_len as usize)?;
            Some(req_alloc.bytes.to_vec())
        });
        let Some(request) = request else {
            return 2;
        };
        let Ok(response) = (entry.invoke)(&request) else {
            return 3;
        };
        let accepted = ARENA.with(|arena| {
            let mut arena = arena.try_borrow_mut().ok()?;
            let desc_idx = arena
                .allocations
                .iter()
                .position(|a| a.ptr == resp_desc_ptr && a.bytes.len() == 8)?;
            let resp_len = u32::try_from(response.len()).ok()?;
            let bytes = response.into_boxed_slice();
            let resp_ptr = crate::guest_ptr_u32(bytes.as_ptr())?;
            arena.allocations.push(Allocation {
                ptr: resp_ptr,
                bytes,
            });
            let desc = &mut arena.allocations[desc_idx].bytes;
            desc[..4].copy_from_slice(&resp_ptr.to_le_bytes());
            desc[4..].copy_from_slice(&resp_len.to_le_bytes());
            Some(())
        });
        if accepted.is_some() { 0 } else { 4 }
    }
}

/// Export one or more `(contract_fn, invoke_fn)` pairs as a complete `cell.node.v2` WASM guest.
#[macro_export]
macro_rules! export_node_v2_guest {
    ($(($contract:path, $invoke:path)),+ $(,)?) => {
        pub const CELL_NODE_V2_ENTRIES: &[$crate::node_v2::NodeGuestEntryV2] = &[
            $(
                $crate::node_v2::NodeGuestEntryV2 {
                    contract: $contract,
                    invoke: $invoke,
                },
            )+
        ];

        $crate::export_node_v2_abi!();
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! export_node_v2_abi {
    () => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn cell_node_v2_abi_version() -> i32 {
            $crate::node_v2::UNIFIED_NODE_V2_ABI_VERSION
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn cell_node_v2_alloc(length: i32) -> i32 {
            let Ok(length) = u32::try_from(length) else {
                return 0;
            };
            $crate::node_v2::guest_abi::alloc(length) as i32
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn cell_node_v2_invoke(
            entry_index: i32,
            req_ptr: i32,
            req_len: i32,
            resp_desc_ptr: i32,
        ) -> i32 {
            let (Ok(entry_index), Ok(req_ptr), Ok(req_len), Ok(resp_desc_ptr)) = (
                u32::try_from(entry_index),
                u32::try_from(req_ptr),
                u32::try_from(req_len),
                u32::try_from(resp_desc_ptr),
            ) else {
                return 2;
            };
            $crate::node_v2::guest_abi::invoke(
                CELL_NODE_V2_ENTRIES,
                entry_index,
                req_ptr,
                req_len,
                resp_desc_ptr,
            )
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_frame_roundtrips_scalars_compounds_bytes_and_errors() {
        let values = vec![
            FrameValue::Bool(true),
            FrameValue::Int(-42),
            FrameValue::Float(-0.0),
            FrameValue::String("hello".into()),
            FrameValue::Color([0.25, 0.5, 0.75, 1.0]),
            FrameValue::Vector([1.0, -2.0, 3.5]),
            FrameValue::BytesHandle(7),
            FrameValue::Array(vec![FrameValue::Int(1), FrameValue::Int(2)]),
            FrameValue::Struct(vec![
                ("gain".into(), FrameValue::Float(1.5)),
                ("active".into(), FrameValue::Bool(false)),
            ]),
            FrameValue::Enum {
                variant: 2,
                payload: Some(Box::new(FrameValue::String("ok".into()))),
            },
        ];
        let encoded = encode_request_frame(&values, FrameLimits::default()).unwrap();
        let decoded = decode_request_frame(&encoded, FrameLimits::default()).unwrap();
        assert_eq!(decoded.len(), values.len());
        // -0.0 normalizes to +0.0 across frame boundary
        if let FrameValue::Float(v) = decoded[2] {
            assert_eq!(v.to_bits(), 0.0f64.to_bits());
        } else {
            panic!("expected float");
        }
        assert_eq!(decoded[9], values[9]);

        let err_outcome = NodeCallOutcome::BusinessError(NodeBusinessError::new(
            "invalid_gain",
            "gain must be positive",
        ));
        let encoded_err = encode_response_frame(&err_outcome, FrameLimits::default()).unwrap();
        assert_eq!(
            decode_response_frame(&encoded_err, FrameLimits::default()).unwrap(),
            err_outcome
        );
    }

    #[test]
    fn binary_frame_rejects_nonfinite_corrupt_magic_and_depth_bombs() {
        assert_eq!(
            encode_request_frame(&[FrameValue::Float(f64::NAN)], FrameLimits::default()),
            Err(FrameError::NonFiniteFloat)
        );
        assert_eq!(
            decode_request_frame(b"BADMAGIC\x01", FrameLimits::default()),
            Err(FrameError::InvalidMagic)
        );
        let mut nested = FrameValue::Int(1);
        for _ in 0..40 {
            nested = FrameValue::Array(vec![nested]);
        }
        assert!(matches!(
            encode_request_frame(&[nested], FrameLimits::default()),
            Err(FrameError::BudgetExceeded(_))
        ));
    }

    #[test]
    fn contract_rejects_progress_on_sync_mode() {
        let contract = NodeContractV2 {
            id: "com.acme.bad".into(),
            category: "Test".into(),
            mode: ExecutionMode::SyncPure,
            capabilities: vec![Capability::Progress],
            inputs: vec![],
            outputs: vec![],
            error_codes: vec![],
        };
        assert!(matches!(
            contract.validate(),
            Err(FrameError::InvalidContract(_))
        ));
    }
}
