//! 64 位定长寄存器字节码指令集定义。
//!
//! 编码布局（定长 8 字节）：
//! - `op: Opcode`（1 字节，最多 256 条指令）
//! - `flags: u8`（1 字节，存放比较模式、内置数学函数编号或短标志）
//! - `a: u16`（目标寄存器 / 条件寄存器 / 描述符索引）
//! - `b: u16`（源寄存器 1 / 跳转目标低 16 位 / 侧表索引）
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
    /// 若 `regs[a]` 为假（`Bool(false)` 或转布尔为假）则跳转到 `(b | (c << 16))`。
    JumpIfFalse = 2,
    /// 若 `regs[a]` 为真则跳转到 `(b | (c << 16))`。
    JumpIfTrue = 3,
    /// 整型 Switch 查表跳转：`a = val_reg`, `b = switch_int_desc_idx`。
    SwitchInt = 4,
    /// 字符串 Switch 匹配跳转：`a = val_reg`, `b = switch_str_desc_idx`。
    SwitchStr = 5,
    /// 正常返回当前帧：`a = first_ret_reg`, `b = ret_count`。
    Return = 6,
    /// 主动让出执行切片（`NodeKind::Yield`）。
    Yield = 7,
    /// 结束当前执行支路并弹出续体栈顶；若续体栈为空则按 `flags` 决定是否允许隐式无输出结束帧。
    EndBranch = 8,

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
    /// 写入图局部变量并执行非内联值校验：`a = local_reg`, `b = src_reg`, `c = type_idx`（若 `flags != 0` 则校验非内联值）。
    SetLocal = 18,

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
    /// 三参浮点夹逼：`a = dst_reg`, `b = ternary_desc_idx`（`[val, min, max]`）。
    ClampF64 = 40,
    /// 三参浮点线性插值：`a = dst_reg`, `b = ternary_desc_idx`（`[x, y, alpha]`）。
    LerpF64 = 41,
    /// 三参浮点近似相等：`a = dst_reg`, `b = ternary_desc_idx`（`[lhs, rhs, tol]`）。
    NearlyEqF64 = 42,
    /// 校验浮点有限性（用于 `MathExpression` 输入校验）：`a = dst_reg`, `b = src_reg`。
    EnsureFiniteF64 = 43,

    // ---- 逻辑与向量运算 ----
    /// `regs[a] = !as_bool(regs[b])`。
    NotBool = 45,
    /// `regs[a] = as_bool(regs[b]) ^ as_bool(regs[c])`。
    XorBool = 46,
    /// 回退调用内置 `MathExpression`（含向量运算时兜底）：`a = dst_reg`, `b = math_desc_idx`。
    EvalMathExpr = 47,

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
    /// 文本格式化：`regs[a] = format_text(format_desc[b])`。
    FormatText = 58,

    // ---- 续体流控、函数调用与宿主变量 ----
    /// 将 `Sequence` 后续分支 PC 逆序压入续体栈：`a = seq_desc_idx`。
    PushSeqCont = 60,
    /// 初始化 `ForLoop` / `ForLoopWithBreak` 续体并跳转到 `loop_body` 或 `completed`：`a = for_desc_idx`。
    EnterForCont = 61,
    /// 中断最近一层匹配的 `ForLoopWithBreak`：`a = loop_id`。
    BreakFor = 62,
    /// 进入 `WhileLoop`：若 `regs[a]` 为真则压入回跳续体并继续，否则跳至 `(b | (c << 16))`。
    EnterWhileCont = 63,
    /// 同步调用同程序蓝图函数：`a = fn_call_desc_idx`。
    CallFn = 64,
    /// 读取实例变量：`a = dst_reg`, `b = var_desc_idx`。
    GetVar = 65,
    /// 写入实例变量：`a = src_reg`, `b = var_desc_idx`。
    SetVar = 66,
    /// 标记指定 Effect 槽位已执行：`a = effect_slot`。
    MarkEffectReady = 67,
    /// 校验指定 Effect 槽位已执行（未执行则报错）：`a = effect_slot`。
    CheckEffectReady = 68,
    /// 无参数/固定返回错误（编译期识别出的运行期必错点，如未连接必填输入引脚）：`a = err_idx`。
    Trap = 69,

    // ---- M2 扩展：有状态流控、延迟/时间轴、集合、宿主、公开接口与外部函数库 ----
    /// 有状态流控节点（`DoN`/`DoOnce`/`FlipFlop`/`Gate`/`MultiGate`）：`a = stateful_flow_desc_idx`, `flags = entry_kind`。
    StatefulFlow = 70,
    /// `Delay` 节点：`a = duration_reg`, `b = delay_desc_idx`。
    Delay = 71,
    /// `Timeline` 节点控制入口：`a = timeline_desc_idx`, `flags = entry_kind`, `b = new_time_reg`。
    TimelineOp = 72,
    /// 读取 `SelfValue`：`a = dst_reg`。
    SelfVal = 73,
    /// 读取 `OwnerValue`：`a = dst_reg`。
    OwnerVal = 74,
    /// 读取 `GetBinding`：`a = dst_reg`, `b = binding_desc_idx`。
    GetBinding = 75,
    /// 宿主操作（`HostQuery`/`HostCommand`/`HostTask`）：`a = host_op_desc_idx`。
    HostOp = 76,
    /// 发射事件（`EmitEvent`）：`a = event_desc_idx`。
    EmitEvent = 77,
    /// 等待事件挂起（`WaitEvent`）：`a = event_desc_idx`。
    WaitEvent = 78,
    /// 调用可挂起任务子图（`CallTask`）：`a = fn_call_desc_idx`。
    CallTask = 79,
    /// 输出控制台/屏幕消息（`ConsoleLog`/`PrintString`）：`a = message_desc_idx`。
    EmitMessage = 80,
    /// 受控集合纯算子（`ArrayMake`/`ArrayGet`/`ArraySet`/`StructMake`/`StructGet`/`StructSet`/`EnumConst`/`EnumIs`）：`a = dst_reg`, `b = collection_desc_idx`。
    CollectionOp = 81,
    /// `ForEach` 集合遍历入口：`a = foreach_desc_idx`。
    ForEachEnter = 82,
    /// 读取跨对象公开属性（`GetPublicProperty`）：`a = dst_reg`, `b = public_prop_desc_idx`。
    PublicGetProp = 83,
    /// 订阅跨对象公开信号（`SubscribePublicSignal`）：`a = public_sub_desc_idx`。
    PublicSubscribe = 84,
    /// 调用跨对象公开接口（`PublicCall`）：`a = public_call_desc_idx`。
    PublicCall = 85,
    /// 调用外部函数库（`LibraryFunction`/`LibraryTask`）：`a = lib_call_desc_idx`。
    LibraryCall = 86,
    /// 加载复合受控常量（`Array`/`Struct`/`Enum`）并确保按当前 `TypeTable` 规范化：`a = dst_reg`, `b = const_idx`, `c = type_idx`。
    LoadTypedConst = 87,
    /// 在任何异步节点求值其上游纯输入前先行校验同步/公开同步模式限制：`flags = 1` 表示 `PublicCall`，`0` 表示其余异步节点。
    CheckSyncAsync = 88,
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

/// 从 `Instr.flags` 还原 `CompareMode`（非法编码返回 `None`，避免静默误解码）。
#[inline]
pub(crate) const fn decode_compare_mode(bits: u8) -> Option<CompareMode> {
    match bits {
        0 => Some(CompareMode::Equal),
        1 => Some(CompareMode::NotEqual),
        2 => Some(CompareMode::Less),
        3 => Some(CompareMode::LessEqual),
        4 => Some(CompareMode::Greater),
        5 => Some(CompareMode::GreaterEqual),
        _ => None,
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
