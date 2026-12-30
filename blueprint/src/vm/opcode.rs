//! 64 位定长寄存器字节码指令集定义。
//!
//! 编码布局（严格 8 字节对齐）：
//! - `op: Opcode`（1 字节，最多 256 条指令）
//! - `flags: u8`（1 字节，存放比较模式、内置数学函数编号或短标志）
//! - `a: u16`（目标寄存器 / 条件寄存器 / 描述符索引）
//! - `b: u16`（源寄存器 1 / 跳转目标低 16 位）
//! - `c: u16`（源寄存器 2 / 常量索引 / 跳转目标高 16 位）

use blueprint_definition::CompareMode;

/// 寄存器字节码操作码。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opcode {
    // ---- 预算与控制流 ----
    /// 扣减基本块逻辑步数：`a = steps`（u16）。
    ChargeBlock = 0,
    /// 无条件跳转到绝对 PC：`(b | (c << 16))`。
    Jump = 1,
    /// 若 `regs[a]` 为假（Bool(false) 或转布尔为假）则跳转到 `(b | (c << 16))`。
    JumpIfFalse = 2,
    /// 若 `regs[a]` 为真则跳转到 `(b | (c << 16))`。
    JumpIfTrue = 3,
    /// 整型 Switch 查表跳转：`a = val_reg`, `b = switch_desc_idx`。
    SwitchInt = 4,
    /// 字符串 Switch 匹配跳转：`a = val_reg`, `b = switch_desc_idx`。
    SwitchStr = 5,
    /// 正常返回当前帧：`a = first_ret_reg`, `b = ret_count`。
    Return = 6,
    /// 主动让出执行切片（`NodeKind::Yield`）。
    Yield = 7,
    /// 空操作 / 占位。
    Nop = 8,

    // ---- 常量与数据搬运 ----
    /// `regs[a] = consts[b]`。
    LoadConst = 10,
    /// `regs[a] = VmVal::None`。
    LoadNone = 11,
    /// `regs[a] = VmVal::Bool(flags != 0)`。
    LoadBool = 12,
    /// `regs[a] = regs[b].clone()`。
    Move = 13,
    /// 通用类型转换：`regs[a] = cast(regs[b], types[c])`。
    Cast = 14,
    /// 特化转换：`Int -> Float`。
    CastI64ToF64 = 15,
    /// 特化转换：`Float -> Int`。
    CastF64ToI64 = 16,
    /// 特化转换：`Any/Scalar -> Bool`。
    CastToBool = 17,

    // ---- 特化整型算术与比较 ----
    /// `regs[a] = checked_add(regs[b] as i64, regs[c] as i64)`。
    AddI64 = 20,
    /// `regs[a] = checked_sub(regs[b] as i64, regs[c] as i64)`。
    SubI64 = 21,
    /// `regs[a] = checked_mul(regs[b] as i64, regs[c] as i64)`。
    MulI64 = 22,
    /// `regs[a] = checked_add(regs[b] as i64, c as i16 as i64)`（循环自增快路径）。
    AddI64Imm = 23,
    /// `regs[a] = cmp(regs[b] as i64, regs[c] as i64, flags as CompareMode)`。
    CmpI64 = 24,
    /// `ForLoop` 快路径头：`regs[a]` 为循环变量 `i`，`regs[b]` 为 `last_index`，若 `i > last` 则跳至 `c`（相对偏移或由下一条 Jump 处理）。
    /// 此处采用更通用的 `CmpLeI64` + `JumpIfFalse` 或 `ForLoopStep` 组合。
    ForLoopCheck = 25,

    // ---- 特化浮点算术与比较 ----
    /// `regs[a] = checked_finite(regs[b] as f64 + regs[c] as f64)`。
    AddF64 = 30,
    /// `regs[a] = checked_finite(regs[b] as f64 - regs[c] as f64)`。
    SubF64 = 31,
    /// `regs[a] = checked_finite(regs[b] as f64 * regs[c] as f64)`。
    MulF64 = 32,
    /// `regs[a] = checked_finite(regs[b] as f64 / regs[c] as f64)`（含除零检查）。
    DivF64 = 33,
    /// `regs[a] = checked_finite(regs[b] as f64 % regs[c] as f64)`（含除零检查）。
    RemF64 = 34,
    /// `regs[a] = checked_finite((regs[b] as f64).powf(regs[c] as f64))`。
    PowF64 = 35,
    /// `regs[a] = checked_finite(-(regs[b] as f64))`。
    NegF64 = 36,
    /// `regs[a] = cmp(regs[b] as f64, regs[c] as f64, flags as CompareMode)`。
    CmpF64 = 37,
    /// 单参浮点数学内建函数：`regs[a] = math_unary(flags as MathUnaryOp, regs[b])`。
    MathUnaryF64 = 38,
    /// 双参浮点数学内建函数：`regs[a] = math_binary(flags as MathBinaryOp, regs[b], regs[c])`。
    MathBinaryF64 = 39,
    /// 三参浮点夹逼：`regs[a] = clamp(regs[b], regs[c], regs[c+1])`（或走描述符）。
    ClampF64 = 40,
    /// 三参浮点线性插值：`lerp(a, b, t)`，参数从连续寄存器或描述符读取。
    LerpF64 = 41,
    /// 浮点近似相等：`NearlyEqual(lhs, rhs, tolerance)`。
    NearlyEqF64 = 42,

    // ---- 逻辑与向量运算 ----
    /// `regs[a] = !as_bool(regs[b])`。
    NotBool = 45,
    /// `regs[a] = as_bool(regs[b]) ^ as_bool(regs[c])`。
    XorBool = 46,
    /// 向量运算（由 `flags` 指定加/减/数乘/数除/点积/叉积/长度/归一化/分量读取/构造）。
    VecOp = 47,

    // ---- 泛化算术与字符串（用于 Any/动态类型兜底） ----
    /// 通用数值加（支持 Int/Float 混合）。
    AddAny = 50,
    /// 通用数值减。
    SubAny = 51,
    /// 通用数值乘。
    MulAny = 52,
    /// 通用数值除。
    DivAny = 53,
    /// 通用比较（`flags` 编码 `CompareMode`）。
    CmpAny = 54,
    /// 通用相等判断（`NodeKind::Equal`）。
    EqualAny = 55,
    /// 通用小于判断（`NodeKind::Less`）。
    LessAny = 56,
    /// 字符串拼接：`regs[a] = append(regs[b], regs[c])`。
    AppendStr = 57,
    /// 文本格式化：`regs[a] = format_text(desc[b])`。
    FormatText = 58,

    // ---- 函数调用与宿主/外部边界 ----
    /// 同步调用同程序蓝图函数：`a = fn_call_desc_idx`。
    CallFn = 60,
    /// 读取实例变量：`a = dst_reg`, `b = var_desc_idx`。
    GetVar = 61,
    /// 写入实例变量：`a = src_reg`, `b = var_desc_idx`。
    SetVar = 62,
    /// 标记指定 Effect 槽位已执行：`a = effect_slot`。
    MarkEffectReady = 63,
    /// 校验指定 Effect 槽位已执行（未执行则报错）：`a = effect_slot`。
    CheckEffectReady = 64,
    /// 将 `Sequence` 后续分支压入续体栈：`a = cont_desc_idx`。
    PushSeqCont = 65,
    /// 结束当前执行支路并弹出下一个续体；若续体栈为空则自动结束当前帧。
    EndBranch = 66,
    /// `SelectInt` 多路下标选择：`a = dst_reg`, `b = select_int_desc_idx`。
    SelectInt = 67,
    /// 回退调用内置 `MathExpression`（用于复杂/含向量情况的兜底）：`a = dst_reg`, `b = math_desc_idx`。
    EvalMathExpr = 68,
}

/// 数学表达式与蓝图共享的单参内建算子编号（存入 `Instr.flags`）。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MathUnaryOp {
    Sin = 0,
    Cos = 1,
    Tan = 2,
    Asin = 3,
    Acos = 4,
    Atan = 5,
    Sind = 6,
    Cosd = 7,
    Tand = 8,
    DegToRad = 9,
    RadToDeg = 10,
    Abs = 11,
    Floor = 12,
    Ceil = 13,
    Round = 14,
    Trunc = 15,
    Frac = 16,
    Sign = 17,
    Square = 18,
    Sqrt = 19,
    Exp = 20,
    Ln = 21,
    Log10 = 22,
    Log2 = 23,
    Saturate = 24,
}

impl MathUnaryOp {
    #[inline]
    pub(crate) fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Sin),
            1 => Some(Self::Cos),
            2 => Some(Self::Tan),
            3 => Some(Self::Asin),
            4 => Some(Self::Acos),
            5 => Some(Self::Atan),
            6 => Some(Self::Sind),
            7 => Some(Self::Cosd),
            8 => Some(Self::Tand),
            9 => Some(Self::DegToRad),
            10 => Some(Self::RadToDeg),
            11 => Some(Self::Abs),
            12 => Some(Self::Floor),
            13 => Some(Self::Ceil),
            14 => Some(Self::Round),
            15 => Some(Self::Trunc),
            16 => Some(Self::Frac),
            17 => Some(Self::Sign),
            18 => Some(Self::Square),
            19 => Some(Self::Sqrt),
            20 => Some(Self::Exp),
            21 => Some(Self::Ln),
            22 => Some(Self::Log10),
            23 => Some(Self::Log2),
            24 => Some(Self::Saturate),
            _ => None,
        }
    }
}

/// 双参浮点数学内建算子编号（存入 `Instr.flags`）。
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MathBinaryOp {
    Min = 0,
    Max = 1,
    Pow = 2,
    Atan2 = 3,
    Fmod = 4,
}

impl MathBinaryOp {
    #[inline]
    pub(crate) fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Min),
            1 => Some(Self::Max),
            2 => Some(Self::Pow),
            3 => Some(Self::Atan2),
            4 => Some(Self::Fmod),
            _ => None,
        }
    }
}

/// 将 `CompareMode` 压缩为 `Instr.flags` 字节。
#[inline]
pub(crate) const fn encode_compare_mode(mode: CompareMode) -> u8 {
    match mode {
        CompareMode::Equal => 0,
        CompareMode::NotEqual => 1,
        CompareMode::Less => 2,
        CompareMode::LessEqual => 3,
        CompareMode::Greater => 4,
        CompareMode::GreaterEqual => 5,
    }
}

/// 从 `Instr.flags` 还原 `CompareMode`。
#[inline]
pub(crate) const fn decode_compare_mode(bits: u8) -> CompareMode {
    match bits {
        0 => CompareMode::Equal,
        1 => CompareMode::NotEqual,
        2 => CompareMode::Less,
        3 => CompareMode::LessEqual,
        4 => CompareMode::Greater,
        _ => CompareMode::GreaterEqual,
    }
}

/// 统一 8 字节定长指令。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Instr {
    pub op: Opcode,
    pub flags: u8,
    pub a: u16,
    pub b: u16,
    pub c: u16,
}

const _: () = assert!(std::mem::size_of::<Instr>() == 8);

impl Instr {
    #[inline]
    pub(crate) const fn new(op: Opcode, flags: u8, a: u16, b: u16, c: u16) -> Self {
        Self { op, flags, a, b, c }
    }

    #[inline]
    pub(crate) const fn abc(op: Opcode, a: u16, b: u16, c: u16) -> Self {
        Self {
            op,
            flags: 0,
            a,
            b,
            c,
        }
    }

    #[inline]
    pub(crate) const fn ab(op: Opcode, a: u16, b: u16) -> Self {
        Self {
            op,
            flags: 0,
            a,
            b,
            c: 0,
        }
    }

    #[inline]
    pub(crate) const fn charge_block(steps: u16) -> Self {
        Self {
            op: Opcode::ChargeBlock,
            flags: 0,
            a: steps,
            b: 0,
            c: 0,
        }
    }

    #[inline]
    pub(crate) const fn jump(target_pc: u32) -> Self {
        Self {
            op: Opcode::Jump,
            flags: 0,
            a: 0,
            b: (target_pc & 0xFFFF) as u16,
            c: (target_pc >> 16) as u16,
        }
    }

    #[inline]
    pub(crate) const fn jump_if_false(cond_reg: u16, target_pc: u32) -> Self {
        Self {
            op: Opcode::JumpIfFalse,
            flags: 0,
            a: cond_reg,
            b: (target_pc & 0xFFFF) as u16,
            c: (target_pc >> 16) as u16,
        }
    }

    #[inline]
    pub(crate) const fn jump_if_true(cond_reg: u16, target_pc: u32) -> Self {
        Self {
            op: Opcode::JumpIfTrue,
            flags: 0,
            a: cond_reg,
            b: (target_pc & 0xFFFF) as u16,
            c: (target_pc >> 16) as u16,
        }
    }

    #[inline]
    pub(crate) const fn jump_target(self) -> u32 {
        (self.b as u32) | ((self.c as u32) << 16)
    }

    #[inline]
    pub(crate) fn patch_jump(&mut self, target_pc: u32) {
        self.b = (target_pc & 0xFFFF) as u16;
        self.c = (target_pc >> 16) as u16;
    }
}
