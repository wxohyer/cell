//! Bounded recovery sidecar frames. Never a Project Head or an Applied receipt.
use cell_storage::{AsyncStorage, OperationContext, StorageError, VirtualPath};
use db::{AssetId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};

use crate::{ProjectCommandId, ProjectEditSessionId, ProjectWorkingCopy};

const MAGIC: &[u8; 8] = b"CELLREC1";
pub const MAX_RECOVERY_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_RECOVERY_LOG_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryHeader {
    pub project: ProjectId,
    pub base_head: BlobId,
    pub session: ProjectEditSessionId,
    pub first_seq: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryCopyMeta {
    pub domain: String,
    pub revision: u64,
    pub dirty: bool,
}

impl From<&ProjectWorkingCopy> for RecoveryCopyMeta {
    fn from(copy: &ProjectWorkingCopy) -> Self {
        Self {
            domain: copy.domain.clone(),
            revision: copy.revision,
            dirty: copy.dirty,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryCopyPatch {
    pub asset: AssetId,
    pub before: Option<RecoveryCopyMeta>,
    pub after: Option<RecoveryCopyMeta>,
    pub before_len: u64,
    pub after_len: u64,
    pub before_crc32: u32,
    pub after_crc32: u32,
    pub offset: u64,
    pub removed: Vec<u8>,
    pub inserted: Vec<u8>,
}

impl RecoveryCopyPatch {
    pub fn between(
        asset: AssetId,
        before: Option<&ProjectWorkingCopy>,
        after: Option<&ProjectWorkingCopy>,
    ) -> Result<Self, RecoveryLogError> {
        let old = before.map_or(&[][..], |copy| copy.bytes.as_slice());
        let new = after.map_or(&[][..], |copy| copy.bytes.as_slice());
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let mut suffix = 0;
        while suffix < old.len() - prefix
            && suffix < new.len() - prefix
            && old[old.len() - suffix - 1] == new[new.len() - suffix - 1]
        {
            suffix += 1;
        }
        let patch = Self {
            asset,
            before: before.map(RecoveryCopyMeta::from),
            after: after.map(RecoveryCopyMeta::from),
            before_len: old.len() as u64,
            after_len: new.len() as u64,
            before_crc32: crc32(old),
            after_crc32: crc32(new),
            offset: prefix as u64,
            removed: old[prefix..old.len() - suffix].to_vec(),
            inserted: new[prefix..new.len() - suffix].to_vec(),
        };
        if patch.removed.len() + patch.inserted.len() > MAX_RECOVERY_FRAME_BYTES {
            return Err(RecoveryLogError::Budget);
        }
        Ok(patch)
    }

    pub fn apply(
        &self,
        current: Option<&ProjectWorkingCopy>,
    ) -> Result<Option<ProjectWorkingCopy>, RecoveryLogError> {
        if current.map(RecoveryCopyMeta::from) != self.before {
            return Err(RecoveryLogError::Precondition);
        }
        let old = current.map_or(&[][..], |copy| copy.bytes.as_slice());
        if old.len() as u64 != self.before_len || crc32(old) != self.before_crc32 {
            return Err(RecoveryLogError::Precondition);
        }
        let start = usize::try_from(self.offset).map_err(|_| RecoveryLogError::Budget)?;
        let end = start
            .checked_add(self.removed.len())
            .ok_or(RecoveryLogError::Budget)?;
        if end > old.len() || old[start..end] != self.removed {
            return Err(RecoveryLogError::Precondition);
        }
        let mut bytes = Vec::with_capacity(
            old.len()
                .checked_sub(self.removed.len())
                .and_then(|len| len.checked_add(self.inserted.len()))
                .filter(|len| *len <= MAX_RECOVERY_LOG_BYTES)
                .ok_or(RecoveryLogError::Budget)?,
        );
        bytes.extend_from_slice(&old[..start]);
        bytes.extend_from_slice(&self.inserted);
        bytes.extend_from_slice(&old[end..]);
        if bytes.len() as u64 != self.after_len || crc32(&bytes) != self.after_crc32 {
            return Err(RecoveryLogError::Corrupt);
        }
        Ok(self.after.as_ref().map(|meta| ProjectWorkingCopy {
            domain: meta.domain.clone(),
            revision: meta.revision,
            dirty: meta.dirty,
            bytes,
        }))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryFrame {
    pub seq: u64,
    pub command_id: ProjectCommandId,
    pub copies: Vec<RecoveryCopyPatch>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryLog {
    pub header: RecoveryHeader,
    pub frames: Vec<RecoveryFrame>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedRecoveryLog {
    pub log: RecoveryLog,
    /// Uncommitted or damaged tail is retained for diagnosis, never silently replayed.
    pub tail: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RecoveryLogError {
    #[error("recovery frame exceeds budget")]
    Budget,
    #[error("recovery precondition differs from current author state")]
    Precondition,
    #[error("recovery frame is corrupt")]
    Corrupt,
    #[error("recovery sequence is not contiguous")]
    Sequence,
    #[error("recovery storage failed: {0}")]
    Storage(#[from] StorageError),
}

impl RecoveryLog {
    pub fn new(header: RecoveryHeader) -> Self {
        Self {
            header,
            frames: Vec::new(),
        }
    }

    pub fn push(&mut self, frame: RecoveryFrame) -> Result<(), RecoveryLogError> {
        let expected = self
            .header
            .first_seq
            .checked_add(self.frames.len() as u64)
            .ok_or(RecoveryLogError::Sequence)?;
        if frame.seq != expected {
            return Err(RecoveryLogError::Sequence);
        }
        let bytes = serde_json::to_vec(&frame).map_err(|_| RecoveryLogError::Corrupt)?;
        if bytes.len() > MAX_RECOVERY_FRAME_BYTES {
            return Err(RecoveryLogError::Budget);
        }
        self.frames.push(frame);
        if self.encode()?.len() > MAX_RECOVERY_LOG_BYTES {
            self.frames.pop();
            return Err(RecoveryLogError::Budget);
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, RecoveryLogError> {
        let mut bytes = MAGIC.to_vec();
        append_record(&mut bytes, &self.header)?;
        for frame in &self.frames {
            append_record(&mut bytes, frame)?;
        }
        (bytes.len() <= MAX_RECOVERY_LOG_BYTES)
            .then_some(bytes)
            .ok_or(RecoveryLogError::Budget)
    }

    pub fn decode(bytes: &[u8]) -> Result<DecodedRecoveryLog, RecoveryLogError> {
        if !bytes.starts_with(MAGIC) || bytes.len() > MAX_RECOVERY_LOG_BYTES {
            return Err(RecoveryLogError::Corrupt);
        }
        let (header, mut offset): (RecoveryHeader, usize) =
            read_record(bytes, MAGIC.len())?.ok_or(RecoveryLogError::Corrupt)?;
        let mut log = Self::new(header);
        while offset < bytes.len() {
            match read_record::<RecoveryFrame>(bytes, offset)? {
                Some((frame, end)) => {
                    log.push(frame)?;
                    offset = end;
                }
                None => break,
            }
        }
        Ok(DecodedRecoveryLog {
            log,
            tail: bytes[offset..].to_vec(),
        })
    }

    pub async fn persist<S: AsyncStorage>(
        &self,
        storage: &S,
        path: &VirtualPath,
    ) -> Result<u64, RecoveryLogError> {
        let bytes = self.encode()?;
        storage
            .write_atomic_async(path, &bytes, &OperationContext::default())
            .await?;
        storage.flush_async(path.scheme()).await?;
        Ok(self
            .frames
            .last()
            .map_or(self.header.first_seq.saturating_sub(1), |f| f.seq))
    }
}

fn append_record<T: Serialize>(output: &mut Vec<u8>, record: &T) -> Result<(), RecoveryLogError> {
    let bytes = serde_json::to_vec(record).map_err(|_| RecoveryLogError::Corrupt)?;
    let len = u32::try_from(bytes.len()).map_err(|_| RecoveryLogError::Budget)?;
    if bytes.len() > MAX_RECOVERY_FRAME_BYTES {
        return Err(RecoveryLogError::Budget);
    }
    output.extend_from_slice(&len.to_le_bytes());
    output.extend_from_slice(&crc32(&bytes).to_le_bytes());
    output.extend_from_slice(&bytes);
    Ok(())
}

fn read_record<T: for<'de> Deserialize<'de>>(
    input: &[u8],
    offset: usize,
) -> Result<Option<(T, usize)>, RecoveryLogError> {
    let remaining = &input[offset..];
    if remaining.len() < 8 {
        return Ok(None);
    }
    let len = u32::from_le_bytes(remaining[..4].try_into().unwrap()) as usize;
    if len > MAX_RECOVERY_FRAME_BYTES {
        return Err(RecoveryLogError::Budget);
    }
    let end = 8usize.checked_add(len).ok_or(RecoveryLogError::Budget)?;
    if remaining.len() < end {
        return Ok(None);
    }
    let wanted = u32::from_le_bytes(remaining[4..8].try_into().unwrap());
    if crc32(&remaining[8..end]) != wanted {
        if remaining.len() == end {
            return Ok(None);
        }
        return Err(RecoveryLogError::Corrupt);
    }
    let record =
        serde_json::from_slice(&remaining[8..end]).map_err(|_| RecoveryLogError::Corrupt)?;
    Ok(Some((record, offset + end)))
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                0xedb8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
};

fn crc32(bytes: &[u8]) -> u32 {
    let mut value = !0u32;
    for byte in bytes {
        value = CRC32_TABLE[((value ^ u32::from(*byte)) & 0xff) as usize] ^ (value >> 8);
    }
    !value
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_storage::{MemoryStorage, StorageScheme};

    #[test]
    fn patches_and_bounded_frames_recover_a_torn_tail() {
        let asset = cell_id::SystemIdGenerator.generate();
        let old = ProjectWorkingCopy {
            domain: "test".into(),
            revision: 4,
            bytes: b"before: long unchanged suffix".to_vec(),
            dirty: true,
        };
        let new = ProjectWorkingCopy {
            domain: "test".into(),
            revision: 5,
            bytes: b"after: long unchanged suffix".to_vec(),
            dirty: true,
        };
        let patch = RecoveryCopyPatch::between(asset, Some(&old), Some(&new)).unwrap();
        assert_eq!(patch.apply(Some(&old)).unwrap(), Some(new.clone()));
        assert_eq!(patch.apply(None), Err(RecoveryLogError::Precondition));
        let header = RecoveryHeader {
            project: cell_id::SystemIdGenerator.generate(),
            base_head: BlobId::for_bytes(b"published"),
            session: cell_id::SystemIdGenerator.generate(),
            first_seq: 5,
        };
        let mut log = RecoveryLog::new(header);
        log.push(RecoveryFrame {
            seq: 5,
            command_id: cell_id::SystemIdGenerator.generate(),
            copies: vec![patch],
        })
        .unwrap();
        assert_eq!(
            log.push(RecoveryFrame {
                seq: 7,
                command_id: cell_id::SystemIdGenerator.generate(),
                copies: vec![]
            }),
            Err(RecoveryLogError::Sequence)
        );
        let bytes = log.encode().unwrap();
        assert_eq!(RecoveryLog::decode(&bytes).unwrap().log, log);
        let mut damaged_last = bytes.clone();
        *damaged_last.last_mut().unwrap() ^= 1;
        let decoded = RecoveryLog::decode(&damaged_last).unwrap();
        assert!(decoded.log.frames.is_empty());
        assert!(!decoded.tail.is_empty());
        let mut torn = bytes.clone();
        torn.extend_from_slice(&[1, 2, 3]);
        let decoded = RecoveryLog::decode(&torn).unwrap();
        assert_eq!(decoded.log, log);
        assert_eq!(decoded.tail, vec![1, 2, 3]);

        let mut two = log.clone();
        two.push(RecoveryFrame {
            seq: 6,
            command_id: cell_id::SystemIdGenerator.generate(),
            copies: vec![],
        })
        .unwrap();
        let mut damaged_middle = two.encode().unwrap();
        let first_frame_end = bytes.len();
        damaged_middle[first_frame_end - 1] ^= 1;
        assert_eq!(
            RecoveryLog::decode(&damaged_middle),
            Err(RecoveryLogError::Corrupt)
        );
    }

    #[test]
    fn persists_only_explicit_batches() {
        pollster::block_on(async {
            let header = RecoveryHeader {
                project: cell_id::SystemIdGenerator.generate(),
                base_head: BlobId::for_bytes(b"published"),
                session: cell_id::SystemIdGenerator.generate(),
                first_seq: 1,
            };
            let mut log = RecoveryLog::new(header);
            log.push(RecoveryFrame {
                seq: 1,
                command_id: cell_id::SystemIdGenerator.generate(),
                copies: vec![],
            })
            .unwrap();
            let storage = MemoryStorage::default();
            let path = VirtualPath::new(StorageScheme::Project, ".cell/recovery/test.log").unwrap();
            assert!(
                storage
                    .read_async(&path, &OperationContext::default())
                    .await
                    .is_err()
            );
            assert_eq!(log.persist(&storage, &path).await.unwrap(), 1);
            let bytes = storage
                .read_async(&path, &OperationContext::default())
                .await
                .unwrap();
            assert_eq!(RecoveryLog::decode(&bytes).unwrap().log, log);
        });
    }
}
