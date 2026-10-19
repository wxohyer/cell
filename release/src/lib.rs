//! Platform-neutral `.cellapp` container. Domain payloads remain opaque here.
//!
//! Integrity is not execution permission. A verified index does not prove that
//! lazy payloads have been read, nor that a host supports their domain codecs.

mod budget;
mod error;
mod header;
mod json;
mod manifest;
mod reader;
mod writer;

pub use budget::{DecodedChunk, ReaderLimits};
pub use error::{ReleaseError, Result};
pub use header::{CONTAINER_VERSION, HEADER_LENGTH, Header, MAGIC};
pub use manifest::{
    Application, BehaviorRecord, ChunkCodec, ChunkRecord, ChunkRole, ConstructorBindingRecord,
    ContractRequirement, DomainCodec, DynamicResourceSet, ExactFunctionImplementation,
    MANIFEST_SCHEMA_ID, MANIFEST_SCHEMA_VERSION, Manifest, RESERVED_PATHTRACE_CAPABILITY,
    ResourceKey, ResourceRecord, ResourceVariant, RuntimeContract, TargetProfile, WindowDefaults,
};
pub use reader::{RangeSource, ReleaseIndex, ReleaseReader, SliceSource, StorageSource};
pub use writer::{ChunkInput, encode_package};
