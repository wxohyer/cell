//! 数学表达式节点的有界词法分析、语法解析、静态类型推导与纯求值内核。
//! 供蓝图定义校验、编辑器动态引脚签名、编译器与运行时共享。

mod equation;

use crate::{DefinitionError, PinDefinition, PinDirection, PinType, SignatureShape};

/// 新建数学表达式节点的默认表达式文本。
pub const DEFAULT_MATH_EXPRESSION: &str = "y = a + b";
/// 单个数学表达式允许的最大 UTF-8 字节数。
pub const MAX_MATH_EXPRESSION_BYTES: usize = 1024;
/// 单个数学表达式允许的最大动态输入引脚数量。
pub const MAX_MATH_EXPRESSION_INPUTS: usize = 32;
/// 单个数学表达式允许的最大语法树节点数量。
pub const MAX_MATH_EXPRESSION_NODES: usize = 256;
/// 单个数学表达式允许的最大递归嵌套深度。
pub const MAX_MATH_EXPRESSION_DEPTH: usize = 32;
/// 单个变量标识符允许的最大字节数。
pub const MAX_MATH_IDENTIFIER_BYTES: usize = 64;
/// 数学表达式节点的固定输出引脚 ID。
pub const MATH_EXPRESSION_OUTPUT_PIN_ID: &str = "result";
/// 程序式表达式的默认输出标签，等式取左侧变量名。
pub const MATH_EXPRESSION_OUTPUT_PIN_LABEL: &str = "结果";

/// 数学表达式支持的数据类型（与蓝图 `PinType` 精确对应）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathExprType {
    Number,
    Boolean,
    Vector,
}

impl MathExprType {
    pub const fn pin_type(self) -> PinType {
        match self {
            Self::Number => PinType::Number,
            Self::Boolean => PinType::Boolean,
            Self::Vector => PinType::Vector,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Number => "数值",
            Self::Boolean => "布尔",
            Self::Vector => "向量",
        }
    }
}

/// 数学表达式推导出的动态输入变量引脚描述。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathExprInput {
    pub name: String,
    pub data_type: MathExprType,
}

/// 数学表达式求值阶段的运行时值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathValue {
    Number(f64),
    Boolean(bool),
    Vector([f64; 3]),
}

/// 供字节码编译器只读遍历的一元算子视图（不参与持久化序列化）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathIrUnaryOp {
    Neg,
    Pos,
    Not,
}

/// 供字节码编译器只读遍历的二元算子视图（不参与持久化序列化）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathIrBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Xor,
}

/// 供字节码编译器只读遍历的内建函数视图（不参与持久化序列化）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathIrBuiltin {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sind,
    Cosd,
    Tand,
    DegToRad,
    RadToDeg,
    Abs,
    Floor,
    Ceil,
    Round,
    Trunc,
    Frac,
    Sign,
    Square,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Log2,
    Saturate,
    Min,
    Max,
    Pow,
    Atan2,
    Fmod,
    Clamp,
    Lerp,
    Select,
    Vector,
    Dot,
    Cross,
    Length,
    Distance,
    Normalize,
    GetX,
    GetY,
    GetZ,
}

/// 供字节码编译器只读遍历的表达式语法树节点视图（零分配拷贝）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathIrNode {
    Number(f64),
    Bool(bool),
    Input(usize),
    Unary {
        op: MathIrUnaryOp,
        operand: usize,
    },
    Binary {
        op: MathIrBinaryOp,
        lhs: usize,
        rhs: usize,
    },
    Call1 {
        func: MathIrBuiltin,
        arg0: usize,
    },
    Call2 {
        func: MathIrBuiltin,
        arg0: usize,
        arg1: usize,
    },
    Call3 {
        func: MathIrBuiltin,
        arg0: usize,
        arg1: usize,
        arg2: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnaryOp {
    Neg,
    Pos,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Xor,
}

/// Public metadata describing a built-in function supported by `MathExpression`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MathBuiltinSpec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub arity: usize,
    pub category: &'static str,
    pub signature: &'static str,
}

const MATH_BUILTIN_SPECS: &[MathBuiltinSpec] = &[
    MathBuiltinSpec { name: "sin", aliases: &[], arity: 1, category: "trig", signature: "sin(x)" },
    MathBuiltinSpec { name: "cos", aliases: &[], arity: 1, category: "trig", signature: "cos(x)" },
    MathBuiltinSpec { name: "tan", aliases: &[], arity: 1, category: "trig", signature: "tan(x)" },
    MathBuiltinSpec { name: "asin", aliases: &["arcsin"], arity: 1, category: "trig", signature: "asin(x)" },
    MathBuiltinSpec { name: "acos", aliases: &["arccos"], arity: 1, category: "trig", signature: "acos(x)" },
    MathBuiltinSpec { name: "atan", aliases: &["arctan"], arity: 1, category: "trig", signature: "atan(x)" },
    MathBuiltinSpec { name: "atan2", aliases: &[], arity: 2, category: "trig", signature: "atan2(y, x)" },
    MathBuiltinSpec { name: "sind", aliases: &[], arity: 1, category: "trig", signature: "sind(deg)" },
    MathBuiltinSpec { name: "cosd", aliases: &[], arity: 1, category: "trig", signature: "cosd(deg)" },
    MathBuiltinSpec { name: "tand", aliases: &[], arity: 1, category: "trig", signature: "tand(deg)" },
    MathBuiltinSpec { name: "radians", aliases: &["d2r"], arity: 1, category: "trig", signature: "radians(deg)" },
    MathBuiltinSpec { name: "degrees", aliases: &["r2d"], arity: 1, category: "trig", signature: "degrees(rad)" },
    MathBuiltinSpec { name: "abs", aliases: &[], arity: 1, category: "numeric", signature: "abs(x)" },
    MathBuiltinSpec { name: "floor", aliases: &[], arity: 1, category: "numeric", signature: "floor(x)" },
    MathBuiltinSpec { name: "ceil", aliases: &["fceil"], arity: 1, category: "numeric", signature: "ceil(x)" },
    MathBuiltinSpec { name: "round", aliases: &[], arity: 1, category: "numeric", signature: "round(x)" },
    MathBuiltinSpec { name: "trunc", aliases: &[], arity: 1, category: "numeric", signature: "trunc(x)" },
    MathBuiltinSpec { name: "frac", aliases: &[], arity: 1, category: "numeric", signature: "frac(x)" },
    MathBuiltinSpec { name: "sign", aliases: &[], arity: 1, category: "numeric", signature: "sign(x)" },
    MathBuiltinSpec { name: "square", aliases: &[], arity: 1, category: "numeric", signature: "square(x)" },
    MathBuiltinSpec { name: "sqrt", aliases: &[], arity: 1, category: "numeric", signature: "sqrt(x)" },
    MathBuiltinSpec { name: "exp", aliases: &[], arity: 1, category: "numeric", signature: "exp(x)" },
    MathBuiltinSpec { name: "ln", aliases: &["loge"], arity: 1, category: "numeric", signature: "ln(x)" },
    MathBuiltinSpec { name: "log10", aliases: &[], arity: 1, category: "numeric", signature: "log10(x)" },
    MathBuiltinSpec { name: "log2", aliases: &[], arity: 1, category: "numeric", signature: "log2(x)" },
    MathBuiltinSpec { name: "saturate", aliases: &[], arity: 1, category: "numeric", signature: "saturate(x)" },
    MathBuiltinSpec { name: "min", aliases: &[], arity: 2, category: "comparison", signature: "min(a, b)" },
    MathBuiltinSpec { name: "max", aliases: &[], arity: 2, category: "comparison", signature: "max(a, b)" },
    MathBuiltinSpec { name: "pow", aliases: &["power"], arity: 2, category: "numeric", signature: "pow(base, exp)" },
    MathBuiltinSpec { name: "fmod", aliases: &["mod"], arity: 2, category: "numeric", signature: "fmod(a, b)" },
    MathBuiltinSpec { name: "clamp", aliases: &[], arity: 3, category: "comparison", signature: "clamp(x, min, max)" },
    MathBuiltinSpec { name: "lerp", aliases: &[], arity: 3, category: "interpolation", signature: "lerp(a, b, t)" },
    MathBuiltinSpec { name: "select", aliases: &[], arity: 3, category: "logic", signature: "select(cond, if_true, if_false)" },
    MathBuiltinSpec { name: "vector", aliases: &["vec", "vect"], arity: 3, category: "vector", signature: "vector(x, y, z)" },
    MathBuiltinSpec { name: "dot", aliases: &[], arity: 2, category: "vector", signature: "dot(u, v)" },
    MathBuiltinSpec { name: "cross", aliases: &[], arity: 2, category: "vector", signature: "cross(u, v)" },
    MathBuiltinSpec { name: "length", aliases: &["vsize"], arity: 1, category: "vector", signature: "length(v)" },
    MathBuiltinSpec { name: "distance", aliases: &[], arity: 2, category: "vector", signature: "distance(u, v)" },
    MathBuiltinSpec { name: "normalize", aliases: &[], arity: 1, category: "vector", signature: "normalize(v)" },
    MathBuiltinSpec { name: "getx", aliases: &[], arity: 1, category: "vector", signature: "getx(v)" },
    MathBuiltinSpec { name: "gety", aliases: &[], arity: 1, category: "vector", signature: "gety(v)" },
    MathBuiltinSpec { name: "getz", aliases: &[], arity: 1, category: "vector", signature: "getz(v)" },
];

/// Returns the catalog of built-in functions supported by `MathExpression`.
pub const fn math_expression_builtins() -> &'static [MathBuiltinSpec] {
    MATH_BUILTIN_SPECS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuiltinFunc {
    // 单参数值函数
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sind,
    Cosd,
    Tand,
    DegToRad,
    RadToDeg,
    Abs,
    Floor,
    Ceil,
    Round,
    Trunc,
    Frac,
    Sign,
    Square,
    Sqrt,
    Exp,
    Ln,
    Log10,
    Log2,
    Saturate,
    // 双参数值函数
    Min,
    Max,
    Pow,
    Atan2,
    Fmod,
    // 三参数值函数
    Clamp,
    Lerp,
    // 条件选择
    Select,
    // 向量函数
    Vector,
    Dot,
    Cross,
    Length,
    Distance,
    Normalize,
    GetX,
    GetY,
    GetZ,
}

impl BuiltinFunc {
    fn lookup(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        Some(match lower.as_str() {
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" | "arcsin" => Self::Asin,
            "acos" | "arccos" => Self::Acos,
            "atan" | "arctan" => Self::Atan,
            "sind" => Self::Sind,
            "cosd" => Self::Cosd,
            "tand" => Self::Tand,
            "d2r" | "radians" => Self::DegToRad,
            "r2d" | "degrees" => Self::RadToDeg,
            "abs" => Self::Abs,
            "floor" => Self::Floor,
            "ceil" | "fceil" => Self::Ceil,
            "round" => Self::Round,
            "trunc" => Self::Trunc,
            "frac" => Self::Frac,
            "sign" => Self::Sign,
            "square" => Self::Square,
            "sqrt" => Self::Sqrt,
            "exp" => Self::Exp,
            "ln" | "loge" => Self::Ln,
            "log10" => Self::Log10,
            "log2" => Self::Log2,
            "saturate" => Self::Saturate,
            "min" => Self::Min,
            "max" => Self::Max,
            "pow" | "power" => Self::Pow,
            "atan2" => Self::Atan2,
            "fmod" | "mod" => Self::Fmod,
            "clamp" => Self::Clamp,
            "lerp" => Self::Lerp,
            "select" => Self::Select,
            "vector" | "vec" | "vect" => Self::Vector,
            "dot" => Self::Dot,
            "cross" => Self::Cross,
            "length" | "vsize" => Self::Length,
            "distance" => Self::Distance,
            "normalize" => Self::Normalize,
            "getx" => Self::GetX,
            "gety" => Self::GetY,
            "getz" => Self::GetZ,
            _ => return None,
        })
    }

    const fn arity(self) -> usize {
        match self {
            Self::Sin
            | Self::Cos
            | Self::Tan
            | Self::Asin
            | Self::Acos
            | Self::Atan
            | Self::Sind
            | Self::Cosd
            | Self::Tand
            | Self::DegToRad
            | Self::RadToDeg
            | Self::Abs
            | Self::Floor
            | Self::Ceil
            | Self::Round
            | Self::Trunc
            | Self::Frac
            | Self::Sign
            | Self::Square
            | Self::Sqrt
            | Self::Exp
            | Self::Ln
            | Self::Log10
            | Self::Log2
            | Self::Saturate
            | Self::Length
            | Self::Normalize
            | Self::GetX
            | Self::GetY
            | Self::GetZ => 1,
            Self::Min
            | Self::Max
            | Self::Pow
            | Self::Atan2
            | Self::Fmod
            | Self::Dot
            | Self::Cross
            | Self::Distance => 2,
            Self::Clamp | Self::Lerp | Self::Select | Self::Vector => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ExprNode {
    Number(f64),
    Bool(bool),
    Input(usize),
    Unary {
        op: UnaryOp,
        operand: usize,
    },
    Binary {
        op: BinaryOp,
        lhs: usize,
        rhs: usize,
    },
    Call1 {
        func: BuiltinFunc,
        arg0: usize,
    },
    Call2 {
        func: BuiltinFunc,
        arg0: usize,
        arg1: usize,
    },
    Call3 {
        func: BuiltinFunc,
        arg0: usize,
        arg1: usize,
        arg2: usize,
    },
}

/// 已校验且类型完备的数学表达式。
#[derive(Clone, Debug, PartialEq)]
pub struct MathExpression {
    source: String,
    equation: Option<equation::Equation>,
    inputs: Box<[MathExprInput]>,
    output_type: MathExprType,
    nodes: Box<[ExprNode]>,
    root: usize,
}

impl MathExpression {
    /// 解析并静态检查数学表达式，同时推导所有动态输入引脚与输出引脚类型。
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.len() > MAX_MATH_EXPRESSION_BYTES {
            return Err(format!(
                "数学表达式过长，最多允许 {MAX_MATH_EXPRESSION_BYTES} 字节"
            ));
        }
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err("数学表达式不能为空".into());
        }
        let (tokens, equation) = if let Some((left, right)) = equation::split(trimmed) {
            let (tokens, equation) = equation::lower(left, right)?;
            (tokens, Some(equation))
        } else {
            (tokenize(trimmed)?, None)
        };
        let mut parser = Parser {
            tokens: &tokens,
            pos: 0,
            nodes: Vec::new(),
            input_names: Vec::new(),
        };
        if let Some(eq) = &equation {
            if tokens
                .iter()
                .any(|t| matches!(t, Token::Ident(name) if name == &eq.label))
            {
                return Err(format!("等式右侧不能引用输出变量 {}", eq.label));
            }
            // 提前为 x 分配第一个求值槽，其他输入仍按首次出现顺序分配。
            if tokens
                .iter()
                .any(|t| matches!(t, Token::Ident(name) if name == "x"))
            {
                parser.intern_input("x")?;
            }
        }
        let root = parser.parse_expression(0)?;
        if parser.pos != parser.tokens.len() {
            return Err(format!(
                "数学表达式存在多余符号：{}",
                parser.tokens[parser.pos].describe()
            ));
        }
        let mut checker = TypeChecker {
            nodes: &parser.nodes,
            input_names: &parser.input_names,
            input_types: vec![None; parser.input_names.len()],
        };
        let root_ty = checker.infer(root)?;
        let output_type = root_ty.unwrap_or(MathExprType::Number);
        if equation.is_some() && output_type != MathExprType::Number {
            return Err("数学等式结果必须是数值".into());
        }
        let input_types = checker.input_types;
        let inputs = parser
            .input_names
            .into_iter()
            .zip(input_types)
            .map(|(name, ty)| MathExprInput {
                name,
                data_type: ty.unwrap_or(MathExprType::Number),
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Ok(Self {
            source: source.to_owned(),
            equation,
            inputs,
            output_type,
            nodes: parser.nodes.into_boxed_slice(),
            root,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// 数学等式的排版文本。保留原始 source 用于编辑和持久化。
    pub fn equation_latex(&self) -> Option<&str> {
        self.equation.as_ref().map(|eq| eq.latex.as_str())
    }

    pub fn output_label(&self) -> &str {
        self.equation
            .as_ref()
            .map_or(MATH_EXPRESSION_OUTPUT_PIN_LABEL, |eq| eq.label.as_str())
    }

    pub fn inputs(&self) -> &[MathExprInput] {
        &self.inputs
    }

    pub fn output_type(&self) -> MathExprType {
        self.output_type
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// 返回表达式语法树根节点索引，供寄存器字节码编译器只读展平。
    pub fn ir_root(&self) -> usize {
        self.root
    }

    /// 按索引只读读取语法树节点视图（零堆分配），供字节码编译器展平。
    pub fn ir_node(&self, index: usize) -> Option<MathIrNode> {
        let node = self.nodes.get(index)?;
        Some(match *node {
            ExprNode::Number(v) => MathIrNode::Number(v),
            ExprNode::Bool(b) => MathIrNode::Bool(b),
            ExprNode::Input(slot) => MathIrNode::Input(slot),
            ExprNode::Unary { op, operand } => MathIrNode::Unary {
                op: match op {
                    UnaryOp::Neg => MathIrUnaryOp::Neg,
                    UnaryOp::Pos => MathIrUnaryOp::Pos,
                    UnaryOp::Not => MathIrUnaryOp::Not,
                },
                operand,
            },
            ExprNode::Binary { op, lhs, rhs } => MathIrNode::Binary {
                op: match op {
                    BinaryOp::Add => MathIrBinaryOp::Add,
                    BinaryOp::Sub => MathIrBinaryOp::Sub,
                    BinaryOp::Mul => MathIrBinaryOp::Mul,
                    BinaryOp::Div => MathIrBinaryOp::Div,
                    BinaryOp::Rem => MathIrBinaryOp::Rem,
                    BinaryOp::Pow => MathIrBinaryOp::Pow,
                    BinaryOp::Lt => MathIrBinaryOp::Lt,
                    BinaryOp::Gt => MathIrBinaryOp::Gt,
                    BinaryOp::Le => MathIrBinaryOp::Le,
                    BinaryOp::Ge => MathIrBinaryOp::Ge,
                    BinaryOp::Eq => MathIrBinaryOp::Eq,
                    BinaryOp::Ne => MathIrBinaryOp::Ne,
                    BinaryOp::And => MathIrBinaryOp::And,
                    BinaryOp::Or => MathIrBinaryOp::Or,
                    BinaryOp::Xor => MathIrBinaryOp::Xor,
                },
                lhs,
                rhs,
            },
            ExprNode::Call1 { func, arg0 } => MathIrNode::Call1 {
                func: map_builtin(func),
                arg0,
            },
            ExprNode::Call2 { func, arg0, arg1 } => MathIrNode::Call2 {
                func: map_builtin(func),
                arg0,
                arg1,
            },
            ExprNode::Call3 {
                func,
                arg0,
                arg1,
                arg2,
            } => MathIrNode::Call3 {
                func: map_builtin(func),
                arg0,
                arg1,
                arg2,
            },
        })
    }

    /// 生成对应的蓝图动态引脚签名（所有推导输入引脚 + 唯一输出引脚 `result`）。
    pub fn pin_definitions(&self) -> Vec<PinDefinition> {
        let mut pins = Vec::with_capacity(self.inputs.len() + 1);
        for input in &self.inputs {
            pins.push(PinDefinition {
                id: std::borrow::Cow::Owned(input.name.clone()),
                label: std::borrow::Cow::Owned(input.name.clone()),
                data_type: input.data_type.pin_type(),
                direction: PinDirection::Input,
                port: None,
            });
        }
        pins.push(PinDefinition {
            id: std::borrow::Cow::Borrowed(MATH_EXPRESSION_OUTPUT_PIN_ID),
            label: std::borrow::Cow::Owned(self.output_label().to_owned()),
            data_type: self.output_type.pin_type(),
            direction: PinDirection::Output,
            port: None,
        });
        pins
    }

    /// 使用按 `self.inputs()` 顺序预读取好的值切片进行纯求值。
    pub fn eval_with_values(
        &self,
        input_values: &[MathValue],
        mut step: impl FnMut() -> Result<(), String>,
    ) -> Result<MathValue, String> {
        if input_values.len() != self.inputs.len() {
            return Err(format!(
                "数学表达式输入参数数量不匹配：需要 {} 个，实际 {} 个",
                self.inputs.len(),
                input_values.len()
            ));
        }
        self.eval_node(self.root, input_values, &mut step)
    }

    /// 纯求值执行。每次节点求值前调用 `step` 以受运行时预算约束。
    pub fn eval(
        &self,
        mut read_input: impl FnMut(&str, MathExprType) -> Result<MathValue, String>,
        step: impl FnMut() -> Result<(), String>,
    ) -> Result<MathValue, String> {
        let mut input_values = Vec::with_capacity(self.inputs.len());
        for input in &self.inputs {
            input_values.push(read_input(&input.name, input.data_type)?);
        }
        self.eval_with_values(&input_values, step)
    }

    fn eval_node(
        &self,
        index: usize,
        inputs: &[MathValue],
        step: &mut impl FnMut() -> Result<(), String>,
    ) -> Result<MathValue, String> {
        step()?;
        match self.nodes[index] {
            ExprNode::Number(n) => Ok(MathValue::Number(n)),
            ExprNode::Bool(b) => Ok(MathValue::Boolean(b)),
            ExprNode::Input(slot) => Ok(inputs[slot]),
            ExprNode::Unary { op, operand } => {
                let value = self.eval_node(operand, inputs, step)?;
                match (op, value) {
                    (UnaryOp::Pos, MathValue::Number(v)) => Ok(MathValue::Number(v)),
                    (UnaryOp::Pos, MathValue::Vector(v)) => Ok(MathValue::Vector(v)),
                    (UnaryOp::Neg, MathValue::Number(v)) => checked_num(-v),
                    (UnaryOp::Neg, MathValue::Vector(v)) => checked_vec([-v[0], -v[1], -v[2]]),
                    (UnaryOp::Not, MathValue::Boolean(b)) => Ok(MathValue::Boolean(!b)),
                    _ => Err("数学表达式一元运算类型不匹配".into()),
                }
            }
            ExprNode::Binary { op, lhs, rhs } => {
                // 逻辑与/或支持短路求值，避免无意义计算或除零。
                if op == BinaryOp::And {
                    let MathValue::Boolean(left) = self.eval_node(lhs, inputs, step)? else {
                        return Err("&& 左侧需要布尔值".into());
                    };
                    if !left {
                        return Ok(MathValue::Boolean(false));
                    }
                    let MathValue::Boolean(right) = self.eval_node(rhs, inputs, step)? else {
                        return Err("&& 右侧需要布尔值".into());
                    };
                    return Ok(MathValue::Boolean(right));
                }
                if op == BinaryOp::Or {
                    let MathValue::Boolean(left) = self.eval_node(lhs, inputs, step)? else {
                        return Err("|| 左侧需要布尔值".into());
                    };
                    if left {
                        return Ok(MathValue::Boolean(true));
                    }
                    let MathValue::Boolean(right) = self.eval_node(rhs, inputs, step)? else {
                        return Err("|| 右侧需要布尔值".into());
                    };
                    return Ok(MathValue::Boolean(right));
                }
                let left = self.eval_node(lhs, inputs, step)?;
                let right = self.eval_node(rhs, inputs, step)?;
                eval_binary(op, left, right)
            }
            ExprNode::Call1 { func, arg0 } => {
                let a = self.eval_node(arg0, inputs, step)?;
                eval_call1(func, a)
            }
            ExprNode::Call2 { func, arg0, arg1 } => {
                let a = self.eval_node(arg0, inputs, step)?;
                let b = self.eval_node(arg1, inputs, step)?;
                eval_call2(func, a, b)
            }
            ExprNode::Call3 {
                func,
                arg0,
                arg1,
                arg2,
            } => {
                let a = self.eval_node(arg0, inputs, step)?;
                if func == BuiltinFunc::Select {
                    let MathValue::Boolean(cond) = a else {
                        return Err("select 第一个参数需要布尔值".into());
                    };
                    return self.eval_node(if cond { arg1 } else { arg2 }, inputs, step);
                }
                let b = self.eval_node(arg1, inputs, step)?;
                let c = self.eval_node(arg2, inputs, step)?;
                eval_call3(func, a, b, c)
            }
        }
    }
}

/// 零堆分配计算数学表达式动态签名的费用上界，供增量预检与 `SignatureRecipe::shape_upper` 使用。
pub fn math_expression_shape_upper(source: &str) -> Result<SignatureShape, DefinitionError> {
    if source.len() > MAX_MATH_EXPRESSION_BYTES {
        return Err(DefinitionError::Budget);
    }
    if let Some((left, right)) = equation::split(source) {
        // 每个输入至少占右侧一个字母。规范化只去掉下标花括号，绝不增加名称字节数。
        let inputs = right
            .bytes()
            .filter(u8::is_ascii_alphabetic)
            .count()
            .min(MAX_MATH_EXPRESSION_INPUTS) as u64;
        let input_bytes = right.len().min(inputs as usize * MAX_MATH_IDENTIFIER_BYTES) as u64;
        return Ok(SignatureShape {
            pins: inputs + 1,
            inputs,
            outputs: 1,
            id_bytes: input_bytes + MATH_EXPRESSION_OUTPUT_PIN_ID.len() as u64,
            label_bytes: input_bytes + left.len().min(MAX_MATH_IDENTIFIER_BYTES) as u64,
            generated_work: inputs + 1,
        });
    }
    let bytes = source.as_bytes();
    let mut index = 0usize;
    let mut inputs = 0u64;
    let mut id_bytes = 0u64;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let ident = &source[start..index];
            // 跳过后面的空白，若紧跟 '(' 则是函数调用，不是输入引脚。
            let mut look = index;
            while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let is_call = look < bytes.len() && bytes[look] == b'(';
            let is_const = matches!(ident, "true" | "false" | "pi" | "PI");
            if !is_call && !is_const {
                // 重复变量可能先用完数量上界，后续首次出现的长名称仍需计费。
                inputs = (inputs + 1).min(MAX_MATH_EXPRESSION_INPUTS as u64);
                id_bytes += ident.len().min(MAX_MATH_IDENTIFIER_BYTES) as u64;
            }
        } else {
            index += 1;
        }
    }
    Ok(SignatureShape {
        pins: inputs + 1,
        inputs,
        outputs: 1,
        id_bytes: id_bytes + MATH_EXPRESSION_OUTPUT_PIN_ID.len() as u64,
        label_bytes: id_bytes + MATH_EXPRESSION_OUTPUT_PIN_LABEL.len() as u64,
        generated_work: inputs + 1,
    })
}

/// 映射内部内建函数枚举到只读 IR 视图枚举。
const fn map_builtin(func: BuiltinFunc) -> MathIrBuiltin {
    match func {
        BuiltinFunc::Sin => MathIrBuiltin::Sin,
        BuiltinFunc::Cos => MathIrBuiltin::Cos,
        BuiltinFunc::Tan => MathIrBuiltin::Tan,
        BuiltinFunc::Asin => MathIrBuiltin::Asin,
        BuiltinFunc::Acos => MathIrBuiltin::Acos,
        BuiltinFunc::Atan => MathIrBuiltin::Atan,
        BuiltinFunc::Sind => MathIrBuiltin::Sind,
        BuiltinFunc::Cosd => MathIrBuiltin::Cosd,
        BuiltinFunc::Tand => MathIrBuiltin::Tand,
        BuiltinFunc::DegToRad => MathIrBuiltin::DegToRad,
        BuiltinFunc::RadToDeg => MathIrBuiltin::RadToDeg,
        BuiltinFunc::Abs => MathIrBuiltin::Abs,
        BuiltinFunc::Floor => MathIrBuiltin::Floor,
        BuiltinFunc::Ceil => MathIrBuiltin::Ceil,
        BuiltinFunc::Round => MathIrBuiltin::Round,
        BuiltinFunc::Trunc => MathIrBuiltin::Trunc,
        BuiltinFunc::Frac => MathIrBuiltin::Frac,
        BuiltinFunc::Sign => MathIrBuiltin::Sign,
        BuiltinFunc::Square => MathIrBuiltin::Square,
        BuiltinFunc::Sqrt => MathIrBuiltin::Sqrt,
        BuiltinFunc::Exp => MathIrBuiltin::Exp,
        BuiltinFunc::Ln => MathIrBuiltin::Ln,
        BuiltinFunc::Log10 => MathIrBuiltin::Log10,
        BuiltinFunc::Log2 => MathIrBuiltin::Log2,
        BuiltinFunc::Saturate => MathIrBuiltin::Saturate,
        BuiltinFunc::Min => MathIrBuiltin::Min,
        BuiltinFunc::Max => MathIrBuiltin::Max,
        BuiltinFunc::Pow => MathIrBuiltin::Pow,
        BuiltinFunc::Atan2 => MathIrBuiltin::Atan2,
        BuiltinFunc::Fmod => MathIrBuiltin::Fmod,
        BuiltinFunc::Clamp => MathIrBuiltin::Clamp,
        BuiltinFunc::Lerp => MathIrBuiltin::Lerp,
        BuiltinFunc::Select => MathIrBuiltin::Select,
        BuiltinFunc::Vector => MathIrBuiltin::Vector,
        BuiltinFunc::Dot => MathIrBuiltin::Dot,
        BuiltinFunc::Cross => MathIrBuiltin::Cross,
        BuiltinFunc::Length => MathIrBuiltin::Length,
        BuiltinFunc::Distance => MathIrBuiltin::Distance,
        BuiltinFunc::Normalize => MathIrBuiltin::Normalize,
        BuiltinFunc::GetX => MathIrBuiltin::GetX,
        BuiltinFunc::GetY => MathIrBuiltin::GetY,
        BuiltinFunc::GetZ => MathIrBuiltin::GetZ,
    }
}

fn checked_num(value: f64) -> Result<MathValue, String> {
    if value.is_finite() {
        Ok(MathValue::Number(value))
    } else {
        Err("数学表达式产生非有限数值（NaN 或无穷大）".into())
    }
}

fn checked_vec(value: [f64; 3]) -> Result<MathValue, String> {
    if value.iter().all(|v| v.is_finite()) {
        Ok(MathValue::Vector(value))
    } else {
        Err("数学表达式向量运算产生非有限数值".into())
    }
}

fn eval_binary(op: BinaryOp, left: MathValue, right: MathValue) -> Result<MathValue, String> {
    use MathValue as V;
    match (op, left, right) {
        (BinaryOp::Add, V::Number(a), V::Number(b)) => checked_num(a + b),
        (BinaryOp::Sub, V::Number(a), V::Number(b)) => checked_num(a - b),
        (BinaryOp::Mul, V::Number(a), V::Number(b)) => checked_num(a * b),
        (BinaryOp::Div, V::Number(a), V::Number(b)) => {
            if b == 0.0 {
                return Err("数学表达式除以 0".into());
            }
            checked_num(a / b)
        }
        (BinaryOp::Rem, V::Number(a), V::Number(b)) => {
            if b == 0.0 {
                return Err("数学表达式取模除数为 0".into());
            }
            checked_num(a % b)
        }
        (BinaryOp::Pow, V::Number(a), V::Number(b)) => checked_num(a.powf(b)),
        (BinaryOp::Add, V::Vector(a), V::Vector(b)) => {
            checked_vec([a[0] + b[0], a[1] + b[1], a[2] + b[2]])
        }
        (BinaryOp::Sub, V::Vector(a), V::Vector(b)) => {
            checked_vec([a[0] - b[0], a[1] - b[1], a[2] - b[2]])
        }
        (BinaryOp::Mul, V::Vector(v), V::Number(s))
        | (BinaryOp::Mul, V::Number(s), V::Vector(v)) => {
            checked_vec([v[0] * s, v[1] * s, v[2] * s])
        }
        (BinaryOp::Div, V::Vector(v), V::Number(s)) => {
            if s == 0.0 {
                return Err("数学表达式向量除以 0".into());
            }
            checked_vec([v[0] / s, v[1] / s, v[2] / s])
        }
        (BinaryOp::Lt, V::Number(a), V::Number(b)) => Ok(V::Boolean(a < b)),
        (BinaryOp::Gt, V::Number(a), V::Number(b)) => Ok(V::Boolean(a > b)),
        (BinaryOp::Le, V::Number(a), V::Number(b)) => Ok(V::Boolean(a <= b)),
        (BinaryOp::Ge, V::Number(a), V::Number(b)) => Ok(V::Boolean(a >= b)),
        (BinaryOp::Eq, V::Number(a), V::Number(b)) => Ok(V::Boolean(a == b)),
        (BinaryOp::Ne, V::Number(a), V::Number(b)) => Ok(V::Boolean(a != b)),
        (BinaryOp::Eq, V::Boolean(a), V::Boolean(b)) => Ok(V::Boolean(a == b)),
        (BinaryOp::Ne, V::Boolean(a), V::Boolean(b)) => Ok(V::Boolean(a != b)),
        (BinaryOp::Eq, V::Vector(a), V::Vector(b)) => Ok(V::Boolean(a == b)),
        (BinaryOp::Ne, V::Vector(a), V::Vector(b)) => Ok(V::Boolean(a != b)),
        (BinaryOp::Xor, V::Boolean(a), V::Boolean(b)) => Ok(V::Boolean(a ^ b)),
        _ => Err("数学表达式二元运算类型不匹配".into()),
    }
}

fn eval_call1(func: BuiltinFunc, a: MathValue) -> Result<MathValue, String> {
    match (func, a) {
        (BuiltinFunc::Sin, MathValue::Number(x)) => checked_num(x.sin()),
        (BuiltinFunc::Cos, MathValue::Number(x)) => checked_num(x.cos()),
        (BuiltinFunc::Tan, MathValue::Number(x)) => checked_num(x.tan()),
        (BuiltinFunc::Asin, MathValue::Number(x)) => {
            if !(-1.0..=1.0).contains(&x) {
                return Err("asin 参数必须在 [-1, 1] 范围内".into());
            }
            checked_num(x.asin())
        }
        (BuiltinFunc::Acos, MathValue::Number(x)) => {
            if !(-1.0..=1.0).contains(&x) {
                return Err("acos 参数必须在 [-1, 1] 范围内".into());
            }
            checked_num(x.acos())
        }
        (BuiltinFunc::Atan, MathValue::Number(x)) => checked_num(x.atan()),
        (BuiltinFunc::Sind, MathValue::Number(x)) => checked_num(x.to_radians().sin()),
        (BuiltinFunc::Cosd, MathValue::Number(x)) => checked_num(x.to_radians().cos()),
        (BuiltinFunc::Tand, MathValue::Number(x)) => checked_num(x.to_radians().tan()),
        (BuiltinFunc::DegToRad, MathValue::Number(x)) => checked_num(x.to_radians()),
        (BuiltinFunc::RadToDeg, MathValue::Number(x)) => checked_num(x.to_degrees()),
        (BuiltinFunc::Abs, MathValue::Number(x)) => checked_num(x.abs()),
        (BuiltinFunc::Floor, MathValue::Number(x)) => checked_num(x.floor()),
        (BuiltinFunc::Ceil, MathValue::Number(x)) => checked_num(x.ceil()),
        (BuiltinFunc::Round, MathValue::Number(x)) => checked_num(x.round()),
        (BuiltinFunc::Trunc, MathValue::Number(x)) => checked_num(x.trunc()),
        (BuiltinFunc::Frac, MathValue::Number(x)) => checked_num(x - x.floor()),
        (BuiltinFunc::Sign, MathValue::Number(x)) => {
            checked_num(if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            })
        }
        (BuiltinFunc::Square, MathValue::Number(x)) => checked_num(x * x),
        (BuiltinFunc::Sqrt, MathValue::Number(x)) => {
            if x < 0.0 {
                return Err("sqrt 参数不能为负数".into());
            }
            checked_num(x.sqrt())
        }
        (BuiltinFunc::Exp, MathValue::Number(x)) => checked_num(x.exp()),
        (BuiltinFunc::Ln, MathValue::Number(x)) => {
            if x <= 0.0 {
                return Err("ln 参数必须大于 0".into());
            }
            checked_num(x.ln())
        }
        (BuiltinFunc::Log10, MathValue::Number(x)) => {
            if x <= 0.0 {
                return Err("log10 参数必须大于 0".into());
            }
            checked_num(x.log10())
        }
        (BuiltinFunc::Log2, MathValue::Number(x)) => {
            if x <= 0.0 {
                return Err("log2 参数必须大于 0".into());
            }
            checked_num(x.log2())
        }
        (BuiltinFunc::Saturate, MathValue::Number(x)) => checked_num(x.clamp(0.0, 1.0)),
        (BuiltinFunc::Length, MathValue::Vector(v)) => {
            checked_num((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
        }
        (BuiltinFunc::Normalize, MathValue::Vector(v)) => {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len == 0.0 || !len.is_finite() {
                return Err("normalize 不能对零向量归一化".into());
            }
            checked_vec([v[0] / len, v[1] / len, v[2] / len])
        }
        (BuiltinFunc::GetX, MathValue::Vector(v)) => checked_num(v[0]),
        (BuiltinFunc::GetY, MathValue::Vector(v)) => checked_num(v[1]),
        (BuiltinFunc::GetZ, MathValue::Vector(v)) => checked_num(v[2]),
        _ => Err("数学表达式函数参数类型不匹配".into()),
    }
}

fn eval_call2(func: BuiltinFunc, a: MathValue, b: MathValue) -> Result<MathValue, String> {
    match (func, a, b) {
        (BuiltinFunc::Min, MathValue::Number(x), MathValue::Number(y)) => checked_num(x.min(y)),
        (BuiltinFunc::Max, MathValue::Number(x), MathValue::Number(y)) => checked_num(x.max(y)),
        (BuiltinFunc::Pow, MathValue::Number(x), MathValue::Number(y)) => checked_num(x.powf(y)),
        (BuiltinFunc::Atan2, MathValue::Number(y), MathValue::Number(x)) => {
            checked_num(y.atan2(x))
        }
        (BuiltinFunc::Fmod, MathValue::Number(x), MathValue::Number(y)) => {
            if y == 0.0 {
                return Err("fmod 除数不能为 0".into());
            }
            checked_num(x % y)
        }
        (BuiltinFunc::Dot, MathValue::Vector(u), MathValue::Vector(v)) => {
            checked_num(u[0] * v[0] + u[1] * v[1] + u[2] * v[2])
        }
        (BuiltinFunc::Cross, MathValue::Vector(u), MathValue::Vector(v)) => checked_vec([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]),
        (BuiltinFunc::Distance, MathValue::Vector(u), MathValue::Vector(v)) => {
            let dx = u[0] - v[0];
            let dy = u[1] - v[1];
            let dz = u[2] - v[2];
            checked_num((dx * dx + dy * dy + dz * dz).sqrt())
        }
        _ => Err("数学表达式双参函数参数类型不匹配".into()),
    }
}

fn eval_call3(
    func: BuiltinFunc,
    a: MathValue,
    b: MathValue,
    c: MathValue,
) -> Result<MathValue, String> {
    match (func, a, b, c) {
        (
            BuiltinFunc::Clamp,
            MathValue::Number(v),
            MathValue::Number(lo),
            MathValue::Number(hi),
        ) => {
            let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
            checked_num(v.clamp(min_v, max_v))
        }
        (
            BuiltinFunc::Lerp,
            MathValue::Number(x),
            MathValue::Number(y),
            MathValue::Number(alpha),
        ) => checked_num(x + (y - x) * alpha),
        (
            BuiltinFunc::Vector,
            MathValue::Number(x),
            MathValue::Number(y),
            MathValue::Number(z),
        ) => checked_vec([x, y, z]),
        _ => Err("数学表达式三参函数参数类型不匹配".into()),
    }
}

// ---------------------------------------------------------------------------
// 词法分析器
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    Bang,
    Caret,
    LParen,
    RParen,
    Comma,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    BangEq,
    AndAnd,
    OrOr,
}

impl Token {
    fn describe(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Ident(s) => s.clone(),
            Self::Plus => "+".into(),
            Self::Minus => "-".into(),
            Self::Star => "*".into(),
            Self::StarStar => "**".into(),
            Self::Slash => "/".into(),
            Self::Percent => "%".into(),
            Self::Bang => "!".into(),
            Self::Caret => "^".into(),
            Self::LParen => "(".into(),
            Self::RParen => ")".into(),
            Self::Comma => ",".into(),
            Self::Lt => "<".into(),
            Self::Gt => ">".into(),
            Self::Le => "<=".into(),
            Self::Ge => ">=".into(),
            Self::EqEq => "==".into(),
            Self::BangEq => "!=".into(),
            Self::AndAnd => "&&".into(),
            Self::OrOr => "||".into(),
        }
    }
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let bytes = source.as_bytes();
    let mut index = 0usize;
    let mut tokens = Vec::new();
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        if tokens.len() >= MAX_MATH_EXPRESSION_NODES * 2 {
            return Err("数学表达式过于复杂，超出语法单元上限".into());
        }
        if byte.is_ascii_digit()
            || (byte == b'.' && index + 1 < bytes.len() && bytes[index + 1].is_ascii_digit())
        {
            let start = index;
            let mut has_dot = byte == b'.';
            index += 1;
            while index < bytes.len() {
                let c = bytes[index];
                if c.is_ascii_digit() {
                    index += 1;
                } else if c == b'.' && !has_dot {
                    has_dot = true;
                    index += 1;
                } else {
                    break;
                }
            }
            if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                let exp_start = index;
                index += 1;
                if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
                    index += 1;
                }
                let digits_start = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if index == digits_start {
                    return Err(format!("无效的科学计数法字面量：{}", &source[start..=exp_start]));
                }
            }
            if index < bytes.len() && (bytes[index].is_ascii_alphabetic() || bytes[index] == b'_') {
                return Err("标识符不能以数字开头".into());
            }
            let text = &source[start..index];
            let value = text
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("无效的数值字面量：{text}"))?;
            tokens.push(Token::Number(value));
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let ident = &source[start..index];
            if ident.len() > MAX_MATH_IDENTIFIER_BYTES {
                return Err(format!(
                    "变量或函数名过长（最多 {MAX_MATH_IDENTIFIER_BYTES} 字节）：{ident}"
                ));
            }
            tokens.push(Token::Ident(ident.to_owned()));
            continue;
        }
        let next = bytes.get(index + 1).copied();
        match (byte, next) {
            (b'*', Some(b'*')) => {
                tokens.push(Token::StarStar);
                index += 2;
            }
            (b'<', Some(b'=')) => {
                tokens.push(Token::Le);
                index += 2;
            }
            (b'>', Some(b'=')) => {
                tokens.push(Token::Ge);
                index += 2;
            }
            (b'=', Some(b'=')) => {
                tokens.push(Token::EqEq);
                index += 2;
            }
            (b'!', Some(b'=')) => {
                tokens.push(Token::BangEq);
                index += 2;
            }
            (b'&', Some(b'&')) => {
                tokens.push(Token::AndAnd);
                index += 2;
            }
            (b'|', Some(b'|')) => {
                tokens.push(Token::OrOr);
                index += 2;
            }
            (b'+', Some(b'+')) | (b'-', Some(b'-')) => {
                return Err("数学表达式不支持自增/自减运算符 ++ 或 --".into());
            }
            (b'<', Some(b'<')) | (b'>', Some(b'>')) => {
                return Err("数学表达式不支持位移运算符 << 或 >>".into());
            }
            (b'+', _) => {
                tokens.push(Token::Plus);
                index += 1;
            }
            (b'-', _) => {
                tokens.push(Token::Minus);
                index += 1;
            }
            (b'*', _) => {
                tokens.push(Token::Star);
                index += 1;
            }
            (b'/', _) => {
                tokens.push(Token::Slash);
                index += 1;
            }
            (b'%', _) => {
                tokens.push(Token::Percent);
                index += 1;
            }
            (b'!', _) => {
                tokens.push(Token::Bang);
                index += 1;
            }
            (b'^', _) => {
                tokens.push(Token::Caret);
                index += 1;
            }
            (b'(', _) => {
                tokens.push(Token::LParen);
                index += 1;
            }
            (b')', _) => {
                tokens.push(Token::RParen);
                index += 1;
            }
            (b',', _) => {
                tokens.push(Token::Comma);
                index += 1;
            }
            (b'<', _) => {
                tokens.push(Token::Lt);
                index += 1;
            }
            (b'>', _) => {
                tokens.push(Token::Gt);
                index += 1;
            }
            (b'?', _) | (b':', _) => {
                return Err("数学表达式不支持三元运算符 ?:，请改用 select(cond, a, b)".into());
            }
            (b'&', _) | (b'|', _) => {
                return Err("数学表达式不支持按位运算符 & 或 |，逻辑运算请使用 && 或 ||".into());
            }
            (b'[', _) | (b']', _) => {
                return Err("数学表达式不支持下标运算符 []".into());
            }
            _ => {
                let ch = source[index..].chars().next().unwrap_or('?');
                return Err(format!("数学表达式包含不支持的字符：{ch}"));
            }
        }
    }
    Ok(tokens)
}

// ---------------------------------------------------------------------------
// 递归下降语法分析器
// ---------------------------------------------------------------------------

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    nodes: Vec<ExprNode>,
    input_names: Vec<String>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn push_node(&mut self, node: ExprNode) -> Result<usize, String> {
        if self.nodes.len() >= MAX_MATH_EXPRESSION_NODES {
            return Err(format!(
                "数学表达式节点过多，最多允许 {MAX_MATH_EXPRESSION_NODES} 个运算节点"
            ));
        }
        let id = self.nodes.len();
        self.nodes.push(node);
        Ok(id)
    }

    fn check_depth(depth: usize) -> Result<(), String> {
        if depth > MAX_MATH_EXPRESSION_DEPTH {
            return Err(format!(
                "数学表达式嵌套过深（当前 {depth} 层），最多允许 {MAX_MATH_EXPRESSION_DEPTH} 层"
            ));
        }
        Ok(())
    }

    fn intern_input(&mut self, name: &str) -> Result<usize, String> {
        if name == MATH_EXPRESSION_OUTPUT_PIN_ID {
            return Err(format!(
                "变量名不能使用保留输出引脚名称 {MATH_EXPRESSION_OUTPUT_PIN_ID}"
            ));
        }
        if let Some(slot) = self.input_names.iter().position(|n| n == name) {
            return Ok(slot);
        }
        if self.input_names.len() >= MAX_MATH_EXPRESSION_INPUTS {
            return Err(format!(
                "数学表达式输入变量过多，最多允许 {MAX_MATH_EXPRESSION_INPUTS} 个"
            ));
        }
        let slot = self.input_names.len();
        self.input_names.push(name.to_owned());
        Ok(slot)
    }

    fn parse_expression(&mut self, depth: usize) -> Result<usize, String> {
        self.parse_or(depth)
    }

    // 仅在实际进入子表达式（括号、函数调用、一元或幂递归）时增加嵌套深度。
    fn precedence_depth(&self, depth: usize) -> usize {
        depth
    }

    fn parse_or(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let next = self.precedence_depth(depth);
        let mut lhs = self.parse_xor(next)?;
        while matches!(self.peek(), Some(Token::OrOr)) {
            self.pos += 1;
            let rhs = self.parse_xor(next)?;
            lhs = self.push_node(ExprNode::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
            })?;
        }
        Ok(lhs)
    }

    fn parse_xor(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let next = self.precedence_depth(depth);
        let mut lhs = self.parse_and(next)?;
        while matches!(self.peek(), Some(Token::Caret)) {
            self.pos += 1;
            let rhs = self.parse_and(next)?;
            lhs = self.push_node(ExprNode::Binary {
                op: BinaryOp::Xor,
                lhs,
                rhs,
            })?;
        }
        Ok(lhs)
    }

    fn parse_and(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let next = self.precedence_depth(depth);
        let mut lhs = self.parse_equality(next)?;
        while matches!(self.peek(), Some(Token::AndAnd)) {
            self.pos += 1;
            let rhs = self.parse_equality(next)?;
            lhs = self.push_node(ExprNode::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            })?;
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let next = self.precedence_depth(depth);
        let mut lhs = self.parse_relational(next)?;
        while let Some(op) = match self.peek() {
            Some(Token::EqEq) => Some(BinaryOp::Eq),
            Some(Token::BangEq) => Some(BinaryOp::Ne),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_relational(next)?;
            lhs = self.push_node(ExprNode::Binary { op, lhs, rhs })?;
        }
        Ok(lhs)
    }

    fn parse_relational(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let next = self.precedence_depth(depth);
        let mut lhs = self.parse_additive(next)?;
        while let Some(op) = match self.peek() {
            Some(Token::Lt) => Some(BinaryOp::Lt),
            Some(Token::Gt) => Some(BinaryOp::Gt),
            Some(Token::Le) => Some(BinaryOp::Le),
            Some(Token::Ge) => Some(BinaryOp::Ge),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_additive(next)?;
            lhs = self.push_node(ExprNode::Binary { op, lhs, rhs })?;
        }
        Ok(lhs)
    }

    fn parse_additive(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let mut lhs = self.parse_multiplicative(self.precedence_depth(depth))?;
        while let Some(op) = match self.peek() {
            Some(Token::Plus) => Some(BinaryOp::Add),
            Some(Token::Minus) => Some(BinaryOp::Sub),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_multiplicative(self.precedence_depth(depth))?;
            lhs = self.push_node(ExprNode::Binary { op, lhs, rhs })?;
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let mut lhs = self.parse_unary(self.precedence_depth(depth))?;
        while let Some(op) = match self.peek() {
            Some(Token::Star) => Some(BinaryOp::Mul),
            Some(Token::Slash) => Some(BinaryOp::Div),
            Some(Token::Percent) => Some(BinaryOp::Rem),
            _ => None,
        } {
            self.pos += 1;
            let rhs = self.parse_unary(self.precedence_depth(depth))?;
            lhs = self.push_node(ExprNode::Binary { op, lhs, rhs })?;
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        match self.peek() {
            Some(Token::Minus) => {
                self.pos += 1;
                let operand = self.parse_unary(depth + 1)?;
                self.push_node(ExprNode::Unary {
                    op: UnaryOp::Neg,
                    operand,
                })
            }
            Some(Token::Plus) => {
                self.pos += 1;
                let operand = self.parse_unary(depth + 1)?;
                self.push_node(ExprNode::Unary {
                    op: UnaryOp::Pos,
                    operand,
                })
            }
            Some(Token::Bang) => {
                self.pos += 1;
                let operand = self.parse_unary(depth + 1)?;
                self.push_node(ExprNode::Unary {
                    op: UnaryOp::Not,
                    operand,
                })
            }
            _ => self.parse_power(self.precedence_depth(depth)),
        }
    }

    fn parse_power(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let lhs = self.parse_primary(self.precedence_depth(depth))?;
        if matches!(self.peek(), Some(Token::StarStar)) {
            self.pos += 1;
            let rhs = self.parse_unary(depth + 1)?;
            return self.push_node(ExprNode::Binary {
                op: BinaryOp::Pow,
                lhs,
                rhs,
            });
        }
        Ok(lhs)
    }

    fn parse_primary(&mut self, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        match self.peek().cloned() {
            Some(Token::Number(n)) => {
                self.pos += 1;
                self.push_node(ExprNode::Number(n))
            }
            Some(Token::Ident(name)) => {
                self.pos += 1;
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.parse_call(&name, depth + 1)
                } else {
                    match name.as_str() {
                        "true" => self.push_node(ExprNode::Bool(true)),
                        "false" => self.push_node(ExprNode::Bool(false)),
                        "pi" | "PI" => self.push_node(ExprNode::Number(std::f64::consts::PI)),
                        _ => {
                            let slot = self.intern_input(&name)?;
                            self.push_node(ExprNode::Input(slot))
                        }
                    }
                }
            }
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.parse_expression(depth + 1)?;
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return Err("缺少匹配的右括号 )".into());
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(other) => Err(format!("此处不应出现符号：{}", other.describe())),
            None => Err("数学表达式不完整，缺少操作数".into()),
        }
    }

    fn parse_call(&mut self, name: &str, depth: usize) -> Result<usize, String> {
        Self::check_depth(depth)?;
        let func = BuiltinFunc::lookup(name)
            .ok_or_else(|| format!("未知的数学函数：{name}"))?;
        // 消费 '('
        self.pos += 1;
        let mut args = Vec::new();
        if !matches!(self.peek(), Some(Token::RParen)) {
            loop {
                args.push(self.parse_expression(depth + 1)?);
                if matches!(self.peek(), Some(Token::Comma)) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if !matches!(self.peek(), Some(Token::RParen)) {
            return Err(format!("函数 {name} 调用缺少右括号 )"));
        }
        self.pos += 1;
        let expected = func.arity();
        if args.len() != expected {
            return Err(format!(
                "函数 {name} 需要 {expected} 个参数，但传入了 {} 个",
                args.len()
            ));
        }
        match args.as_slice() {
            [arg0] => self.push_node(ExprNode::Call1 { func, arg0: *arg0 }),
            [arg0, arg1] => self.push_node(ExprNode::Call2 {
                func,
                arg0: *arg0,
                arg1: *arg1,
            }),
            [arg0, arg1, arg2] => self.push_node(ExprNode::Call3 {
                func,
                arg0: *arg0,
                arg1: *arg1,
                arg2: *arg2,
            }),
            _ => unreachable!("arity checked"),
        }
    }
}

// ---------------------------------------------------------------------------
// 静态类型推导与检查
// ---------------------------------------------------------------------------

struct TypeChecker<'a> {
    nodes: &'a [ExprNode],
    input_names: &'a [String],
    input_types: Vec<Option<MathExprType>>,
}

impl TypeChecker<'_> {
    fn constrain_node(&mut self, index: usize, expected: MathExprType) -> Result<(), String> {
        match self.nodes[index] {
            ExprNode::Input(slot) => {
                if let Some(current) = self.input_types[slot] {
                    if current != expected {
                        return Err(format!(
                            "变量 {} 类型冲突：已推导为{}，但此处需要{}",
                            self.input_names[slot],
                            current.label(),
                            expected.label()
                        ));
                    }
                } else {
                    self.input_types[slot] = Some(expected);
                }
                Ok(())
            }
            ExprNode::Unary {
                op: UnaryOp::Pos | UnaryOp::Neg,
                operand,
            } => self.constrain_node(operand, expected),
            ExprNode::Call3 {
                func: BuiltinFunc::Select,
                arg1,
                arg2,
                ..
            } => {
                self.constrain_node(arg1, expected)?;
                self.constrain_node(arg2, expected)
            }
            _ => Ok(()),
        }
    }

    fn require(&mut self, index: usize, expected: MathExprType, context: &str) -> Result<(), String> {
        let actual = self.infer(index)?;
        match actual {
            Some(ty) if ty == expected => Ok(()),
            Some(ty) => Err(format!(
                "{context}需要{}类型，但实际为{}类型",
                expected.label(),
                ty.label()
            )),
            None => self.constrain_node(index, expected),
        }
    }

    fn infer(&mut self, index: usize) -> Result<Option<MathExprType>, String> {
        match self.nodes[index] {
            ExprNode::Number(_) => Ok(Some(MathExprType::Number)),
            ExprNode::Bool(_) => Ok(Some(MathExprType::Boolean)),
            ExprNode::Input(slot) => Ok(self.input_types[slot]),
            ExprNode::Unary { op, operand } => match op {
                UnaryOp::Not => {
                    self.require(operand, MathExprType::Boolean, "逻辑非 !")?;
                    Ok(Some(MathExprType::Boolean))
                }
                UnaryOp::Neg | UnaryOp::Pos => match self.infer(operand)? {
                    Some(MathExprType::Boolean) => Err("一元 +/- 不支持布尔类型".into()),
                    other => Ok(other),
                },
            },
            ExprNode::Binary { op, lhs, rhs } => self.infer_binary(op, lhs, rhs),
            ExprNode::Call1 { func, arg0 } => match func {
                BuiltinFunc::Length | BuiltinFunc::GetX | BuiltinFunc::GetY | BuiltinFunc::GetZ => {
                    self.require(arg0, MathExprType::Vector, "向量函数")?;
                    Ok(Some(MathExprType::Number))
                }
                BuiltinFunc::Normalize => {
                    self.require(arg0, MathExprType::Vector, "normalize")?;
                    Ok(Some(MathExprType::Vector))
                }
                _ => {
                    self.require(arg0, MathExprType::Number, "数学函数")?;
                    Ok(Some(MathExprType::Number))
                }
            },
            ExprNode::Call2 { func, arg0, arg1 } => match func {
                BuiltinFunc::Dot | BuiltinFunc::Distance => {
                    self.require(arg0, MathExprType::Vector, "向量函数")?;
                    self.require(arg1, MathExprType::Vector, "向量函数")?;
                    Ok(Some(MathExprType::Number))
                }
                BuiltinFunc::Cross => {
                    self.require(arg0, MathExprType::Vector, "cross")?;
                    self.require(arg1, MathExprType::Vector, "cross")?;
                    Ok(Some(MathExprType::Vector))
                }
                _ => {
                    self.require(arg0, MathExprType::Number, "数学函数")?;
                    self.require(arg1, MathExprType::Number, "数学函数")?;
                    Ok(Some(MathExprType::Number))
                }
            },
            ExprNode::Call3 {
                func,
                arg0,
                arg1,
                arg2,
            } => match func {
                BuiltinFunc::Select => {
                    self.require(arg0, MathExprType::Boolean, "select 条件")?;
                    let left = self.infer(arg1)?;
                    let right = self.infer(arg2)?;
                    match (left, right) {
                        (Some(a), Some(b)) if a == b => Ok(Some(a)),
                        (Some(a), Some(b)) => Err(format!(
                            "select 两个分支类型不一致：{} 与 {}",
                            a.label(),
                            b.label()
                        )),
                        (Some(ty), None) => {
                            self.constrain_node(arg2, ty)?;
                            Ok(Some(ty))
                        }
                        (None, Some(ty)) => {
                            self.constrain_node(arg1, ty)?;
                            Ok(Some(ty))
                        }
                        (None, None) => Ok(None),
                    }
                }
                BuiltinFunc::Vector => {
                    self.require(arg0, MathExprType::Number, "vector 分量")?;
                    self.require(arg1, MathExprType::Number, "vector 分量")?;
                    self.require(arg2, MathExprType::Number, "vector 分量")?;
                    Ok(Some(MathExprType::Vector))
                }
                BuiltinFunc::Clamp | BuiltinFunc::Lerp => {
                    self.require(arg0, MathExprType::Number, "数学函数")?;
                    self.require(arg1, MathExprType::Number, "数学函数")?;
                    self.require(arg2, MathExprType::Number, "数学函数")?;
                    Ok(Some(MathExprType::Number))
                }
                _ => unreachable!("invalid 3-arg function"),
            },
        }
    }

    fn infer_binary(
        &mut self,
        op: BinaryOp,
        lhs: usize,
        rhs: usize,
    ) -> Result<Option<MathExprType>, String> {
        match op {
            BinaryOp::And | BinaryOp::Or => {
                self.require(lhs, MathExprType::Boolean, "逻辑运算符")?;
                self.require(rhs, MathExprType::Boolean, "逻辑运算符")?;
                Ok(Some(MathExprType::Boolean))
            }
            BinaryOp::Xor => {
                let left = self.infer(lhs)?;
                let right = self.infer(rhs)?;
                if matches!(left, Some(MathExprType::Number))
                    || matches!(right, Some(MathExprType::Number))
                {
                    return Err("^ 用于布尔异或；幂运算请使用 ** 或 pow(a, b)".into());
                }
                self.require(lhs, MathExprType::Boolean, "布尔异或 ^")?;
                self.require(rhs, MathExprType::Boolean, "布尔异或 ^")?;
                Ok(Some(MathExprType::Boolean))
            }
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge => {
                self.require(lhs, MathExprType::Number, "比较运算符")?;
                self.require(rhs, MathExprType::Number, "比较运算符")?;
                Ok(Some(MathExprType::Boolean))
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                let left = self.infer(lhs)?;
                let right = self.infer(rhs)?;
                match (left, right) {
                    (Some(a), Some(b)) if a == b => Ok(Some(MathExprType::Boolean)),
                    (Some(a), Some(b)) => Err(format!(
                        "相等比较两侧类型不一致：{} 与 {}",
                        a.label(),
                        b.label()
                    )),
                    (Some(ty), None) => {
                        self.constrain_node(rhs, ty)?;
                        Ok(Some(MathExprType::Boolean))
                    }
                    (None, Some(ty)) => {
                        self.constrain_node(lhs, ty)?;
                        Ok(Some(MathExprType::Boolean))
                    }
                    (None, None) => {
                        self.constrain_node(lhs, MathExprType::Number)?;
                        self.constrain_node(rhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Boolean))
                    }
                }
            }
            BinaryOp::Rem | BinaryOp::Pow => {
                self.require(lhs, MathExprType::Number, "算术运算符")?;
                self.require(rhs, MathExprType::Number, "算术运算符")?;
                Ok(Some(MathExprType::Number))
            }
            BinaryOp::Add | BinaryOp::Sub => {
                let left = self.infer(lhs)?;
                let right = self.infer(rhs)?;
                match (left, right) {
                    (Some(MathExprType::Boolean), _) | (_, Some(MathExprType::Boolean)) => {
                        Err("加减运算符不支持布尔类型".into())
                    }
                    (Some(MathExprType::Vector), Some(MathExprType::Vector)) => {
                        Ok(Some(MathExprType::Vector))
                    }
                    (Some(MathExprType::Vector), None) => {
                        self.constrain_node(rhs, MathExprType::Vector)?;
                        Ok(Some(MathExprType::Vector))
                    }
                    (None, Some(MathExprType::Vector)) => {
                        self.constrain_node(lhs, MathExprType::Vector)?;
                        Ok(Some(MathExprType::Vector))
                    }
                    (Some(MathExprType::Vector), Some(MathExprType::Number))
                    | (Some(MathExprType::Number), Some(MathExprType::Vector)) => {
                        Err("向量不能直接与标量相加减".into())
                    }
                    (Some(MathExprType::Number), None) => {
                        self.constrain_node(rhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Number))
                    }
                    (None, Some(MathExprType::Number)) => {
                        self.constrain_node(lhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Number))
                    }
                    (Some(MathExprType::Number), Some(MathExprType::Number)) => {
                        Ok(Some(MathExprType::Number))
                    }
                    (None, None) => {
                        self.constrain_node(lhs, MathExprType::Number)?;
                        self.constrain_node(rhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Number))
                    }
                }
            }
            BinaryOp::Mul => {
                let left = self.infer(lhs)?;
                let right = self.infer(rhs)?;
                match (left, right) {
                    (Some(MathExprType::Boolean), _) | (_, Some(MathExprType::Boolean)) => {
                        Err("乘法运算符不支持布尔类型".into())
                    }
                    (Some(MathExprType::Vector), Some(MathExprType::Vector)) => {
                        Err("向量相乘请使用 dot(a, b) 或 cross(a, b)".into())
                    }
                    (Some(MathExprType::Vector), None) => {
                        self.constrain_node(rhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Vector))
                    }
                    (None, Some(MathExprType::Vector)) => {
                        self.constrain_node(lhs, MathExprType::Number)?;
                        Ok(Some(MathExprType::Vector))
                    }
                    (Some(MathExprType::Vector), Some(MathExprType::Number))
                    | (Some(MathExprType::Number), Some(MathExprType::Vector)) => {
                        Ok(Some(MathExprType::Vector))
                    }
                    _ => {
                        // 两侧已经推导过。重复遍历左子树会使连续乘积的工作量呈指数增长。
                        if left.is_none() {
                            self.constrain_node(lhs, MathExprType::Number)?;
                        }
                        if right.is_none() {
                            self.constrain_node(rhs, MathExprType::Number)?;
                        }
                        Ok(Some(MathExprType::Number))
                    }
                }
            }
            BinaryOp::Div => {
                let left = self.infer(lhs)?;
                let right = self.infer(rhs)?;
                match (left, right) {
                    (Some(MathExprType::Boolean), _) | (_, Some(MathExprType::Boolean)) => {
                        Err("除法运算符不支持布尔类型".into())
                    }
                    (_, Some(MathExprType::Vector)) => Err("向量不能作为除数".into()),
                    (Some(MathExprType::Vector), _) => {
                        self.require(rhs, MathExprType::Number, "向量除法标量")?;
                        Ok(Some(MathExprType::Vector))
                    }
                    _ => {
                        if left.is_none() {
                            self.constrain_node(lhs, MathExprType::Number)?;
                        }
                        if right.is_none() {
                            self.constrain_node(rhs, MathExprType::Number)?;
                        }
                        Ok(Some(MathExprType::Number))
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_num(expr: &str, vars: &[(&str, f64)]) -> f64 {
        let parsed = MathExpression::parse(expr).unwrap();
        let value = parsed
            .eval(
                |name, _| {
                    let v = vars.iter().find(|(k, _)| *k == name).map_or(0.0, |(_, v)| *v);
                    Ok(MathValue::Number(v))
                },
                || Ok(()),
            )
            .unwrap();
        let MathValue::Number(n) = value else {
            panic!("expected Number, got {value:?}");
        };
        n
    }

    #[test]
    fn parses_ue_style_expression_and_deduplicates_inputs_in_order() {
        let expr = MathExpression::parse("(1 + x) * sin(myVar) - 2.4 / (x + 1)").unwrap();
        assert_eq!(expr.output_type(), MathExprType::Number);
        assert_eq!(
            expr.inputs(),
            &[
                MathExprInput {
                    name: "x".into(),
                    data_type: MathExprType::Number,
                },
                MathExprInput {
                    name: "myVar".into(),
                    data_type: MathExprType::Number,
                },
            ]
        );
        let result = eval_num(
            "(1 + x) * sin(myVar) - 2.4 / (x + 1)",
            &[("x", 3.0), ("myVar", std::f64::consts::FRAC_PI_2)],
        );
        assert!((result - (4.0 * 1.0 - 2.4 / 4.0)).abs() < 1e-12);
    }

    #[test]
    fn infers_boolean_and_vector_types_and_evaluates_correctly() {
        let cmp = MathExpression::parse("a > 10 && !flag").unwrap();
        assert_eq!(cmp.output_type(), MathExprType::Boolean);
        assert_eq!(cmp.inputs()[0].data_type, MathExprType::Number);
        assert_eq!(cmp.inputs()[1].data_type, MathExprType::Boolean);
        let value = cmp
            .eval(
                |name, _| match name {
                    "a" => Ok(MathValue::Number(12.0)),
                    "flag" => Ok(MathValue::Boolean(false)),
                    _ => unreachable!(),
                },
                || Ok(()),
            )
            .unwrap();
        assert_eq!(value, MathValue::Boolean(true));

        let vec_expr = MathExpression::parse("length(vector(x, y, 0) * 2)").unwrap();
        assert_eq!(vec_expr.output_type(), MathExprType::Number);
        let len = eval_num("length(vector(x, y, 0) * 2)", &[("x", 3.0), ("y", 4.0)]);
        assert!((len - 10.0).abs() < 1e-12);

        let dot_expr = MathExpression::parse("dot(u, v) + 1").unwrap();
        assert_eq!(dot_expr.inputs()[0].data_type, MathExprType::Vector);
        assert_eq!(dot_expr.inputs()[1].data_type, MathExprType::Vector);
        assert_eq!(dot_expr.output_type(), MathExprType::Number);
    }

    #[test]
    fn supports_builtin_math_functions_and_precedence() {
        assert!((eval_num("2 + 3 * 4", &[]) - 14.0).abs() < 1e-12);
        assert!((eval_num("2 ** 3 ** 2", &[]) - 512.0).abs() < 1e-12);
        assert!((eval_num("clamp(x, 0, 10)", &[("x", 15.0)]) - 10.0).abs() < 1e-12);
        assert!((eval_num("lerp(10, 20, 0.25)", &[]) - 12.5).abs() < 1e-12);
        assert!((eval_num("select(x > 0, x, -x)", &[("x", -7.0)]) - 7.0).abs() < 1e-12);
        assert!((eval_num("sin(d2r(90)) + cos(pi)", &[]) - 0.0).abs() < 1e-12);
    }

    #[test]
    fn rejects_invalid_syntax_type_conflicts_and_runtime_errors() {
        for bad in [
            "",
            "   ",
            "1 +",
            "(a + b",
            "1a + 2",
            "a ? b : c",
            "a & b",
            "a++",
            "unknownFunc(1)",
            "sin(1, 2)",
            "x && (x + 1)",
            "2 ^ 3",
            "result + 1",
        ] {
            assert!(MathExpression::parse(bad).is_err(), "should fail: {bad}");
        }
        let div0 = MathExpression::parse("1 / x").unwrap();
        assert!(div0.eval(|_, _| Ok(MathValue::Number(0.0)), || Ok(())).is_err());
    }

    #[test]
    fn parses_moderately_nested_procedural_expressions_without_false_depth_error() {
        for expr in [
            "max(abs(h - 2), abs(k + 1)) + select(sign(abs(a) - 0.05) + 1 > 0, 0, 99)",
            "min((-b - sqrt(max(d, 0))) / (2 * a), (-b + sqrt(max(d, 0))) / (2 * a))",
        ] {
            assert!(MathExpression::parse(expr).is_ok(), "should parse: {expr}");
        }
        // Even the type-invalid variant reported by users must fail on type check, not depth.
        let type_err = MathExpression::parse(
            "max(abs(h - 2), abs(k + 1)) + select(sign(abs(a) - 0.05) + 1, 0, 99)",
        )
        .unwrap_err();
        assert!(!type_err.contains("嵌套过深"), "unexpected depth error: {type_err}");
        let val = eval_num(
            "min((-b - sqrt(max(d, 0))) / (2 * a), (-b + sqrt(max(d, 0))) / (2 * a))",
            &[("a", 1.0), ("b", -2.0), ("d", 16.0)],
        );
        assert!((val - (-1.0)).abs() < 1e-12);
        let too_deep = format!("{}x{}", "(".repeat(34), ")".repeat(34));
        let err = MathExpression::parse(&too_deep).unwrap_err();
        assert!(err.contains("嵌套过深"), "unexpected error: {err}");
    }

    #[test]
    fn shape_upper_bounds_actual_emitted_pins() {
        for src in [
            DEFAULT_MATH_EXPRESSION,
            "(1 + x) * sin(myVar) - 2.4 / (x + 1)",
            "a > 10 && !flag",
            "clamp(v, 0, 1) + pi",
        ] {
            let parsed = MathExpression::parse(src).unwrap();
            let pins = parsed.pin_definitions();
            let upper = math_expression_shape_upper(src).unwrap();
            assert!(upper.pins >= pins.len() as u64, "{src}");
            assert!(
                upper.inputs
                    >= pins
                        .iter()
                        .filter(|p| p.direction == PinDirection::Input)
                        .count() as u64
            );
            assert_eq!(upper.outputs, 1);
            assert!(upper.id_bytes >= pins.iter().map(|p| p.id.len() as u64).sum::<u64>());
            assert!(upper.label_bytes >= pins.iter().map(|p| p.label.len() as u64).sum::<u64>());
        }
    }
}
