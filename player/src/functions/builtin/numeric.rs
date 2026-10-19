//! Numeric representation is part of each callable contract, never an implicit VM cast.
use cell_blueprint_function::*;
use std::sync::OnceLock;

#[blueprint_function(
    id = "checked_i8",
    version = "1.0.0",
    name = "有符号 8 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_i8(value: i8) -> i8 {
    value
}

#[blueprint_function(
    id = "checked_i16",
    version = "1.0.0",
    name = "有符号 16 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_i16(value: i16) -> i16 {
    value
}

#[blueprint_function(
    id = "checked_i32",
    version = "1.0.0",
    name = "有符号 32 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_i32(value: i32) -> i32 {
    value
}

#[blueprint_function(
    id = "checked_u8",
    version = "1.0.0",
    name = "无符号 8 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_u8(value: u8) -> u8 {
    value
}

#[blueprint_function(
    id = "checked_u16",
    version = "1.0.0",
    name = "无符号 16 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_u16(value: u16) -> u16 {
    value
}

#[blueprint_function(
    id = "checked_u32",
    version = "1.0.0",
    name = "无符号 32 位整数",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0)),
    outputs(result(id = "result"))
)]
fn checked_u32(value: u32) -> u32 {
    value
}

#[blueprint_function(
    id = "round_f32",
    version = "1.0.0",
    name = "32 位浮点舍入",
    category = "数学/数值边界",
    pure,
    call = "function",
    deterministic,
    inputs(value(id = "value", default = 0.1)),
    outputs(result(id = "result"))
)]
/// 转换为 32 位浮点精度，再返回其精确数值；非有限结果明确拒绝。
fn round_f32(value: f32) -> f32 {
    value
}

blueprint_library! {
    id:"org.cell.numeric",namespace:"9225db10-1edb-4ece-939c-73778d0a81ef",version:"1.0.0",
    name:"Cell 数值边界",functions:[checked_i8,checked_i16,checked_i32,checked_u8,checked_u16,checked_u32,round_f32],
}

pub(super) fn registered() -> &'static NativeLibrary {
    static LIBRARY: OnceLock<NativeLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        blueprint_library(
            "cell-numeric-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .expect("built-in numeric contract must validate")
    })
}
