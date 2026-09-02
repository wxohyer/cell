# ADR-0011：统一 EUI 输入、事件、图层与焦点内核

- 状态：Accepted
- 日期：2026-08-18

## 背景

EUI 已经提供布局、主题、声明式构建和大量基础控件，但输入帧还需要通过逐项方法写入
`UiRuntime`，控件交互同时存在事件传播与场景类型判断两条路径，浮层由场景按具体控件
分别收集，焦点则只保存单个 Widget ID。继续在这些机制上追加控件，会让新控件必须修改
`UiScene`、声明式 Builder 和 `UiFrame`，也无法统一解决浮层穿插、点击穿透、模态焦点与
键盘操作。

本 ADR 记录 EUI 内核演进必须遵守的目标约束。状态为 Accepted 表示目标架构已经采纳，
不表示下述机制已经全部实现；当前能力仍以源码、crate README 和验证结果为准。

截至 2026-08-19，单帧输入依赖方向、FocusManager/Modal scope、统一 Action 输出流、
OverlayManager/Portal 以及 UiMesh 保序绘制区段已经实现。Button、Checkbox、RadioButton、
Switch、Slider、InputNumber、TextInput、TimePicker、DatePicker、Select、Segmented、
Collapse、Dropdown、ContextMenu、ColorPicker、Popover、Popconfirm、Window、Modal 与
ScrollView，以及 Menu、TabView、ListView、TreeView 已迁移到 Widget 级运行时协议；布局
请求和光标输出也已进入 `WidgetUpdate`。Message、Inspector 与 DockPanel 完成迁移后，
内置控件交互已不再由 `UiScene` 的具体类型链驱动；控件专用 typed-event 数组与
`WidgetRole` 已删除。Pointer、Wheel、Key、Text、IME、Focus 和 Command 已接入同一个传播路由；命中、
浮层 viewport、IME 光标和隐藏页面查找也已改为 Widget 协议，Scene 生产路径不再依赖具体
控件 downcast。`EventContext` 已统一承载 Action、焦点、指针捕获、失效、光标与剪贴板输出，
Canvas、Panel/ScrollView scrollbar 和 LogView 已使用显式捕获；尚未重写状态机的控件由
Widget 默认事件适配器通过 `EventContext` 请求捕获，Scene 不再自动保留按压路径。指针流
异常终止会分发 Pointer Cancel，控件据此清除 pressed/dragging
状态。Scene 已退出逐帧、全树聚合 `WidgetInteraction`：旧控件只在真实路由事件到达时通过
Widget 默认事件适配器更新，Scene 内的 `LegacyInteraction` 分支和 `WidgetEventMode` 已删除；
动画与计时器统一由 `Widget::update_frame` 推进。声明式内置构造、默认
binding 和完整 `WidgetDescriptor` schema 已进入统一 Registry；内置/自定义工厂共用一张
注册表，双向绑定适配器和复合控件递归构建上下文也随注册项提供，Builder 的集中绑定
downcast 链已经删除。布局已公开并实际使用
`LayoutConstraints`/`measure`/`arrange` 两阶段契约；Panel 与 ScrollView 共用唯一的
`ScrollMetrics`/`ScrollbarState` 几何和交互算法。布局尺寸在公共边界归一化为有限非负值，
Panel、线性/换行/网格容器使用真实约束测量并支持结构增删；`LayoutParticipation` 取代容器
对 Modal 等具体类型的识别，统一表达普通流和覆盖层。
Scene 已可从统一 Widget 状态生成平台中立的 Semantics Tree；主题注入会校验尺寸、透明度
和正文对比度。默认字体在构建期验证 LFS 状态、SFNT/TTC 目录和表边界，动态字体解析改为
可恢复错误。

## 决策

### 单一输入边界

- `input` 负责平台事件归一化，EUI 不接收原始 `winit::WindowEvent`；
- 每一帧只向 `UiRuntime` 提交一个不可变、平台无关的 UI 输入快照；
- 输入快照统一表达指针、滚轮、键盘、修饰键、文本、IME composition、剪贴板编辑命令、
  窗口焦点和帧时间；
- 完成迁移后，`input` 不再通过 feature 依赖 `eui`，平台桥接由依赖方向更高的集成层或
  EUI 对平台无关输入类型的消费实现承担。

### 单一事件路由

- 命中测试生成根到目标的稳定路径，事件只沿 Capture、Target、Bubble 三个阶段传播；
- Pointer、Wheel、Key、Text、IME、Focus 和 Command 使用同一事件路由；
- 指针捕获、焦点请求、浮层打开与关闭、失效请求和业务 Action 通过 `EventContext` 表达；
- `UiScene` 不得通过具体控件 downcast 决定交互行为；自定义 Widget 实现公共协议后即为
  一等交互节点；
- 控件向应用只输出统一的 `UiAction` 流；服务请求由 `EventContext` 承载，不保留控件专用
  `UiFrame` 事件数组。

### 全局图层与堆叠上下文

- EUI 只有一个 Overlay Manager，登记所有 Popup、Window、Drag Preview、Modal、Toast
  和 Tooltip；
- Overlay Entry 包含 owner、anchor、stacking context、稳定顺序、placement、dismiss
  policy、pointer policy 和 focus scope；
- 绘制、命中测试、裁剪、事件阻断和焦点约束读取同一份 Overlay Stack；
- Popup 通过 Portal 脱离普通容器裁剪。Window 与 Modal 建立堆叠上下文，使内部 Popup
  高于所属表面，但不能穿过更高层的 Modal；
- 应用根使用 `ApplicationLayerHost` 持有唯一全屏 Content 和应用级 GlobalOverlays owner；
  它不建立第二套图层列表，排序、命中、阻断和焦点仍由同一个 OverlayManager 决定；
- UI 绘制结果保持几何、图片和文字的原始批次顺序，不再通过删除被高层矩形覆盖的低层
  字形来模拟图层。

### 全局焦点管理

- Focus Manager 统一拥有当前焦点、输入模态、焦点作用域、Tab 顺序和焦点历史；
- 焦点变化产生 FocusIn/FocusOut，区分 Pointer、Keyboard 与 Programmatic 来源；
- Modal 必须锁定焦点，Popup 可以声明初始焦点与循环策略，关闭后恢复到稳定 owner；
- Widget 隐藏、禁用、移除或离开活动 Tab 时必须重新验证焦点；
- 复合控件可以使用 roving focus，并提供 Enter 默认操作和 Escape 取消操作。

### Widget、布局与声明式扩展

- Widget 公共状态统一承载 ID、visible、enabled、hit-test、invalidation、focus policy 和
  accessibility semantics；
- 布局收敛为明确的 measure constraints 与 arrange rect；滚动行为只保留一个实现；
- visibility 与 layout participation 是正交协议：Collapsed 不占布局，Hidden 保留布局但
  不绘制/命中，Overlay 不占父容器普通流并在流内容之后绘制；
- 内置和应用自定义控件使用同一 Widget Descriptor 注册路径，Descriptor 描述构造、属性、
  样式、绑定、Action 和 child/slot policy；
- 新增自定义 Widget 不应修改 `scene.rs`；新增声明式控件只需注册 Descriptor。

### 兼容迁移

> 2026-08-19：本节原有的“持续保持所有消费方编译”策略已由
> [ADR-0012](0012-eui-kernel-2-breaking-migration.md) 替换。下表保留历史迁移映射，
> 正式内核现在会在替代协议落地后立即删除旧机制。

原迁移映射如下；当前是否完成以源码和 ADR-0012 的删除门槛为准：

| 当前入口 | 目标入口 | 过渡策略 |
| --- | --- | --- |
| `UiInputFrame::apply` 与 `UiRuntime` 逐项输入方法 | `UiRuntime::update(size, &UiInputFrame)` | 旧方法转为一帧适配器并标记弃用 |
| `update_widget_interactions` 聚合状态 | `Widget::handle_event` + Scene Event Router | Scene 已删除全树聚合与 Legacy 分发分支；尚未重写状态机的控件由 Widget 默认方法逐事件适配，动画与计时器走独立 `update_frame` |
| `UiFrame` 控件专用事件数组 | 统一 Action/Event 流 | 已删除，声明式绑定直接消费 Action |
| Scene 中 `visit_*_overlays` | `OverlayManager` | 按 Select、ColorPicker、Dropdown、Window、Modal 顺序迁移 |
| `focused` 与全树循环 Tab | `FocusManager` + `FocusScope` | 先镜像现有焦点，再切换所有权 |
| Panel 与 ScrollView 两套滚动 | 共享 viewport/scrollbar 内核 | Scene 统一调用 `Widget::handle_scroll`；两种容器共用滚动度量、thumb 布局、轨道点击、拖拽和取消算法 |
| Builder 标签 match 与绑定 downcast | Widget Descriptor Registry | 内置与自定义注册均可查询属性、样式、默认绑定、Action 和 child policy |

## 质量门槛

- 输入、事件、图层和焦点契约必须有独立单元测试；
- GUI 行为除编译和单元测试外，还必须在 EUI Showcase 实际检查；
- Overlay 测试至少覆盖 Window 内 Popup、Modal 内 Popup、嵌套 Popup、外部点击和底层阻断；
- 焦点测试至少覆盖 Tab/Shift+Tab、隐藏/禁用、Modal trap、关闭恢复和键盘/指针模态；
- 桌面与 `wasm32-unknown-unknown` 分别编译验证；
- EUI 构建必需资源不得是未物化的 Git LFS pointer，字体在编译期校验容器签名。

## 后果

- EUI、input、render 与 eui_winit 按里程碑迁移；探索期 App、arena 和 examples 不约束旧接口
  的删除时机；
- 有序绘制批次与 Overlay Stack 会改变渲染数据契约，需要单独的性能和视觉基线；
- 统一事件路径后，事件处理复杂度主要与命中路径相关，而不是每帧对所有控件执行类型判断；
- 应用可以依赖稳定 Action、Overlay 和 Focus 契约，不再复制弹层与模态宿主；
- accessibility、IME 和键盘规范成为基础能力，而不是由每个 App 补丁实现。

## 替代方案

- 继续为每个新控件扩展 Scene：短期改动小，但类型分支、事件数组和浮层特例会持续增长；
- 只增加全局 z-index：无法同时解决容器裁剪、命中顺序、Modal 内 Popup 与焦点作用域；
- 直接一次性重写 EUI：可以快速得到整洁接口，但会同时破坏已有应用和视觉行为，缺少可审查
  的回归边界；
- 让应用拥有 Overlay 和 Focus：会导致每个 App 重复实现同一基础机制，不符合 EUI 服务
  后续应用的定位。
