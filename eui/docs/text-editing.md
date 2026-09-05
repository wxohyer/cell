# 文本编辑与排版几何

`FontAtlas` 的 `TextLayout` 同时保存渲染字形与共享的 `TextGeometry`。后者包含行盒、
UTF-8 字节偏移和字素边界；字体 fallback run 保留原字符串的偏移。布局平移共享几何
数据，调用者通过 `origin` 换算场景坐标。

TextInput 的鼠标命中先按 y 找行，再按 x 二分查找边界。光标、跨行选区和 IME 预编辑
下划线来自同一个视觉文本布局。IME 光标使用预编辑选择位置，尚未提交的文字不进入
控件值。单行输入保持单行布局；长文本按光标滚动并裁剪在输入区域内。

左右导航及前后删除以 Unicode 扩展字素为单位，避免拆开组合附加符和 ZWJ emoji。
Shift 保留选区锚点，上下移动保留目标列，Home/End 在多行模式定位当前行边界。
readonly 使用同一命中、导航和选择几何，禁止修改文本；不提供输入法编辑位置。

字素分段并不等于复杂脚本 shaping。当前排版仍使用 fontdue 的字符布局和字体 fallback，
没有宣称支持完整双向文本、连字或 HarfBuzz 级复杂脚本排版。对这些文字的准确排版需
独立的字体引擎扩展，不能仅由编辑边界修复来保证。

可重复性能采样：`cargo bench -p eui --bench text_edit`。默认 800×240 逻辑尺寸、
scale 1、30 次预热、120 次采样，打印 p50/p95；`EUI_BENCH_SAMPLES`、
`EUI_BENCH_WARMUP`、`EUI_BENCH_FILTER` 可缩小样本和文本场景。
`EUI_BENCH_CASE=cache` 只运行稳定、接近容量和超过容量的循环缓存场景。
前后对照应使用相同参数，并避免并发构建干扰采样。
