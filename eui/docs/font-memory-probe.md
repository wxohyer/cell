# 字体独立进程基线探针

`font_memory_probe` 通过正式公开 `FontManager`、`FontAtlas`、`Renderer` 入口执行 CPU 字体工作负载。
它供[字体重构](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-plan.md)的 F0 基线与后续同入口 A/B 使用，不替代 GPU 或窗口验收。
固定语料见 [corpora.json](../tests/fixtures/font-memory/corpora.json)。实际执行结果见
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/font-memory-refactor-progress.md)。

## 构建与执行

先按[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)检查工具链、锁文件与 LFS 字体。
所有可控输出放任务目录，以下路径为本轮使用位置：

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/cell-font-refactor-2026-10-22/target
export TMPDIR=/Volumes/App/codex/cell-font-refactor-2026-10-22/tmp
mkdir -p "$TMPDIR"
cargo build --locked --release -p eui --example font_memory_probe

"$CARGO_TARGET_DIR/release/examples/font_memory_probe" \
  --scenario layout --fonts bundled --corpus mixed \
  --dpr 2 --size 18 --repeat 30 --hold-seconds 90 \
  --output /Volumes/App/codex/cell-font-refactor-2026-10-22/baseline/mixed.json
```

输出文件的父目录必须已存在，已有文件、符号链接和硬链接路径均拒绝覆盖。完整参数和预算通过 `--help` 查询。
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
stage 在生成后立即序列化到磁盘 spool，并释放当前 Value；首份几何同样写入独立 spool 后释放。
每次 `CYCLE_LIVE` 的临时 owner 快照在事件输出后释放。最终报告逐字段写出，stage 数组和几何
通过固定 8 KiB 缓冲回读；无 `--output` 时，stdout 的单行 `REPORT` 使用同一路径。
因此报告历史只占磁盘，不保留随 cycle 增长的 `Vec<Value>`，也不再构造完整报告或复制完整数组。
文件输出采用紧凑 JSON 加换行；schema_version=1 的字段、stage 顺序和完整几何不变。
原 JSONL 事件次序保持：`atlas_create` 与 `repeat_layout_and_cpu_paint` 仍仅在完整报告内。

spool 使用标准平台临时目录（遵循平台的 `TMPDIR` 等配置），stderr 记录唯一目录路径。
本机执行须像上述配方显式将 TMPDIR 放在 `/Volumes/App/codex` 下的任务目录；目录必须已存在。
正常完成和可恢复错误均关闭并删除 spool；清理失败会保留路径和错误回执，进程被强杀时可能
留下该次目录，须由外部采样器按已记录路径回收。新输出创建或写入失败仍以 ERROR 和非零退出回执。
报告与几何的单次 Value、序列化缓冲及磁盘 I/O 仍会影响峰值、分配器页保留与计时，
所以输出字节、spool 字节与 profiler 开销需单列；流式输出不等于零报告开销。

几何包含原文 UTF-8/grapheme、行、baseline、advance、caret 和可绘制 glyph 矩形。
`--atlas-png` 输出灰度 atlas 便于诊断，不等于完整文字截图。
后端变更后的正确 shaping 结果可能与旧字符布局不同，须依设计独立冻结新 golden，不能覆盖旧基线。

## 边界

- `paint` 仅表示正式 Renderer 产生 CPU mesh，没有 GPU 上传、窗口 present 或真实交互。
- backend face 统计为进程共享，atlas 统计为各 owner 局部；`FontManager` clone 共享来源，注册表仍独立。
  `backend_cache` 报告 metadata／source／shaper／hinting／outline／raster 计数。schema 1 的
  `parsed_faces_retired=true` 与全零 `parsed_faces` 只在探针序列化出口保留兼容，不代表当前后端工作量。
- 当前公开 API 不暴露实际 glyph ID、raw source bytes 和准确 atlas glyph 数，这些字段明确缺失。
  工作负载后的 fallback 诊断不能冒充真实 shaping trace 或所有字符均显示正确的证明。
- `math` 语料只覆盖字体 run，MathFormula 的分式、根式和交互要在真实 Showcase 另验。
- lifecycle 保留目录 manager，不声称证明所有来源管理器已经释放，也不自动调用 trim 改变默认策略。
- 负例、容量失败、缺失字体或采样失败保留原错误，不能计入成功性能样本。

## F3 资源统计的解释

`manager_stats` 中的 backend residency、source memory 与逻辑 measurement residency 分开观察；
lease／scope归零不意味着静态来源或暖 shaper／hint缓存必须归零，opaque heap未知时保持缺失值。
projection计费是逻辑LRU项的子账，coordinate owner保守费用已包含旧capacity费用，不能重复相加。

C4 起公开 lifecycle 使用上述 spool，不再保留完整 stage 历史。旧二进制、旧报告与独立流式
观察控制的失败／成功仍是各自候选的历史证据，不回写旧结论。新旧完整报告的语义对比须覆盖
所有 stage、owner/cache 字段、geometry 和 fallback 诊断；排除时间、PID、输出路径，UUID 按身份双射。
十轮 create/drop 的 cycle2→10 低水位门仍为增长 <5% 且 <20 MB，footprint、RSS、owner/lease
和报告开销分别记录；不手动 trim 或改变负载取得通过。CPU 探针不代替 Native Run/Stop、GPU
或完整产品的生命周期验收。

报告器单元回归入口（沿用上述 TMPDIR 和 CARGO_TARGET_DIR）：

```bash
cargo test --locked --release -p eui --example font_memory_probe
```

回归覆盖完整文件／stdout REPORT 语义、stage 次序、空几何、已有输出保护、输出／spool 写入失败、
提前退出清理，以及最大 cycles/atlases/repeat 对应历史的固定缓冲回读。实际字体全报告 A/B
和进程内存采样仍需另外运行，报告器单测不证明字体、进程或视觉门通过。
