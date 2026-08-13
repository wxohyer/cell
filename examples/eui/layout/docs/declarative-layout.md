# 声明式布局案例

## 目标

本案例用一份 EUI XML 描述控件树，用一份 EUI CSS 描述布局容器和控件外观。Rust
侧只负责解析、绑定和窗口装配，从而把“界面长什么样”与“程序如何运行”分开。

## 文件职责

```text
examples/eui/layout/
├── Cargo.toml
├── src/
│   ├── main.rs
│   ├── lib.rs
│   ├── runtime.rs
│   └── ui.rs
└── ui/
    ├── layout_demo.eui.xml
    └── layout_demo.eui.css
```

- `layout_demo.eui.xml`：根节点为 `<SizeBox>`，内部使用 `DockPanel` 搭建窗口框架，
  再由 `TabView` 切换线性、网格和 Canvas/Frame 三个布局页。
- `layout_demo.eui.css`：所有颜色、间距、边框、分割线和 Tab 样式都集中在此。
- `ui.rs`：调用 `UiDocument::parse`、`StyleSheet::parse` 和 `document.build`，
  通过 `BuildOutput` 注册 id、绑定和命令。
- `runtime.rs`：不包含 UI 结构，只创建 winit 窗口、初始化 wgpu surface、采集输入，
  并把 `UiFrame` 渲染为 `UiMesh`。

## 声明式构建流程

```text
layout_demo.eui.xml
        |
        v
UiDocument::parse
        |
        +-- layout_demo.eui.css -> StyleSheet::parse
        v
document.build(styles, WidgetFactoryRegistry::new())
        |
        v
BuildOutput
  ├── take_root(): 控件树根
  ├── id(name):    稳定控件索引
  ├── bindings():  bind 元数据
  └── commands():   on-click 命令元数据
```

构建完成后，`UiScene::with_font` 把根控件封装为运行时场景，`UiRuntime` 统一驱动
measure、arrange 与渲染。

## 支持的声明式布局属性

### 通用

`padding` 和 `spacing` 可写在 XML 属性或 CSS 中。CSS 属性按选择器特异度和出现顺序
级联；行内 `style` 优先级最高。

### 关键属性

| 标签 | 属性 | 说明 |
| --- | --- | --- |
| `DockPanel` | `splitter-size` | 分割线宽度 |
| `DockPanel` 区域 | `size`, `min-size`, `max-size`, `resizable` | 区域尺寸与拖拽约束 |
| `GridPanel` 子节点 | `row`, `column` | 行 / 列索引 |
| `UniformGridPanel` | `columns` | 自动推导行数的等宽列数 |
| `SizeBox` | `width`, `height`, `min-width`, `min-height`, `max-width`, `max-height` | 尺寸约束 |
| `Canvas` | `content-size`, `view-origin`, `zoom`, `min-zoom`, `max-zoom` | 内容尺寸与缩放范围 |

## 绑定与命令

- `bind` 将控件值连接到 `BTreeMap<String, UiValue>`，默认属性由标签推导：
  `Label`/`Button`/`TextInput` 为文本，`Slider`/`InputNumber` 为数值，
  `Switch` 为布尔值。
- `on-click` 把命令名登记到 `CommandMap`，运行时在处理 `ButtonEvent::Clicked` 时
  按命令名更新 ViewModel。
- 本示例中的 `layout.gap` 同时被 `Slider` 和 `Label` 绑定，用于展示值捕获后写回
  多个控件。

## 为什么不把 `WrapBox` 放进 XML

`eui::layout` 提供 `WrapBox`，但当前 `declarative/builder.rs` 尚未注册内置
`<WrapBox>` 标签，且自定义 `WidgetFactoryRegistry` 面向叶子控件工厂，不能递归构建
容器子节点。因此本示例只覆盖声明式构建器已支持的布局标签，避免在案例中手写
Widget 树。若后续 builder 增加 `WrapBox`，应在同一变更中补充案例和文档。
