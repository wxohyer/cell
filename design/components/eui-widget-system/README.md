# EUI 控件视觉系统 v1

## 元数据

- 状态：`approved`
- 最后更新：2026-08-13
- 目标平台：macOS / Web
- 实现入口：[EUI Widget](../../../eui/src/widgets/mod.rs)
- 关联规范：[UI 设计系统](../../../docs/product/ui/design-system.md)
- 验证入口：[EUI Showcase](../../../examples/eui/ui_showcase/README.md)与 [Widgets](../../../examples/eui/widgets/README.md)

这是已批准的 v1 视觉基线，不是当前控件目录或运行验收报告。具体可用控件与 feature 以 [EUI 文档](../../../eui/README.md)为准。

## 视觉稿

- [输入与选择](forms-and-inputs-v1.svg)
- [导航与数据](navigation-and-data-v1.svg)
- [反馈与浮层](feedback-and-overlays-v1.svg)
- [内容、容器与布局](content-and-containers-v1.svg)

### 输入与选择

[![EUI 输入与选择控件视觉稿](forms-and-inputs-v1.svg)](forms-and-inputs-v1.svg)

### 导航与数据

[![EUI 导航与数据控件视觉稿](navigation-and-data-v1.svg)](navigation-and-data-v1.svg)

### 反馈与浮层

[![EUI 反馈与浮层控件视觉稿](feedback-and-overlays-v1.svg)](feedback-and-overlays-v1.svg)

### 内容、容器与布局

[![EUI 内容、容器与布局视觉稿](content-and-containers-v1.svg)](content-and-containers-v1.svg)

## 共享视觉令牌

| 令牌 | 值 | 用途 |
| --- | --- | --- |
| Canvas | `#0F1318` | 应用和画布背景 |
| Surface | `#1A1F27` | 控件、面板 |
| Elevated | `#222A34` | 菜单、浮层、窗口 |
| Field | `#11161D` | 输入区域 |
| Border | `#3A4553` | 默认轮廓 |
| Text | `#E7EDF5` | 主文字 |
| Muted | `#93A0B2` | 次级信息 |
| Accent | `#3FB2FF` | 聚焦、选择和主操作 |
| Success | `#58D88B` | 成功和完成 |
| Warning | `#F2B84B` | 警告和待确认 |
| Danger | `#EB5D64` | 错误和破坏性操作 |

统一圆角为 6 px（小控件）和 10 px（浮层）；控件高度以 32 px 为标准、28 px 为紧凑、
40 px 为强调尺寸。键盘聚焦使用 2 px Accent 外环和 2 px 间隔，不与悬停共用表现。

## 可视控件清单（31）

### 输入与选择（10）

| 控件 | 视觉设计 | 必备状态 |
| --- | --- | --- |
| `Button` | 中性表面；主按钮使用 Accent；图标与文字间距 8 px | default、hover、pressed、focus、disabled、loading |
| `Checkbox` | 16 px 方框；选中为实心 Accent 和勾；混合态为短横 | unchecked、checked、mixed、focus、disabled |
| `RadioButton` | 16 px 圆环；选中使用 6 px 实心圆点 | unchecked、checked、focus、disabled |
| `Switch` | 38 × 22 px 轨道、16 px 滑块；开启后滑块右移，轨道变 Accent | off、on、hover、focus、disabled |
| `Slider` | 4 px 轨道、14 px 滑块；已完成段使用 Accent | rest、hover、drag、focus、disabled |
| `TextInput` | Field 背景；聚焦 Accent 外环；错误在下方显示原因 | empty、filled、focus、readonly、disabled、error |
| `InputNumber` | TextInput 视觉；右侧上下步进区，拖拽时显示增量 | rest、focus、step-hover、drag、error、disabled |
| `Select` | 单值字段 + 下箭头；展开后选项浮层与当前项勾选 | closed、hover、open、selected、focus、disabled |
| `SegmentedControl` | 共享轨道；当前项为 Elevated 高亮，不使用独立按钮间隙 | rest、hover、selected、focus、disabled |
| `ColorPicker` | 棋盘透明底 + 色块；浮层包含 SV 面、Hue 与 Alpha | closed、open、dragging、eyedropper、disabled |

### 导航与数据（8）

| 控件 | 视觉设计 | 必备状态 |
| --- | --- | --- |
| `Menu` | 横向菜单使用底部选中线；纵向菜单使用左侧选中面 | default、hover、active、expanded、disabled |
| `ContextMenu` | Elevated 浮层；行高 32 px；快捷键右对齐；分隔符低对比 | open、hover、checked、submenu、disabled |
| `Dropdown` | 触发器保持自身样式；浮层用 10 px 圆角和明确锚点 | closed、open-click、open-hover、manual、disabled |
| `TabView` | 标签栏与内容面分层；选中标签使用 Accent 下划线 | default、hover、active、focus、disabled |
| `ListView` | 32 px 行；选中面为 Accent 12% 透明度；支持辅助文字 | default、hover、selected、focus、disabled |
| `TreeView` | VS Code 式 8 px 层级缩进和 16 px 指示槽；首级无竖线、后续同级竖线连续；Chevron/叶子图标共槽对齐；整行反馈使用 4 px 小圆角 | collapsed、expanded、hover、selected、focus |
| `Inspector` / `DetailsPanel` | 分类头、属性名列和编辑值列；稳定 40/60 比例 | collapsed、expanded、edited、error、readonly |
| `ScrollView` | 6 px 轨道、4 px 静止滑块；悬停扩展至 8 px | rest、hover、drag、edge、disabled-axis |

### 反馈与浮层（7）

| 控件 | 视觉设计 | 必备状态 |
| --- | --- | --- |
| `Message` | 左侧语义图标和色条；正文保持中性表面 | info、success、warning、error、dismissible |
| `Modal` | 居中 Elevated 面板 + 55% 遮罩；主动作靠右 | open、focus-trap、busy、error、closing |
| `Popover` | 紧凑信息浮层；箭头准确指向锚点 | top、right、bottom、left、interactive |
| `Popconfirm` | Warning 图标、简短问题、取消与确认按钮 | open、confirm-hover、busy、error |
| `Window` | 标题栏、内容区、窗口控制；活动窗口边框更亮 | active、inactive、maximized、resizing |
| `ProgressBar` | 6 px 轨道；确定进度填充；不确定状态使用移动亮段 | determinate、indeterminate、success、error、paused |
| `Divider` | 1 px 中性线；带标签时左右留 12 px 间距 | horizontal、vertical、with-label、disabled |

### 内容与容器（6）

| 控件 | 视觉设计 | 必备状态 |
| --- | --- | --- |
| `Text` | 正文排版；支持标题、正文、说明与代码语义 | heading、body、caption、code、disabled |
| `Label` | 控件标签；必填星号和帮助信息不挤占主标题 | default、required、help、disabled、error |
| `Icon` | 16/20/24 px 网格；轮廓统一 1.5 px；继承语义色 | default、hover、active、disabled、status |
| `Image` | 8 px 圆角占位；加载骨架、错误图标和裁切方式可见 | loading、loaded、error、contain、cover |
| `FrameContainer` | 只提供 Surface、Border、圆角和阴影组合，不引入业务状态 | none、group、window、canvas、disabled |
| `RetainerPanel` | 运行时与普通容器一致；仅调试模式显示缓存状态 | clean、dirty、refreshing、debug-disabled |

## 布局容器（9）

这些类型实现 `Widget`，但不应在正式界面产生额外装饰。视觉设计只约束间距、裁剪和
调试叠层：

| 类型 | 视觉约束 |
| --- | --- |
| `Canvas` | 自由定位；正式模式透明，调试模式显示原点和边界 |
| `DockPanel` | 区域之间使用 1 px 分隔或 6 px 可拖分割条 |
| `GridPanel` | 单元格不可见；调试模式显示行列线和跨度 |
| `HBox` / `VBox` | 使用 8 px 默认间距，不绘制自身背景 |
| `Panel` | 滚动内容由 `ScrollView` 负责；自身只提供裁剪边界 |
| `SizeBox` | 无视觉；调试模式标注约束宽高 |
| `UniformGridPanel` | 等分单元格；调试模式显示均匀网格 |
| `WrapBox` | 8 px 横纵间距；调试模式显示换行断点 |

## 非独立可视类型

- `CursorIcon`：映射平台光标，不绘制自定义皮肤。
- `UiScene`、`UiFrame`、`UiInput`：运行时与帧基础设施，不是控件。
- `Widget`、事件和 Style 类型：控件协议或配置，不列为独立视觉组件。

## 实现顺序

1. 将共享颜色、圆角、焦点环、控件高度整理为 EUI 主题令牌。
2. 先实现输入与基础内容，再实现导航、数据控件和浮层。
3. 在控件示例或应用中检查默认、悬停、聚焦、禁用和错误等适用状态；示例未覆盖的状态应单独验证。
4. 桌面 Retina 与 Web 100%/125%/150% 缩放分别检查，不以编译通过代替视觉验收。
