# EUI Studio 实现记录：发现的需求、能力边界与改进建议

在以「100% 声明式优先（`.eui.xml` + `.eui.css`）+ 顶层三区 `<DockPanel>`」方式构建 `examples/eui_studio` 的过程中，我们对当前 `eui`、`eui_declarative` 与 `eui_components` 的真实能力做了完整验证，并记录以下在一线落地中发现的具体需求与问题，供后续引擎迭代参考（本次严格遵循设计文档 7.4 节，未改动 `eui` / `eui_components` 内核）。

---

## 1. 声明式模块化与模板复用需求（高优先级）

### 问题现象
- 当前 `eui_declarative` 仅支持传入单个完整 XML 字符串，**不支持 XML 原生 `<Include src="..."/>` 或声明式自定义组件/模板（如 `<DemoCard title="..." desc="...">...</DemoCard>`）**。
- 当文档扩展到 13+ 个页面（每页多个演示卡片 + 折叠代码区 + API 表）时，若全部手写为单体 XML，文件极易膨胀且难以维护；同时 `eui_declarative::MAX_DOCUMENT_NODES = 10_000` 对大规模文档存在硬上限。

### 当前在 `eui_studio` 中的缓解方式
- 通过 `src/declarative_assemble.rs` 将 13 个页面拆分为独立的 `ui/pages/*.eui.xml` 文件，并从 `src/registry.rs` 单一数据源自动生成侧边栏导航与图标画廊 XML 片段，在启动时拼装为完整文档。

### 建议给 `eui_declarative` 的演进方向
1. 支持 `<Include src="pages/button.eui.xml"/>` 或多模块文档编译缓存。
2. 支持声明式宏/模板片段（例如 `<Template name="DemoCard">` + `<Slot/>`），可将演示卡片的重复 XML 节点数减少 50% 以上。
3. 支持 `<TabView>` 懒加载子树（仅挂载激活页或按需构建），解除全站页面累加触及 `MAX_DOCUMENT_NODES` 的隐忧。

---

## 2. 响应式布局与 CSS 媒体查询缺失（高优先级）

### 问题现象
- 设计文档要求 DemoCard 网格在 `≥ 1280px` 宽屏下为双列，在 `960–1280px` 下自动折叠为单列；侧边栏宽度在窄屏下从 `240px` 收窄至 `200px`。
- 实际检查发现：
  1. `eui_declarative` 的 CSS 解析器目前不支持 `@media (max-width: 1280px)` 规则。
  2. `UniformGridPanel` 在 `eui/src/layout/uniform_grid.rs` 中按每个子项固定的 `(row, column)` 存储，**没有 `set_columns(n)` 运行时列数重排 API**。

### 当前在 `eui_studio` 中的缓解方式
- 使用 `<WrapBox class="demo-grid">` 配合固定宽度的 `<SizeBox class="demo-card-wrap">`（520px）实现纯声明式自动折行：宽屏（≥1280px）并排双列，窄屏（<1280px）自动单列堆叠。
- `<DockPanel><Left size="240" min-size="200" max-size="280" resizable="true">` 允许用户与窄屏窗口在 200–280px 之间平滑调节。

### 建议给 `eui` 的演进方向
1. 为 `UniformGridPanel` 增加 `set_columns(usize)` 或新增自动流式等宽网格 `AutoGridPanel { min_column_width, columns }`，让双列卡片在窗口缩放时不仅能折行，还能等比撑满可用宽度（1fr 1fr）。
2. 为声明式 CSS 增加基础宽度断点规则（或容器查询）。

---

## 3. 控件声明式绑定与属性缺口（中优先级）

### 3.1 `Modal` 缺少语义化 Header / Footer 插槽与 `bind` 显隐绑定
- `<Modal>` 目前支持 `open="false"`、`dismiss-on-background`、`dismiss-on-escape`，但：
  - 无法通过 `bind="modal.basic.open"` 直接用 ViewModel 布尔值控制开关，必须在 Rust 中查找 `WidgetId` 并调用 `Modal::set_visible(bool)`（且方法名为 `set_visible`，与 XML 属性名 `open` 及 `Drawer::set_open` 命名不统一）。
  - 标题栏、分隔线、底部取消/确认按钮组需每次手写 `<Frame><VBox>...</VBox></Frame>`。
- **建议**：统一 `Modal::set_open` 命名，支持 `bind` 双向绑定打开状态（Esc/遮罩关闭时自动回写 `false`），并提供可选 `title` / `ok-text` / `cancel-text` 快捷属性。

### 3.2 `Icon` 运行时尺寸调整与 `SegmentedControl` 字符串键绑定
- `<Icon>` 目前在 XML 中支持 `size="20"`，但 `eui::Icon` 未暴露类似 `Button::set_size` 的通用公开 `set_size(f32)` 方法，导致图标画廊的「16 / 20 / 24 / 32px 全局尺寸切换」无法直接遍历修改所有 `<Icon>` 尺寸。
- `<SegmentedControl>` 触发 `UiActionKind::SelectionChanged` 时同时携带 `index` 与 `key`，但与 `ViewModel` 绑定时偏向数值下标；建议文档明确推荐 `key` 字符串双向绑定以防增删选项导致下标错位。

### 3.3 `Button` 激活态/当前导航高亮的声明式表达
- 左侧导航栏需要高亮「当前所在页面」的按钮，但声明式层目前缺少类似 `class-if` / `active-bind` 的条件样式绑定，运行时也难以仅通过切换 CSS class 改变单个按钮的外观。
- **建议**：支持声明式属性 `active-when="route == 'general/button'"` 或 `DeclarativeUi::toggle_class(id, "active", bool)`。

### 3.4 `DescriptionItem` 不支持直接 `bind` 属性
- `<DescriptionItem>` 的声明式构建器目前仅支持静态 `text="..."` 属性或单个子控件（如内嵌 `<Label bind="..."/>`），若直接写 `<DescriptionItem key="..." label="..." bind="tokens.metric.spacing"/>` 会在构建期报错 `unsupported DescriptionItem attribute 'bind'`。
- **当前缓解方式**：在 `<DescriptionItem>` 内嵌 `<Label class="token-mono" bind="..."/>` 实现动态绑定。
- **建议**：允许 `<DescriptionItem>` 直接接受 `bind="..."` 快捷属性，减少纯文本动态键值表的 XML 嵌套层级。

---

## 4. 搜索体验与组合快捷键（中优先级）

### 4.1 顶部搜索框 `⌘K` 与下拉候选面板
- `input::InputConfig` 的 RON 快捷键配置适合单键（如 `Backquote`），对带修饰键的 `⌘K` / `Ctrl+K` 需要在 `process_input` 中检查 `input.ui().modifiers()` + `KeyDown`。
- 目前顶部搜索通过 `TextInput` + 实时匹配提示 Label + Enter 跳转实现；若需做成类似 Ant Design / VS Code 的「输入即弹出候选浮层列表 + ↑/↓ 键盘选择」，建议在 `eui_components` 中沉淀通用 `CommandPalette` / `SearchDropdown` 声明式控件。

### 4.2 系统主题自动探测（`跟随系统`）
- 顶部主题切换器提供了 `Light` / `Dark` / `跟随系统` 三态，但当前 `eui` / `eui_winit` 尚未直接暴露跨平台系统浅深色模式探测回调（如 `winit::window::Theme` 同步到 `EuiApplication`），目前 `跟随系统` 先回退解析为 `Dark` 并保持独立状态。
- **建议**：在 `EuiApplication` trait 中暴露 `on_system_theme_changed(&mut self, mode: ThemeMode)` 生命周期钩子。

---

## 5. 内置图标命名规范与可发现性

- `cell_icons::builtin` 的真实引用路径为三段式（如 `cell/actions/add`、`cell/navigation/search`、`cell/menu/sparkles`、`cell/status/warning`），而非两段式 `cell/search`。
- 当 XML 中误写不存在的 `icon-ref` 时，建议在 `DeclarativeUi` 构建期（或 debug 校验模式）提供更明确的缺失图标诊断日志，避免运行时静默空白。

---

## 6. 已验证的 EUI 核心优势

本次实践同时也验证了 EUI 当前非常扎实的能力：
1. **主题与密度热切换零状态丢失**：调用 `DeclarativeUi::set_theme(theme)` 即可让整棵三区 `<DockPanel>` 树、全部 13 个页面和所有 `token(color.*)` / `token(metric.*)` 样式实时刷新，当前所在 Tab、表单输入值、滑块位置与复选框状态全部完整保留。
2. **原生控件组合度高**：`eui_components::Plot` 通过 `register_declarative_factories` 一行注册即可直接在 XML 中写 `<Plot id="..." tick-placement="axes"/>`，与其他原生控件无缝融合。
3. **Overlay 浮层体系干净**：顶层 `<OverlayPanel>` 承载全局 `<Message>` 队列与多个 `<Modal>` 模态窗，无需在 `<DockPanel>` 上破坏三区结构即可获得正确的层级遮罩与焦点锁定。
