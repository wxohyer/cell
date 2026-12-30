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
}
