//! Domain-neutral framing for the opaque chunks of one document page group.

use std::borrow::Cow;

use crate::{
    PROJECT_DOCUMENT_MAX_GROUPS, PROJECT_DOCUMENT_PAGE_MAX_BYTES, ProjectCommandError,
    ProjectDocumentPageGroup, ProjectDocumentPages, ProjectErrorCode,
};

const HEADER_BYTES: usize = 26;
const CHUNK_PAYLOAD_BYTES: usize = PROJECT_DOCUMENT_PAGE_MAX_BYTES - HEADER_BYTES;

impl ProjectDocumentPageGroup {
    /// Frame domain bytes with their exact format, owner, role and continuation order.
    pub fn encode_payload(
        asset: db::AssetId,
        format: [u8; 4],
        version: u8,
        key: (u8, [u8; 16], [u8; 16]),
        payload: &[u8],
        max_payload_bytes: usize,
    ) -> Result<Self, ProjectCommandError> {
        let (role, first, last) = key;
        let count = payload.len().div_ceil(CHUNK_PAYLOAD_BYTES);
        if payload.len() > max_payload_bytes || count > u16::MAX as usize {
            return Err(budget("document page group payload exceeds its bound"));
        }
        if payload.is_empty() || first > last {
            return Err(invalid("invalid document page group key or empty payload"));
        }
        let chunks = payload
            .chunks(CHUNK_PAYLOAD_BYTES)
            .enumerate()
            .map(|(index, part)| {
                let mut chunk = Vec::with_capacity(HEADER_BYTES + part.len());
                chunk.extend(header(asset, format, version, role, index, count));
                chunk.extend(part);
                chunk
            })
            .collect::<Vec<_>>();
        Ok(Self {
            role,
            first,
            last,
            chunks: chunks.into(),
        })
    }

    /// Verify framing before copying bytes. A single chunk is borrowed.
    pub fn decode_payload(
        &self,
        asset: db::AssetId,
        format: [u8; 4],
        version: u8,
        max_payload_bytes: usize,
    ) -> Result<Cow<'_, [u8]>, ProjectCommandError> {
        let count = self.chunks.len();
        if count == 0 || count > u16::MAX as usize {
            return Err(invalid("invalid document page continuation count"));
        }
        let mut length = 0usize;
        for (index, chunk) in self.chunks.iter().enumerate() {
            if !(HEADER_BYTES + 1..=PROJECT_DOCUMENT_PAGE_MAX_BYTES).contains(&chunk.len())
                || (index + 1 < count && chunk.len() != PROJECT_DOCUMENT_PAGE_MAX_BYTES)
                || chunk[..HEADER_BYTES] != header(asset, format, version, self.role, index, count)
            {
                return Err(invalid(
                    "document page owner, format, role or continuation differs",
                ));
            }
            length = length
                .checked_add(chunk.len() - HEADER_BYTES)
                .filter(|length| *length <= max_payload_bytes)
                .ok_or_else(|| budget("document page group payload exceeds its bound"))?;
        }
        if let [chunk] = self.chunks.as_ref() {
            return Ok(Cow::Borrowed(&chunk[HEADER_BYTES..]));
        }
        let mut payload = Vec::with_capacity(length);
        for chunk in self.chunks.iter() {
            payload.extend_from_slice(&chunk[HEADER_BYTES..]);
        }
        Ok(Cow::Owned(payload))
    }
}

impl ProjectDocumentPages {
    /// Bound aggregate framing before a domain decodes any rows.
    pub fn validate_payload_extent(
        &self,
        max_payload_bytes: usize,
    ) -> Result<(), ProjectCommandError> {
        if self.groups.len() > PROJECT_DOCUMENT_MAX_GROUPS {
            return Err(budget("document page groups exceed the index bound"));
        }
        if self
            .groups
            .windows(2)
            .any(|pair| (pair[0].role, pair[0].last) >= (pair[1].role, pair[1].first))
        {
            return Err(invalid("overlapping or unordered document page groups"));
        }
        let mut payload = 0usize;
        for group in &self.groups {
            if group.first > group.last || group.chunks.is_empty() {
                return Err(invalid("invalid document page group key or extent"));
            }
            for chunk in group.chunks.iter() {
                if !(HEADER_BYTES + 1..=PROJECT_DOCUMENT_PAGE_MAX_BYTES).contains(&chunk.len()) {
                    return Err(invalid("invalid document page size"));
                }
                payload = payload
                    .checked_add(chunk.len() - HEADER_BYTES)
                    .filter(|payload| *payload <= max_payload_bytes)
                    .ok_or_else(|| budget("document page payloads exceed their aggregate bound"))?;
            }
        }
        Ok(())
    }
}

fn header(
    asset: db::AssetId,
    format: [u8; 4],
    version: u8,
    role: u8,
    index: usize,
    count: usize,
) -> [u8; HEADER_BYTES] {
    let mut header = [0; HEADER_BYTES];
    header[..4].copy_from_slice(&format);
    header[4..6].copy_from_slice(&[version, role]);
    header[6..22].copy_from_slice(&asset.to_bytes());
    header[22..24].copy_from_slice(&(index as u16).to_le_bytes());
    header[24..].copy_from_slice(&(count as u16).to_le_bytes());
    header
}

fn invalid(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn budget(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}
