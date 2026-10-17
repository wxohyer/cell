//! Formally sealed, host-free Number Function policy. No execution or author state.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, fmt};
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, ImportSection,
    Instruction as I, Module, TypeSection,
};
use wasmparser::{Encoding, ExternalKind, Operator as O, Parser, Payload, ValType};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub const MAX_DERIVED_BYTES: usize = 256 * 1024;
pub const MAX_OPERATORS: usize = 4096;
pub const MAX_FUNCTIONS: usize = 16;
pub const MAX_TYPES: usize = 16;
pub const MAX_LOCALS: u32 = 64;
pub const MAX_STACK: u32 = 64;
pub const MAX_CONTROL: u32 = 32;
pub const MAX_BRANCH_TARGETS: u32 = 64;
pub const MAX_EXECUTION_UNITS: u32 = 1_000_000;
pub const MAX_INIT_UNITS: u32 = 500_000;
pub const MAX_OUTPUT_BYTES: u32 = 8192;
pub const OUTPUT_BYTES: u32 = 8;
pub const POLICY_ID: &str = "cell.sync-number.closed.v1";
pub const TRANSFORM_ID: &str = "charge-prefix.v1";

#[derive(Debug, Clone)]
pub struct PolicyError(pub String);
impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for PolicyError {}
impl From<wasmparser::BinaryReaderError> for PolicyError {
    fn from(error: wasmparser::BinaryReaderError) -> Self {
        Self(format!("Core decode/validation: {error}"))
    }
}
pub type Result<T> = std::result::Result<T, PolicyError>;
fn reject(message: &str) -> PolicyError {
    PolicyError(message.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncBudget {
    pub initialization_units: u32,
    pub execution_units: u32,
}
impl Default for SyncBudget {
    fn default() -> Self {
        Self {
            initialization_units: MAX_INIT_UNITS,
            execution_units: 1000,
        }
    }
}
impl SyncBudget {
    fn check(self) -> Result<()> {
        if self.initialization_units > MAX_INIT_UNITS || self.execution_units > MAX_EXECUTION_UNITS
        {
            return Err(reject("requested budget exceeds sync Number policy"));
        }
        Ok(())
    }
}

pub fn policy() -> Value {
    json!({"id":POLICY_ID,"transform":TRANSFORM_ID,"source_bytes":MAX_SOURCE_BYTES,"derived_bytes":MAX_DERIVED_BYTES,
        "functions":MAX_FUNCTIONS,"types":MAX_TYPES,"locals":MAX_LOCALS,"operand_stack":MAX_STACK,"control_depth":MAX_CONTROL,
        "operators":MAX_OPERATORS,"branch_table_targets":MAX_BRANCH_TARGETS,"execution_units":MAX_EXECUTION_UNITS,"initialization_units":MAX_INIT_UNITS,
        "output_bytes":8,"output_credit_max_bytes":8192,"entry_units":1,"operator_units":1,"free_operators":["else","end"],
        "vm_instance_entry_steps":1,"vm_scalar_acceptance_steps":1,
        "initialization_units_kind":"inventory-not-instructions",
        "vm_initialization_limit":"min(ExecutionLimits.steps*500000,512000000)",
        "instruction_scope":"original-vm-cumulative-and-current-scheduler-slice",
        "deadline_scope":"original-application-advance-no-renewal",
        "operators_allowed":["unreachable","nop","block","loop","if","else","end","br","br_if","br_table","return","call_acyclic",
        "drop","select","local.get","local.set","local.tee","i32.const","f64.const","i32.eqz","i32.eq","i32.ne","i32.lt_s","i32.le_s","i32.gt_s","i32.ge_s","i32.add","i32.sub","i32.mul",
        "i32.trunc_f64_s","f64.convert_i32_s","f64.eq","f64.ne","f64.lt","f64.le","f64.gt","f64.ge","f64.abs","f64.neg","f64.add","f64.sub","f64.mul","f64.div","f64.min","f64.max"],
        "original_sections":["type","function","export_run_only","code"],"original_imports":0,"derived_import":"cell_sync.charge:()->()"})
}
pub fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}
pub fn is_digest(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
pub fn binding_digest(value: &Value) -> String {
    let mut hash = Sha256::new();
    hash.update(b"cell.sync-number.code-binding.v1\0");
    // Sort recursively even if another workspace caller enables serde_json/preserve_order.
    fn canonical(value: &Value) -> String {
        match value {
            Value::Object(object) => {
                let mut keys: Vec<_> = object.keys().collect();
                keys.sort();
                format!(
                    "{{{}}}",
                    keys.into_iter()
                        .map(|key| format!(
                            "{}:{}",
                            serde_json::to_string(key).expect("JSON key"),
                            canonical(&object[key])
                        ))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
            Value::Array(array) => format!(
                "[{}]",
                array.iter().map(canonical).collect::<Vec<_>>().join(",")
            ),
            _ => serde_json::to_string(value).expect("bounded non-float binding scalar"),
        }
    }
    hash.update(canonical(value));
    format!("sha256:{:x}", hash.finalize())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PolicyMode {
    Number,
    Business,
}
impl PolicyMode {
    fn original_imports(self) -> u32 {
        u32::from(self == Self::Business)
    }
    fn derived_imports(self) -> u32 {
        1 + self.original_imports()
    }
    fn from_profile(profile: &str) -> Self {
        if profile == crate::section::SYNC_NUMBER_ERRORS_PROFILE {
            Self::Business
        } else {
            Self::Number
        }
    }
}
fn policy_for(mode: PolicyMode) -> Value {
    let mut value = policy();
    if mode == PolicyMode::Business {
        value
            .as_object_mut()
            .expect("fixed policy object")
            .remove("derived_import");
        value["id"] = json!("cell.sync-number-errors.closed.v1");
        value["transform"] = json!("charge-prefix-business.v1");
        value["original_sections"] = json!([
            "type",
            "import_business_fail_only",
            "function",
            "export_run_only",
            "code"
        ]);
        value["original_imports"] = json!(1);
        value["original_import"] = json!("cell_sync_business.fail:(i32)->()");
        value["derived_imports"] = json!([
            "cell_sync.charge:()->()",
            "cell_sync_business.fail:(i32)->()"
        ]);
        value["business_index"] = json!("error-code-ascii-sorted-zero-based");
        value["business_message"] = json!("frozen-declaration-description");
        value["business_field"] = Value::Null;
        value["business_instance"] = json!("discard");
    }
    value
}
#[derive(Clone)]
struct Signature {
    params: Vec<ValType>,
    results: Vec<ValType>,
}
struct Body {
    locals: Vec<(u32, ValType)>,
    operators: Vec<I<'static>>,
    calls: Vec<u32>,
}
struct Image {
    types: Vec<Signature>,
    functions: Vec<u32>,
    bodies: Vec<Body>,
    run: u32,
    local_count: u32,
    business_import_type: Option<u32>,
    imports: u32,
}
fn scalar_type(ty: ValType) -> Result<wasm_encoder::ValType> {
    match ty {
        ValType::I32 => Ok(wasm_encoder::ValType::I32),
        ValType::F64 => Ok(wasm_encoder::ValType::F64),
        _ => Err(reject("only i32/f64 internal scalars are allowed")),
    }
}
fn block_type(ty: wasmparser::BlockType) -> Result<wasm_encoder::BlockType> {
    match ty {
        wasmparser::BlockType::Empty => Ok(wasm_encoder::BlockType::Empty),
        wasmparser::BlockType::Type(ty) => Ok(wasm_encoder::BlockType::Result(scalar_type(ty)?)),
        _ => Err(reject("type-indexed blocks are outside sync Number policy")),
    }
}
fn instruction(op: O<'_>) -> Result<I<'static>> {
    Ok(match op {
        O::Unreachable => I::Unreachable,
        O::Nop => I::Nop,
        O::Block { blockty } => I::Block(block_type(blockty)?),
        O::Loop { blockty } => I::Loop(block_type(blockty)?),
        O::If { blockty } => I::If(block_type(blockty)?),
        O::Else => I::Else,
        O::End => I::End,
        O::Br { relative_depth } => I::Br(relative_depth),
        O::BrIf { relative_depth } => I::BrIf(relative_depth),
        O::BrTable { targets } => {
            if targets.len() > MAX_BRANCH_TARGETS {
                return Err(reject("branch table target budget"));
            }
            I::BrTable(
                Cow::Owned(
                    targets
                        .targets()
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                ),
                targets.default(),
            )
        }
        O::Return => I::Return,
        O::Call { function_index } => I::Call(function_index),
        O::Drop => I::Drop,
        O::Select => I::Select,
        O::LocalGet { local_index } => I::LocalGet(local_index),
        O::LocalSet { local_index } => I::LocalSet(local_index),
        O::LocalTee { local_index } => I::LocalTee(local_index),
        O::I32Const { value } => I::I32Const(value),
        O::F64Const { value } => I::F64Const(wasm_encoder::Ieee64::new(value.bits())),
        O::I32Eqz => I::I32Eqz,
        O::I32Eq => I::I32Eq,
        O::I32Ne => I::I32Ne,
        O::I32LtS => I::I32LtS,
        O::I32LeS => I::I32LeS,
        O::I32GtS => I::I32GtS,
        O::I32GeS => I::I32GeS,
        O::I32Add => I::I32Add,
        O::I32Sub => I::I32Sub,
        O::I32Mul => I::I32Mul,
        O::I32TruncF64S => I::I32TruncF64S,
        O::F64ConvertI32S => I::F64ConvertI32S,
        O::F64Eq => I::F64Eq,
        O::F64Ne => I::F64Ne,
        O::F64Lt => I::F64Lt,
        O::F64Le => I::F64Le,
        O::F64Gt => I::F64Gt,
        O::F64Ge => I::F64Ge,
        O::F64Abs => I::F64Abs,
        O::F64Neg => I::F64Neg,
        O::F64Add => I::F64Add,
        O::F64Sub => I::F64Sub,
        O::F64Mul => I::F64Mul,
        O::F64Div => I::F64Div,
        O::F64Min => I::F64Min,
        O::F64Max => I::F64Max,
        _ => {
            return Err(reject(
                "operator is not in the closed sync Number allowlist",
            ));
        }
    })
}
fn charged(op: &I<'_>) -> bool {
    !matches!(op, I::Else | I::End)
}

fn read_function_types(
    bytes: &[u8],
    start: u64,
    end: u64,
    count: u32,
) -> Result<Vec<wasmparser::FuncType>> {
    let start = usize::try_from(start).map_err(|_| reject("type start range"))?;
    let end = usize::try_from(end).map_err(|_| reject("type end range"))?;
    let mut reader = wasmparser::BinaryReader::new(
        bytes.get(start..end).ok_or_else(|| reject("type range"))?,
        start as u64,
    );
    let mut types = Vec::new();
    for _ in 0..count {
        if reader.read_u8()? != 0x60 {
            return Err(reject("recursive/GC/subtype type records are forbidden"));
        }
        types.push(reader.read::<wasmparser::FuncType>()?);
    }
    if !reader.eof() {
        return Err(reject("trailing type data"));
    }
    Ok(types)
}
fn parse_source(bytes: &[u8], mode: PolicyMode) -> Result<Image> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(reject("original module byte budget"));
    }
    let mut image = Image {
        types: vec![],
        functions: vec![],
        bodies: vec![],
        run: 0,
        local_count: 0,
        business_import_type: None,
        imports: 0,
    };
    let mut export_seen = false;
    let mut operator_count = 0;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::Version {
                num: 1,
                encoding: Encoding::Module,
                ..
            } => {}
            Payload::TypeSection(reader) => {
                if reader.count() as usize > MAX_TYPES {
                    return Err(reject("type count budget"));
                }
                for ty in read_function_types(
                    bytes,
                    reader.original_position(),
                    reader.range().end,
                    reader.count(),
                )? {
                    if ty.params().len() > 4 || ty.results().len() > 1 {
                        return Err(reject("internal signature budget"));
                    }
                    for ty in ty.params().iter().chain(ty.results()) {
                        scalar_type(*ty)?;
                    }
                    image.types.push(Signature {
                        params: ty.params().to_vec(),
                        results: ty.results().to_vec(),
                    });
                }
            }
            Payload::ImportSection(reader) => {
                if mode != PolicyMode::Business
                    || reader.count() != 1
                    || image.business_import_type.is_some()
                {
                    return Err(reject(
                        "original imports are closed to the exact business signal profile",
                    ));
                }
                for import in reader.into_imports() {
                    let import = import?;
                    let wasmparser::TypeRef::Func(index) = import.ty else {
                        return Err(reject("business signal must be a function"));
                    };
                    let signature = image
                        .types
                        .get(index as usize)
                        .ok_or_else(|| reject("business signal type index"))?;
                    if import.module != "cell_sync_business"
                        || import.name != "fail"
                        || signature.params != [ValType::I32]
                        || !signature.results.is_empty()
                    {
                        return Err(reject("business signal import/signature differs"));
                    }
                    image.business_import_type = Some(index);
                    image.imports = 1;
                }
            }
            Payload::FunctionSection(reader) => {
                if reader.count() as usize > MAX_FUNCTIONS {
                    return Err(reject("function count budget"));
                }
                for ty in reader {
                    image.functions.push(ty?);
                }
            }
            Payload::ExportSection(reader) => {
                if reader.count() != 1 {
                    return Err(reject("exactly one run export is required"));
                }
                for export in reader {
                    let export = export?;
                    if export.name != "run" || export.kind != ExternalKind::Func {
                        return Err(reject("only run function may be exported"));
                    }
                    image.run = export.index;
                    export_seen = true;
                }
            }
            Payload::CodeSectionStart { count, .. } => {
                if count as usize > MAX_FUNCTIONS {
                    return Err(reject("code count budget"));
                }
            }
            Payload::CodeSectionEntry(body) => {
                if image.bodies.len() >= MAX_FUNCTIONS {
                    return Err(reject("body count budget"));
                }
                let mut locals = vec![];
                let mut total_locals = 0u32;
                let reader = body.get_locals_reader()?;
                if reader.get_count() > MAX_LOCALS {
                    return Err(reject("local group budget"));
                }
                for local in reader {
                    let (count, ty) = local?;
                    total_locals = total_locals
                        .checked_add(count)
                        .filter(|n| *n <= MAX_LOCALS)
                        .ok_or_else(|| reject("local count budget"))?;
                    scalar_type(ty)?;
                    locals.push((count, ty));
                }
                image.local_count += total_locals;
                let mut operators = vec![];
                let mut calls = vec![];
                let mut depth = 1u32;
                let mut reader = body.get_operators_reader()?;
                while !reader.eof() {
                    operator_count += 1;
                    if operator_count > MAX_OPERATORS {
                        return Err(reject("operator count budget"));
                    }
                    let op = instruction(reader.read()?)?;
                    match &op {
                        I::Block(_) | I::Loop(_) | I::If(_) => {
                            depth += 1;
                            if depth > MAX_CONTROL {
                                return Err(reject("control depth budget"));
                            }
                        }
                        I::End => {
                            depth = depth
                                .checked_sub(1)
                                .ok_or_else(|| reject("control shape"))?;
                        }
                        I::Call(target) => calls.push(*target),
                        _ => {}
                    }
                    operators.push(op);
                }
                if depth != 0 {
                    return Err(reject("unterminated body"));
                }
                image.bodies.push(Body {
                    locals,
                    operators,
                    calls,
                });
            }
            Payload::End(_) => {}
            _ => {
                return Err(reject(
                    "section is outside sync Number policy: imports/memory/table/global/start/segments/proposals/custom are closed",
                ));
            }
        }
    }
    if image.imports != mode.original_imports()
        || !export_seen
        || image.functions.is_empty()
        || image.functions.len() != image.bodies.len()
    {
        return Err(reject("function/export inventory differs"));
    }
    for ty in &image.functions {
        if *ty as usize >= image.types.len() {
            return Err(reject("foreign type index"));
        }
    }
    let sig = image
        .functions
        .get(
            image
                .run
                .checked_sub(image.imports)
                .ok_or_else(|| reject("run cannot export business signal"))? as usize,
        )
        .and_then(|ty| image.types.get(*ty as usize))
        .ok_or_else(|| reject("run index"))?;
    if sig.params != [ValType::F64] || sig.results != [ValType::F64] {
        return Err(reject("run must be (f64)->f64"));
    }
    // Every direct call, even in unreachable code, belongs to an acyclic graph.
    fn visit(at: usize, image: &Image, colors: &mut [u8]) -> Result<()> {
        if colors[at] == 1 {
            return Err(reject("recursive direct call graph"));
        }
        if colors[at] == 2 {
            return Ok(());
        }
        colors[at] = 1;
        for target in &image.bodies[at].calls {
            if *target < image.imports {
                continue;
            }
            let target = (*target - image.imports) as usize;
            if target >= image.bodies.len() {
                return Err(reject("foreign call index"));
            }
            visit(target, image, colors)?;
        }
        colors[at] = 2;
        Ok(())
    }
    let mut colors = vec![0; image.functions.len()];
    for at in 0..image.functions.len() {
        visit(at, &image, &mut colors)?;
    }
    validate_core_and_stack(bytes)?;
    Ok(image)
}

fn validate_core_and_stack(bytes: &[u8]) -> Result<()> {
    // Admission above limits inventories before invoking the general Core validator.
    wasmparser::Validator::new().validate_all(bytes)?;
    let mut module = wasmparser::Validator::new();
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload?;
        if let wasmparser::ValidPayload::Func(to_validate, body) = module.payload(&payload)? {
            let mut validator = to_validate.into_validator(Default::default());
            let mut reader = body.get_binary_reader();
            validator.read_locals(&mut reader)?;
            let mut reader = wasmparser::OperatorsReader::new(reader);
            while !reader.eof() {
                let offset = reader.original_position();
                let op = reader.read()?;
                validator.op(offset, &op)?;
                if validator.operand_stack_height() > MAX_STACK
                    || validator.control_stack_height() > MAX_CONTROL
                {
                    return Err(reject("validated operand/control stack budget"));
                }
            }
        }
    }
    Ok(())
}

/// An independent walk of the final bytes, not the encoder's source instruction list.
/// Every guest instruction is preceded by the unique charge call; a label can only
/// enter structured boundaries, so no backward branch can bypass its own charge.
pub fn audit_instrumentation(bytes: &[u8]) -> Result<()> {
    audit_for(bytes, PolicyMode::Number)
}
pub fn audit_business_instrumentation(bytes: &[u8]) -> Result<()> {
    audit_for(bytes, PolicyMode::Business)
}
fn audit_for(bytes: &[u8], mode: PolicyMode) -> Result<()> {
    if bytes.len() > MAX_DERIVED_BYTES {
        return Err(reject("derived module byte budget"));
    }
    let mut imports = 0;
    let mut bodies = 0;
    let mut calls = Vec::<Vec<u32>>::new();
    let mut types = Vec::<Signature>::new();
    let mut functions = Vec::<u32>::new();
    let mut run = None;
    let mut operator_count = 0;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::Version {
                num: 1,
                encoding: Encoding::Module,
                ..
            } => {}
            Payload::TypeSection(reader) => {
                if reader.count() as usize > MAX_TYPES + 1 {
                    return Err(reject("derived type count"));
                }
                for (index, ty) in read_function_types(
                    bytes,
                    reader.original_position(),
                    reader.range().end,
                    reader.count(),
                )?
                .into_iter()
                .enumerate()
                {
                    if index == 0 && (!ty.params().is_empty() || !ty.results().is_empty()) {
                        return Err(reject("charge signature"));
                    }
                    if ty.params().len() > 4 || ty.results().len() > 1 {
                        return Err(reject("derived signature budget"));
                    }
                    for ty in ty.params().iter().chain(ty.results()) {
                        scalar_type(*ty)?;
                    }
                    types.push(Signature {
                        params: ty.params().to_vec(),
                        results: ty.results().to_vec(),
                    });
                }
            }
            Payload::ImportSection(reader) => {
                if reader.count() != mode.derived_imports() || imports != 0 {
                    return Err(reject("derived import inventory"));
                }
                for (ordinal, import) in reader.into_imports().enumerate() {
                    let import = import?;
                    if ordinal == 0 {
                        if import.module != "cell_sync"
                            || import.name != "charge"
                            || import.ty != wasmparser::TypeRef::Func(0)
                        {
                            return Err(reject("foreign charge import"));
                        }
                    } else {
                        let wasmparser::TypeRef::Func(index) = import.ty else {
                            return Err(reject("foreign business import kind"));
                        };
                        let signature = types
                            .get(index as usize)
                            .ok_or_else(|| reject("derived business type"))?;
                        if mode != PolicyMode::Business
                            || import.module != "cell_sync_business"
                            || import.name != "fail"
                            || signature.params != [ValType::I32]
                            || !signature.results.is_empty()
                        {
                            return Err(reject("foreign business derived import"));
                        }
                    }
                    imports += 1;
                }
            }
            Payload::FunctionSection(reader) => {
                if reader.count() as usize > MAX_FUNCTIONS {
                    return Err(reject("derived function count"));
                }
                for ty in reader {
                    functions.push(ty?);
                }
            }
            Payload::ExportSection(reader) => {
                if reader.count() != 1 {
                    return Err(reject("derived export count"));
                }
                for export in reader {
                    let export = export?;
                    if export.name != "run"
                        || export.kind != ExternalKind::Func
                        || export.index < mode.derived_imports()
                    {
                        return Err(reject("derived export"));
                    }
                    run = Some(export.index);
                }
            }
            Payload::CodeSectionStart { count, .. } => {
                if count as usize > MAX_FUNCTIONS {
                    return Err(reject("derived body count"));
                }
            }
            Payload::CodeSectionEntry(body) => {
                bodies += 1;
                let mut locals = 0u32;
                let local_reader = body.get_locals_reader()?;
                if local_reader.get_count() > MAX_LOCALS {
                    return Err(reject("derived local group budget"));
                }
                for local in local_reader {
                    let (n, ty) = local?;
                    locals = locals
                        .checked_add(n)
                        .filter(|n| *n <= MAX_LOCALS)
                        .ok_or_else(|| reject("derived local budget"))?;
                    scalar_type(ty)?;
                }
                let mut reader = body.get_operators_reader()?;
                if !matches!(reader.read()?, O::Call { function_index: 0 }) {
                    return Err(reject("missing function-entry charge"));
                }
                let mut body_calls = Vec::new();
                let mut prefix = false;
                let mut count = 0;
                while !reader.eof() {
                    count += 1;
                    operator_count += 1;
                    if operator_count > MAX_OPERATORS * 2 + MAX_FUNCTIONS {
                        return Err(reject("derived total operator budget"));
                    }
                    if count > MAX_OPERATORS * 2 + 1 {
                        return Err(reject("derived operator budget"));
                    }
                    match reader.read()? {
                        O::Call { function_index: 0 } => {
                            if prefix {
                                return Err(reject("double charge prefix"));
                            }
                            prefix = true;
                        }
                        op => {
                            let op = instruction(op)?;
                            if let I::Call(target) = &op {
                                body_calls.push(*target);
                            }
                            if charged(&op) != prefix {
                                return Err(reject("missing or dangling instruction charge"));
                            }
                            prefix = false;
                        }
                    }
                }
                if prefix {
                    return Err(reject("dangling charge"));
                }
                calls.push(body_calls);
            }
            Payload::End(_) => {}
            _ => return Err(reject("foreign derived section")),
        }
    }
    if imports != mode.derived_imports() || bodies == 0 {
        return Err(reject("missing derived inventory"));
    }
    if functions.len() != bodies {
        return Err(reject("derived body inventory differs"));
    }
    let sig = run
        .and_then(|index| functions.get(index.checked_sub(mode.derived_imports())? as usize))
        .and_then(|index| types.get(*index as usize))
        .ok_or_else(|| reject("derived run type"))?;
    if sig.params != [ValType::F64] || sig.results != [ValType::F64] {
        return Err(reject("derived run signature"));
    }
    fn visit(at: usize, calls: &[Vec<u32>], colors: &mut [u8], imports: u32) -> Result<()> {
        if colors[at] == 1 {
            return Err(reject("derived recursive graph"));
        }
        if colors[at] == 2 {
            return Ok(());
        }
        colors[at] = 1;
        for target in &calls[at] {
            if *target < imports {
                continue;
            }
            let target = target
                .checked_sub(imports)
                .ok_or_else(|| reject("foreign derived call"))? as usize;
            if target >= calls.len() {
                return Err(reject("derived call index"));
            }
            visit(target, calls, colors, imports)?;
        }
        colors[at] = 2;
        Ok(())
    }
    let mut colors = vec![0; bodies];
    for at in 0..bodies {
        visit(at, &calls, &mut colors, mode.derived_imports())?;
    }
    validate_core_and_stack(bytes)
}

#[derive(Clone)]
pub struct CertifiedCode {
    bytes: Vec<u8>,
    binding: Value,
    binding_sha256: String,
    budget: SyncBudget,
    initialization_units: u32,
}
impl CertifiedCode {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn binding(&self) -> &Value {
        &self.binding
    }
    pub fn binding_sha256(&self) -> &str {
        &self.binding_sha256
    }
    pub fn budget(&self) -> SyncBudget {
        self.budget
    }
    pub fn initialization_units(&self) -> u32 {
        self.initialization_units
    }
}

fn prepare_code(
    original: &[u8],
    expected_original: &str,
    source_package: &str,
    budget: SyncBudget,
    mode: PolicyMode,
) -> Result<CertifiedCode> {
    budget.check()?;
    if !is_digest(expected_original)
        || !is_digest(source_package)
        || digest(original) != expected_original
    {
        return Err(reject("original identity differs"));
    }
    let image = parse_source(original, mode)?;
    let mut types = TypeSection::new();
    types.ty().function([], []);
    for ty in &image.types {
        types.ty().function(
            ty.params
                .iter()
                .map(|ty| scalar_type(*ty).expect("admitted type")),
            ty.results
                .iter()
                .map(|ty| scalar_type(*ty).expect("admitted type")),
        );
    }
    let mut imports = ImportSection::new();
    imports.import("cell_sync", "charge", wasm_encoder::EntityType::Function(0));
    if let Some(index) = image.business_import_type {
        imports.import(
            "cell_sync_business",
            "fail",
            wasm_encoder::EntityType::Function(index + 1),
        );
    }
    let mut functions = FunctionSection::new();
    for ty in &image.functions {
        functions.function(ty + 1);
    }
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, image.run + 1);
    let mut code = CodeSection::new();
    for body in &image.bodies {
        let mut function = Function::new(
            body.locals
                .iter()
                .map(|(n, ty)| (*n, scalar_type(*ty).expect("admitted local"))),
        );
        function.instruction(&I::Call(0));
        for op in &body.operators {
            if charged(op) {
                function.instruction(&I::Call(0));
            }
            if let I::Call(target) = op {
                function.instruction(&I::Call(target + 1));
            } else {
                function.instruction(op);
            }
        }
        code.function(&function);
    }
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&functions)
        .section(&exports)
        .section(&code);
    let bytes = module.finish();
    audit_for(&bytes, mode)?;
    let initialization_units = u32::try_from(original.len() + bytes.len())
        .map_err(|_| reject("init byte charge overflow"))?
        + image.local_count
        + image.functions.len() as u32
        + image.types.len() as u32;
    if initialization_units > budget.initialization_units {
        return Err(reject("initialization budget"));
    }
    let binding = json!({"original_package_sha256":source_package,"original_module_sha256":expected_original,
        "derived_module_sha256":digest(&bytes),"policy":policy_for(mode),"budget":budget,"initialization_units":initialization_units});
    Ok(CertifiedCode {
        binding_sha256: binding_digest(&binding),
        binding,
        bytes,
        budget,
        initialization_units,
    })
}

fn restore_code(
    original: &[u8],
    derived: &[u8],
    source_package: &str,
    budget: SyncBudget,
    expected_binding: &str,
) -> Result<CertifiedCode> {
    // Re-transform from the original, rather than trusting a supplied rewritten body.
    let prepared = prepare_code(
        original,
        &digest(original),
        source_package,
        budget,
        PolicyMode::Number,
    )?;
    if prepared.bytes != derived || prepared.binding_sha256 != expected_binding {
        return Err(reject("derived transformation/binding differs"));
    }
    Ok(prepared)
}

/// Immutable qualification. Only validation of an original, content-addressed
/// package can create this value. Derived code is never substituted into it.
#[derive(Clone)]
pub struct CertifiedSyncModule {
    code: CertifiedCode,
    original: std::sync::Arc<[u8]>,
    package_digest: String,
    contract_digest: String,
    binding_digest: String,
    section: crate::section::ModuleSection,
    business_errors: Vec<cell_blueprint_function::CallableErrorSpec>,
}
impl CertifiedSyncModule {
    pub fn validate(
        package: &crate::package::ValidatedPackage,
        function_id: &str,
        budget: SyncBudget,
    ) -> std::result::Result<Self, crate::ModuleError> {
        let mut matching = package
            .modules()
            .values()
            .filter(|module| module.entry(function_id).is_some());
        let module = matching
            .next()
            .ok_or_else(|| module_error("sync function is absent from package"))?;
        if matching.next().is_some()
            || !crate::section::is_sync_number_profile(&module.section().profile)
        {
            return Err(module_error(
                "sync entry has ambiguous membership or a different profile",
            ));
        }
        let entry = module.entry(function_id).expect("verified membership");
        let (raw, section) = strip_metadata(module.bytes())?;
        let mode = PolicyMode::from_profile(&section.profile);
        let code = prepare_sealed_code(&raw, module.bytes().len(), package.digest(), budget, mode)?;
        let mut business_errors = section.library.functions[0].errors.clone();
        business_errors.sort_by(|left, right| left.code.cmp(&right.code));
        let binding = json!({"original_package_sha256":package.digest(),
            "original_module_sha256":module.digest(),"entry":entry,
            "module_path": package.modules().iter().find(|(_, m)| std::ptr::eq(*m,module)).map(|(path,_)|path),
            "contract_sha256":entry.contract_digest,"policy":policy_for(mode),"budget":budget,
            "initialization_units":code.initialization_units(),"code_binding":code.binding(),
            "profile":section.profile,"error_catalog":business_errors});
        Ok(Self {
            original: module.bytes().clone(),
            package_digest: package.digest().into(),
            contract_digest: entry.contract_digest.clone(),
            binding_digest: binding_digest(&binding),
            section,
            code,
            business_errors,
        })
    }
    pub fn original_bytes(&self) -> &[u8] {
        &self.original
    }
    pub fn derived_bytes(&self) -> &[u8] {
        self.code.bytes()
    }
    pub fn binding_digest(&self) -> &str {
        &self.binding_digest
    }
    pub fn original_package_digest(&self) -> &str {
        &self.package_digest
    }
    pub fn contract_digest(&self) -> &str {
        &self.contract_digest
    }
    pub fn budget(&self) -> SyncBudget {
        self.code.budget()
    }
    pub fn initialization_units(&self) -> u32 {
        self.code.initialization_units()
    }
    pub fn supports_business_errors(&self) -> bool {
        self.section.profile == crate::section::SYNC_NUMBER_ERRORS_PROFILE
    }
    pub fn business_errors(&self) -> &[cell_blueprint_function::CallableErrorSpec] {
        &self.business_errors
    }
    pub fn section(&self) -> &crate::section::ModuleSection {
        &self.section
    }
}
fn module_error(error: impl std::fmt::Display) -> crate::ModuleError {
    crate::ModuleError::new(crate::ModuleErrorKind::Profile, error.to_string())
}
/// Strips exactly the final metadata section, preserving every other original
/// section byte. No name/debug/producer custom section is admitted by this ABI.
fn strip_metadata(
    bytes: &[u8],
) -> std::result::Result<(Vec<u8>, crate::section::ModuleSection), crate::ModuleError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(module_error("sync module exceeds 64 KiB"));
    }
    let mut section = None;
    let mut raw = Module::new();
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload?;
        if let Payload::CustomSection(custom) = &payload {
            if custom.name() != crate::section::SECTION_NAME || section.is_some() {
                return Err(module_error(
                    "sync requires exactly one canonical callable custom section",
                ));
            }
            let metadata = crate::section::ModuleSection::decode(custom.data())?;
            if !crate::section::is_sync_number_profile(&metadata.profile)
                || metadata.entries.len() != 1
                || metadata.entries[0].entry_key != 0
            {
                return Err(module_error(
                    "sync requires a single exact entry at key zero",
                ));
            }
            section = Some(metadata);
            continue;
        }
        if let Some((id, range)) = payload.as_section() {
            raw.section(&wasm_encoder::RawSection {
                id,
                data: bytes
                    .get(
                        usize::try_from(range.start).map_err(module_error)?
                            ..usize::try_from(range.end).map_err(module_error)?,
                    )
                    .ok_or_else(|| module_error("section outside sync original"))?,
            });
        }
    }
    Ok((
        raw.finish(),
        section.ok_or_else(|| module_error("sync callable metadata absent"))?,
    ))
}
/// Profile admission runs the same transform and independent coverage audit as
/// final qualification; it grants no package, runtime, or permission authority.
pub(crate) fn validate_profile(
    bytes: &[u8],
) -> std::result::Result<crate::section::ModuleSection, crate::ModuleError> {
    let (raw, section) = strip_metadata(bytes)?;
    prepare_sealed_code(
        &raw,
        bytes.len(),
        &digest(bytes),
        SyncBudget::default(),
        PolicyMode::from_profile(&section.profile),
    )?;
    Ok(section)
}

fn prepare_sealed_code(
    raw: &[u8],
    original_len: usize,
    package: &str,
    budget: SyncBudget,
    mode: PolicyMode,
) -> std::result::Result<CertifiedCode, crate::ModuleError> {
    let mut code = prepare_code(raw, &digest(raw), package, budget, mode).map_err(module_error)?;
    let metadata = original_len
        .checked_sub(raw.len())
        .ok_or_else(|| module_error("original metadata length"))?;
    code.initialization_units = code
        .initialization_units
        .checked_add(u32::try_from(metadata).map_err(module_error)?)
        .filter(|units| *units <= budget.initialization_units)
        .ok_or_else(|| module_error("full original metadata initialization budget"))?;
    code.binding["initialization_units"] = json!(code.initialization_units);
    code.binding_sha256 = binding_digest(&code.binding);
    Ok(code)
}
