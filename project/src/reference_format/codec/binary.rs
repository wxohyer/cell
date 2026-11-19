//! Canonical typed CAS objects. The header supplies the hash domain and
//! identity. Serde sees the existing logical DTOs, with readable ID strings
//! restored before any tagged-enum buffering can erase type information.
mod de;
mod fields;
mod ser;

use super::{BATCH_ROLES, Envelope, ProjectId, Role, VERSION};
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;

pub(super) const MAGIC: &[u8; 8] = b"CELLOB\x01\0";
pub(super) const HEADER_BYTES: usize = MAGIC.len() + 2 + 16;
const _: () = assert!(VERSION <= u8::MAX as u32);

const UNSIGNED: u8 = 0x80;
const NEGATIVE: u8 = 0x81;
const FALSE: u8 = 0x82;
const TRUE: u8 = 0x83;
const NULL: u8 = 0x84;
const FLOAT32: u8 = 0x85;
const FLOAT64: u8 = 0x86;
const STRING: u8 = 0x87;
const BYTES: u8 = 0x88;
const SEQUENCE: u8 = 0x89;
const MAP: u8 = 0x8a;
const RECORD: u8 = 0x8b;
const FIELD: u8 = 0x8c;
const UUID: u8 = 0x8d;
const DIGEST: u8 = 0x8e;
const MAX_ID_PREFIX: usize = 32;

#[derive(Debug, thiserror::Error)]
pub(super) enum Error {
    #[error("noncanonical object: {0}")]
    Invalid(&'static str),
    #[error("binary object limit: {0}")]
    Limit(&'static str),
    #[error("{0}")]
    Serde(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}
type Result<T> = std::result::Result<T, Error>;

impl serde::ser::Error for Error {
    fn custom<T: std::fmt::Display>(error: T) -> Self {
        Self::Serde(error.to_string())
    }
}
impl serde::de::Error for Error {
    fn custom<T: std::fmt::Display>(error: T) -> Self {
        Self::Serde(error.to_string())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub depth: u16,
    pub items: u64,
    pub string_bytes: usize,
}

#[derive(Default)]
pub(super) struct Scan {
    pub items: u64,
    pub decoded_text_extra: u64,
}

pub(super) fn header(bytes: &[u8]) -> Result<(Role, ProjectId)> {
    let [version, role, id @ ..] = bytes
        .strip_prefix(MAGIC)
        .and_then(|rest| rest.get(..HEADER_BYTES - MAGIC.len()))
        .ok_or(Error::Invalid("typed envelope magic or length"))?
    else {
        return Err(Error::Invalid("typed envelope header"));
    };
    if u32::from(*version) != VERSION {
        return Err(Error::Invalid("typed envelope version"));
    }
    let role = BATCH_ROLES
        .get(usize::from(*role))
        .copied()
        .filter(|role| *role != Role::RawBody)
        .ok_or(Error::Invalid("typed envelope role"))?;
    let id = id
        .try_into()
        .map_err(|_| Error::Invalid("typed envelope project length"))?;
    let project =
        ProjectId::from_bytes(id).map_err(|_| Error::Invalid("typed envelope project"))?;
    Ok((role, project))
}

pub(super) fn write_object<T: Serialize>(
    sink: &mut impl Write,
    envelope: &Envelope<T>,
    limits: Limits,
) -> Result<()> {
    let role = BATCH_ROLES
        .iter()
        .position(|role| *role == envelope.role)
        .filter(|position| *position != 0)
        .ok_or(Error::Invalid("typed envelope role"))?;
    if envelope.version != VERSION {
        return Err(Error::Invalid("typed envelope version"));
    }
    sink.write_all(MAGIC)?;
    sink.write_all(&[VERSION as u8, role as u8])?;
    sink.write_all(&envelope.project.to_bytes())?;
    write_payload(sink, &envelope.payload, limits)
}

pub(super) fn write_payload<T: Serialize + ?Sized>(
    sink: &mut impl Write,
    value: &T,
    limits: Limits,
) -> Result<()> {
    ser::write(sink, value, limits)
}

pub(super) fn scan_object(bytes: &[u8], limits: Limits) -> Result<Scan> {
    de::scan(&bytes[HEADER_BYTES..], limits)
}

pub(super) fn read_payload<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    de::read(&bytes[HEADER_BYTES..])
}

fn valid_id_prefix(prefix: &[u8]) -> bool {
    prefix.len() <= MAX_ID_PREFIX
        && prefix
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

fn hex_digit(nibble: u8) -> u8 {
    b"0123456789abcdef"[usize::from(nibble)]
}
