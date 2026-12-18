# EUI 图层管理规范

本文是 EUI 图层、浮层、命中阻断和浮层焦点的规范性文档。后续新增 Popup、Window、
Popover、Drawer、Modal、Message、Drag Preview 或应用级浮层时，必须遵守本文；当前 API
和层级数值仍以
`widgets/overlay.rs` 为最终权威。

## 目标与边界

EUI 使用一个 `OverlayManager` 管理所有脱离普通内容绘制顺序的表面。它不是一套只影响
绘制的 `z-index`：同一份浮层栈同时决定绘制顺序、Portal、命中阻断、关闭顺序、焦点作用域
和嵌套堆叠上下文。

应用和 Widget 不得各自维护第二套浮层列表，也不得通过“最后再画一次”、删除底层文字、
使用任意超大层级值等方式修复覆盖问题。布局覆盖、全局浮层和视觉装饰是三个不同概念：

- `LayoutParticipation::Flow`：参与父容器正常测量和排列；
- `LayoutParticipation::Overlay`：覆盖在父容器内容上，不消耗普通布局流空间；
- `OverlayDescriptor`：进入 Scene 的全局浮层栈，获得统一排序、Portal、命中和焦点语义；
- 阴影、描边和背景：只是同一 Widget 内部的绘制，不创建系统图层。

`LayoutParticipation::Overlay` 与 `OverlayDescriptor` 相互独立。局部角标可以只使用布局覆盖；
Dropdown、Window、Drawer 等全局浮层必须提供 `OverlayDescriptor`。不能把布局覆盖当成全局
Portal，也不能因为一个 Widget 使用 Portal 就让它参与父容器普通布局。

## 应用根级图层宿主

应用级界面使用 `ApplicationLayerHost` 表达一个全屏 `Content` 与一组稳定的
`GlobalOverlays` owner。它只负责 Widget Tree 所有权，不维护第二套层级或 z-index：

- `Content` 恰好一个并始终填满 Scene viewport；
- `GlobalOverlays` 子项必须使用 `LayoutParticipation::Overlay`；
- 项目创建、全局设置、命令面板等应用级 Modal 挂在 `GlobalOverlays`；
- 控件 Popup 和文档局部浮层仍保留在自己的逻辑 owner 子树；
- 所有浮层继续通过 `OverlayDescriptor` 进入唯一 `OverlayManager`。

不得把应用级 Modal 挂到 EditorArea、Sidebar 或 Panel 再依赖 Portal 模拟全局所有权。Portal
只改变绘制阶段，根级宿主负责提供稳定、与业务区域无关的 owner 路径。

## 图层模型

普通 Widget Tree 先绘制，之后 Scene 按 `OverlayLayer` 从低到高绘制六个正式浮层层级。
层级数值只用于内核排序，业务代码不得直接依赖或复制这些整数。

| 顺序 | 层级 | 当前值 | 典型控件 | 职责与约束 |
| --- | --- | ---: | --- | --- |
| 0 | Base / Flow | 不属于 `OverlayLayer` | Panel、Button、Text、布局容器 | 正常 Widget Tree；受父容器布局和裁剪约束，永远位于系统浮层之下。 |
| 1 | `Popup` | 10 | Dropdown、Select、AutoComplete、ColorPicker、TimePicker、DatePicker | 与触发器相关的选择面板；通常受最近活动内容 viewport 约束，支持外部点击和 Esc 关闭，不默认建立焦点作用域。 |
| 2 | `Window` | 20 | Window、`CustomWindow` | 可移动或独立工作的浮动表面；通常使用 Portal，并建立新的堆叠上下文，使其内部 Popup 位于本窗口之上。 |
| 3 | `Transient` | 30 | Popover、Popconfirm、ContextMenu | 短生命周期的上下文信息或操作表面；高于普通 Popup 和 Window 内容，但低于 Modal。 |
| 4 | `Modal` | 40 | Modal、Drawer、`CustomModal` | 中断底层任务的模态表面；使用 Scene viewport、阻断背景输入、建立焦点作用域和堆叠上下文。 |
| 5 | `Message` | 50 | Message、`CustomMessage` | 全局反馈与状态通知；位于其他 UI 表面之上，通常不获取焦点，只阻断自身可交互区域。 |
| 6 | `Drag` | 60 | `DragPreview` | 活跃指针事务的纯视觉拖拽反馈；始终位于 splitter、Popup、Modal 和 Message 之上，使用 `PassThrough`，不获取焦点。 |

同一堆叠上下文、同一层级内，Widget Tree 的稳定遍历注册顺序决定前后关系：后登记的条目
位于前面条目之上。不得从 `HashMap` 等无稳定顺序的数据结构直接生成同层浮层。需要
bring-to-front 时，应调整持有浮层的稳定模型顺序，而不是临时修改层级整数。

ColorPicker 的 Popup 显式启用焦点作用域，以容纳 HEX／RGB／HSB 等输入子控件；
关闭后这些子控件退出活动命中、辅助功能及焦点导航，不改变普通 Popup 的默认策略。

后续控件按交互语义选择层级，不按面积、颜色或产品重要性选择：

| 新表面语义 | 应选层级 | 建议 Kind / 策略 |
| --- | --- | --- |
| 选项列表、日期面板、自动完成候选 | `Popup` | 复用具体 Kind 或 `CustomPopup`；通常 outside-click + Esc。 |
| 可移动工具窗、浮动 Inspector | `Window` | `CustomWindow`；Portal + stacking context，按自身区域阻断。 |
| Tooltip、帮助气泡、右键菜单 | `Transient` | 具体 Kind 或 `CustomTransient`；Tooltip 通常 `PassThrough`，菜单按区域阻断。 |
| 拖拽预览 | `Drag` | 使用 `DragPreview` + `PassThrough`；只在拖拽事务存续期间存在，不得抢焦点或阻断落点命中。 |
| 命令面板、必须完成或取消的临时任务 | 根据是否锁定背景选择 `Modal` 或 `Window` | 锁定背景和焦点时使用 `CustomModal`；否则使用 `CustomWindow`，不能只因面积大就选 Modal。 |
| Toast、全局构建结果、短时系统反馈 | `Message` | `CustomMessage`；通常不抢焦点，仅自身交互区域阻断。 |

如果表面只是某个控件内部的 hover、selection、caret、resize handle 或 scrollbar，它不是
系统浮层，不应注册 `OverlayDescriptor`。

### 嵌套堆叠上下文

`Window`、`Modal` 和 `Drawer` 会创建堆叠上下文。其子树内的 Popup 继承父表面的
`stacking_path`，因此满足以下约束：

```text
第一个 Window
└── 该 Window 内的 Dropdown

后打开的同级 Window
```

窗口内部 Dropdown 高于所属 Window，但整个上下文仍低于后登记的同级 Window。Modal 内的
Popup 同理：它高于 Modal 内容，但不会穿过更晚、更高的 Modal 或 Message。`Message` 与
`DragPreview` 从根上下文开始排序，确保全局反馈和拖拽反馈不被局部上下文压住。

## OverlayDescriptor 契约

每个可见浮层 owner 通过 `Widget::overlay_descriptor()` 返回一个描述符。描述符消失即表示
该浮层退出全局栈。字段必须同时满足绘制和交互语义，不能只为了“看起来在上面”填写。

| 字段 | 规范 |
| --- | --- |
| `kind` | 使用最接近语义的 `OverlayKind`；拖拽必须使用 `DragPreview`，其它应用自定义控件优先使用 `CustomPopup`、`CustomWindow`、`CustomTransient`、`CustomModal` 或 `CustomMessage`。 |
| `bounds` | 表示该条目用于命中和阻断的有效边界。无遮罩 Drawer 应使用面板边界；有遮罩 Modal/Drawer 应覆盖可阻断的 Scene viewport。 |
| `pointer_policy` | 明确该条目如何阻断更低层指针，不得依赖绘制矩形推断。 |
| `dismiss_policy` | 明确允许哪些全局原因关闭；实际状态更新和 `UiAction` 仍由 owner 的 `dismiss_overlay` 实现。 |
| `focus_scope` | 只有需要锁定 Tab/程序化焦点的模态任务设为 `true`。普通 Popup 和 Message 不应无故抢占焦点。 |
| `portal` | 为 `true` 时，owner 在普通树绘制阶段跳过，在全局浮层阶段只绘制一次；用于摆脱普通父容器的绘制裁剪和顺序。 |
| `creates_stacking_context` | Window、Modal、Drawer 等可承载子浮层的独立表面设为 `true`；普通 Popup 不创建。 |

Popup 可使用 `OverlayDescriptor::popup(kind, bounds)` 作为标准起点。它提供 Popup 的默认指针
与关闭策略，但 Widget 仍需根据自身交互确认 `bounds`、Portal 和焦点语义是否合适。

## 指针、关闭与焦点

### 指针策略

| 策略 | 行为 | 适用场景 |
| --- | --- | --- |
| `PassThrough` | 不阻断低层命中 | 纯视觉、无交互的提示；应谨慎使用。 |
| `BlockWithin` | 仅在 `bounds` 内阻断 | 无遮罩 Drawer、Window、Message、自身区域可交互的浮层。 |
| `BlockAll` | 任意位置都由该浮层拥有最高阻断权 | 打开的 Popup，或带遮罩的 Modal/Drawer。 |

Scene 始终从栈顶向下选择第一个阻断条目，再沿该 owner 的稳定 Widget 路径分发事件。浮层关闭
按压期间仍须保持阻断，不能让同一次 pointer up 穿透并激活底层按钮。

### 关闭策略

标准关闭原因包括：

- `OutsidePointer`：指针按在浮层边界之外；
- `Escape`：Esc / Cancel 请求；
- `ModalBackground`：模态背景关闭；
- `Timeout`：Message 等定时关闭。

`OverlayManager` 只选择最上层、符合策略的 owner；owner 在
`Widget::dismiss_overlay(reason)` 中决定是否关闭并返回 `WidgetUpdate`。嵌套 Popup 内部点击
不得关闭父 Popup；Esc 每次只处理最上层允许 Esc 的浮层。

### 焦点作用域

`focus_scope = true` 的可见条目按浮层栈同步到 `FocusManager`：

1. 打开作用域时保存之前的稳定焦点；
2. 当前焦点若不在作用域内，选择作用域内第一个可聚焦节点；
3. Tab、Shift+Tab、指针和程序化焦点请求不得越过最上层作用域；
4. owner 的描述符消失后，恢复进入该作用域前的焦点；
5. 被恢复节点若已隐藏、禁用或移除，Scene 重新验证并选择合法结果。

普通 Popup 若只需要键盘导航，应由控件实现自身高亮或 roving focus，不应把所有 Popup 都
升级为 Modal focus scope。

## Viewport、裁剪与 Portal

Scene 在普通布局完成后调用 `prepare_overlays`：

- Modal、Drawer、`CustomModal`、Message、`CustomMessage` 和 `DragPreview` 获得完整 Scene viewport；
- 其他浮层继承最近活动内容区域与子节点裁剪相交后的 viewport；
- Popup 应在该 viewport 内完成翻转、偏移或尺寸限制，不能越过侧栏、滚动区域或所属窗口；
- Modal/Drawer 的全屏遮罩不能沿用局部父容器 bounds，否则会产生背景交互泄漏。

Portal 只改变绘制阶段，不改变 Widget 的所有权、事件路径或焦点路径。Portal owner 仍保留在
原 Widget Tree 中；Renderer 在正常树绘制时跳过它，再按全局 `stacking_path` 绘制一次。
浮层子节点和内部 Popup 因此仍能使用稳定 ID、Capture/Target/Bubble 路由和父级堆叠上下文。

## 单帧管理流程

每个需要布局或交互的帧遵循统一流程：

```text
安排普通 Widget Tree
    ↓
按继承 viewport 调用 prepare_overlay
    ↓
遍历活动 Widget Tree，收集 OverlayDescriptor
    ↓
构建并排序 stacking_path
    ↓
同步 FocusScope，选择最高层命中和关闭 owner
    ↓
分发事件并提交可能的二次布局
    ↓
重新收集浮层和校验焦点
    ↓
绘制普通树（跳过 Portal owner）
    ↓
按 Overlay Stack 绘制浮层
```

绘制、命中、关闭和焦点必须读取同一帧的 Overlay Stack。禁止在其中某一个阶段额外维护
“临时顶层”或使用不同排序规则。

## 新增浮层控件规范

新增或重构浮层控件时，按以下顺序设计：

1. 先判断它是局部布局覆盖，还是必须进入全局 Overlay Stack；
2. 从现有 `OverlayKind` 或对应 `Custom*` 类型中选择语义层，不因视觉需要新增系统层；
3. 明确 owner 的可见生命周期，关闭动画期间若仍需绘制和阻断，描述符也必须继续存在；
4. 定义准确 `bounds`、`pointer_policy` 和 `dismiss_policy`；
5. 明确是否需要 Scene viewport、Portal、堆叠上下文和焦点作用域；
6. 在 `prepare_overlay` 中计算最终几何，在 `render_overlay` 或 Portal owner 的正常
   `render` 中绘制；
7. 通过 `visit_children` 暴露当前活动子树，使嵌套浮层继承正确上下文；
8. 通过 `WidgetUpdate`/`EventContext` 请求失效、焦点、捕获和业务 `UiAction`；
9. 在声明式 Builder、公共导出、组件文档和 showcase 中完成同一契约；
10. showcase 必须使用按钮或真实触发器打开浮层，不能把弹出内容长期排进普通页面布局。

新增 `OverlayKind` 或 `OverlayLayer` 属于内核架构变更。只有现有六层无法表达新的输入、焦点
或跨上下文排序语义时才允许新增，并必须同步更新：

- `OverlayKind::layer()` 映射；
- 默认 Portal 与 stacking-context 规则；
- Scene viewport 路由（若有新的全局 viewport 语义）；
- 排序、嵌套、指针、关闭和焦点测试；
- 本文及相关 ADR。

仅为产品皮肤、业务优先级或单个 App 新增系统层不予接受。

## 验证门槛

每个新增浮层至少覆盖以下自动化验证：

- 浮层不改变前后普通兄弟控件的布局尺寸；
- 浮层不会被父容器错误裁剪；
- 同层顺序确定，Window/Modal 内 Popup 的嵌套顺序正确；
- 内部点击命中浮层，外部点击按策略关闭，且不点击穿透；
- Esc 只关闭最上层允许关闭的浮层；
- Modal/Drawer 阻断背景交互，无遮罩模式只阻断声明区域；
- FocusScope 内 Tab 循环、外部焦点请求拒绝、关闭后焦点恢复；
- 关闭动画期间绘制、阻断和失效状态一致；
- Desktop 与 `wasm32-unknown-unknown` 编译通过。

视觉和交互改动还必须在 EUI Showcase 实际检查：打开、关闭、嵌套、边缘 viewport、滚动
容器、焦点和高 DPI 分别记录，不能以编译通过替代视觉验收。

## 常见错误

| 现象 | 常见原因 | 修复方向 |
| --- | --- | --- |
| Popup 被滚动容器裁剪 | 在普通树中直接绘制，或未实现浮层绘制协议 | 使用 OverlayDescriptor，并按语义选择 Portal / `render_overlay`。 |
| 浮层打开后底层按钮仍响应 | `pointer_policy`、`bounds` 或关闭按压生命周期错误 | 让最高层 owner 保持阻断至完整 pointer 事务结束。 |
| Popup 推动后续控件或导致尺寸抖动 | 弹出面板仍参与普通布局流 | 触发器留在 Flow，弹出表面进入 Overlay；必要时使用 `LayoutParticipation::Overlay`。 |
| Modal 只遮住局部面板 | 使用父容器局部 bounds 作为 viewport | Modal/Drawer 使用 Scene viewport。 |
| Window 内 Dropdown 被另一个表面错误覆盖 | owner 未建立堆叠上下文，或子浮层未在 owner 子树中 | Window/Modal/Drawer 建立上下文，并通过活动子树遍历收集 Popup。 |
| Modal 打开后焦点仍能跑到底层 | `focus_scope` 未声明，或活动子树缺少可聚焦节点 | 启用作用域并校验焦点策略、可见性和子节点遍历。 |
| 同层顺序偶发变化 | 浮层来源使用无序集合 | 使用稳定模型顺序生成 Widget Tree。 |
| 文字覆盖面板但几何正常 | 几何、图片和文字被分开重排或手工剔除 | 保留 `UiMesh` 原始 draw-range 顺序，统一走 Overlay Stack。 |

## 相关实现与决策

- `eui/src/widgets/overlay.rs`：层级、条目、策略与排序；
- `eui/src/widgets/scene.rs`：viewport 准备、收集、命中、关闭、焦点同步和绘制；
- `eui/src/widgets/focus.rs`：嵌套焦点作用域与恢复；
- `eui/src/renderer.rs`：Portal owner 延迟绘制；
- [EUI 架构](architecture.md)；
- [事件系统](event-system.md)；
- [ADR-0011：统一 EUI 输入、事件、图层与焦点内核](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0011-eui-runtime-foundations.md)。

## 关闭候选与执行时校验

Escape 和 outside-pointer 只选择当前作用域内的最顶层可关闭表面。
Modal、Drawer、CustomModal 或显式 `focus_scope` 是屏障；上层不允许关闭时，
不能跳过它去改变背景浮层。手动 Popup 在实际位置阻断指针时，也不能关闭下方父层；
`PassThrough` 仍保持穿透，`BlockWithin` 的区域外仍可沿原输入路径处理。

行内触发器通过 `overlay_trigger_bounds` 参与关闭例外。Select 已登记真实 field，
再次点击只关闭一次，不先执行 OutsidePointer 后又打开。

执行关闭前从当前保留树重新核对策略、屏障、最顶层 owner 和 outside 原始位置。
查询后新打开的表面或新关闭的权限会使旧候选失效；不得重放同一用户输入绕过检查。
成功关闭即使只返回 Action，也须请求 owner Paint，让既有事务收尾重新收集 manager、
活动索引和焦点作用域；不能因同批后续预绘清掉脏标记而保留过期登记。

Modal 的 Escape/背景关闭字段 setter 保留独立覆盖，初始 Scene 和 Theme 切换不覆盖。
完整 `style_mut` 接管仍由调用方拥有整份样式。嵌套 Popup 一次 Escape 仅关闭一层，
模态关闭后恢复原有效焦点；这不要求引入新的应用命令、作品历史或布局分支。
