# Cell EUI Showcase 总览 v1

## 元数据

- 状态：`review`
- 最后更新：2026-08-18
- 目标平台：macOS / Web
- 基准画布：1600 × 1000 px
- 设计入口：[`showcase-overview-v1.svg`](showcase-overview-v1.svg)
- 实现候选：`examples/eui/widgets`
- 组件来源：`eui/src/widgets/mod.rs`、`eui/src/layout/mod.rs`、`eui_components/src/lib.rs`
- 参考：[Ant Design 组件总览](https://ant.design/components/overview-cn)

## 核心定位

Showcase 是“可交互组件实验室”，不是静态海报。它服务三类任务：

1. 使用者查找组件、查看示例并复制声明式 XML 或 Rust API；
2. 设计与开发逐项检查主题、密度、缩放、状态和键盘操作；
3. 维护者观察 Draw Call、Mesh、布局和交互事件，记录视觉验收结果。

本稿只定义信息架构与视觉方向，不表示所有页面、筛选器或运行时数据已经实现。

## 页面结构

| 区域 | 尺寸 | 内容 |
| --- | ---: | --- |
| 标题栏 | 52 px | 品牌、全局搜索、主题、密度、缩放、平台 |
| 分类栏 | 248 px | Overview、Foundations、6 类 EUI 控件、Layout、Composites |
| 主内容 | 自适应 | 总览数据、分类卡片、关键状态预览、覆盖矩阵 |
| 验收栏 | 292 px | 当前筛选、测试维度、通过/待验状态、运行时统计 |
| 状态栏 | 26 px | crate、API 模式、视口、缩放与运行状态 |

## 完整展示范围（48）

### General（6）

`Button`、`Icon`、`Text`、`Label`、`Image`、`Divider`

### Navigation（5）

`Menu`、`ContextMenu`、`Dropdown`、`TabView`、`SegmentedControl`

### Data Entry（10）

`Checkbox`、`RadioButton`、`Switch`、`Slider`、`TextInput`、`InputNumber`、
`Select`、`ColorPicker`、`TimePicker`、`DatePicker`

### Data Display（7）

`Badge`、`ListView`、`TreeView`、`Inspector`、`DetailsPanel`、`ProgressBar`、
`Collapse`

### Feedback & Overlay（4）

`Message`、`Modal`、`Popover`、`Popconfirm`

### Layout & Container（13）

`Canvas`、`DockPanel`、`GridPanel`、`HBox`、`VBox`、`Panel`、`SizeBox`、
`UniformGridPanel`、`WrapBox`、`FrameContainer`、`ScrollView`、`RetainerPanel`、
`Window`

### eui_components（3）

`LogView`、`StatOverlay`、`EditorWorkspaceShell`

`CursorIcon`、`UiScene`、`UiFrame`、`UiInput`、Widget 协议和事件类型不是独立可视
组件，不进入 48 项计数，但可在 Diagnostics 页面查看。

## 导航与页面模型

- `Overview`：显示 48 项范围、crate 分布、分类入口和最近验收结果。
- `Foundations`：颜色、字体、间距、圆角、焦点环、动效与 reduced-motion。
- 分类页：卡片网格展示一个分类中的组件；支持名称、状态和 API 能力筛选。
- 组件详情页：标题、用途、交互预览、状态矩阵、XML/Rust 示例、属性和事件。
- `Composites`：使用接近真实工作台的宽区域展示复合组件，不压缩成小控件卡片。
- `Diagnostics`：布局边界、裁剪、焦点路径、事件冒泡、Draw Call 和 Mesh 快照。

## 单组件详情结构

组件卡片点击后，主内容区原位切换为详情页：

1. 顶部显示组件名、crate、稳定性和 `Declarative` / `Rust API` 能力标签；
2. Preview 区可切换 default、hover、pressed、focus、disabled、error 等适用状态；
3. Controls 区只提供会改变当前示例的参数，变更立即反映到预览；
4. Code 区在 XML 与 Rust 之间切换，未支持声明式标签时明确显示 `Rust API only`；
5. Events 区按时间记录控件事件，不把平台原始事件暴露给应用层；
6. Acceptance 区分别记录自动化、桌面运行、Web 运行和视觉检查结果。

## 全局工具

- 搜索：按组件名、别名、用途和事件名检索；`⌘K` / `Ctrl+K` 聚焦。
- Theme：Dark、Light、System；稿件展示 Dark。
- Density：Compact、Comfortable；默认 Compact，标准控件高 32 px。
- Scale：100%、125%、150%、200%，用于高 DPI 检查。
- Platform：Desktop、Web，切换后只显示该目标的真实能力与验收状态。
- API：All、Declarative、Rust only，用能力筛选而不是暗示所有控件都支持 XML。

## 视觉规则

- 沿用 Cell 令牌：Canvas `#0F1318`、Surface `#1A1F27`、Elevated `#222A34`、
  Field `#11161D`、Border `#3A4553`、Accent `#3FB2FF`。
- 编辑器式 1 px 分隔线优先，卡片圆角 8 px，浮层圆角 10 px。
- 蓝色只表达选择、聚焦和主操作；通过、警告、失败使用语义色，不作为大面积装饰。
- 布局类型的预览显示约束、间距和裁剪线，不给布局容器虚构业务外观。
- `eui_components` 使用真实比例的场景片段，明确其由多个 EUI 控件组合而成。

## 交互验收

- 键盘可以从分类栏进入组件网格，焦点环在深浅主题下都清晰可见。
- 搜索结果保留分类路径，并能通过键盘直接打开组件详情。
- 主题、密度、缩放和平台切换不会丢失当前组件与示例参数。
- Modal、Popover、Dropdown、DatePicker 等浮层不被卡片裁剪，并显示锚点关系。
- 切换到 reduced-motion 后，功能状态不依赖动画才能理解。
- 每个组件区分 `Automated`、`Desktop`、`Web`、`Visual` 四种验收证据。
- 状态栏显示的 Draw Call、Mesh 和帧时间必须来自真实宿主观测，禁止使用模拟数字。

## 后续实现建议（待批准后执行）

1. 保留 `widgets` 包名，将现有单页 XML 演进为带路由的 Showcase 壳。
2. 先完成 Overview、全局工具和现有声明式控件分类，再接入 Rust-only 示例。
3. 最后接入 `eui_components` 三个大场景、Diagnostics 与验收记录。
4. 每个阶段分别做编译、自动化、桌面/Web 运行和视觉检查。
