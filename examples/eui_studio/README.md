# EUI Studio

声明式 EUI 组件库文档、实时交互演练场与能力展示台。

## 功能概览

- 覆盖 `eui` 与 `eui_components` 常用控件、布局容器、数据展示、反馈浮层及实验室页面（含 Frame 7 种官方视觉特效、BorderBeam、MathFormula、SVG 矢量图）。
- 支持浅色 / 深色 / 跟随系统主题与紧凑 / 标准 / 舒适密度切换。
- 支持 DevTools 风格 `Inspect It`（`⌘⇧C`）元素拾取、属性抽屉与 JSON 导出。
- 支持可选的 XML / CSS 热重载（`EUI_STUDIO_HOT_RELOAD=1`、`EUI_STUDIO_UI_DIR=<path>`）。

## 运行与测试

```bash
cargo run --locked -p eui_studio
cargo test --locked -p eui_studio
cargo check --locked --target wasm32-unknown-unknown -p eui_studio
```

## Web（wasm32）启动与打包

前置条件：已安装 `rustup target add wasm32-unknown-unknown` 与 `trunk`（`cargo install trunk`）。

### 开发预览（热重载）

```bash
cd examples/eui_studio
trunk serve --locked --address 127.0.0.1 --port 18091 index.html
```

启动后在浏览器访问 `http://127.0.0.1:18091/`（首次运行 `trunk` 会按锁文件版本下载匹配的 `wasm-bindgen`）。

### 构建静态产物并本地托管

```bash
cd examples/eui_studio
trunk build --locked --dist ./dist index.html
python3 -m http.server 18091 --bind 127.0.0.1 --directory ./dist
```

如需更小体积与更流畅性能的发布构建，可加上 `--release`：

```bash
cd examples/eui_studio
trunk build --locked --release --dist ./dist index.html
```
