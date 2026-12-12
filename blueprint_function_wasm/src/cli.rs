//! Small native pack/inspect CLI. Filesystem access is confined to this adapter.
use crate::pack::{pack_library, seal_module};
use crate::package::{
    MAX_PACKAGE_BYTES, MAX_PACKAGE_FILES, PackageError, PackageErrorKind, PackageFile,
    ValidatedPackage, read_zip, validate_path, write_zip,
};
use crate::profile::{MAX_MODULE_BYTES, ValidatedModule};
use crate::unified_v2::{
    MAX_NODE_V2_MANIFEST_BYTES, MAX_NODE_V2_MODULE_BYTES, NODE_V2_SECTION_NAME,
    ValidatedNodeV2Module, seal_node_v2_module,
};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

fn io(error: impl std::fmt::Display) -> PackageError {
    PackageError::new(PackageErrorKind::Io, error.to_string())
}
fn usage() -> PackageError {
    PackageError::new(
        PackageErrorKind::Malformed,
        "usage: cell-function-pack seal INPUT.wasm OUTPUT.wasm | seal-object INPUT.wasm API.json OUTPUT.wasm | seal-node INPUT.wasm MANIFEST.json OUTPUT.wasm | pack OUTPUT.cellfn --license license.txt=SOURCE --module code/name.wasm=SOURCE [--module ...] [--file docs/name.txt=SOURCE] | pack-dir OUTPUT_DIR <same options> | inspect PATH",
    )
}
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, PackageError> {
    let metadata = fs::symlink_metadata(path).map_err(io)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(PackageError::new(
            PackageErrorKind::Path,
            "input must be a regular non-symlink file",
        ));
    }
    if metadata.len() > limit as u64 {
        return Err(PackageError::new(
            PackageErrorKind::Budget,
            "input file exceeds byte budget",
        ));
    }
    let file = fs::File::open(path).map_err(io)?;
    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(64 * 1024));
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > limit || bytes.len() as u64 != metadata.len() {
        return Err(PackageError::new(
            PackageErrorKind::Budget,
            "input changed or exceeded budget while reading",
        ));
    }
    Ok(bytes)
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), PackageError> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io)?;
    file.write_all(bytes).map_err(io)?;
    file.sync_all().map_err(io)
}

pub fn read_package_directory(root: &Path) -> Result<ValidatedPackage, PackageError> {
    let metadata = fs::symlink_metadata(root).map_err(io)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(PackageError::new(
            PackageErrorKind::Path,
            "package root must be a non-symlink directory",
        ));
    }
    let mut pending = vec![PathBuf::new()];
    let mut files = Vec::new();
    let mut total = 0usize;
    let mut directory_count = 0usize;
    // Charge discovery, not only traversal: one wide directory must never
    // accumulate an unbounded pending queue before the next pop checks limits.
    let mut discovered_directories = 1usize;
    while let Some(directory) = pending.pop() {
        directory_count += 1;
        if directory_count > MAX_PACKAGE_FILES {
            return Err(PackageError::new(
                PackageErrorKind::Budget,
                "too many package directories",
            ));
        }
        for entry in fs::read_dir(root.join(&directory)).map_err(io)? {
            let entry = entry.map_err(io)?;
            let relative = directory.join(entry.file_name());
            let path = relative
                .to_str()
                .ok_or_else(|| {
                    PackageError::new(PackageErrorKind::Path, "package filename is not UTF-8")
                })?
                .replace(std::path::MAIN_SEPARATOR, "/");
            validate_path(&path)?;
            let kind = entry.file_type().map_err(io)?;
            if kind.is_symlink() {
                return Err(PackageError::new(
                    PackageErrorKind::Path,
                    "package symlinks are forbidden",
                ));
            }
            if kind.is_dir() {
                discovered_directories = discovered_directories
                    .checked_add(1)
                    .filter(|count| *count <= MAX_PACKAGE_FILES)
                    .ok_or_else(|| {
                        PackageError::new(
                            PackageErrorKind::Budget,
                            "too many package directories while discovering entries",
                        )
                    })?;
                pending.push(relative);
                continue;
            }
            if !kind.is_file() {
                return Err(PackageError::new(
                    PackageErrorKind::Path,
                    "package entry is not a regular file",
                ));
            }
            if files.len() >= MAX_PACKAGE_FILES {
                return Err(PackageError::new(
                    PackageErrorKind::Budget,
                    "too many package files",
                ));
            }
            let bytes = read_bounded(
                &entry.path(),
                crate::package::path_limit(&path).min(MAX_PACKAGE_BYTES - total),
            )?;
            total += bytes.len();
            files.push(PackageFile::new(path, bytes));
        }
    }
    ValidatedPackage::validate(files)
}

pub fn write_package_directory(
    package: &ValidatedPackage,
    root: &Path,
) -> Result<(), PackageError> {
    fs::create_dir(root).map_err(io)?;
    for (path, bytes) in package.files() {
        let output = root.join(path);
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        write_new(&output, bytes)?;
    }
    Ok(())
}
fn parse_file(value: &str) -> Result<PackageFile, PackageError> {
    let (path, source) = value.split_once('=').ok_or_else(usage)?;
    validate_path(path)?;
    let bytes = read_bounded(Path::new(source), crate::package::path_limit(path))?;
    Ok(PackageFile::new(path, bytes))
}
fn package_report(package: &ValidatedPackage) -> String {
    let mut report = format!(
        "package {}\nlibrary {} {}\nfunctions {}\nfiles {}\n",
        package.digest(),
        package.library().id,
        package.library().version,
        package.library().functions.len(),
        package.files().len()
    );
    for (path, module) in package.modules() {
        report.push_str(&format!("module {path} {}\n", module.digest()));
        if let Some(api) = module
            .object_module()
            .and_then(ValidatedNodeV2Module::object_api)
        {
            let section = module.section();
            report.push_str(&format!(
                "object {} {} ABI {}\n",
                api.key, section.profile, section.abi_version
            ));
            for entry in &section.entries {
                report.push_str(&format!(
                    "entry {} {}\n",
                    entry.entry_key, entry.function_id
                ));
            }
        }
    }
    report
}

fn node_report(module: &ValidatedNodeV2Module) -> String {
    let mut report = serde_json::json!({"digest": module.digest(), "manifest": module.manifest()});
    if let Some(api) = module.object_api() {
        report["object"] = serde_json::json!(api);
    }
    format!("{report}\n")
}

fn inspect_module(bytes: Arc<[u8]>) -> Result<String, PackageError> {
    if bytes.len() > MAX_MODULE_BYTES.max(MAX_NODE_V2_MODULE_BYTES) {
        return Err(PackageError::new(
            PackageErrorKind::Budget,
            "module exceeds byte budget",
        ));
    }
    // Select the contract by its section. Never retry a rejected module under another ABI.
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let payload = payload.map_err(crate::profile::ModuleError::from)?;
        if let wasmparser::Payload::CustomSection(section) = payload
            && section.name() == NODE_V2_SECTION_NAME
        {
            return Ok(node_report(&ValidatedNodeV2Module::validate(
                bytes.clone(),
            )?));
        }
    }
    let module = ValidatedModule::validate(bytes)?;
    Ok(format!(
        "module {}\nlibrary {} {}\nfunctions {}\n",
        module.digest(),
        module.section().library.id,
        module.section().library.version,
        module.section().library.functions.len()
    ))
}

pub fn run(args: impl IntoIterator<Item = String>) -> Result<String, PackageError> {
    let args: Vec<_> = args.into_iter().collect();
    match args.first().map(String::as_str) {
        Some("seal") if args.len() == 3 => {
            let bytes = read_bounded(Path::new(&args[1]), MAX_MODULE_BYTES)?;
            let module = seal_module(&bytes)?;
            write_new(Path::new(&args[2]), module.bytes())?;
            Ok(format!(
                "module {}\nfunctions {}\n",
                module.digest(),
                module.section().library.functions.len()
            ))
        }
        Some("seal-node" | "seal-object") if args.len() == 4 => {
            let bytes = read_bounded(Path::new(&args[1]), MAX_NODE_V2_MODULE_BYTES)?;
            let json = read_bounded(Path::new(&args[2]), MAX_NODE_V2_MANIFEST_BYTES)?;
            let module = if args[0] == "seal-object" {
                let api = serde_json::from_slice(&json)
                    .map_err(|e| PackageError::new(PackageErrorKind::Contract, e.to_string()))?;
                crate::unified_v2::seal_object_module(&bytes, &api)?
            } else {
                let manifest = serde_json::from_slice(&json)
                    .map_err(|e| PackageError::new(PackageErrorKind::Contract, e.to_string()))?;
                seal_node_v2_module(&bytes, &manifest)?
            };
            write_new(Path::new(&args[3]), module.bytes())?;
            Ok(node_report(&module))
        }
        Some("inspect") if args.len() == 2 => {
            let path = Path::new(&args[1]);
            if path.is_dir() {
                return Ok(package_report(&read_package_directory(path)?));
            }
            let bytes = read_bounded(path, MAX_PACKAGE_BYTES + 256 * 1024)?;
            if bytes.starts_with(b"\0asm") {
                inspect_module(Arc::from(bytes))
            } else {
                Ok(package_report(&read_zip(&bytes)?))
            }
        }
        Some("pack" | "pack-dir") if args.len() >= 6 && args.len() % 2 == 0 => {
            let mut modules = Vec::new();
            let mut license = None;
            let mut files = Vec::new();
            let mut total = 0usize;
            for pair in args[2..].chunks_exact(2) {
                if modules.len() + files.len() + usize::from(license.is_some())
                    >= MAX_PACKAGE_FILES - 3
                {
                    return Err(PackageError::new(
                        PackageErrorKind::Budget,
                        "too many pack inputs",
                    ));
                }
                let file = parse_file(&pair[1])?;
                total = total
                    .checked_add(file.bytes.len())
                    .filter(|sum| *sum <= MAX_PACKAGE_BYTES)
                    .ok_or_else(|| {
                        PackageError::new(PackageErrorKind::Budget, "pack inputs exceed 16 MiB")
                    })?;
                match pair[0].as_str() {
                    "--module" => modules.push(file),
                    "--license" if license.is_none() => license = Some(file),
                    "--file" => files.push(file),
                    _ => return Err(usage()),
                }
            }
            let package = pack_library(modules, license.ok_or_else(usage)?, files)?;
            if args[0] == "pack-dir" {
                write_package_directory(&package, Path::new(&args[1]))?;
            } else {
                write_new(Path::new(&args[1]), &write_zip(&package)?)?;
            }
            Ok(package_report(&package))
        }
        _ => Err(usage()),
    }
}
