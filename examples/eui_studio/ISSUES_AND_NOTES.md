# EUI Studio 实现记录：发现的需求、修复进展与后续演进建议

在以「100% 声明式优先（`.eui.xml` + `.eui.css`）+ 顶层三区 `<DockPanel>`」方式构建 `examples/eui_studio` 的过程中，我们记录了一线落地中发现的具体引擎需求与问题，并在本轮优先处理了所有高/中优先级的可直接闭环项。

---

## 一、本轮已解决的 EUI / `eui_declarative` / `eui_winit` 需求与问题

### 1. [已解决] `eui_declarative` 原生 `<Include src="..."/>` 模块化文档装配
- **原问题**：只能传入单个完整 XML 字符串，无法在声明式层面拆分页面与组件片段。
- **引擎改动**：
  - `eui_declarative/src/document.rs`：新增 `UiDocument::parse_with_includes(source, resolver)`，支持嵌套 `<Include src="..."/>` 展开、循环引用检测（`cyclic <Include> detected`），并共享全局 `MAX_DOCUMENT_NODES` 与 `MAX_DOCUMENT_DEPTH` 安全预算。
  - `eui/src/declarative/runtime.rs`：新增 `DeclarativeUi::with_document_and_resources_and_theme(document: UiDocument, ...)` 直接接收已展开的 `UiDocument`。
- **`eui_studio` 落地**：`ui/shell.eui.xml` 已改为直接写 `<Include src="virtual/sidebar"/>` 与 13 个 `<Include src="pages/*.eui.xml"/>`，不再做手工字符串替换拼接。

### 2. [已解决] `<DescriptionItem bind="..." format="..."/>` 直接数据绑定
- **原问题**：`<DescriptionItem>` 仅支持静态 `text` 或嵌套单个 `<Label bind="..."/>`，直接写 `bind` 会报 `unsupported DescriptionItem attribute 'bind'`。
- **引擎改动**：
  - `eui/src/declarative/builder/builtins/display.rs`：在 `descriptions_parameters` 与 `build_descriptions` 中原生支持 `bind` 与 `format`（与 `text`/子元素互斥），自动合成受 `DeclarativeUi` 管理的绑定 `Label`。
  - `eui/src/declarative/builder/layout_validation.rs`：放行带 `bind` 的 `<DescriptionItem>` 作为无子元素叶子节点。
- **`eui_studio` 落地**：`ui/pages/design_language.eui.xml` 中全部 6 项动态 Token 指标已简化为直接写 `<DescriptionItem ... bind="tokens.metric.*"/>`。

### 3. [已解决] `Modal::is_open` / `set_open` 命名统一与声明式双向 `bind`
- **原问题**：`Modal` 只有 `set_visible`（与 XML `open` 属性及 `Drawer::set_open` 不统一），且无法在 XML 中写 `bind="modal.basic.open"`。
- **引擎改动**：
  - `eui/src/widgets/modal.rs`：新增 `Modal::is_open()` 与 `Modal::set_open(bool)`（保留 `is_visible` / `set_visible` 向后兼容）。
  - `eui/src/declarative/builder/{output.rs, parsers.rs, bindings.rs, registry/builtin_registrations.rs}`：新增 `BindingProperty::Open` 与 `modal_binding()` 适配器，将 `UiValue::Bool` 绑定到 `Modal::set_open`，并在 `UiActionKind::Dismissed`（Esc/遮罩关闭）时自动回写 `UiValue::Bool(false)`。
- **`eui_studio` 落地**：`ui/shell.eui.xml` 中 3 个 `<Modal>` 已改为 `bind="modal.{basic,confirm,locked}.open"`，`shell.rs` 移除手动 `WidgetId` 查找与 `set_visible`。

### 4. [已解决] `Icon::set_size` / `set_icon_size` / `current_size` 运行时尺寸调整
- **原问题**：`eui::Icon` 仅支持构建期 `size` 属性，缺少运行时公开尺寸修改方法，导致图标画廊的 16/20/24/32px 切换无法生效。
- **引擎改动**：`eui/src/widgets/icon.rs` 新增 `set_size(f32)`、`set_icon_size(IconSize)` 与 `current_size() -> f32`（同步更新 `size` 与 `icon_size` 并触发布局重算）。
- **`eui_studio` 落地**：`shell.rs` 已将图标画廊顶部的 `icon-size-selector` 接入 `set_icon_gallery_size`，实时调整全部 24 个画廊图标尺寸。

### 5. [已解决] `UniformGridPanel::set_columns(usize)` 动态列数重排
- **原问题**：`UniformGridPanel` 仅按固定 `(row, column)` 存储子项，缺少运行时列数切换 API。
- **引擎改动**：`eui/src/layout/uniform_grid.rs` 新增 `UniformGridPanel::set_columns(usize) -> Result<(), LayoutError>`（校验 `1..=65535`，重排常规流子节点为顺序行列并标脏布局）。

### 6. [已解决] `eui_winit` 系统浅/深色主题变更钩子
- **原问题**：`跟随系统` 主题无法探测宿主机 OS 的浅/深色外观变化。
- **引擎改动**：
  - `eui_winit/src/app.rs`：在 `EuiApplication` trait 新增默认空实现钩子 `on_system_theme_changed(&mut self, mode: eui::ThemeMode) -> bool`。
  - `eui_winit/src/native_loop.rs`：在 `run_app` 与 `run_multi_window_app` 中同步窗口初始 `window.theme()` 与运行期 `WindowEvent::ThemeChanged`。
- **`eui_studio` 落地**：`EuiStudio` 实现 `on_system_theme_changed`，在 `ThemeChoice::System` 下自动跟随系统 Light/Dark 并刷新全部 Design Tokens。

---

## 二、仍保留为中长期引擎演进规划的项目

以下项目属于更大范围的声明式语法或组合控件体系演进，暂不阻塞当前 Studio 开发，留作后续迭代：
1. **声明式模板/宏复用（`<Template name="DemoCard">` + `<Slot/>`）与 `<TabView>` 懒加载子树**：进一步压缩多页面文档体积并缓解 `MAX_DOCUMENT_NODES` 上限。
2. **声明式 CSS `@media` 断点 / 容器查询与流式等宽 `AutoGridPanel`**：目前 Studio 已通过 `<WrapBox>` 自动折行满足双列/单列切换，后续可补充 1fr 等比拉伸能力。
3. **条件样式绑定（`active-when` / `DeclarativeUi::toggle_class`）**：用于侧边栏当前激活项的纯声明式高亮。
4. **`Modal` 快捷语义插槽（`title` / `ok-text` / `cancel-text`）与 `eui_components::CommandPalette`**：用于高频弹窗与 `⌘K` 下拉候选浮层。
5. **缺失 `icon-ref` 的构建期/调试期诊断日志**：避免误拼图标路径时静默空白。
