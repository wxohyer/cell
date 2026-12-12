//! Player-level registry and bounded execution host for unified `cell.node.v2` WASM modules.

use super::FunctionExecutionGrant;
use cell_blueprint_function::node_v2::{FrameValue, NodeCallOutcome, NodeContractV2};
use cell_blueprint_function_wasm::unified_v2::ValidatedNodeV2Module;
use std::{collections::BTreeMap, sync::Arc};

mod object;
pub use object::{BoundObject, ObjectRoutes};

/// Immutable, frozen directory of verified `cell.node.v2` modules bound to one Run.
#[derive(Clone, Default)]
pub struct PreparedNodeV2Libraries {
    objects: BTreeMap<String, Arc<ValidatedNodeV2Module>>,
    /// Indexed by `(module_digest, node_id) -> (module, entry_index)`.
    entries: BTreeMap<(String, String), (Arc<ValidatedNodeV2Module>, u32)>,
}

impl PreparedNodeV2Libraries {
    pub fn register_module(&mut self, module: Arc<ValidatedNodeV2Module>) -> Result<(), String> {
        let digest = module.digest().to_owned();
        if module.object_api().is_some() {
            if self.objects.contains_key(&digest) {
                return Err("duplicate object module".into());
            }
            self.objects.insert(digest, module);
            return Ok(());
        }
        for (idx, node) in module.manifest().nodes.iter().enumerate() {
            let key = (digest.clone(), node.id.clone());
            if self.entries.contains_key(&key) {
                return Err(format!(
                    "duplicate cell.node.v2 node `{}` in module `{digest}`",
                    node.id
                ));
            }
            self.entries.insert(key, (Arc::clone(&module), idx as u32));
        }
        Ok(())
    }

    pub fn lookup(
        &self,
        module_digest: &str,
        node_id: &str,
    ) -> Option<(&ValidatedNodeV2Module, u32)> {
        self.entries
            .get(&(module_digest.to_owned(), node_id.to_owned()))
            .map(|(m, idx)| (m.as_ref(), *idx))
    }

    pub fn contract(&self, module_digest: &str, node_id: &str) -> Option<&NodeContractV2> {
        let (module, idx) = self.lookup(module_digest, node_id)?;
        module.manifest().nodes.get(idx as usize)
    }

    pub fn object_api(&self, digest: &str) -> Option<&cell_blueprint_function::object::ObjectApi> {
        self.objects.get(digest)?.object_api()
    }
    pub fn len(&self) -> usize {
        self.entries.len() + self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.objects.is_empty()
    }
}

/// Platform execution host for `cell.node.v2` nodes gated by `FunctionExecutionGrant`.
pub struct UnifiedNodeV2Host {
    libraries: PreparedNodeV2Libraries,
    grant: FunctionExecutionGrant,
    #[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    executor: cell_blueprint_function_wasm::unified_v2::native_executor::UnifiedV2Executor,
}

impl UnifiedNodeV2Host {
    pub fn new(
        libraries: PreparedNodeV2Libraries,
        grant: FunctionExecutionGrant,
    ) -> Result<Self, String> {
        grant.validate_node_host()?;
        Ok(Self {
            libraries,
            grant,
            #[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
            executor:
                cell_blueprint_function_wasm::unified_v2::native_executor::UnifiedV2Executor::new()
                    .map_err(|e| e.to_string())?,
        })
    }

    pub fn libraries(&self) -> &PreparedNodeV2Libraries {
        &self.libraries
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    pub fn invoke_host_free(
        &self,
        module_digest: &str,
        node_id: &str,
        inputs: &[FrameValue],
    ) -> Result<NodeCallOutcome, String> {
        self.invoke_with_gate(
            module_digest,
            node_id,
            inputs,
            cell_blueprint_function_wasm::unified_v2::DenyAllCapabilityGate,
        )
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
    pub fn invoke_with_gate<
        G: cell_blueprint_function_wasm::unified_v2::CapabilityGate + 'static,
    >(
        &self,
        module_digest: &str,
        node_id: &str,
        inputs: &[FrameValue],
        gate: G,
    ) -> Result<NodeCallOutcome, String> {
        if !self.grant.is_active() {
            return Err("cell.node.v2 execution grant has been revoked".into());
        }
        let (module, entry_index) = self
            .libraries
            .lookup(module_digest, node_id)
            .ok_or_else(|| format!("cell.node.v2 node `{node_id}` not registered"))?;
        self.executor
            .invoke_with_gate(
                module,
                entry_index,
                inputs,
                cell_blueprint_function_wasm::unified_v2::native_executor::DEFAULT_FUEL,
                gate,
            )
            .map_err(|e| e.to_string())
    }

    #[cfg(any(target_arch = "wasm32", not(feature = "native-wasm-runtime")))]
    pub fn invoke_host_free(
        &self,
        _module_digest: &str,
        _node_id: &str,
        _inputs: &[FrameValue],
    ) -> Result<NodeCallOutcome, String> {
        if !self.grant.is_active() {
            return Err("cell.node.v2 execution grant has been revoked".into());
        }
        Err(
            "cell.node.v2 native execution requires the `native-wasm-runtime` feature (wasm32 uses async Worker bridge)"
                .into(),
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
mod tests {
    use super::*;
    use cell_blueprint_function::node_v2::{
        ExecutionMode, FrameLimits, NodeContractV2, PortDescriptor, PortValueKind,
        UNIFIED_NODE_V2_ABI_VERSION, UNIFIED_NODE_V2_PROFILE, encode_response_frame,
    };
    use cell_blueprint_function_wasm::unified_v2::{NodeModuleManifestV2, seal_node_v2_module};
    use wasm_encoder::{
        CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction,
        MemorySection, MemoryType, Module, TypeSection, ValType,
    };

    fn build_unsealed_v2_wasm(canned_response: &[u8]) -> Vec<u8> {
        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]);
        types.ty().function([ValType::I32], [ValType::I32]);
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        );
        module.section(&types);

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
        exports.export("cell_node_v2_abi_version", ExportKind::Func, 0);
        exports.export("cell_node_v2_alloc", ExportKind::Func, 1);
        exports.export("cell_node_v2_invoke", ExportKind::Func, 2);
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
        for (i, byte) in canned_response.iter().enumerate() {
            f2.instruction(&Instruction::I32Const(256 + i as i32));
            f2.instruction(&Instruction::I32Const(*byte as i32));
            f2.instruction(&Instruction::I32Store8(wasm_encoder::MemArg {
                offset: 0,
                align: 0,
                memory_index: 0,
            }));
        }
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
        module.finish()
    }

    #[test]
    fn player_host_seals_executes_and_honors_grant_revocation() {
        let expected = NodeCallOutcome::Ok(vec![FrameValue::Float(42.5)]);
        let canned = encode_response_frame(&expected, FrameLimits::default()).unwrap();
        let raw_wasm = build_unsealed_v2_wasm(&canned);
        let manifest = NodeModuleManifestV2 {
            profile: UNIFIED_NODE_V2_PROFILE.into(),
            capabilities: vec![],
            nodes: vec![NodeContractV2 {
                id: "com.acme.player_v2_test".into(),
                category: "Test".into(),
                mode: ExecutionMode::SyncPure,
                capabilities: vec![],
                inputs: vec![PortDescriptor {
                    name: "x".into(),
                    kind: PortValueKind::Float,
                }],
                outputs: vec![PortDescriptor {
                    name: "result".into(),
                    kind: PortValueKind::Float,
                }],
                error_codes: vec![],
            }],
        };
        let sealed = Arc::new(seal_node_v2_module(&raw_wasm, &manifest).unwrap());
        let digest = sealed.digest().to_owned();

        let mut libs = PreparedNodeV2Libraries::default();
        libs.register_module(sealed).unwrap();
        assert_eq!(libs.len(), 1);

        let grant = FunctionExecutionGrant::approved();
        let host = UnifiedNodeV2Host::new(libs, grant.clone()).unwrap();

        // First call compiles & caches; second call hits compiled Module cache.
        assert_eq!(
            host.invoke_host_free(
                &digest,
                "com.acme.player_v2_test",
                &[FrameValue::Float(1.0)]
            )
            .unwrap(),
            expected
        );
        assert_eq!(
            host.invoke_host_free(
                &digest,
                "com.acme.player_v2_test",
                &[FrameValue::Float(2.0)]
            )
            .unwrap(),
            expected
        );

        // Revoking the execution grant must immediately block subsequent calls.
        grant.revoke();
        let err = host
            .invoke_host_free(
                &digest,
                "com.acme.player_v2_test",
                &[FrameValue::Float(3.0)],
            )
            .unwrap_err();
        assert!(err.contains("revoked"));
    }
}
