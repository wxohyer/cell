# 桌面与 Web 开发

## Cell Editor

桌面端：

```bash
cargo run -p cell_editor
```

Web 端：

```bash
cd app/cell_editor
trunk serve
```

Web 项目使用 IndexedDB 逻辑 `ProjectId`、Web Locks 单写者租约和 BroadcastChannel generation；
浏览器下载文件不等同于“保存项目”。

Blueprint、UI 和 Scene 编辑器均集成在此应用中。领域模型与运行时分别见
[`blueprint_editor`](../../blueprint_editor/README.md) 和 [`blueprint`](../../blueprint/README.md)。

## EUI 验证程序

桌面端：

```bash
cargo run -p widgets
```

EUI Showcase Web 端：

```bash
cd examples/eui/ui_showcase
trunk serve
```

EUI、Input、Blueprint 和 Showcase 的 Web 兼容性可通过实际 WASM 目标编译验证：

```bash
cargo check -p eui -p input -p cell_editor -p ui_showcase --target wasm32-unknown-unknown
```

桌面控件示例见 [`examples/eui/widgets`](../../examples/eui/widgets/README.md)。

## 平台差异

- 桌面端可以使用原生窗口、文件系统和平台事件。
- Web 端必须使用浏览器可用 API，并避免阻塞主线程。
- `cfg(target_arch = "wasm32")` 分支应尽量保持在 runtime 或适配层。
