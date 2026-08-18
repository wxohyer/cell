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
Down、Move、Up 和 Cancel；Cancel 表示指针流在没有匹配 Up 的情况下结束。Pointer/Wheel
沿命中路径传播；键盘、文字、输入法和编辑命令沿当前焦点路径传播；FocusOut/FocusIn
在焦点所有权改变时分别沿旧路径和新路径传播。所有类型共享 Capture、Target、Bubble
与停止传播语义，Wheel 被停止后不会继续执行控件滚动回退。

Button、Checkbox、RadioButton 与 Switch 已直接消费 `Widget::handle_event`；其他旧控件由
同一事件路由逐事件适配到 `update_runtime`，Scene 不再每帧向整棵树广播聚合
`WidgetInteraction`。动画和计时器通过 `Widget::update_frame` 独立推进，不会重放输入。
`WidgetUpdate` 与 `EventContext` 统一回传 Action、焦点、剪贴板、失效和光标请求；
`ScrollView` 通过 `Widget::handle_scroll` 消费滚轮。控件专用事件数组在兼容期继续保留，
并由独立适配器从 Action 结果生成。

选择 Action 使用 index 加稳定 key（文本 key 或 UUID），不会为了兼容旧事件丢弃选项身份；
Picker、ColorPicker 和 Dropdown 分别输出结构化日期时间、RGBA 与打开来源；InputNumber 和
Popconfirm 分别保留 Incremented/Decremented 与 Confirmed/Cancelled 语义；Message Action
保留消息 ID、key 和关闭原因，Inspector Action 保留属性 key 与强类型值，DockPanel Action
保留调整区域与钳制后的实际尺寸。
旧控件公开的 `update_interaction` 可继续用于直接单元测试，但生产 Scene 只在对应路由事件
到达时调用逐事件兼容适配器。Canvas、Panel/ScrollView scrollbar、LogView 及基础 pressable
控件已通过 `EventContext` 请求捕获和失效。兼容删除约束见
[ADR-0011](../../docs/adr/0011-eui-runtime-foundations.md)。

## 指针捕获

Widget 在 pointer down 后可以捕获指针，直到 pointer up 或取消。Slider、Scrollbar、
窗口拖动等操作即使移出原命中区域也应继续收到事件，并在结束时可靠释放捕获。

事件处理器使用 `capture_pointer` 和 `release_pointer` 明确管理捕获；pointer up 后 Scene
还会无条件释放。窗口失焦、指针离开宿主或输入源消失时，Scene 会先沿捕获路径分发
Pointer Cancel，再清空路径，让控件结束 pressed/dragging 状态。迁移期对尚未显式请求的
pointer down 保留自动捕获命中路径的兼容回退，新控件不应依赖该回退。

## 焦点与文本

- `input::UiInputFrame` 把 Tab / Shift+Tab 转换为向前/向后的焦点导航，不把原始
  `WindowEvent` 暴露给 EUI 或应用控件。
- `FocusManager` 统一维护逻辑焦点、来源、`focus_visible`、导航请求和 FocusScope：指针
  点击可以建立文本编辑焦点，只有键盘顺序导航显示焦点视觉；Modal 打开时 Tab 在其
  子树循环，关闭后恢复此前的稳定焦点。
- 文本输入由当前逻辑焦点控件消费，焦点描边只读取 `focus_visible`。
- 光标位置依据实际字体测量结果计算，不使用固定字符宽度。
- IME preedit 只进入组合文字视觉状态，Commit 才写入值；Copy/Cut/Paste 通过平台宿主
  读写剪贴板，EUI 本身不依赖桌面剪贴板 API。
- 窗口失焦由输入快照表达，并清理按键、指针捕获和 IME 组合状态。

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
