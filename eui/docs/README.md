# EUI 文档索引

从[中文控件总表](component-catalog.md)查全部公开控件、布局、源码和 XML 入口。
本目录按用途导航；旧测试数字与验收结论只适用于原记录基线。

## 架构与公共合同

| 文档 | 用途 |
| --- | --- |
| [架构](architecture.md) | Widget / Scene / Runtime、帧生命周期、分层和扩展 |
| [组件公共契约](component-contract.md) | 公共状态、身份、事件和完整性要求 |
| [通用规范问题修复](conformance-fixes-2026-10-27.md) | 输入取消、有限渲染、模态隔离、键盘与声明式修复及独立验证 |
| [库维护约定](library-maintenance.md) | 实现入口、兼容边界、注释、失效与交付规则 |
| [控件按需编译](widget-features.md) | 默认基础能力、九项可选控件、跨层转发与精简打包 |
| [本轮类库规整验收](library-cleanup-acceptance.md) | 中文职责与方法注释、内部清理、失效修复及本次验证 |
| [Slot 布局](slot-layout.md) | 尺寸、锚点、局部叠放、线性／网格／停靠 |
| [事件系统](event-system.md) | 路由、捕获、取消、焦点、IME 和剪贴板 |
| [文本编辑与几何](text-editing.md) | 光标、选择、预编辑和测量 |
| [图层管理](layer-management.md) | OverlayManager、Portal、关闭与焦点作用域 |
| [无障碍语义与动作](accessibility.md) | Semantics、虚拟条目和动作 |
| [主题](theme.md) | Token、覆盖优先级和运行时切换 |
| [字体](fonts.md) | 注册、匹配、fallback、测量、图集预算和错误 |
| [容器离屏绘制](../README.md#容器离屏绘制) | CPU 表面计划、内嵌 Scene 与显式导出 |
| [性能架构](performance.md) | 失效、缓存、合批、增量上传和观测口径 |

## 控件用法与专题合同

[控件用法参考](components.md)介绍 Typography、导航与数据控件、Badge、Inspector、
Frame、Retainer、浮层和 MathFormula，并给出图标资源注册示例。

| 领域 | 专题 |
| --- | --- |
| 操作与选择 | [Button](button.md)、[Checkbox](checkbox.md)、[Radio](radio.md)、[Switch](switch.md)、[SegmentedControl](segmented-control.md) |
| 详情字段 | [Descriptions](descriptions.md) |
| 展示与图像 | [Image 图集与平铺预算](image.md) |
| 文本与数值 | [TextInput](text-input.md)、[密码与作者外观参数](password-and-author-fields.md)、[InputNumber](input-number.md)、[Slider](slider.md) |
| 日期、时间、颜色 | [DatePicker](date-picker.md)、[TimePicker](time-picker.md)、[ColorPicker](color-picker.md) |
| 进度与反馈 | [Progress](progress.md)、[BorderBeam 装饰流光](border-beam.md)、[Tooltip](tooltip.md)、[ContextMenu](context-menu.md) |
| 布局与窗口 | [Splitter](splitter.md)、[Window](window.md) |
| 数学公式 | [设计与支持范围](math-formula-design.md)、[使用入口](components.md#mathformula) |

## 验证入口与历史证据

- [内核验证基线](verification.md)：运行时矩阵和验收要求，含其基线下的自动化结果。
- [按需编译验收](widget-features-acceptance.md)：最小/单项/全量、Native/wasm、消费方与打包门。
- [字体独立进程探针](font-memory-probe.md)：探针配方与指标解释，不替代窗口／浏览器验收。
- [DatePicker 重构验收](date-picker-validation.md)：该次重构的编译、交互和画面。
- [BorderBeam 对照](border-beam-reference.md)、[本轮验收](border-beam-acceptance.md)：官方合同、实现适配与独立验证。
- [数学公式实施与验收](math-formula-implementation.md)：阶段、证据和未验证项。
- [数学公式视觉优化](math-formula-visual-tuning.md)：参考对照、调整和历次视觉证据。
- [字体重构验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-acceptance.md)：仓库级阶段和限制。
- [仓库验证矩阵](../../docs/development/build-and-test.md#验证矩阵)：LFS 预检和正式命令。

## 相邻模块与决策

- [UI Showcase](../../examples/eui/ui_showcase/README.md)、[Widgets 示例](../../examples/eui/widgets/README.md)。
- [应用组合控件](../../eui_components/README.md)、[平台 Host](../../eui_winit/README.md)、[Control 适配](../../eui_winit/src/control.rs)。
- [Cell Icons](../../icons/README.md)、[图标 ADR-0025](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)。
- [运行时 ADR-0011](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0011-eui-runtime-foundations.md)、
  [输入与作品权威合同](../../docs/architecture/architecture-contract.md)。
