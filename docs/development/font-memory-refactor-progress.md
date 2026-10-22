# 字体启动内存重构实施记录

用户于 2026-10-22 批准修订后的 [skrifa + harfrust + vello_cpu 设计](../architecture/font-memory-refactor-design.md)
与 [F0–F4 施工方案](font-memory-refactor-plan.md)。主代理整合，编码子代理为 GPT-6.1 Sol high，
独立测试子代理为 GPT-6.1 sol low；每阶段测试、实际运行与文档完成后独立提交。

用户随后要求“收尾，休息一下”。本轮完成 F1 阶段提交后暂停；F2 仅有任务目录候选，
未整合、未构建、未验收，不继续自动推进 F2–F4。

## 基线与生成物

- 源码基线：`8815d26b7998223a3bd21d9d0c7a54a20d3d7d02`。
- 工作区：`/Volumes/App/worktrees/bb2b/Cell`，分支 `codex/font-memory-refactor`。
- 开始时仅存在本轮审阅的两份设计文件与文档导航修改，没有其它源码改动。
- 生成物：`/Volumes/App/codex/cell-font-refactor-2026-10-22/`，target、tmp、日志、探针、应用包按阶段保存。
- 工具链：仓库锁定 Rust 1.99.0；F0 使用原 Cargo.lock，不更新依赖。

## 阶段状态

| 阶段 | 当前状态 | 提交与证据 |
| --- | --- | --- |
| F0 当前基线与冻结语料 | 完成，`988b72b7` | 66 项回归通过、120 个独立进程、Native Showcase 实际输入／公式／重开；下文单列边界 |
| F1 三库后端与 shaping 候选 | 本阶段限定范围验收完成 | 仅 cfg(test) 候选与 dev 依赖；生产仍为原 Fontdue；下文列执行与限制 |
| F2 测量分离与生产接入 | 暂停，未整合 | 三组 staging 候选保留；恢复后先核审计修复，再整合验证 |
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

F0 提交之后才整合三库候选。`eui` 仅通过 cfg(test) 接入 backend/layout/candidate tests，
三库作为 dev 依赖，正式应用仍使用原 Fontdue；F0 冻结二进制独立保存。
锁定 skrifa 0.44.0、harfrust 0.12.0、vello_cpu 0.1.0；新增 14 个依赖包，原锁定包没有删除／升级。
实际解析为 read-fonts 0.41.0、font-types 0.12.7 单版本。Vello 启用 std/u8/f32，
text/png/multithreading 未启用；Cargo.lock 中存在可选 glifo 记录不等于实际 feature 路径启用。
Harfrust 0.12.0 内部有 max_len/max_ops 和 successful，但当前公开 API 无法可靠读取完整失败状态，
外层检查输出数量不能代替这个状态。准备按工作区已有 vendor patch 机制增加窄预算／结果接口，
不更改 shaping 算法；由独立代理验证耗尽、默认行为和 buffer 重用，再决定生产接入资格。
第三方内部所有堆分配并无统一 fallible allocator，不将逻辑输入／输出／缓存额度冒称进程硬上界。

首次候选编译在测试代码发现 ttf-parser feature 限制下的 API 调用和求和类型推断错误，
经编码代理改用新栈 API 和明确类型后通过。生产 Inter 默认不形成 `ffi` 合字，独立 C HarfBuzz
确认该事实后，加入官方固定 Noto Serif Regular 测试字体及 OFL，用真实合字验证 glyph、caret 和正预算耗尽。
没有更换七份生产字体。当前系统目录没有适用 variable primary，原失败保留；随后用固定外部
Noto Sans Variable 与静态 CJK fallback 验证非默认 location、metrics 和像素变化，不称系统 variable 门通过。
F1 单场景探针保留唯一 glyph R8 buffers，没有原生产 atlas packing/GPU；其机制样本不能直接
替代 F2 正式入口的 70% 目标判定。来源 SHA 在驻留后记录，进程全寿命峰值可能含来源 hash 读取，
必须与驻留及首次准备计时分开解释。

## F1 验收与交付

- Native 字体与候选联合测试 43 passed / 5 ignored，作者校验 2 passed，原集成测试 32 passed / 1 ignored。
- HarfRust 独立锁定预算测试 6 passed；真实 TTC、固定外部 variable、CPU pipeline 的显式门分别通过。
- 最终格式 revision 再编译并执行候选 11 passed / 4 ignored、1000 CJK cold smoke、pipeline 与独立 oracle。
  普通运行中的 ignored 不计执行，显式门由各自记录证明。
- wasm32 `--tests` 编译通过。初次被 Criterion 默认 Rayon 阻断；只把 EUI 的 bench-only Criterion
  dev 依赖限定到 Native，没有升级工作区依赖或关闭全局 features。Web 浏览器运行尚未执行。
- 最终 Inter 15 个 glyph ID、全局 cluster、advance 和 offset 与独立 C HarfBuzz 对照无差异。
  Noto `fi`/`ffi` 同样有独立字体摘要／参数／预期，不用候选生成自身期望。
- 最终 8 张 CPU glyph PNG 与已人工审阅的功能 revision 图像逐字节相同。主代理查看了中英文和数学样张；
  这证明单字形管线效果，不等于新后端 GUI／MathFormula Widget 产品验收。
- 固定 F0 多行 top/baseline/height 回归通过；尾换行保留旧可观察行数和高度，最后 byte 映射末行末端。

冷进程 10 组各 5 次，共 50/50 成功；另有初始／最终 smoke 各一次，4 个代表性样本完成
5/15/60 秒驻留采样。下表单位 MB 为十进制，时间为五样本中位数，外部任务竞争仍有记录。

| 候选负载 | 累计测量＋CPU像素准备 | 代表性驻留 footprint |
| --- | ---: | ---: |
| 1 中文 glyph，仅测量 | 0.083 ms | 2.65–2.77 MB |
| 1000 中文 glyph，仅测量 | 1.688 ms | 4.70–6.10 MB |
| 1000 中文 glyph，内置字体测绘 | 6.872 ms | 6.69 MB |
| 1000 中文 glyph，平台字体测绘 | 52.178 ms | 7.14–7.47 MB |
| 5000 中文 glyph，内置字体测绘 | 37.231 ms | 未执行驻留采样 |

纯测量的 raster 和 R8 保留字节均为零，1/1000 字形的 backend 来源访问都为 6，验证按来源批处理。
当前 paint probe 仍逐 glyph 读取轮廓，1000 glyph 有 1006/1014 次来源访问；F2/F3 应在正式 atlas
路径优化该热点，不能声称 paint 已批量映射。上述无 atlas/GPU 的候选数据不能代替 F2 同公开入口
的正式 70%／最终 P95 门。

性能样本二进制为 `1a473564c1a90aff26ef9e6d7c7183bc836e8338daf6d69fb13116223b59fb8c`。
随后只调整 font.rs 的模块排序和 manager.rs 的换行格式；最终二进制为
`fb90470ce36680612f024389d8baf1aeecc7bc830853213dce811d3f33c8e1c1`，有单独构建、测试、smoke、
pipeline 与 oracle 证据。前 50 样本不冒认最终 binary 的数据；格式 diff、两版源码摘要和只读二进制均保留。

最终 docs（866 Markdown）、依赖边界、workspace fmt 和 diff 检查通过。正式归档：
[独立交接](evidence/font-memory-f1-2026-10-22/validation-handoff.json)、
[冷进程汇总](evidence/font-memory-f1-2026-10-22/cold-summary.json)、
[最终源码清单](evidence/font-memory-f1-2026-10-22/final-source-manifest.json)、
[依赖解析](evidence/font-memory-f1-2026-10-22/dependency-resolution.json)、
[独立字形对照](evidence/font-memory-f1-2026-10-22/inter-independent-comparison-final.json)。
原始数据、最终图像与二进制在任务根 `f1/`，F0 资料继续独立保留。
提交收尾另清理了上游原文的一处 doc comment 尾空格和未编译 `src/hb/p` 的末尾空行，
没有可执行逻辑变化；[前后摘要](evidence/font-memory-f1-2026-10-22/closing-whitespace.json)
连接测试时的 vendor 源码与最终提交。未为这两处空白重复运行性能矩阵。

## 暂停与恢复入口

目前应用生产路径仍使用 Fontdue，F1 三库代码仅供测试候选，不把本阶段提交冒称已降低正式程序占用。
F2 候选分别保存在任务根的 `f2-core-staging/`、`f2-text-staging/`、`f2-formula-staging/`，
各有 HANDOFF/source-manifest。它们没有合并入正式源码，也没有构建或运行验收。
核心候选最后状态为 `paused-staging-uncompiled`：下述四项审计修复与窄回归已写入 staging，
全部未编译执行；Renderer 同服务 scope 已接，custom 字体＋DPR 的 render/export 等价回归尚未补。
实际文件 stamp 恢复尚未验证；未使用但超预算的 fallback 是否影响 primary 已覆盖文本仍为未复现疑点。

恢复后先核 F2 核心审计的四项：measured/cache-hit 尺寸资格、成功与失败路径的 metadata 退休、
旧 TextLayout 的完整 source/face 身份、瞬态错误负缓存恢复，以及 Renderer paint scope 的同服务接线。
按各目录最新 HANDOFF 区分已写修订和未完成回归，独立复核后再整合。F1 的后端、布局和测试最终源码
应作为 F2 基础，不用旧 staging 副本覆盖。继续由 GPT-6.1 Sol high 编码、low 独立验证，逐阶段提交。
