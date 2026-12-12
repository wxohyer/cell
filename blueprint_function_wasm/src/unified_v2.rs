//! Unified `cell.node.v2` WASM static validator and native binary-frame executor.
//!
//! Instead of maintaining separate validators and runners per business profile,
//! `cell.node.v2` validates one core WASM ABI and gates host imports purely by
//! the module's declared orthogonal `Capability` set.

use crate::profile::{ModuleError, ModuleErrorKind, scalar_features};
use cell_blueprint_function::node_v2::{Capability, NodeContractV2, UNIFIED_NODE_V2_PROFILE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use wasm_encoder::{CustomSection, RawSection};
use wasmparser::{ExternalKind, Parser, Payload, Validator};

pub const NODE_V2_SECTION_NAME: &str = "cell.node.v2";
pub const MAX_NODE_V2_MODULE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_NODE_V2_MANIFEST_BYTES: usize = 512 * 1024;

/// Appends a validated `cell.node.v2` custom manifest section to raw core WASM bytes
/// and immediately re-validates the sealed module.
pub fn seal_node_v2_module(
    raw_wasm: &[u8],
    manifest: &NodeModuleManifestV2,
) -> Result<ValidatedNodeV2Module, ModuleError> {
    manifest.validate()?;
    let manifest_bytes = serde_json_canonicalizer::to_vec(manifest)
        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
    if manifest_bytes.len() > MAX_NODE_V2_MANIFEST_BYTES {
        return Err(ModuleError::new(
            ModuleErrorKind::Budget,
            "cell.node.v2 manifest exceeds 512 KiB",
        ));
    }
    let mut out = wasm_encoder::Module::new();
    let mut parser = Parser::new(0);
    parser.set_features(scalar_features());
    for payload in parser.parse_all(raw_wasm) {
        let payload = payload?;
        if let Some((id, range)) = payload.as_section() {
            if let Payload::CustomSection(custom) = &payload
                && custom.name() == NODE_V2_SECTION_NAME
            {
                return Err(ModuleError::new(
                    ModuleErrorKind::Section,
                    "input module already contains a cell.node.v2 section",
                ));
            }
            let start = usize::try_from(range.start).map_err(|_| {
                ModuleError::new(ModuleErrorKind::Budget, "section offset overflow")
            })?;
            let end = usize::try_from(range.end).map_err(|_| {
                ModuleError::new(ModuleErrorKind::Budget, "section offset overflow")
            })?;
            let data = raw_wasm.get(start..end).ok_or_else(|| {
                ModuleError::new(ModuleErrorKind::Malformed, "invalid section range")
            })?;
            out.section(&RawSection { id, data });
        }
    }
    out.section(&CustomSection {
        name: std::borrow::Cow::Borrowed(NODE_V2_SECTION_NAME),
        data: std::borrow::Cow::Owned(manifest_bytes),
    });
    ValidatedNodeV2Module::validate(Arc::from(out.finish()))
}

/// Unified host capability gate for `cell.node.v2` modules.
/// Replaces separate per-domain WASM host adapters (`controlled_host`, `controlled_number`,
/// `controlled_animator`, `buffer`) with one orthogonal capability interface.
pub trait CapabilityGate {
    fn on_bytes_read(&mut self, _handle: u32, _offset: u32, _len: u32) -> Result<Vec<u8>, String> {
        Err("bytes capability not granted".into())
    }
    fn on_bytes_write(&mut self, _data: &[u8]) -> Result<u32, String> {
        Err("bytes capability not granted".into())
    }
    fn on_progress(&mut self, _fraction: f32, _label: &str) -> Result<(), String> {
        Err("progress capability not granted".into())
    }
    fn on_bound_object_call(
        &mut self,
        _operation: &str,
        _args: &[cell_blueprint_function::node_v2::FrameValue],
    ) -> Result<Vec<cell_blueprint_function::node_v2::FrameValue>, String> {
        Err("bound object capability not granted".into())
    }
}

/// Default deny-all gate for pure / host-free `cell.node.v2` modules.
#[derive(Default)]
pub struct DenyAllCapabilityGate;
impl CapabilityGate for DenyAllCapabilityGate {}

impl CapabilityGate for Box<dyn CapabilityGate> {
    fn on_bytes_read(&mut self, handle: u32, offset: u32, len: u32) -> Result<Vec<u8>, String> {
        (**self).on_bytes_read(handle, offset, len)
    }
    fn on_bytes_write(&mut self, data: &[u8]) -> Result<u32, String> {
        (**self).on_bytes_write(data)
    }
    fn on_progress(&mut self, fraction: f32, label: &str) -> Result<(), String> {
        (**self).on_progress(fraction, label)
    }
    fn on_bound_object_call(
        &mut self,
        operation: &str,
        args: &[cell_blueprint_function::node_v2::FrameValue],
    ) -> Result<Vec<cell_blueprint_function::node_v2::FrameValue>, String> {
        (**self).on_bound_object_call(operation, args)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeModuleManifestV2 {
    pub profile: String,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    pub nodes: Vec<NodeContractV2>,
}

impl NodeModuleManifestV2 {
    pub fn validate(&self) -> Result<(), ModuleError> {
        if self.profile != UNIFIED_NODE_V2_PROFILE {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "manifest profile must be cell.node.v2",
            ));
        }
        if self.nodes.is_empty() || self.nodes.len() > 256 {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "manifest must declare 1..=256 nodes",
            ));
        }
        let mut seen_ids = BTreeSet::new();
        for node in &self.nodes {
            node.validate()
                .map_err(|e| ModuleError::new(ModuleErrorKind::Contract, e.to_string()))?;
            if !seen_ids.insert(node.id.as_str()) {
                return Err(ModuleError::new(
                    ModuleErrorKind::Contract,
                    "duplicate node id in cell.node.v2 manifest",
                ));
            }
            for cap in &node.capabilities {
                if !self.capabilities.contains(cap) {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Contract,
                        "node requires a capability not declared by the module manifest",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct ValidatedNodeV2Module {
    bytes: Arc<[u8]>,
    digest: String,
    manifest: NodeModuleManifestV2,
}

impl ValidatedNodeV2Module {
    pub fn validate(bytes: Arc<[u8]>) -> Result<Self, ModuleError> {
        if bytes.len() > MAX_NODE_V2_MODULE_BYTES {
            return Err(ModuleError::new(
                ModuleErrorKind::Budget,
                "cell.node.v2 module exceeds 8 MiB",
            ));
        }
        let mut manifest: Option<NodeModuleManifestV2> = None;
        let mut memory_count = 0usize;
        let mut exports = BTreeMap::new();
        let mut import_modules = BTreeSet::new();
        let mut parser = Parser::new(0);
        parser.set_features(scalar_features());

        for payload in parser.parse_all(&bytes) {
            match payload? {
                Payload::Version { encoding, .. } => {
                    if encoding != wasmparser::Encoding::Module {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Profile,
                            "only core WASM modules are supported",
                        ));
                    }
                }
                Payload::StartSection { .. } => {
                    return Err(ModuleError::new(
                        ModuleErrorKind::Profile,
                        "start section is forbidden in cell.node.v2",
                    ));
                }
                Payload::MemorySection(reader) => {
                    for mem in reader {
                        let mem = mem?;
                        memory_count += 1;
                        if mem.memory64 || mem.shared {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Profile,
                                "memory64 and shared memory are forbidden",
                            ));
                        }
                        if mem.maximum.is_none_or(|max| max > 512) {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Budget,
                                "memory maximum must be explicitly bounded to <= 512 pages (32 MiB)",
                            ));
                        }
                    }
                }
                Payload::ImportSection(reader) => {
                    for import in reader.into_imports() {
                        let import = import?;
                        import_modules.insert(import.module.to_owned());
                    }
                }
                Payload::ExportSection(reader) => {
                    for export in reader {
                        let export = export?;
                        if exports
                            .insert(export.name.to_owned(), export.kind)
                            .is_some()
                        {
                            return Err(ModuleError::new(
                                ModuleErrorKind::Profile,
                                "duplicate export name",
                            ));
                        }
                    }
                }
                Payload::CustomSection(custom) if custom.name() == NODE_V2_SECTION_NAME => {
                    if manifest.is_some() {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Section,
                            "duplicate cell.node.v2 manifest section",
                        ));
                    }
                    if custom.data().len() > MAX_NODE_V2_MANIFEST_BYTES {
                        return Err(ModuleError::new(
                            ModuleErrorKind::Budget,
                            "cell.node.v2 manifest exceeds 512 KiB",
                        ));
                    }
                    let decoded: NodeModuleManifestV2 = serde_json::from_slice(custom.data())
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Section, e.to_string()))?;
                    decoded.validate()?;
                    manifest = Some(decoded);
                }
                _ => {}
            }
        }

        Validator::new_with_features(scalar_features())
            .validate_all(&bytes)
            .map_err(|e| ModuleError::new(ModuleErrorKind::Profile, e.to_string()))?;

        let manifest = manifest.ok_or_else(|| {
            ModuleError::new(
                ModuleErrorKind::Section,
                "missing cell.node.v2 manifest section",
            )
        })?;
        if memory_count != 1 {
            return Err(ModuleError::new(
                ModuleErrorKind::Profile,
                "cell.node.v2 requires exactly one defined linear memory",
            ));
        }

        // Gate every imported host module strictly by declared capabilities.
        let mut allowed_import_modules = BTreeSet::new();
        for cap in &manifest.capabilities {
            match cap {
                Capability::Bytes => {
                    allowed_import_modules.insert("cell.cap.bytes");
                }
                Capability::Progress => {
                    allowed_import_modules.insert("cell.cap.progress");
                }
                Capability::BoundObject(_) => {
                    allowed_import_modules.insert("cell.cap.object");
                }
            }
        }
        for module_name in &import_modules {
            if !allowed_import_modules.contains(module_name.as_str()) {
                return Err(ModuleError::new(
                    ModuleErrorKind::Profile,
                    format!("undeclared host capability import module `{module_name}`"),
                ));
            }
        }

        // Verify required unified exports.
        for (name, expected_kind) in [
            ("memory", ExternalKind::Memory),
            ("cell_node_v2_abi_version", ExternalKind::Func),
            ("cell_node_v2_alloc", ExternalKind::Func),
            ("cell_node_v2_invoke", ExternalKind::Func),
        ] {
            if exports.get(name) != Some(&expected_kind) {
                return Err(ModuleError::new(
                    ModuleErrorKind::Profile,
                    format!("missing or mismatched required export `{name}`"),
                ));
            }
        }

        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        Ok(Self {
            bytes,
            digest,
            manifest,
        })
    }

    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn manifest(&self) -> &NodeModuleManifestV2 {
        &self.manifest
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
pub mod native_executor {
    use super::*;
    use cell_blueprint_function::node_v2::{
        FrameLimits, FrameValue, NodeCallOutcome, UNIFIED_NODE_V2_ABI_VERSION,
        decode_response_frame, encode_request_frame,
    };
    use wasmtime::{
        Caller, Engine, Instance, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    };

    pub const DEFAULT_FUEL: u64 = 20_000_000;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct UnifiedExecError(pub String);

    impl std::fmt::Display for UnifiedExecError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for UnifiedExecError {}

    struct StoreData<G> {
        limits: StoreLimits,
        gate: G,
    }

    /// Single-engine bounded native executor for `cell.node.v2` modules with
    /// digest-keyed compiled `Module` caching (avoids redundant Cranelift compiles).
    pub struct UnifiedV2Executor {
        engine: Engine,
        cache: std::sync::Mutex<std::collections::HashMap<String, Module>>,
    }

    impl UnifiedV2Executor {
        pub fn new() -> Result<Self, UnifiedExecError> {
            let engine =
                crate::wasmtime_engine::new_epoch_task_engine().map_err(UnifiedExecError)?;
            Ok(Self {
                engine,
                cache: std::sync::Mutex::new(std::collections::HashMap::new()),
            })
        }

        fn compiled_module(
            &self,
            module: &ValidatedNodeV2Module,
        ) -> Result<Module, UnifiedExecError> {
            {
                let cache = self
                    .cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(compiled) = cache.get(module.digest()) {
                    return Ok(compiled.clone());
                }
            }
            let compiled = Module::new(&self.engine, module.bytes().as_ref())
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let mut cache = self
                .cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if cache.len() >= 32 {
                cache.clear();
            }
            cache.insert(module.digest().to_owned(), compiled.clone());
            Ok(compiled)
        }

        pub fn invoke_host_free(
            &self,
            module: &ValidatedNodeV2Module,
            entry_index: u32,
            inputs: &[FrameValue],
            fuel: u64,
        ) -> Result<NodeCallOutcome, UnifiedExecError> {
            if !module.manifest().capabilities.is_empty() {
                return Err(UnifiedExecError(
                    "invoke_host_free only admits capability-free modules".into(),
                ));
            }
            self.invoke_with_gate(module, entry_index, inputs, fuel, DenyAllCapabilityGate)
        }

        /// Executes any `cell.node.v2` module, wiring only the host imports
        /// explicitly declared in the module's validated `Capability` set.
        pub fn invoke_with_gate<G: CapabilityGate + 'static>(
            &self,
            module: &ValidatedNodeV2Module,
            entry_index: u32,
            inputs: &[FrameValue],
            fuel: u64,
            gate: G,
        ) -> Result<NodeCallOutcome, UnifiedExecError> {
            if (entry_index as usize) >= module.manifest().nodes.len() {
                return Err(UnifiedExecError("entry_index out of bounds".into()));
            }
            let limits = FrameLimits::default();
            let request_bytes = encode_request_frame(inputs, limits)
                .map_err(|e| UnifiedExecError(e.to_string()))?;

            let compiled = self.compiled_module(module)?;
            let store_limits: StoreLimits = StoreLimitsBuilder::new()
                .memory_size(32 * 1024 * 1024)
                .table_elements(4096)
                .instances(1)
                .memories(1)
                .tables(1)
                .build();

            let mut linker: Linker<StoreData<G>> = Linker::new(&self.engine);
            let caps = &module.manifest().capabilities;
            if caps.contains(&Capability::Bytes) {
                linker
                    .func_wrap(
                        "cell.cap.bytes",
                        "read",
                        |mut caller: Caller<'_, StoreData<G>>,
                         handle: i32,
                         offset: i32,
                         len: i32,
                         out_ptr: i32|
                         -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return -1;
                            };
                            let (Ok(handle), Ok(offset), Ok(len), Ok(out_ptr)) = (
                                u32::try_from(handle),
                                u32::try_from(offset),
                                u32::try_from(len),
                                usize::try_from(out_ptr),
                            ) else {
                                return -1;
                            };
                            if len > 16 * 1024 * 1024 {
                                return -1;
                            }
                            let Ok(bytes) =
                                caller.data_mut().gate.on_bytes_read(handle, offset, len)
                            else {
                                return -1;
                            };
                            if bytes.len() > len as usize {
                                return -1;
                            }
                            if mem.write(&mut caller, out_ptr, &bytes).is_err() {
                                return -1;
                            }
                            i32::try_from(bytes.len()).unwrap_or(-1)
                        },
                    )
                    .map_err(|e| UnifiedExecError(e.to_string()))?;
                linker
                    .func_wrap(
                        "cell.cap.bytes",
                        "write",
                        |mut caller: Caller<'_, StoreData<G>>,
                         data_ptr: i32,
                         data_len: i32|
                         -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return -1;
                            };
                            let (Ok(ptr), Ok(len)) =
                                (usize::try_from(data_ptr), usize::try_from(data_len))
                            else {
                                return -1;
                            };
                            if len > 16 * 1024 * 1024 {
                                return -1;
                            }
                            let mut buf = vec![0u8; len];
                            if mem.read(&caller, ptr, &mut buf).is_err() {
                                return -1;
                            }
                            let Ok(handle) = caller.data_mut().gate.on_bytes_write(&buf) else {
                                return -1;
                            };
                            i32::try_from(handle).unwrap_or(-1)
                        },
                    )
                    .map_err(|e| UnifiedExecError(e.to_string()))?;
            }
            if caps.contains(&Capability::Progress) {
                linker
                    .func_wrap(
                        "cell.cap.progress",
                        "report",
                        |mut caller: Caller<'_, StoreData<G>>,
                         fraction: f32,
                         label_ptr: i32,
                         label_len: i32|
                         -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return 1;
                            };
                            let (Ok(ptr), Ok(len)) =
                                (usize::try_from(label_ptr), usize::try_from(label_len))
                            else {
                                return 1;
                            };
                            if len > 256 {
                                return 1;
                            }
                            let mut buf = vec![0u8; len];
                            if mem.read(&caller, ptr, &mut buf).is_err() {
                                return 1;
                            }
                            let Ok(label) = std::str::from_utf8(&buf) else {
                                return 1;
                            };
                            if caller.data_mut().gate.on_progress(fraction, label).is_ok() {
                                0
                            } else {
                                2
                            }
                        },
                    )
                    .map_err(|e| UnifiedExecError(e.to_string()))?;
            }
            if caps
                .iter()
                .any(|cap| matches!(cap, Capability::BoundObject(_)))
            {
                linker
                    .func_wrap(
                        "cell.cap.object",
                        "call",
                        |mut caller: Caller<'_, StoreData<G>>,
                         op_ptr: i32,
                         op_len: i32,
                         args_ptr: i32,
                         args_len: i32|
                         -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return 1;
                            };
                            let (Ok(op_ptr), Ok(op_len), Ok(args_ptr), Ok(args_len)) = (
                                usize::try_from(op_ptr),
                                usize::try_from(op_len),
                                usize::try_from(args_ptr),
                                usize::try_from(args_len),
                            ) else {
                                return 1;
                            };
                            if op_len > 128 || args_len > 65536 {
                                return 1;
                            }
                            let mut op_buf = vec![0u8; op_len];
                            let mut args_buf = vec![0u8; args_len];
                            if mem.read(&caller, op_ptr, &mut op_buf).is_err()
                                || mem.read(&caller, args_ptr, &mut args_buf).is_err()
                            {
                                return 1;
                            }
                            let Ok(op) = std::str::from_utf8(&op_buf) else {
                                return 1;
                            };
                            let Ok(args) = cell_blueprint_function::node_v2::decode_request_frame(
                                &args_buf,
                                FrameLimits::default(),
                            ) else {
                                return 1;
                            };
                            if caller
                                .data_mut()
                                .gate
                                .on_bound_object_call(op, &args)
                                .is_ok()
                            {
                                0
                            } else {
                                2
                            }
                        },
                    )
                    .map_err(|e| UnifiedExecError(e.to_string()))?;
            }

            let mut store = Store::new(
                &self.engine,
                StoreData {
                    limits: store_limits,
                    gate,
                },
            );
            store.limiter(|data| &mut data.limits);
            store.set_epoch_deadline(u64::MAX);
            store
                .set_fuel(fuel)
                .map_err(|e| UnifiedExecError(e.to_string()))?;

            let instance: Instance = linker
                .instantiate(&mut store, &compiled)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let memory = instance
                .get_memory(&mut store, "memory")
                .ok_or_else(|| UnifiedExecError("missing memory export".into()))?;
            let abi_version = instance
                .get_typed_func::<(), i32>(&mut store, "cell_node_v2_abi_version")
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let alloc = instance
                .get_typed_func::<i32, i32>(&mut store, "cell_node_v2_alloc")
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let invoke = instance
                .get_typed_func::<(i32, i32, i32, i32), i32>(&mut store, "cell_node_v2_invoke")
                .map_err(|e| UnifiedExecError(e.to_string()))?;

            let version = abi_version
                .call(&mut store, ())
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            if version != UNIFIED_NODE_V2_ABI_VERSION {
                return Err(UnifiedExecError(format!(
                    "expected ABI version {UNIFIED_NODE_V2_ABI_VERSION}, got {version}"
                )));
            }

            let req_len = i32::try_from(request_bytes.len())
                .map_err(|_| UnifiedExecError("request exceeds i32".into()))?;
            let req_ptr = alloc
                .call(&mut store, req_len)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let desc_ptr = alloc
                .call(&mut store, 8)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            if req_ptr <= 0 || desc_ptr <= 0 {
                return Err(UnifiedExecError(
                    "guest allocator returned null pointer".into(),
                ));
            }

            memory
                .write(&mut store, req_ptr as usize, &request_bytes)
                .map_err(|e| UnifiedExecError(e.to_string()))?;

            let status = invoke
                .call(&mut store, (entry_index as i32, req_ptr, req_len, desc_ptr))
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            if status != 0 {
                return Err(UnifiedExecError(format!(
                    "guest invoke failed with ABI status {status}"
                )));
            }

            let mut desc = [0u8; 8];
            memory
                .read(&store, desc_ptr as usize, &mut desc)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
            let resp_ptr = u32::from_le_bytes([desc[0], desc[1], desc[2], desc[3]]) as usize;
            let resp_len = u32::from_le_bytes([desc[4], desc[5], desc[6], desc[7]]) as usize;
            if resp_len == 0 || resp_len > limits.max_bytes {
                return Err(UnifiedExecError(
                    "response frame length out of bounds".into(),
                ));
            }
            let mut resp_bytes = vec![0u8; resp_len];
            memory
                .read(&store, resp_ptr, &mut resp_bytes)
                .map_err(|e| UnifiedExecError(e.to_string()))?;

            decode_response_frame(&resp_bytes, limits).map_err(|e| UnifiedExecError(e.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_blueprint_function::node_v2::{
        ExecutionMode, FrameLimits, FrameValue, NodeCallOutcome, PortDescriptor, PortValueKind,
        UNIFIED_NODE_V2_ABI_VERSION, encode_response_frame,
    };
    use wasm_encoder::{
        CodeSection, CustomSection, ExportKind, ExportSection, Function, FunctionSection,
        ImportSection, Instruction, MemorySection, MemoryType, Module, TypeSection, ValType,
    };

    fn sample_manifest(capabilities: Vec<Capability>) -> NodeModuleManifestV2 {
        NodeModuleManifestV2 {
            profile: UNIFIED_NODE_V2_PROFILE.into(),
            capabilities,
            nodes: vec![NodeContractV2 {
                id: "com.acme.echo_ok".into(),
                category: "Test".into(),
                mode: ExecutionMode::SyncPure,
                capabilities: vec![],
                inputs: vec![PortDescriptor {
                    name: "x".into(),
                    kind: PortValueKind::Int,
                }],
                outputs: vec![PortDescriptor {
                    name: "result".into(),
                    kind: PortValueKind::Int,
                }],
                error_codes: vec![],
            }],
        }
    }

    fn build_minimal_v2_wasm(
        manifest: &NodeModuleManifestV2,
        extra_import_module: Option<&str>,
        canned_response: &[u8],
        abi_version: i32,
    ) -> Vec<u8> {
        let mut module = Module::new();

        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]); // 0: abi_version
        types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        ); // 2: invoke
        module.section(&types);

        let import_count = if let Some(mod_name) = extra_import_module {
            let mut imports = ImportSection::new();
            imports.import(mod_name, "op", wasm_encoder::EntityType::Function(0));
            module.section(&imports);
            1u32
        } else {
            0u32
        };

        let mut funcs = FunctionSection::new();
        funcs.function(0);
        funcs.function(1);
        funcs.function(2);
        module.section(&funcs);

        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: Some(4),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&memories);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export("cell_node_v2_abi_version", ExportKind::Func, import_count);
        exports.export("cell_node_v2_alloc", ExportKind::Func, import_count + 1);
        exports.export("cell_node_v2_invoke", ExportKind::Func, import_count + 2);
        module.section(&exports);

        let mut code = CodeSection::new();
        // The static manifest does not execute the ABI version export.
        let mut f0 = Function::new([]);
        f0.instruction(&Instruction::I32Const(abi_version));
        f0.instruction(&Instruction::End);
        code.function(&f0);

        // alloc(len) -> bump pointer stored at linear memory address 0 (starts at 1024)
        let mut f1 = Function::new([(1, ValType::I32)]);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalTee(1));
        f1.instruction(&Instruction::I32Eqz);
        f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
        f1.instruction(&Instruction::I32Const(1024));
        f1.instruction(&Instruction::LocalSet(1));
        f1.instruction(&Instruction::End);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::LocalGet(0));
        f1.instruction(&Instruction::I32Add);
        f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::End);
        code.function(&f1);

        // invoke(entry, req_ptr, req_len, desc_ptr) -> writes canned response at offset 256
        let mut f2 = Function::new([]);
        for (i, byte) in canned_response.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(256 + i as i32));
            f2.instruction(&Instruction::I32Const(*byte as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
        // Write descriptor: [resp_ptr = 256, resp_len]
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(256));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(canned_response.len() as i32));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 4,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::I32Const(0));
        f2.instruction(&Instruction::End);
        code.function(&f2);

        module.section(&code);

        let manifest_bytes = serde_json::to_vec(manifest).unwrap();
        module.section(&CustomSection {
            name: std::borrow::Cow::Borrowed(NODE_V2_SECTION_NAME),
            data: std::borrow::Cow::Owned(manifest_bytes),
        });

        module.finish()
    }

    #[test]
    fn validator_gates_imports_strictly_by_declared_capabilities() {
        let canned = encode_response_frame(
            &NodeCallOutcome::Ok(vec![FrameValue::Int(99)]),
            FrameLimits::default(),
        )
        .unwrap();

        // Undeclared host import must be rejected.
        let bad = build_minimal_v2_wasm(
            &sample_manifest(vec![]),
            Some("cell.cap.bytes"),
            &canned,
            UNIFIED_NODE_V2_ABI_VERSION,
        );
        assert!(ValidatedNodeV2Module::validate(Arc::from(bad)).is_err());

        // Declaring Bytes capability admits `cell.cap.bytes`.
        let good = build_minimal_v2_wasm(
            &sample_manifest(vec![Capability::Bytes]),
            Some("cell.cap.bytes"),
            &canned,
            UNIFIED_NODE_V2_ABI_VERSION,
        );
        assert!(ValidatedNodeV2Module::validate(Arc::from(good)).is_ok());
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
    #[test]
    fn native_executor_rejects_a_v2_guest_reporting_the_v1_abi() {
        let bytes = build_minimal_v2_wasm(&sample_manifest(vec![]), None, &[], 1);
        let validated = ValidatedNodeV2Module::validate(bytes.into()).unwrap();
        let executor = native_executor::UnifiedV2Executor::new().unwrap();
        let error = executor
            .invoke_host_free(
                &validated,
                0,
                &[FrameValue::Int(42)],
                native_executor::DEFAULT_FUEL,
            )
            .unwrap_err();
        assert_eq!(error.0, "expected ABI version 2, got 1");
    }

    #[test]
    fn unified_node_module_cannot_be_used_as_a_v1_callable_module() {
        let bytes = build_minimal_v2_wasm(
            &sample_manifest(vec![]),
            None,
            &[],
            UNIFIED_NODE_V2_ABI_VERSION,
        );
        let validated = ValidatedNodeV2Module::validate(bytes.into()).unwrap();
        assert_eq!(
            crate::ValidatedModule::validate(validated.bytes().clone())
                .unwrap_err()
                .kind,
            ModuleErrorKind::Section
        );
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
    #[test]
    fn native_executor_roundtrips_real_wasm_v2_binary_frame() {
        let expected = NodeCallOutcome::Ok(vec![FrameValue::Int(1234)]);
        let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();
        let bytes = build_minimal_v2_wasm(
            &sample_manifest(vec![]),
            None,
            &canned,
            UNIFIED_NODE_V2_ABI_VERSION,
        );
        let validated = ValidatedNodeV2Module::validate(Arc::from(bytes)).unwrap();

        let executor = native_executor::UnifiedV2Executor::new().unwrap();
        let outcome = executor
            .invoke_host_free(
                &validated,
                0,
                &[FrameValue::Int(42)],
                native_executor::DEFAULT_FUEL,
            )
            .unwrap();
        assert_eq!(outcome, expected);
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
    #[test]
    fn native_executor_wires_bound_object_capability_gate_end_to_end() {
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        struct RecordingGate {
            calls: std::sync::Arc<std::sync::Mutex<Vec<(String, Vec<FrameValue>)>>>,
        }
        impl CapabilityGate for RecordingGate {
            fn on_bound_object_call(
                &mut self,
                operation: &str,
                args: &[FrameValue],
            ) -> Result<Vec<FrameValue>, String> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((operation.to_owned(), args.to_vec()));
                Ok(vec![])
            }
        }

        let op_name = b"animator.seek";
        let call_args = cell_blueprint_function::node_v2::encode_request_frame(
            &[FrameValue::Float(1.25)],
            FrameLimits::default(),
        )
        .unwrap();
        let expected = NodeCallOutcome::Ok(vec![FrameValue::Bool(true)]);
        let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();

        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]); // 0: abi_version
        types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        ); // 2: invoke / object.call
        module.section(&types);

        let mut imports = ImportSection::new();
        imports.import(
            "cell.cap.object",
            "call",
            wasm_encoder::EntityType::Function(2),
        );
        module.section(&imports);

        let mut funcs = FunctionSection::new();
        funcs.function(0);
        funcs.function(1);
        funcs.function(2);
        module.section(&funcs);

        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: Some(4),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&memories);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export("cell_node_v2_abi_version", ExportKind::Func, 1);
        exports.export("cell_node_v2_alloc", ExportKind::Func, 2);
        exports.export("cell_node_v2_invoke", ExportKind::Func, 3);
        module.section(&exports);

        let mut code = CodeSection::new();
        let mut f0 = Function::new([]);
        f0.instruction(&Instruction::I32Const(UNIFIED_NODE_V2_ABI_VERSION));
        f0.instruction(&Instruction::End);
        code.function(&f0);

        let mut f1 = Function::new([(1, ValType::I32)]);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalTee(1));
        f1.instruction(&Instruction::I32Eqz);
        f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
        f1.instruction(&Instruction::I32Const(1024));
        f1.instruction(&Instruction::LocalSet(1));
        f1.instruction(&Instruction::End);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::LocalGet(0));
        f1.instruction(&Instruction::I32Add);
        f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::End);
        code.function(&f1);

        let mut f2 = Function::new([]);
        // Write op_name at 64, call_args at 128, canned response at 512
        for (i, b) in op_name.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(64 + i as i32));
            f2.instruction(&Instruction::I32Const(*b as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
        for (i, b) in call_args.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(128 + i as i32));
            f2.instruction(&Instruction::I32Const(*b as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
        // Call imported `cell.cap.object::call(64, op_len, 128, args_len)` -> func 0
        f2.instruction(&Instruction::I32Const(64));
        f2.instruction(&Instruction::I32Const(op_name.len() as i32));
        f2.instruction(&Instruction::I32Const(128));
        f2.instruction(&Instruction::I32Const(call_args.len() as i32));
        f2.instruction(&Instruction::Call(0));
        f2.instruction(&Instruction::Drop);

        for (i, b) in canned.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(512 + i as i32));
            f2.instruction(&Instruction::I32Const(*b as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(512));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(canned.len() as i32));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 4,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::I32Const(0));
        f2.instruction(&Instruction::End);
        code.function(&f2);
        module.section(&code);

        let manifest = NodeModuleManifestV2 {
            profile: UNIFIED_NODE_V2_PROFILE.into(),
            capabilities: vec![Capability::BoundObject(
                blueprint_definition::function_library::HostContextObjectKind::Animator,
            )],
            nodes: vec![NodeContractV2 {
                id: "com.acme.animator_v2".into(),
                category: "Scene".into(),
                mode: ExecutionMode::SyncWrite,
                capabilities: vec![Capability::BoundObject(
                    blueprint_definition::function_library::HostContextObjectKind::Animator,
                )],
                inputs: vec![],
                outputs: vec![PortDescriptor {
                    name: "ok".into(),
                    kind: PortValueKind::Bool,
                }],
                error_codes: vec![],
            }],
        };
        let sealed = seal_node_v2_module(&module.finish(), &manifest).unwrap();
        let executor = native_executor::UnifiedV2Executor::new().unwrap();
        let gate = RecordingGate {
            calls: std::sync::Arc::clone(&calls),
        };
        let outcome = executor
            .invoke_with_gate(&sealed, 0, &[], native_executor::DEFAULT_FUEL, gate)
            .unwrap();
        assert_eq!(outcome, expected);
        assert_eq!(
            *calls.lock().unwrap(),
            vec![("animator.seek".into(), vec![FrameValue::Float(1.25)])]
        );
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-backend"))]
    #[test]
    fn native_executor_wires_bytes_capability_gate_end_to_end() {
        let written = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
        struct BytesGate {
            input: Vec<u8>,
            written: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        }
        impl CapabilityGate for BytesGate {
            fn on_bytes_read(
                &mut self,
                handle: u32,
                offset: u32,
                len: u32,
            ) -> Result<Vec<u8>, String> {
                if handle != 7 {
                    return Err("unknown handle".into());
                }
                let start = offset as usize;
                let end = start.saturating_add(len as usize).min(self.input.len());
                Ok(self.input[start..end].to_vec())
            }
            fn on_bytes_write(&mut self, data: &[u8]) -> Result<u32, String> {
                self.written.lock().unwrap().push(data.to_vec());
                Ok(42)
            }
        }

        let expected = NodeCallOutcome::Ok(vec![FrameValue::Int(42)]);
        let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();

        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]); // 0: abi_version
        types.ty().function([ValType::I32], [ValType::I32]); // 1: alloc
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        ); // 2: invoke / bytes.read
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I32]); // 3: bytes.write
        module.section(&types);

        let mut imports = ImportSection::new();
        imports.import(
            "cell.cap.bytes",
            "read",
            wasm_encoder::EntityType::Function(2),
        );
        imports.import(
            "cell.cap.bytes",
            "write",
            wasm_encoder::EntityType::Function(3),
        );
        module.section(&imports);

        let mut funcs = FunctionSection::new();
        funcs.function(0); // func 2: abi_version
        funcs.function(1); // func 3: alloc
        funcs.function(2); // func 4: invoke
        module.section(&funcs);

        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: Some(4),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&memories);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export("cell_node_v2_abi_version", ExportKind::Func, 2);
        exports.export("cell_node_v2_alloc", ExportKind::Func, 3);
        exports.export("cell_node_v2_invoke", ExportKind::Func, 4);
        module.section(&exports);

        let mut code = CodeSection::new();
        let mut f0 = Function::new([]);
        f0.instruction(&Instruction::I32Const(
            cell_blueprint_function::node_v2::UNIFIED_NODE_V2_ABI_VERSION,
        ));
        f0.instruction(&Instruction::End);
        code.function(&f0);

        let mut f1 = Function::new([(1, ValType::I32)]);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::I32Load(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalTee(1));
        f1.instruction(&Instruction::I32Eqz);
        f1.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
        f1.instruction(&Instruction::I32Const(1024));
        f1.instruction(&Instruction::LocalSet(1));
        f1.instruction(&Instruction::End);
        f1.instruction(&Instruction::I32Const(0));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::LocalGet(0));
        f1.instruction(&Instruction::I32Add);
        f1.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f1.instruction(&Instruction::LocalGet(1));
        f1.instruction(&Instruction::End);
        code.function(&f1);

        let mut f2 = Function::new([]);
        // bytes.read(handle=7, offset=0, len=4, out_ptr=256) -> func 0
        f2.instruction(&Instruction::I32Const(7));
        f2.instruction(&Instruction::I32Const(0));
        f2.instruction(&Instruction::I32Const(4));
        f2.instruction(&Instruction::I32Const(256));
        f2.instruction(&Instruction::Call(0));
        // bytes.write(data_ptr=256, data_len=read_len) -> func 1
        f2.instruction(&Instruction::I32Const(256));
        f2.instruction(&Instruction::I32Const(4));
        f2.instruction(&Instruction::Call(1));
        f2.instruction(&Instruction::Drop);
        f2.instruction(&Instruction::Drop);

        for (i, b) in canned.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(512 + i as i32));
            f2.instruction(&Instruction::I32Const(*b as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(512));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::LocalGet(3));
        f2.instruction(&Instruction::I32Const(canned.len() as i32));
        f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
            offset: 4,
            align: 2,
            memory_index: 0,
        }));
        f2.instruction(&Instruction::I32Const(0));
        f2.instruction(&Instruction::End);
        code.function(&f2);
        module.section(&code);

        let manifest = NodeModuleManifestV2 {
            profile: UNIFIED_NODE_V2_PROFILE.into(),
            capabilities: vec![Capability::Bytes],
            nodes: vec![NodeContractV2 {
                id: "com.acme.bytes_v2".into(),
                category: "Data".into(),
                mode: ExecutionMode::SyncPure,
                capabilities: vec![Capability::Bytes],
                inputs: vec![],
                outputs: vec![PortDescriptor {
                    name: "handle".into(),
                    kind: PortValueKind::Int,
                }],
                error_codes: vec![],
            }],
        };
        let sealed = seal_node_v2_module(&module.finish(), &manifest).unwrap();
        let executor = native_executor::UnifiedV2Executor::new().unwrap();
        let gate = BytesGate {
            input: b"CELL".to_vec(),
            written: std::sync::Arc::clone(&written),
        };
        let outcome = executor
            .invoke_with_gate(&sealed, 0, &[], native_executor::DEFAULT_FUEL, gate)
            .unwrap();
        assert_eq!(outcome, expected);
        assert_eq!(*written.lock().unwrap(), vec![b"CELL".to_vec()]);
    }
}
