# Cell EUI Showcase

`ui_showcase` 是覆盖 [`eui`](../../../eui/README.md) 与
[`eui_components`](../../../eui_components/README.md) 的独立组件实验室。产品结构来自
[`design/products/cell-eui-showcase/`](../../../design/products/cell-eui-showcase/README.md)。

## 运行

```bash
cargo run -p ui_showcase
```

窗口默认使用 1600 × 1000 逻辑像素，最小尺寸为 1180 × 720。
视觉检查时可用 `UI_SHOWCASE_PAGE=composites cargo run -p ui_showcase` 直接打开指定分类；
可选值与左侧路由一致，例如 `general`、`data-entry`、`feedback`、`layout` 和
`diagnostics`。

## 分层

- `ui/showcase.eui.xml`：产品壳、导航、分类页和当前声明式控件示例；
- `ui/showcase.eui.css`：Cell 深色紧凑主题；
- `src/native.rs`：只通过 Rust API 提供的 EUI 控件，以及 `eui_components` 预览；
- `src/ui.rs`：路由、绑定、事件处理和真实宿主渲染指标。

自定义工厂仅属于示例应用，不会把 `eui_components` 或产品结构反向引入 `eui`。

## 验收证据

- `cargo test -p ui_showcase`：构建、路由和首帧几何；
- `cargo run -p ui_showcase`：桌面指针、键盘、浮层、滚动和视觉检查；
- Web 能力需要单独完成 `wasm32-unknown-unknown` 构建与浏览器检查；桌面运行不代表
  Web 已验收。
