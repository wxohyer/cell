# EUI 主题与样式

`ThemeDefinition` 是主题作者入口，保存配色方案、语义色、共享尺寸、排版与动效配置；
`resolve` 会验证并生成运行时 `Theme`。Frame 视觉从当前 `Theme` 的语义色即时派生，不再
保存一份可能与 Palette 漂移的副本。Typography 提供 `font.ui`、`font.body`、
`font.title`、`font.code` 与 `font.monospace` 语义角色。
默认深色用冷灰区分画布、面板和浮层。Cell Editor 在[外观偏好](../../app/cell_editor/src/global_preferences.rs)
中另提供中性石墨灰的「深色」和白色面板的「浅色」。控件从当前主题取色，实心强调色上的
文字和勾选符号使用 `on_accent`，深色分段控件用 `selection_surface()` 作为强调色文字的背景。

`ThemeTypography` 同时提供 Ant Design 归一化的排版 Token：正文 14 px / 1.5714，
Title 1–5 为 38/30/24/20/16 px，并分别使用对应行高。`FontRole` 只负责字体族与 fallback；
Typography Token 负责字号、行高和 `strong_weight`，两者不可混为同一个概念。

列表选项和树表单元格可通过 `SelectOption::with_marker`、`TreeGridRow::with_cell_marker`
附加 [`ThemedMarker`](../src/widgets/marker.rs)。调用方提供两套颜色，控件按当前主题选色。
色标只辅助辨认，保留文字、选项 ID 和无障碍名称。空间不足时优先显示文字。

声明式 Label 可用 `font-family` 覆盖语义角色；字体族由 `FontManager` 解析，Widget 不
接触字体路径。详见[字体系统](fonts.md)。

```rust
use eui::{Theme, ThemeDefinition, UiRuntime};

fn build_application_theme() -> Theme {
    ThemeDefinition::dark()
        .resolve()
        .expect("valid application theme")
}

fn use_light_theme(runtime: &mut UiRuntime) {
    runtime.set_theme(Theme::light()).expect("valid theme");
}

fn reduce_motion(runtime: &mut UiRuntime) {
    runtime
        .set_theme(runtime.theme().with_reduced_motion(true))
        .expect("valid theme");
}
```

`Theme::validate` 是主题进入运行时前的统一门槛：尺寸令牌必须为有限有效值，语义色必须
不透明，正文与次要正文在 Surface/Canvas 上至少达到 4.5:1 对比度。`UiScene`、`UiRuntime`
和 `DeclarativeUi` 的 `set_theme` 返回 `Result`；失败时保留原主题与当前控件状态。

## 浅色主题与动态控件

浅色模式把应用外壳（`shell`，顶栏／侧栏）、工作区舞台（`canvas`）、白色面板（`surface`）、输入表面（`field`）和悬停层（`elevated`）分开，三区明度逐档拉开。正文使用 `text`，辅助说明使用 `muted`，实心强调色按钮上的文字使用 `on-accent`。活动页签的浅蓝底由 `ThemePalette::selection_surface` 生成。需要在两种不透明令牌间取色阶时可用 `ThemePalette::blend`，混色比例表示第二个颜色的权重。

在已运行的场景中挂载新控件时，使用场景已校验的 `theme.apply_to_subtree(root.as_mut())` 将主题传给整棵新子树，包括隐藏和折叠的子项。工作台页签、属性行和过滤后生成的组件卡片都走这条路径。整窗换肤仍通过运行时的 `set_theme` 或带挂载输出的声明式更新入口，以便重新解析 CSS 令牌和刷新已绘制的内容。

组合控件构建时可用 `set_theme_style` 注册一个无捕获的样式函数，例如 `input.set_theme_style(|_, style| style.min_size.y = 28.)`。它先使用默认主题初始化，挂载和换肤时再基于当前主题的基础样式执行。后一次注册会覆盖前一次。需要完整接管样式时使用 `style_mut` 或 `with_style`。声明式控件通过 CSS 令牌定制，避免混用两种样式来源。

只需临时显示混合值或单位提示时，使用 `Select::set_placeholder_override`，传入 `None` 恢复原样式的提示。这样不会因修改提示文字而接管边框、背景和弹层的主题样式。

## 颜色空间

Theme、CSS、ColorPicker 和 `Color32` 都使用作者可读的未预乘 sRGB 字节。例如
`#D2D2D2` 在内存中仍是 `210, 210, 210`，不会在组件层提前转成另一组字节。UI mesh 上传
GPU 时统一把 RGB 转为线性浮点值，alpha 保持线性；sRGB swapchain 再完成显示编码。
诊断用的 CPU 烘焙路径遵循相同流程，避免运行画面与导出画面出现亮度差异。

Rust 主题实现应使用 `SrgbColor`、`color_from_srgb` 或 `color_from_srgb_rgba` 表达作者颜色，
不得在组件主题文件内手工 gamma/linear 转换。颜色选择和十六进制序列化始终返回作者 sRGB。

## 基础容器

`ContainerStyle`、`PanelStyle`、`ScrollbarStyle` 和 `DockPanelStyle` 都提供 `from_theme`；
`Panel::new`、`ScrollView::new`、`DockPanel::new` 默认跟随运行时主题，`with_style` 表示完整
自定义。Scrollbar 使用 `muted` 的透明度层级和 `accent` 的按压态；Dock splitter 使用同一
accent，因此基础布局不会再残留独立硬编码的深色配色。

`SplitterStyle::from_theme` 使用 border/accent/muted 表达分隔线、悬停／拖动和 grip，默认
2px 线、6px 热区、20px grip。内容表面由真实子控件提供。默认构造跟随主题，显式 Rust
style 保有所有权；声明式适配器保留未声明 Host 配置、实际尺寸与折叠状态，不在换肤时
重放 Panel 初值。悬停只 Paint；几何改变才 Layout，lazy 中途只画候选线。
首版折叠即时完成，详见 [Splitter](splitter.md)。

## 浮层阴影规范

所有浮窗类控件的默认阴影只引用 `ShadowLevel` 档位（`Theme::shadow(level)`），
不写死数值；同档一致、跨档可辨。浅色阴影色为冷色调 `#1C2940`，深色为纯黑
更高 alpha；spread 一律 0；背景统一 `surface` 单表面，边框 1px `border` 发丝线。

| 档 | 用途 | offset | blur | 浅 alpha | 深 alpha | 圆角 |
| --- | --- | --- | --- | --- | --- | --- |
| `Card` | 静态卡片（Panel 默认） | 0 4 | 16 | 26 | 56 | 按卡片 |
| `Tooltip` | Tooltip | 0 3 | 12 | 30 | 64 | 8 |
| `Popup` | Popover、菜单、右键菜单、各类下拉弹层、Message | 0 6 | 24 | 40 | 84 | 10 |
| `Window` | Window、Modal、Drawer | 0 12 | 32 | 46 | 96 | 12–14 |

Drawer 借 `Window` 档 alpha/blur，offset 朝贴边反侧。Frame 角色与档位对应：
`group` 无阴影靠边框（布局内分组，嵌套不层层投影），`elevated` 是弹出面板
预设（surface + 发丝边框 + Popup 档），`window` 与浮动 Window 同档同貌。
声明式 CSS 用 `token(shadow.card-color)`、`token(shadow.popup-offset)`、
`token(shadow.window-blur)` 等引用同一档位。

## 声明式 Token 与运行时主题

CSS 值可使用 `token(...)` 引用语义角色，例如：

```css
.card {
  background: token(color.surface);
  border-color: token(color.border);
  color: token(color.text);
  corner-radius: token(metric.corner-radius);
  font-size: token(typography.text-size);
}
```

支持 `color.shell/canvas/surface/elevated/field/border/text/muted/accent/on-accent/success/warning/danger`、
共享 `metric.*` 以及正文、段落、Title 1–5 的字号 Token。未知 Token 会在构建阶段作为 CSS
错误返回，避免静默降级。`UiDocument::build_with_theme` 和
`DeclarativeUi::new_with_theme`/`with_shared_resources_and_theme` 会用同一个 Theme 解析 CSS、
构建组件并设置 Canvas；首帧不再依赖一份分离的背景色参数。旧构造器保留给需要显式背景
色的嵌入场景。

`BuildOutput::style_source(widget_id, field)` 保留 `Inherited`、`Literal` 或
`ThemeToken` 来源。XML 属性覆盖 CSS 的同名字段；literal 保持固定，token 在
`DeclarativeUi::set_theme` 时重新解析。直接 `style_mut` 接管完整样式；组合控件的
`apply_style_patch` 接管变更字段，后续主题更新保留这些运行时覆盖。

样式适配器与工厂一起注册。`WidgetFactoryRegistry::register_style_adapter` 接受
`WidgetStyleAdapter`：prepare 阶段读取现有控件并验证全部新值，返回不会失败的
`PreparedWidgetStyle`，commit 阶段原地更新。所有目标准备成功后才改变运行时主题，
工厂不会再次调用；失败保留旧主题和控件状态。适配器必须保持 ID、子节点和编辑状态，
禁止在 prepare 中修改外部状态。`typed_with_setter` 允许控件所有者提供准确的
Paint/Layout setter 和整份样式所有权判定；`stateful` 的状态只在成功应用后保存。

自定义控件使用 token 时必须在 descriptor 的 `style_properties` 中声明字段并注册
适配器，否则构建失败。共用 CSS 类可能含有仅对其它内置标签有效的字段；这些字段通过
`BuildOutput::style_diagnostics()` 明确报告，不作为该控件的动态绑定。比如 VBox/HBox
只负责布局，其 background/border-color 不绘制表面，需用 Frame 表达装饰。

基础控件的动态样式使用字段度量比较：颜色更新请求 Paint；字体、尺寸和布局参数更新
请求 Layout。未声明字段以当前主题为基线，不再因只写一个字号而冻结默认深色样式。
SVG Icon 的声明式 color 同样在绘制时读取最新值，显式 `SvgIconOptions` 仍拥有其颜色。

Button 的声明式适配器在 prepare 中完成 size preset、作者覆盖和运行时样式所有权的
解析，commit 一次应用最终样式与尺寸元数据。纯颜色换肤和重复同主题不会因暂时重置
字号或 padding 额外请求 Layout；真正的最终度量变化仍请求 Layout，且不会清除已有失效。

`on-accent` 是 Accent 表面上的语义前景色，并与 Accent 一起接受 4.5:1 对比度校验；按钮、
Badge 和工作台主要操作不应再各自硬编码白色。

Density 是 Theme 的正交轴：`ThemeDensity::Compact` 使用 28/32/40 px 控件高度与 8 px
基础间距，`Comfortable` 使用 32/36/44 px 与 10 px。通过
`ThemeDefinition::with_density` 生成密度变体，组件继续只消费共享 metrics，不各自维护
“紧凑模式”布尔值。

主题切换保留 Widget 树、焦点和控件值，只使受主题管理的控件失效并重新布局或绘制。
默认构造的控件受主题管理；`with_style`、`style_mut` 表示调用方接管完整样式。
声明式 CSS/XML 仅拥有出现的字段，其余字段继续从新主题派生。当前 `Button`、`Checkbox`、`RadioButton`、
`SegmentedControl`、`Slider`、`Switch`、`TextInput`、`AutoComplete`、`InputNumber`、`Label`、`Divider`、
`ProgressBar`、`Badge`、`Collapse`、`ColorPicker`、`Select`、`TimePicker`、`DatePicker`、
`Menu`、`ContextMenu`、`Dropdown`、`TabView`、`Popover`、`Popconfirm`、`Modal`、`Drawer`、
`Window`、`Message`、`Text`、`Icon`、`Image`、`ListView` 与 `TreeView`
已接入这一协议，其他控件在迁移前
继续使用各自的 typed style。

局部样式覆盖使用 `StyleOverride<T>` 表达：`Inherited` 继续读取当前 Theme，`Override(T)`
只拥有该字段。对于 `Option<T>` 样式，`StyleOverride<Option<T>>` 能区分“继续继承”和“显式
清除为 none”。声明式构建器只有检测到对应属性时才进入显式样式路径；读取一个空的 CSS
规则不会再把整个控件冻结在默认深色样式。`with_style` 仍表示调用方有意提供完整 typed
style；需要保留主题继承时应使用字段 setter/patch，而不是先复制整份默认 style。

Theme 传播由 `UiScene` 对 retained tree 执行一次 `visit_all_children_mut` 深度遍历。这里的
“all”包括不可见 Modal、折叠的 Collapse 内容、关闭的 Window 和非活动 Tab；它们在再次
显示时不应短暂保留旧主题。组合组件只更新自己拥有的样式，不再递归调用普通子节点的
`apply_theme`。Inspector 等内部编辑器必须原地刷新 style，禁止通过重建编辑器来换肤，因而
光标、IME、焦点、选择、Widget ID 和未提交值都会保留。

`FrameContainer::themed` 使用 `FrameRole` 解析 Theme 中的 Frame、palette 和 metrics；
Theme 切换会刷新角色基线，同时保留通过 setter 或声明式 CSS 写入的 Margin、fill、stroke、
rounding 与 shadow override。`FrameContainer::new` 仍是完全自定义路径，不受主题覆盖。

`Switch` 默认采用 44 × 22 px 轨道与 18 px 白色滑块，小号为 28 × 16 px 与 12 px 滑块；
两态内容按较宽一侧稳定撑宽，轨道和滑块都使用覆盖率
抗锯齿网格。开关位置、
hover、press 和仅键盘可见的 focus 环由共享 `MotionTheme` 驱动；动画只产生 Paint 失效，
不会在每一帧重复布局。

`Checkbox` 使用 16 px 选择框，并复用 hover、press、focus 与 selection 动画通道。
勾选内容在切换时渐入/渐出；默认主题使用覆盖率抗锯齿几何，显式带阴影的自定义样式则
保留原有阴影绘制路径。

`RadioButton` 使用 16 px 圆环和 6 px 选中圆点。圆环与圆点都走覆盖率抗锯齿路径，
圆点以 selection 通道同步缩放和渐显，状态帧同样只触发 Paint。

`Slider` 使用 4 px 轨道和 14 px 圆形滑块。轨道、完成段、滑块及键盘焦点环默认均使用
覆盖率抗锯齿网格；hover、drag 和 focus 颜色由共享 interaction motion 插值，数值拖拽
仍保持即时响应。

`SegmentedControl` 使用无间隙共享轨道；当前项在深色主题使用 Elevated、浅色主题使用 Surface，
带轻阴影，三档行高为 24 / 32 / 40 px。横纵方向、block 均分和胶囊形状保持同一主题来源。
Light 默认轨道为作者 sRGB #F5F5F5，显式 Rust/CSS background 可覆盖。切换时选中矩形的位置
与尺寸使用 AntD 的 300ms / cubic-bezier(0.645,0.045,0.355,1)，跨项直接到达终点；初次
几何不做入场滑动。共享 motion 的 enabled/reduced-motion 控制该过渡；hover、press 和仅
键盘可见的项焦点环保留既有共享时序。持续动画只触发 Paint，Host/render 后的目标变化
仍唤醒控件；同项内的稳定指针移动不要求重建 mesh。

`TextInput` 提供 24 / 32 / 40 px、Outlined / Filled / Borderless / Underlined，基线从主题
计算后应用明确的宽高、字号、内边距和颜色。disabled / read-only、error / warning、hover
和 focus 使用真实交互状态；纯颜色变化只产生 Paint，尺寸、装饰或错误文案改变相应布局。
声明式在一次最终样式应用中同步 size / variant，避免中间 preset 产生重复 Layout。
完整字段与状态合同见[TextInput](text-input.md)。

`InputNumber` 使用统一 AA 文字与圆角矩形边框，支持拖拽增量、disabled、readonly、error、
Focus 外环与 hover/press 渐变。Tab 聚焦时显示外环（focus ring），并且错误文案会影响布局高度，
保证与 `TextInput` 在输入反馈与动画契约上保持一致。

`ListView` 使用 32 px 行、完整行 hover/selection 面和 3 px Accent 选择指示条；主文字与
右对齐辅助文字共享布局。`TreeView` 使用 8 px 层级缩进、16 px 右/下 Chevron 指示槽、区分活动分支和悬停状态的连续竖向层级引导线和
完整行选择面，并支持 16 px 前置图标、辅助文字和紧凑 Badge。两者的 hover、press 与仅键盘
可见 Focus 均由共享 motion 驱动。

控件实现 `Widget::apply_theme` 时应只更新由主题拥有的字段，并准确返回 Paint 或 Layout
失效。颜色变化通常是 Paint；控件高度、padding、字体尺寸和圆角参与几何生成时属于
Layout。持续动画应通过 `Widget::needs_frame` 请求下一帧。
