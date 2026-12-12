//! One platform-independent allowlist for both Native and Web execution.
use crate::section::{BUFFER_PROFILE, ModuleEntry, ModuleSection, SECTION_NAME};
use crate::unified_v2::{NODE_V2_SECTION_NAME, ValidatedNodeV2Module};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, sync::Arc};
use wasmparser::{
    ExternalKind, FuncType, GlobalType, Operator, Parser, Payload, RefType, TypeRef, ValType,
    Validator, WasmFeatures,
};

pub const MAX_MODULE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_MEMORY_PAGES: u64 = 512;
pub const MAX_TABLE_ELEMENTS: u64 = 4096;
pub const MAX_FUNCTIONS: u32 = 10_000;
pub const MAX_GLOBALS: u32 = 1024;
// Mirror the pinned wasmparser 0.258.3 engine limits before its allocation
// boundaries. These are existing engine admission limits, not broader profile
// feature changes. Params/results are checked by its FuncType reader (1000 each).
const PARSER_MAX_LOCALS: u32 = 50_000;
const PARSER_MAX_SEGMENTS: u32 = 100_000;
const PARSER_MAX_ELEMENT_ITEMS: u32 = 10_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModuleErrorKind {
    Malformed,
    Profile,
    Budget,
    Section,
    Contract,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleError {
    pub kind: ModuleErrorKind,
    pub message: String,
}
impl ModuleError {
    pub fn new(kind: ModuleErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}
impl fmt::Display for ModuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for ModuleError {}
impl From<wasmparser::BinaryReaderError> for ModuleError {
    fn from(error: wasmparser::BinaryReaderError) -> Self {
        Self::new(ModuleErrorKind::Malformed, error.to_string())
    }
}
fn profile(message: impl Into<String>) -> ModuleError {
    ModuleError::new(ModuleErrorKind::Profile, message)
}
fn budget(message: impl Into<String>) -> ModuleError {
    ModuleError::new(ModuleErrorKind::Budget, message)
}

/// Explicit allowlist, starting empty so future parser defaults cannot expand it.
pub fn scalar_features() -> WasmFeatures {
    WasmFeatures::empty()
        | WasmFeatures::FLOATS
        | WasmFeatures::MUTABLE_GLOBAL
        | WasmFeatures::SATURATING_FLOAT_TO_INT
        | WasmFeatures::SIGN_EXTENSION
        | WasmFeatures::MULTI_VALUE
        | WasmFeatures::BULK_MEMORY
        | WasmFeatures::REFERENCE_TYPES
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

/// The constructor is the only admission path. Metadata and executable bytes
/// remain immutable and refer to the exact same raw module digest.
#[derive(Clone, Debug)]
pub struct ValidatedModule {
    bytes: Arc<[u8]>,
    digest: String,
    section: ModuleSection,
    object: Option<Arc<ValidatedNodeV2Module>>,
}
impl ValidatedModule {
    pub fn validate(bytes: Arc<[u8]>) -> Result<Self, ModuleError> {
        if bytes.len() > MAX_MODULE_BYTES {
            return Err(budget("module exceeds 8 MiB"));
        }
        // Select the object or v1 validator once. Never retry another ABI on error.
        let mut predecoded_section: Option<ModuleSection> = None;
        let mut node_v2 = false;
        let mut custom_bytes = 0usize;
        for payload in Parser::new(0).parse_all(&bytes) {
            let Ok(payload) = payload else {
                // Defer malformed/feature errors to the authoritative validator
                // so budget checks on earlier sections keep exact error priority.
                break;
            };
            if let Payload::CustomSection(custom) = payload {
                if custom.name().len() > 256 {
                    return Err(budget("custom section name exceeds 256 bytes"));
                }
                custom_bytes = custom_bytes.saturating_add(custom.data().len());
                if custom_bytes > 2 * 1024 * 1024 {
                    return Err(budget("custom sections exceed 2 MiB"));
                }
                if custom.name() == NODE_V2_SECTION_NAME {
                    node_v2 = true;
                } else if custom.name() == SECTION_NAME {
                    if predecoded_section.is_some() {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "duplicate callable section",
                        ));
                    }
                    predecoded_section = Some(ModuleSection::decode(custom.data())?);
                }
            }
        }
        if node_v2 {
            let module = ValidatedNodeV2Module::validate(bytes)?;
            let section = ModuleSection::from_object(&module)?;
            return Ok(Self {
                bytes: module.bytes().clone(),
                digest: module.digest().into(),
                section,
                object: Some(Arc::new(module)),
            });
        }
        let is_sync = predecoded_section
            .as_ref()
            .is_some_and(|section| crate::section::is_sync_number_profile(&section.profile));
        let section = if is_sync {
            crate::sync_policy::validate_profile(&bytes)?
        } else {
            validate_binary(&bytes, predecoded_section)?
        };
        let digest = sha256(&bytes);
        Ok(Self {
            bytes,
            digest,
            section,
            object: None,
        })
    }
    pub fn object_module(&self) -> Option<&ValidatedNodeV2Module> {
        self.object.as_deref()
    }
    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn section(&self) -> &ModuleSection {
        &self.section
    }
    pub fn entry(&self, function_id: &str) -> Option<&ModuleEntry> {
        self.section
            .entries
            .iter()
            .find(|entry| entry.function_id == function_id)
    }
}
pub fn validate_module(bytes: &[u8]) -> Result<ValidatedModule, ModuleError> {
    if bytes.len() > MAX_MODULE_BYTES {
        return Err(budget("module exceeds 8 MiB"));
    }
    ValidatedModule::validate(Arc::from(bytes))
}

fn check_value(ty: ValType) -> Result<(), ModuleError> {
    match ty {
        ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64 => Ok(()),
        ValType::Ref(ty) if ty == RefType::FUNCREF => Ok(()),
        _ => Err(profile(
            "only numeric values and internal funcref are allowed",
        )),
    }
}
fn check_operators(mut reader: wasmparser::OperatorsReader<'_>) -> Result<(), ModuleError> {
    while !reader.eof() {
        match reader.read()? {
            Operator::RefNull { hty } if hty != wasmparser::HeapType::FUNC => {
                return Err(profile("non-function reference instruction"));
            }
            Operator::TypedSelect { ty } => check_value(ty)?,
            _ => {}
        }
    }
    Ok(())
}

fn validate_binary(
    bytes: &[u8],
    mut predecoded_section: Option<ModuleSection>,
) -> Result<ModuleSection, ModuleError> {
    if bytes.len() > MAX_MODULE_BYTES {
        return Err(budget("module exceeds 8 MiB"));
    }
    let mut section = None;
    let mut types: Vec<FuncType> = Vec::new();
    let mut functions: Vec<u32> = Vec::new();
    let mut globals: Vec<GlobalType> = Vec::new();
    let mut memory_count = 0;
    let mut exports = BTreeMap::new();
    let mut custom_bytes = 0usize;
    let mut imports = BTreeMap::new();
    let mut parser = Parser::new(0);
    parser.set_features(scalar_features());
    for payload in parser.parse_all(bytes) {
        match payload? {
            Payload::Version { encoding, .. } => {
                if encoding != wasmparser::Encoding::Module {
                    return Err(profile("only core WASM modules are supported"));
                }
            }
            Payload::TypeSection(reader) => {
                if reader.count() > MAX_FUNCTIONS {
                    return Err(budget("too many function types"));
                }
                // The generic RecGroup reader allocates a vector for an explicit
                // GC rec group before into_iter_err_on_gc_types can reject it.
                // This profile admits only the plain 0x60 function shape, so
                // inspect that tag first and use the bounded FuncType reader.
                let start = usize::try_from(reader.original_position())
                    .map_err(|_| profile("type offset exceeds host range"))?;
                let end = usize::try_from(reader.range().end)
                    .map_err(|_| profile("type offset exceeds host range"))?;
                let mut binary = wasmparser::BinaryReader::new_features(
                    bytes
                        .get(start..end)
                        .ok_or_else(|| profile("invalid type section range"))?,
                    reader.original_position(),
                    scalar_features(),
                );
                for _ in 0..reader.count() {
                    if binary.read_u8()? != 0x60 {
                        return Err(profile("GC/recursive/subtype declarations are forbidden"));
                    }
                    let ty: FuncType = binary.read()?;
                    for value in ty.params().iter().chain(ty.results()) {
                        check_value(*value)?;
                    }
                    types.push(ty);
                }
                if !binary.eof() {
                    return Err(profile("trailing bytes in type section"));
                }
            }
            Payload::ImportSection(reader) => {
                if reader.count() > 8 {
                    return Err(profile("guest imports exceed buffer ABI count"));
                }
                for import in reader.into_imports() {
                    let import = import?;
                    if imports.len() >= 8 || import.name.len() > 64 {
                        return Err(profile("buffer import count/name budget"));
                    }
                    let TypeRef::Func(index) = import.ty else {
                        return Err(profile("only buffer function imports allowed"));
                    };
                    if import.module != BUFFER_PROFILE
                        || imports.insert(import.name.to_owned(), index).is_some()
                    {
                        return Err(profile("foreign or duplicate buffer import"));
                    }
                    functions.push(index);
                }
            }
            Payload::FunctionSection(reader) => {
                if (reader.count() as usize).saturating_add(functions.len())
                    > MAX_FUNCTIONS as usize
                {
                    return Err(budget("too many functions"));
                }
                for function in reader {
                    functions.push(function?);
                }
            }
            Payload::MemorySection(reader) => {
                if reader.count() != 1 {
                    return Err(profile("exactly one defined memory required"));
                }
                for memory in reader {
                    let memory = memory?;
                    memory_count += 1;
                    if memory.memory64
                        || memory.shared
                        || memory.page_size_log2.is_some()
                        || memory.maximum.is_none_or(|max| max > MAX_MEMORY_PAGES)
                        || memory.initial > MAX_MEMORY_PAGES
                    {
                        return Err(profile(
                            "memory must be unshared memory32 with maximum at most 512 standard pages",
                        ));
                    }
                }
            }
            Payload::TableSection(reader) => {
                if reader.count() > 1 {
                    return Err(profile("at most one table allowed"));
                }
                for table in reader {
                    let table = table?;
                    let ty = table.ty;
                    if ty.table64
                        || ty.shared
                        || ty.element_type != RefType::FUNCREF
                        || ty.maximum.is_none_or(|max| max > MAX_TABLE_ELEMENTS)
                        || ty.initial > MAX_TABLE_ELEMENTS
                    {
                        return Err(profile("table must be bounded unshared funcref table32"));
                    }
                    if let wasmparser::TableInit::Expr(expr) = table.init {
                        check_operators(expr.get_operators_reader())?;
                    }
                }
            }
            Payload::GlobalSection(reader) => {
                if reader.count() > MAX_GLOBALS {
                    return Err(budget("too many globals"));
                }
                for global in reader {
                    let global = global?;
                    check_value(global.ty.content_type)?;
                    if global.ty.shared {
                        return Err(profile("shared globals are forbidden"));
                    }
                    check_operators(global.init_expr.get_operators_reader())?;
                    globals.push(global.ty);
                }
            }
            Payload::ExportSection(reader) => {
                if reader.count() > 6 {
                    return Err(profile("extra exports are forbidden"));
                }
                for export in reader {
                    let export = export?;
                    if export.name.len() > 64 {
                        return Err(budget("export name exceeds 64 bytes"));
                    }
                    if exports
                        .insert(export.name.to_owned(), (export.kind, export.index))
                        .is_some()
                    {
                        return Err(profile("duplicate export name"));
                    }
                }
            }
            Payload::StartSection { .. } => return Err(profile("start section is forbidden")),
            Payload::ElementSection(reader) => {
                if reader.count() > PARSER_MAX_SEGMENTS {
                    return Err(budget("element segments exceed pinned parser limit"));
                }
                for element in reader {
                    let element = element?;
                    let count = match &element.items {
                        wasmparser::ElementItems::Functions(items) => items.count(),
                        wasmparser::ElementItems::Expressions(_, items) => items.count(),
                    };
                    if count > PARSER_MAX_ELEMENT_ITEMS {
                        return Err(budget("element items exceed pinned parser limit"));
                    }
                    if let wasmparser::ElementKind::Active { offset_expr, .. } = element.kind {
                        check_operators(offset_expr.get_operators_reader())?;
                    }
                    if let wasmparser::ElementItems::Expressions(ty, expressions) = element.items {
                        if ty != RefType::FUNCREF {
                            return Err(profile("table elements must be funcref"));
                        }
                        for expr in expressions {
                            check_operators(expr?.get_operators_reader())?;
                        }
                    }
                }
            }
            Payload::CodeSectionStart { count, .. } => {
                if count > MAX_FUNCTIONS {
                    return Err(budget("too many function bodies"));
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut locals = 0u32;
                for local in body.get_locals_reader()? {
                    let (count, ty) = local?;
                    locals = locals
                        .checked_add(count)
                        .filter(|count| *count <= PARSER_MAX_LOCALS)
                        .ok_or_else(|| budget("function locals exceed pinned parser limit"))?;
                    check_value(ty)?;
                }
                check_operators(body.get_operators_reader()?)?;
            }
            Payload::DataSection(reader) => {
                if reader.count() > PARSER_MAX_SEGMENTS {
                    return Err(budget("data segments exceed pinned parser limit"));
                }
                // Data readers borrow slices; the validator checks their exact
                // lengths, offsets and count without expanding segment payloads.
            }
            Payload::DataCountSection { count, .. } => {
                if count > PARSER_MAX_SEGMENTS {
                    return Err(budget("data count exceeds pinned parser limit"));
                }
            }
            Payload::End(_) => {}
            Payload::CustomSection(custom) => {
                if custom.name().len() > 256 {
                    return Err(budget("custom section name exceeds 256 bytes"));
                }
                custom_bytes = custom_bytes.saturating_add(custom.data().len());
                if custom_bytes > 2 * 1024 * 1024 {
                    return Err(budget("custom sections exceed 2 MiB"));
                }
                if custom.name() == SECTION_NAME {
                    if section.is_some() {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "duplicate callable section",
                        ));
                    }
                    section = Some(match predecoded_section.take() {
                        Some(decoded) => decoded,
                        None => ModuleSection::decode(custom.data())?,
                    });
                } else if custom.name().starts_with("cell.") {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Section,
                        "unknown or unsealed Cell custom section",
                    ));
                }
            }
            _ => return Err(profile("section is outside scalar profile")),
        }
    }
    // Structural/profile validation also checks every instruction proposal and
    // disabled reference type, including contexts not named by the manual scan.
    Validator::new_with_features(scalar_features())
        .validate_all(bytes)
        .map_err(|error| profile(error.to_string()))?;
    if memory_count != 1 {
        return Err(profile("defined memory is absent"));
    }
    let section = section
        .ok_or_else(|| ModuleError::new(ModuleErrorKind::Section, "callable section is absent"))?;
    let buffer = section.profile == BUFFER_PROFILE;
    let host_task = section.profile.as_str() == crate::section::HOST_TASK_PROFILE;
    if buffer {
        if imports.len() != BUFFER_IMPORTS.len() {
            return Err(profile("buffer profile requires exactly eight imports"));
        }
        for (name, count) in BUFFER_IMPORTS {
            let ty = imports
                .get(name)
                .and_then(|index| types.get(*index as usize))
                .ok_or_else(|| profile(format!("missing buffer import {name}")))?;
            if ty.params() != vec![ValType::I32; count] || ty.results() != [ValType::I32] {
                return Err(profile(format!("invalid buffer import signature {name}")));
            }
        }
    } else if !imports.is_empty() {
        return Err(profile("guest imports are forbidden"));
    }
    for (name, (kind, index)) in &exports {
        match name.as_str() {
            "memory" if *kind == ExternalKind::Memory && *index == 0 => {}
            "cell_abi_version" | "cell_alloc" | "cell_invoke" | "cell_host_step"
                if !buffer
                    && *kind == ExternalKind::Func
                    && (name != "cell_invoke" || !host_task)
                    && (name != "cell_host_step" || host_task) =>
            {
                let ty = functions
                    .get(*index as usize)
                    .and_then(|index| types.get(*index as usize))
                    .ok_or_else(|| profile("ABI function type missing"))?;
                let count = match name.as_str() {
                    "cell_abi_version" => 0,
                    "cell_alloc" => 1,
                    "cell_host_step" => 6,
                    _ => 4,
                };
                if ty.params().len() != count
                    || ty.params().iter().any(|ty| *ty != ValType::I32)
                    || ty.results() != [ValType::I32]
                {
                    return Err(profile(format!("invalid ABI signature for {name}")));
                }
            }
            "cell_buffer_abi_version" | "cell_buffer_invoke"
                if buffer && *kind == ExternalKind::Func =>
            {
                let ty = functions
                    .get(*index as usize)
                    .and_then(|index| types.get(*index as usize))
                    .ok_or_else(|| profile("buffer ABI function type missing"))?;
                let count = usize::from(name == "cell_buffer_invoke");
                if ty.params() != vec![ValType::I32; count] || ty.results() != [ValType::I32] {
                    return Err(profile(format!("invalid buffer ABI signature for {name}")));
                }
            }
            "__data_end" | "__heap_base" if *kind == ExternalKind::Global => {
                let global = globals
                    .get(*index as usize)
                    .ok_or_else(|| profile("exported global missing"))?;
                if global.content_type != ValType::I32 || global.mutable || global.shared {
                    return Err(profile("linker globals must be immutable i32"));
                }
            }
            _ => return Err(profile(format!("unexpected export {name}"))),
        }
    }
    let required: &[&str] = if buffer {
        &["memory", "cell_buffer_abi_version", "cell_buffer_invoke"]
    } else if host_task {
        &["memory", "cell_abi_version", "cell_alloc", "cell_host_step"]
    } else {
        &["memory", "cell_abi_version", "cell_alloc", "cell_invoke"]
    };
    for required in required {
        if !exports.contains_key(*required) {
            return Err(profile(format!("missing export {required}")));
        }
    }
    Ok(section)
}

/// Exact function imports for the independent bounded buffer transport profile.
pub const BUFFER_IMPORTS: [(&str, usize); 8] = [
    ("control_len", 0),
    ("control_read", 2),
    ("input_len", 1),
    ("input_read", 4),
    ("output_create", 1),
    ("output_write", 3),
    ("output_seal", 1),
    ("complete", 3),
];
