# DatePicker：日期选择

需显式启用 `eui/date-picker` 或 `eui/all-widgets`，默认不编译；见[控件按需编译](widget-features.md)。

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `DatePicker`、`DateValue`、`DatePickerEvent` |
| 实现 | [控件源码](../src/widgets/date_picker.rs) |
| 职责与边界 | 日期输入、面板导航与可选确认；导航与关闭不等于业务提交。 |


DatePicker 是基础 `eui` 单日期控件。`DateValue` 表达无时区公历日期，年份范围为
1–65535；作品修改仍由宿主将控件输出转换成自己的 Draft / Command。

## 参考与范围

2026-10-24 核对了 [Ant Design DatePicker 官方文档](https://ant.design/components/date-picker-cn/)
和[官方国内镜像](https://ant-design.antgroup.com/components/date-picker-cn/)。参考用于日期输入、
日历导航、确认与取消契约，不意味着 Ant Design 全 API 对齐。

| 维度 | Ant Design 参考事实 | Cell 原源码事实 | 本轮采纳与差异 |
| --- | --- | --- | --- |
| 日期输入 | 可输入或从浮层选择 | 只绘制日期文本，不能编辑 | 复用 TextInput 的选择、编辑、IME、剪贴板；合法输入确认后才发日期事件 |
| 年月导航 | 月份、年份快速面板 | 仅逐月／逐年按钮 | 点击月份显示 12 月，点击年份显示十年；EUI 年份选择后进入月份，再回日历 |
| 确认 | `needConfirm` 区分候选与提交 | 单击即提交 | 默认单击选日提交；`need-confirm=true` 暂存候选，确定／Enter 才提交 |
| 范围 | `minDate/maxDate` 同时约束选择与面板 | 只限制日期格 | 日期、键盘及面板导航共用边界，范围外月份／年份不可选择 |
| 格式与绑定 | format 同时影响解析和显示 | 显示按 format，绑定固定年月日顺序 | 解析／显示共用 YYYY、MM/M、DD/D 与文字分隔符；非法非空绑定保留旧值 |
| 浮层 | 容器、方向与关闭可配置 | 使用 Scene Popup | 保持同一 OverlayManager，外点／Escape 关闭；边界自动向上翻转、横向夹紧 |
| 无障碍 | 输入及日期面板语义 DOM | 只有 legacy ComboBox | 增加有界 ComboBox 快照、Expand/Collapse/SetValue；日期格虚拟语义节点后续完善 |

必须保持：静默 setter、typed 日期输出、候选不回写、取消不改变值、范围边界和 Native/Web
共享实现。本轮不提供 RangePicker、多选、周／季度／月／年值选择器、日期时间组合、任意
日历体系、完整 Day.js 格式、禁用日期回调、预设范围或自定义单元格。月／年面板用于导航，
最终值始终是完整日期。周起始日沿用星期一，界面文案为中文。

## 接口与声明式

```xml
<DatePicker value="2026-10-24" bind="form.date"/>
<DatePicker format="DD/MM/YYYY" value="24/10/2026"
            need-confirm="true" bind="form.confirmed-date"/>
<DatePicker min-date="2026-10-10" max-date="2026-10-28"
            input-read-only="true" allow-clear="false"/>
```

- `value`：初始化可用当前 format，兼容年在前的 ISO／斜线／点分隔日期。
- `format`：默认 `YYYY-MM-DD`。支持 YYYY、MM/M、DD/D 各一次，分隔符原样匹配；
  输入与双向绑定按当前格式解释。不是完整日期库的任意格式执行器。
- `min-date` / `max-date`：包含边界，采用年在前的日期；声明式反向范围报错。
  Rust setter 允许宿主分步设置；中间反向范围不允许确认任何日期。
- `need-confirm`：默认 false。true 时日历候选不产生 ValueChanged；Enter 或“确定”确认。
- `input-read-only`：默认 false；只关闭文本修改，保留文本复制、日历选择和清除能力。
- `placeholder`、`allow-clear`、`show-today`、`open`、`disabled` 与现有尺寸／样式属性继续有效。
- `set_value`、`set_open` 和外部绑定静默更新；不伪造用户 Action。

`Changed(DateValue)` 对应 `ValueChanged + UiActionValue::Date`；清除为 `Cleared`；
导航为 `ViewChanged + CalendarPanel`；打开／关闭分别为 Opened／Closed。
绑定继续使用 `UiValue::Text`，按 format 显示，清除为空字符串。无效非空绑定不再清空原值。
重复选择同一天关闭浮层，不重复发 ValueChanged。

## 输入与取消

Tab 聚焦；Enter／向下箭头打开。日历中左右按日、上下按周，Home/End 定位本周首末日，
Page Up/Down 翻月，Shift + Page Up/Down 翻年。月／年面板使用方向键和 Enter 选择。
文字编辑使用正常 TextInput 选择、光标、IME 和剪贴板能力；Enter 提交合法文本。
无效文本不写入值，失焦或 Escape 恢复原显示；输入法组合期间不确认日期。
默认模式下合法文字失焦确认，显式确认模式失焦取消。

鼠标日期选择须在同一格按下并松开；跨格拖动、孤立松开和 Cancel 不提交。
Escape、外点和禁用会丢弃未确认候选，重新打开以已确认值为起点。
浮层不会改变字段在父布局中占用的 bounds。超小容器无法容纳完整面板时仍遵守父 viewport
裁剪，不缩小日期格来伪装可用性。

## 分层与验收

- `widgets/date_picker.rs`：公开值／配置、Widget、主题与几何。
- `widgets/date_picker/interaction.rs`：解析、候选／确认与日历导航。
- `widgets/date_picker/events.rs`：设备无关 routed 事件。
- `widgets/date_picker/paint.rs`：字段以外的日历与确认栏绘制。
- 声明式 builder / binding / descriptor 同步公开属性和 Action。
- `ui_showcase` 的 Data Entry 页首卡片使用真实声明式 DatePicker，ID 为 `date-demo-*`。

编译、自动测试、Native 实际运行与视觉证据分别记录于
[本轮验收](date-picker-validation.md)。Web 编译不等于 Web 浏览器运行。
