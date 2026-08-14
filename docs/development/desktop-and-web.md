# 桌面与 Web 开发

## Blueprint 编辑器

桌面端：

```bash
cargo run -p cell_blueprint
```

Web 端：

```bash
rustup target add wasm32-unknown-unknown
cd app/cell_blueprint
trunk serve
```

详细说明见 [`app/cell_blueprint/README.md`](../../app/cell_blueprint/README.md)。

## EUI 验证程序

桌面端：

```bash
cargo run -p widgets
```

当前工作区没有独立的 Web EUI showcase。EUI、Input 和 Blueprint 的 Web 兼容性通过
实际 WASM 目标编译验证：

```bash
cargo check -p eui -p input -p cell_blueprint --target wasm32-unknown-unknown
```

桌面控件示例见 [`examples/eui/widgets`](../../examples/eui/widgets/README.md)。

## 平台差异

- 桌面端可以使用原生窗口、文件系统和平台事件。
- Web 端必须使用浏览器可用 API，并避免阻塞主线程。
- `cfg(target_arch = "wasm32")` 分支应尽量保持在 runtime 或适配层。
