//! 蓝图寄存器字节码虚拟机（Register Bytecode VM）模块门面。
//!
//! 职责边界：
//! - 完全内聚于 `blueprint` crate 内部，不破坏 `blueprint_definition` 持久化格式与公开 VM Trait。
//! - 同时兼容 Desktop 与 `wasm32-unknown-unknown`。

pub(crate) mod chunk;
pub(crate) mod compiler;
mod compiler_m2;
mod exec_debug;
pub(crate) mod exec_fast;
mod exec_m2;
pub(crate) mod numeric_kernel;
pub(crate) mod opcode;
pub(crate) mod value;

pub(crate) use chunk::{BytecodeModule, estimate_bytecode_preflight_bytes};
pub(crate) use compiler::{CompileOutcome, compile_program};
pub use compiler::BytecodeFallbackReason;
pub(crate) use exec_fast::FastVm;
pub(crate) use opcode::Instr;
pub(crate) use value::VmVal;

#[cfg(test)]
mod diff_tests;
#[cfg(test)]
mod full_diff_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use super::opcode::Opcode;
    use crate::run_support::RunBudget;
    use crate::{ExecutionLimits, Value, ValueType};

    #[test]
    fn vm_val_and_instr_sizes_are_compact() {
        assert_eq!(std::mem::size_of::<VmVal>(), 16);
        assert_eq!(std::mem::size_of::<Instr>(), 8);
    }

    #[test]
    fn vm_val_roundtrips_core_values() {
        let samples = [
            Value::None,
            Value::Bool(true),
            Value::Int(-42),
            Value::Float(3.5),
            Value::Str("你好".into()),
            Value::Text("文本".into()),
            Value::Name("tag".into()),
            Value::Object("/Scene/Cube".into()),
            Value::Color([1.0, 0.5, 0.25, 1.0]),
            Value::Vector([1.0, 2.0, 3.0]),
        ];
        for v in samples {
            let ty = v.value_type();
            let vm = VmVal::from_value(v.clone());
            assert_eq!(vm.value_type(), ty);
            assert_eq!(vm.to_value(), v);
        }
    }

    #[test]
    fn vm_val_cast_matches_public_value_semantics() {
        let cases: &[(Value, ValueType)] = &[
            (Value::Int(7), ValueType::Float),
            (Value::Float(7.9), ValueType::Int),
            (Value::Int(0), ValueType::Bool),
            (Value::Int(3), ValueType::Bool),
            (Value::Bool(true), ValueType::Int),
            (Value::Float(2.5), ValueType::Str),
            (Value::Str("abc".into()), ValueType::Text),
            (Value::Str("abc".into()), ValueType::Name),
            (Value::Text("abc".into()), ValueType::Str),
        ];
        for (val, target) in cases {
            let expected = val.cast_to(target);
            let actual = VmVal::from_value(val.clone())
                .cast_to(target)
                .map(VmVal::to_value);
            assert_eq!(actual, expected, "转换不匹配: {val:?} -> {target:?}");
        }
    }

    #[test]
    fn instr_jump_encoding_roundtrips_u32_pc() {
        let target = 0x0012_3456u32;
        let jmp = Instr::jump(target);
        assert_eq!(jmp.op, Opcode::Jump);
        assert_eq!(jmp.jump_target(), target);

        let jif = Instr::jump_if_false(42, target);
        assert_eq!(jif.op, Opcode::JumpIfFalse);
        assert_eq!(jif.a, 42);
        assert_eq!(jif.jump_target(), target);
    }

    #[test]
    fn run_budget_slice_leasing_is_exact_and_respects_cancel() {
        let budget = RunBudget::with_limits(ExecutionLimits {
            steps: 100,
            ..Default::default()
        });
        let leased = budget.lease_steps(60).unwrap();
        assert_eq!(leased, 60);
        assert_eq!(budget.remaining_steps(), 40);

        // 归还未使用步数
        budget.refund_steps(15);
        assert_eq!(budget.remaining_steps(), 55);

        // 请求超过剩余量时按实际剩余量租借
        let leased2 = budget.lease_steps(200).unwrap();
        assert_eq!(leased2, 55);
        assert_eq!(budget.remaining_steps(), 0);

        // 耗尽后再次租借必须报错
        assert!(budget.lease_steps(1).is_err());

        // 取消后必须报错
        budget.refund_steps(10);
        budget.cancel();
        let err = budget.lease_steps(5).unwrap_err();
        assert!(err.contains("cancelled"));
    }

    #[test]
    fn heap_equality_is_independent_of_arc_identity() {
        // 含 NaN 的 Vector/Color 不得因 Arc 指针相等短路而产生依赖共享关系的比较结果。
        let v1 = VmVal::vector([f64::NAN, 1.0, 2.0]);
        let v_shared = v1.clone();
        let v_indep = VmVal::vector([f64::NAN, 1.0, 2.0]);
        assert_eq!(v1 == v_shared, v1 == v_indep);
        assert!(v1 != v_shared);

        let c1 = VmVal::from_value(Value::Color([f32::NAN, 0.5, 0.5, 1.0]));
        let c_shared = c1.clone();
        let c_indep = VmVal::from_value(Value::Color([f32::NAN, 0.5, 0.5, 1.0]));
        assert_eq!(c1 == c_shared, c1 == c_indep);
        assert!(c1 != c_shared);
    }

    #[test]
    fn decode_compare_mode_rejects_invalid_flags() {
        for bits in 0..=5u8 {
            assert!(opcode::decode_compare_mode(bits).is_some());
        }
        for bits in 6..=255u8 {
            assert!(opcode::decode_compare_mode(bits).is_none());
        }
    }

    fn minimal_chunk_for_verify(code: Vec<Instr>, reg_count: u16) -> chunk::CompiledChunk {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let mut ids = SystemIdGenerator;
        chunk::CompiledChunk {
            graph_id: ids.generate(),
            entry_key: crate::EntryKey::Function(ids.generate()),
            code: code.into_boxed_slice(),
            consts: Box::new([]),
            types: Box::new([]),
            ternary_descs: Box::new([]),
            switch_ints: Box::new([]),
            switch_strs: Box::new([]),
            seq_conts: Box::new([]),
            for_conts: Box::new([]),
            fn_calls: Box::new([]),
            vars: Box::new([]),
            format_texts: Box::new([]),
            math_exprs: Box::new([]),
            stateful_flows: Box::new([]),
            delays: Box::new([]),
            timelines: Box::new([]),
            bindings: Box::new([]),
            host_ops: Box::new([]),
            events: Box::new([]),
            messages: Box::new([]),
            collections: Box::new([]),
            for_eaches: Box::new([]),
            public_props: Box::new([]),
            public_subs: Box::new([]),
            public_calls: Box::new([]),
            lib_calls: Box::new([]),
            traps: Box::new([]),
            inputs: Box::new([]),
            outputs: Box::new([]),
            local_base: 0,
            local_defaults: Box::new([]),
            reg_count,
            effect_slot_count: 0,
            pure_context: false,
            is_function: false,
            frame_retained_bytes: 0,
            demand_regions: Box::new([]),
            pc_to_node: Box::new([]),
            debug: chunk::DebugTable::default(),
        }
    }

    #[test]
    fn verifier_rejects_uncharged_cycles_and_zero_weight_charge() {
        // 1. 直接无收费自跳转 Jump 0 必须被 CFG 闭环检测拒绝
        let c1 = minimal_chunk_for_verify(vec![Instr::jump(0)], 1);
        assert_eq!(c1.verify(), Err("uncharged control-flow cycle detected"));

        // 2. 零权重 ChargeBlock(0) 必须被拒绝
        let c2 = minimal_chunk_for_verify(vec![Instr::charge_block(0), Instr::jump(0)], 1);
        assert_eq!(c2.verify(), Err("zero-weight charge block"));

        // 3. 多节点无收费环 Jump(1) <-> Jump(0) 必须被拒绝
        let c3 = minimal_chunk_for_verify(vec![Instr::jump(1), Instr::jump(0)], 1);
        assert_eq!(c3.verify(), Err("uncharged control-flow cycle detected"));

        // 4. 经过正成本 ChargeBlock(1) 的合法循环必须通过
        let c4 = minimal_chunk_for_verify(vec![Instr::charge_block(1), Instr::jump(0)], 1);
        assert_eq!(c4.verify(), Ok(()));

        // 5. 含 ChargeBlock(1) 但存在绕收费子环（1 -> 2 -> 1）的 CFG 必须被拒绝
        let c5 = minimal_chunk_for_verify(
            vec![
                Instr::charge_block(1),
                Instr::jump_if_true(0, 0),
                Instr::jump(1),
            ],
            1,
        );
        assert_eq!(c5.verify(), Err("uncharged control-flow cycle detected"));

        // 6. 大量 PushSeqCont 共享高扇出描述符的无环长链：零分配游标 DFS 应快速通过且无 O(N×M) 内存放大
        let mut code = Vec::with_capacity(2049);
        for _ in 0..2048 {
            code.push(Instr::ab(Opcode::PushSeqCont, 0, 0));
        }
        code.push(Instr::ab(Opcode::EndBranch, 0, 0));
        let mut c6 = minimal_chunk_for_verify(code, 1);
        c6.seq_conts = Box::new([chunk::SeqContDesc {
            remaining_pcs: vec![2048u32; 512].into_boxed_slice(),
        }]);
        assert_eq!(c6.verify(), Ok(()));
    }

    #[test]
    fn verifier_rejects_oob_descriptor_regs_return_mismatch_and_bad_cross_chunk_call() {
        // 1. FormatTextDesc 内部 template_reg 越界必须被拒绝
        let mut c_fmt = minimal_chunk_for_verify(
            vec![
                Instr::charge_block(1),
                Instr::ab(Opcode::FormatText, 0, 0),
                Instr::ab(Opcode::EndBranch, 0, 0),
            ],
            2,
        );
        c_fmt.format_texts = Box::new([chunk::FormatTextDesc {
            template_reg: 2, // == reg_count，越界
            arg_regs: Box::new([]),
        }]);
        assert_eq!(c_fmt.verify(), Err("register out of bounds"));

        // 2. Return 数量与 chunk.outputs 不一致必须被拒绝
        let c_ret = minimal_chunk_for_verify(
            vec![Instr::charge_block(1), Instr::ab(Opcode::Return, 0, 1)],
            2,
        );
        assert_eq!(c_ret.verify(), Err("return count mismatches chunk outputs"));

        // 3. 模块级验证必须拒绝越界 callee_chunk
        let mut c_call = minimal_chunk_for_verify(
            vec![
                Instr::charge_block(1),
                Instr::ab(Opcode::CallFn, 0, 0),
                Instr::ab(Opcode::EndBranch, 0, 0),
            ],
            2,
        );
        c_call.fn_calls = Box::new([chunk::FnCallDesc {
            callee_chunk: 99,
            pure_call: true,
            arg_regs: Box::new([]),
            arg_types: Box::new([]),
            dst_regs: Box::new([]),
        }]);
        let mut entry_index = std::collections::BTreeMap::new();
        entry_index.insert(c_call.entry_key, 0);
        let module = chunk::BytecodeModule {
            chunks: Box::new([c_call]),
            entry_index,
        };
        assert_eq!(module.verify(), Err("fn_call callee_chunk out of bounds"));
    }
}
