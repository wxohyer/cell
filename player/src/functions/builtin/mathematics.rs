//! Deterministic scalar mathematics exposed through the existing LibraryCall contract.
use cell_blueprint_function::*;
use std::sync::OnceLock;
fn checked(value: f64) -> NodeResult<f64> {
    if value.is_finite() {
        Ok(if value == 0. { 0. } else { value })
    } else {
        Err(NodeError::business(
            "org.cell.math.domain",
            "结果不在有限实数范围",
        ))
    }
}
fn safe(value: f64) -> (f64, bool) {
    if value.is_finite() {
        (if value == 0. { 0. } else { value }, true)
    } else {
        (0., false)
    }
}

#[blueprint_function(
    id = "sin",
    version = "1.0.0",
    name = "正弦",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn sin(value: f64) -> NodeResult<f64> {
    checked(value.sin())
}

#[blueprint_function(
    id = "cos",
    version = "1.0.0",
    name = "余弦",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn cos(value: f64) -> NodeResult<f64> {
    checked(value.cos())
}

#[blueprint_function(
    id = "tan",
    version = "1.0.0",
    name = "正切",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn tan(value: f64) -> NodeResult<f64> {
    checked(value.tan())
}

#[blueprint_function(
    id = "exp",
    version = "1.0.0",
    name = "自然指数",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn exp(value: f64) -> NodeResult<f64> {
    checked(value.exp())
}

#[blueprint_function(
    id = "ln",
    version = "1.0.0",
    name = "自然对数",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn ln(value: f64) -> NodeResult<f64> {
    checked(value.ln())
}

#[blueprint_function(
    id = "sqrt",
    version = "1.0.0",
    name = "平方根",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn sqrt(value: f64) -> NodeResult<f64> {
    checked(value.sqrt())
}

#[blueprint_function(
    id = "abs",
    version = "1.0.0",
    name = "绝对值",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn abs(value: f64) -> NodeResult<f64> {
    checked(value.abs())
}

#[blueprint_function(
    id = "floor",
    version = "1.0.0",
    name = "向下取整",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn floor(value: f64) -> NodeResult<f64> {
    checked(value.floor())
}

#[blueprint_function(
    id = "ceil",
    version = "1.0.0",
    name = "向上取整",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn ceil(value: f64) -> NodeResult<f64> {
    checked(value.ceil())
}

#[blueprint_function(
    id = "degrees_to_radians",
    version = "1.0.0",
    name = "角度转弧度",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn degrees_to_radians(value: f64) -> NodeResult<f64> {
    checked(value.to_radians())
}

#[blueprint_function(
    id = "pow",
    version = "1.0.0",
    name = "实数乘方",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(
        base(id = "base", default = 1.0),
        exponent(id = "exponent", default = 1.0)
    ),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn pow(base: f64, exponent: f64) -> NodeResult<f64> {
    checked(
        if base == 0. && exponent <= 0. || base < 0. && exponent.fract() != 0. {
            f64::NAN
        } else {
            base.powf(exponent)
        },
    )
}

#[blueprint_function(
    id = "log",
    version = "1.0.0",
    name = "指定底数对数",
    category = "数学/函数",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 1.0), base(id = "base", default = 1.0)),
    outputs(result(id = "result")),
    errors(domain(
        id = "domain",
        name = "数值定义域错误",
        description = "输入或结果不在有限实数定义域"
    ))
)]
fn log(value: f64, base: f64) -> NodeResult<f64> {
    checked(if value > 0. && base > 0. && base != 1. {
        value.log(base)
    } else {
        f64::NAN
    })
}

#[blueprint_function(
    id = "try_divide",
    version = "1.0.0",
    name = "安全除法",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(lhs(id = "lhs", default = 1.0), rhs(id = "rhs", default = 1.0)),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_divide(lhs: f64, rhs: f64) -> (f64, bool) {
    safe(if rhs == 0. { f64::NAN } else { lhs / rhs })
}

#[blueprint_function(
    id = "try_multiply",
    version = "1.0.0",
    name = "安全乘法",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(lhs(id = "lhs", default = 1.0), rhs(id = "rhs", default = 1.0)),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_multiply(lhs: f64, rhs: f64) -> (f64, bool) {
    safe(lhs * rhs)
}

#[blueprint_function(
    id = "try_exp",
    version = "1.0.0",
    name = "安全指数",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 1.0)),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_exp(value: f64) -> (f64, bool) {
    safe(value.exp())
}

#[blueprint_function(
    id = "try_sqrt",
    version = "1.0.0",
    name = "安全平方根",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 1.0)),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_sqrt(value: f64) -> (f64, bool) {
    safe(value.sqrt())
}

#[blueprint_function(
    id = "try_log",
    version = "1.0.0",
    name = "安全对数",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 1.0), base(id = "base", default = 1.0)),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_log(value: f64, base: f64) -> (f64, bool) {
    safe(if value > 0. && base > 0. && base != 1. {
        value.log(base)
    } else {
        f64::NAN
    })
}

#[blueprint_function(
    id = "try_pow",
    version = "1.0.0",
    name = "安全实数乘方",
    category = "数学/安全采样",
    pure,
    call = "function",
    deterministic,
    inputs(
        base(id = "base", default = 1.0),
        exponent(id = "exponent", default = 1.0)
    ),
    outputs(result(id = "result"), valid(id = "valid"))
)]
fn try_pow(base: f64, exponent: f64) -> (f64, bool) {
    safe(
        if base == 0. && exponent <= 0. || base < 0. && exponent.fract() != 0. {
            f64::NAN
        } else {
            base.powf(exponent)
        },
    )
}

blueprint_library! {id:"org.cell.math",namespace:"5da8b71e-527f-42d6-a7ed-d16eb4e43b0e",version:"1.0.0",name:"Cell 通用数学",functions:[sin,cos,tan,exp,ln,sqrt,abs,floor,ceil,degrees_to_radians,pow,log,try_divide,try_multiply,try_exp,try_sqrt,try_log,try_pow],}
pub fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-math-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("built-in mathematics contract")
    })
}
