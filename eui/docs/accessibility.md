# 无障碍语义与动作

`UiScene::semantics_tree()` 提供可见节点的角色、名称、值、状态、屏幕逻辑坐标、
焦点和可执行动作。真实 Widget 及其结构祖先的禁用状态向下生效，隐藏节点不进入快照；活动 Modal 只保留
模态分支及祖先容器，背景动作被拒绝。滚动容器的位移累计到后代边界。

自绘条目由 `Widget::semantics_children()` 声明：`id` 是稳定条目身份，`owner` 是
执行其动作的保留树 Widget。Tree 使用 TreeNode ID，Tab 使用 TabId，Menu 使用
以 owner 与 key 派生的 UUID。折叠、隐藏和再展开不改变条目的语义身份。
虚拟层级只表达语义关系，条目是否继承父条目禁用由 owner 的同一输入策略决定。
TreeNode 的 `enabled` 作用于本项，启用子项不会仅因父项禁用而失去辅助动作；
真实 Tree owner 或结构祖先禁用时，全部后代仍不可执行动作。

`UiRuntime::perform_semantics_action` 将请求送入正常有序事务。宿主跨来源合并时使用
`perform_semantics_action_after_input(request, event_count)`，在收集后续窗口事件之前
记录当前输入位置。Scene 先校验目标、有效状态、模态范围和声明动作，再提交焦点，
调用 Widget 动作并投影原有 `UiAction`。动作不直接修改应用业务对象。

首批支持：

| 控件 | 动作 |
| --- | --- |
| Button | Focus、Activate（复用 Enter 路由） |
| RadioButton | Focus、Activate；选中项重复激活幂等，禁用项拒绝 |
| TextInput | Focus、SetValue、SetTextSelection；readonly 禁止 SetValue |
| TreeView | 稳定层级条目、Focus/选择、Activate、Expand、Collapse |
| ListView | 稳定条目、Focus、Activate；焦点与选择独立，激活才确认 |
| TabView | 稳定页签、Focus、Activate；手动激活，隐藏条带不暴露页签 |
| Collapse | 稳定标题、Focus、Activate、Expand、Collapse |
| Menu | 可见菜单条目、Focus、Activate、Expand、Collapse |
| ContextMenu | 当前打开代次的 MenuItem、Focus、Activate；关闭、重开或禁用拒绝旧目标 |
| ProjectBrowser AssetView | 资源 ListItem、Focus、Activate、ShowContextMenu；显示模式共用身份，来源/项目根/generation隔离 |
| Modal | 模态隔离、Dismiss、关闭后的焦点恢复 |

Focus/Activate 自动尝试滚动至可见区域，也可显式请求 ScrollIntoView。
文本选择协议使用 UTF-8 字节偏移，控件验证边界；平台适配器负责转换其字符索引。
AutoComplete 等输入包装器通过后代编辑通知同步值，每层只发一次 ValueChanged。

复合控件的虚拟字段可用 `Widget::semantics_focus_target` 指定保留后代作为动作后的
编辑焦点。Scene 在执行动作后重新校验该后代是否存在、可见、启用且属于当前焦点域，
不允许借此跳转到无关控件，也不在目标无效时回落到 owner。这样字段入口可以启用
并聚焦同一个真实 TextInput，无需维护另一份文字缓冲。

平台桥与支持范围见 [eui_winit](../../eui_winit/README.md#无障碍)。其它控件已有只读
语义快照不代表完整操作支持；自定义控件需声明 actions 并实现对应入口。
