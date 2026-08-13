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
cargo run -p eui_test
```

Web 端使用仓库脚本：

```bash
./scripts/serve_web_eui_test.sh
```

详细说明见 [`app/web_eui_test/README.md`](../../app/web_eui_test/README.md)。

## 平台差异

- 桌面端可以使用原生窗口、文件系统和平台事件。
- Web 端必须使用浏览器可用 API，并避免阻塞主线程。
- `cfg(target_arch = "wasm32")` 分支应尽量保持在 runtime 或适配层。
