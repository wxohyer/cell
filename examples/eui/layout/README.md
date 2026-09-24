# EUI 布局组件示例

`eui_layout_example` 是一个自包含的窗口化案例，用于验证 EUI 布局组件的声明式组合。
界面结构和视觉样式分别位于：

- [`ui/layout_demo.eui.xml`](ui/layout_demo.eui.xml)
- [`ui/layout_demo.eui.css`](ui/layout_demo.eui.css)

Rust 代码只负责：

- 解析 XML/CSS；
- 建立 `UiRuntime`；
- 同步 `bind` 与 `on-click`；
- 通过 `eui_winit` 复用 winit + wgpu 窗口装配。

## 运行

```bash
cargo run -p layout
```

也可以按 manifest 路径运行：

```bash
cargo run --manifest-path examples/eui/layout/Cargo.toml
```

## 覆盖范围

示例覆盖以下布局组件：

| 组件 | 声明标签 | 说明 |
| --- | --- | --- |
| `Panel` | `<Panel>` | 可滚动的保留式垂直容器 |
| `DockPanel` | `<DockPanel>` | Top/Bottom/Left/Right/Center 分栏与拖拽分割线 |
| `VBox` | `<VBox>` | 纵向线性布局 |
| `HBox` | `<HBox>` | 横向线性布局 |
| `GridPanel` | `<GridPanel>` | 按 `row` / `column` 排列 |
| `UniformGridPanel` | `<UniformGridPanel>` | 等尺寸单元格网格 |
| `SizeBox` | `<SizeBox>` | 宽高与最小/最大尺寸约束 |
| `Canvas` | `<Canvas>` | 可缩放内容画布 |
| `TabView` | `<TabView>` | 多页布局切换 |

`Frame` / `FrameContainer` 用于背景、边框与圆角，不参与布局语义。

## 验证

```bash
cargo test --manifest-path examples/eui/layout/Cargo.toml
cargo check --manifest-path examples/eui/layout/Cargo.toml
```

测试会确认 XML/CSS 能构建出所有目标布局类型，并且首个逻辑帧可以生成可见网格。
视觉、拖拽和滚动行为仍需运行窗口程序检查。

## 边界

- 本目录不得修改 `examples/` 以外的项目。
- UI 默认使用声明模式；除非 EUI 声明式构建器尚不支持某类叶子控件，否则不在示例中
  手写 Widget 树。
- 示例只依赖 `eui`、`math`、`input` 和 `render`，不引入 `blueprint` 或 `blueprint_editor`。
