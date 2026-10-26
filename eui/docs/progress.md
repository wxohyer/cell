# Progress 进度展示

`ProgressBar` 用线形、圆环或仪表盘展示范围值。它是只读显示控件，不接收调值输入；
宿主通过 setter 或声明式 `Value` 绑定投影当前进度。实现入口为
[`progress_bar`](../src/widgets/progress_bar.rs)，共享配置与预算在
[`config.rs`](../src/widgets/progress_bar/config.rs)，声明式解析在
[`builder/progress.rs`](../src/declarative/builder/progress.rs)。

官方对照与设计取舍见[参考研究](progress-reference.md)，本次测试和实际运行范围见[验收记录](progress-acceptance.md)。

## Rust 配置与状态

保留 `ProgressBar::new(min, max)`、`with_style`、`value`、`range`、`set_value`、`set_range`
和 `ProgressBarStyle`。范围值按 `min/max` 归一化为百分比；程序赋值静默更新，不发
`ValueChanged`。`normalize_value` 可先查询钳制结果。外部声明式参数严格拒绝非有限数值
与 `min > max`，运行 setter 的容错不能替代作者校验。

`ProgressConfig` 独立保存展示配置；`config()` 查询，`set_config(config)` 校验完整候选后
原子应用，返回 `Result`。失败保留旧配置、数值和身份。可配置几何、状态、信息文字、成功段、
端点、尺寸、信息位置、分段、渐变、仪表盘缺口及动画开关，不增加作品文件格式。

- `ProgressKind`：`Line`、`Circle`、`Dashboard`。
- `ProgressStatus`：默认 `Auto`，或显式 `Normal`、`Active`、`Exception`、`Success`。
  显式状态保留宿主选择，`Auto` 根据成功百分比（已设置时）或总百分比派生完成状态。
- `ProgressStroke`：`Theme`、`Solid`、`Colors` 或 `Gradient { stops, angle }`。
  色标使用 `ProgressGradientStop { offset, color }`；颜色使用作者 sRGB。
- `ProgressSteps { count, gap }`：有界分段数量；线形间距为逻辑像素，圆形间距按 100×100 坐标缩放。
- `ProgressPercentPosition { placement, align }`：`Inner/Outer` 与 `Start/Center/End`。
- `show_info: Option<bool>`：缺省 `None` 继续读取旧 `style.show_value`；显式信息开关覆盖它。
  `info_text` 是宿主提供的固定显示文字，缺省使用进度信息。

成功段使用独立成功比例 `S`，主比例为 `P`。线形先绘主填充，再从轨道起点覆盖成功段；
圆环和仪表盘绘制相邻的成功段 `0..S` 与普通段 `S..max(P, S)`，避免半透明成功色叠在
整段主色上。可见总填充为 `max(P, S)`，目标值与百分比文字仍显示 `P`。
例如 `P=30/S=100` 全部显示成功色且 Auto 为成功；`P=100/S=30` 为成功色 30% 加主色 70%，
Auto 保持普通；`P=0/S=30` 仍显示 30% 成功段。

分段展示统一使用 `round(P * count)` 与 `round(S * count)`，成功段优先，可见段数取两者最大值。
这是 EUI 对所有几何的统一策略，与 Ant Design 圆形分段忽略独立成功比例的行为存在明确差异。
线形 `Butt/Square` 都使用平直端点和相同长度；圆弧的 `Square` 使用真正延伸端点。
所有分段忽略端帽配置：线形分段为直角矩形，圆环与仪表盘分段固定使用 `Butt`。

连续圆形渐变继续支持 EUI 的端帽配置；这比官网“渐变时忽略端帽”的组合更灵活，
不把该组合宣称为完全一致。React 的 `format` 函数、ReactNode 和 DOM 插槽不进入作品格式；
自定义显示文字由宿主通过 `info_text` 更新，动态格式逻辑仍属于宿主。
线形分段间距使用逻辑像素，圆形分段间距使用 100×100 viewBox 单位，按实际直径除以 100
缩放；间距从每段尾部扣除，不在两端各扣一半。

自定义 `info_text` 始终优先。未提供自定义文字时，线形内置信息在成功或异常状态下仍显示
主百分比；线形外置信息与圆环信息区可使用相应状态图标。圆形实际分配直径不超过 20 px
且信息开启时，百分比或自定义文字由悬停提示展示，并继续保留语义信息；提示走 Scene 统一浮层。
圆环和仪表盘的信息默认字号按 `实际直径 × 0.15 + 6` 计算，例如直径 120/60 对应 24/15 px。
显式 `font-size` 使用声明数值，即使恰好等于主题字号（如 14）也保留显式覆盖；移除该声明后
恢复自动字号。Rust `with_style` / `style_mut` 的显式字体所有权继续保留。

默认构造跟随 Theme；`with_style` / `style_mut` 接管完整旧样式。声明式只覆盖已声明字段。
运行时通过 `set_config` 实际改变的字段保留字段所有权，换肤不重放其 XML 初值；其他字段
继续继承主题或重新解析已声明的 Token。值、范围和 Widget ID 不随换肤重置。
全局减少动效使用 `Theme::with_reduced_motion(true)`；`animate=false` 只关闭当前控件允许的动效。

## XML 与 CSS

正式标签保持 `ProgressBar`，不接受子元素。XML 属性覆盖同名 CSS；配置与样式共用正式
工厂及纯作者校验器，非法候选整体拒绝。完整控件树的纯作者校验仍走
`UiDocument::validate_authoring`，不加载或栅格化运行字体。

```xml
<ProgressBar id="download" type="line" min="0" max="100" value="45"
    bind="download.progress" status="active" show-info="true"
    stroke-color="token(color.accent)" success-percent="20"
    info-placement="outer" info-align="end" />
```

| 属性 | 值与默认约定 |
| --- | --- |
| `min` / `max` / `value` | 有限 f32；默认 `0` / `100` / `min`；允许 `min == max`；超范围值钳制 |
| `type` | `line`（默认）、`circle`、`dashboard` |
| `status` | `auto`（默认）、`normal`、`active`、`exception`、`success` |
| `size` | `default`（默认）、`medium`（兼容别名）、`small` |
| `show-info` | 布尔；省略时使用旧 `show-value`；两者同时声明报错 |
| `info-text` | 最多 1024 UTF-8 字节的固定文字；XML 原样保留，包括形似 `token(...)` 的文字 |
| `success-percent` | `0..100` 有限数值，或 `none` |
| `success-color` | 单色或 `token(color.*)`；`none` 恢复主题成功色 |
| `stroke-color` | 单色或 `token(color.*)`；`theme` 使用主题或旧填充色 |
| `stroke-colors` | 以逗号分隔的 1..256 个显式十六进制颜色 |
| `stroke-gradient` | `angle\|offset:#color,...`；1..16 个有序色标，详见下例 |
| `stroke-width` | 大于 0 且不超过 4096；线形为逻辑像素，可带 `px`；圆环/仪表盘为实际直径的百分比数字（如 `6`），拒绝 `px/%` 后缀；`none` 使用默认策略 |
| `stroke-linecap` | `round`（默认）、`butt`、`square` |
| `info-placement` | `inner`、`outer`（默认） |
| `info-align` | `start`、`center`、`end`（默认） |
| `steps` | 1..256 的整数，或 `none` |
| `step-gap` | 0..4096 的有限数值；线形为逻辑像素，圆环/仪表盘为 100×100 viewBox 单位，按实际直径缩放；初始默认 2，必须存在 `steps` |
| `gap-degree` | 0..295 的有限角度，默认 75 |
| `gap-placement` | `top`、`bottom`（默认）、`start`、`end` |
| `gap-position` | 兼容方向别名，额外接受 `left/right` 映射到 `start/end`；不能同时声明 `gap-placement` |
| `animate` | 布尔，默认 `true`；仍遵守全局减少动效策略 |

旧样式 8 个 Rust 字段均有正式声明入口：`background` 对应轨道背景，`color` 对应填充色，
`border-color`（可 `none`）、`border-width`、`text-color`、`font-size`、`width/height`
及 `show-value`。宽高非负，字号大于零，所有数值必须有限。单个颜色使用 `#RRGGBB` /
`#RRGGBBAA`；支持颜色的普通字段可用主题 Token。父 Slot 尺寸仍由现有 Slot 合同管理。
自定义圆形尺寸建议同时设置 `width` 和 `height`；它们遵循 EUI 的二维布局，圆形取实际
分配矩形的短边居中绘制，不把单个宽度值解释为 Ant Design 的数字 `size` 联合类型。

未声明 `stroke-width` 或使用 `none` 时，线形沿默认/小号使用 8/6 px；圆环和仪表盘使用
`max(实际直径 × 0.06, 3 px)`，例如直径 120/60/20 分别为 7.2/3.6/3 px。
显式圆形线宽 `6` 表示直径的 6%，直径 20 时为 1.2 px，不应用默认策略的 3 px 下限。

```css
.segments {
  steps: 8;
  step-gap: 3;
  stroke-colors: #1677ff,#13c2c2,#52c41a;
}
.gradient {
  stroke-gradient: 90|0:#1677ff,0.5:#13c2c2,1:#52c41a;
  text-color: token(color.text);
}
```

`stroke-color`、`stroke-colors`、`stroke-gradient` 三者互斥。渐变角度必须有限；偏移为
`0..1` 且非递减，相同偏移表示硬边，单个色标等价于单色。列表与渐变只接受显式十六进制色，
不在复合字符串内部解析主题 Token。未知枚举、空条目、超预算列表、非有限数值、非法范围
及冲突属性返回构建错误，不截断为部分有效配置。

布尔沿用 EUI 既有解析：`true/1/yes` 为真、`false/0/no` 为假，忽略大小写及首尾空白；
表格和属性发现展示推荐的 `true/false` 写法。其他布尔文本拒绝。

## 绑定、Actor 与作品边界

`bind="path"` 的默认属性仍是 `BindingProperty::Value`。运行值接受 `UiValue::Number`
或可解析为数值的 `UiValue::Text`，要求原 f64 与转换后的 f32 均有限；布尔、Range、NaN、
无穷大和 f32 溢出拒绝并保留旧显示。比较前使用同一 `normalize_value`，重复投影同一钳制
结果不请求新失效。绑定不重建控件，也不回收伪造的用户调值 Action。

UI 作者、发布与运行通过 `cell_ui_eui` 共用 EUI 注册表与解析器，Progress 无需单独 DTO、
作品 schema 或专用 Actor 写入协议。Actor/宿主可投影已接受的数值；修改作者 `value`、样式
或配置仍须走现有 Project Command。Widget setter 和 ViewModel 同步不拥有持久写入、
Undo/Redo、Revision 或恢复权威，遵守[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。
使用新增配置的作品应配套使用包含本次 EUI 实现的 Editor 和运行器；旧版本对这些新增
属性的解析与显示不在本轮兼容承诺内。既有范围值 API 和旧属性继续沿原入口使用。

该控件没有用户数值编辑，因此不声明 `ValueChanged` Action。静态行为 payload 类型识别中的
Progress Number 不能被解释为该控件会产生数值事件；能力仍以正式 Descriptor 为准。

## 验证口径

自动化应分别覆盖 Rust 配置预算、声明式真实构建、纯作者校验、绑定有限值/同值投影、
稀疏主题覆盖、换肤保持身份和宿主状态，以及实际 Native/Web 布局绘制与动效。
测试、构建、真实运行、视觉结果分别记录；本文描述公开合同，不作为运行验收回执。
