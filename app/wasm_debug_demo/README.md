# wasm_debug_demo

`wasm_debug_demo` 是最小 wasm-bindgen 调试程序，用于确认 Rust 模块加载、浏览器 console
输出和导出函数调用。

## 构建与运行

```bash
cd app/wasm_debug_demo
trunk serve
```

## 边界

该程序只验证 wasm 工具链，不代表 Cell 编辑器、EUI 或 WebGPU 的完整浏览器支持。

## 验证

```bash
cargo check -p wasm_debug_demo --target wasm32-unknown-unknown
```
