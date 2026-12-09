# eui

`eui` 是 Cell 的保留式 UI 库，提供通用 Widget、布局、输入路由、焦点、浮层、
主题、文本和 UI 绘制描述。窗口生命周期与 GPU 提交由 Host 组合；作品状态、命令、
保存及历史由应用的正式项目会话管理。

默认只编译基础能力。BorderBeam、ColorPicker、DatePicker、TimePicker、MathFormula、
Inspector、浮动 Window、RetainerPanel 和 Descriptions 通过独立 Cargo feature 启用；
`all-widgets` 显式启用全部，使用和打包方法见[控件按需编译](docs/widget-features.md)。

## 从哪里开始

| 需要 | 入口 |
| --- | --- |
| 找控件、Rust 类型、源码或 XML 标签 | [中文控件总表](docs/component-catalog.md) |
| 查全部设计、合同、验证与历史记录 | [文档索引](docs/README.md) |
| 理解 Scene、Widget 和帧生命周期 | [架构](docs/architecture.md)、[组件公共契约](docs/component-contract.md) |
| 组合页面与布局 | [Slot 布局](docs/slot-layout.md)、[控件用法参考](docs/components.md) |
| 处理输入、编辑、焦点与浮层 | [事件系统](docs/event-system.md)、[文本编辑](docs/text-editing.md)、[图层管理](docs/layer-management.md) |
| 接入主题、字体或图标 | [主题](docs/theme.md)、[字体](docs/fonts.md)、[Cell Icons](../icons/README.md) |
| 展示完成进度、状态与动态效果 | [Progress 合同](docs/progress.md) |
| 为内容容器添加装饰性边框流光 | [BorderBeam 合同](docs/border-beam.md) |
| 运行演示 | [UI Showcase](../examples/eui/ui_showcase/README.md)、[Widgets 示例](../examples/eui/widgets/README.md) |

## 正式入口与分层

- Rust 应用从 `use eui::prelude::*` 或 crate 根导入控件，使用 `UiScene` / `UiRuntime`。
- XML/CSS 应用使用 `UiDocument`、`WidgetFactoryRegistry` 和 `DeclarativeUi`；
  Descriptor、绑定适配器与布局描述共同决定支持范围，见[总表口径](docs/component-catalog.md#盘点口径)。
- 应用级组合控件与展示模型位于 [`eui_components`](../eui_components/README.md)，
  包括 Workbench、ProjectBrowser、Plot 等，不计入本库基础控件总数。
- [`eui_winit`](../eui_winit/README.md) 负责 Native/Web 窗口、Input、IME、剪贴板、
  调度和 GPU 适配；[eui_winit 的 Control 适配](../eui_winit/src/control.rs)提供帧策略接入。
- 接入作品编辑遵守[输入、命令与作品权威契约](../docs/architecture/editor-interaction-command-contract.md)：
  控件 Action / ViewModel 同步不能代替 Project Command，连续编辑先 Draft、确认后一次事务。
- `StyleSheet::authoring_parse_shape` / `authoring_shape` / `authoring_resolve_shape`
  提供成功路径无分配的纯数字样式规模，解析和匹配复用正式规则。Work 与声明复制分项
  分开；它们不包含完整 Builder、属性／Slot／绑定、元素子树与工厂费用，也不授予预算。
  接口边界和验证见[样式作者费用形状](docs/style-authoring-shape.md)。

## 容器离屏绘制

声明式容器可设置 `render-surface="cached"`，Rust 调用方可通过
`UiScene::set_surface_policy` 按挂载控件 ID 登记。使用 `BuildOutput` 自行组装
Scene 时，挂载完成后调用 `apply_surface_policies`。`set_surface_cache_enabled` 只切换该 Scene
中已获准的可选分区，不自动划分面板，也不关闭显式导出。这与 Host 的整窗保留合成和可选的
`RetainerPanel`（CPU 网格缓存）是三种不同机制。

Scene 为容器生成像素对齐的局部网格。嵌套计划带有实际采样的子表面代次，先子后父。
GPU 宿主成功提交后以 `set_surface_ready` 确认代次。当前代次等待确认时，
窗口绘制等价的后备网格。交互继续使用原控件树和命中路径，窗口按原顺序绘制 Portal。
干净的子表面可以复用纹理，几何、裁剪或采样资源变化会触发重新检查。

`set_surface_export` 请求独立的子树或窗口输出，`surface_output` 提供计划代次和几何。
窗口输出使用完整逻辑视口，包含 Portal。嵌入者可用 `Renderer::render_scene_root`
将已布局的内层 Scene 按当前变换和裁剪绘制到宿主，注册嵌入用途的表面计划。
`set_surface_paint_delegated` 可把内层计划生成交给嵌入者。
在只需布局和平台事件的宿主重排中，`update_for_embedded_paint` 配合委托绘制返回空网格，
由宿主调用 `render_scene_root` 绘制。普通 `update` 和 `render` 仍可取得独立网格。
委托表面按子树核对绘制状态和几何。已就绪的静态分区可在宿主访问子控件前采样。
自定义控件默认保守处理裁剪与祖先绘制状态；实现绘制范围契约时应覆盖阴影、描边及子控件的可见溢出。
独立子树输出包含裁剪到子树视口的所属浮层，交互可通过 `hit_within` 校验范围。
独立光栅／SVG（`PreparedImage`）支持直接在离屏表面内捕获，仅未在当前表面计划中声明的外部实时纹理（如 3D 视口）保持直绘；离屏表面通过通用资源修订号与图标资源解耦，静态帧跳过全树图标收集。
[设计与验证阶段](../docs/architecture/ui-render-surfaces.md)

## 注册图标

应用注册 [`cell_icons` 来源包](../icons/README.md)，再向 EUI Scene 安装共享的 `IconResourceContext`。
Rust 与 XML 示例见[图标资源用法](docs/components.md#icon-与图标资源)。

## 验证

先按[验证矩阵](../docs/development/build-and-test.md#验证矩阵)检查 LFS 字体实体化，再从仓库根运行：

```bash
cargo test --locked -p eui
cargo test --locked -p eui --features all-widgets
cargo run --locked -p ui_showcase
```

文档修改运行 `python3 scripts/check_docs.py` 与 `git diff --check`。
控件、共享逻辑或平台接入改动还须按风险运行受影响调用方及 wasm 检查。
[内核验证基线](docs/verification.md)列出运行时门禁；测试、Native/Web 实际交互、
视觉与性能结果分别记录，编译通过不代表交互或视觉验收通过。
