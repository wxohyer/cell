# Slider：数值与双端区间

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `Slider`、`SliderStyle`、`SliderResponse` |
| 实现 | [控件源码](../src/widgets/slider.rs) |
| 职责与边界 | 标量或双端范围的拖动、确认和取消；作品 Draft 与提交由宿主拥有。 |


`Slider` 是 `eui` 的通用基础 Widget。它解释统一 Input 路由后的指针、键盘、焦点和取消意图，
维护可撤销的交互状态并输出 `UiAction`，不持有 Project、Blueprint、Inspector 或业务参数。
作品编辑方仍在 `EditStarted` 取得原有租约、`ValueChanged` 更新 Draft、`EditConfirmed` 通过正式
Project Command 确认；控件不会把每个拖动帧变成作品事务。

## 本轮定位依据

源码基线为 `401af571`。原实现把 `PointerState.pressed` 的持续状态当成新的按下边沿，
持按钮的 Move 会反复报告 drag_started；同时把 `EventState.pointer=None` 当成拖动完成，
导致键盘、焦点或其他非指针事件提前发出 Released。原手柄按下还会立刻按绝对指针位置映射数值，
没有保留抓取偏移；实际交互热区也与 4px 细轨道耦合。

重构后的 Slider 仅在 Target 阶段处理事件，只有正式 Down 可取得一次指针租约；Move 更新同一
预览，Up 确认一次。边界 Leave 不撤销捕获，Host 真正失去指针坐标、窗口失焦或 Cancel 则按共享
路由取消，防止悬挂的按住动作在重入时自行重启。Handle 按下保持原值和抓取偏移，垂直于轨道的
移动不重算数值，避免数值反向映射的微小误差。

键盘释放原先被 Runtime 的命名键归一化分支丢弃。本轮沿正式 Input 边界补发命名键 KeyState
释放通知，保留原 KeyDown 不重复发送，使按键重复和一次 KeyUp 完成遵循同一控件租约。
卡顿的主观感受不由源码分析直接判定，运行验收分别记录拖动持续性、指针与值响应，以及可观察的帧样本。

## 参考与范围

本轮核对了 [Ant Design Slider 官方文档](https://ant.design/components/slider/) 的 range、marks、
vertical/reverse、draggableTrack、tooltip 和 change/complete 接口。以下是参考事实与 Cell 选择，
不是对所有 Ant Design 能力的兼容声明。

| 维度 | Ant Design 参考 | Cell 当前合同 |
| --- | --- | --- |
| 值形状 | 单数值或区间 | 标量或固定双端 typed Range；不动态增加手柄 |
| 方位 | 水平、纵向、反向 | 显式 orientation，vertical 为兼容简写；orientation 优先 |
| 离散选择 | marks；step=null 时仅 marks 与边界 | 最多 128 个 marks；null 仅在 marks 和 min/max 停靠 |
| 拖动完成 | change 与 change complete 分开 | ValueChanged 与 EditConfirmed/Completed 分开 |
| 提示 | 自动、常显、隐藏、formatter | Auto/Always/Hidden，加 `{}` 占位的静态单位格式 |
| 默认值 | 官方默认上界 100、step 1 | 保留 EUI 旧 XML 上界 1 和默认连续数值 |

有意不包含动态多手柄、逐手柄禁用、ReactNode mark、DOM classNames、可执行 formatter 或自动创建
Blueprint 数组类型。源码合同、自动化回归、实际运行和视觉验收分别记录，不以编译代替交互或像素验证。

## Rust 与声明式入口

`Slider::new(min, max)` 保留标量 API，`value()`、`set_value(f32)`、`normalize_value(f32)` 的值域
仍是 f32。`set_step(Some(step))` 开启正步长，`None` 保留连续选择。区间使用
`set_range(true)`、`set_range_values([start, end])`，`range_values()` 返回 `Some([start,end])`；
标量返回 None。两个端点保持有序，不能穿越；`set_draggable_track(true)` 可整体移动选中跨度。
仅刻度与整段拖动组合时，只选择两个端点都属于合法停靠点的平移候选；没有合法候选则保持原区间。

其他入口为 `set_orientation(SliderOrientation)`、`set_reverse`、`set_included`、`set_dots`、
`set_marks(Vec<SliderMark>)`、`set_marks_only`、`set_tooltip_visibility(SliderTooltipVisibility)`
和 `set_tooltip_format(String)`。`SliderMark::new(value, label)` 是数值刻度及其文字标签。
`included=false` 不填充选区；活跃圆点只对应手柄值。

`marks` 自带对应刻度点；`dots=true` 额外显示每个 step 的圆点。温度刻度等稀疏标签示例
保持 `step=1` 但不启用 dots，只显示显式 marks，避免把逐度调节误画成密集重叠圆圈。
Showcase 单独以 `step=10` 展示步长圆点，不改变温度示例逐度调节的能力。

```xml
<Slider min="0" max="100" value="35" step="1" bind="settings.level"/>
<InputNumber min="0" max="100" value="35" step="1" bind="settings.level"/>

<Slider min="0" max="100" range="true" value="20,80"
        draggable-track="true" bind="settings.interval"/>
<Slider min="0" max="100" range="true" range-start="20" range-end="80"/>

<Slider min="0" max="100" value="26" step="1"
        marks="0:0°C;26:26°C;37:37°C;100:100°C" tooltip-format="{}°C"/>
<Slider min="0" max="100" value="30" step="10" dots="true"/>
<Slider min="0" max="100" range="true" value="25,70"
        orientation="vertical" reverse="true" width="90" height="190"/>
```

XML 支持：

- `range`、`reverse`、`included`、`draggable-track`、`dots`、`vertical` 和 `disabled` 布尔值。
- `orientation="horizontal|vertical"`；存在时优先于 vertical。
- 范围值二选一：`value="start,end"`，或同时提供 `range-start`、`range-end`；不能混用。
  range=true 未给值时使用整个 min/max 范围。起点不能超过终点。
- `step` 为正有限数或 `null`。marks 格式为分号分隔的 `value:label`，数值须唯一且位于 min/max 内；
  最多 128 项、总长 32 KiB、每个标签最多 256 字节。min/max 即使未写标签也参与仅刻度模式。
- `tooltip="auto|always|false"`（兼容 true/hidden）；`tooltip-format` 最多 256 字节，`{}` 替换数值。
- min/max/value/step 必须有限；max 大于 min 且跨度有限。错误返回带来源节点的可读构建诊断。

Tooltip 属于不拦截命中、不获取焦点的临时显示层；拖动所有权仍属于 Slider。手柄位置直接跟随数值，
不通过动画追赶指针，避免视觉位置与输入值不一致。动画只作用于颜色、手柄尺寸和状态提示。

键盘沿共享 Input 路由：方向键每次移动一个 step（连续模式由控件给出有界增量），reverse 反转
方向；Home/End 到达端点，PageUp/PageDown 为两个 step，Shift 为十倍增量。同一按键的重复事件
属于同一编辑段，对应 KeyUp 才输出 Released、Completed 和 EditConfirmed。Escape 或窗口失焦
取消并回到开始值。区间从下端手柄进入后，Tab 切换上端手柄，Shift+Tab 返回下端；再向外导航才
离开控件。辅助技术读取外层 Group 及两个有各自数值和 SetValue 的 Slider 子节点；不创建额外作者对象。

## typed Range 与边界

区间事件使用 `UiActionValue::Range { start: f64, end: f64 }`，ViewModel 使用
`UiValue::Range { start: f64, end: f64 }`。两端是由控件 f32 最短十进制表达生成的 f64，避免一次普通
`0.15f32 as f64` 转换暴露无意义尾数。控件精度仍是 f32，不宣称支持 f64 的全部有效位。

绑定在两个方向都保留 typed Range：模型更新设置两个手柄，ValueChanged 更新同一模型数值对。
标量绑定保持 `UiValue::Number`，不能把 Range 自动转成单个 Number 或 Bool。取消动作携带的开始值
也会恢复 ViewModel，避免下次 apply_bindings 把已取消的预览重新写回控件。Label 的 `[start, end]`
只是展示格式，不是字符串往返协议。向标量 Slider 传 Range、向区间 Slider 传标量会拒绝应用。

Player RuntimeUiInstance 的值快照、类型检查、状态预算和 set/get 保留区间形状；区间计入 16 字节
标量载荷。GUI/headless 的自动化观察以 `kind=range` 和 start/end 呈现。当前自动化输入协议只允许
既有标量输入，传入 Range 明确拒绝，不用逗号文本绕过类型检查。

当前 Blueprint `Value` 只有带声明 TypeKey 的 TypedArray，没有通用 List。原 UiGetValue 与 UI 事件
值入口属于标量合同；Range 在该边界明确返回 InvalidValue，不能制造数组类型身份或静默截取一端。
如需 Blueprint 控制区间，应另行设计与已有类型声明一致的 typed 接口。

已发送给 Blueprint 的普通 onChange 业务副作用不能由 Widget 自动撤销。EditCancelled 是宿主恢复
业务 Draft 的独立信号，不会被伪造成新的普通 Changed；运行 Blueprint 的已有事件 schema 不新增
取消或 Completed 类型。Cell 的 Scene／Model／Effect 预览时间轴显式接收取消携带的开始值以恢复
本地播放位置；这不是 Project 作者修改。

## 交互输出与主题

WidgetDescriptor 显式发布 `Pressed`、`Released`、`EditStarted`、`ValueChanged`、`EditConfirmed`、
`EditCancelled`、`Completed`。一次连续交互的更新属于同一段；取消恢复交互开始前的值，调用方不应
把 `Completed` 再当成第二次作品确认。

旧 `track-color`、`fill-color`、`handle-color`、width/height 保留。新增可声明的样式包含
`rail-hover-color`、`fill-hover-color`、`disabled-track-color`、`disabled-fill-color`、
`disabled-handle-border-color`、`handle-active-border-color`、`handle-hover-scale`、
`handle-hover-border-width`、`handle-hit-size`、`tooltip-background`、`tooltip-color`、
`tooltip-font-size`、`mark-font-size`、`mark-color`、`mark-active-color` 和 `dot-size`。
提示及刻度文字默认均为 14px；mark-font-size 必须是正有限值。同时可设置手柄 radius、
边框、轨道厚度、padding 和 focus ring。样式经正式 descriptor、解析器和主题适配器传递。width/height 始终是物理横／纵轴，不因 orientation
互换。未显式设置的维度保留方向对应的默认值，单独设置 width 或 height 不会把另一维变成零；
主题切换重新以控件当前方向建立默认样式，再应用声明的物理尺寸。

## 演示与验证

[UI Showcase](../../examples/eui/ui_showcase/README.md) 的 Data Entry 页面使用正式 XML、同一 Widget、
真实双向 ViewModel 与 InputNumber 展示超过八组用例；示例 ID 为 `slider-demo-*`。

必须分开核对：纯 Widget 输入／取消回归、XML/CSS 验证及 Range 双向绑定、受影响 Player 调用方、
Native 和 wasm 编译，以及实际 Native/Web 的拖动、键盘、两端边界、整段拖动、提示层和明暗主题。
此文档不把源码存在或演示配置存在记为实际运行验收通过。
