# EUI 库维护约定

本文补充[组件契约](component-contract.md)、[事件系统](event-system.md)和
[主题协议](theme.md)，说明实现维护时应保持的统一入口及当前兼容边界。
源码、Cargo manifest 和本次验证共同决定当前事实；迁移目标不能代替已经完成的实现。

## 代码与所有权

- 模块注释说明职责和边界，公开类型及方法说明调用方需要知道的行为；避免只把类型名翻译
  一遍，也不在生产注释中保留已经失效的阶段编号或临时实施说明。
- 先检索定义、生产调用方、测试、声明式注册和公开导出，再判断是否淘汰。正式公开能力
  不能因为仓库内没有调用方、缺少 Showcase 或没有测试而删除。
- 可以删除确认没有引用的私有实现、无效导入和已经替代的内部适配。删除关联字段时同时
  检查构造、内存预算、序列化、平台条件编译和诊断用途，不能只搜索同名 getter。
- 测试中的布局对照结构可能只供 `size_of` 使用；其字段上的 `allow(dead_code)` 说明没有
  逐字段读取，不意味着这个对照结构可以删除。生成的 Unicode 数据和第三方源码应按其
  来源维护，不能为消除 warning 随意裁剪生成结果或修改 vendor。

## 输入与动作

生产 Scene 的 Capture、Target、Bubble 均调用 `Widget::handle_event`，Runtime 只负责把
已经归一化的输入送入同一路由。新的控件接入这一入口，不在 Scene 中添加按具体控件类型
判断的平行输入路径。公共输出使用 `UiAction`；程序 setter 保持静默。

默认 `handle_event` 使用 `EventState::from_event` 把一个路由事件转换成共享状态，再调用
`apply_event_state`。复杂控件可以直接解释焦点、按键释放、取消及文字事件，并复用内部状态
机。`update_frame` 只推进动画和计时，不重放用户输入。

当前 `apply_event_state` 仍是公开 `Widget` trait 的方法，部分 `update_interaction` 仍是公开的
聚合状态兼容入口；它们尚未整体收窄为 crate-private。Inspector 的兼容入口仍使用内部
`manual_update`，而正式 Scene 由真实子控件接收事件、Inspector 在冒泡时同步模型。
TimePicker 的聚合入口已经标记 deprecated，并明确不承担完整的焦点、IME 或剪贴板路由。
这些边界应如实保留；删除或收窄公开 API 需要单独审查调用方和迁移方案。

取消与失焦必须结束未完成的指针、按键和文字编辑状态。隐藏、禁用或移除祖先时，Scene
通过原保留路径清理捕获和焦点；控件 setter 也要清理自身浮层与临时状态。临时交互不能
把没有匹配按下的释放视为确认，异步剪贴板完成还必须验证编辑租约。

## 主题与样式

Scene 沿 `visit_all_children_mut` 对 retained tree 传播 Theme；隐藏、折叠、关闭及非活动的
已保留子节点也在其中。组合控件只更新自己拥有的样式，不再次递归已经由该遍历暴露的
普通子节点。

没有作为独立 retained 子节点暴露的内部实现仍由其 owner 维护。例如 Dropdown 的内部
Menu 直接由 Dropdown 处理绘制、事件和换肤，不能只因看到一次内部 `apply_theme` 就判断
它是重复传播。代理控件使用内部编辑器身份时，也要分别检查它暴露的是编辑器本身还是
编辑器的后代。

默认构造继续跟随 Theme；`with_style` 和直接 `style_mut` 表示完整 typed style 所有权。
声明式 CSS/XML 和字段 patch 只拥有明确设置的字段，未出现字段仍继承 Theme。不能为了
读取或处理无匹配属性而调用 `style_mut`，也不能在换肤时重建有值、焦点、光标或 IME 的
编辑器。样式更新先比较最终结果，保留已有失效，再按度量变化选择 Paint 或 Layout。

## 失效与帧需求

- hover、pressed、focus 视觉、颜色插值和纯颜色换肤请求 Paint。
- 字体度量、尺寸、padding、内容流、子树或实际浮层几何变化请求 Layout。
- 一个最终样式更新应只应用一次；不要先恢复 preset 再覆盖字段，制造中间 Layout。
- 父控件不能把内部编辑器的 Layout 失效悄悄降成 Paint，也不要用无条件 `style_mut`
  或立即重排掩盖内层失效。
- `needs_frame` 只表达下一帧仍有工作：动画、计时、未观察到的新目标或明确的持续刷新
  策略。Retainer 的 Always/Interval 是显式策略，应保留；WhenDirty 不应持续唤醒。
- 活动子树负责动画与帧推进，retained 完整子树负责身份、主题和取消路径。二者用途不同，
  不应为统一遍历写法而互相替代。

## 验证与交付

纯注释、导航及死代码清理与行为修复分别说明。验证遵循
[工作区矩阵](../../docs/development/build-and-test.md#验证矩阵)：文档检查及 `diff --check`、
Rust 格式与受影响包测试、共享代码的 wasm 检查、真实 GUI 和视觉验收各自提供证据。
事件和失效修复优先通过正式 Scene 路由观察 Action、布局次数、焦点与浮层结果，避免只
检查实现私有标志。没有实际运行的项目不能记为通过。

## 本轮整理后的边界

本轮收敛 Dropdown 的纯视觉失效、Message 加载旋转与悬停失效、DatePicker 内嵌输入的
样式更新和父子布局失效。删除无调用的内部字体包装方法、无读取的内部字段和无效导入。
细节及实际通过范围以[本轮验收](library-cleanup-acceptance.md)为准。

以下差异保留明确入口，不能把本轮整理表述为所有控件实现已经完全一致：

| 后续审查点 | 当前事实与处理边界 |
| --- | --- |
| Menu 的悬停与水平子菜单 | 部分分支同时处理 hover 和子菜单几何；需逐分支验证后再减少 Layout，不能批量删除。 |
| Menu、Collapse、Message 的主题更新 | 仍有可进一步复用最终样式比较的路径；改动须覆盖纯颜色、实际度量及相同主题。 |
| Inspector 的内部编辑器样式 | 保留原子树与编辑状态，后续逐类接入字段 setter，避免通过重建实现换肤。 |
| ContextMenu 的级联交互 | 悬停、子菜单开关与定位共存；需要验证多级菜单捕获和几何，再收敛失效。 |
| 通用十六进制颜色解析 | 共享解析器仍按字节切片；应统一补齐非 ASCII 非法颜色的拒绝回归。Progress 本轮在调用前显式验证 ASCII，其他入口后续一起收敛。 |
| ProgressBar 的完整自定义样式 | 已由 [Progress 合同](progress.md)处理：构造非法范围回退为 `0..100`，非法 `set_range` 保留旧范围，外部声明式非法范围严格拒绝。 |

本文建立维护规则，不表示所有控件已经完成统一失效实现，也不替代各组件的 Desktop、Web
或视觉验收记录。

## 本轮剩余编译警告分类

2026-10-26 的 Showcase Native 构建日志仍报告 EUI 10 组 warning，另有 HarfRust 1 组。
以下按全库源码引用分类，不把普通库构建未使用等同于测试没有使用；本次复核不修改
Rust，也没有重新执行构建。测试专用接口可以在后续独立评估 `cfg(test)` 收窄，不能在
本轮已经构建的验收候选上继续变更实现。

| 符号及定义 | 实际引用与本轮处理 |
| --- | --- |
| [RunScript](../../eui_font/src/backend.rs) 的 `code`、`language_code` | [候选管线测试](../../eui_font/src/candidate_tests.rs)的报告与冷进程探针（`../../eui_font/src/candidate_probe.rs`）读取脚本、语言标签；探针经 `cfg(test)` 的 candidate_tests 模块接入。生产整形使用不同的 `script`、`language` 方法。保留验证输出，后续可收窄两个报告方法。 |
| [BackendFace](../../eui_font/src/backend.rs) 的 `trim`、`outline`、`draw_outline`、`rasterize` | `trim` 被 backend/cache 的 owner 退役测试调用；单字形轮廓和栅格化入口被 backend、cache、candidate、FontAtlas 测试及冷探针调用。`draw_outline` 是 `outline` 的内部转接。生产使用 `outline_bounds_batch`、`rasterize_batch`，继续共用 `draw_outline_with_validation`、`render_raster` 等真实实现。保留独立单字形验证路径，后续只评估测试外层入口的条件编译。 |
| [GlyphOutline](../../eui_font/src/backend.rs) 的 `instance` | backend 的坐标 owner 测试实际读取 `grown.instance.coords`，验证轮廓保留正确坐标拥有者。生产栅格化当前读取来源、TTC face 和 paint，不读取这个 instance 副本。保留测试证据；若收窄字段，须同时保持坐标 owner 生命周期验证。 |
| [RasterGlyph](../../eui_font/src/backend.rs) 的 `bounds` | backend 的轮廓／像素范围测试、candidate 的变化字体比较及 CPU 拼图读取；生产批量回调消费像素宽高和 alpha。保留独立像素范围验证，不误报生产正在读取此字段。 |
| [layout::MeasuredGlyph](../../eui_font/src/layout.rs) 的 `cluster`、`x`、`y`、`advance`、`script` | candidate 测试与冷探针逐项导出簇、原点、advance、脚本和语言；CPU 参考图使用 x/y 摆放字形。生产转成 measurement 结果时读取其它身份、实例及边界字段，不保留这些报告字段。后续可评估测试报告载荷的收窄，不能删掉候选对照能力。 |
| [layout::MeasuredText::heap_bytes](../../eui_font/src/layout.rs) | candidate 的管线报告与冷探针读取临时测量载荷大小；不是生产 LRU 的准入预算入口。保留基线报告口径，后续可改为测试专用。 |
| [measurement::MeasuredText::heap_bytes](../../eui_font/src/measurement.rs) | [绘制投影测试](../../eui_font/src/paint_projection_tests.rs)读取，比较容量计费与坐标 owner 计费差额；生产预算使用 `checked_heap_bytes(true)`、`checked_conservative_bytes`，不能为消除此 warning 删除这些真实预算实现。当前只需保留测试比较入口。 |
| [MeasuredSourceDiagnostic](../../eui_font/src/measurement.rs) 的 `font`、`source`、`error` | 整个诊断集合在生产中通过 `is_empty` 阻止临时来源失败结果复用，其容量按结构实际大小计费。`source` 还被 [MathFormula 恢复测试](../src/widgets/math_formula.rs)逐项读取；`font`、`error` 当前仅被构造与 Clone/Debug 派生携带，未找到生产或测试逐字段消费者。保留集合的恢复语义；这两个写入后未读的载荷是明确后续项，应单独选择接入可见诊断或缩减载荷，不能声称已经有诊断读取。 |
| [Unicode 表](../../eui_font/src/linebreak/tables.rs) 的 `EMOJI_TABLE`、`EMOJI_MODIFIER_BASE_TABLE` | 全库没有找到定义之外的引用；当前兼容断行状态机读取的是 LINEBREAK 系列表。它们是随 xi-unicode／Fontdue 来源带入的未消费表，保留来源版权与数据一致性；若精简，单独处理生成／上游同步与来源说明，不伪称当前算法需要这两张表。 |
| [HarfRust 的 free function `shape`](../../vendor/harfrust/src/hb/face.rs) | vendor 的公开重导出受 `experimental_font_api` feature 控制，当前构建不启用；EUI 使用 `ShaperData`／`ShaperInstance` 构建后调用 shaper 的方法 `shape`。这是第三方另一入口的告警，不修改 vendor 或启用无关 feature 来消警。 |

上表中的 `MeasuredSourceDiagnostic.font/error` 与两张 Unicode 表具有明确的未消费证据，
但本轮保留处理边界；其余多为仍被独立测试、探针或报告使用的内部接口。警告分组数不等于
可以安全删除的能力数，也不表示本轮全部 warning 已清零。
