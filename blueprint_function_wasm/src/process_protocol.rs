//! Private parent-created transport; correlation is never an authorization token.
use std::io::{self, Read, Write};

pub const VERSION: u16 = 1;
pub const POLICY: u16 = 1;
pub const HEADER_BYTES: usize = 32;
pub const JOB_BYTES: usize = 143;
pub const MAX_MODULE: usize = 8 * 1024 * 1024;
pub const MAX_CONTROL: usize = 64 * 1024;
pub const MAX_STDERR: usize = 16 * 1024;
const MAGIC: &[u8; 8] = b"CELLIPC1";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Kind {
    Job = 1,
    Ready = 2,
    Module = 3,
    Control = 4,
    InputsEnd = 5,
    Prepared = 6,
    Candidate = 7,
    Failed = 8,
    InputChunk = 9,
    OutputChunk = 10,
    CandidateStatus1 = 11,
    HostContext = 12,
    HostRequest = 13,
    HostReply = 14,
}
impl Kind {
    fn parse(tag: u16) -> io::Result<Self> {
        Ok(match tag {
            1 => Self::Job,
            2 => Self::Ready,
            3 => Self::Module,
            4 => Self::Control,
            5 => Self::InputsEnd,
            6 => Self::Prepared,
            7 => Self::Candidate,
            8 => Self::Failed,
            9 => Self::InputChunk,
            10 => Self::OutputChunk,
            11 => Self::CandidateStatus1,
            12 => Self::HostContext,
            13 => Self::HostRequest,
            14 => Self::HostReply,
            _ => return Err(invalid("unknown frame kind")),
        })
    }
    pub fn limit(self) -> usize {
        match self {
            Self::Job | Self::Ready => JOB_BYTES,
            Self::HostContext => crate::controlled_host::TOKEN_BYTES,
            Self::HostRequest => crate::controlled_host::REQUEST_BYTES,
            Self::HostReply => crate::controlled_host::REPLY_BYTES,
            Self::Module => MAX_MODULE,
            Self::Control
            | Self::Candidate
            | Self::CandidateStatus1
            | Self::InputChunk
            | Self::OutputChunk => MAX_CONTROL,
            Self::Failed => 514,
            Self::InputsEnd | Self::Prepared => 0,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Profile {
    Scalar = 1,
    Typed = 2,
    Buffer = 3,
    HostTask = 4,
    Object = 5,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobHeader {
    pub profile: Profile,
    pub entry: u32,
    pub module_bytes: u32,
    pub control_bytes: u32,
    pub module_digest: [u8; 32],
    pub package_digest: [u8; 32],
    /// Exact frozen project/asset/revision bytes, opaque to the child. No handles.
    pub source: [u8; 48],
    pub input_bytes: u32,
    pub input_slots: u32,
    pub output_bytes: u32,
    pub output_slots: u32,
}
impl JobHeader {
    pub fn encode(self) -> [u8; JOB_BYTES] {
        let mut out = [0; JOB_BYTES];
        out[0] = self.profile as u8;
        out[1..5].copy_from_slice(&self.entry.to_le_bytes());
        out[5..9].copy_from_slice(&self.module_bytes.to_le_bytes());
        out[9..13].copy_from_slice(&self.control_bytes.to_le_bytes());
        out[13..45].copy_from_slice(&self.module_digest);
        out[45..77].copy_from_slice(&self.package_digest);
        out[77..125].copy_from_slice(&self.source);
        out[125..129].copy_from_slice(&self.input_bytes.to_le_bytes());
        out[129..133].copy_from_slice(&self.input_slots.to_le_bytes());
        out[133..137].copy_from_slice(&self.output_bytes.to_le_bytes());
        out[137..141].copy_from_slice(&self.output_slots.to_le_bytes());
        out[141..].copy_from_slice(&POLICY.to_le_bytes());
        out
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != JOB_BYTES || bytes[141..] != POLICY.to_le_bytes() {
            return Err(invalid("job length/policy differs"));
        }
        let profile = match bytes[0] {
            1 => Profile::Scalar,
            2 => Profile::Typed,
            3 => Profile::Buffer,
            4 => Profile::HostTask,
            5 => Profile::Object,
            _ => return Err(invalid("unknown profile")),
        };
        let module_bytes = u32_le(bytes, 5);
        let control_bytes = u32_le(bytes, 9);
        if module_bytes == 0
            || module_bytes as usize > MAX_MODULE
            || control_bytes as usize > MAX_CONTROL
        {
            return Err(invalid("job byte limit exceeded"));
        }
        let input_bytes = u32_le(bytes, 125);
        let input_slots = u32_le(bytes, 129);
        let output_bytes = u32_le(bytes, 133);
        let output_slots = u32_le(bytes, 137);
        let max = match profile {
            Profile::Scalar | Profile::HostTask | Profile::Object => 0,
            Profile::Typed => 1024 * 1024,
            Profile::Buffer => 16 * 1024 * 1024,
        };
        if input_bytes as usize > max
            || output_bytes as usize > max
            || input_slots > 256
            || output_slots > 256
            || (matches!(
                profile,
                Profile::Scalar | Profile::HostTask | Profile::Object
            ) && (input_slots != 0 || output_slots != 0))
            || (profile == Profile::Typed
                && (control_bytes != 0 || input_slots > 1 || output_slots > 1))
        {
            return Err(invalid("profile payload limit exceeded"));
        }
        let mut module_digest = [0u8; 32];
        module_digest.copy_from_slice(&bytes[13..45]);
        let mut package_digest = [0u8; 32];
        package_digest.copy_from_slice(&bytes[45..77]);
        let mut source = [0u8; 48];
        source.copy_from_slice(&bytes[77..125]);
        Ok(Self {
            profile,
            input_bytes,
            input_slots,
            output_bytes,
            output_slots,
            entry: u32_le(bytes, 1),
            module_bytes,
            control_bytes,
            module_digest,
            package_digest,
            source,
        })
    }
}
#[inline]
fn u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}
pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn header(kind: Kind, nonce: [u8; 16], length: usize) -> io::Result<[u8; HEADER_BYTES]> {
    if length > kind.limit() || length > u32::MAX as usize || nonce == [0; 16] {
        return Err(invalid("frame length/nonce invalid"));
    }
    let mut out = [0; HEADER_BYTES];
    out[..8].copy_from_slice(MAGIC);
    out[8..10].copy_from_slice(&VERSION.to_le_bytes());
    out[10..12].copy_from_slice(&(kind as u16).to_le_bytes());
    out[12..28].copy_from_slice(&nonce);
    out[28..].copy_from_slice(&(length as u32).to_le_bytes());
    Ok(out)
}
fn parse(bytes: &[u8; HEADER_BYTES]) -> io::Result<(Kind, [u8; 16], usize)> {
    if &bytes[..8] != MAGIC || bytes[8..10] != VERSION.to_le_bytes() {
        return Err(invalid("frame magic/version differs"));
    }
    let kind = Kind::parse(u16::from_le_bytes([bytes[10], bytes[11]]))?;
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&bytes[12..28]);
    let length = u32_le(bytes, 28) as usize;
    header(kind, nonce, length)?;
    Ok((kind, nonce, length))
}
pub fn write_frame(
    mut writer: impl Write,
    kind: Kind,
    nonce: [u8; 16],
    body: &[u8],
) -> io::Result<()> {
    writer.write_all(&header(kind, nonce, body.len())?)?;
    writer.write_all(body)?;
    writer.flush()
}
/// Child/fault-driver convenience; parent uses the nonblocking decoder below.
pub fn read_frame(mut reader: impl Read) -> io::Result<(Kind, [u8; 16], Vec<u8>)> {
    let mut h = [0; HEADER_BYTES];
    reader.read_exact(&mut h)?;
    let (k, n, len) = parse(&h)?;
    let mut body = Vec::new();
    body.try_reserve_exact(len)
        .map_err(|_| invalid("frame allocation refused"))?;
    body.resize(len, 0);
    reader.read_exact(&mut body)?;
    Ok((k, n, body))
}
/// Exact small request/reply frame: reject identity/kind/length in the header
/// before reading a body, with no heap allocation or generic frame-size fallback.
pub fn read_fixed<const N: usize>(
    mut reader: impl Read,
    expected: Kind,
    nonce: [u8; 16],
) -> io::Result<[u8; N]> {
    let mut header = [0; HEADER_BYTES];
    reader.read_exact(&mut header)?;
    let (kind, got, length) = parse(&header)?;
    if kind != expected || got != nonce || length != N {
        return Err(invalid("fixed frame identity/kind/length differs"));
    }
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}
pub struct Frame {
    pub kind: Kind,
    pub body: Vec<u8>,
}
/// One bounded stdout frame. Only child-to-parent kinds can allocate here.
pub struct Decoder {
    nonce: [u8; 16],
    header: [u8; HEADER_BYTES],
    used: usize,
    kind: Option<Kind>,
    body: Vec<u8>,
    length: usize,
}
impl Decoder {
    pub fn new(nonce: [u8; 16]) -> Self {
        Self {
            nonce,
            header: [0; HEADER_BYTES],
            used: 0,
            kind: None,
            body: Vec::new(),
            length: 0,
        }
    }
    pub fn partial(&self) -> bool {
        self.used != 0 || self.kind.is_some()
    }
    pub fn body_capacity(&self) -> usize {
        self.body.capacity()
    }
    pub fn read(&mut self, reader: &mut impl Read) -> io::Result<Option<Frame>> {
        self.read_allowed(
            reader,
            &[
                Kind::Ready,
                Kind::Prepared,
                Kind::Candidate,
                Kind::CandidateStatus1,
                Kind::Failed,
                Kind::OutputChunk,
            ],
        )
    }
    /// State-specific kinds are checked before reserving the body.
    pub fn read_allowed(
        &mut self,
        reader: &mut impl Read,
        allowed: &[Kind],
    ) -> io::Result<Option<Frame>> {
        loop {
            if self.kind.is_none() {
                match reader.read(&mut self.header[self.used..]) {
                    Ok(0) => {
                        return if self.partial() {
                            Err(invalid("EOF in frame header"))
                        } else {
                            Err(io::ErrorKind::UnexpectedEof.into())
                        };
                    }
                    Ok(n) => self.used += n,
                    Err(e) => return Err(e),
                };
                if self.used < HEADER_BYTES {
                    continue;
                }
                let (kind, nonce, len) = parse(&self.header)?;
                if nonce != self.nonce
                    || !allowed.contains(&kind)
                    || !matches!(
                        kind,
                        Kind::Ready
                            | Kind::Prepared
                            | Kind::Candidate
                            | Kind::CandidateStatus1
                            | Kind::Failed
                            | Kind::OutputChunk
                            | Kind::HostRequest
                    )
                {
                    return Err(invalid("stdout nonce/direction differs"));
                }
                self.body
                    .try_reserve_exact(len)
                    .map_err(|_| invalid("stdout frame allocation refused"))?;
                self.length = len;
                self.kind = Some(kind);
            }
            if self.body.len() < self.length {
                let mut chunk = [0; 8192];
                let left = (self.length - self.body.len()).min(chunk.len());
                match reader.read(&mut chunk[..left]) {
                    Ok(0) => return Err(invalid("EOF in frame body")),
                    Ok(n) => self.body.extend_from_slice(&chunk[..n]),
                    Err(e) => return Err(e),
                };
                if self.body.len() < self.length {
                    continue;
                }
            }
            let kind = self
                .kind
                .take()
                .ok_or_else(|| invalid("missing frame kind"))?;
            let frame = Frame {
                kind,
                body: std::mem::take(&mut self.body),
            };
            self.used = 0;
            self.length = 0;
            return Ok(Some(frame));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn object_jobs_allow_only_bounded_inline_frames() {
        let mut job = JobHeader {
            profile: Profile::Object,
            entry: 0,
            module_bytes: 1024,
            control_bytes: MAX_CONTROL as u32,
            module_digest: [1; 32],
            package_digest: [2; 32],
            source: [3; 48],
            input_bytes: 0,
            input_slots: 0,
            output_bytes: 0,
            output_slots: 0,
        };
        assert_eq!(JobHeader::decode(&job.encode()).unwrap(), job);
        job.input_slots = 1;
        assert!(JobHeader::decode(&job.encode()).is_err());
        job.input_slots = 0;
        job.output_bytes = 1;
        assert!(JobHeader::decode(&job.encode()).is_err());
        job.output_bytes = 0;
        job.control_bytes += 1;
        assert!(JobHeader::decode(&job.encode()).is_err());
    }

    #[test]
    fn length_nonce_and_direction_refuse_before_payload_allocation() {
        for fault in 0..4 {
            let mut h = header(Kind::Candidate, [1; 16], 0).unwrap();
            match fault {
                0 => h[28..].copy_from_slice(&(MAX_CONTROL as u32 + 1).to_le_bytes()),
                1 => h[12] = 2,
                2 => h[10..12].copy_from_slice(&999u16.to_le_bytes()),
                _ => h[10..12].copy_from_slice(&(Kind::Module as u16).to_le_bytes()),
            };
            let mut d = Decoder::new([1; 16]);
            assert!(d.read(&mut &h[..]).is_err());
            assert_eq!(d.body_capacity(), 0);
        }
    }
    #[test]
    fn exact_limits_roundtrip_and_partial_frames_reject() {
        let body = vec![3; MAX_CONTROL];
        let mut bytes = Vec::new();
        write_frame(&mut bytes, Kind::Candidate, [1; 16], &body).unwrap();
        let mut d = Decoder::new([1; 16]);
        let mut input = &bytes[..];
        let frame = loop {
            if let Some(frame) = d.read(&mut input).unwrap() {
                break frame;
            }
        };
        assert_eq!(frame.body, body);
        for len in [1, 31, 33, bytes.len() - 1] {
            let mut d = Decoder::new([1; 16]);
            let mut input = &bytes[..len];
            while let Ok(None) = d.read(&mut input) {}
            assert!(d.partial());
        }
    }
}

/// Explicit chunk envelope, data is borrowed and never base64/JSON embedded.
pub struct Chunk<'a> {
    pub slot: u32,
    pub offset: u32,
    pub total: u32,
    pub data: &'a [u8],
}
pub fn parse_chunk(body: &[u8]) -> io::Result<Chunk<'_>> {
    if body.len() < 12 || body.len() > MAX_CONTROL {
        return Err(invalid("chunk envelope length invalid"));
    }
    let slot = u32_le(body, 0);
    let offset = u32_le(body, 4);
    let total = u32_le(body, 8);
    if (slot == 0 || slot > 256)
        || total as usize > MAX_MODULE
        || offset > total
        || body.len() - 12 > (total - offset) as usize
        || (body.len() == 12 && total != 0)
    {
        return Err(invalid("chunk range invalid"));
    }
    Ok(Chunk {
        slot,
        offset,
        total,
        data: &body[12..],
    })
}
pub fn chunk_body(slot: u32, offset: u32, total: u32, data: &[u8]) -> io::Result<Vec<u8>> {
    if data.len() > MAX_CONTROL - 12
        || (slot == 0 || slot > 256)
        || total as usize > MAX_MODULE
        || offset > total
        || data.len() > (total - offset) as usize
    {
        return Err(invalid("chunk range invalid"));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(12 + data.len())
        .map_err(|_| invalid("chunk allocation refused"))?;
    bytes.extend_from_slice(&slot.to_le_bytes());
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&total.to_le_bytes());
    bytes.extend_from_slice(data);
    Ok(bytes)
}
/// Receiver checks cumulative declared allocation before reserving each slot.
#[derive(Default)]
pub struct Payloads {
    values: std::collections::BTreeMap<u32, Vec<u8>>,
    declared: std::collections::BTreeMap<u32, usize>,
    bytes: usize,
    chunks: usize,
}
impl Payloads {
    pub fn ingest(&mut self, body: &[u8], byte_limit: usize, slot_limit: usize) -> io::Result<()> {
        self.chunks = self
            .chunks
            .checked_add(1)
            .filter(|n| *n <= 4096)
            .ok_or_else(|| invalid("chunk count exceeded"))?;
        let c = parse_chunk(body)?;
        let new = !self.values.contains_key(&c.slot);
        if new {
            if c.offset != 0
                || self.values.len() >= slot_limit
                || self
                    .bytes
                    .checked_add(c.total as usize)
                    .is_none_or(|bytes| bytes > byte_limit)
            {
                return Err(invalid("payload allocation budget exceeded"));
            }
            let mut value = Vec::new();
            value
                .try_reserve_exact(c.total as usize)
                .map_err(|_| invalid("payload reservation refused"))?;
            self.bytes += c.total as usize;
            self.declared.insert(c.slot, c.total as usize);
            self.values.insert(c.slot, value);
        }
        let value = self
            .values
            .get_mut(&c.slot)
            .ok_or_else(|| invalid("payload slot missing"))?;
        let declared = self
            .declared
            .get(&c.slot)
            .copied()
            .ok_or_else(|| invalid("payload declared size missing"))?;
        if declared != c.total as usize
            || value.len() != c.offset as usize
            || (c.data.is_empty() && c.total != 0)
        {
            return Err(invalid("duplicate/reordered payload chunk"));
        }
        if !new && c.total == 0 {
            return Err(invalid("duplicate empty payload"));
        }
        value.extend_from_slice(c.data);
        Ok(())
    }
    pub fn complete(&self) -> bool {
        self.values
            .iter()
            .all(|(slot, value)| self.declared.get(slot).is_some_and(|&len| value.len() == len))
    }
    pub fn reserved_bytes(&self) -> usize {
        self.bytes
    }
    pub fn into_values(self) -> std::collections::BTreeMap<u32, Vec<u8>> {
        self.values
    }
    pub fn values(&self) -> &std::collections::BTreeMap<u32, Vec<u8>> {
        &self.values
    }
}

#[cfg(test)]
mod payload_tests {
    use super::*;
    #[test]
    fn sparse_slots_and_preallocation_cumulative_limit() {
        let mut payloads = Payloads::default();
        payloads
            .ingest(&chunk_body(3, 0, 4, &[1, 2]).unwrap(), 8, 2)
            .unwrap();
        payloads
            .ingest(&chunk_body(200, 0, 0, &[]).unwrap(), 8, 2)
            .unwrap();
        assert!(!payloads.complete());
        assert_eq!(payloads.reserved_bytes(), 4);
        assert!(
            payloads
                .ingest(&chunk_body(4, 0, 5, &[1]).unwrap(), 8, 3)
                .is_err()
        );
        assert_eq!(payloads.reserved_bytes(), 4);
        assert!(
            payloads
                .ingest(&chunk_body(3, 0, 4, &[1]).unwrap(), 8, 2)
                .is_err()
        );
        payloads
            .ingest(&chunk_body(3, 2, 4, &[3, 4]).unwrap(), 8, 2)
            .unwrap();
        assert!(payloads.complete());
        let values = payloads.into_values();
        assert_eq!(values[&3], [1, 2, 3, 4]);
        assert!(values[&200].is_empty());
    }
    #[test]
    fn status1_exact_control_boundary_and_state_reject_before_allocating() {
        let mut bytes = Vec::new();
        write_frame(
            &mut bytes,
            Kind::CandidateStatus1,
            [1; 16],
            &vec![2; MAX_CONTROL],
        )
        .unwrap();
        let mut decoder = Decoder::new([1; 16]);
        let mut input = &bytes[..];
        let frame = loop {
            if let Some(frame) = decoder.read(&mut input).unwrap() {
                break frame;
            }
        };
        assert_eq!(frame.kind, Kind::CandidateStatus1);
        assert_eq!(frame.body.len(), MAX_CONTROL);
        let mut decoder = Decoder::new([1; 16]);
        assert!(
            decoder
                .read_allowed(&mut &bytes[..], &[Kind::Ready])
                .is_err()
        );
        assert_eq!(decoder.body_capacity(), 0);
    }
}

#[cfg(test)]
mod host_direction_tests {
    use super::*;
    struct HeaderOnly<'a>(&'a [u8]);
    impl Read for HeaderOnly<'_> {
        fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
            assert!(!self.0.is_empty(), "rejected frame must not read its body");
            let count = destination.len().min(self.0.len());
            destination[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }
    fn rejects_before_body(bytes: [u8; HEADER_BYTES], allowed: &[Kind]) {
        let mut decoder = Decoder::new([7; 16]);
        let error = decoder
            .read_allowed(&mut HeaderOnly(&bytes), allowed)
            .err()
            .expect("invalid direction/state/nonce/length must reject");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(decoder.body_capacity(), 0, "reject before body allocation");
    }
    #[test]
    fn child_host_requests_require_direction_state_nonce_and_bound() {
        for kind in [Kind::HostRequest] {
            let mut bytes = Vec::new();
            let body = vec![1; kind.limit()];
            write_frame(&mut bytes, kind, [7; 16], &body).unwrap();
            let mut decoder = Decoder::new([7; 16]);
            let frame = decoder
                .read_allowed(&mut io::Cursor::new(bytes), &[kind])
                .unwrap()
                .unwrap();
            assert_eq!(frame.kind, kind);
            assert_eq!(frame.body, body);
            rejects_before_body(
                header(kind, [7; 16], kind.limit()).unwrap(),
                &[Kind::Candidate],
            );
            rejects_before_body(header(kind, [8; 16], kind.limit()).unwrap(), &[kind]);
            let mut oversized = header(kind, [7; 16], kind.limit()).unwrap();
            oversized[28..].copy_from_slice(&(kind.limit() as u32 + 1).to_le_bytes());
            rejects_before_body(oversized, &[kind]);
        }
        // Caller-supplied allowed kinds cannot reverse the transport direction.
        for kind in [Kind::HostContext, Kind::HostReply] {
            rejects_before_body(header(kind, [7; 16], kind.limit()).unwrap(), &[kind]);
        }
    }
}
