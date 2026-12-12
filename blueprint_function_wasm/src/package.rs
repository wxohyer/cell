//! Closed, content-addressed packages. No paths are followed during validation.
use crate::profile::{MAX_MODULE_BYTES, ModuleError, ValidatedModule, sha256};
use crate::section::object_struct;
use cell_blueprint_function::{
    CallableIdentity, ExactCallableRef, ImplementationRef, LibraryIdentity, LibrarySpec,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, sync::Arc};

pub const MAX_PACKAGE_FILES: usize = 128;
pub const MAX_PACKAGE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_INDEX_BYTES: usize = 64 * 1024;
pub const MAX_NODES_BYTES: usize = 1024 * 1024;
pub const MAX_COMPRESSION_RATIO: u64 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageErrorKind {
    Malformed,
    Path,
    Budget,
    Integrity,
    Contract,
    Module,
    Io,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageError {
    pub kind: PackageErrorKind,
    pub message: String,
}
impl PackageError {
    pub fn new(kind: PackageErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}
impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for PackageError {}
impl From<ModuleError> for PackageError {
    fn from(error: ModuleError) -> Self {
        Self::new(PackageErrorKind::Module, error.to_string())
    }
}
fn failure(kind: PackageErrorKind, message: impl Into<String>) -> PackageError {
    PackageError::new(kind, message)
}

object_struct! {
    pub struct PackageManifest {
        pub schema_id: String,
        pub schema_version: u32,
        pub library: LibraryIdentity,
        pub nodes: String,
        pub license: String,
        pub modules: Vec<PackageModule>,
    }
}
object_struct! {
    pub struct PackageModule { pub path: String, pub abi_version: u32, pub profile: String }
}
object_struct! {
    pub struct PackageIndex { pub schema_version: u32, pub files: Vec<PackageIndexFile> }
}
object_struct! {
    pub struct PackageIndexFile { pub path: String, pub length: u64, pub sha256: String }
}

/// A regular file already read under a streaming budget. Archive/directory
/// readers reject links and duplicate names before constructing this record.
#[derive(Clone, Debug)]
pub struct PackageFile {
    pub path: String,
    pub bytes: Arc<[u8]>,
}
impl PackageFile {
    pub fn new(path: impl Into<String>, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            path: path.into(),
            bytes: bytes.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ValidatedPackage {
    files: BTreeMap<String, Arc<[u8]>>,
    manifest: PackageManifest,
    library: LibrarySpec,
    modules: BTreeMap<String, ValidatedModule>,
    index: PackageIndex,
    digest: String,
}
impl ValidatedPackage {
    pub fn validate(files: impl IntoIterator<Item = PackageFile>) -> Result<Self, PackageError> {
        let mut retained = BTreeMap::new();
        let mut total = 0usize;
        for file in files {
            validate_path(&file.path)?;
            if retained.len() >= MAX_PACKAGE_FILES {
                return Err(failure(
                    PackageErrorKind::Budget,
                    "package exceeds 128 files",
                ));
            }
            total = total
                .checked_add(file.bytes.len())
                .filter(|total| *total <= MAX_PACKAGE_BYTES)
                .ok_or_else(|| {
                    failure(
                        PackageErrorKind::Budget,
                        "package exceeds 16 MiB expanded bytes",
                    )
                })?;
            if file.bytes.len() > path_limit(&file.path) {
                return Err(failure(
                    PackageErrorKind::Budget,
                    "package file exceeds its byte limit",
                ));
            }
            reject_nested_archive(&file.path, &file.bytes)?;
            if retained.insert(file.path, file.bytes).is_some() {
                return Err(failure(PackageErrorKind::Path, "duplicate package path"));
            }
        }
        for path in retained.keys() {
            if path
                .match_indices('/')
                .any(|(index, _)| retained.contains_key(&path[..index]))
            {
                return Err(failure(
                    PackageErrorKind::Path,
                    "package file/directory paths collide",
                ));
            }
        }
        let get = |path: &str| {
            retained.get(path).map(AsRef::as_ref).ok_or_else(|| {
                failure(
                    PackageErrorKind::Integrity,
                    format!("missing required file {path}"),
                )
            })
        };
        let index_bytes = get("index.json")?;
        let index: PackageIndex = serde_json::from_slice(index_bytes)
            .map_err(|error| failure(PackageErrorKind::Malformed, error.to_string()))?;
        if index.schema_version != 1 || index.files.len() + 1 != retained.len() {
            return Err(failure(
                PackageErrorKind::Integrity,
                "index version or file coverage differs",
            ));
        }
        let canonical_index = canonical(&index)?;
        if canonical_index != index_bytes {
            return Err(failure(
                PackageErrorKind::Integrity,
                "index must be exact JCS JSON",
            ));
        }
        let mut previous: Option<&str> = None;
        for file in &index.files {
            validate_path(&file.path)?;
            if file.path == "index.json" || previous.is_some_and(|path| path >= file.path.as_str())
            {
                return Err(failure(
                    PackageErrorKind::Integrity,
                    "index must list each other file once in ASCII path order",
                ));
            }
            previous = Some(&file.path);
            let bytes = get(&file.path)?;
            if file.length != bytes.len() as u64 || file.sha256 != sha256(bytes) {
                return Err(failure(
                    PackageErrorKind::Integrity,
                    format!("index length/digest mismatch for {}", file.path),
                ));
            }
        }
        let manifest: PackageManifest = serde_json::from_slice(get("manifest.json")?)
            .map_err(|error| failure(PackageErrorKind::Malformed, error.to_string()))?;
        if manifest.schema_id != "cell.blueprint_function_package"
            || manifest.schema_version != 1
            || manifest.nodes != "nodes.json"
            || manifest.modules.is_empty()
        {
            return Err(failure(
                PackageErrorKind::Contract,
                "unsupported package manifest or absent modules",
            ));
        }
        validate_path(&manifest.license)?;
        if manifest.license == "index.json"
            || manifest.license == "manifest.json"
            || manifest.license == "nodes.json"
            || manifest.license.starts_with("code/")
            || get(&manifest.license)?.is_empty()
        {
            return Err(failure(
                PackageErrorKind::Contract,
                "a separate nonempty license file is required",
            ));
        }
        let library: LibrarySpec = serde_json::from_slice(get(&manifest.nodes)?)
            .map_err(|error| failure(PackageErrorKind::Malformed, error.to_string()))?;
        library
            .validate(Default::default())
            .map_err(|error| failure(PackageErrorKind::Contract, error.to_string()))?;
        if library.identity() != manifest.library {
            return Err(failure(
                PackageErrorKind::Contract,
                "manifest and nodes library identities differ",
            ));
        }
        let mut modules = BTreeMap::new();
        let mut functions = BTreeMap::new();
        for module in &manifest.modules {
            validate_path(&module.path)?;
            if !module.path.starts_with("code/")
                || !module.path.ends_with(".wasm")
                || !cell_blueprint_function::is_callable_abi_profile(
                    module.abi_version,
                    &module.profile,
                )
            {
                return Err(failure(
                    PackageErrorKind::Contract,
                    "module path/ABI/profile differs",
                ));
            }
            if modules.contains_key(&module.path) {
                return Err(failure(PackageErrorKind::Contract, "duplicate module path"));
            }
            let verified = ValidatedModule::validate(
                retained
                    .get(&module.path)
                    .ok_or_else(|| failure(PackageErrorKind::Integrity, "module file absent"))?
                    .clone(),
            )?;
            if module.abi_version != verified.section().abi_version {
                return Err(failure(
                    PackageErrorKind::Contract,
                    "module path/ABI/profile differs",
                ));
            }
            if module.profile != verified.section().profile {
                return Err(failure(
                    PackageErrorKind::Contract,
                    "manifest module profile differs from actual module",
                ));
            }
            if !same_library_header(&library, &verified.section().library) {
                return Err(failure(
                    PackageErrorKind::Contract,
                    "module library metadata differs from nodes.json",
                ));
            }
            for function in &verified.section().library.functions {
                if functions
                    .insert(function.id.clone(), function.clone())
                    .is_some()
                {
                    return Err(failure(
                        PackageErrorKind::Contract,
                        "multiple modules implement the same function",
                    ));
                }
            }
            modules.insert(module.path.clone(), verified);
        }
        if functions.len() != library.functions.len()
            || library
                .functions
                .iter()
                .any(|function| functions.get(&function.id) != Some(function))
        {
            return Err(failure(
                PackageErrorKind::Contract,
                "nodes.json does not exactly match module section contracts",
            ));
        }
        for path in retained.keys() {
            if ["index.json", "manifest.json", "nodes.json"].contains(&path.as_str())
                || path == &manifest.license
                || modules.contains_key(path)
            {
                continue;
            }
            if !path.starts_with("docs/") && !path.starts_with("resources/") {
                return Err(failure(
                    PackageErrorKind::Path,
                    "unrecognized package file role",
                ));
            }
            if path.ends_with(".wasm") {
                return Err(failure(
                    PackageErrorKind::Path,
                    "WASM must be a declared code module",
                ));
            }
        }
        let mut hash = Sha256::new();
        hash.update(b"cell.function-package.v1\0");
        hash.update(&canonical_index);
        let digest = format!("sha256:{:x}", hash.finalize());
        Ok(Self {
            files: retained,
            manifest,
            library,
            modules,
            index,
            digest,
        })
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }
    pub fn library(&self) -> &LibrarySpec {
        &self.library
    }
    pub fn modules(&self) -> &BTreeMap<String, ValidatedModule> {
        &self.modules
    }
    /// Resolve only from the verified module entry. Package catalog order is
    /// independent of dispatch order, and a reference alone grants no access.
    pub fn callable_ref(&self, function_id: &str) -> Option<ExactCallableRef> {
        let (module, entry) = self
            .modules
            .values()
            .find_map(|module| module.entry(function_id).map(|entry| (module, entry)))?;
        Some(ExactCallableRef {
            identity: CallableIdentity {
                library: self.library.identity(),
                function_id: entry.function_id.clone(),
                contract_version: entry.contract_version.clone(),
                contract_digest: entry.contract_digest.clone(),
            },
            implementation: ImplementationRef::Wasm {
                package_digest: self.digest.clone(),
                module_digest: module.digest().into(),
                entry_key: entry.entry_key,
                abi_version: module.section().abi_version,
                profile: module.section().profile.clone(),
            },
        })
    }
    pub fn files(&self) -> &BTreeMap<String, Arc<[u8]>> {
        &self.files
    }
    pub fn index(&self) -> &PackageIndex {
        &self.index
    }
}

pub fn validate_path(path: &str) -> Result<(), PackageError> {
    if path.is_empty()
        || path.len() > 240
        || path.split('/').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || !part.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
                })
        })
    {
        return Err(failure(
            PackageErrorKind::Path,
            format!("invalid package path {path:?}"),
        ));
    }
    Ok(())
}
pub(crate) fn path_limit(path: &str) -> usize {
    if path == "index.json" {
        MAX_INDEX_BYTES
    } else if path == "nodes.json" {
        MAX_NODES_BYTES
    } else if path.ends_with(".wasm") {
        MAX_MODULE_BYTES
    } else {
        MAX_PACKAGE_BYTES
    }
}
pub(crate) fn canonical<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, PackageError> {
    serde_json_canonicalizer::to_vec(value)
        .map_err(|error| failure(PackageErrorKind::Malformed, error.to_string()))
}
pub(crate) fn same_library_header(left: &LibrarySpec, right: &LibrarySpec) -> bool {
    left.schema_id == right.schema_id
        && left.schema_version == right.schema_version
        && left.identity() == right.identity()
        && left.name == right.name
        && left.description == right.description
        && blueprint_definition::library_type_tables_equivalent(&left.types, &right.types)
}
fn reject_nested_archive(path: &str, bytes: &[u8]) -> Result<(), PackageError> {
    if [".zip", ".gz", ".tgz", ".tar", ".7z", ".rar", ".bz2", ".xz"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
        || bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"\x1f\x8b")
        || bytes.starts_with(b"7z\xbc\xaf\x27\x1c")
        || bytes.starts_with(b"Rar!")
    {
        return Err(failure(
            PackageErrorKind::Path,
            "nested archives are not supported package resources",
        ));
    }
    Ok(())
}

#[path = "package/zip.rs"]
mod archive;
pub use archive::{read_zip, write_zip};
