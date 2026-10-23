# 字体启动内存重构实施记录

用户于 2026-10-22 批准修订后的 [skrifa + harfrust + vello_cpu 设计](../architecture/font-memory-refactor-design.md)
与 [F0–F4 施工方案](font-memory-refactor-plan.md)。主代理整合，编码子代理为 GPT-6.1 Sol high，
独立测试子代理为 GPT-6.1 sol low；每阶段测试、实际运行与文档完成后独立提交。

用户于 2026-10-22 要求“收尾，休息一下”，F1 提交后暂停；2026-10-23 明确要求继续工作，
现恢复 F2 生产接入，继续原已批准的 F2–F4 分阶段验证与提交。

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
| F2 测量分离与生产接入 | 完成，`3f1738db` | EUI921、调用方440、Editor字体5项通过；Native保存重开／发布／Player／已确认作者字体故障保存恢复已验；固定热路径门仍失败 |
| F3 工作集与失败生命周期 | 坐标 owner 原样整合，字体Native退出观察已完成 | 982测试、GPU／wasm／固定CPU40进程／驻留和十轮控制已完成；真实Native未确认编辑故障保存重开与普通Editor十轮完成 |
| F4 完整应用与平台验收 | 待最终候选 | 完整课件与最终Native/Web门独立执行 |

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

## F2 功能交付结论

前述锁屏与运行等待是历史状态，以下为本阶段冻结入口的最终实证。F2 生产接入、
测量不触发 raster、按需 shaping/raster 与调用方失败保护已经完成；严格热门仍失败，
工作集与性能收尾进入 F3，未降低原1.10门，也不声称本提交完成全部字体重构。

F2 Native批已完成并停止，root实际查看全部7张exact-window图，并重核7个截图SHA、
3个签名主程序、新包SHA与真实Saved PR10。正式摘要已保存
[evidence/font-memory-f2-2026-10-23/native-runtime-r1.json](evidence/font-memory-f2-2026-10-23/native-runtime-r1.json)。
Showcase正常关闭重开、Light／中英混合粘贴选择删除替换／公式变更可用；Editor任务副本
经正式属性编辑、Save UI、Clean、CmdQ后重开显示同一新文本。CurrentSaved从QA新PR10
发布2536B包，ContentID为cfb03867…a5a5c，实际Player显示同一作者Label并支持输入／
选区／删除替换。原PR8来源、旧包与三bundle内容未改，所有自有应用正常退出。
这是F2基础Native与作者交付闭环；真实IME、Native DPR迁移、未确认Draft字体故障、启动/输入
P95、音频及完整F4课件仍不算通过，原Command事务次数也未仪器化。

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

本阶段最终源码、格式、依赖和文档检查已核；两项Player Plot Sampling既有失败仍原样报告。
真实IME、Native跨DPR、未确认Draft字体故障、完整产品启动/交互P95与课件资源归因仍未通过，
不得用F2基础Native与浏览器功能验证替代后续门。

冻结F2 Web逐字符公式编辑／Light及DPR2→1→2的原始尺寸记录单独保留在
[Web运行证据](evidence/font-memory-f2-2026-10-23/web-runtime-r1.json)；不把当时Native待解锁写作当前状态。

提交时完整diff空白检查另记录53处固定上游原件空白（read-fonts37／Skrifa16，25文件），
独立核对这些暂存文件均与固定原crate逐字节相同；为保留已测供应商字节不作整库格式化。
排除这两个vendor目录的作者修改diff检查通过，完整原始诊断仍保存于任务phase-commits目录。

## F3 工作集与失败生命周期

已从独立e88候选原样整合九项变化；十项来源摘要及完整base资格均已核对，见
[整合证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-integration-r1.json)。
逻辑LRU的有界sampling projection、来源批次借用与active-scope退休、TTC owner共享、
空variation coordinates无owner及非空保守计费见[EUI字体文档](../../eui/docs/fonts.md)。
没有另建作品状态、通用Widget API或永久第二套字体后端。

## 严格热路径门继续：坐标 owner 候选

用户选择保持原 ≤1.10 门，新增隔离候选的源码 FULL 为
`e88fb1d05ca27124562a1ddf4385f9fe388b74ee74c906604c095b64ea6a03b3`。
它只改变五个已审文件；默认空坐标无 owner，非空为有界只读共享值。
内容 Eq/Hash、完整来源身份、坐标容量口径及缓存退休规则保留，owner 请求块以 checked
运算计入原逻辑／Formula 保守费用；新 owner 统计包含旧 capacity，不重复相加。

当前目标实测 `InstanceKey` 32→16 B、`GlyphKey` 64→48 B、`TextGlyph` 104→88 B。
新增 7 项普通回归及真实 variable ignored 用例的显式执行均通过；完整 EUI 为
982 passed／9 ignored，真实 Metal 字体故障／共享 atlas GPU、wasm tests、
Showcase 48 项与 Editor 字体 5 项调用方通过，Cell Release check 为 0。
主代理重新解析原始结果与所有 gate exit，核对实际测试二进制及十项源码摘要。
见[新候选正确性证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-correctness-r1.json)。

普通原始 CLI 已构建冻结，二进制 SHA 为
`96f2a7706540f7046d62a44ec09ae65b22de222bd791b71601b008acadad3bd8`。
唯一功能 smoke 的 1000 个 rect／UV quads、完整 geometry、配置和诊断与 P1 一致。
随后执行预登记的一批 F0／新候选各 20 个独立进程：

| 本批指标 | 本批 F0 | 坐标 owner 候选 | 原门判定 |
| --- | ---: | ---: | --- |
| 冷准备经验 P95 | 86.591 ms | 9.382 ms | 下降 89.165%，通过 |
| 合并热调用经验 P95 | 10 µs | 10 µs | 比值 1.00，≤1.10 |
| 各进程热 P95 分布的经验 P95 | 11 µs | 11 µs | 比值 1.00，≤1.10 |
| 合并热调用中位数 | 7 µs | 9 µs | 完整分布如实保留，不以 P95 通过掩盖中位数增加 |

主代理从 40 份原报告重算 1200 个 warm 值、40 个 cold／RSS、全部 geometry、
40 个独立 PID 与 AB／BA 顺序，结果一致。80 个进程快照未观察到 compiler command token；
不声称安静机器、独立 600 样本或统计置信界，也不据结果归因全部 CPU 差额。
见[本批固定对照](evidence/font-memory-f3-2026-10-23/coordinate-owner-final-ab-r1.json)。

本批脚本 precheck 错用 `sha256` 读取实际 `isolated_sha256`，原 sources map 为空，
该遗漏与原文件均保留。实际冻结 MAIN 在采样前后摘要一致；采样前完整 11888 文件核验、
主代理十源码核验和采样后同一 frozen inventory 补证一致，没有伪改原 map 或重采。
后续资源采样脚本已改为在任何 fork 前强制正确字段且 count10。

新候选独立资源批也已完成：固定六进程的 18 个驻留采样均有效、自然退出，
60s 文本中位数减目录为 F0 的 185,557,148 B 对新候选的 12,541,964 B，
下降 93.2409%；5／15s 均下降 93.1085%。每后端仅文本 2／目录 1 进程，不报告内存 P95。
原公开 CLI 十周期的 cycle2→10 净增为 1,736,704 B／36.0508%，仍未通过 <5% 门；
同配置流式观察控制为 32,768 B／0.7434%，满足 <5% 且 <20 MB 的观察门。
主代理独立解析 18 份 ledger 与 20 个有效 drop 窗，并逐项比较 101 条含 stats 的记录：
仅 120 处 atlas UUID 不同，按预登记 40 对身份双射后无其他字段差异，完整 geometry／
配置（除输出路径）一致；171 次 stage 构造、91 次 emit、104 条 stdout 一致。
流式控制不覆盖原失败，也不证明 Native／GPU 或 opaque heap 全部释放。
observer 原 summary 继承的“累积报告”caveat 原样保留，另有明确勘误与准确的最终对照。
见[新候选资源证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-resources-r1.json)。
十次 drop 后仍保留 3 个 idle backend face、2 个 shaper/hint owner 与 7 份静态字体来源；
active scopes／leased faces 均为0，这些暖缓存各轮保持不变。没有把所有 owner 或 opaque heap
写成0，详见[实际保留资源](evidence/font-memory-f3-2026-10-23/coordinate-owner-retained-owners-r1.json)。


### 本阶段产品与故障保护

最终普通Native Showcase已实际验中英文、选区替换、数字、公式及正常关闭重开；Light未验，
不能写成全矩阵。见[普通Showcase](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-showcase-r1.json)。
旧候选的已确认作者故障保存／修复重开另保留，不替代最终候选未确认Draft场景。

Inspector有界遍历的Unsupported与普通窗口／选中态问题已按用户要求移到
[后续事项](font-memory-refactor-followups.md)，通用WIP没有合入。
新专用numeric-buffer QA要求真实未Enter选中2.9、stored/candidate仍2.8和真实SceneDraft；
保持原changed-parameter模式与所有作者身份／cursor／history门，仍由原publicFontAtlas自锁存
失败、原Host消费并取消Draft。八项独立回归已通过；可复现源补丁仅为
[证据](evidence/font-memory-f3-2026-10-23/native-font-fault-qa-source-r6.json)，正式应用没有该feature接线。

最终真实numeric-buffer Native故障已完成：未Enter选中2.9、作者／candidate仍2.8，
原公开measure自锁存容量失败且raster不变；原Host取消Draft与选区、焦点和作者状态保持。
原Session Save completed/validatedNoChange PR6/cursor0；普通无QA新进程重开PR6/doc4/Clean、
原Cube length2.8及marker一致，两进程正常退出。主代理核九事件与完整文档，亲看故障／重开两图。
[真实Native故障闭环](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-numeric-fault-r1.json)
不冒称已改变参数preview／完成drag、Native迟到Applied注入或退役后全文buffer回读。

普通新PID48415另以正式RunProject完成十轮，原日志10次入口、首末真实输入图，
原Session前后PR17/doc13/cursor0/Clean。十次主动停止后StopAX+2.0036–2.0051s采足低水位，
第2→10轮117884032→118408320B，净增524288B／0.44474895%，本批<5%且<20MB；正常CmdQ退出。
root逐项重算原10组ledger／RSS／时窗／AX资格与作者状态，亲看首末运行图。
[最终普通Editor十轮](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-ten-cycles-r1.json)
不替代EngineLesson十轮、不可观测的Native字体allocator／owner、长期泄漏或产品P95。
旧不完整周期与原报告保留式CLI失败继续保留，CPU流式控制和实际Native观察各自报告。
空窗／OpenPanel准备0cycle属于另一个已安全关闭的PID，不拼入本十轮。

真实IME、Native跨显示器DPR、完整产品启动／首次交互P95不由本阶段自动测试替代。
完整应用和最终Web运行结果另在F4交付，不用字体隔离收益冒称整个Editor／Player内存下降。
