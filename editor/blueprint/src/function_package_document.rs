//! Immutable Project descriptor for a retained, statically validated `.cellfn` archive.
use blueprint_definition::function_library::LibrarySpec;
use cell_blueprint_function_wasm::{
    ModuleEntry,
    package::{MAX_PACKAGE_BYTES, ValidatedPackage, read_zip},
};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use db::{AssetKind, BlobId, BlobReference};
use serde::{Deserialize, Deserializer};
use std::{collections::BTreeSet, marker::PhantomData};

pub const FUNCTION_PACKAGE_KIND: &str = "blueprint_function_package";
pub const FUNCTION_PACKAGE_SCHEMA: &str = "cell.blueprint_function_package_document";
pub const FUNCTION_PACKAGE_CHUNK_BYTES: usize = 4 * 1024 * 1024;
pub const FUNCTION_PACKAGE_ARCHIVE_BYTES: usize = MAX_PACKAGE_BYTES;
pub const FUNCTION_PACKAGE_DOCUMENT_BYTES: usize = cell_project::IMPORT_DESCRIPTOR_BYTES;
pub fn function_package_kind() -> AssetKind {
    AssetKind::Custom(FUNCTION_PACKAGE_KIND.into())
}
pub(crate) fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn object_only<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    de.deserialize_map(Object(PhantomData))
}
macro_rules! object {
    (pub struct $name:ident { $(pub $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Clone, Debug, PartialEq, serde::Serialize)]
        pub struct $name { $(pub $field: $ty),* }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(de:D)->Result<Self,D::Error> {
                #[derive(Deserialize)] #[serde(deny_unknown_fields)]
                struct Fields { $($field:$ty),* }
                let v: Fields = object_only(de)?;
                Ok(Self { $($field:v.$field),* })
            }
        }
    }
}
object! { pub struct FunctionPackageDocument {
    pub schema_id: String,
    pub schema_version: u32,
    pub package_digest: String,
    pub library: LibrarySpec,
    pub modules: Vec<FunctionPackageModule>,
    pub archive_sha256: String,
    pub archive_len: u64,
    pub chunks: Vec<FunctionPackageChunk>,
} }
object! { pub struct FunctionPackageModule {
    pub path: String,
    pub sha256: String,
    pub len: u64,
    pub abi_version: u32,
    pub profile: String,
    pub entries: Vec<ModuleEntry>,
} }
object! { pub struct FunctionPackageChunk {
    pub role: String,
    pub offset: u64,
    pub len: u64,
    pub blob: BlobId,
} }
fn digest_valid(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
pub(crate) fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{}", BlobId::for_bytes(bytes).hex())
}
impl FunctionPackageDocument {
    /// Read-only projection of a verified descriptor at a caller-proven exact
    /// Project identity. Execution still revalidates the retained archive.
    pub fn catalog_entries(
        &self,
        source: blueprint_definition::LibraryPackageSource,
    ) -> Result<Vec<crate::LibraryCatalogEntry>, ProjectCommandError> {
        use blueprint_definition::function_library::{
            CallableIdentity, ExactCallableRef, ImplementationRef,
        };
        self.validate()?;
        let library = std::sync::Arc::new(self.library.clone());
        let mut entries = Vec::with_capacity(self.library.functions.len());
        for module in &self.modules {
            for entry in &module.entries {
                let value = crate::LibraryCatalogEntry {
                    library: library.clone(),
                    package_source: Some(source.clone()),
                    reference: ExactCallableRef {
                        identity: CallableIdentity {
                            library: self.library.identity(),
                            function_id: entry.function_id.clone(),
                            contract_version: entry.contract_version.clone(),
                            contract_digest: entry.contract_digest.clone(),
                        },
                        implementation: ImplementationRef::Wasm {
                            package_digest: self.package_digest.clone(),
                            module_digest: module.sha256.clone(),
                            entry_key: entry.entry_key,
                            abi_version: module.abi_version,
                            profile: module.profile.clone(),
                        },
                    },
                };
                value.validate().map_err(invalid)?;
                entries.push(value);
            }
        }
        Ok(entries)
    }
    pub fn from_archive(bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        if bytes.is_empty() || bytes.len() > FUNCTION_PACKAGE_ARCHIVE_BYTES {
            return Err(invalid("function package archive must contain 1..16 MiB"));
        }
        let package = read_zip(bytes).map_err(|e| invalid(e.to_string()))?;
        let document = Self {
            schema_id: FUNCTION_PACKAGE_SCHEMA.into(),
            schema_version: 1,
            package_digest: package.digest().into(),
            library: package.library().clone(),
            modules: package_modules(&package),
            archive_sha256: sha256(bytes),
            archive_len: bytes.len() as u64,
            chunks: bytes
                .chunks(FUNCTION_PACKAGE_CHUNK_BYTES)
                .enumerate()
                .map(|(index, bytes)| FunctionPackageChunk {
                    role: format!("archive.{index:04}"),
                    offset: (index * FUNCTION_PACKAGE_CHUNK_BYTES) as u64,
                    len: bytes.len() as u64,
                    blob: BlobId::for_bytes(bytes),
                })
                .collect(),
        };
        document.validate()?;
        Ok(document)
    }
    pub fn validate(&self) -> Result<(), ProjectCommandError> {
        if self.schema_id != FUNCTION_PACKAGE_SCHEMA || self.schema_version != 1 {
            return Err(invalid("unsupported function package document schema"));
        }
        if !digest_valid(&self.package_digest) || !digest_valid(&self.archive_sha256) {
            return Err(invalid("invalid function package digest"));
        }
        self.library
            .validate(Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        if self.archive_len == 0
            || self.archive_len > FUNCTION_PACKAGE_ARCHIVE_BYTES as u64
            || self.chunks.is_empty()
            || self.chunks.len() > 4
        {
            return Err(invalid("function package archive exceeds bounded layout"));
        }
        let mut end = 0u64;
        for (index, chunk) in self.chunks.iter().enumerate() {
            if chunk.role != format!("archive.{index:04}")
                || chunk.offset != end
                || chunk.len == 0
                || chunk.len > FUNCTION_PACKAGE_CHUNK_BYTES as u64
                || (index + 1 < self.chunks.len()
                    && chunk.len != FUNCTION_PACKAGE_CHUNK_BYTES as u64)
            {
                return Err(invalid(
                    "function package chunks must exactly partition the archive",
                ));
            }
            end = end
                .checked_add(chunk.len)
                .ok_or_else(|| invalid("archive offset overflow"))?;
        }
        if end != self.archive_len {
            return Err(invalid("archive length differs from chunk coverage"));
        }
        if self.modules.is_empty()
            || self.modules.len() > cell_blueprint_function_wasm::package::MAX_PACKAGE_FILES
        {
            return Err(invalid("function package module count invalid"));
        }
        let mut functions = BTreeSet::new();
        let mut previous = None;
        for module in &self.modules {
            cell_blueprint_function_wasm::package::validate_path(&module.path)
                .map_err(|e| invalid(e.to_string()))?;
            if !module.path.starts_with("code/")
                || !module.path.ends_with(".wasm")
                || previous.is_some_and(|p: &str| p >= module.path.as_str())
                || !digest_valid(&module.sha256)
                || module.len == 0
                || module.len > cell_blueprint_function_wasm::profile::MAX_MODULE_BYTES as u64
                || !blueprint_definition::function_library::is_callable_abi_profile(
                    module.abi_version,
                    &module.profile,
                )
            {
                return Err(invalid("invalid function package module descriptor"));
            }
            previous = Some(module.path.as_str());
            // The shared section validator owns profile and callable semantics;
            // Project descriptors must not retain a separate scalar-only gate.
            let mut library = self.library.clone();
            library
                .functions
                .retain(|f| module.entries.iter().any(|e| e.function_id == f.id));
            cell_blueprint_function_wasm::ModuleSection {
                schema_version: 1,
                library,
                abi_version: module.abi_version,
                profile: module.profile.clone(),
                entries: module.entries.clone(),
            }
            .validate_projection()
            .map_err(|e| invalid(e.to_string()))?;
            for entry in &module.entries {
                if !functions.insert(entry.function_id.as_str()) {
                    return Err(invalid("function implemented by multiple modules"));
                }
            }
        }
        if functions.len() != self.library.functions.len() {
            return Err(invalid("module entries do not cover library functions"));
        }
        Ok(())
    }
    pub fn blob_references(&self) -> Vec<BlobReference> {
        self.chunks
            .iter()
            .map(|c| BlobReference {
                role: c.role.clone(),
                blob: c.blob,
                len: c.len,
            })
            .collect()
    }
    pub fn validate_archive(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.read_archive(bytes).map(|_| ())
    }
    /// Return the already validated package so execution preparation does not
    /// decode and validate the same complete archive a second time.
    pub fn read_archive(&self, bytes: &[u8]) -> Result<ValidatedPackage, ProjectCommandError> {
        self.validate()?;
        if bytes.len() as u64 != self.archive_len || sha256(bytes) != self.archive_sha256 {
            return Err(invalid("retained archive length or SHA differs"));
        }
        for chunk in &self.chunks {
            let part = &bytes[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
            if BlobId::for_bytes(part) != chunk.blob {
                return Err(invalid("archive chunk digest differs from descriptor"));
            }
        }
        let package = read_zip(bytes).map_err(|e| invalid(e.to_string()))?;
        if package.digest() != self.package_digest
            || package.library() != &self.library
            || package_modules(&package) != self.modules
        {
            return Err(invalid(
                "archive package identity, library or module entries differ from descriptor",
            ));
        }
        Ok(package)
    }
}
fn package_modules(package: &ValidatedPackage) -> Vec<FunctionPackageModule> {
    package
        .modules()
        .iter()
        .map(|(path, module)| FunctionPackageModule {
            path: path.clone(),
            sha256: module.digest().into(),
            len: module.bytes().len() as u64,
            abi_version: module.section().abi_version,
            profile: module.section().profile.clone(),
            entries: module.section().entries.clone(),
        })
        .collect()
}
pub fn decode_function_package_document(
    bytes: &[u8],
) -> Result<FunctionPackageDocument, ProjectCommandError> {
    if bytes.len() > FUNCTION_PACKAGE_DOCUMENT_BYTES {
        return Err(invalid("function package descriptor exceeds 2 MiB"));
    }
    let document: FunctionPackageDocument =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    document.validate()?;
    Ok(document)
}
pub fn encode_function_package_document(
    document: &FunctionPackageDocument,
) -> Result<Vec<u8>, ProjectCommandError> {
    document.validate()?;
    encode_validated(document)
}

/// Decode and validate once. No mutable alias escapes between validation and encoding.
pub(crate) fn canonical_function_package_document(
    bytes: &[u8],
) -> Result<Vec<u8>, ProjectCommandError> {
    encode_validated(&decode_function_package_document(bytes)?)
}

fn encode_validated(document: &FunctionPackageDocument) -> Result<Vec<u8>, ProjectCommandError> {
    let bytes = serde_json::to_vec_pretty(document).map_err(|e| invalid(e.to_string()))?;
    if bytes.len() > FUNCTION_PACKAGE_DOCUMENT_BYTES {
        return Err(invalid("function package descriptor exceeds 2 MiB"));
    }
    Ok(bytes)
}
