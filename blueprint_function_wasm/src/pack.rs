//! Static SDK record sealing and deterministic package construction.
//! This module never loads an engine and never invokes guest exports.
use crate::package::{
    PackageError, PackageErrorKind, PackageFile, PackageIndex, PackageIndexFile, PackageManifest,
    PackageModule, ValidatedPackage, canonical, same_library_header,
};
use crate::profile::{MAX_MODULE_BYTES, ModuleError, ModuleErrorKind, ValidatedModule, sha256};
use crate::section::{ModuleEntry, ModuleSection, PROFILE, SECTION_NAME};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};
use wasm_encoder::{CustomSection, Module, RawSection};
use wasmparser::{Parser, Payload};

/// Replace exactly one SDK raw record with canonical final metadata. The sole
/// decoder lives in the SDK, where actual Rust type aliases resolve in consts.
pub fn seal_module(bytes: &[u8]) -> Result<ValidatedModule, ModuleError> {
    if bytes.len() > MAX_MODULE_BYTES {
        return Err(ModuleError::new(
            ModuleErrorKind::Budget,
            "raw module exceeds 8 MiB",
        ));
    }
    let mut raw = None;
    let mut raw_profile = PROFILE;
    let mut already_sealed = false;
    let mut module = Module::new();
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload?;
        if let Payload::Version { encoding, .. } = &payload {
            if *encoding != wasmparser::Encoding::Module {
                return Err(ModuleError::new(
                    ModuleErrorKind::Profile,
                    "SDK must produce core WASM",
                ));
            }
        }
        if let Payload::CustomSection(section) = &payload {
            if section.name() == cell_blueprint_function::animator_host::RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::animator_host::decode_raw_library(section.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?,
                );
                raw_profile = crate::section::ANIMATOR_TASK_PROFILE;
                continue;
            }
            if section.name() == cell_blueprint_function::public_number_host::RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records are forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::public_number_host::decode_raw_library(section.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?,
                );
                raw_profile = crate::section::PUBLIC_NUMBER_TASK_PROFILE;
                continue;
            }
            if section.name() == cell_blueprint_function::host_task::RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records are forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::host_task::decode_raw_library(section.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?,
                );
                raw_profile = crate::section::HOST_TASK_PROFILE;
                continue;
            }
            if section.name() == cell_blueprint_function::typed::raw::RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records are forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::typed::raw::decode_raw_library(section.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?,
                );
                raw_profile = crate::section::TYPED_PROFILE;
                continue;
            }
            if section.name() == cell_blueprint_function::guest::BUFFER_RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records are forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::guest::decode_buffer_raw_library(section.data())
                        .map_err(|error| {
                            ModuleError::new(ModuleErrorKind::Section, error.to_string())
                        })?,
                );
                raw_profile = crate::section::BUFFER_PROFILE;
                continue;
            }
            if section.name() == cell_blueprint_function::guest::RAW_SECTION_NAME {
                if raw.is_some() {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "multiple SDK raw records are forbidden",
                    ));
                }
                raw = Some(
                    cell_blueprint_function::guest::decode_raw_library(section.data()).map_err(
                        |error| ModuleError::new(ModuleErrorKind::Section, error.to_string()),
                    )?,
                );
                continue;
            }
            if section.name() == SECTION_NAME {
                if already_sealed {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "duplicate final callable section",
                    ));
                }
                already_sealed = true;
            } else if section.name().starts_with("cell.") {
                return Err(ModuleError::new(
                    ModuleErrorKind::Section,
                    "unknown Cell custom section",
                ));
            }
        }
        if let Some((id, range)) = payload.as_section() {
            let start = usize::try_from(range.start).map_err(|_| {
                ModuleError::new(
                    ModuleErrorKind::Malformed,
                    "section offset exceeds host range",
                )
            })?;
            let end = usize::try_from(range.end).map_err(|_| {
                ModuleError::new(
                    ModuleErrorKind::Malformed,
                    "section offset exceeds host range",
                )
            })?;
            module.section(&RawSection {
                id,
                data: bytes.get(start..end).ok_or_else(|| {
                    ModuleError::new(ModuleErrorKind::Malformed, "section outside module")
                })?,
            });
        }
    }
    if already_sealed {
        if raw.is_some() {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "raw and final sections cannot coexist",
            ));
        }
        return ValidatedModule::validate(Arc::from(bytes));
    }
    let raw = raw.ok_or_else(|| {
        ModuleError::new(
            ModuleErrorKind::Section,
            "SDK static library record is absent",
        )
    })?;
    let entries = raw
        .entries
        .iter()
        .map(|entry| {
            let function = raw
                .library
                .functions
                .iter()
                .find(|function| function.id == entry.function_id)
                .ok_or_else(|| {
                    ModuleError::new(ModuleErrorKind::Contract, "raw entry has no function")
                })?;
            Ok(ModuleEntry {
                function_id: entry.function_id.clone(),
                contract_version: function.version.clone(),
                contract_digest: cell_blueprint_function::contract_digest(
                    &raw.library,
                    &function.id,
                )
                .map_err(|error| ModuleError::new(ModuleErrorKind::Contract, error.to_string()))?,
                entry_key: entry.entry_key,
            })
        })
        .collect::<Result<Vec<_>, ModuleError>>()?;
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: raw_profile.into(),
        library: raw.library,
        entries,
    };
    let canonical = section.canonical_bytes()?;
    module.section(&CustomSection {
        name: Cow::Borrowed(SECTION_NAME),
        data: Cow::Borrowed(&canonical),
    });
    ValidatedModule::validate(Arc::from(module.finish()))
}

/// File paths are package-relative. Modules may be SDK raw outputs or already
/// sealed WASM; the resulting nodes.json is derived only from their sections.
pub fn pack_library(
    modules: Vec<PackageFile>,
    license: PackageFile,
    static_files: Vec<PackageFile>,
) -> Result<ValidatedPackage, PackageError> {
    if modules
        .len()
        .saturating_add(static_files.len())
        .saturating_add(4)
        > crate::package::MAX_PACKAGE_FILES
    {
        return Err(PackageError::new(
            PackageErrorKind::Budget,
            "pack input file count exceeds package limit",
        ));
    }
    let mut input_bytes = 0usize;
    for file in modules
        .iter()
        .chain(&static_files)
        .chain(std::iter::once(&license))
    {
        crate::package::validate_path(&file.path)?;
        input_bytes = input_bytes
            .checked_add(file.bytes.len())
            .filter(|bytes| *bytes <= crate::package::MAX_PACKAGE_BYTES)
            .ok_or_else(|| {
                PackageError::new(
                    PackageErrorKind::Budget,
                    "pack input bytes exceed package limit",
                )
            })?;
        if file.bytes.len() > crate::package::path_limit(&file.path) {
            return Err(PackageError::new(
                PackageErrorKind::Budget,
                "pack file exceeds its role budget",
            ));
        }
    }
    if modules.is_empty() {
        return Err(PackageError::new(
            PackageErrorKind::Contract,
            "at least one module is required",
        ));
    }
    let mut files = BTreeMap::<String, Arc<[u8]>>::new();
    let mut declarations = Vec::new();
    let mut library = None;
    let mut functions = BTreeMap::new();
    for source in modules {
        crate::package::validate_path(&source.path)?;
        if !source.path.starts_with("code/") || !source.path.ends_with(".wasm") {
            return Err(PackageError::new(
                PackageErrorKind::Path,
                "module must have code/*.wasm path",
            ));
        }
        let module = seal_module(&source.bytes)?;
        if let Some(previous) = &library {
            if !same_library_header(previous, &module.section().library) {
                return Err(PackageError::new(
                    PackageErrorKind::Contract,
                    "module library headers differ",
                ));
            }
        } else {
            let mut header = module.section().library.clone();
            header.functions.clear();
            library = Some(header);
        }
        for function in &module.section().library.functions {
            if functions
                .insert(function.id.clone(), function.clone())
                .is_some()
            {
                return Err(PackageError::new(
                    PackageErrorKind::Contract,
                    "duplicate function across modules",
                ));
            }
        }
        declarations.push(PackageModule {
            path: source.path.clone(),
            abi_version: 1,
            profile: module.section().profile.clone(),
        });
        if files.insert(source.path, module.bytes().clone()).is_some() {
            return Err(PackageError::new(
                PackageErrorKind::Path,
                "duplicate module path",
            ));
        }
    }
    let mut library = library.unwrap();
    library.functions = functions.into_values().collect();
    declarations.sort_by(|left, right| left.path.cmp(&right.path));
    let manifest = PackageManifest {
        schema_id: "cell.blueprint_function_package".into(),
        schema_version: 1,
        library: library.identity(),
        nodes: "nodes.json".into(),
        license: license.path.clone(),
        modules: declarations,
    };
    files.insert("manifest.json".into(), Arc::from(canonical(&manifest)?));
    files.insert("nodes.json".into(), Arc::from(canonical(&library)?));
    for file in std::iter::once(license).chain(static_files) {
        crate::package::validate_path(&file.path)?;
        if files.insert(file.path, file.bytes).is_some() {
            return Err(PackageError::new(
                PackageErrorKind::Path,
                "duplicate/reserved static file path",
            ));
        }
    }
    if files.contains_key("index.json") {
        return Err(PackageError::new(
            PackageErrorKind::Path,
            "index.json is generated by the packer",
        ));
    }
    let index = PackageIndex {
        schema_version: 1,
        files: files
            .iter()
            .map(|(path, bytes)| PackageIndexFile {
                path: path.clone(),
                length: bytes.len() as u64,
                sha256: sha256(bytes),
            })
            .collect(),
    };
    files.insert("index.json".into(), Arc::from(canonical(&index)?));
    ValidatedPackage::validate(
        files
            .into_iter()
            .map(|(path, bytes)| PackageFile { path, bytes }),
    )
}
