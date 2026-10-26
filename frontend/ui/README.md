# UI 编辑器前端

`ui_editor_frontend`（`frontend/ui`）提供 UI 作品的设计画布、层级、组件库、属性编辑和作者预览。
它呈现作者状态、管理临时交互，将确认的编辑意图交给 Host 的正式命令路径。

颜色弹层与滚动条的当前验证范围见[验收记录](docs/inspector-color-scrollbar-acceptance.md)。
对齐控件复用 SegmentedControl 的职责、测试和实际运行结果见[对齐验收记录](docs/inspector-alignment-segmented-acceptance.md)。

## 职责与边界

- **负责**控件选择、画布变换、视图模式、层级投影、属性草稿、事件入口及预览同步。
- **作品格式与规则**属于 `ui_editor`；正文、权限、修订、Undo/Redo、保存和恢复由 ProjectSession 管理。
- **Workbench 装配、命令调度与跨域导航**由 Host 完成；Logic 蓝图文档也由 App 组合根持有。
- **运行实例与物化**复用 Player，前端仅补作者文档准备和资源占位显示。
- **展示缓存可丢弃**，不能用于替代作者权威、重新执行已发送请求或形成独立历史。

## 功能模块与核心类型

| 功能模块 | 核心类型 / 入口 | 作用 |
| --- | --- | --- |
| 文档与注册 | [`UiDocument`](src/document.rs)、[`REGISTRATION`](src/lib.rs) | 文档前端生命周期、已安装投影；贡献属性、层级和组件库模板 |
| 作者视图 | [`UiAuthorViews`](src/author_view.rs)、`UiAuthorAction` | 协调选择、交互草稿、模式和动作队列 |
| 设计与预览 | `UiAuthorMode`、`UiAuthorSurface` | 分别表达 Design/Preview 与 Layout/Logic，两个状态独立 |
| 作者预览 | [`LayoutPreview`](src/author_preview.rs)、`PreviewGeometry`、`PreviewGeneration` | 持有真实 EUI 控件、来源和几何投影，校验预览租约 |
| 组件库 | [`UiWidgetPalette`](src/ui_widget_palette.rs)（内部类型） | 展示注册控件、筛选卡片并管理输入资格 |
| 层级 | [`hierarchy::roots`](src/hierarchy.rs)、[`UiHierarchyMove`](src/hierarchy_intent.rs) | 投影有序控件树，规划重排和重新设父级 |
| 属性面板 | [`UiInspectorRows`](src/inspector_rows.rs)、`UiInspectorLease` | 保留属性行，管理焦点、冻结基线、确认/取消与 Pending/Rejected 反馈 |
| 字段投影 | [`UiInspectorFieldSpec`](src/inspector_schema.rs)、`UiInspectorEditorKind` | 描述字段、来源、混合值和编辑器种类 |
| 局部同步 | [`UiPropertyReceipt`](src/property_receipt.rs)、[`UiFontReceipt`](src/font_receipt.rs)、[`UiEmbeddedContentReceipt`](src/embedded_receipt.rs) | 安装已接受修改的有限切片，避免无关预览重建 |
| 运行适配 | [`PreparedUiDocument`](src/prepared_scene.rs)、[`RuntimeUiInstance`](src/runtime_instance.rs) | 前者包装作者准备结果，后者是 Player 运行实例的类型别名 |

## 界面入口

- [`ui/document.eui.xml`](ui/document.eui.xml)：作者画布；模式、保存/历史、缩放和画布尺寸位于 Host 标题栏。
- [`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml)、[`ui/palette.eui.xml`](ui/palette.eui.xml)：层级与组件库挂载点。
- [`ui/inspector.eui.xml`](ui/inspector.eui.xml)：属性滚动区、Slot、边距、外观和事件分组。
- `ui/inspector_*_row.eui.xml` 与相邻 CSS：字段布局和样式。

当前属性面板由 `UiInspectorRows` 组合，未整体使用通用 `eui::Inspector`。
基础控件复用 EUI，稳定行身份复用 `editor_ui_shared::KeyedFieldRows`；
对齐与 Anchor 选择复用 `eui_components`，未重新实现基础输入控件。

## 关键行为

- **画布**：平移、缩放、标尺、适配和尺寸预设都是视图状态。默认 Fullscreen 跟随宿主客户区，
  不改变操作系统全屏或作品根尺寸；显式缩放范围为 0.1–8.0，适配允许低于该范围。
- **布局属性**：父 Slot 决定尺寸、边距和对齐，根节点无父 Slot。多选修改整批校验、一次命令。
  共享 Slot 解析器负责单位和数值归一化，前端不另写一套布局规则。
- **外观**：显示默认、CSS、字面值、token 或混合来源；重置删除控件覆盖，恢复 CSS/主题。
  `none` 是显式无色，不能与重置互换。完整字体浏览和复杂 CJK 多字重回退尚不在当前能力内。
- **确认与取消**：Enter/失焦同帧去重；拒绝保留候选及原租约，明确重新确认才建立新请求。
  取消只丢弃本地草稿，已发出的 Pending/Unknown 请求继续消费结果。
- **颜色**：右列复用 EUI `ColorPicker` 的色块/RGB 组合触发器，点击在字段旁展开原生弹层。
  单色弹层直接显示色板，不额外放置顶部清空按钮或为它预留标题行。
  拖动与输入先形成 Draft，原生确认或明确清空动作才提交一次；Escape/关闭取消当前未确认候选。
  “源”和“重置”放在下方来源行，不挤占主颜色值；源码支持精确 HEX/token/none，重置删除控件覆盖，拾色结果沿用既有 8 位 HEX。
- **对齐**：`AlignmentStripWidget` 仅把轴、图标和对齐值适配到受控 `SegmentedControl`，
  不自行处理输入或绘制；混合值不高亮任何项。确认仍走原 `SetSlots` 命令路径，作者投影决定选中项。
- **公式**：模态内编辑只更新候选预览，明确确认才提交节点 `text`；无效或超预算候选不能确认。
- **事件与逻辑**：已有处理器直接导航，缺失处理器才请求正式创建；绑定/解绑仍走项目命令。
  密码 TextInput 的作者端口保留，但安全宿主未接通，运行能力明确禁用。
- **切换表面**：先取消属性本地草稿，再清理画布交互并交接焦点；不丢弃已发送的项目请求。
- **局部回执**：核对项目、资产、游标和前后修订后更新展示。失败回退重建，不补发作者命令。
  相同投影保留控件、光标和 IME；结构变化才增删对应行。
  后续 TimePicker/DatePicker 复用 EUI 自带触发器/弹层，经各控件窄事件与规范值适配进入统一字段 Submitted、租约和回执路径。
  三类 Picker 的确认事件不同，不能把 Opened/Closed 当作统一业务确认。
- **预览自动化**：只读观察脱敏语义；执行要求 Preview、精确来源及真实 Host 焦点。
  密码值与选区不暴露，运行输入不写作者历史。
- **Plot**：保存配置与声明来源，不在作者预览中编译或求值蓝图函数；运行从冻结的项目来源准备。

## 依赖关系

| 直接依赖 | 用途 |
| --- | --- |
| `ui_editor` | 作者文档、领域规则、字段解析与命令规划 |
| `editor_ui_shared` | 注册、模板、稳定字段行和共享颜色编辑 |
| `eui`、`eui_components`、`math` | 基础控件、组合编辑器、布局与几何 |
| `cell_player`（`ui` feature） | 共享运行实例、资源代理及场景物化 |
| `cell_project`、`db`、`cell_semantics`、`cell_id` | 项目上下文、身份、语义与回执 |
| `cell_icons` | 编辑器图标 |

`cell_ui` 与 `cell_ui_eui` 经领域层/Player 共享数据及转换，不是本包直接 Cargo 依赖。
本包不依赖 Blueprint frontend。运行类型在本包的同名文件中重导出，实现归
[`Player`](../../player/README.md)；组合 UI 的运行值、Owner、输入和装配预算不在此复制维护。

## 验证与专题

```bash
python3 scripts/check_environment.py
cargo test --locked -p ui_editor_frontend
cargo check --locked -p ui_editor_frontend --target wasm32-unknown-unknown
```

作品能力修改需验证 GUI/无窗口命令等价、草稿确认/取消、冲突及保存重开；
编译、单测和实际 Native/Web 验收分别记录。
边界见[统一契约](../../docs/architecture/editor-interaction-command-contract.md)，
字段/格式见[作者领域](../../editor/ui/README.md)，
公式见[MathFormula](../../eui/docs/math-formula-implementation.md)，
局部同步见[P1 记录](../../docs/development/large-document-p1-progress.md)，
验证入口见[矩阵](../../docs/development/validation-matrix.md)。
