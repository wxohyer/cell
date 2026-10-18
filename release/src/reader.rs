use cell_storage::{ByteRange, OperationContext, Storage, VirtualPath};
use db::BlobId;

use crate::budget::PayloadBudget;
use crate::{
    ChunkCodec, DecodedChunk, HEADER_LENGTH, Header, Manifest, ReaderLimits, ReleaseError, Result,
};

/// A source must return exactly the requested immutable range. Remote adapters
/// must pin ETag/content identity for the whole read session. Length mismatches
/// are always rejected by the container reader, even for a faulty adapter.
pub trait RangeSource {
    fn length(&self) -> Result<u64>;
    fn read_range(&self, range: ByteRange, context: &OperationContext) -> Result<Vec<u8>>;
}

pub struct SliceSource<'a>(pub &'a [u8]);

impl RangeSource for SliceSource<'_> {
    fn length(&self) -> Result<u64> {
        Ok(self.0.len() as u64)
    }

    fn read_range(&self, range: ByteRange, context: &OperationContext) -> Result<Vec<u8>> {
        context.check(range.length)?;
        let end = range
            .offset
            .checked_add(range.length)
            .ok_or_else(|| ReleaseError::InvalidStructure("source range overflow".into()))?;
        let start = usize::try_from(range.offset)
            .map_err(|_| ReleaseError::BudgetExceeded("source offset".into()))?;
        let end =
            usize::try_from(end).map_err(|_| ReleaseError::BudgetExceeded("source end".into()))?;
        Ok(self
            .0
            .get(start..end)
            .ok_or_else(|| ReleaseError::InvalidStructure("source range out of bounds".into()))?
            .to_vec())
    }
}

pub struct StorageSource<'a> {
    pub storage: &'a dyn Storage,
    pub path: &'a VirtualPath,
}

impl RangeSource for StorageSource<'_> {
    fn length(&self) -> Result<u64> {
        Ok(self.storage.metadata(self.path)?.len)
    }

    fn read_range(&self, range: ByteRange, context: &OperationContext) -> Result<Vec<u8>> {
        Ok(self.storage.read_range(self.path, range, context)?)
    }
}

/// Public index decoding also supports async Web sources: fetch the fixed Header,
/// bound its declared manifest range, then fetch and validate the index here.
/// Domain readers must additionally verify each decoded payload before use.
#[derive(Clone, Debug)]
pub struct ReleaseIndex {
    pub header: Header,
    pub manifest: Manifest,
}

impl ReleaseIndex {
    pub fn decode(header: Header, bytes: &[u8], limits: &ReaderLimits) -> Result<Self> {
        // Also validate manually constructed Header values, not just Header::decode.
        let header = Header::decode(&header.encode(), limits)?;
        if bytes.len() as u64 != header.manifest_length {
            return Err(ReleaseError::InvalidStructure(
                "manifest read length".into(),
            ));
        }
        if BlobId::for_bytes(bytes) != header.manifest_sha256 {
            return Err(ReleaseError::Integrity("manifest SHA-256".into()));
        }
        let value = crate::json::decode(bytes, limits)?;
        // Count high-cardinality collections before building their typed vectors.
        for (field, limit) in [
            ("resources", limits.max_resources),
            ("chunks", limits.max_chunks),
        ] {
            if value
                .get(field)
                .and_then(|value| value.as_array())
                .is_some_and(|array| array.len() > limit)
            {
                return Err(ReleaseError::BudgetExceeded(format!(
                    "manifest {field} count"
                )));
            }
        }
        let manifest: Manifest = serde_json::from_value(value)?;
        manifest.validate(
            limits,
            HEADER_LENGTH as u64 + header.manifest_length,
            header.package_length,
        )?;
        if manifest.compute_content_id()? != manifest.content_id {
            return Err(ReleaseError::Integrity("logical content_id".into()));
        }
        Ok(Self { header, manifest })
    }
}

pub struct ReleaseReader<S> {
    source: S,
    package_base: u64,
    index: ReleaseIndex,
    limits: ReaderLimits,
    payload_budget: PayloadBudget,
}

impl<S: RangeSource> ReleaseReader<S> {
    pub fn open(
        source: S,
        package_base: u64,
        package_length: u64,
        limits: ReaderLimits,
        context: &OperationContext,
    ) -> Result<Self> {
        limits.validate()?;
        context.check(HEADER_LENGTH as u64)?;
        let package_end = package_base
            .checked_add(package_length)
            .ok_or_else(|| ReleaseError::InvalidStructure("package base/length overflow".into()))?;
        if package_length < HEADER_LENGTH as u64 {
            return Err(ReleaseError::InvalidStructure(
                "truncated package header".into(),
            ));
        }
        if package_length > limits.max_package_bytes {
            return Err(ReleaseError::BudgetExceeded("package length".into()));
        }
        if package_end > source.length()? {
            return Err(ReleaseError::InvalidStructure(
                "package range exceeds source".into(),
            ));
        }
        let header_bytes = read_exact_range(
            &source,
            ByteRange::new(package_base, HEADER_LENGTH as u64),
            context,
        )?;
        let header = Header::decode(&header_bytes, &limits)?;
        if header.package_length != package_length {
            return Err(ReleaseError::InvalidStructure(
                "shell/header package length mismatch".into(),
            ));
        }
        let manifest_bytes = read_exact_range(
            &source,
            ByteRange::new(package_base + HEADER_LENGTH as u64, header.manifest_length),
            context,
        )?;
        let index = ReleaseIndex::decode(header, &manifest_bytes, &limits)?;
        context.check(0)?;
        let payload_budget = PayloadBudget::new(limits.max_payload_bytes_in_flight);
        Ok(Self {
            source,
            package_base,
            index,
            limits,
            payload_budget,
        })
    }

    pub fn index(&self) -> &ReleaseIndex {
        &self.index
    }

    pub fn payload_bytes_in_flight(&self) -> u64 {
        self.payload_budget.used()
    }

    pub fn read_chunk(&self, id: &str, context: &OperationContext) -> Result<DecodedChunk> {
        let chunk = self
            .index
            .manifest
            .chunks
            .iter()
            .find(|chunk| chunk.id == id)
            .ok_or_else(|| ReleaseError::InvalidReference(format!("chunk {id}")))?;
        let peak = if chunk.codec == ChunkCodec::None {
            chunk.stored_length
        } else {
            chunk
                .stored_length
                .checked_add(chunk.decoded_length)
                .ok_or_else(|| ReleaseError::BudgetExceeded("chunk staging overflow".into()))?
        };
        context.check(peak)?;
        let mut lease = self.payload_budget.reserve(peak)?;
        let bytes = read_exact_range(
            &self.source,
            ByteRange::new(self.package_base + chunk.offset, chunk.stored_length),
            context,
        )?;
        let corrupt = |reason: &str| ReleaseError::CorruptChunk {
            chunk: id.to_owned(),
            reason: reason.to_owned(),
        };
        if BlobId::for_bytes(&bytes) != chunk.stored_sha256 {
            return Err(corrupt("stored SHA-256"));
        }
        let decoded = match chunk.codec {
            ChunkCodec::None => bytes,
            ChunkCodec::Deflate => {
                let mut decoder = flate2::Decompress::new(false);
                let capacity = usize::try_from(chunk.decoded_length)
                    .map_err(|_| ReleaseError::BudgetExceeded("decoded allocation".into()))?;
                let mut decoded = Vec::with_capacity(capacity);
                let mut buffer = [0u8; 8192];
                loop {
                    context.check(peak)?;
                    let before_in = decoder.total_in();
                    let before_out = decoder.total_out();
                    let status = decoder
                        .decompress(
                            &bytes[before_in as usize..],
                            &mut buffer,
                            flate2::FlushDecompress::None,
                        )
                        .map_err(|_| corrupt("invalid deflate stream"))?;
                    let length = (decoder.total_out() - before_out) as usize;
                    if decoded
                        .len()
                        .checked_add(length)
                        .is_none_or(|length| length > capacity)
                    {
                        return Err(corrupt("deflate output exceeds declared length"));
                    }
                    decoded.extend_from_slice(&buffer[..length]);
                    if status == flate2::Status::StreamEnd {
                        break;
                    }
                    if decoder.total_in() == before_in && decoder.total_out() == before_out {
                        return Err(corrupt("truncated deflate stream"));
                    }
                }
                if decoder.total_in() != bytes.len() as u64 {
                    return Err(corrupt("trailing compressed bytes"));
                }
                decoded
            }
        };
        if decoded.len() as u64 != chunk.decoded_length {
            return Err(corrupt("decoded length"));
        }
        if BlobId::for_bytes(&decoded) != chunk.decoded_sha256 {
            return Err(corrupt("decoded SHA-256"));
        }
        context.check(0)?;
        lease.shrink(decoded.len() as u64);
        Ok(DecodedChunk {
            bytes: decoded,
            _lease: lease,
        })
    }

    /// The publisher calls this before handing over a package. The caller is
    /// still responsible for running each owning domain's DTO validation.
    pub fn verify_all(&self, context: &OperationContext) -> Result<()> {
        for chunk in &self.index.manifest.chunks {
            drop(self.read_chunk(&chunk.id, context)?);
        }
        Ok(())
    }

    pub fn limits(&self) -> &ReaderLimits {
        &self.limits
    }
}

fn read_exact_range(
    source: &impl RangeSource,
    range: ByteRange,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    context.check(range.length)?;
    let result = source.read_range(range, context)?;
    if result.len() as u64 != range.length {
        return Err(ReleaseError::InvalidStructure(
            "range source returned a different length".into(),
        ));
    }
    context.check(0)?;
    Ok(result)
}
