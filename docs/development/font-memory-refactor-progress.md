# 字体启动内存重构实施记录

当前结果、失败门与未验项集中见[当前验收结论](font-memory-refactor-acceptance.md)。

用户于 2026-10-22 批准修订后的 [skrifa + harfrust + vello_cpu 设计](../architecture/font-memory-refactor-design.md)
与 [F0–F4 施工方案](font-memory-refactor-plan.md)。主代理整合，编码子代理为 GPT-6.1 Sol high，
独立测试子代理为 GPT-6.1 sol low；每阶段测试、实际运行与文档完成后独立提交。

用户于 2026-10-22 要求“收尾，休息一下”，F1 提交后暂停；2026-10-23 明确要求继续工作，
已完成 F2 生产接入提交；本页继续记录原已批准的 F3/F4 分阶段验证与提交。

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
| F1 三库后端与 shaping 候选 | 完成，`e31257a2` | 本阶段仅 cfg(test) 候选；下文列执行与限制 |
| F2 测量分离与生产接入 | 已提交 `3f1738db` | 生产切换、EUI921／调用方440与Native／Web基础闭环；本阶段热门失败保留，后由F3解决 |
| F3 工作集与失败生命周期 | 已提交 `b29b80b7` | 最终982测试／GPU／wasm、固定CPU40进程、驻留、真实未确认编辑故障保存重开、普通Editor同PID十轮；原CLI报告保留失败单列 |
| F4 完整应用与平台验收 | 本轮字体范围证据已归档，随本页交付 | 最终Native Player模型／中文／播放／重开、Web实际与产品当前总量；Pause／DPR恢复／IME／P95等未验项不报通过 |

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

## 2026-10-22 暂停检查点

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

## 2026-10-23 F2 恢复

恢复起点为 `e31257a2`，分支和工作区均与暂停记录一致，开始时没有未提交修改。
当日预检 `f2/environment.json`：Rust/Cargo 1.99.0、Native/wasm 目标、locked metadata 通过，
954 个跟踪 LFS 资源全部实体化。原 F0/F1 冻结二进制和 oracle 摘要保持原值。

三库从测试依赖移入 EUI 正式依赖，移除唯一的 Fontdue／ttf-parser 0.20 直接入口；
定向离线解析锁文件，不升级其它工作区依赖。文本和公式代理仅在核对原文件摘要后整合各自文件，
核心代理补齐 Renderer custom-font/DPR/export 回归并复核暂停时四项修复。
此处记录整合过程，不表示生产候选已通过编译、运行、视觉或性能门。

### F2 首轮回归与审查（尚未关闭）

核心／文本／公式已正式整合；首轮 `--lib --no-run` 编译成功，字体组 56 passed / 4 ignored。
完整 library 的修复前二进制运行结果为 737 passed / 1 failed / 4 ignored，原始日志
`f2/logs/eui-lib-pre-cache-fix.log`。失败为
`failed_measurement_rejects_pointer_and_ax_input_and_preserves_actual_focus_fact`：测量分离后
AtlasCapacity 到 paint 才出现，尚未可呈现的初始候选提前接受 pointer／AX 并产生 action。
需保留原合同修复前置资格，不能删除断言或只在结束时丢弃 action 掩盖 Widget 已被修改。
这些是修复前结果，不冒充最终候选通过。

独立只读审查另外定位：临时 Source 失败的成功 fallback 不应永久进入逻辑 LRU，也不能由
TextInput／InputNumber／MathFormula 的持有者 cache 长期复用；direct render／mesh snapshot
必须覆盖 overlay prepare、descriptor 与非 Portal paint 的同服务 scope。代理正补真实
来源恢复与 overlay 回归，最终 Release 性能采样等统一冻结后执行。

当前 lock 定向解析仅移除 Fontdue 0.8.0、hashbrown 0.14.5、ttf-parser 0.20.0，零新增／升级；
剩余 ttf-parser 版本属于其它现有消费方。依赖对照保留 `f2/dependency-resolution.json`。
字体／文本编辑／探针文档已按候选接口同步；首次 `check_docs` 通过 866 份 Markdown，
最终检查待修复与证据汇总完成后执行。

### F2 r3 冻结与完整 library

11 份核心文件及文本／公式 owned 文件重新冻结，主代理核对核心清单 11/11 SHA 一致。
独立测试 `f2/logs/eui-lib-r3.log`：747 passed / 0 failed / 4 ignored，修复前失败的输入门与
新增十项回归均通过。真实同 inode 文件恢复与公式持有者恢复属于 Native 文件 Adapter 测试；
文本／数字（含 prefix）属于注入式 holder 资格测试，两者分列，不冒称实际 GUI 文件故障验收。
独立只读审查 R2 确认三项问题在源码层关闭；审查代理未运行测试。运行、视觉、GPU、
受影响调用方、Web 及 Release A/B 仍待继续，不把 library 通过写成整个 F2 验收。

### F2 集成回归：尾换行的 canonical hit stop

r3 全部 library 通过后，完整 integration 在 `text_edit_geometry` 原有 roundtrip 用例失败：
`"trailing \n"` 的 byte 9 caret 命中为 byte 10。原始错误位于
`f2/logs/eui-all-tests-r3.log`。F1 当时的 integration 使用旧生产后端，本次失败属于 F2
切换后的生产路径覆盖，不回写 F1 的通过范围。

独立复核 F0 `TextGeometry::build` 及已冻结 `p4-grapheme/00/report.json`：非空尾行不列
终止 newline 后的 byte；空 hard-break 行则只列已消耗换行后的 canonical byte。
例如冻结 grapheme 语料的空行唯一 stop 是 50，末尾非空行 stop 是 54（文本总长 55）。
新布局不应把同位置的终止 byte alias 额外列为第二个可命中 stop；final-byte caret 仍可
沿原 locate clamp 映射到末端。修复与 LF／CRLF／连续尾空行回归正在执行，既有 roundtrip
断言保持，未用微小 epsilon 制造虚假区分；修后继续重跑受影响和未执行门。

尾换行 r4 的 library 为 748 passed / 1 failed / 4 ignored；失败是 F1 自建候选测试仍要求
同一空尾行同时有 byte 6 与 7 两个停点。该旧候选假设与 F0 空 hard-break canonical 行为
冲突，已按旧源码及冻结原件授权只修正这一处断言为唯一 stop 7，原 integration 保持。

另补保留画面的来源恢复验收：当 Scene／Retainer／Portal 仍复用已绘制的 fallback mesh，
文本控件不能因查询结果不可长期复用而丢弃该画面对应的 hit／IME 几何，然后在 pointer
处理时直接换用已恢复 primary 的宽度。当前在隔离复现并准备最小修复：查询缓存仍按
`is_reusable`；成功绘制的本次 CPU 几何可以保留，下一次 prepare／paint 重新选择并替换。
不以缺源持续 dirty 驱动 idle 重绘，也不建立新的作品或 GPU present 事实。

真实文件恢复的 Scene 自动化复现已执行。首次固定坐标落在输入框外，日志
`f2/logs/scene-source-recovery-pre-fix.log` 的未命中观察不计产品缺陷证据；只修正 harness
为实际 bounds 后，`scene-source-recovery-pre-fix-r2.log` 中 3 pointer failed / 1 AX passed：
plain／Retainer／Portal 三种路径均实际派发，输入前 CPU paint 次数仍为 1、stamp 不变，
旧 fallback 应命中 byte 1，恢复 primary 应命中 byte 0，而实际 cursor 是 0；只在输入后
才生成第二版 primary CPU mesh。这是 CPU Scene／输入路由回归，不是实际窗口或 GPU 验收。

已授权文本代理正式整合 query／当前 painted CPU 几何的窄区分；新增同尺寸导出快照门，
保证 `mesh_snapshot` 的 fresh capture 不覆盖正常窗口仍使用的 hit／IME／scroll 派生状态。
不采用主动源轮询／持续 dirty，也不声称下一输入会主动更新字体；下一次真实绘制重新测量。

### F2 r5 完整 EUI 与持有层关闭

修后同一组 Scene 用例 7/7 通过（`scene-source-recovery-post-fix.log`），原三种 pointer
输入前仍只有一次正常 CPU paint，但 cursor 正确为当前 fallback 的 byte 1，之后普通
重绘才切换 primary；AX byte-selection 控制与三个同尺寸 export 变体保持。实际窗口尚未运行。

统一冻结后 `cargo test --locked --release -p eui --tests` 返回 0，25 个 test targets 合计
**905 passed / 0 failed / 6 ignored**，其中 library 763 passed / 4 ignored。
原 `text_edit_geometry` 6/6、TextInput 25/25、InputNumber 34/34；完整原始记录
`f2/logs/eui-all-tests-r5.log`。新增 composition／password 命中投影、失败退休与专用导出
RAII 恢复也在此次完整执行中通过，不把 ignored 计入执行。

R4 只读复核检查 pin＋导出资格，无新增具体阻塞；审计代理仅读取低推理测试代理的执行日志，
未自行运行测试。随后继续调用方、GPU、WASM、Release 应用与同日 A/B，未宣称 F2 整体完成。

### F2 调用方与真实 GPU

调用方首次执行：eui_components 318 passed；eui_winit 74 passed / 9 ignored。
Showcase 为 46 passed / 2 failed / 1 ignored，两项 IconLab 完整页面交互出现空事件；
`f2/logs/native-caller-lib-tests.log` 保留原始错误。当前仅向该测试加入字体错误／CPU candidate
诊断，不改变原输入或断言，原因尚待确认。

两个 GPU 门均已实际执行：`font_capacity_failure_keeps_previous_complete_gpu_pixels_and_does_not_publish_empty_mesh`
显式选择 ignored 用例，1 passed；`two_gpu_renderers_receive_shared_font_and_image_updates`
1 passed。前者日志确认 Apple M4 / IntegratedGpu / Metal 真实适配器，原始记录分别为
`f2/logs/gpu-font-failure.log`、`gpu-shared-ui-atlas.log`。这只关闭指定 GPU 保留与共享上传门，
不替代实际窗口、Web、Native 启动／输入和最终性能。

### F2 Showcase 失败根因：Inter 的严格 hint 兼容

仅加测试诊断后，两个原 Showcase 用例在首次 render 前均已锁存
`Invalid("damaged hinted glyph")`，raster 仍为零；空事件来自原整候选门，输入点和断言
无须放宽。Native opt-in 临时错误 trace 将其定位为内置 Inter Regular、face 0、glyph 1882
（U+21BA `↺`）、26 ppem、空 variation，Skrifa 返回 Font program pc 223 RCVT 的
`InvalidCvtIndex(-17)`。原始 trace 与测试诊断在 `f2/logs/showcase-*.log`，最终源码移除
临时环境 trace。

独立 FreeType C 2.14.3 / TT interpreter 40，无安装新包：同冻结字体 SHA-256
`40d692fce188e4471e2b3cba937be967878f631ad3ebbbdcd587687c7ebe0c82`，每个模式新建 face，
强制 NO_BITMAP。26 ppem 的 DEFAULT 成功，PEDANTIC 为 0x86 Invalid_Reference，
NO_HINTING 成功；13／18／24／28 ppem 与 `A` 对照全部成功。脚本与原件为
`f2/oracle/freetype_hint_policy.py`、`freetype-hint-policy.json`。

按证据实施 typed CVT 错误的单字形局部 unhinted 重试，同一入口负责测量／paint，
保留其它错误与预算门。Skrifa 同版本 vendor 只新增公开错误分类查询及其测试，Root
定向 offline metadata 通过，零包新增／删除／升级，仅 0.44.0 从 registry 切换 path，
依赖列表完全相同；对照记录 `f2/dependency-skrifa-vendor.json`。新策略仍待独立执行、
原两 Showcase、画质与平台回归，不能把 FreeType 对照本身写成候选通过。

上游发布版 Skrifa 的独立 `--locked --release --lib` 分类测试构建受包内测试支持缺失限制：
`font_test_data` 等 cfg(test) 引用未声明／未发布，累计 156 编译错误，原件
`f2/logs/vendor-skrifa-cvt-predicate.log`。没有为通过它升级依赖或改第三方算法。
主 EUI 的实际兼容回归继续执行；另准备直接 include 精确补丁源的最小分类 harness，
只隔离缺失的非分类 Program 上下文，须与完整库／实际 VM 验证分列，不冒称原测试通过。

### F2 坏 Glyf 拒绝与合法空记录

原坏 contour 负例经诊断确认实际返回 `Ok((None, None))`，并非错误种类不符；
`f2/logs/damaged-glyf-diag.log` 保留该失败，不以换 fixture 关闭。新资格层在同一来源借用内，
仅检查请求的 Glyf 及其复合子节点：声明 contour／指令范围、端点、公开点读取和组件完整，
固定 33 项祖先栈，最大 32 层、访问次数 `min(limits.glyphs, 4096)`、累计点工作预算。
结构缺损 Invalid，工作超限 Budget；不扫描整个 face，也不实现完整坐标／VM 解析器。

规范合法的 header-only 零 contour 为 10 字节。原 read-fonts Reader 的最小值 12 会同时
误拒顶层／复合子节点，因此同版本 0.41.0 vendor 仅修该常量，统一走原 Skrifa 流程，
没有保留 EUI 顶层空轮廓特殊返回。Root offline metadata 成功，零依赖增删／升级，只有
同版本 read-fonts registry→path；`f2/dependency-read-fonts-vendor.json` 给出精确对照。

冻结后 9/9 hint／structure 回归通过（`f2/logs/eui-hint-structure-r2.log`）。原坏 contour
断言不变，现在为 `Err(Invalid("glyf contour or instruction range"))`，retry/raster 皆零；
合法 space、10／12 字节空记录与 phantom 指令、真实复合子节点、循环／深度／访问与点数
预算均通过。单独 typed predicate harness 1/1 也已通过，仍不冒称完整 Skrifa／VM 测试。
原两 Showcase 及最终调用方、平台、窗口和 A/B 继续执行。

### F2 最终自动回归与运行环境

结构／hint 最终冻结源的完整 EUI：25 targets，914 passed / 0 failed / 6 ignored，
`eui-all-tests-r6.log`。调用方：eui_components 318 passed、eui_winit 74 passed / 9 ignored、
Showcase 48 passed / 1 ignored，`native-caller-lib-tests-r2.log`。最终源码的两个真实 GPU
门再次各 1/1 passed，Apple M4 / Metal，`gpu-font-failure-r2.log` 与
`gpu-shared-ui-atlas-r2.log`；原先 pre-hint 源结果不套用为该版本的通过证据。

生产 EUI／eui_winit／render／Showcase 四包 WASM check 成功（`wasm-eui-callers-r1.log`），
EUI 自身 WASM `--tests` check 也成功（`wasm-eui-tests-r1.log`）。额外扩大到四包 `--tests`
时，既有 render／Showcase Criterion dev 依赖引入 Rayon 的 WASM compile_error；原错误
`wasm-eui-callers-tests-r1.log` 保留，没有扩范围改无关 manifest，也不把这条命令计作通过。

Native GUI 控制工具返回 Mac 已锁定且自动解锁失败，已请求用户手动解锁。Editor／Player
的自动回归、普通 Release 构建、CPU 探针与可执行 Browser 验证继续；Native 前台、实际
窗口输入、视觉和首击时间等待解锁，不能用编译或锁屏图片替代。F2 尚未提交。
正式 QA bundle 将保留普通 `--release` profile 与 F0 对齐，签名前后 SHA 分列。
F3 代码只在生成物中隔离准备，正式 F2 源码冻结，不影响应用包或 A/B 的源身份。

最终 TTC 与固定 variable fixture 显式回归各 1/1 passed；CPU pipeline 显式回归 1/1，
输出在 `f2/final-pipeline-r1/`。八张 mixed／math、bundled／platform、1x／2x PNG 与
F1 最终冻结图逐一 SHA-256 相同（`f1-image-comparison.json`），说明这组候选画质样本
未漂移；它们仍是 CPU pipeline 图片，不替代生产 atlas／Native 窗口／Browser 图像。
同次独立 C HarfBuzz 14.6.0／uharfbuzz 0.56.3 对照冻结 Inter 的 15 个 glyph，ID、
cluster、advance、offset 零差异，原件 `independent-harfbuzz-comparison.json`。

应用级自动回归首次：Cell library 60 passed / 12 ignored。Player/hosts 93 passed /
15 failed / 26 ignored，其中 13 项报告正式函数助手缺失，另两项 Plot Sampling 断言独立
保留，待按正式构建／签名／SHA 配方配置助手后再归因。Editor 字体相关用例 4 passed /
1 failed，失败发生在注入故障之前的首次数字编辑建立，正以仅加诊断、保留原输入与断言的
exact 用例确认；既有数字框交互文档已规定右侧按钮纵拖调数、文本区横拖选择，尚不以
静态发现代替运行结论。原始日志 `player-cell-native-tests-r1.log` 与
`editor-font-diagnostic-r1.log` 保留。最终产品包、实际浏览器与同日性能采样仍待完成。

最终只读复核新增零 contour 尾部数据边界。原路径四项 root／真实 composite child、
14／16 字节记录均实际 panic 于 `read-fonts/src/tables/glyf.rs:244`，0 passed / 4 failed，
日志 `f2/logs/zero-contour-padding-pre-fix.log`；未 catch panic 或替换 fixture。
零点快速读点在正确的空 buffer 上仍读取尾部字节并写 `flags[0]`，不是 Host 的可恢复
字体错误。拟在既有 buffer 长度校验后对零点直接成功，并保留 Reader 错误 buffer、
普通点、phantom 指令和真实复合路径回归；修后结果尚待独立执行，r6 旧结果不覆盖此缺口。

窄修冻结后新增七项 7/7 passed，同一版本 hint／structure 全组 16/16 passed，原件
`zero-contour-padding-post-fix.log`、`hint-structure-final-r3.log`。原四项 fixture 不变；
另核空 buffer 的 fast／iterator 一致、三种错误 buffer 均返回 InvalidArrayLen，及带
一字节 phantom 指令再补齐到 14 字节的真实 root／child。fixture 使用 long loca，
这里验证的是 short loca 所需补齐的字节形态，不声称执行了 short loca 解码路径。
Editor 修驱动、Player 助手配置及受影响最终回归继续执行。

Editor 运行诊断确认原首次编辑失败来自过时测试驱动：字体 latch 始终为 None，正确
InputNumber 已获得焦点和 Down／Move，但文本区横拖只选择文字，不产生数值 Draft。
仅将该测试改为按真实 bounds／spinner_width 定位右上按钮并纵拖，保留真实输入和
滚动／命中检查；从 Draft 已建立断言起至故障／焦点／迟到 Applied 的尾段逐字保留。
新驱动 exact 1/1、最终字体作者组 5/5 passed，日志
`editor-spinner-exact-r2.log`、`editor-font-author-regressions-r2.log`；Editor 生产代码未改。
这组 CPU 应用回归不替代 Native 窗口验收。

函数运行助手已使用同源普通 Release 构建、ad-hoc 签名并 strict verify；签名产物为
任务 target 的 `release/Helpers/cell-function-runner`，固定 SHA-256
`9e1da40044736b8673e6fe31535d49f6a55e757eafe602d7684d39135d78019b`。
命令与签名前后摘要见 `f2/qa-helper-manifest.json`，Player 重新编译时显式 pin 此摘要。
助手产物就绪不自动关闭原 15 项失败，最终复测结论仍待返回。

助手 pin 后 Player 首次默认并发为 101 passed / 7 failed / 26 ignored：原 missing-helper
失败已消失，五项转为共享 native scalar retention slots 满，另两项 Plot 仍独立失败。
同一 binary／helper 改为单线程执行后 106 passed / 2 failed / 26 ignored，五项槽竞争
失败不再出现；`player-native-pinned-r2.log` 与 `player-native-pinned-serial-r3.log` 分列。
两项 Plot 单独 exact 仍各 0 passed / 1 failed，receipt `player-plot-exact-r1.json`。

只读源码对照发现 Plot 的正式文档要求 Sampling 保留上一份完整几何，pump 同样只切换
status／generation，直到新完整结果才替换；两条旧测试却在 Sampling 断言空 points。
相关生产与测试文件和 e312 基线逐字一致，未修改其断言或生产行为。旧 Fontdue 基线的
同两条 exact 验证已安排，以独立运行结果确认后再与迁移门分列；当前不能把 Player
完整组写成全部通过。

Reader 零点修复的最终完整 EUI 再冻结执行：25 targets，**921 passed / 0 failed /
6 ignored**，`eui-all-tests-r7.log`。原两个 Showcase 完整页面交互各 1/1 passed
（`showcase-final-buttons-r3.log`、`showcase-final-panel-drag-r3.log`）。生产四包 WASM
和 EUI 自身 WASM tests check 再次成功（`wasm-eui-callers-r2.log`、
`wasm-eui-tests-r2.log`）。本轮只重跑新增 Reader 叶边界影响的相关门，未无故重复 F1
已经冻结且本轮图像／shaping 对照相同的矩阵。

### F2 最终包与浏览器首轮

普通 Release 的正式 probe、Showcase、Editor 和 Cell 已构建成功；产品 Native
all-targets 与产品 WASM check 通过。Trunk 最终成功，Web 产物在 `f2/web-dist/`。
三个 QA `.app` 已 ad-hoc 签名并 strict verify，原／签名后 main 及 helper SHA 见
`f2/qa-apps-manifest.json`；这是普通 Release QA 包，不冒称 F4 最终发行包。
F2 生产 probe 冻结为 SHA-256
`ea3bc388b335dd0d984c5bbeaf791b55ee983cfb41825772ec8ae8c28db01b48`，
`f2/frozen-probe-manifest.json` 包含完整 EUI 与三个 vendor、manifest／lock／语料摘要；
采样尚未执行，不把构建产物就绪写成性能达标。

独立端口 18222 的真实浏览器已显示 bundled 字体首屏与数学公式；主代理实际查看
`showcase-web-overview.png`、`showcase-web-formulas.png`、
`showcase-web-input-per-character.png`、`showcase-web-light-dpr2.png`，确认这组中文、
根式／分式／上下标及输入 `y=x^2+2x+1` 同步预览没有明显裁切或错位。
CSS viewport 为 1710×952，DPR 2→1→2 对应 canvas 3420×1904→1710×952→3420×1904，
输入与公式保持；Dark→Light 实际切换，console 无 error／warn。

这里仅确认逐字符编辑。整串浏览器 typeText 操作曾只插入首字母，原图保留，未算作
批量输入／粘贴／系统 IME 通过。overview 的 `▦`／`▤`／`▥` 分类字符为空白待核；
F0 Native 图使用 PingFang system，不能用不同字体模式直接判定 Web bundled 回归。
当前仍不声称全页无缺字，Native 窗口仍待用户解锁。

历史 `gui-minimal-ui.cellapp` 经当前 Cell `--verify` 因 runtime UI 缺少 `plot_curves`
字段拒绝（`current-player-minimal-verify.log`），未手补包或修改 codec。已把其作者项目
复制到 `f2/qa/MinimalUI-current-publish.cell` 并核对全部 52 个文件，原来源保持；后续
使用当前 CLI 正式 CurrentSaved 发布再验证，旧包失败与当前新发布分列。

分类符号的只读归因已完成：独立现有 C HarfBuzz 14.6.0 对全部七份实际 bundled 字体
核对 cmap／shape／extent／outline，三符号均无 cmap，字体 SHA 与 F0 冻结字节相同。
末 fallback SimSun glyph 0 的 advance／upem 为 256／256，extent 全零、outline 命令零；
与当前保留缺字 cluster／advance、无 paint quad 的路径一致。`↗` 则为 Inter glyph 1811。
`f2/oracle/bundled-category-symbols.json` 记录七份字体摘要、源码定位和限制。
这是既有 bundled 覆盖限制的证据，没有新增字体或改 XML，也未声称已直接记录这张 Web
帧的 glyph/source 或运行 F0 Web 同符号对照；Native 平台字库的可见图仍不用于替代。

当前 CLI 的 CurrentSaved validate／publish 均成功：同一
`project:01a14ee3-be14-7ea2-ad06-6d6d4ffbb47d`、Saved PR 8，输出
`f2/qa/minimal-current.cellapp` 为 2528 bytes，content id
`blob:d4df10202cfc235dce2d6fa95fcc5cfcef5c0bdece0a24adcab43374c1d1966e`，
交付 SHA-256 `f425855d3c6070dd76268f582dcf531f5afa504918dadafe146b22216e17d71f`。
源副本的 52 文件前后 SHA 完全相同；回执 `f2/current-saved-publish-receipt.json`。
当前正式 Cell `--verify` exit 0，全部载荷完整性及领域 DTO 通过；日志明确未创建控件或
窗口，不把它写成实例化／输入验收。包已冻结可用于解锁后的实际 Player QA。
包就绪后 Native 控制再次核实仍返回 Mac locked，未启动或冒计窗口通过；随后开始
停止全部本任务服务／页面／构建后的 CPU 采样准备。

### F2 正式 CPU 对照与未达门

固定 1000 个有效 CJK、18px、DPR 1、宽 360、重复 30 次；原 F0 与正式 F2 各 20 个
新进程按 A/B、B/A 交替，另各 5 个同日 directory、5 个纯 measure，合计 60/60 有效，
无失败样本替换。首末文本进程及目录／measure 首进程保留 5／15／60 秒驻留。
完整统计 `f2/performance-summary-r1.json`，主代理从原 report／time／footprint 日志
独立重算，`f2/performance-root-recheck-r1.json` 与独立 low 全部一致。
可版本控制摘要见[CPU 证据](evidence/font-memory-f2-2026-10-23/cpu-performance-r1.json)。

| 指标 | F0 Fontdue | F2 生产三库 | 当前判断 |
| --- | --- | --- | --- |
| 冷准备 P95，目录完成至首次 measure＋CPU paint | 86.050 ms | 9.264 ms | 本批下降 89.23%，达到 ≥50% 且 <100 ms |
| 冷准备中位数／最大 | 83.629／111.672 ms | 9.118／9.270 ms | 20 独立进程，最大值未丢弃 |
| 60s 文本后总 footprint，中位数 | 178.969 MiB | 14.102 MiB | 进程总值，不与 GPU／RSS 相加 |
| 60s 文本后减同日目录后 footprint | 177.047 MiB | 12.070 MiB | 本批下降 93.18%，达到 ≥70% |
| 全进程寿命 peak RSS P95 | 194.734 MiB | 21.422 MiB | 含 report／geometry，不能当字体区间精确 peak |
| 热调用池 P95，600 次相关调用 | 9 µs | 77 µs | 8.56 倍，**不满足 ≤10% 回退** |
| 每进程热 P95 再取 P95，20 个值 | 13 µs | 79 µs | 6.08 倍，同样未达 |

P95 为 nearest-rank 经验值，600 次是每进程 30 次，存在相关性；不是 600 次独立冷启动。
驻留 footprint 每后端文本 n=2、目录 n=1，不声称内存 P95 或严格置信界。144 份系统
快照没有 compiler，本批外部应用保留，1 分钟 load 1.57–3.38，不宣称安静机器。
五个 F2 纯 measure 样本均 atlas／backend raster=0、RGBA peak=0，初始 262144 bytes
像素与纹理 version 保持；公共探针先创建 atlas，这不等于整个进程没有初始 atlas。

热路径明确保留为失败门，不能用绝对微秒较小、冷准备／内存改善来替代。F3 隔离候选
正在减掉全命中时的 scope／请求数组／重复 glyph 查询，尚未编译或测量，不能预报通过。
九组旧几何对照中 CJK 两 DPR 行数及 caret 零差；其它样本的 advance、断行与组合字符
差异继续独立归因，不自动覆盖旧 golden。Native 窗口仍待解锁，因此 F2 尚未验收或提交。

九案例的独立 C HarfBuzz 归因已完成，产物
`f2/geometry-final-r1/independent-attribution.json`／`.md`。全部非 math 案例新行宽被
独立 HB 精确复现，math 最大余差约 0.0000198 logical px。主代理同时复核 e312 原批准
设计第 235–236、304 行：明确保留 fractional advance、不对每 glyph 单独 ceil；这不是
本轮为通过性能临时改的策略。旧几何严格阈值仍保留为迁移对照，新 target 使用独立 oracle。

| 差异 | 精确归因 | 当前验收边界 |
| --- | --- | --- |
| Latin 6→5 行 | byte 0..41 旧 ceil 宽 368，新 HB 343.6259765625；关闭 kern 仍 <360 | 属已批准分数 advance 的断行变化；最大 262px caret 差由换行侧改变引起 |
| Mixed 1x／2x | 12.0205078125 = 11.765625 取整 + 0.2548828125 kern；2x 为 6.0205078125 | 行数相同；仍需实际选区／命中审阅 |
| Grapheme 1x／2x | 家庭 emoji 旧 7 scalar×18，新 4 missing×18 +3 ZWJ×0，差 54；其余为 Aé 取整 | 字素 byte 停点集合相同；没有新增 emoji 字形支持 |
| Shaping 86→82 quad | 四处组合符各由两个 glyph 合成为一个 | 不是 ffi：Inter 默认 ffi 仍三个 glyph；组合位置继续视觉验收 |
| Math prefix 差约 14.5159px | 旧 222，新 nominal／HB 同为 207.4841015625，主要为 ceil | 字号／DPR 未改；不能冒称数学视觉／ink 已全部通过 |
| CJK 1x／2x | 整数 advance，3 行／49 quad，caret 零差 | 仅对这两个固定输入确认一致 |

Advance 与轮廓分开：首个 Latin C 的 paint 宽同为 12，但高度 15→13，hint/raster
差异仍须实际图像审阅。F0 未暴露真 ink／glyph→byte，不能把 quad envelope 对照写成
完整轮廓等价。Native 实际窗口未完成，新几何数值符合 oracle 不自动关闭视觉与交互门。

### F2 既有 Plot 失败的旧后端实证

独立 e312 控制源码全部 954 LFS 已核验，以原 Fontdue 0.8 正常依赖、同签名 helper
和独立 target 执行原两条 Plot exact；两条各 0 passed / 1 failed，均在相同
`plot_tests.rs:319`／`:541` 的 Sampling `points.is_empty()` 断言失败。
`f2/player-plot-e312-control-receipt.json` 保留控制源码／锁文件／helper 身份和日志，
冻结测试 binary SHA-256
`a042354aec503aa73e5eb499eb85093cd5e6e8fa812edeee6bf776cade720267`；控制 Cargo.lock
前后不变。因此这两项是原后端已存在的政策／测试冲突，本轮没有修改其行为或断言。
当前 Player 完整组仍是 106 passed / 2 failed / 26 ignored，不能写成全部通过。

F2 当前可执行的独立构建／CPU／浏览器／发布链已完成；Native 仍被 Mac locked 阻挡，
热路径门失败。按已批准 F3 范围，后续仅在任务目录的完整隔离源码上做编译与 CPU
预验证，不覆盖正式 F2、不提前宣布阶段完成或提交，正式 F3 整合仍等待 F2 交付门。

### F3 隔离 CPU 预检（非正式整合）

任务目录 `f3/isolated-source/` 从已核 954 LFS 的 e312 控制源码建立，再按 SHA 应用完整
F2 编译源码差异及三个字体 vendor，并叠加审过的七个 F3 改动文件；正式工作区和 F2 frozen bin
保持。`f3/isolated-source-manifest.json` 冻结 SHA
`6bf7bd308f0379e52f4d8c49ef123981bc21da2253832caeb34bb23e57639b2f`。
批次事务、active-scope 退休、单一 sparse LRU、TTC byte-owner 与局部热命中减工先经过
只读审查；原完整 16 项 hint／Glyf 测试保留，未扩大 Renderer／依赖／probe 工作负载。

独立 low 首次 EUI library no-run 构建成功，实际 test binary SHA
`3e028722d72ab1617f12bf1d18fc16549cbfe8433dbf42a443e26b4e3d5404e4`；`font::` 定向组
98 passed / 0 failed / 6 ignored（`f3/logs/font-tests-r1.log`）。其中 8 项普通
working-set 回归覆盖热命中、晚到错误、混合缺失／增长、跨 face 回滚与缓存容量退休。
两个 Native post-stamp 用例又显式各 1/1 passed，分别为
`real-poststamp-backend-r1.log`、`real-poststamp-atlas-r1.log`；只改私有临时 font 副本，
实际来源后验失败会撤回新 key／像素／allocator，并保留原像素和采样。

这还不是 F3 完成：后续完整 EUI、WASM、同公开 workload 的 F0／F2／F3 初筛与十轮
生命周期仍待独立执行；Native／生产包／最终性能门不由此替代，也未提前提交 F3。

随后隔离完整 EUI 串行执行 25 targets，**943 passed / 0 failed / 8 ignored**，原始记录
`f3/logs/eui-all-tests-r1.log`；其中两个新增 ignored 来源故障已在上面单独实际各 1/1
执行，不能重复加到完整组数字或把其余 ignored 当通过。WASM 与相同 CLI probe 构建
继续串行进行，性能和十轮生命周期尚未给出结论。

F3 首轮 F0／F2／F3 各五个进程轮换，15/15 有效；`f3/screening-summary-r1.json`。
热中位数 7／70／45 µs，pooled P95 11／75／77 µs；F3 仍为同批 F0 的 7 倍，
不满足 10% 门。F3 冷中位数 9.315 ms、最大及经验 P95 22.203 ms，首轮尖峰未剔除；
筛查不替代最终 20 新进程门，也不把中位数改善当 P95 通过。

十轮×四 atlas、无 manual trim，drop 后 scope／lease 恒 0，ready／idle face 恒 3，
prepared 2、hint／shaper owner 各 2；metadata build 3、hint／shaper build 各 2 不随
cycle 增长。累计 80 batch／2000 raster／2920 source access 是工作量，不是泄漏量。
但原探针实际物理补采 cycle 2→10 为 4,801,016→6,455,800 bytes，+34.47%，RSS
12,845,056→14,630,912 bytes，+13.90%；虽 <20 MiB，仍未达 <5%。十个采样窗口均
在同一 drop seq，最晚结束仅 0.0522s，没有跨入下一 live；原失败完整保留在
`f3/lifecycle-physical-r2/`，不能仅用内部 owner 稳定代替物理门。

另建 observer 控制 example，只改变中间 stage Value 的持有时间，仍构造相同 snapshot、
保留相同输出和 hold、首周期 geometry 和 CYCLE_LIVE 临时 Vec 生命周期。独立 low 核对
11,887 个既有文件零差；171 stage 构造／91 stage emit／104 stdout、末 drop 完整 stats
及首 geometry 与原完全相同。新模式十个有效窗口的 footprint 为
4,407,800→4,325,880 bytes（−1.86%），稳态全幅 98,304 bytes（2.23%）；RSS
12,419,072→12,435,456 bytes（+0.132%）。证据在
`f3/lifecycle-observer-physical-r1/{summary,workload-equivalence,observer-mode-comparison}.json`。
受控结果支持原长期 stage/report 保留导致增长的诊断归因，没有估算扣除、覆盖原 fail，
也不把这个 CPU 工具对照写成 Native Open/Stop 或任意工作负载无泄漏通过。

P0 独立 test-only 分段诊断的 F0／F3 五对新进程全部显式 ignored case 通过，
`f3/hot-profile-diagnostic/summary-r1.json`。F3 armed median(ns)：A chain 292、
B service/key/LRU 834、C drawable 35270.5、D sampling 1375、E builder 4667、
F finalize 417；F0 合并 BC 2000、D 417、E 4542、F 417。主要增量在 C，不把它
猜作系统字体重读。disabled 总 median/P95 F0 7750/9042ns、F3 43417/76458ns；
armed 存在顺序／暖机影响，原始计时与开销逐进程保留，不作为正式 fence。

据实际分段证据，P2 仅在隔离候选的原 CachedMeasurement 条目内增加一个可选、有预算的
pixel-UV 投影，canonical key／Weak locator／entry serial／exact measured pointer 复核，
全部 payload 计入同一个 LRU；不新增索引、第二 LRU、bitmap 或 WGPU 资源。纯 measure
不准备投影，公开 TextLayout 与 Renderer 的来源／手改矩形／epoch 资格继续完整检查；
分配／预算不准入只放弃可选缓存。该实现与新的回归仍在进行，尚无通过结论。

P2 源码随后冻结，仅改隔离候选的 font.rs、measurement.rs、新的
paint_projection_tests.rs 与 support 的诊断分项；完整源码清单为
`f3/isolated-source-manifest.json`，SHA-256
`8187864f3d55beb84d95ba561f993fdba59ce48a91fa34d7adedc8b9b2311496`，
四文件交接为 `f3/working-staging/font-hotpath-p2-manifest.json`，SHA-256
`e2db120c6ac2569186e2054c995018c688768f07c52ceafe602878363f65305e`。
主代理已复核候选／隔离文件一致、正式 F2 未覆盖、其余 overlay 与依赖输入身份不变。
十二项新增边界回归及原实际 post-stamp 回归的拒绝发布断言均已写成；当前仅完成
源码解析、排版与静态自审，独立审计、编译／执行与原 workload 性能门仍待完成。

独立增量审查随后完成，`f3/audit/projection-final-review.md`（SHA-256
`39bf7df289b1a1b20010bc9f847b91026835685f61bc484ab0052804fe664961`）未发现具体静态
blocker，未把源码结论当运行证据。独立 low 的 P2 普通 Release no-run 通过（15.71s），
冻结测试 binary SHA-256
`674b9dbaa91b6d491a39dfaf1618f9e59ab2bc7845d934e24214f4298d027609`。
新增 projection 12 passed；完整 `font::` 110 passed / 0 failed / 6 ignored；实际 backend
及 atlas source post-stamp 各 1/1 passed；完整 EUI 25 targets **955 passed / 0 failed /
8 ignored**；WASM EUI tests 检查通过（9.15s）。原始日志与源码前后核对保存在
`f3/p2-validation-r1/`。backend post-stamp 的首次 harness 误建了测试要求不存在的目录，
原 `AlreadyExists` 日志保留；换全新路径后同 binary／断言通过，没有修改 Rust。

相同公开 CLI 已另冻结为 `f3/bin/font_memory_probe-p2-r1`，SHA-256
`93d92ad8cee1c78d11940e12803bbf3190acf61a7779dcbd0a6cfa9d8dc8b8b6`；主 probe
工作负载、计时口径与门槛不变。F0／F2／P2 五轮轮换初筛待执行，不由上述正确性通过
推导性能通过。Native 环境再次只读检查仍返回 Mac locked，记录在
`f2/native-lock-recheck-p2.json`；实际输入、视觉和项目状态门继续 pending。

P2 五轮轮换初筛随后 15/15 有效。`f3/p2-validation-r1/screen-summary-r1.json` 保留
每组 150 个 warm 原样本及每个进程的分布；cold median/P95（µs）F0 98559/99564、
F2 10388/10765、P2 10845/22835；pooled warm median/P95（µs）F0 8/13、F2 74/109、
P2 15/27。P2/F0 pooled P95 为 **2.077 倍，仍未达 ≤1.10 门**；每进程 P95 分布的
P95 为 F0 35、P2 68 µs，比值 1.943。P2 第一进程 cold 22835 µs 以及全部 warm 尖峰
保留，未挑样本；30 份进程快照未观察到 compiler，一分钟 load 3.91–4.08，不声称静默机器。
未扩大到最终 20 进程门，也未覆盖任何 r1 或 F2 失败。下一步只在独立诊断树复用 P0
同口径分段测量，确定剩余开销后再决定实现；尚未批准或修改 Renderer 的 P1 路径。

P2 的同口径分段诊断也已完成：`f3/hot-profile-p2-diagnostic/`，源码清单最终 SHA-256
`ef2bfb7ef25942809da05aef766814ee6d97040d73a78ce60e59ab985282a170`，独立诊断 binary
`843e8dc76efaef92947ad8f5c1f606b7470e0033479d1d16bfae3244b18f0ef5`。五对十进程
600 原始行、字体／语料 SHA 和完整 1000 glyph mesh 校验通过；disabled total median/P95(ns)
F0 7875/9541、P2 14020.5/24084；P2 armed A/B/C/D/E/F median(ns) 为
291/834/**6250**/1375/4791/417，C P95 8917ns。首进程存在暖机／顺序效应，未扣除
负 instrumentation 差额；全部原行保留，诊断仍不替代原探针性能门。

计时外类型大小 TextGlyph 104B、GlyphKey 64B、InstanceKey 32B、MeasuredGlyph 112B；
投影 1 entry／1000 samples／24096 capacity bytes。30 次热调用 logical hit +30，
miss／raster／source access／metadata build 均不增加。公开 Renderer 路径的独立只读报告
`f3/audit/renderer-remaining-path.md` 确认同 epoch 本就不查 glyph HashMap；可议范围只有
保留全部资格后的 UV Vec 消除，尚无实现，也不把 E 的总成本当新增回退来源。

当前仅批准候选内 C 段的一个窄数值优化：核对 power-of-two 图集下循环内每 glyph 四次
UV 除法，能否改成循环外倒数与循环内乘法，非二次幂测试尺寸保留原除法。要求逐位等价
回归、独立审计和原性能配方复测；尚未写成或验收，不扩大到 Renderer／key 表示／新缓存。


倒数乘法候选已完成独立静态及数值审查，报告
`f3/audit/uv-reciprocal-review.md`（SHA-256
`021e5fc48e49168904e78f82cea4ce59a49eeefa148620f6b4df2bd0a427a97a`）。
实际 helper 在两轴均为二次幂且 ≤8192 时使用循环外倒数，其他尺寸继续原除法。
新增三项逐位回归直接调用该 helper；独立 Python 检查 15,877 整数坐标、29,199
增长／回推组合与 400 矩形组合零位差，保留非二次幂反例。完整隔离源码清单最终
SHA-256 `87baf7755cbe0c9a6f38f908db708ae3aa0992c441061bd232c5457f804998c4`；
正式 F2 未覆盖，旧 P2/r1 源码、二进制与 fail 证据均保留。

独立 low 的普通 Release no-run、projection **15 passed**、完整 font **113 passed /
0 failed / 6 ignored**、两项真实 post-stamp 各 **1/1 passed**、完整 EUI **25 targets /
958 passed / 0 failed / 8 ignored** 及 wasm32 EUI tests check 全部通过；原始日志和退出码
在 `f3/reciprocal-validation-r1/`。九个候选文件执行前后 SHA 相同。原 CLI 的新冻结
binary 为 `f3/bin/font_memory_probe-reciprocal-r1`，SHA-256
`b6df3098f47967f62fd81b5099cd9bc51ebe279a0917ac154b7b29df50d68427`。
只读生成指令复核和原配方五轮性能初筛随后执行，当前不据正确性结果宣称性能达标。


只读 ASM 复核已完成，receipt
`f3/reciprocal-audit/reciprocal-r1-new-asm-receipt.json`（SHA-256
`af8ce358671c6725f9c167968a193af0d8737a04502f9e8f13271cc8aa30794d`）。
新 primary 的 pow2 loop `0x1000413a4..0x1000413d0` 内为四次 scalar fmul，
两次 fdiv 仅在循环外 setup；非二次幂 fallback 继续四次 fdiv。共同输出 callback 无除法，
但每 sample 有一次 outlined callback 调用；旧可用摘录来自 instrumented P2 binary，不能
将指令形态差异当速度结论。所有源码／binary 均未改动。主代理据此单独授权 low 执行
原 CLI 的 F0／F2／reciprocal 五轮初筛；不会自动扩大至最终 20 进程门。


reciprocal 原 CLI 五轮 15/15 新进程有效，结果在
`f3/reciprocal-validation-r1/screen-summary-r1.json`。cold median/P95（µs）F0
81470/85254、F2 8816/9313、reciprocal 8917/23211；pooled warm median/P95（µs）
F0 7/10、F2 70/77、reciprocal 15/28。候选/F0 pooled P95 为 **2.80 倍，仍失败**；
每进程 P95 分布 median/P95 分别 F0 10/12、F2 77/79、候选 17/31，后者比为 2.583。
候选首进程 23211µs cold 及全部 warm 尖峰完整保留，不挑样本。九源码前后相等，
同后端五次 geometry exact、候选与 F2 geometry exact；全部同语料、完整 1000 quads。
30 份进程快照未观察到 compiler，load1 2.25–2.39、load5 2.81–2.86，不声称静默机器。

未扩大最终 20 进程门，也未把除法替换写成实际收益。下一步只读比较旧 P2 与新
reciprocal 的实际 primary CLI 指令，核对输出 callback 的编译形态变化；不以旧
instrumented binary 对比推导原因，未批准新的功能修改或 Renderer／key／缓存重构。


旧 P2 primary 与 reciprocal primary 的同口径只读对照进一步确认新增输出调用，见
`f3/reciprocal-audit/primary-p2-vs-reciprocal-r1-receipt.json`（SHA-256
`ce2eb792e10f4267a4449a2817b9ff2a6157c9003a388f095e9919604ee65dac`）。旧 primary
的 key/rect/output 复制与 UV fdiv.4s 位于同一 loop；新 primary 每 sample 无条件调用
另一个带 0xd0 frame 的 consumer。编译器为何选择 outline 仍是推断，尚无成本归因。

据此仅准备一个局部 consumer 修正：原正文原顺序提取为命名私有 generic function，
`#[inline(always)]` 标在实际 consumer，通过借用的 stack context 直接传给 helper。
两条算术 loop、外侧 guard、inverse、fallback、资格和 reservation 均不改变。
15 项回归的 oracle 与断言保留，仅适配 helper 签名。authority 为
`f3/working-staging/font-hotpath-reciprocal-inline-manifest.json`（SHA-256
`2c9e0cdc0881d84ad88b5be950451e5f7c7dca17e267d3b94c2eed40eef54885`），完整隔离清单
SHA-256 `058e60bc9a9edc41d072c776824bec4e1b6312f050c9d4395bfd20c774f0ca2f`。
主代理已读完整增量补丁并实核九项候选/隔离 SHA、仅两文件变化、旧 authority 保留；
尚未编译、执行或确认新的指令形态。独立 low 正进行普通正确性与 wasm 验证，随后冻结
新 primary 并停下；实际 ASM 门通过后才考虑同配方初筛。Native 再次只读检查仍锁屏，
记录在 `f2/native-lock-recheck-reciprocal.json`，仍无新增窗口验收结论。


inline-consumer 候选独立验证随后完成：普通 Release no-run、projection 15 passed、font
113 passed / 0 failed / 6 ignored、两项真实 post-stamp 各 1 passed、完整 EUI 25 targets /
958 passed / 0 failed / 8 ignored、wasm32 EUI tests check 和原 CLI build 全部通过。
`f3/reciprocal-inline-validation-r1/` 保留日志、退出码、测试 binary 和九源码前后相等回执。
新 primary 为 `f3/bin/font_memory_probe-reciprocal-inline-r1`，SHA-256
`010d844bd2f17251ca1f16a1dca1189a8309e574d0f24245cc4b9d4133f19b59`。
当前未采样；下一门只读核对该 exact primary 的实际 combined consumer 调用是否消失。


inline-r1 新 primary 的实际 ASM 门未通过，receipt
`f3/reciprocal-audit/inline-r1-new-asm-receipt.json`（SHA-256
`59385b96c2890522a3fd244a48fb881ef549e57f904fbcd11690f0940c8de43f`）。
pow2 loop 虽保留乘法，但每 sample 仍调用 function-item 的 `FnMut::call_mut` shim，
该目标仍有独立 0xd0 frame。故没有运行这一版的性能初筛，也不把源码 hint 或正确性
通过当作输出调用消失。旧 reciprocal 的五轮失败不变。

下一个已限定的候选仅以私有静态 consumer trait 的泛型 `C::emit` 替代 helper 的
FnMut emitter，原借用 tuple 实现带 inline(always) 的 emit；不引入 dyn、函数指针或
新持久 owner。两 UV loop、math、资格、reserve 与原 output F:FnMut 不变。
实现后仍须普通正确性／wasm／冻结 primary 的实际 ASM 门，再另行判断是否采样；
若原 output 或其他 body 再 outline，必须如实返回机器码，不能据 trait 声称成功。


私有静态 consumer 候选现已冻结：authority
`f3/working-staging/font-hotpath-reciprocal-static-manifest.json`，SHA-256
`916c20dee00c08078a5cf0c139e82f5ac8980cbdd85c0e21b43fcfc886ceb5cf`；完整隔离清单
SHA-256 `de90956b6c382876918ba53593ada107a8453c97fb7f9e65ae1701c345b93fc6`。
主代理已读完整 patch 并核对仅 font.rs 和直接 helper 测试适配变化；原正文顺序、两条
math loop 和十五项断言／oracle 均保留。泛型 trait 只有静态调用，不新增 dyn、函数
指针、heap owner 或 metadata。独立 low 开始同一正确性／wasm／原 CLI build 批；
新机器码和性能尚无结果，不据源码提示预报消除调用或过门。


static-consumer 的普通正确性批随后全通过，日志在
`f3/reciprocal-static-validation-r1/`：projection 15、font 113 / 0 / 6 ignored、真实
post-stamp 各 1、完整 EUI 25 targets / 958 / 0 / 8 ignored，wasm tests check 与原 CLI
build exit 0。九源码执行前后相同。冻结 primary
`f3/bin/font_memory_probe-reciprocal-static-r1` 的 SHA-256 为
`80d36e755b256ea60e93870547bb96f8b6ead9a21bece28102615b128ddd0a30`。
尚无这一版性能样本，正在只读核对 exact primary 是否真消除了逐 sample combined call。


static-r1 实际 ASM 门通过，receipt
`f3/reciprocal-audit/static-r1-new-asm-receipt.json`（SHA-256
`417666760e4b60352de683df2371b53a7adf911c86d841e8af452c84fbd0c912`）。
pow2 sample loop `0x10006018c..0x1000602e0` 直接包含 key/rect/output 正文及 stores，
UV 为 fmul.4s，倒数的 fdiv.4s 在回边外；fallback 保留原 fdiv.4s。未见 combined
per-sample BL／独立 0xd0 frame，也未见原 F 形成新的 outline 替代。原有条件坐标分配、
memcpy、Vec grow 与这些新增调用明确区分。这里只确认机器码形态，不是速度结论；
主代理已读取完整 receipt/review，另行授权 low 原 CLI 的同参数五轮 F0/F2/static 初筛。


static-r1 原 CLI 五轮初筛随后 15/15 有效，
`f3/reciprocal-static-validation-r1/screen-summary-r1.json`：cold median/P95（µs）F0
90710/96388、F2 9838/10381、static 9975/22138；warm median/P95 为 F0 8/11、F2
72.5/115、static 14/22，候选/F0 pooled P95 **2.00 倍，仍失败**。逐 process warm P95
分别 F0 `[11,10,9,12,11]`、F2 `[95,114,84,80,228]`、static `[37,16,15,15,16]`；
P95 分布 P95 比为 37/12=3.083。首进程与所有尖峰保留；源码前后、同组 geometry、
候选/F2 geometry、完整 1000 quads／同语料及 control/candidate 字体 assets 全 SHA 均
核对通过。30 份进程快照无 compiler，load1 2.04–2.26、load5 3.28–3.29，不声称静默机器。

未扩大 20 进程门。实际消除输出调用只证明局部形态变化，仍不能归因整个余差或声称
达标。下一步在新的独立树复用原 P0/P2 A–F 分段与 armed/disabled 配方，新增计时外的
实际 instance coords 长度直方图；先测剩余 C 等段，再决定优化。正式 F2、当前九个候选、
所有冻结 CLI 和旧诊断不改，不自动实施 P1 或 key／Clone／缓存重构。


static 的同协议分段诊断也已执行完成：
`f3/hot-profile-static-diagnostic/source-manifest.json`（SHA-256
`06dd70dfd9ef6e37920c521d05fa482f7efa3fd857dd48b41617b2b3ae204dde`）。主代理已实际重哈希
11,889 项 base/diagnostic 文件，仅三个 test-only 差异；A–F/driver/T/drop 维持原协议。
新诊断 binary SHA-256 为
`d31441f37541fdcef1be62deb117bdfcb55976b1f8ad153f86bd66abfee8d395`；五对十进程、600
原始行及字体／语料／完整 mesh 校验通过，源码和七份受保护 binary 的 SHA 前后不变。

`summary-r1.json` 中 disabled total median/P95（ns）F0 8417/9958、static 13417/15750；
armed 为 F0 8417/9708、static 13500/16125。static armed A–F median（ns）分别
250、875、5459、1417、4792、458；C P95 6041。F0 A／合并 BC／D／E／F median 为
250／2125／459／4875／417。static 每进程 armed-minus-disabled median 差为
`[83,250,208,291,-229.5]ns`，保留顺序影响和负差，不扣除为净成本，也不代替原 CLI fence。

十个 static mode 的计时外实际输出均为 1000 glyph，coords capacity bytes 全为 0，
严格可推导 len0 也是 1000，非零 capacity 的未知长度计数为 0；没有将 capacity 当长度。
投影保持 1 entry／1000 samples／24096B capacity payload；30 次 logical hit 增量，无新
miss/raster/source access/metadata build。该观察不能归因 Clone 独立耗时。下一步只读
复核 C 中资格／LRU lookup／reserve／UV-key-output loop 的重复工作与最小候选边界；
另由独立审计核对身份、variable 路径与预算风险，尚未授权下一项功能优化。


C 的独立只读审计已完成：`f3/audit/static-c-independent-review.md`，SHA-256
`9b275078b7129fd32105618a940e1a4cc9db74466a4055da3708c027c66462e1`。投影命中存在
重复 stamp／State 获取和 canonical key 的第二次 hash；实际 empty coords ASM 跳过
分配／memcpy，不能声称 1000 次坐标分配或将整个 C 归因 Clone。一次绑定原 immutable
entry 的 empty-copy 策略在语义上可行，但收益未知；非空（含全零 variation）必须
保留原身份与 Clone。主代理选择先在全新 test-only 树拆 C 的 stamp、资格／lookup、
reserve、完整输出 loop 四个粗段，保留原六段及 driver，不新增逐 glyph 时钟或功能改动。
D sampling 另行只读审查，尚无新优化结论。

约 06:11 CST 的只读 CUA 重查仍报告 Mac locked，原生交互验收仍 pending；没有
尝试绕过锁屏，也没有将自动化结果替代 Native 证据。文档检查 870 个 Markdown 与
tracked diff whitespace 检查在本段追加前通过。


C 子段 test-only 源已独立冻结：`f3/hot-profile-c-subspan-diagnostic/source-manifest.json`
SHA-256 `ce66cd1361045ba41047cdd21fb208db75dbe95b8995046156613704e94b41f5`。主代理
重哈希 11,889 项在 production／原 static diagnostic／新 diagnostic 三树的内容，
相对原诊断仅 font.rs 和诊断模块两项差异，原 Renderer／driver 保持；authority 与冻结
binary 均一致。已交 low 普通 Release 构建及相同五对诊断，结果尚待返回。

D 独立只读报告 `f3/audit/static-d-sampling-review.md`，SHA-256
`f2106259bda4527b411a3c4350af57debad77bc835bca4d89fe0b92612fd769d`，核对 guard
仅包 layout_pixel_uvs；warm 不执行 shape／raster／glyph HashMap／key Clone。actual main
与 diagnostic 都显示逐 glyph 来源检查和 UV collect 中重复尺寸加载，尚不能给 D 的
958ns median 差分配原因份额。报告提出仅 move 捕获 Copy 尺寸的单变量候选，当前未改
源码／未构建；完整来源三元组的本次调用去重仅留参考，不自动叠加。


C 粗子段随后独立执行完成：`f3/hot-profile-c-subspan-diagnostic/summary-r1.json`，
10 process／600 raw rows 有效，source 与 protected bin 前后相同，新诊断 binary SHA-256
`abbbd4c0eea831b26ce289913be1385ae1af65201aac47ec35307f451ff2b55c`。armed 子段
median/P95（ns）stamp 41/42、projection prefix 667/750、reserve 42/84、完整 UV/output
loop 5125/5583，C residual 125/208，C 整段 median 5959。主代理逐 mode 核对 30 hits、
无 miss/raster/source/metadata 增量和所有 1000 个空 coords 输出；这些是诊断组合成本，
没有将 loop 时间声称为 Clone 时间。disabled total F0／static median/P95（ns）
7875/9083、13625/16917；armed 为 7958/9167、13792/15292。static 每进程
armed-minus-disabled median 差 `[1062.5,292,167,250,-42]ns` 原样保留，不作净数扣除。

优先尝试前述 D-move 单变量候选：两树 font.rs 仅增加 `move ` 五个 ASCII 字节，
其余八项不变，正式 F2 未改；专用 authority `font-hotpath-d-move-manifest.json` SHA-256
`b3fdbcc30fe572be29ecf9ac24dbc38bc56f517433665d8b0190e8f3275d3362`。旧 static FULL
另存后，当前 FULL 为 `0f739853f8f053326cb44246e2a9241a96987db74d8bbfa26374a5e2302b16e1`。
root 独立验证逆向删除关键词逐 byte 还原、全部九项与 45 个旧输入；已交 low 受影响
font／renderer 回归、WASM 和新 CLI 构建，尚无新 ASM 或主探针性能结果。C-empty 复制
策略仅做下一项范围设计，不与当前 D-move 叠加。


D-move 的收窄独立验证完成：font 113 passed／0 failed／6 ignored（包含 projection 15）、
Renderer 23 passed、两真实 poststamp 各 1 passed，WASM --tests 与原 CLI Release build
返回 0。新 main binary `f3/bin/font_memory_probe-d-move-r1` SHA-256
`b2307db8a9ddeebf4a6422f91bd224f11d8ddd55f3da6bb5192696f14fa9a734`，九源前后一致，
旧二进制保留。这里只复跑受影响边界；未改调用方的完整 EUI 958 结果保留在 static 版本。
新 main ASM 正在只读核验，尚未进行 D-move 原 CLI 性能采样。


D-move actual main ASM 核验完成：`f3/audit/d-move-main-asm-review.md` SHA-256
`90af28ac9ce09b0df49b16b3a4a78933b512d7bc207b6a2280c7440d371b6e99`，新 collect
loop `0x1000559d0..0x1000559f4` 复用 loop 外加载的尺寸，没有逐 glyph 维度 reload
或 BL/BLR；source 资格 loop 与 C 的 fmul／consumer 内联保持。source/bin/FULL 前后一致。

另行授权的 D-move 原 CLI 五轮随后 15/15 有效：`d-move-validation-r1/screen-summary-r1.json`，
cold median/P95（µs）F0 84740/89435、F2 9285/9409、D 9210/23284；warm 为
7/9、71/82、13/22，D/F0 pooled P95 2.444 倍，仍失败。每 process P95 分别
F0 `[9,9,8,10,9]`、F2 `[80,78,74,90,82]`、D `[26,15,14,17,19]`；P95 分布比 26/10=2.60。
首进程与全部尖峰原样保留，不扩大 20。九源与字体 assets／旧输入前后一致，geometry
组内五次相同且 D=F2；每次完整 1000 quads。30 份 ps 无 compiler，load1 1.26–1.30、
load5 2.34–2.38，不声称 quiet。下一步优先评估预留空间后的安全 Vec::extend(slice map)
输出循环，不先引入 empty-copy bool／backend helper；无新性能达标声明。


C-loop 先采用更窄的 safe-extend 两文件候选，设计最终
`f3/audit/empty-copy-implementation-scope.md` SHA-256
`de4934a799bfce03240bb30770d44e2bbd043683bc4fffd081f52e05df16c7c1`，empty-copy
四文件方案仅留后备、未实现。新 authority `font-hotpath-extend-manifest.json` SHA-256
`57de850314dc8c43838c973b9c2404a4ecdff15be145f450dd22c6d660d026d2`，当前 FULL
`5513a61e67ffd9562739913498ba81ec387ad09743b38a4fb9301366c8a0fd97`，父 D FULL 另存。
原一次 fallible reserve 后，producer 返回原 T，标准 slice-map 向外部 Vec extend；没有
中间 Vec、unsafe、empty flag 或 backend／measurement／Renderer 变化。原数学、全部
key.clone、两个实际 consumer 正文和原 15 测试／oracle 保留，实际 helper 增加预留
buffer 指针／capacity 不变断言。两 owned 文件在 freeze 前用锁定 rustfmt／skip_children
格式化，其余七源和正式 F2／vendor／旧 bin 核对不变。

root 已完整审 patch 并实际重核；独立审计返回无具体静态 blocker，且只读本机 Rust1.99
标准库源码核对 slice-map 的专用 extend 与 SetLenOnDrop 边界，未将这些源码证据说成
实际机器码或速度证明。已交 low 受影响 font／renderer／formula、WASM 与新主探针
构建；尚未实际 ASM／原 CLI 采样。约 06:32 CST CUA 仍报告 Mac locked，Native 门保持
pending，无输入／应用操作。


Extend 独立静态报告固定为 `f3/audit/extend-candidate-review.md` SHA-256
`932d0f951b9447d738717e3201756469845879907b72f88aab6f7775a50ac04e`，root 已完整读取。
随后 low 的受影响验证全部通过：font 113 passed／0 failed／6 ignored（含 projection15）、
Renderer23、Formula12、两真实 poststamp 各1；WASM --tests／原 CLI build 返回0。
新 main `f3/bin/font_memory_probe-extend-r1` SHA-256
`82bfcb9f7ce24aa8237a263dd3a4810fe58e250f42c5676eec97a81666e97169`，完整 source
仍5513a61e，九源前后一致、旧bin保持。未改调用方的 static 完整958证据保留，不冒充
新版本完整测试。当前另由只读代理检查 exact main 的 output capacity／grow 分支与
producer／Map／FnMut 的实际内联；还没有 extend 性能结果或阶段通过结论。


Extend actual main ASM 目标满足，`f3/audit/extend-main-asm-review.md` SHA-256
`11feaaf100e360f27028222a21112d791f9f688799290f0adb7c6127828862fc`，receipt
`09228e0755ad50ba53be6a7b7ac9a82abeee5021757450ec814d02e3836e7051`，root 完整读取
并核保护输入。输出 reserve／容量准入在 loop 外，Map::fold 每批一次，正常 loop 没有
逐 sample output cap/grow 比较或无条件 producer／Map／FnMut／原 F 调用；pow2 fmul、
setup/fallback div 与原非空 coords 条件分配保留。D 值捕获维度仍在 loop 外。

另行授权的五轮对照使用 **F0 main／改动前 D-move main／extend main** 三个准确标签，
以便直接测本项；原 F2 数据未删或误标，原 CLI／语料／参数／计时边界不改。
15/15 有效，`extend-validation-r1/screen-summary-r1.json`：cold median/P95（µs）
F0 103429/107514、D11548/11691、extend11353/15627；warm 为9/12、14/20、14/19。
extend/F0 pooled P95 1.583 倍仍失败，extend/D 为0.95；逐 process P95
F0 `[9,11,10,11,13]`、D `[17,17,25,20,15]`、extend `[15,16,16,20,18]`，分布 P95 比
20/13=1.538、20/25=0.80。root 从全部450个 warm 原值重算 median/P95 与15个 process
P95，均一致，`root-screen-recheck.json` 保存复核。全部尖峰保留，不扩大20；字体／
语料／1000 quads／geometry组内与extend=D相同，九源与旧bin前后不变。30份ps无
compiler，load1 2.79–3.14、load5 2.87–2.94，不声称quiet。这只是有限初筛改善，未过门。

下一唯一范围为既有审查的 empty-coordinates 输出复制受控候选（四文件），不先做
Renderer streaming／last-source 去重或key表示重构。仅原投影发布扫描实际samples的
capacity0资格，完整原entry身份与所有stamp/source/epoch/limits门后，在loop外静态
分流；bool属原slot固定真实字节账和退休，非零capacity含全零/混合尾/empty-reserved
继续原Clone。backend只保留ppem bits/hint并构造空Vec，所有其它key身份保持，不引
新owner/cache/index/publicaxisAPI或unsafe。收益未知，C-loop仍未独立归因Clone。
当前实现／私有回归准备中，未构建或采样；正式F2未整合。


F4 的非应用来源准备：独立 low 以冻结 F2 CLI（28c17da1…94f03）的 CurrentSaved
ReadOnly 命名 validate 入口，对正确正式路径 `/Volumes/App/Cell Projects/EngineLesson.cell`
运行 `--json validate --profile native.raster`，exit0。不是沿用旧 PR52，也不是从HEAD
generation推导：真实 build report 返回 Saved `project_revision=58`、project
`project:01a133f0-2984-7d91-93c4-1cc0acb0a779`、source_policy saved_published，
completed／delivery not_requested／creates_execution_approval false。ContentID
`blob:41db6fd844da302d1bf495964cc6fa1ca522921f23dd98892036e0c0571b9e13`，报告
8,804,032B／905 chunks／57 resources；没有交付包或实际运行。

`f4/source-preflight-r1/` 保存命令、原stdout、receipt、前后完整清点；1303 regular
files／199,978,635B／0 symlink 逐SHA完全相同，root独立比较两清点、原reply与冻结CLI
SHA通过。没有writer lease、Save/discard/restore/Run/publish/GUI/QA复制或重试。命名
CurrentSaved reply没有独立startup context，不补造字段。此为来源准备，不是F4验收，
最终应用／发布之前仍需重新查询当时Saved根；1.896s CLI调用耗时不作启动指标。


用户于约06:55 CST明确回复“已解锁”，root 的 CUA 再查确认 Native apps 恢复；先前锁屏
等待项已解除。独立 low 现优先验收冻结 F2 三个独立签名 QA bundle（Showcase／Editor／Player），
仅使用任务内 QA 项目和 CurrentSaved PR8 生成的 minimal-current.cellapp，不触碰正式
EngineLesson 或其它线程正在运行的应用。暂缓 empty-copy 新编译与性能采样，避免干扰
实际原生首屏／输入观察；只读源审查继续。这是运行中状态，尚不宣称Native门通过。

Empty-copy 四文件已冻结，authority `font-hotpath-empty-copy-manifest.json` SHA-256
`9eb6c2b7593d7a8f5400385576e643c706c72fc04d1bfd41b23440cf2f3cd2c8`，patch
`1f9f2837d7e6dc8d6864dfb948d7023726da53d67faa5aaaf5b5a9bd3fba855d`。root完整读
四文件差异并核九源／旧bin／正式F2vendor／原15测试逐byte前缀；保存父extend FULL后，
当前 FULL 为 `3eef436dec27a566e5510c51c97c6456e79e4e96a68b1d53f5ccf58d7a10fb89`。
新3项actualproducer/预算退休与1项backend位/hint/hash测试仍未执行；独立静态审查
已返回无具体blocker，短报告待固定。没有empty-copy Cargo／运行／ASM／性能结果，
没有把私有坐标对象复制测试当作public轴或genuine variable raster验收。


Empty-copy 独立静态审查已固定，`f3/audit/empty-copy-candidate-review.md` SHA-256
`c39654dc3233e15f11592ece498287d0d9766bb41288f960e20f9e942984279b`，root完整读过，
未发现具体静态blocker。两静态输出与原F的token比较、UV safe-extend helper逐字比较、
原15测试前缀与旧backend重建保持，实际sizeof／运行／机器码仍待low窗口，不据此称过门。

F2 Native现实际启动了独立冻结Showcase（PID71207／window1449，bundle与helper签名／SHA
已核），不是用户正运行的通用Showcase。root查看精确窗口截图
`f2/native-validation-r1/showcase-formula-edited.png`：中文标题／控件文字可读，公式
上标下标与 `y=x^2+2x+1` 对应预览可见，插入光标位于源输入末尾；右栏实际显示
PingFang SC／System。low已实际操作逐字输入、选择、删除替换；其它混合输入／主题／重开、
Editor与Player仍在运行验收中，当前不宣称全部Native或F4完成。


F2 Native批已完成并停止，root实际查看全部7张exact-window图，并重核7个截图SHA、
3个签名主程序、新包SHA与真实Saved PR10。正式摘要已保存
[evidence/font-memory-f2-2026-10-23/native-runtime-r1.json](evidence/font-memory-f2-2026-10-23/native-runtime-r1.json)。
Showcase正常关闭重开、Light／中英混合粘贴选择删除替换／公式变更可用；Editor任务副本
经正式属性编辑、Save UI、Clean、CmdQ后重开显示同一新文本。CurrentSaved从QA新PR10
发布2536B包，ContentID为cfb03867…a5a5c，实际Player显示同一作者Label并支持输入／
选区／删除替换。原PR8来源、旧包与三bundle内容未改，所有自有应用正常退出。
这是F2基础Native与作者交付闭环；真实IME、Native DPR迁移、GUI字体故障、启动/输入
P95、音频及完整F4课件仍不算通过，原Command事务次数也未仪器化。

Empty-copy独立验证为完整EUI25targets962/0/8ignored、font117/0/6ignored、projection18、
两真实poststamp各1与真实官方external variable exact1；WASM/原CLI返回0。实际打印
CachedMeasurement168B／OptionPaintProjection136B／PaintProjection136B，旧后台variable
fixture协议实跑不替代public axis支持。exact main ASM的空/通用分流、完整身份与无
逐glyph clone准备已由报告10a8ff0c…af2c核验，source/bin均保护。

空复制五轮 F0/extend/empty 15/15有效，warm median/P95（µs）9/19、15/45、11/21，
empty/F0=1.105263仍失败且保留全部尖峰。随后按原批准方案**另行明确授权一次固定
最终A/B20**，不是自动采至达标：F0与empty-copy各20、共40/40有效、0替换。
正式失败摘要在
[evidence/font-memory-f3-2026-10-23/empty-copy-final-ab-r1.json](evidence/font-memory-f3-2026-10-23/empty-copy-final-ab-r1.json)。
cold median/P95（µs）F0 96436.5/101566、empty10962.5/11890，P95降低88.2933%；
warm median/P95/max 8/12/109→12/16/76，pooled比1.333333；每进程P95再P95为28→33，
比1.178571，两项原1.10条件均失败、不四舍五入。600warm/backend是20进程内各30次
相关重复；root从40cold、1200warm、40进程P95及RSS原值独立重算相同，root-recheck.json
留证。生命周期peak RSS P95 204275712→22806528B，不称字体阶段峰值或resident。
80份ps无compiler，load1 3.99–4.55、load5 4.32–4.43，不声称quiet/连续监控。
九源／旧bin／字体／语料／完整1000quads及geometry均通过；没有延展样本或改阈值。

下一受控改动只复用同一LRU的现有MRU入口：canonical Arc allocation相同才借原头，
否则原hash/get_mut/promote，所有serial／exact pointer／完整来源门同正文保留，无新
cache/index/owner。只读提案bf63bc3f…03d与独立源码审查9ca76b53…91e5通过；新authority
font-hotpath-mru-manifest.json为261aa7b7…5c63，原18测试前缀完整，新增4项实际recency／
victim／非canonical allocation／负资格／retired locator回归。root逆替换查找可重建整份
旧measurement，并核9源及保护；父empty FULL另存，当前FULL
`fbe883eec561000326969fe0bad49673f50241b7ca76cf37cdf34d0f3900a83b`。
MRU low已完整通过22projection、font121/0/6ignored、两poststamp各1、EUI25targets
966/0/8ignored、WASM/原CLI；冻结新main SHA
`7530d3c5b2e1144d7ac454e58cfd80e37ee4692e253697a8f70f46bb216d37b8`。
MRU exact MAIN ASM随后固定，报告`f3/audit/mru-main-asm-review.md` SHA-256
`961b6870ca25bb3f4342cf28383e72a864b1e90b8f82f9b57183a7b591381ca9`，root完整复核。
canonical-head命中跳过C第二次hash和LRU链接写入，随后仍合流至完整serial、exact pointer、
qualification及来源门；下游空复制正常循环与旧MAIN解码指令逐行相同，D单次尺寸加载保持。
23项保护输入前后相同；这只证明机器码形态，不证明速度。

MRU原CLI五轮F0/empty-copy/MRU共15/15有效，原值在
`f3/mru-validation-r1/screen-summary-r1.json`。cold median/P95（µs）为
85005/88285、9385/9497、9001/22049；warm median/P95为7/10、11/12、10/18。
MRU/F0 pooled P95为1.80、每进程P95分布的P95比为19/14=1.357143，两项仍失败；
不以median少1µs宣称收益。MRU首进程cold22049µs及全部warm尖峰保留，无扩样。
source/bin/字体语料/完整1000quads/geometry保护通过；30份ps未见compiler，
load1为3.72–3.87，不称quiet机器。D来源相邻完整tuple去重随后只批准单文件隔离
promote与独立审查，P1/键布局重构仍未实施。

Native字体故障QA新副本已用冻结F2 Editor启动，instance
`89a95a36-eb7f-42a7-ba61-c1fe5aa93042`、PID77547。Host日志确认DPR2、物理2880×1800；
只读attach、project info和capabilities可达，但首次CUA绑定又遇Mac锁屏。
`f3/native-font-fault-qa-r1/blocked-execution-receipt.json`记录原62个regular文件SHA保持，
仅Host新增session lock和lease heartbeat。尚无prepare/apply/save/close或字体故障注入，
保留原进程与日志等待解锁；此门未验，不把运行着的旧画面当作故障保护通过。

相邻来源检查去重已按冻结staging原字节promote到两个隔离副本，唯一font SHA为
`cc8f697cd698a32e5cc21159c8815d4820a4c37d8c44e7ef6c222030838cdac6`；其余八源不变。
authority为`font-hotpath-source-run-dedup-manifest.json`（d6a5f7d9…bc4d1），root重核
九源和66项保护输入，保存父MRU FULL后，新FULL为
`8c876f099c3f3264787e1ac66bda13fe1f2a768555cfe4fccf630d77feca7673`。
独立审查`f3/audit/source-run-dedup-candidate-review.md`（28631649…78815）未发现具体
静态blocker，原33项inline测试逐字保留、新增5项回归尚待独立执行；已安排受影响验证，
暂不运行性能。UV直接消费方案只在另一staging实现，不混入此版测试或归因。

来源去重受影响验证已通过：font126/0/6ignored（含22projection与5项新source-run）、
renderer23、两个actual poststamp各1、WASM EUI tests与原CLI构建exit0；没有重跑完整966。
新MAIN `font_memory_probe-source-run-dedup-r1` SHA为
`bd0b881eac0358dbb1f4b32fa9aab2592827e9e93801fa3ceef55afc658d605a`。
同批F0/MRU/dedup五轮15/15有效，cold median/P95（µs）86070/87530、9188/9443、
9209/16644；warm median/P95为7/9、10/13、10/23。dedup/F0 pooled比23/9=2.555556、
进程P95分布比28/10=2.80，仍失败；相对MRU的median不变，不能据此称收益。
三个逐进程P95数组为`[10,9,9,9,10]`、`[12,11,13,12,14]`、`[28,16,11,12,14]`。
全部450warm/15cold/15进程P95已由root独立重算，原值与尖峰均保留，无追加样本。
九源／旧bin／正式F2vendor／字体语料／1000quads／geometry保护均通过。30份ps未见
compiler，QA Editor77547均在后台，观察CPU0.3–2.1%，不作quiet声明。
后续完成已设计的UV直接消费候选后进入固定验收，不继续追加零散微调。

用户再次明确回复“已解锁”后，low恢复原Native instance，无新writer；原PR10/cursor0
fullyPublished。GUI标记FAULT-W保存为PR11，checked正常字号18保存为PR12。
随后同Session checked4097只改字号，accepted cursor2→3；真实Host日志为
`UI candidate rejected; content input suspended: font glyph atlas capacity exceeded`，
Native标题显示对应错误，AX内容树退休。root实际查看`font-fault-window.png`，确认旧
FAULT-W完整画面保留，未把它当新输入可用。原内容输入尝试后文档不变。
故障后原Session Save completed/applied为PR13/cursor3，超限字号与标记均保留，
无Unknown；明确的新repair18命令cursor4，再Save为PR14/fullyPublished。
未宣称同窗口live恢复。CmdQ正常退出原PID77547，未kill；新PID80111已重开同QA，
标记／正常输入／字号及后续正常关闭随后均通过。root查看故障与重开两张精确窗口图、
重核其SHA和冻结F2 signed main，并读取原prepare/apply/save/reopen回执；独立断言
FAULT-W保留、字号4097→18、document revision9→10及PR14/Clean。正式摘要见
[native-font-fault-r1.json](evidence/font-memory-f2-2026-10-23/native-font-fault-r1.json)。
两进程均正常退出，没有kill。这是冻结F2入口预验，最终F3仍须重做。

后续Draft工装的真实Scene QA已用原CLI Provider和GUI正式创建、保存并正常关闭：
`f3/native-draft-fixture-r1/SceneDraftQA.cell`，project `01a1661b-8803-7152-ab79-19a70f1363ec`，
Scene asset `01a1661b-bf33-70f1-a5a2-4d868c77f646`、Cube component
`01a1661c-5140-72f2-9421-9174b02e3c43`，名称F3NativeDraftBaseline、length2m，
SavedPR5/document revision3/Clean。root已读prepared-receipt并查看Cube实际窗口图。
当前仅准备来源，未拖Draft、未注入故障；旧进程cursor4不能当未来重开cursor。

UV直接消费候选只在`f3/uv-streaming-staging/`冻结，未promote/编译/执行。最终r3
font SHA为`68b619cd158bf926ddb4557298d562178949f64f08e0a7a54f6d3d90df0b71b3`，
renderer为`0c080fffba9947e733bf42d542b88bb2be8d08090ae5c1b820ec0167b67af046`。
同epoch借public glyphs和旧dimensions直接消费，唯一资格helper先完成全来源检查；
跨epoch原完整UVVec完成后才消费。旧collect的原slice-map-collect保持，冷keys在consumer
前显式释放以保持原临时资源时点；不改graphics API、LOD、Formula或OOM合同。
四项新测试已写，包含原始builder和完整尾range的失败原子性比较，不由into_mesh的
latch清空掩盖，独立执行仍待后续冻结整合。独立3文件Native Draft工装在另一staging实现，
默认关闭feature，不修改正式应用或直接调用失败callback。

在P1结果出现前预登记`f3/fixed-final-cpu-acceptance-plan-r1.json`：最后这个受控候选完成
正确性后，原五轮筛查与另行固定F0/候选各20新进程A/B各跑一次，后者不依五轮是否过门
而临时选择；无扩样、排尖峰或阈值更改。内存驻留与十轮生命周期仍分开执行。这份计划
本身不是运行或通过记录。


P1 r3经root和独立audit读全patch／四测试后，按冻结字节整合至隔离candidate及isolated；
正式F2功能源码未改。完整10项overlay包含新增Renderer，authority SHA为
`483e1552995281805479011af1c5455c7e599feadca62abe28cc66ec65b6df1c`，
FULL SHA为`2c59af4d6c0ead7c850bc3dc627fb4f6fd0876a2cc01aa4476d702a9e64a2341`。
独立测试已实际通过新font stream3／Renderer atomic1、projection22、font129、
Renderer24及两个actual poststamp各1；完整EUI、GPU Host与共享atlas、WASM及原CLI
门禁仍执行中，没有P1性能结果。此次四测试的失败原子性直接比较原builder及range。

Native Draft专用工装仅三文件staging：默认关闭feature、私有Probe及原Editor回调旁观。
root已完整读其562行module和原ui增量；它等待真实改变的未确认InputNumber Draft，
调用原同atlas public measure自行锁存容量错误，再由原Host拒绝和原Editor退役。
工装不直接写作者、取消Draft、调用失败callback或制造保存回执；尚待独立审核、独立
完整源码副本构建与真实操作，当前不能算Native Draft验收。

P1最终独立正确性门均通过：完整EUI 25 targets为975 passed／0 failed／8 ignored，
Host字体准备3、真实Metal容量故障1、shared UI atlas1、WASM EUI tests及原CLI构建exit0。
root读全部summary并重核10源、16旧bin与12 formal/vendor保护；新MAIN SHA为
8c8ce86d0bd3daa320f6e458030293a82c9c2cb177d8c678933cf6fb4f6693a6。
正式摘要见[uv-streaming-correctness-r1.json](evidence/font-memory-f3-2026-10-23/uv-streaming-correctness-r1.json)。
此时无P1性能或Native结论；独立测试接着只构建最终正常三包，仍不含QA feature。

F4输入准备已再次从正确正式来源CurrentSaved只读发布native.raster与web.raster至全新
f4/product-packages-r1目录。两原回执均为Saved PR58、同frozen fingerprint、
905chunks／57resources、build及delivery completed；无执行批准、Save或writer。
Native包8804032B SHA7b074c123707966ed37ec22fcad5eb74c05adad1a4e5d5c00db1a60ed916f6c3；
Web包8803928B SHA26054b8837158c9e4011769ad3995366ea730308e2e3e54e14397e961fa0e04c。
root逐项断言回执与实物摘要／字节及1303文件源完整before-after一致。
这只是最终新Player/Web的输入准备，尚无最终产品运行结论；3.7／4.1s调用时间不计启动。


最终普通三包已构建，root复核时发现新包仍带旧F2 origin说明，独立测试代理已只修新包
来源元数据、重签、保留修正前manifest，原F2未动。修正后的signed main SHA为：
Showcase d485dd32502a66bd7680b1419c340be02d3e0c6874e7aa40f9919efc4e5bad51；
Editor 45c3ea329db80064d9201db57f032fe254cb86b9a6628541dedec91527a07012；
Player 3ce5b053c8be31b45182af92c7765ba69fa358df5c951efea5ef39cf631dfe87。
包与helper／Info／唯一ID／新origin经root复核和strict deep codesign通过，均尚未启动。

Native Draft工装完整独立APFS副本只多三QA文件，不改正式或isolated源。初次编译
exit101，两处active_scene_parameter_preview只有cfg(test)；保留原日志和漏审纠正。
r2仅改这两处为现有生产只读SceneUi::has_unconfirmed_author_draft，前true／后false。
它直接观测真实Draft／parameter_editing／控件未确认状态及完整作者基线，不直接读
私有parameter_preview；后者清理由原回调及自动回归覆盖。独立两hunk复核通过，
r2普通Release默认产品加QA feature构建exit0（46.22s）、strict签名通过；
signed main 3787a15db61d19a3f7aaa9d106f345e3bb573985ca86fb4d46263dbf72c9bdef。
Mac再次自动锁屏，low首次getState即失败，尚未启动Showcase、切IME或实际Draft。
新锁屏回执已留存、仅请求一次用户解锁；浏览器可访问不能证明Native已解锁。

最后一次预登记CPU批已完成：先15/15五轮筛查，随后独立固定40/40（每组20新进程），
无替换、扩样或排尖峰。筛查pooled比22/9=2.444、进程分布28/10=2.80，原失败保留。
最终固定F0/P1 cold median（µs）85050/9199.5，P95为86227/9462，下降89.0266%，
通过50%且低于100ms；warm median7/9，pooled P95为10/12，比1.20；每进程P95分布
P95为12/16，比1.333333，原1.10两门仍失败。warm最大79/21全部保留。
全进程生命周期peak RSS P95为204193792/22757376B，不能充当驻留footprint或字体阶段峰值。
root从40原report／stdout／time重新计算40cold、1200warm、40进程P95和40RSS，
核40独立PID、AB/BA顺序、geometry与10源／旧保护；与summary全字段统计一致。
80份ps未观察到compiler，load1范围3.37–4.23／load5 6.73–7.23，不作quiet声明。
正式摘要见[uv-streaming-final-ab-r1.json](evidence/font-memory-f3-2026-10-23/uv-streaming-final-ab-r1.json)。
热路径仍未关闭，不因此宣称F2/F3阶段通过；继续驻留、生命周期与产品实际运行门。


最终驻留批6/6独立进程、18/18点有效；每组text n2、directory n1，5/15/60s均采新目录，
持有90s自然退出，无trim／替换。60s文本中位footprint为F0 187441788B、P1 14991864B，
目录分别2015712／2212320B；增量185426076→12779544B（176.836→12.188MiB），
下降93.1080%，5／15s均下降93.0329%，本批观察满足原70%门，不作内存P95。
root重核18原始Footprint字节头/PID/时间窗/返回码、6自然退出、完整ownerstats和1000quads，
独立重算全部三时点差值。正式摘要见
[final-resident-r1.json](evidence/font-memory-f3-2026-10-23/final-resident-r1.json)。

P1末轮logical entry1／1000glyph，projection24096B已包含在logical预算，不重复相加；
atlas像素524288B，activeScope／leased为0，仍ready3（prepared1、opened-unprepared2），
第三方opaqueheap为null，不是全部释放。30系统快照无compiler，load1 1.45–5.94，
load5 2.32–3.78，无quiet声明。原热路径时序失败仍保留，完整应用内存与Native运行未由此替代。
最终同实现的原CLI／streaming observer各10轮已获独立执行GO，尚无最终生命周期结论。


最终同实现两组各10cycle已完成，20个drop窗口有效、零跨阶段，最大采样耗时约0.055s。
原主探针保留stage历史，cycle2→10 footprint4817400→6521336B，增长1703936B／35.3704%，
原5%门失败保留，低于20,000,000B不能抵消比例失败。即时释放stage Value的observer控制
为4407800→4325880B，净−81920B／−1.8585%，稳态范围98304B／2.2302%，该控制观察
满足原两条件；它不替代原CLI或热路径失败，不作理论字节扣除。
root独立解析208行JSONL和20原始footprint/PID/窗口seq，重算两种增长与判据，核实际新bin。
完整stats的120个literal差异全为随机Atlas UUID；每进程40个唯一UUID、owner稳定，
仅按预登记双射改名后全对象一致，drop／READY无须改名即全对象相等。
完整首geometry、输出路径外config、171次stage构造／91次emit／104行stdout一致。
observer显式register0与原Counter无该键（实际0）保留两个原对象并核真实计数，不删stats字段。

每轮drop activeScope／leased0、ready／idle3、hint／shaper2；metadata/hint/shaper构建数稳定，
末累计80batch／2000raster／2920source，opaqueheap仍null，不称全部释放。
该受控结果支持报告Value保留对原增长的影响，不证明Native/GPU生命周期无泄漏。
正式摘要见[final-lifecycle-r1.json](evidence/font-memory-f3-2026-10-23/final-lifecycle-r1.json)。
最终累计9文件净patch已单独生成并git apply --check通过，未应用到正式F2，不改HEAD。

一次新的计划性Native检查仍报告Maclocked，原错另存，未重复问解锁、未启动最终四包。
继续最终Web两产物与Editor wasm；首Showcase Trunk在离线wasm-bindgen阶段因PATH缺准确
0.2.128失败，原log/部分dist保留。已核F2冻结同版本工具（SHA808850bde971d741ed4d3875fbeadd3a6cecaf21d344137006bb99c7a9564726），
只在新执行PATH前置f2/tools并使用新r2dist，源码／lock／依赖／工具链不改，不据此宣称Web通过。


用户再次明确“已解锁”后，原Web下一步已暂停、无并行编译；getState实核Native140apps、
errors[]。最终正常Showcase signed d485dd32运行PID88849、正常CmdQ，再新PID89161
重开正常CmdQ。Overview中文与分类符号、ASCIIcaret／删除替换、混合中文粘贴及中文选区、
InputNumber42→125、根式／分式／上下标、逐字公式y=x²+2x+1预览及明暗均通过。
root已实际查看五张精确窗口图并重核PNG与signed main，中文选区覆盖预期两字、
公式字形／横线和Light预览可见，新进程Overview一致。正式摘要见
[native-showcase-r1.json](evidence/font-memory-f3-2026-10-23/native-showcase-r1.json)。

真实IME仍未验：实际原输入源WeType拼音，切ABC后已逐字还原原源；nihao只得到plainASCII，
未见marked/candidate，SystemUIServer菜单读取超时；未安装或修改输入法配置，
不把混合粘贴当IME。只有一块Retina屏，未做Native跨DPR显示器迁移。工具时延不算P95。
临时QA防idle睡眠进程有一小时上限，Native结束将撤除，不改持久电源／锁屏设置。
当前继续独立Draft故障与最终Editor／Player；Web环境恢复等Native全部关闭后再进行。


最终Normal F3 Editor已确认作品保护闭环通过：独立QA标记F3-CONFIRMED-W在PR15，
字体4097 accepted cursor2后真实Hostcapacity失败、Native错误标题／AX退休，原Host
autosave已发布PR16。一个显式Save捕获旧PR15遭明确revision_conflict，原错保留；
只读核PR16/Clean/fullyPublished/noUnknown后新明确Save为validated NoChange16，
不能冒旧请求成功。随后明确repair18 cursor3，Save applied PR17，再正常退出。
新PID90276重开同QA，doc13/PR17/freshcursor0/Clean，标记与font-size18完整SemanticRef一致，
组件search Label实际输入正常，正常CmdQ，两进程退出。root查看两精确窗口图并独立
读取原三Doc／Save／reopenStatus，断言font4097→18、doc12→13、PR16→17和所有状态。
正式摘要见[native-confirmed-fault-r1.json](evidence/font-memory-f3-2026-10-23/native-confirmed-fault-r1.json)。
同窗口live恢复与未确认Draft不是该结果的覆盖范围。

Draft A r1实际未注入：Cua完整drag让EditStarted／ValueChanged／EditConfirmed在同batch18，
长度2→2.8已确认并自动SavedPR6/doc4/cursor1/Clean；present回调原固定revision门拒绝，
injection／redraw／callback均0。原runtime和失败回执保留，作者成功未undo或静默丢弃，
正常关闭该QA进程。root核实际序列与Saved文档后，另建明确A r2准备配置：
以已确认的2.8／PR6／doc4作新run基线、新nonce，fresh Session cursor/history仍须运行实读。
这不修改r1结果，也不变应用源码；当前尚未执行A r2。

只读OS能力预检先遇JXA未桥接，后按公开SDK零参bool签名显式绑定，
AX与PostEvent返回true；未请求TCC或发事件，不等于实际投递通过。
独立原生OS分步helper只在任务目录准备，默认probe；static audit发现Up释放被日志异常阻断、
已失效guard不sticky的两项，修正中，尚未授权实际事件。它不直接造UiAction、清错或写Project。
最终Player当前已实际看到3D并可坐标定位到压缩180°／播放／暂停，初UI-only图保留；
其正式回执与主代理图像复核随后补充，不据工具等待时间给startup P95。


最终普通Player signed3ce5b053，使用已冻结PR58/native.raster包7b074c12，PID90754／93742
实际运行并均正常关闭。首个UI-only截图保留；随后3D完整出现，坐标点击压缩后180°、
说明／高亮／活塞改变，Play推进384°，Pause538°经两次AX保持，新进程重开0°与完整3D。
root实际查看初图／压缩／暂停／重开四张精确窗口图，重核PNG、signedmain和确切包摘要。
正式摘要见[native-player-r1.json](evidence/font-memory-f4-2026-10-23/native-player-r1.json)。
早期AX/menu缓存交互阻碍与工具等待保留；没有据此给startup／输入P95、音频听觉或
十轮PlayerShellStop结论。NativePlayer菜单仅Pause/Resume；独立Editor正式UI测试Run/Stop
路径经源码确认后另行做十轮，post_stop_observe_supported:false不能伪译owner0。


独立OS输入helper r2的源码已修正Up释放顺序与sticky abort，root全文复核、独立审计无新增静态阻断；
审计同时指出stub中clock/stdout同时失败时的错误预期不符控制流，先修测试再执行。
helper只在任务生成物目录，不改应用／作品，实际桥接、目标校准与送达均尚待独立运行。
Editor正式UI测试Run/Stop十轮按原定真实GUI执行；冻结CLI没有runtime feature，
runtime_observation返回unsupported原文保留，不绕协议或把不可观测的owner统计写成0。


用户明确选择继续原热路径最多回退10%门槛，并授权另做一轮架构优化。
已预登记独立coordinate-owner-staging-r1，仅迁移InstanceKey坐标owner及既有预算／测试，
默认空None、非空thin immutable Arc，不删SourceUUID/TTC/ppem/hint，不新增intern/cache/id。
内容Eq/Hash保原empty与reserved-empty相等，容量准入证明与固定owner成本仍分别核算。
当前P1源码／应用／40AB失败原样保留；Native D/A2继续旧P1，源码表示迁移不在运行中替换。
本轮先确定类型／所有权目标和完整正确性，再另行预登记一次最终固定AB；不得微调补样。


P1 Native Run/Stop 原实例在第8次尝试发Start前已退出，保留7次尝试而不补新PID。
第1次未由代理Stop，2–7有真实GUI运行停止；2/3采样约33–35s晚，4–6约2s，
7因观测文件尚未完整写出出现JSONDecodeError而缺物理样本，原错误保留。
原runtime末为CloseRequested→WindowDestroyed→LoopExiting正常序列，原因未判定；
不能称十轮通过、泄漏结论或新后端崩溃。作者最后状态仍待独立回执复核。


P1 Run/Stop主代理复核已核原SavedPR17／doc13／完整UI引用／marker／font18，
实际dialog截图中英文与caret可见，但输入实际可读ycle02 QA，不冒预期整串。
逐原footprint ledger对账全部五个可用样本成功；初复核错误要求标题等于ledger的assert保留，
第6轮原同输出header130303128／ledger130352280并列，原parser明确选ledger，没有改原值。
[原生循环未完成证据](evidence/font-memory-f3-2026-10-23/native-open-stop-incomplete-r1.json)
不构成10轮／fontowner／无泄漏结论。A2 readonlyBaselineReady已就绪，
首无事件probe因CFArray桥接TypeError被guard拒绝，独立helper仅定点修桥接，不改应用／作品。


坐标owner新架构五文件已冻结、主代理全文复核与独立静态审查未见具体阻断。
新独立源码coordinate-owner-source-r1从P1做APFS克隆，11888实体文件／1107目录
逐SHA／长度／独立inode核对，parent前后完整路径与字节相同；仅已审5文件变化。
新FULL为e88fb1d05ca27124562a1ddf4385f9fe388b74ee74c906604c095b64ea6a03b3，
patch应用前检查与覆盖后反向检查均0，尚未构建／测试／sizeof／性能验证。
新增7普通及1真实variable ignored回归不修改旧tests/oracles；source/Renderer/probe与原门槛冻结。


新坐标owner FULL e88fb1d0 独立验证完成：7新增普通+1真实variable显式执行通过；
Native实际sizeof旧32/64/104→新16/48/88B。完整EUI25targets982pass／9ignored，
projection24／font136／renderer24、两actualpoststamp、Hostprep3、AppleM4 Metal字体
容量失败旧完整像素保护及共享atlas GPU门、wasm tests、Showcase48／Editorfont5调用方
和Cell Release check均通过。主代理重读原始counts／gateexit／sizeof／GPUadapter、
测试bin172f86dd及十源码摘要，正式摘要见
[coordinate-owner-correctness-r1.json](evidence/font-memory-f3-2026-10-23/coordinate-owner-correctness-r1.json)。
archive环境原exit1因无.git保留，954LFS实体及11888完整文件SHA补证；不造Git元数据。
普通Release原CLI冻结与功能smoke另GO，当前无新性能结论。

P1 Draft A3的真实分步OS输入已送达1046/1047/1048不同batch并正常配对Up；
但当前Inspector已滚动，原点不再为长度，inject0无ChangedDraft，原作者2.8/PR6/doc4/
cursor0/Clean未改并正常关闭。root实际图像及完整引用／作者／原Host trace复核后
保留[未命中证据](evidence/font-memory-f3-2026-10-23/native-draft-unexercised-r3.json)，
承认发送前只核外窗／pointer／作者而漏当前控件位置的流程不足；不换点重跑、不冒通过。
后续QA仅观察当前bounds／累计clip／实际hit，原作者和故障门不改。


坐标owner唯一固定40 A/B已全有效／40独立PID，无替样追加剔峰。root从全部原始报告
独立重算1200 warm／40 cold／40全寿命peakRSS／ABBA顺序与完整1000quads geometry，
两热门P95比10/10与11/11均1.00，保原≤1.10；冷P95 86591→9382us下降89.165%。
热门中位数仍7→9us，有限经验分位／相关重复／非quiet限制完整保留。
原precheck取错SHA字段导致sources空map的脚本遗漏保原，新补证未改样本：冻结MAIN前后
一致、之前完整11888与root10source及之后同inventory均实际核对；后续fork前强制正确字段count10。
正式摘要见[coordinate-owner-final-ab-r1.json](evidence/font-memory-f3-2026-10-23/coordinate-owner-final-ab-r1.json)。
新observer只加原6dd2例到独立11889源码，普通Release冻结0b514638；当前按原六进程
5/15/60驻留及原CLI10／流式10完整统计协议采样，尚无新的资源／产品／阶段完成结论。

### 坐标 owner 候选资源复核完成（2026-10-23）

新候选固定六进程／18 点驻留全部有效，60s 文本减目录增量 F0 185,557,148 B、
新候选 12,541,964 B，下降 93.2409%；5／15s 下降 93.1085%。没有内存 P95 结论。
原公开保留式 CLI 十轮净增 1,736,704 B／36.0508%，仍失败；流式控制净增
32,768 B／0.7434%，观察门通过，二者不互相替代。主代理重算所有 ledger 和 20 个
有效 drop 窗，逐对象比对 101 条含 stats 的记录；仅 120 处 UUID 差异，按 40 对
预登记 atlas 身份双射后无其他字段差异，完整 geometry、配置和 stage 计数一致。
原 observer summary 的错误累积 caveat 未重写，另有勘误。
[资源摘要及原始证据 SHA](evidence/font-memory-f3-2026-10-23/coordinate-owner-resources-r1.json)。
所有八个采样进程自然退出后，才开始新候选 Native 包构建与 QA 观察副本准备。

### 新候选 Native 包与 Showcase 子集（2026-10-23）

普通 Showcase／Editor／Player 已用新坐标 owner FULL e88 源构建、独立命名并签名；
主代理实际核对 signed/raw binary、Info.plist、来源 JSON、bundle ID 与严格签名检查。
Showcase PID20894→正常关闭→PID22015重开→正常关闭，中文／选区替换／数字125／
求根公式／逐字公式与重开完成；主代理逐图查看五张窗口 PNG。Light 主题 AX 操作无效，
源码 SegmentedControl 只处理真实 pointer pressed/released，当前 Light 不计通过；
IME、Native 跨屏 DPR、产品 P95 也未由本次证明。
[新候选 Showcase 子集证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-showcase-r1.json)。

专用 QA 源首次五测试编译 exit101，在 native_font_fault_qa.rs:448 的44键 json! 达到
宏递归上限，0测试执行；原 source-r1 与原始 log 保留。新 r3 私有模块只把成功 JSON 拆为
五对象并合并，44键和每个值表达式、ACK／预算／错误门及五个原测试完全保留；未增加 crate
recursion_limit。已装配独立 QA source-r2（FULL759b5a…），等待实际复编结果，普通产品与
坐标 owner 核心均未修改。

### 新候选 Editor wasm 与 Web 构建（2026-10-23）

新坐标 owner 源普通 Release `cargo check --offline --locked -p cell_editor --lib
--target wasm32-unknown-unknown` 为 exit0；Showcase／Player Trunk Release 离线锁定构建
也均为 exit0。Player 保留原 data-wasm-opt=z，没有以 Showcase 的0代替；固定
Binaryen version_123 与 wasm-bindgen0.2.128 仅放任务工具目录并为构建进程前置PATH。
主代理独立检查17个实际HTML/JS/WASM文件size/SHA、source10非空前后相同及锁文件原SHA。
此处浏览器尚未启动，不把编译／优化成功算作视觉或输入通过。
[Web 构建证据](evidence/font-memory-f4-2026-10-23/coordinate-owner-web-build-r1.json)。

专用 QA 第二次编译宏展开已通过，测试fixture两处eui::ScrollView非根导出而失败；
修复仅换为已有eui::widgets::ScrollView，完整测试逻辑及非测试代码不变。
新QA source-r3独立装配、全文件核验后冻结（FULL3375242…），正由独立低代理复编五测试。

### 查询根因定位与字体优先范围收敛（2026-10-23）

新 typed-only Native QA 明确记录 seq4 UnsupportedWidget，seq5 后续失焦分列；关闭前
原 GUI session.status 成功、PR6/fresh cursor0/fullyPublished，未发CG/未注入字体/未改作者。
主代理复核原JSON、Source作者状态、实际包SHA/签名和当前截图。真实Inspector路径的
Collapse/两Visibility缺少bounded结构getter，是通用查询缺口，不能用简单fixture通过代替。
用户随后明确主要关注字体、其他问题收集后续：已撤回通用结构/clip修复GO，4个WIP文件
仅在独立staging封存，未fmt/编译/测试/审查/接入；主代理核正式和e88五路径均仍原SHA。
[后续事项](font-memory-refactor-followups.md)记录根因、后续验证边界及
[实际证据](evidence/font-memory-f3-2026-10-23/bounded-inspector-deferred-r1.json)。
继续具体字体Native Draft、生命周期和Web验收，不将generic invalid改写为valid；
采用已有Native AX当前字段位置、窗口图像和真实Input trace核对目标，保留原故障/作者门。

### 坐标 owner 最终 Web 实际字体验收

同一 e88 源码的 Showcase／Player 已在浏览器实际运行，主代理核对13张图、公开状态与17项产物摘要。
Showcase 完成逐字中英文输入、中文选区、数字125、根式分式上下标与编辑公式、Light及reload；
Player 使用准确Saved PR58 Web包，模型和中文可见，压缩控制、暂停／继续／停止、reload再启动均已实跑。
DPR2→1 的 canvas为3420×1792→1710×896；清 override 后原第三项虽然dpr=2，canvas仍1710×896，
且恢复截图与DPR1逐字节相同。因此明确收窄原receipt的完整2→1→2说法，不把恢复buffer写成已验。
两个自有tab与服务器已正常收尾。仅favicon404，dev.logs零项不构成连续覆盖；工具输入／getter查询错误
和原字体覆盖缺口保留，不扩修。详见[最终Web运行证据](evidence/font-memory-f4-2026-10-23/coordinate-owner-web-runtime-r1.json)。

### F2 提交与 F3 原样整合

F2已独立提交 `3f1738db`，包含冻结F2 Native／Web及已确认作者字体故障闭环，不把其热门失败写成通过。
随后按冻结manifest核十项base与候选摘要，原样复制九项F3变化（含新增projection回归），
与 e88 已独立测试／采样／Native／Web的字体源码字节一致。原F2文件备份及前后摘要在任务
`phase-commits/f3-promotion-receipt.json`，私有QA与通用Inspector WIP均未进入正式源码。
完整diffcheck的53处固定vendor上游空白经独立crate逐字节核对保留；作者改动检查通过。

### 最终候选真实 Native 未确认编辑故障闭环

仅字体QA八测试与新签名Numeric Buffer包完成后，真实PID43467唯一AX长度控件Focus，
Cmd+A→逐字2.9未Enter→Cmd+A，原Input链产生EditStarted；实测selected2.9、stored/candidate2.8，
完整作者身份／cursor0／history0、SceneDraft和焦点门成立。原publicFontAtlas以physical ppem4098
自锁存AtlasCapacity，raster383不变，原Host一次回调撤销Draft与选区、原service继续。
原Session Save为completed/validatedNoChange、PR6/cursor0；正常退出后普通无QA新PID43741
重开同一QA，完整7节点无分页Snapshot保持PR6/doc4/Clean、原marker和length2.8，正常退出。
root独立解析九事件、实际目标EditStarted、全保存／状态／文档并核两个PID已退出，亲看两图。
故障图是保留旧2.9完整frame，未把它当退役buffer回读；Native全文buffer getter未新增，
正常cancel同步buffer的独立输入回归另有8测试证据，不冒称changed-parameter drag或Native迟到Applied注入。
[最终Native字体故障证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-numeric-fault-r1.json)
与[可复现QA来源](evidence/font-memory-f3-2026-10-23/native-font-fault-qa-source-r6.json)已入证据目录，
私有patch只归档、不接入正式应用。普通Editor同PID新十轮继续，旧不完整周期不拼补。

### 最终普通 Editor 同进程十轮

新PID48415明确载入任务QA PR17，从0完成10次正式RunProject；原日志恰10次run.project，
首末真实运行区输入Cycle01 QA／Cycle10 QA，持有运行后主动终止，每次运行区退休。
预启动只读采样器按StopAX确认事件原子文件，在mtime后2.0036–2.0051s采足十组原footprint／RSS，
各组ledger与header一致；暖机第2→10轮117884032→118408320B，净增524288B／0.44474895%，
本批<5%且<20MB。作者状态前后原样PR17/doc13/cursor0/Clean，无新发布不确定性，正常CmdQ退出。
root重算全10原ledger／RSS与AX资格、同Session状态、10次入口和退出，亲看首末运行输入图。
Native字体allocator／owner API仍不可观测，CPU流式owner控制独立解释，不把统计缺失填0。
[最终Native十轮](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-ten-cycles-r1.json)不替代
完整EngineLesson十轮／产品P95／长期泄漏证明。原旧批未完成与原CLI报告保留增长继续原样保留。

空窗15s总量用独立PID46914采得footprint79725696B、当时进程峰值191841408B，RSS119275520B。
其后系统OpenPanel未接入预定QA，窗口显示另一ProjectID；只读观察为PR5/cursor0/fullyPublished，
没有发作者写／Save／Run后正常关闭，0cycles。为避免扩修通用面板，改用明确项目参数的新PID48415，
没有跨PID拼补十轮；空窗与十轮总量分开。当前值不构成F0完整产品对照或可归因下降。

### F4 最终字体范围收尾

最终Native Player使用普通coor二进制1aaf392a…与准确Native PR58包7b074c12…，真实模型／中文、
压缩观察与播放321、正常退出48827→新49894重开0／模型／中文并正常退出完成。暂停AX后224→188
仍变化，稳定暂停未证明；Stop仅正常Quit。工具超时的键盘结果先只读确认再处理，未盲重复或扩修路由。
Player初态稳定15.004s后footprint389940448B／采样时峰值574948576B／RSS76201984B，实际launch+148.929s；
空Editorlaunch+15.005s为79725696B／峰值191841408B／RSS119275520B，两个当前样本分列，
无F0整产品A/B、字体精确归因或所有冲程活跃态断言，不为可选playing样本重开补测。
[最终Native范围](evidence/font-memory-f4-2026-10-23/coordinate-owner-native-player-r1.json)与
[产品总量](evidence/font-memory-f4-2026-10-23/coordinate-owner-product-totals-r1.json)已由root逐项核原日志／SHA／图像。

最后一次Web live DPR补观测仅遇能力文档／标签页会话门，实际切换命令0；原2→1已验，live恢复2未验，
原receipt／同图SHA与原因未知的勘误保留。当前Native Light、真实IME、Native跨屏DPR与产品P95／听觉均不补造。
[最终Web证据](evidence/font-memory-f4-2026-10-23/coordinate-owner-web-runtime-r1.json)不把工具限制写成字体故障。

F0/F1/F2/F3已阶段提交，F4只归档本轮平台范围与未关闭项；当前结论统一见本页首链接，
不将全部历史尝试视为通过。已确认验收PID／采样器／自有服务器退出，root临时caffeinate已知PID也不在，
未改持久设置或终止其它应用。通用Inspector／窗口／OpenPanel／暂停观察和既有Plot断言只记录后续，
正式字体源码仍为字节一致的e88候选。
