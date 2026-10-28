# Tooltip 文字提示

Tooltip 为真实子控件提供简短说明，提示表面不接收操作，不获取焦点。复杂内容或确认操作
继续使用 Popover / Popconfirm。基础控件的输入、主题与失效遵守
[组件公共契约](component-contract.md)，浮层进入[统一 Overlay 栈](layer-management.md)。

## 参考与当前实现边界

参考 [Ant Design Tooltip](https://ant.design/components/tooltip-cn/)，2026-10-28 核对。
以下区分官方参考事实、重构前 Cell 源码事实与本次设计选择；运行证据独立记录。

| 维度 | 官方参考事实 | 重构前 Cell 源码事实 | 本次 EUI 合同 |
| --- | --- | --- | --- |
| 用途 | 简短文字气泡 | 没有通用 Tooltip，专用控件分别绘制 | 新增包装真实子控件的正式 Tooltip |
| 触发 | hover 默认，可配置 focus/click | Slider、Progress 各有专用触发规则 | 默认 hover + focus，显式支持单一触发和手动控制 |
| 延迟 | 进入与离开默认 0.1 秒 | 专用提示通常即时显示 | 帧调度推进延迟，鼠标静止时也可完成 |
| 定位 | 十二位置及自动调整 | Dropdown 已有十二向几何 | 复用定位基础，提示不参与行内布局 |
| 箭头 | 隐藏或指向触发器中心 | 多处独立三角绘制 | 可配置箭头与中心对齐 |
| 空内容 | 空 title 禁用提示 | 各处分别处理 | 空内容立即关闭，子控件继续可用 |
| 键盘 | focus 需要配置 | 无通用提示焦点合同 | 默认支持 focus，Escape 关闭且抑制驻留重开 |
| 主题 | 提示有独立背景与文字色 | 专用提示有各自 Style | 默认黑底白字，两主题可读，显式覆盖有所有权 |

默认包含 focus 是 EUI 的可访问性选择。保留真实 child 身份、焦点、Action 与输入路由；
提示使用 Transient / PassThrough，不设焦点作用域，不阻断子控件或背景操作。

本次不引入 React / DOM API、全局唯一提示协调器或富内容交互容器。Slider 的手柄提示、
Progress 的微型圆提示及组合控件现有专用触发合同保持独立；不能把专用提示的存在视为
通用 Tooltip 已经接入所有调用方。TreeNode.tooltip 仍是元数据、查询与语义 description，
不因此自动获得视觉气泡。

## 使用与验收入口

```xml
<Tooltip title="保存当前修改" placement="top">
  <Button text="保存"/>
</Tooltip>
```

一个 Tooltip 恰好包含一个真实 child。`title` 为短文本；`trigger` 可配置 `hover`、
`focus`、`click`、`manual` 或 `hover focus`；`enter-delay` / `leave-delay` 单位为秒。
`placement` 使用 kebab-case 十二向名称，如 `top-left`、`right-bottom`。
`arrow="false"` 隐藏箭头，`arrow-point-at-center="true"` 指向触发器中心；
`auto-adjust-overflow` 控制边缘调整，`open` 是宿主初始显示值。

宿主 setter 静默投影值，实际用户开关通过 Opened / Closed Action 报告。
`click` 除真实指针外，也响应标准 Button 的键盘激活，以及 Scene 规范 Activate 回退路由；
保留子按钮自己的 Activated。输入框中的 Space 不触发 click 提示。
完全由子控件 `perform_semantics_action` 直接完成、没有进入事件传播的虚拟条目，
本轮不增加回执后置观察协议，不泛称这些路径都具有相同 click 提示行为。
`disabled` 使用通用 Widget 门禁，禁用整个子树；仅禁用提示且保留子控件可用时，设置空 title。

Showcase 的 Feedback & Overlay 页尾提供 Tooltip 验证卡，包含默认 hover/focus、
仅 focus、click、空内容、整组禁用、十二方位、箭头、长文本和宿主显示／清空控件。
验收分别记录编译、自动 Scene 测试、Native、Web 和视觉；构建成功不能代替实际输入。

窄界面可运行 `cargo run --locked -p widgets --example radio_tooltip`，源码与用途见
[Widgets 示例](../../examples/eui/widgets/README.md#radio--tooltip-窄界面验收)。窄界面与完整
Showcase 分别记录，避免将界面工具状态读取限制当作控件行为结论。


## 2026-10-28 实现与验证

实现起点为 `15afcced`。自动回归采用 GPT-6.1 Sol／轻度，实际界面采用
GPT-6.1 Terra／高。机器可读凭证见[本轮验证](evidence/tooltip-refactor-2026-10-28.json)，
完整日志位于 `/Volumes/App/codex/tooltip-refactor-2026-10-28/qa/`。

本轮修正了三个实际边界：首次计时打开时 Scene 没有重收集新浮层；显式 Unicode 换行
标题高度不足；标准 Button 的 click 提示漏掉无障碍和物理键盘激活。开关浮层拓扑时仿照
现有 Drawer 返回一次布局重收集请求，等待延时不反复布局。语义修复只沿用现有 Scene
Activate 身份，在 Capture／Target／Bubble 传递只读来源，保留旧目标标记，不重发子按钮动作。

自动验证结果：

- 最终 Tooltip 独立回归 16 项通过，包含真实 Scene、静止延时、AX、键盘、指针、
  TextInput 排除、disabled/空标题、Unicode 多行、36 组有界定位及三阶段输入元数据。
- Dropdown 定向 9 项、overlay trigger 5 项、overlay conformance 8 项通过。
- 默认库 889 通过／7 忽略，全控件库 1018 通过／7 忽略；最后语义补丁另经 activation 10、
  semantics actions 8、Button 键盘 1、routing 4、lossless semantic input 1 定向复验。
- Showcase 产品页、原有浮层、搜索与 sidebar 路由各自定向通过；组合控件检查通过。
- Native 完整 Showcase、窄验收示例、EUI/Showcase wasm 和 Web release 均构建通过。
- 文档、格式和 diff 检查通过。未为日志或证据变更重复运行未改动的整库测试。

实际界面结果（生成物位于 `/Volumes/App/codex/radio-ui-acceptance-2026-10-28/`）：

- 窄 Native：Tab 聚焦显示提示，Escape 关闭并保持焦点；子按钮点击计数增长；
  修复候选上 Space 打开 click 提示，再次 Space 关闭。
- 正式 Web Showcase：默认提示、Tab 到 focus-only、Escape、click 开／关、空内容、
  无箭头、离开后关闭均实操完成；Light 的 top-left 和 Dark 的 bottom 已观察。
- 十二位置没有逐一手工点击，自动测试提供十二方向乘三种视口的几何证据。
- Native 工具元素点击一度仅见 child Activated；后续追踪日志确认该次 Enter 激活发生
  在 `window_focus=false`，下一帧才进入前台。后台窗口策略保持提示关闭，不能把此现象
  当作统一语义桥失败。前台之后第二次工具元素点击未完成，仍不计此条 GUI 验证通过。
- 完整 Native Showcase 状态读取超时仍保留；窄示例的通过不替代完整产品页验收。
- 官方参考事实来自本轮核对的文档，官方示例 hover 链没有取得可确认实操证据，不声称
  逐像素或完整 Ant Design 行为对齐。


最后补证将 Native 追踪的后台到前台时序纳入第 16 项回归：后台激活子按钮一次但不显示
提示，恢复窗口焦点不重放点击，前台再次明确激活才打开一次。该测试通过，未据此继续
修改控件。正式 Web 的执行包为 `ui_showcase-3819ef5917865e8d_bg.wasm`，与最终构建一致。
