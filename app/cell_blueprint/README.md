# cell_blueprint

`cell_blueprint` 是桌面与 Web 共用核心逻辑的 Blueprint 编辑器应用，也是
`blueprint_editor`、`blueprint`、`eui`、`render` 和 `input` 的组合根。

## 应用图标

应用使用 [`cell_icons`](../../icons/README.md) 中的 Cell 品牌资源；桌面启动将内嵌 PNG
解码为 RGBA，交给 winit 设置 Windows/Linux 窗口图标。macOS 的 Dock/Finder 图标由
`.app` bundle 提供，Web 使用页面 favicon。

## 当前能力

- 无限画布、分级网格、节点选择和拖动；
- 从节点库添加节点、类型化 Pin 连线和断开，连接曲线使用连续实色线芯与双侧渐变羽化；
- macOS 触控板双指平移与捏合缩放，并保留鼠标回退；
- DetailsPanel 属性编辑；
- 把当前 `BlueprintEditor` 图编译为 `blueprint::Graph`；
- BeginPlay、Branch、Delay、PrintString 和基础数据节点执行，PrintString 通过 EUI
  `Message` 在画布顶部显示支持持续时间、颜色和 key 更新的非阻塞消息；
- 桌面与 wasm 共用编辑状态、UI 和 Shape 绘制。

## 代码边界

| 文件/模块 | 职责 |
| --- | --- |
| `src/runtime.rs` | winit 生命周期、surface、帧调度和平台适配 |
| `input.ron` | Input Context、语义 Action 与桌面/触控板绑定 |
| `src/ui.rs` | 界面组合、命中和应用级交互 |
| `src/shape.rs` | 节点、Pin 和贝塞尔连线的表现 |
| `src/layout.rs` | 工具栏、面板、画布和状态栏布局 |
| `blueprint_editor` crate | 平台无关的可视图状态和图编译 |
| `blueprint` crate | 运行时图和执行语义 |

Shape 只读取编辑器状态进行绘制；运行时只执行编译后的图。

## 运行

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

## 验证

```bash
cargo test -p blueprint_editor -p cell_blueprint
cargo check -p cell_blueprint
cargo check -p cell_blueprint --target wasm32-unknown-unknown
```

GUI 和浏览器交互需要实际启动后检查，不能由 `cargo check` 代替。

## 当前限制

图编译要求唯一 BeginPlay 入口，并拒绝缺失必需输出、多入口、执行输出多目标和可达
执行环。终止可以丢弃等待中的 Delay 状态；更通用的长任务仍需要独立取消协议。

详细开发约定见 [开发说明](docs/development.md)。

## 注册 SVG 节点闭环

BeginPlay 标题使用 `cell/editor/node` 的默认设计源，来源仍在公共图标包。应用只注册该节点
来源，显示前按可见性和物理缩放准备共享网格，标题中保留16逻辑像素图标和文本间距。
平移不解析/三角化；缩放按误差档位复用或重建。editor 模型和 blueprint 运行语义不依赖
此表现资源。产品缩放仍为25%–250%，更高倍率在 Showcase 的「二维图形」页验证。
