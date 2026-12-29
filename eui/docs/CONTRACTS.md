# EUI 领域契约与设计原则

本文档收敛 `eui`、`eui_winit` 与 `render` UI 管线的长期不变契约，供工程师与 AI Agent 长期参考。已落地性能优化数据与防回退红线见 [OPTIMIZATIONS.md](OPTIMIZATIONS.md)。

---

## 1. 架构分层与职责边界

- **`eui`**：保留树 Widget、布局、事件路由、焦点、剪贴板/语义动作事务、主题传播与 CPU `UiMesh` 生成；不承载作品持久化、平台事件循环或 GPU 对象。
- **`eui_winit`**：平台窗口生命周期、有序宿主输入、IME、剪贴板、Cursor 映射（含 `CursorIcon::Text` / `Grab` / `NotAllowed`）与无障碍桥接。
- **`render`**：`UiMesh` 编译、Early-Z 深度分桶、Atlas 增量上传、`Surface` / `Glyph` / `BorderBeam` 实例化管线及 `wgpu::RenderBundle` 复用。
- **帧流程与脏失效**：Widget 仅报告 `WidgetInvalidation::{Clean, Paint, Layout}`。视觉变化只请求 `Paint`；尺寸、字体、子树或内容流变化才请求 `Layout`。空闲静止帧零重绘，禁止在只读/遥测刷新中无条件触发 `request_paint`。
- **`visit_children_mut` 红线**：只用于沿既有路径路由，不得调用会标记结构变化的公开 `children_mut`，以免叶节点 `Paint` 将祖先错误升级为 `Layout`。已知不改 ID 与结构的高频更新走 `UiScene::with_widget_mut_preserving_structure`。
- **条件编译与按需控件**：基础库不强依赖全量控件，使用 `all-widgets` 或具体 widget feature；外部包不得依赖未显式声明的 feature 合并。

## 2. 组件统一契约

- **输入与输出**：输入唯一入口为 `Widget::handle_event(UiEvent)`；应用输出唯一出口为 `UiAction`。程序化 setter 静默更新，不伪造用户编辑、选择或确认 Action（`Message` 生命周期 `Closed { Expired | Evicted | Destroyed }` 例外）。
- **状态快照与热路径**：`WidgetState` 是可见性、enabled、命中、焦点策略、语义与失效级别的统一快照。**指针命中与树索引重建（`hit_result_reversed` / `WidgetTreeIndex::collect_active`）必须调用 `widget_state_without_semantics()`**，跳过无障碍语义构建。
- **禁用与隐藏**：禁用/隐藏 Widget 不参与命中与焦点，并立即结束指针捕获、拖拽、编辑与临时浮层。
- **样式所有权**：默认构造使用 `Theme`；`with_style` / `style_mut` 接管整份样式；字段 patch 与 CSS/XML 使用 `StyleOverride<T>` 区分继承、显式值与显式 `none`。`Theme` 只由 `UiScene` 沿 `visit_all_children_mut` 传播一次（包含隐藏/折叠子树）。
- **样式作者费用形状**：`StyleSheet::authoring_parse_shape` / `authoring_shape` / `authoring_resolve_shape` 的成功路径零堆分配（不创建 `String` / `Vec` / `Map` / AST）；`StyleDeclarationShape::clone_staged_bytes_upper` 仅覆盖声明表 `.clone()`，不代表完整构建成本。
- **声明式约束**：Descriptor 只公开构建器实际消费的属性、绑定、Action 与 child policy。`validate_layout_document` 只做无 GPU/字体静态校验，不替代受控构建。
- **组件完整性基线**：公开组件需具备稳定 ID、事件/焦点/取消/disabled 测试、浮层防穿透与 Escape 测试、Dark/Light 主题与局部覆盖测试、Showcase 覆盖以及 Desktop/Web 分别验证证据。

## 3. 事件、捕获、焦点与微操作

- **有序事务**：所有窗口事件与跨来源语义动作按收集顺序入队，通过 `UiRuntime::perform_semantics_action_after_input` 保序执行。
- **指针捕获与失焦清理**：拖动/按压期间锁定指针捕获；`window_focus_changed(false)` 除取消无效捕获与迁移焦点外，**必须对当前悬停控件补发 `Leave`**，防止切回窗口后残留高亮。
- **剪贴板事务**：Desktop 与 Web 共用同一剪贴板事务模型，不直接旁路写入应用业务对象。
- **微操作基线**：
  - **光标反馈**：可编辑 `TextInput` 文本区悬停用 `CursorIcon::Text`，禁用态交互控件用 `CursorIcon::NotAllowed`，可拖拽手柄支持 `CursorIcon::Grab`。
  - **`TextInput`**：双击选词、三击选行（带时间窗口与位移容差）；按词跳转/删除（macOS `Alt+←/→/Backspace/Delete`，Win/Linux `Ctrl+...`，`Shift` 扩展选区）；单步导航/删除仍以 Unicode 扩展字素为单位。
  - **`Slider`**：`Shift` ×10 大步、`Alt` 0.1× 精调（键盘与拖拽均支持），双击恢复 `default_value`（未显式配置则 no-op）。
  - **滚动**：`Shift + 纵向滚轮` 在可水平滚动时转为横向增量；滚动条支持淡入淡出与悬停加宽，达到稳态 0/1 后停止请求重绘。
  - **`Tooltip`**：关闭后短窗口（warm-up）悬停相邻控件跳过 `enter_delay` 瞬显。

## 4. 图层管理（Layer & Overlay）

- **唯一全局宿主**：浮层统一通过 `OverlayDescriptor` 注册并由 `OverlayManager` 管理 Portal、Z 序、裁剪与焦点作用域；禁止局部控件维护第二份全局浮层表。
- **模态隔离**：活动 Modal 只保留模态分支及其祖先的命中与语义树，背景动作与焦点全部阻断；关闭后恢复原焦点并校验候选有效性。
- **Portal 动画与诊断面板**：静态场景保存为 checkpoint，动画与高频 `PassThrough` 诊断面板每帧只截断并追加浮层尾部，不重建静态 base。

## 5. Slot 布局

- **统一能力模型**：控件统一实现 `LayoutSupport::Slot` 与 `arrange_in_slot`，遵守父级给定矩形。`LayoutLength` 支持 `Auto` / `Pixels` / `Percent(0..1)`；`MeasureInput::known_outer_size` 独立表达确定轴。
- **容器行为**：`AnchorPanel` / `OverlayPanel` 默认 `ChildrenOnly` 命中，使用内容区裁剪，属于局部子树而非全局 Portal。`HBox` / `VBox` 使用 `LinearSlot`（有界 `Grow`，无隐式 `Shrink`）。`GridPanel` 百分比依赖显式 `cell_size`。`ScrollView` 保持滚动轴未确定，覆盖式滚动条沿用完整视口测量。
- **可见性**：`Visibility::{Visible, Hidden, Collapsed}` 保留子控件身份，隐藏态同步作用于绘制、命中、焦点与语义。

## 6. 主题、色彩与现代 Surface 架构

- **主题与色彩空间**：提供默认/浅色/深色主题。顶点 authored sRGB 颜色在编译阶段仅线性化一次送入 GPU，禁止在着色器或 CPU 多次重复转换。深色/浅色 UI 兼顾对比度与层级克制（发丝边框、底色阶差、低饱和辅助色）。
- **三层视觉架构（A/B/C）**：
  - **A · `Surface` 纯视觉叶原语**：仅负责填充、四角独立圆角/Squircle、描边、矢量羽化阴影、内发光与发丝线，单 Pass 实例化 SDF 渲染。
  - **B · `NodeDecorations` 稀疏修饰器**：承载可选背景模糊（`BackdropBlur`）、玻璃折射（`GlassRefraction`）、图层模糊（`LayerBlur`）等低频特效，不膨胀普通节点。
  - **C · `UiEffect::BorderBeam`**：稀疏光束覆盖批次，替代旧独立 `border_beam` 控件。
- **旧 `Frame` 三级迁移桥（`eui/src/widgets/surface/legacy_bridge.rs`）**：
  - `ZeroDraw`：无可见填充、描边、阴影与特效 → 0 Draw Call；
  - `FlatRectFastPath`：纯实色（或无填充）、描边宽 ≤ 2px、无阴影/特效/不等圆角 → 直走 `add_rect`（`mode == 0.0`），直接进入 Early-Z 深度写入；
  - `FullSurface`：其余含阴影、不等圆角、渐变或光学特效的节点 → 走单 Pass SDF `Surface` + `NodeDecorations`。

## 7. 渲染管线、Premultiplied Alpha 与 Early-Z 契约

- **全链路 Premultiplied Alpha（PMA）**：UI 常规、`Surface`、`BorderBeam`、`Glyph`、`RetainedUiLayer` 与模糊合成统一走 `PREMULTIPLIED_ALPHA_BLENDING`。严禁在直通 alpha 与 PMA 间二次预乘或漏预乘（避免暗边/脏灰边）；`ui.wgsl` 对非 sRGB 路径跳过冗余反预乘→再预乘。
- **Early-Z 实色内接矩形准入规则（`Depth24Plus`）**：
  - **Pass 1（写深度）**：`depth_write_enabled: true`、`CompareFunction::Less`、无 `discard` 片元着色器、按 front-to-back 绘制。仅当同时满足以下条件时提取内接实心矩形：
    1. 内部完全不透明（`fill.a >= 0.999` 且累积 `opacity >= 0.999`）；
    2. 无穿透光学特效（无 `BackdropBlur` / `GlassRefraction` / `LayerBlur` / 动态渐变或透明覆盖）；
    3. 动态变换槽位为静态基准（`transform_id == 0`，防止滚动/拖拽面板越界写深）；
    4. 内缩后尺寸大于最小阈值（避免大量小图标/标签拆矩形）。
  - **安全内缩**：等圆角 / `Surface` 四边内缩 `max(corner_radius, aa_feather)`，不等圆角按最大圆角或各边安全内切，外阴影/外发光位于外侧不影响内部实色。
  - **裁剪一致性**：内接矩形严格与 `clip_min` / `clip_max` 求交，完全被裁剪的矩形在 CPU 剔除，绝不写入深度。
  - **Pass 2（主绘制）**：`depth_write_enabled: false`、`CompareFunction::LessEqual`，正常绘制 SDF 圆角边缘、羽化、阴影及子控件/文字，确保绝不遮挡自身边缘与内部内容。
  - **外部贴图兼容**：单张非 Atlas 外部贴图不再整帧关闭 Early-Z，改为按 draw step 切换 `pipeline_external_srgb_depth`。
- **GPU Transform-Only 槽位**：`UiTransformSlot`（32B）以 storage buffer 绑定于 `ui.wgsl` / `ui_glyph.wgsl` / `surface.wgsl`，通过 `FLAG_TRANSFORM_CLIP` 区分固定视口滚动（`0`）与浮层拖拽（`1`）。

## 8. 字体与文本编辑

- **职责与资源校验**：`FontManager` 持有轻量字体目录与来源，`FontAtlas` 按 owner 局部管理 `R8Unorm` 灰度字形图集与增量脏矩形上传；字体或 DPR 变化清空逻辑布局缓存与 stamp。
- **度量与基线**：`MeasuredText` 保存 origin 无关的 shaped glyph 与 `TextGeometry`（含 `baseline` / `ascent` / `descent` / `advance_width`）；纯编辑测量不准备 bitmap、不改变 atlas glyph 数。
- **缓存上限**：逻辑布局 LRU 同时满足 ≤ 4096 项、≤ 256k 字形、≤ 32 MiB 估算内存（Scene 外默认 2 MiB）；超大一次性布局不驱逐热工作集。
- **编辑与 IME 语义**：Harfrust 负责 kern/liga/mark，光标准确按 Unicode 扩展字素导航/删除；CRLF 视为单个 grapheme，终止换行保留 canonical 命中；IME 未确认 preedit 不进入控件值，也不触发 `submit-on-blur`。`readonly` 允许选择/复制几何，禁止修改与 IME。
- **数学公式**：基线与上下标使用 Skrifa/Harfrust 真实度量对齐，不从墨迹框估算。

## 9. 无障碍语义与动作（Accessibility）

- `UiScene::semantics_tree()` 提供可见节点的角色、名称、值、状态、逻辑坐标、焦点与可执行动作；隐藏节点不进入快照，活动 Modal 仅保留模态分支。
- 自绘条目通过 `Widget::semantics_children()` 声明稳定身份（TreeNode ID / TabId / owner+key UUID），折叠/隐藏/重排不改变语义 ID；虚拟条目 `enabled` 由 owner 策略决定，真实 owner/祖先禁用阻断全部后代。
- 文本选择协议统一使用 UTF-8 字节偏移，由平台适配器转换字符索引。
- 复合控件可通过 `Widget::semantics_focus_target` 指向保留后代作为动作后焦点，Scene 重新校验存在性、可见性、启用态与焦点域。
