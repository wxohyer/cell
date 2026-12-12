use super::*;
use cell_blueprint_function::node_v2::{
    FrameLimits, FrameValue, NodeCallOutcome, UNIFIED_NODE_V2_ABI_VERSION, decode_response_frame,
    encode_request_frame,
};
use wasmtime::{Caller, Engine, Instance, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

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
    undeclared_import: bool,
}

/// Single-engine bounded native executor for `cell.node.v2` modules with
/// digest-keyed compiled `Module` caching (avoids redundant Cranelift compiles).
pub struct UnifiedV2Executor {
    engine: Engine,
    cache: std::sync::Mutex<std::collections::HashMap<String, Module>>,
}

impl UnifiedV2Executor {
    pub fn new() -> Result<Self, UnifiedExecError> {
        let engine = crate::wasmtime_engine::new_epoch_task_engine().map_err(UnifiedExecError)?;
        Ok(Self {
            engine,
            cache: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }

    /// Compile inside the supervised preparation window, before the execution deadline.
    #[cfg(all(unix, feature = "native-process-profiles"))]
    pub(crate) fn prepare_object(
        &self,
        module: &ValidatedNodeV2Module,
    ) -> Result<(), UnifiedExecError> {
        self.compiled_module(module).map(drop)
    }

    fn compiled_module(&self, module: &ValidatedNodeV2Module) -> Result<Module, UnifiedExecError> {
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
        let node = module
            .manifest()
            .nodes
            .get(entry_index as usize)
            .ok_or_else(|| UnifiedExecError("entry_index out of bounds".into()))?;
        node.validate_inputs(inputs)
            .map_err(|e| UnifiedExecError(e.to_string()))?;
        if let Some(api) = module.object_api() {
            api.check_request(entry_index as usize, inputs)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
        }
        let limits = FrameLimits::default();
        let request_bytes =
            encode_request_frame(inputs, limits).map_err(|e| UnifiedExecError(e.to_string()))?;

        let compiled = self.compiled_module(module)?;
        let store_limits: StoreLimits = StoreLimitsBuilder::new()
            .memory_size(32 * 1024 * 1024)
            .table_elements(4096)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();

        let mut linker: Linker<StoreData<G>> = Linker::new(&self.engine);
        // The linker must satisfy the whole module, but a sibling entry's
        // declaration must never authorize a callback for this invocation.
        let caps = &module.manifest().capabilities;
        if caps.contains(&Capability::Bytes) {
            let allowed = node.capabilities.contains(&Capability::Bytes);
            linker
                .func_wrap(
                    "cell.cap.bytes",
                    "read",
                    move |mut caller: Caller<'_, StoreData<G>>,
                          handle: i32,
                          offset: i32,
                          len: i32,
                          out_ptr: i32|
                          -> i32 {
                        if !allowed {
                            caller.data_mut().undeclared_import = true;
                            return -1;
                        }
                        let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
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
                        let Ok(bytes) = caller.data_mut().gate.on_bytes_read(handle, offset, len)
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
            let allowed = node.capabilities.contains(&Capability::Bytes);
            linker
                .func_wrap(
                    "cell.cap.bytes",
                    "write",
                    move |mut caller: Caller<'_, StoreData<G>>,
                          data_ptr: i32,
                          data_len: i32|
                          -> i32 {
                        if !allowed {
                            caller.data_mut().undeclared_import = true;
                            return -1;
                        }
                        let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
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
            let allowed = node.capabilities.contains(&Capability::Progress);
            linker
                .func_wrap(
                    "cell.cap.progress",
                    "report",
                    move |mut caller: Caller<'_, StoreData<G>>,
                          fraction: f32,
                          label_ptr: i32,
                          label_len: i32|
                          -> i32 {
                        if !allowed {
                            caller.data_mut().undeclared_import = true;
                            return 1;
                        }
                        let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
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
            let allowed = node
                .capabilities
                .iter()
                .any(|cap| matches!(cap, Capability::BoundObject(_)));
            linker
                .func_wrap(
                    "cell.cap.object",
                    "call",
                    move |mut caller: Caller<'_, StoreData<G>>,
                          op_ptr: i32,
                          op_len: i32,
                          args_ptr: i32,
                          args_len: i32|
                          -> i32 {
                        if !allowed {
                            caller.data_mut().undeclared_import = true;
                            return 1;
                        }
                        let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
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
                undeclared_import: false,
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

        let request = req_ptr as usize..req_ptr as usize + request_bytes.len();
        let descriptor = desc_ptr as usize..desc_ptr as usize + 8;
        if request.end.max(descriptor.end) > memory.data_size(&store)
            || (descriptor.start < request.end && request.start < descriptor.end)
        {
            return Err(UnifiedExecError(
                "invalid or overlapping guest allocations".into(),
            ));
        }
        memory
            .write(&mut store, req_ptr as usize, &request_bytes)
            .map_err(|e| UnifiedExecError(e.to_string()))?;

        let status = invoke
            .call(&mut store, (entry_index as i32, req_ptr, req_len, desc_ptr))
            .map_err(|e| UnifiedExecError(e.to_string()))?;
        if store.data().undeclared_import {
            return Err(UnifiedExecError(
                "host import not declared by selected node".into(),
            ));
        }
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
        if resp_ptr == 0
            || resp_ptr.checked_add(resp_len).is_none_or(|end| {
                end > memory.data_size(&store)
                    || [request, descriptor]
                        .iter()
                        .any(|r| resp_ptr < r.end && r.start < end)
            })
        {
            return Err(UnifiedExecError("invalid or overlapping response".into()));
        }
        let mut resp_bytes = vec![0u8; resp_len];
        memory
            .read(&store, resp_ptr, &mut resp_bytes)
            .map_err(|e| UnifiedExecError(e.to_string()))?;

        let outcome = decode_response_frame(&resp_bytes, limits)
            .map_err(|e| UnifiedExecError(e.to_string()))?;
        node.validate_outcome(&outcome)
            .map_err(|e| UnifiedExecError(e.to_string()))?;
        if let (Some(api), NodeCallOutcome::Ok(values)) = (module.object_api(), &outcome) {
            api.check_success(entry_index as usize, values)
                .map_err(|e| UnifiedExecError(e.to_string()))?;
        }
        Ok(outcome)
    }
}
