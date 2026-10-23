# 字体独立进程基线探针

`font_memory_probe` 通过正式公开 `FontManager`、`FontAtlas`、`Renderer` 入口执行 CPU 字体工作负载。
它供[字体重构](../../docs/development/font-memory-refactor-plan.md)的 F0 基线与后续同入口 A/B 使用，不替代 GPU 或窗口验收。
固定语料见 [corpora.json](../tests/fixtures/font-memory/corpora.json)。实际执行结果见
[实施记录](../../docs/development/font-memory-refactor-progress.md)。

## 构建与执行

先按[验证矩阵](../../docs/development/validation-matrix.md)检查工具链、锁文件与 LFS 字体。
所有可控输出放任务目录，以下路径为本轮使用位置：

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/cell-font-refactor-2026-10-22/target
export TMPDIR=/Volumes/App/codex/cell-font-refactor-2026-10-22/tmp
cargo build --locked --release -p eui --example font_memory_probe

"$CARGO_TARGET_DIR/release/examples/font_memory_probe" \
  --scenario layout --fonts bundled --corpus mixed \
  --dpr 2 --size 18 --repeat 30 --hold-seconds 90 \
  --output /Volumes/App/codex/cell-font-refactor-2026-10-22/baseline/mixed.json
```

输出文件的父目录必须已存在。完整参数和预算通过 `--help` 查询。
`--fonts platform` 通过正式系统字体 Adapter 发现字体，`bundled` 用同一内置字体来源。

| scenario | 工作负载 |
| --- | --- |
| `empty` | 只保留无字体 manager，不创建 atlas |
| `directory` | 创建目录，不请求任何文字或像素 |
| `register` | 注册 `--font-file`，可通过 `--face` 选择 TTC face；文件读取上限 64 MiB |
| `measure` | 测量语料，随后驻留，不额外请求 layout 或导出几何 |
| `layout` | 测量、布局、CPU mesh 绘制和重复调用，输出可冻结的几何 |
| `ladder` | 1/100/1000/5000 个 CJK 字符，核对本次实际 raster 与 drawable quad 数 |
| `lifecycle` | 多轮创建／销毁 atlas，保留来源 manager，观察默认缓存与 atlas 退役 |

`--role mono/math`、`--weight semibold`、`--style italic` 和 DPR/size 用于冻结不同请求。
F0 冻结二进制的普通 measure 不含 weight/style，样式请求曾通过 `try_layout...bounds` 测量。
F2 使用公开 `try_measure_text_size_with_request_and_options` 覆盖全部请求；报告明确记录实际
API 与 `backend`，不回写旧报告，也不将 F0 的 bitmap 测量冒称纯 metrics。

## 采样与结果解释

stdout 是逐阶段 flush 的 JSONL。`READY` 包含 PID 和驻留秒数，所有工作负载 owner 保活至驻留结束。
外部工具可以在此窗口采集 `footprint`、`vmmap`、`ps`；完整进程峰值另由进程级工具采集。
采样器应同时核对进程退出码、READY、报告和每次采样退出码，超时仅清理自身创建的进程组。

报告包含目录、measure、首 layout+CPU paint、repeat、cycle drop 的时间与公开统计；
首 measure 和首 paint 保留目录完成后的累计耗时，几何序列化不计入首 paint 计时。
报告及其序列化临时内存会影响进程峰值或分配器页保留，因此输出字节和 profiler 开销需单列。

几何包含原文 UTF-8/grapheme、行、baseline、advance、caret 和可绘制 glyph 矩形。
`--atlas-png` 输出灰度 atlas 便于诊断，不等于完整文字截图。
后端变更后的正确 shaping 结果可能与旧字符布局不同，须依设计独立冻结新 golden，不能覆盖旧基线。

## 边界

- `paint` 仅表示正式 Renderer 产生 CPU mesh，没有 GPU 上传、窗口 present 或真实交互。
- backend face 统计为进程共享，atlas 统计为各 owner 局部；`FontManager` clone 共享来源，注册表仍独立。
  F2 的 `backend_cache` 增加 metadata／source／shaper／hinting／outline／raster 计数，旧 parsed 计数为零。
- 当前公开 API 不暴露实际 glyph ID、raw source bytes 和准确 atlas glyph 数，这些字段明确缺失。
  工作负载后的 fallback 诊断不能冒充真实 shaping trace 或所有字符均显示正确的证明。
- `math` 语料只覆盖字体 run，MathFormula 的分式、根式和交互要在真实 Showcase 另验。
- lifecycle 保留目录 manager，不声称证明所有来源管理器已经释放，也不自动调用 trim 改变默认策略。
- 负例、容量失败、缺失字体或采样失败保留原错误，不能计入成功性能样本。

## F3 资源统计的解释

`manager_stats` 中的 backend residency、source memory 与逻辑 measurement residency 分开观察；
lease／scope归零不意味着静态来源或暖 shaper／hint缓存必须归零，opaque heap未知时保持缺失值。
projection计费是逻辑LRU项的子账，coordinate owner保守费用已包含旧capacity费用，不能重复相加。

公开lifecycle保留完整stage报告的JSON Value，报告本身也属于进程工作集。资源退出门同时保留
原CLI的失败与独立流式观察控制，完整owner字段／geometry须对齐后才解释差异；控制组通过
不覆盖原失败，也不代替Native Run/Stop、GPU或完整产品的生命周期验收。
