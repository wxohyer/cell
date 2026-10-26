# 文本编辑与排版几何

内部 `MeasuredText` 保存 origin 无关的 shaped glyph 和共享 `TextGeometry`；公开
`TextLayout` 在绘制时增加 quads／UV。几何包含行盒、UTF-8 字节偏移和字素边界；
fallback cluster 保留原字符串的 byte span。布局平移共享几何数据，调用者通过 `origin`
换算场景坐标。纯编辑测量不准备 bitmap，不改变 atlas glyph 数或纹理 revision。

终止换行保留既有 canonical 命中语义：非空尾行的停点在换行前，空的 hard-break 行
只保留消耗终止符后的停点；CRLF 作为一个 grapheme。原文 cursor 和选区仍可保存最终
byte，caret 可将它投影到同一末端，不为同一行同位置列出两个不同 byte 的可命中边界。
空行与下一行共享 byte 时沿 downstream affinity 定位；非空尾行的终止换行选区
保留最小 1 px 标记。

TextInput 的鼠标命中先按 y 找行，再按 x 二分查找边界。光标、跨行选区和 IME 预编辑
下划线来自同一个视觉文本布局。IME 光标使用预编辑选择位置，尚未提交的文字不进入
控件值。单行输入保持单行布局；长文本按光标滚动并裁剪在输入区域内。
声明式 `TextInput submit-on-blur="true"` 可让属性编辑在失焦时发出一次
`Submitted`；默认关闭。仍有未确认 IME 预编辑时不发提交，作者命令由使用方
在接到动作后决定，控件本身不修改作品历史。

单行用户插入统一过滤 CR、LF、U+2028 与 U+2029；程序投影保持宿主权威原值。
前后缀、图标、清除与计数预留同一内容矩形，测量、paint、命中、滚动和 IME 位置一致。
硬上限、软计数、同值受控 echo 与密码显隐见[TextInput](text-input.md)。

左右导航及前后删除以 Unicode 扩展字素为单位，避免拆开组合附加符和 ZWJ emoji。
Shift 保留选区锚点，上下移动保留目标列，Home/End 在多行模式定位当前行边界。
readonly 使用同一命中、导航和选择几何，禁止修改文本；不提供输入法编辑位置。

Harfrust 按 run 执行 kern／liga／mark，编辑模型把 shaped cluster 映射回原文 grapheme，
合字内停点按 grapheme 数等分；没有实现完整 GDEF caret 表。产品主要覆盖 LTR Latin／
中文／数学符号；字素分段、兼容诊断和 shaping 均不能替代完整 Bidi 或复杂脚本产品验收。
密码显示和 IME composition 另外保留显示串到原文的显式映射。

TextInput／InputNumber 的命中和 IME cache 带 measurement stamp，目录、DPR 或字体服务
身份变化后必须重算；滚动只改变 origin。Renderer 持 atlas 借用时仍使用同一逻辑服务，
测量／paint 失败会退休新几何资格，通过既有 Host 整候选门保留上一次完整画面。

可重复性能采样：`cargo bench -p eui --bench text_edit`。默认 800×240 逻辑尺寸、
scale 1、30 次预热、120 次采样，打印 p50/p95；`EUI_BENCH_SAMPLES`、
`EUI_BENCH_WARMUP`、`EUI_BENCH_FILTER` 可缩小样本和文本场景。
`EUI_BENCH_CASE=cache` 只运行稳定、接近容量和超过容量的循环缓存场景。
前后对照应使用相同参数，并避免并发构建干扰采样。

唯一逻辑布局缓存采用有界 LRU：最多 4096 项、256k 字形、32 MiB 估算布局内存，同时满足
三项条件。超大的一次性布局不进入缓存，不驱逐现有工作集。Scene 外共用的默认 service
使用 2 MiB 限额。字体或 DPI 改变清空逻辑布局缓存及计数。`text_layout_cache_memory()` 返回保留布局的估算字节量与字形数，不包含
字体数据、纹理图集、分配器开销或调用方仍持有的布局，不能视为进程内存上限。

策略实验可运行 `cargo test -p eui --release --lib compare_layout_cache_policies --
--ignored --nocapture`（同一条命令）。测试构建保留旧整表清空策略用于对照；生产构建
没有运行时策略开关。稳定/接近容量工作集均可命中；纯循环超过容量的工作集仍会抖动，
LRU 不保证该场景更快。部分条目更新的工作集可保留其它热项，避免整表失效。

## 基线度量

`TextLine` 保留同一次 Skrifa／Harfrust 逻辑布局产生的 `baseline`、`ascent`、`descent`
和 `advance_width`。数学布局使用这些数据对齐字形，不从墨迹框或行高估算基线。
原有 caret、selection 和行边界语义保持；新增 advance 不替换原编辑边界的取整规则。


## 有编辑段的数值与排版绑定取消

InputNumber 用户取消发出带恢复 Number 的 `EditCancelled`；Typography 行内编辑取消
保持原 `Cancelled(Text(original))` 协议。各自的绑定适配器按有序回执把恢复值同步回
ViewModel，正常 `apply_bindings` 不会重新引入已取消预览。新编辑仍可正常确认一次。

取消不是 `Submitted`，也不附加 `ValueChanged` 或确认动作；程序 setter 与静默取消
仍不模拟用户行为。TextInput 的普通即时文本编辑和 IME 提交继续遵守其自身合同，
不能据此把所有文本变化改成编辑段草稿。
