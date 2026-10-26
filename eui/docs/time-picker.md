# TimePicker：时间选择

需显式启用 `eui/time-picker` 或 `eui/all-widgets`，默认不编译；见[控件按需编译](widget-features.md)。

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `TimePicker`、`TimeValue`、`TimePickerEvent` |
| 实现 | [控件源码](../src/widgets/time_picker.rs) |
| 职责与边界 | 时间输入、候选与确认；显示格式和绑定规范值分别管理。 |


`TimePicker` 是单个无日期时间字段。正式控件内部组合真实 `TextInput`，文本选择、光标、
IME 和剪贴板由同一个输入框处理；列选择与输入缓冲属于控件的临时草稿。
`TimeValue` 保存 0–23 时、0–59 分、0–59 秒，不保存日期或时区。
RangePicker、毫秒、Dayjs 兼容及中文“凌晨/上午/中午/下午”等多时段 locale 文本不属于当前接口。

## 值、显示和绑定

```xml
<TimePicker id="start" bind="schedule.start" value="13:30:56"
            format="HH:mm" size="medium" need-confirm="true"/>
<TextInput bind="schedule.start" read-only="true"/>
```

上述字段显示 `13:30`，Text 绑定输出始终为 `13:30:56`。`formatted_value()` 返回显示文字，
`canonical_value()`、`TimeValue::canonical_string()` 以及 `format_value_for_binding(value)`
返回规范 `HH:mm:ss`。空值使用空字符串。`UiActionValue::Time { hour, minute, second }`
继续是有类型的时间动作；没有新增全局 `UiValue` 类型。

**行为变更：** 旧 TimePicker 的 Text 绑定按 `format` 输出，省略秒可能在受控回写时损失秒。
当前绑定统一输出完整的 24 小时 `HH:mm:ss`；依赖旧显示串的宿主应改为读取显示 API。
项目 UI codec、schema 与 Text 存储类型没有改变。
合法的 `H:mm`、`HH:mm:ss`、`h:mm[:ss] am/pm` 宿主输入仍可读取。
绑定先按核心时间值语法解析，再按当前显示格式回退；因此 `HH.mm.ss` 的 `13.30.56`、
`HH时mm分ss秒` 的 `13时30分56秒` 等旧合法格式输入仍可投影，后续输出统一为规范值。
`parse_value_for_binding()` 与纯 `parse_value_with_format()` 共享核心格式解析；非法非空宿主字符串拒绝投影，
保留控件最后一个合法值。相同值的受控 echo 不重置正在编辑的草稿。

核心严格解析拒绝负号、额外数字、重复分隔符、无效时分秒、12 小时制中的 0/13 和尾随垃圾。
格式通过 `TimePicker::validate_format` / `try_set_format` 验证；支持 `H/HH`、`h/hh`、
`m/mm`、`s/ss`、`a/A` 与有界字面量。中文时分秒可以直接作字面量；ASCII 非 token 文字需用 `[]` 或单引号引用。
含变长数字 token 的无分隔相邻格式（例如 `Hmm`、`mss`）因读回歧义被拒绝。
格式决定实际可见列；隐藏秒不清除已保存秒值。
12 小时格式与 AM/PM 显示仍对应相同的 0–23 小时权威值，午夜为 00，中午为 12。

## 确认、取消与动作

默认 `need-confirm="true"`、`show-now="true"`、`allow-clear="true"`：

- 打开时从已确认值建立草稿。输入或选列只修改草稿；悬停与默认滚动不发值变更。
- 点击确定或在合法输入上按 Enter，确认一次。值未改变时不重复发 `ValueChanged`。
- Escape、外部点击取消尚未确认的修改。非法文本保留可修正的输入，不覆盖合法值。
- “此刻”取本地时间并遵守相同确认模式；不是 Unix 秒的 UTC 日内余数。
- `need-confirm="false"` 时合法选列立即提交并保持面板打开；合法文本在 Enter、失焦或
  外部关闭时提交。Escape 取消尚未提交的输入，已提交的选列不会被反向撤销。
- Clear 使用按下/释放均命中清除目标的完整点击，产生值清空和 `Cleared`，保留输入焦点。
  清除手势不打开原先关闭的面板；原先打开时，完成清除后关闭并只发一次 `Closed`。
  拖出释放或取消手势保留原值和原面板状态，不发清除或开关动作。
- 打开/关闭分别发 `Opened` / `Closed`；父控件仅在确认边界发布 typed Time 或空值动作，
  子 TextInput 的临时 Text 动作不能当作时间绑定提交。

控件 Draft 不是项目作者权威。宿主若将控件用于作品属性编辑，仍需按
[Editor 输入和 Command 合同](../../docs/architecture/editor-interaction-command-contract.md)
确认一次 Project Command；GUI 与无窗口入口共用候选校验与事务路径。

## 列、禁用与输入

每列独立滚动，`change-on-scroll` 默认 false，只改变候选浏览位置；显式 true 才更新草稿，
并按确认模式决定是否提交。`hour-step` 范围 1–24；`minute-step` / `second-step` 范围 1–60。
步长决定候选集合，不截断宿主提供的合法非网格值。

```xml
<TimePicker hour-step="2" minute-step="15" second-step="10"
            disabled-hours="0,1,2,3,4,5" disabled-minutes="15"
            disabled-seconds="30" hide-disabled-options="true"
            input-read-only="true"/>
```

禁用列表是有界逗号分隔的无符号整数；小时 0–23，分钟和秒 0–59，空列表清除约束。
`hide-disabled-options` 只隐藏禁用候选，不放宽候选验证。Rust 通过
`TimePickerDisabledRules` 还可声明按小时的分钟列表及按时分的秒列表；复杂可执行回调不进入
作者序列化协议。`input-read-only` 禁止键入和剪贴板修改，仍可打开并使用列选择和清除。
`disabled` 禁止整个控件。

## 样式与定位

`size="small|medium|middle|large"` 分别使用 24 / 32 / 32 / 40 逻辑像素高度；
`variant="outlined|filled|borderless|underlined"`；`status="none|error|warning"`。
`success/validating` 属于更高层 Form 反馈，本轮不扩展。
元数据与最终 CSS 一次应用，不先构造一个临时尺寸再覆盖。
`prefix`、`prefix-icon`、`suffix-icon` 使用 TextInput 的装饰几何与正式 IconRef。
默认时钟使用正式 `cell/widgets/clock` 资源；资源缺失时走 Renderer 的通用图标 fallback，
不另绘一套 TimePicker 专属 analytic 时钟。

`placement="bottom-left|bottom-right|top-left|top-right"` 指定首选方位，面板通过统一
OverlayManager 处理视口翻转、边缘夹紧、外部关闭与 Escape；不另建全局浮层系统。

XML/CSS 支持输入的 `width`、`height`、`padding`、`font-size`、背景/边框/文字，以及
`popup-background`、`popup-border-color`、`column-width`、`row-height`、`visible-rows`、
`selected-background`、`hover-background`、`disabled-color`、`accent-color`、`muted-color`。
作者文档的外部尺寸继续由正式 Slot 管理，禁止用 `attribute.width/height` 绕过布局；
`attribute.size` 仅对 TextInput / TimePicker 开放枚举预设，不接受几何向量。

## 声明与作者验证

正式注册表公开 value、format、placeholder、步长、确认/清除/此刻、12h、展开、禁用、
只读输入、滚动、禁用列表、方位与装饰，及 Opened / Closed / ValueChanged / Cleared。
原 descriptor 中未被控件消费的 `min/max` 已移除，不能将这两个历史虚报字段当作有效范围约束；
TimePicker 明确拒绝声明这两个字段。需要禁用时段时使用明确的 disabled 列表。

Runtime builder、`cell_ui_eui::UiTree` 纯校验、作者 discovery 与 Inspector 共享同一核心
时间/格式解析和严格布尔、步长、列表、枚举校验。非法候选整体拒绝，不能留下部分属性修改。
正式布局注册公开 `Slot` 能力，与控件真实 `measure_with` / `arrange_in_slot` 的精确约束实现一致；
作者仍须通过完整 UiTree 的布局、属性与样式校验。不新增项目存储格式或第二套 Editor 解析器。

旧 `update_interaction` 聚合事件入口已弃用，只保留历史指针/面板兼容；
真实文本焦点、IME、剪贴板、辅助功能与完整父子动作通过 `UiScene` / `UiRuntime` 路由，
宿主应使用正式场景输入入口。

## Showcase 与验证边界

运行 `cargo run --locked -p ui_showcase`，进入 Data Entry。`time-picker-demo-*` 稳定 ID 覆盖：
默认确认与规范值 mirror、免确认、非法输入、12h 午夜/中午、隐藏秒、步长、禁用/隐藏禁用、
只读输入、默认浏览/滚动选择、三尺寸、四形态、错误/警告、装饰与四方位。
默认受控框显示 committed/draft 观察和 Open / Close / Change / Clear 独立计数；
宿主按钮使用 Preserve 焦点策略，避免按钮按下先让字段失焦。

自动化测试覆盖核心、绑定、纯作者校验与原子 Command。真实 Session 保存冷开门使用
`cargo test --locked -p ui_editor --features memory-first-authoring time_picker --lib`：
逐属性 `ApplySemanticAction` 接受未保存作者状态，非法候选保留字节与游标，随后 `SaveAll` 并冷开检查。
默认包测试门和该 feature 门分别执行，不能用 codec encode/decode 替代 Session 保存。
编译、测试、Native 实际输入、
Web、视觉、中文 IME 与平台剪贴板是独立验收门；本接口文档不把未执行的运行检查描述为通过。

参考：[Ant Design TimePicker 中文文档](https://ant.design/components/time-picker-cn/)。
Cell 采用有界的单值、草稿与确认合同；不承诺 React API 或所有 Ant Design 扩展等价。
