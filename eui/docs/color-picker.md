# ColorPicker：颜色、渐变与编辑会话

需显式启用 `eui/color-picker` 或 `eui/all-widgets`，默认不编译；见[控件按需编译](widget-features.md)。

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `ColorPicker`、`ColorPickerValue`、`ColorPickerEvent` |
| 实现 | [控件源码](../src/widgets/color_picker/mod.rs) |
| 职责与边界 | 颜色与渐变的局部候选及确认；来源 token、项目租约和提交由宿主适配。 |


`ColorPicker` 是 `eui` 的通用 Widget，负责颜色选择及临时编辑，不持有 Project、Blueprint
或应用文档。作品宿主仍负责用 `EditStarted` 建立 Draft、用 `ValueChanged` 预览、在
`EditConfirmed` 时通过正式 Command 确认；取消只撤销当前 Draft。

## 参考与实施边界

本轮源码基线为 `1fd48348`，参考 [Ant Design ColorPicker](https://ant.design/components/color-picker-cn/)
及其[官方样式源码](https://github.com/ant-design/ant-design/tree/master/components/color-picker/style)。
官方页面的运行观察、Cell 源码事实与实际验收分别记录，不把文档支持或编译通过当成运行通过。

| 维度 | Ant Design 参考 | 基线 Cell 源码事实 | 本轮合同 |
| --- | --- | --- | --- |
| 颜色编辑 | HEX、RGB、HSB 与透明度输入 | 格式只循环展示，没有输入框 | 使用正式文本和数字子控件编辑，保留草稿与取消 |
| 单色／渐变 | 单色与多色标渐变 | 只有可空 Color32 单色 | 独立有界颜色值，支持选择、增加、移动、删除渐变色标 |
| 颜色精度 | Color 对象避免格式转换误差 | host echo 每次从 8 位颜色重建 HSVA | 保留内部 HSVA，等值 echo 不丢失黑色、灰色的色相／饱和度 |
| 交互会话 | change 与 complete 分开 | 非指针事件会清掉 dragging | 统一捕获、更新、确认与取消，绑定回写不退役拖动 |
| 展示方式 | 触发器尺寸、click/hover、placement、arrow | 固定触发器、默认向下弹出，另有 Rust inline | 统一配置，保留 inline 兼容入口 |
| 预设色 | 分组及展开状态 | 扁平预设列表 | 有界分组、折叠及选中状态 |
| 运行接入 | 受控值与事件 | EUI 只有单色文本绑定，Player 未完整识别 | 同一 canonical CSS 文本用于绑定、运行状态及 Host |
| 绘制开销 | CSS 渐变色板 | 色板／色相／透明度已是 GPU analytic quad，棋盘逐格几何 | 保留已有色板路径，优化棋盘及无变化帧，分别测量 CPU 与实际运行 |

ReactNode、自定义 React 渲染函数、DOM classNames 和 DOM 容器选择不是 EUI API。
EUI 通过 Widget、主题样式、正式 Overlay 与宿主组合接入；不另建浏览器专用颜色选择器。

## 值与精度

旧的 `value()`、`color()`、`set_value()`、`set_color()` 保留，适用于单色调用方。
新的 `ColorPickerValue` 描述单色及线性渐变；`ColorStop` 使用归一化位置与颜色。
`picker_value()`／`set_picker_value()` 是完整值入口，`css_value()`／`set_css_value()` 是绑定及交换入口。
清空是独立的无值状态，不等同于透明黑色。

渐变模式下旧的 `value()`／`color()` 只读取当前活动色标，不能代替完整渐变值。
完整值最多包含 16 个有序色标，至少两个；位置范围为 0–1，允许重合位置形成硬边。
CSS 入口最多 4096 字节，支持 HEX、RGB(A)、HSB(A) 和带角度、显式百分比位置的线性渐变；
不宣称接受任意浏览器 CSS 表达式。无效模型更新保持之前的有效值。

渐变色标数量、文本长度和预设数量有明确上限；NaN、Infinity、非法颜色及非法渐变不得静默变成清空。
解析完成后才应用值，不允许部分更新。内部拖动不经过字符串反复解析；只有外部文本输入或模型更新需要解析。
灰色／黑色／透明色仍保留用户选择的 HSVA，避免下一次拖动时色相跳回红色。

单色动作继续使用 `UiActionValue::Color`；渐变使用规范化 CSS `Text`，与现有 Text 绑定及运行值一致。
宿主不能把渐变静默截成一个颜色。只有显式清除操作输出清除，取消恢复编辑开始值。

数字字段复用正式 `InputNumber`，HEX 复用 `TextInput`，格式选择复用 `Select`。
RGB、HSB、透明度显示整数；角度和色标位置最多显示两位小数，内部状态与 CSS 序列化不因此舍入。
百分号及角度单位不参与数字的选择、复制和输入解析。箭头、按钮、纵向拖动、Enter／Escape
沿同一标准输入控件的真实编辑收据处理，不另造数值输入引擎或根据鼠标释放猜测确认。
内层格式菜单的 Escape 先关闭内层，格式切换只报告选择变化，不产生颜色编辑事务。
辅助技术选择和指针／键盘选择使用同一个父格式同步入口，不能等下一次指针移动才刷新。

紧凑 HEX 与数值字段都使用匹配 24px 行高的字体和内边距，HEX 不继承普通 TextInput 的
大内边距。字段布局为最大常用数值、百分号和步进按钮保留可读宽度；RGB／HSB 整行放不下时，
格式及透明度与通道分行，不缩小文字或裁掉单位。Popup 宽度遵守可用视口，inline 按实际分配宽度
重新排布。颜色值变化不改变这些最大显示串的宽度预算，因此拖动仍只需要 Paint。

格式 Select 的标签按实际字形可见范围垂直居中；展开／收起箭头使用几何折线，
与标签共用输入框的垂直中心，不依赖字体中 `⌄`／`⌃` 字符的基线或覆盖情况。

## 声明式入口与演示

`ui_showcase` 的 Data Entry 页面通过正式 XML 展示 `color-demo-*`：单色绑定、HEX／RGB／HSB、
透明度、清空、尺寸、分组预设、禁用、hover、定位、inline 及渐变色标。绑定值与文本读数共享模型，
不会为了演示另建颜色求值或存储路径。

```xml
<ColorPicker value="#1677FF80" allow-clear="true" bind="settings.color"/>
<ColorPicker value="linear-gradient(90deg, #1677FF 0%, #52C41A 100%)" mode="both"/>
<ColorPicker value="#1677FF" size="small" show-text="false" trigger="hover"/>
<ColorPicker value="#1677FF" format="rgb" disabled-format="true" disabled-alpha="true"/>
<ColorPicker value="#1677FF" inline-palette="true"/>
```

为了兼容已有作品，默认保留显示触发器文本；`show-text="false"` 可使用 Ant Design 式方形触发器。
`mode` 为 `single|gradient|both`，`size` 为 `small|middle|large`，`trigger` 为 `click|hover`，
`placement` 为 `bottom-left|bottom-right|top-left|top-right`，另有 `arrow`、`disabled-format`、
`disabled-alpha`、`disabled`、`open`、`inline-palette`。

旧 `presets` 继续接受逗号分隔颜色；`preset-groups` 使用 JSON 数组，与旧属性互斥：

```json
[{"label":"推荐","default-open":true,"colors":["#1677FF","#52C41A"]}]
```

分组 JSON 最多 16 KiB，最多 16 组、256 个颜色，每组标题最多 128 个字符。

## 性能实现与测量

原有 HSV 色板、色相及透明度条已经使用专用 GPU quad，本轮保留该路径。
棋盘格改为专用 procedural paint，不再为每一块棋盘生成矩形；圆角只生成固定数量的轮廓顶点，
成本不随棋盘面积增长。线性渐变按有界色标分段，在预乘 sRGB 中插值，再交 GPU 输出；CPU
导出使用相同颜色语义，并保证三角形共边上的半透明像素只混合一次。

同进程 2000 次 debug CPU 构网格样本的代表值如下。旧算法在测试中按基线重现，尺寸与新实现配对。

| 棋盘区域 | 旧逐格绘制：顶点／索引、耗时 | 新圆角绘制：顶点／索引、耗时 |
| --- | --- | --- |
| 240×12 | 576／864，约 41.9 μs | 36／102，约 7.0 μs |
| 260×12 | 624／936，约 42.8 μs | 36／102，约 6.9 μs |
| 22×22 | 100／150，约 7.1 μs | 36／102，约 7.3 μs |

小触发器 CPU 耗时没有改善。此表不是整控件、GPU 或端到端交互延迟数据；debug 构建、
并行编译与机器负载会影响时间。几何预算和无变化帧由回归断言，耗时不作为易抖动的测试阈值。
正常颜色更新只请求 Paint；无变化帧复用 mesh、跳过 Layout；同值绑定回写保留拖动租约与 HSVA。

```bash
cargo test --locked -p eui --test color_picker_interaction --test color_picker_declarative
cargo test --locked -p eui --test color_picker_perf -- --nocapture
```

## 验证口径

自动化验证分别覆盖纯颜色解析、真实 Input 路由、指针捕获、子控件编辑、取消、绑定、Player、
声明式诊断、无变化帧和渲染几何预算。共享修改需 Native 与 wasm 构建；Shader 变化同时核对 CPU
导出采样语义。Native／Web 实际验收单独检查弹层遮挡、边界翻转、输入焦点、拖动和明暗主题。

性能记录应报告基线、最终代码、测量范围、几何数量和时间。CPU mesh 生成时间、浏览器 rAF、
GPU 呈现及端到端交互延迟含义不同，不能互相替代，也不能仅凭缓存存在声明性能已经改善。

文字裁剪回归检查真实 FontAtlas 非零墨迹像素与实际 shader clip，而非仅断言字段高度。
覆盖 Native PingFang SC、Web 内置字体、不同 DPI、焦点外的按钮悬浮、明暗主题、Popup／inline
及 258／240px 宽度，防止 AX 数值完整但可见字符下沿或百分号被截断。
Select 的独立回归还核对 HEX／RGB／HSB 在开闭状态下的文字墨迹中心、箭头几何中心与字段中心。
