use std::ops::Deref;
use std::sync::{Arc, Mutex};

use crate::{ReleaseError, Result};

/// Supported upper bounds. Hosts may only tighten these limits in container v1.
#[derive(Clone, Debug)]
pub struct ReaderLimits {
    pub max_package_bytes: u64,
    pub max_manifest_bytes: u64,
    pub max_resources: usize,
    pub max_chunks: usize,
    pub max_decoded_chunk_bytes: u64,
    pub max_payload_bytes_in_flight: u64,
    pub max_json_depth: usize,
    pub max_json_string_bytes: usize,
    pub max_json_items: usize,
}

impl Default for ReaderLimits {
    fn default() -> Self {
        Self {
            max_package_bytes: 2 * 1024 * 1024 * 1024,
            max_manifest_bytes: 8 * 1024 * 1024,
            max_resources: 4096,
            max_chunks: 65536,
            max_decoded_chunk_bytes: 16 * 1024 * 1024,
            max_payload_bytes_in_flight: 64 * 1024 * 1024,
            max_json_depth: 32,
            max_json_string_bytes: 64 * 1024,
            max_json_items: 1_000_000,
        }
    }
}

impl ReaderLimits {
    /// Rejects attempts to enlarge the supported v1 limits.
    pub fn validate(&self) -> Result<()> {
        let supported = Self::default();
        if self.max_package_bytes > supported.max_package_bytes
            || self.max_manifest_bytes > supported.max_manifest_bytes
            || self.max_resources > supported.max_resources
            || self.max_chunks > supported.max_chunks
            || self.max_decoded_chunk_bytes > supported.max_decoded_chunk_bytes
            || self.max_payload_bytes_in_flight > supported.max_payload_bytes_in_flight
            || self.max_json_depth > supported.max_json_depth
            || self.max_json_string_bytes > supported.max_json_string_bytes
            || self.max_json_items > supported.max_json_items
        {
            return Err(ReleaseError::BudgetExceeded(
                "host cannot enlarge v1 limits".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct PayloadBudget {
    used: Arc<Mutex<u64>>,
    limit: u64,
}

impl PayloadBudget {
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            used: Arc::new(Mutex::new(0)),
            limit,
        }
    }

    pub(crate) fn reserve(&self, bytes: u64) -> Result<PayloadLease> {
        let mut used = self
            .used
            .lock()
            .map_err(|_| ReleaseError::InvalidStructure("poisoned payload budget".into()))?;
        let next = used
            .checked_add(bytes)
            .filter(|next| *next <= self.limit)
            .ok_or_else(|| {
                ReleaseError::BudgetExceeded("simultaneous stored/decoded payloads".into())
            })?;
        *used = next;
        Ok(PayloadLease {
            budget: self.clone(),
            bytes,
        })
    }

    pub(crate) fn used(&self) -> u64 {
        *self
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

pub(crate) struct PayloadLease {
    budget: PayloadBudget,
    bytes: u64,
}

impl PayloadLease {
    pub(crate) fn shrink(&mut self, bytes: u64) {
        assert!(bytes <= self.bytes);
        let mut used = self
            .budget
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *used -= self.bytes - bytes;
        self.bytes = bytes;
    }
}

impl Drop for PayloadLease {
    fn drop(&mut self) {
        let mut used = self
            .budget
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *used -= self.bytes;
    }
}

/// Keeps the decoded byte charge alive until the last owner releases this value.
/// There is deliberately no uncharged `into_vec` escape hatch.
pub struct DecodedChunk {
    pub(crate) bytes: Vec<u8>,
    pub(crate) _lease: PayloadLease,
}

impl Deref for DecodedChunk {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.bytes
    }
}

impl AsRef<[u8]> for DecodedChunk {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}
