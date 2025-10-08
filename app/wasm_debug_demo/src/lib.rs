use wasm_bindgen::prelude::*;
use web_sys::console;

#[wasm_bindgen(start)]
pub fn start() {
    console::log_1(&"🚀 WASM 模块已加载!".into());
    println!("Hello from Rust WASM!");

    // 调试输出
    let nums = vec![1, 2, 3, 4, 5];
    let sum: i32 = nums.iter().sum();
    dbg!(sum);

    greet("Rustacean");
}

#[wasm_bindgen]
pub fn greet(name: &str) {
    console::log_1(&format!("👋 Hello, {name}!").into());
}
