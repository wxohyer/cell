# EUI 事件系统

## 传播阶段

指针事件先命中测试得到从根节点到目标控件的路径，然后依次执行：

1. Capture：从根向目标传播；
2. Target：只处理目标控件；
3. Bubble：从目标向根返回。

控件可以通过 `EventContext::stop_propagation` 终止后续传播。事件回调还可以直接发出
`UiAction`，请求焦点、指针捕获/释放、Paint/Layout 失效，并返回光标或剪贴板输出；Scene
按传播顺序合并结果，同一种单值请求以后到的处理器为准。

`UiEventKind` 覆盖 Pointer、Wheel、Key、Text、IME、Focus 与 Command。Pointer 包含
Primary/Secondary button 以及 Down、Move、Up 和 Cancel；Cancel 表示指针流在没有匹配 Up
的情况下结束。Secondary button 使用同一命中与传播路径，但不会进入旧控件的主按钮
`EventState`，自定义控件可直接处理它以打开 Context Menu。Pointer/Wheel
沿命中路径传播；键盘、文字、输入法和编辑命令沿当前焦点路径传播；FocusOut/FocusIn
在焦点所有权改变时分别沿旧路径和新路径传播。所有类型共享 Capture、Target、Bubble
与停止传播语义，Wheel 被停止后不会继续执行控件滚动回退。

PointerEvent 同时携带当前 `UiModifiers` 快照，因此拖动组件可以区分 Alt/Option Copy、
Shift 约束等语义，而不读取 Winit 原始事件。修饰键从 `UiInputFrame` 进入 Scene，并对
Down/Move/Up/Cancel 及边界 Enter/Leave 保持同一帧快照。

所有控件统一从 `Widget::handle_event` 进入；Widget 默认实现把单个路由事件归一为
`EventState` 并调用组件状态机。需要 Capture/Bubble、次键或专用键盘语义的控件直接覆盖
`handle_event`。Scene 不含 `WidgetEventMode` 或 Legacy 分发分支，也不再每帧向整棵树广播
聚合交互快照。
动画和计时器通过 `Widget::update_frame` 独立推进，不会重放输入。
`WidgetUpdate` 与 `EventContext` 统一回传 Action、焦点、剪贴板、失效和光标请求；
`ScrollView` 通过 `Widget::handle_scroll` 消费滚轮。控件专用事件数组和 `WidgetRole` 已删除，
声明式绑定与应用命令直接消费 `UiAction`。

Escape 在 `input::UiInputFrame` 中归一化为单帧 cancel 请求。Overlay Manager 从全局栈选择
最上层符合关闭策略的 owner，通过 `Widget::dismiss_overlay` 在同一事务内关闭并输出 Action；
outside-click 也走同一路径，关闭浮层的按压不会穿透到底层控件。关闭策略是可组合状态，
分别声明 outside pointer、Escape、modal background 与 timeout，而不是由 Scene 猜测控件类型。

选择 Action 使用 index 加稳定 key（文本 key 或 UUID），不会为了兼容旧事件丢弃选项身份；
Picker、ColorPicker 和 Dropdown 分别输出结构化日期时间、颜色候选与打开来源；ColorPicker
单色使用 RGBA，渐变使用规范化 CSS Text，取消携带编辑开始值供绑定及宿主恢复。InputNumber 和
Popconfirm 分别保留 Incremented/Decremented 与 Confirmed/Cancelled 语义；Message Action
保留消息 ID、key 和关闭原因，Inspector Action 保留属性 key 与强类型值，DockPanel Action
保留调整区域与钳制后的实际尺寸。
旧控件公开的 `update_interaction` 可继续用于直接单元测试，但生产 Scene 只调用统一的
`Widget::handle_event`。Canvas、Panel/ScrollView scrollbar、LogView 及基础 pressable
控件已通过 `EventContext` 请求捕获和失效。破坏式删除策略见
[ADR-0012](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0012-eui-kernel-2-breaking-migration.md)。

## 指针捕获

Widget 在 pointer down 后可以捕获指针，直到 pointer up 或取消。Slider、Scrollbar、
窗口拖动等操作即使移出原命中区域也应继续收到事件，并在结束时可靠释放捕获。

事件处理器使用 `capture_pointer` 和 `release_pointer` 明确管理捕获；pointer up 后 Scene
还会无条件释放。窗口失焦、指针离开宿主或输入源消失时，Scene 会先沿捕获路径分发
Pointer Cancel，再清空路径，让控件结束 pressed/dragging 状态。尚未重写状态机的控件由
Widget 默认事件适配器在 Target 阶段发出相同请求；Scene 不再自动捕获命中路径。
拖动期间，Enter/Leave 仍按指针实际经过的区域派发。它们可以更新悬停状态，
只有当前手势的捕获者可以借此释放自己的捕获。经过的其他控件不能在这些通知中
接管或释放手势，后续 Move 和 Up 继续沿捕获路径派发。

## 祖先状态与异常结束

Scene 的焦点索引使用沿祖先继承后的可见性和 enabled 状态：Hidden 保留布局，但后代
不进入焦点链；禁用祖先的后代同样不接收输入。程序化焦点与 Tab 使用相同条件，语义树也
传播禁用状态。`with_widget_mut_preserving_structure` 会检测被编辑子树的交互状态变化，
必要时刷新索引，纯值与颜色变化仍保留路径索引。
捕获目标隐藏、禁用或退出活动路径时，Scene 发送 Cancel；FocusOut/Cancel 可沿全部拥有
节点到达非活动页签内容。已经移除的节点不再可访问时只清除 Scene 的对应状态。
TextInput 在 Cancel 和失焦时终止拖选，下一次 Down 重新建立选择锚点；普通 Leave 不取消捕获拖选。

## 焦点与文本

- `input::UiInputFrame` 把 Tab / Shift+Tab 转换为向前/向后的焦点导航，不把原始
  `WindowEvent` 暴露给 EUI 或应用控件。
- 左右方向键和上下方向键均保留为语义 `UiKey`；纵向导航控件不需要访问 Winit key code。
- 已展开且持有焦点的 Select 使用上下方向键、Home/End 移动高亮，跳过过滤掉和禁用的选项；
  导航不改变值，Enter 才提交，连续按键在列表边界停止。
- `FocusManager` 统一维护逻辑焦点、来源、`focus_visible`、导航请求和 FocusScope：指针
  点击可以建立文本编辑焦点，只有键盘顺序导航显示焦点视觉；Modal 打开时 Tab 在其
  子树循环，并自动选择 scope 内第一个可聚焦节点，关闭后在同一帧恢复此前的稳定焦点。
- 焦点有效性、TabIndex 顺序和 scope 包含关系读取 Scene 的稳定 Widget 索引，不再为每次
  验证递归扫描或按具体控件类型判断 enabled/visible。
- 文本输入由当前逻辑焦点控件消费，焦点描边只读取 `focus_visible`。
- TextInput 的 readonly 允许左右键、Home/End、选择与复制；插入、删除、剪切删除和提交不会修改或提交文本。
- 光标位置依据实际字体测量结果计算，不使用固定字符宽度。
- IME preedit 只进入组合文字视觉状态，Commit 才写入值；Copy/Cut/Paste 通过平台宿主
读写剪贴板，EUI 本身不依赖桌面剪贴板 API。
- 窗口失焦由输入快照表达，并清理按键、指针捕获和 IME 组合状态。

## 剪贴板事务

`UiFrame::clipboard_requests` 是宿主执行队列。每项包含 request id、窗口 session、
Copy/Cut/Paste、目标 WidgetId、编辑 revision 和焦点 generation。宿主使用
`request.completion(result)` 构造结果，再通过 `UiScene::complete_clipboard` 送回。
写入成功返回 `Ok(None)`，读取成功返回 `Ok(Some(text))`；不可用、权限拒绝和平台错误
分别表达。每项只接受一次结果，`UiFrame::clipboard_reports` 记录成功、失败或拒绝原因。

Copy 捕获当时的选中文本；Typography 的成功提示和 Completed action 等到平台确认。
Cut 在成功写入前保留文本和选区，回执生效后只发出一次 ValueChanged。Paste 与 Cut 都在
应用前重新检查可见/可交互状态、原窗口、焦点和编辑 revision。修改文本、选区、光标、
组合输入、切换焦点后再切回，或窗口失焦，都会使旧编辑请求失效。场景转移窗口时宿主
必须调用 `reset_clipboard_session`。未完成请求最多保留 64 项；超限最旧项报告 Superseded。

已有 payload 的原生 Paste 在命令所在输入事务中完成，保持与后续输入的顺序。
异步回执在当前帧已经排队的输入之后校验；因此用户的新编辑优先，回执不会覆盖新输入。
TextInput、AutoComplete/CommandInput 的内部编辑器、Typography 和 InputNumber 共用该
协议；数值输入继续沿用原来的过滤与提交规则。组合祖先通过
`descendant_clipboard_edited` 同步值变化，不重放按键或重复编辑。

自定义编辑器实现 `clipboard_snapshot` 和 `apply_clipboard_edit`，并从 EventContext 或
WidgetUpdate 发出 ClipboardIntent。普通复制动作仍可调用 `set_clipboard_text`。
`clipboard_text` 字段仅是旧的输出投影；迁移后的宿主只执行 `clipboard_requests`，不能
同时执行两者。应用自有复制入口使用 `request_clipboard_copy`。

## 滚动

`UiRuntime::scroll` 接收逻辑像素滚动量，沿命中路径从内向外调用
`Widget::handle_scroll`，由第一个实际改变偏移的控件消费。平台层负责把鼠标滚轮和触控板
事件转换为统一输入。`Panel` 和 `ScrollView` 都通过该协议接入，Scene 不再保留 Panel
具体类型分支；两者共用 `ScrollMetrics` 和 `ScrollbarState` 的滚动条几何与交互算法。

## 命中与场景服务

命中测试读取 Widget 的可见性、子节点裁剪和“控件表面优先”策略。Window、Modal、
ContextMenu、Dock splitter、Tab bar、Panel/Canvas/ScrollView 裁剪都由控件实现协议，
`UiScene` 不枚举具体控件类型。浮层 owner 通过 `prepare_overlay` 接收场景 viewport，文本
编辑器通过 `ime_cursor_rect` 提供候选窗口位置；自定义控件可使用相同能力，无需修改 Scene。

## 有序宿主输入

`UiRuntime::update_with_input` 按 `UiInputFrame::events()` 的顺序路由输入，计数和布尔
getter 只供宿主查询，不再生成第二份事件。imperative Runtime 方法按调用顺序进入同一
路由内核。应用在调用前排队的程序化焦点请求先于传入的平台事件流生效。

每次交互后先提交焦点、捕获、浮层和必要布局，下一事件使用更新后的目标。动画时钟、
Widget 帧更新和 Mesh 生成仍每帧执行一次。Paste 的 payload 在命令原位置插入一次；
IME 清空组合状态后提交文本。应用 Undo/Redo 等命令继续由 InputFrame 查询处理，不会
额外作为控件编辑命令派发。

外层 Workbench 分隔条捕获主指针后，同一帧内连续尺寸移动可以共用一次布局。仅当下一
Move 按待生效的分隔条热区仍命中原捕获路径时，Scene 才延后布局和对应的网格准备。每个
Move 和动作仍按序派发。折叠或展开立即提交布局。离开热区、浮层参与、释放、取消或
处理其他输入前也会完成待提交的布局。

`UiScene::update(size, UiInput)` 保留旧聚合格式的兼容入口，使用同一路由内核。
该格式本身没有到达顺序；需要保序的生产输入应使用 Runtime 的事件流入口。

## 激活动作与焦点保留

`Widget::activation_focus_policy` 默认为 `ActivationFocusPolicy::Default`，普通按钮点击仍转移
焦点并执行字段原有失焦提交。工具条的独立 action leaf 可声明 `Preserve`，基础 Button 可用
`set_activation_focus_policy`：指针按下的自动焦点选择以及控件的隐式自身焦点请求均保留
原字段，Pressed/Released/Activated 仍正常输出。应用收到语义动作后再决定取消 Draft 或拒绝
启动，不在平台指针坐标路径中判断业务。

辅助技术 `Activate` 同样尊重该声明。它使用明确的辅助激活上下文驱动正常 Pressable 逻辑，
不伪造字段失焦或按钮已聚焦；显式 `Focus`、Tab/Shift+Tab 和真实字段 Blur 不受此策略限制。
向其他控件显式请求焦点仍允许。该声明不表示“控件不可聚焦”，也不改变输入消费与指针捕获。

保留焦点的水平 Menu 可用同一 `set_activation_focus_policy(Preserve)`。打开后，顶层交互
浮层通过通用 `Widget::captures_overlay_keyboard` 接管 Key/Text/IME/剪贴板命令，
`EventContext::owns_overlay_keyboard` 与真实 `is_focused` 分开。菜单消费文字、IME 和
剪贴板命令，方向/Home/End/Enter 导航；Escape 仅关闭弹出层。进入/退出该输入所有权会
退休异步剪贴板租约，捕获期间不提供底层字段的 clipboard offer，但不产生字段 FocusOut。

水平菜单展开项的正式语义树包含弹出 leaf，虚拟身份使用外层 Menu 的稳定 ID 与菜单 key；
刷新布局或主题不会改选择身份，辅助 Activate 复用正式菜单处理。普通 Menu 默认不启用
保留策略，显式 Focus/Tab 仍能进入菜单。该能力不改变其他浮层的既有 focus scope。

Host 的输入适配器可通过只读 `UiScene::interaction_keyboard_owner` 或
`overlay_keyboard_owned` 选择更高优先级键盘上下文：查询返回顶层 capturing overlay 或
focus scope 的 owner，与实际路由共用判定。capturing overlay 接收键盘流；focus scope
继续路由到原本获得焦点的后代。宿主应在这种上下文内先让浮层消费取消意图，避免提前
把菜单 Escape 当作作者字段取消；查询不检查设备键码或菜单在屏幕上的位置。
