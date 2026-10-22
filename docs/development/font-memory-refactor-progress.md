# 字体启动内存重构实施记录

用户于 2026-10-22 批准修订后的 [skrifa + harfrust + vello_cpu 设计](../architecture/font-memory-refactor-design.md)
与 [F0–F4 施工方案](font-memory-refactor-plan.md)。主代理整合，编码子代理为 GPT-6.1 Sol high，
独立测试子代理为 GPT-6.1 sol low；每阶段测试、实际运行与文档完成后独立提交。

## 基线与生成物

- 源码基线：`8815d26b7998223a3bd21d9d0c7a54a20d3d7d02`。
- 工作区：`/Volumes/App/worktrees/bb2b/Cell`，分支 `codex/font-memory-refactor`。
- 开始时仅存在本轮审阅的两份设计文件与文档导航修改，没有其它源码改动。
- 生成物：`/Volumes/App/codex/cell-font-refactor-2026-10-22/`，target、tmp、日志、探针、应用包按阶段保存。
- 工具链：仓库锁定 Rust 1.99.0；F0 使用原 Cargo.lock，不更新依赖。

## 阶段状态

| 阶段 | 当前状态 | 提交与证据 |
| --- | --- | --- |
| F0 当前基线与冻结语料 | 本阶段验收完成 | 66 项回归通过、120 个独立进程、Native Showcase 实际输入／公式／重开；下文单列边界 |
| F1 三库后端与 shaping 候选 | 未整合 | 候选准备在任务生成物目录，避免污染 F0；尚无验收 |
| F2 测量分离与生产接入 | 未开始 | 等待 F1 |
| F3 工作集与失败生命周期 | 未开始 | 等待 F2 |
| F4 完整应用与平台验收 | 未开始 | 等待 F3 |

## F0 环境检查

独立测试代理运行 `python3 scripts/check_environment.py` 返回 0。
跟踪 LFS 资源均实体化，包括七份运行字体；`locked_metadata` 成功，Native 与 wasm32 目标已安装。
`trunk`、`footprint`、`vmmap`、`ps` 可用。`wasm-bindgen-test-runner`、`chromedriver`、`cargo-audit`
在本次环境清单中缺失，尚不影响 F0 Native 字体基线；Web 实际执行另行选用可用浏览器工具。
完整结果在 `baseline/environment.json`，相对上述生成物根目录。

## F0 当前执行

当前源码的 Release Showcase 构建成功，独立包为
`baseline/apps/Cell Font F0 Showcase.app`，签名后主程序摘要
`61efe60a4384848b20183687ee1f511878d8812e8b3d313d2cfb41283840110e`。
签名前构建摘要单独保留，不冒充实际验收包。字体生产源码仍为基线。

独立测试已实际打开公式页，输入 `y=x^2+2x+1` 后预览同步变化、光标可见，再恢复求根公式，
并正常关闭后重开默认 Overview。主代理查看了精确窗口截图：中文、分式、根式和上下标可见。
`baseline/gui-validation.json` 记录窗口、操作和图片摘要；`showcase-input.png`、
`showcase-formulas.png`、`showcase-overview.png` 是采纳的窗口图。
另一次全桌面截图显示 Codex 前台，明确不采纳为 Showcase 证据。工具启动调用延迟不计作产品启动时间。

探针首轮构建因 `Color32::WHITE` 与实际 API 不符失败；仅改为现有 `Color32::white()` 后第二轮
构建成功。原失败与成功日志均保留 `logs/f0-build-probe*.log`；独立进程采样进行中。
探针只允许新建报告／PNG，不覆盖旧基线或字体输入。

现有 7 个 EUI 集成目标共 32 passed / 1 ignored，字体 library 32 passed / 1 ignored，
作者校验 2 passed；ignored 不计执行。五类探针负例均非零退出，已有文件与 symlink 指向内容保留。
完整命令和结果保留 `logs/f0-eui-regressions.log`、`logs/f0-font-lib.log` 及对应作者校验／负例记录。
CPU 矩阵已完成 24 组各 5 个独立进程，共 120/120 有效工作负载；6 组代表性样本的
5/15/60 秒 footprint/vmmap/ps 全部成功。TTC 基线包含同一 HelveticaNeue 来源的 face 0/1。

### 当前 Fontdue 基线

下表为五个独立进程的中位数。内存是 Darwin `time -l` 记录的全进程峰值 physical footprint，
包含报告序列化；不是精确的目录后至首 paint 区间分配峰值，也不是整应用或 GPU 内存。

| 负载 | 目录完成至测量＋首 CPU paint | 全进程峰值 B |
| --- | ---: | ---: |
| 内置字体中文语料 | 94.586 ms | 189,350,560 |
| 平台字体中文语料 | 206.156 ms | 357,270,320 |
| 1 个唯一中文字形 | 99.058 ms | 175,571,568 |
| 1000 个唯一中文字形 | 94.039 ms | 187,368,072 |
| 5000 个唯一中文字形 | 102.798 ms | 231,080,608 |

平台目录登记 22 faces，代表性驻留为 3,031,544 B；仅中文测量已产生 41 次 raster 和
262,144 B atlas 像素。当前主要放大发生在实际 face 首用，测量也会准备像素，符合本次重构切入点。
显式注册 SimSun、不显示文字的五进程峰值中位数为 186,008,200 B。

完整[测量汇总](evidence/font-memory-f0-2026-10-22/summary.json)、
[独立验证交接](evidence/font-memory-f0-2026-10-22/validation.json)、
[冻结清单](evidence/font-memory-f0-2026-10-22/frozen-manifest.json)纳入版本控制。
原始 stdout、工具采样、图像和所有构建／测试日志仍位于任务生成物根。
探针和签名 Showcase 另冻结在 `baseline/bin/`，不会被后续 target 构建覆盖。
探针 SHA-256 为 `0e22f59b93e296dc00b100f5838bc2d657254fa455770dcf1d6a690e32220aa2`。

最终 `check_docs`（863 Markdown）、依赖边界、全 workspace fmt check 和 diff check 通过。
本阶段不改生产字体实现，按独立 F0 提交交付；下一阶段仅接入测试候选，继续保留旧生产默认。

环境存在其它 Cell GUI 任务持续占用 CPU，未终止这些无关任务。F0 记录该竞争条件，作为机制／
功能筛查基线；不将工具调用耗时、锁屏样本或竞争下的单次结果冒称最终启动 P95 达标。
十轮 lifecycle 是 owner／计数基线，没有逐轮低水位长驻留，不宣称关闭长期泄漏门。
F0 未执行 Web 浏览器和 Editor／Player 完整验收；这些属于后续接入后的独立门禁。

独立 C HarfBuzz oracle 在任务目录隔离安装 `uharfbuzz 0.56.3`，底层 `HarfBuzz 14.6.0`；
版本、wheel SHA 与探索样例在 `oracle/manifest-and-exploratory-samples.json`。
探索样例不自动成为 F1 golden，须在 hinting/features 固定后独立审阅。

## F1 接口预审

三库候选在生成物目录预备，尚未整合到 F0 源码。
Harfrust 0.12.0 内部有 max_len/max_ops 和 successful，但当前公开 API 无法可靠读取完整失败状态，
外层检查输出数量不能代替这个状态。准备按工作区已有 vendor patch 机制增加窄预算／结果接口，
不更改 shaping 算法；由独立代理验证耗尽、默认行为和 buffer 重用，再决定生产接入资格。
第三方内部所有堆分配并无统一 fallible allocator，不将逻辑输入／输出／缓存额度冒称进程硬上界。
