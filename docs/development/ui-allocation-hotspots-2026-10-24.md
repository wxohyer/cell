# 隐藏结构增长的 UI 分配来源诊断

本轮继续[读取侧规模对照](read-amplification-acceptance-2026-10-24.md)，定位正常 UI 刷新中
随隐藏节点增长的 Rust 分配请求。范围为 Inspector、层级树、预览的集合投影与扩容；先取得
阶段账本与实际分配栈，再给出最小优化方案。本轮不实施查询、缓存、容量或作者行为优化。

当前状态：诊断源码通过独立审查，分配器回归及 Native/Web feature-on 检查已通过。Native
正式阶段 4 runs / 400 样本已通过汇总和独立审计，状态为 `NATIVE_PHASE_DATA_READY`。
16 组正式运行、1,600 样本和 4 组 global-only 校准、400 样本已完成，独立审计状态为
`ALL_DATA_READY`，数值／参数／证据门 errors 0、warnings 0。Native 与 Web 的阶段增长
及真实 allocating-site 栈分开记录。本轮只交付诊断、数据和最小方案，没有实施性能优化。

## Native 阶段结果

每档两轮、每轮 100 个正式样本，表中为 200 样本均值；单位为每条作者 Command 窗口的
Rust 请求流量 B。增量为 mean(1024)−mean(32)，各原始字段用整数／Fraction 闭合。
不使用组件 median 之和，也不将阶段次数归一后冒充一次 traversal 的成本。

| Exclusive 阶段 | 32 节点均值 B | 1024 节点均值 B | 带符号均值增量 B |
| --- | ---: | ---: | ---: |
| PreviewDocumentSync | 155,473.65 | 1,745,787.70 | +1,590,314.05 |
| HierarchyRoots | 37,242.54 | 1,172,911.67 | +1,135,669.14 |
| HierarchyReconcile | 25,767.17 | 726,849.62 | +701,082.45 |
| HierarchyKeys | 5,844.52 | 191,453.36 | +185,608.84 |
| InspectorFieldPrepare | 135,663.00 | 135,663.00 | 0.00 |
| InspectorRefresh | 1,912,819.87 | 1,908,120.17 | −4,699.70 |
| 其余 exclusive 合计 | 4,879,759.59 | 4,823,509.06 | −56,250.53 |
| **Process 总账** | **7,152,570.33** | **10,704,294.58** | **+3,551,724.25** |

两轮 process 增量分别为 3,682,164.31／3,421,284.19 B；Preview、roots、reconcile、keys
在两轮均为主要正向项。四阶段 pooled 正向增量合计 3,612,674.48 B，占净增量 101.72%；
其余项包括正常未分类／UI 工作的带符号抵消，合计 −60,950.23 B。超过 100% 是净值抵消，
没有钳制负项或剔除慢样本。显示保留两位小数，精确有理数见产物根
`root-analysis/native-phases-exact.json`，输入来自正式 `phases-formal-r3/accepted-plan.json`。

InspectorRefresh 的绝对请求流量较大，但本轮两档几乎相同，第一轮增量 +18,798.78 B、
第二轮 −28,198.17 B；FieldPrepare 完全相同。当前证据支持把隐藏节点增长的优化优先级
放在预览映射和层级树，而不把 Inspector 的高基线或采样栈数误当成增长主因。正常 UI
frame／guard 次数可变，以上是每条作者操作窗口的实际工作，不宣称单次函数调用成本。

独立审计 `data-review-native-r3.md`／`data-review-native-r3-numeric.json` 为 errors 0／warnings 0：
400 个正式 CID 唯一，每 run 124 次接受与 dispatch，19 个原始字段逐条 exclusive 闭合；
完整 Config、mode/seed/p/selected、当前 signed image SHA/UUID、初末完整 Inspector 值／
可见集、焦点三时点、8 张系统截图的原 status 时界与 PID 均通过。phase 8/5 多数窗口
进入 2 次、少数 3 次；phase 6/7 多数 6 次、少数 9 次，不能将这些 guard entry 当成
相同含义的一次 traversal。第一次 N32 因 CUA 观察时界未完整记录而保守排除，接受完整
fresh `native-phases-r1-B-n32-retry1`；所有原尝试、排除记录和正常退出证据保留。

## Web 阶段结果

同样每档两轮×100，使用 Web 内部的 200 样本均值，单位及带符号闭合方法与 Native
一致。官方汇总、主代理 Fraction 复算和独立完整数据审计均已通过。

| Exclusive 阶段 | 32 节点均值 B | 1024 节点均值 B | 带符号均值增量 B |
| --- | ---: | ---: | ---: |
| PreviewDocumentSync | 92,992.00 | 1,585,276.00 | +1,492,284.00 |
| HierarchyRoots | 22,562.00 | 712,994.00 | +690,432.00 |
| HierarchyReconcile | 22,668.00 | 648,796.00 | +626,128.00 |
| HierarchyKeys | 4,248.00 | 138,344.00 | +134,096.00 |
| InspectorFieldPrepare | 80,127.00 | 80,127.00 | 0.00 |
| InspectorRefresh | 1,109,394.00 | 1,109,394.00 | 0.00 |
| 其余 exclusive 合计 | 4,275,716.61 | 4,274,839.14 | −877.47 |
| **Process 总账** | **5,607,707.61** | **8,549,770.14** | **+2,942,062.54** |

两轮增量分别为 2,944,794.70／2,939,330.37 B。Preview、roots、reconcile、keys 的
pooled 增量分别占净增量 50.7224%、23.4676%、21.2819%、4.5579%；其余带符号项
为 −0.0298%。Inspector 的两个阶段在 Web 两档下均完全相同。数据与 Native 指向相同
四组增长来源，但不能比较两平台绝对字节数来判断速度或物理内存。

精确输入及派生为产物根 `phases-formal-r3/accepted-plan.json`、`phases-formal-r3/summary-all.json` 和
`root-analysis/all-phases-exact.json`。Native 与 Web 逐阶段含义都是同步执行范围，
PreviewDocumentSync 包含文档 receipt 后的 arrange/runtime index/geometry 工作，不能
把整个阶段份额独占归给某一行 map collect。

独立结果为产物根 `data-review-web-r3.md`／`data-review-web-r3-numeric.json`：Web phase／
stack 分别 DATA_READY，16 个正式 run 的 1,600 个 CID 唯一，另 400 个控制 CID 完全不重。
12 个 Web 选样窗口保留 2,527 条实际 JS/Wasm 栈，全部预算、epoch／slot／correlation／
概率／module URL／零 loss 门通过；正式 stack 分位始终 null。实际 served Wasm 的 SHA
及其与 control 的全部 non-custom 编码节已再次独立核对，8 个 Web origin 的原 index
字节／SHA／namespace、初末值／焦点／截图时界均通过。保留来源行、内联、缺名与抽样
独立性限制，不将函数名或采样数量扩大成更强结论。

## 候选与比较边界

当前构建基线为 `d613062158f9dfc97f49e78866dc3b43f55a6a11`，其中包含 `3d686c6e`
的合并修复及本轮默认关闭的探针。与前轮 `e7124484` 的缓存行为不同；本轮只在当前同一
候选内比较规模，不将跨提交、跨仪器的绝对值差解释成性能收益。
R2 另外包含工作树中仅诊断 Setup 首帧等待的增量；其 UI driver SHA-256 为
`cb2387b22817669c880ca1049e83adac52572c31db07117638c7f4f55e852526`，不能仅凭
相同 HEAD 推断候选源码相同。R3 还调整诊断栈预算，其 allocation diagnostics 模块 SHA 为
`4e38f278f4e9e70ee105edc64eef7d8ec825446aada13f42d2d393792c695d2a`；P1 完整闭包冻结标签为
`ui-alloc-hotspots-source-freeze-20261024-r3`，其余六个关键审查源 SHA 不变。

每个平台分别运行 32/1024 节点、正反顺序两轮，每条件 100 次正式 UI 修改、20 次预热，
延续 25 次短 capture、正常 Recovery/AutoSave、保存后预热和真实前台焦点约束。可见三节点、
Inspector 值、窗口/viewport/DPR、pan/zoom 与折叠状态保持相同。隐藏叶文本为空；结果不
覆盖隐藏长文本、复杂组件或所有大文档。阶段与采栈使用独立运行；不把 stack-on 延迟作为
无观察器产品 P95，也不据 Native/Web 的绝对值判断平台优劣。

所有本机产物位于 `/Volumes/App/codex/cell-ui-allocation-hotspots-2026-10-24`；前轮
`/Volumes/App/codex/cell-read-amplification-2026-10-24` 保留，不覆盖原始报告与应用包。

## Web 构建与真实栈资格

Rust release 已通过。最初的 Binaryen 123 保名步骤被残留 DWARF compile-unit 格式拒绝；
原命令、失败与输入保留。最终只在生成物目录通过 adapter 删除精确 wasm-bindgen 输入的
custom `.debug_*`，name、其它保留 custom 及所有 non-custom section 编码字节均逐节校验
不变；继续调用原 Binaryen、原 `-Oz`。named `--debuginfo` 与 control 使用同一份剥离后的
输入，最终所有 non-custom section 编码字节完全相同，保留 48,393 个函数名。
生产 HTML、Rust、Cargo 和算法均没有为此修改，不宣称 DWARF／源码行精度。

实际 served Wasm SHA-256 为
`f52cdb01287c3e41081a23b6f9bfe2646c7c07909fa70cc8dad2454b6eda2001`；完整证明位于
`candidate-r3-web-retry5-names-only/web-name-proof/section-identity-proof.json`。

首个正式 Web N32 栈报告实际 seed 为 `20261026`，原报告 SHA 为
`32e790d5082be0e6c440c8a39cb1af3a66c1bbcf83ee8b750322a8e4a92d3967`，module URL 为
`http://127.0.0.1:18710/cell_editor-110b26c748941734_bg.wasm`。三窗口共 595 张 ticket
（195/199/201），无截断、丢弃、inflight、ticket/JS correlation 错误；真实 Error.stack
跨越 JS capture/import 与 Wasm allocator/caller。18,180 个匹配该 module 的 index/offset
均落入精确 code body，其中 17,846 帧有函数名、334 帧缺名而明确 unresolved，其余 JS
帧及头行保留。最大 78 条 at 帧（最多 74 个 Wasm 帧）、19,077 个 UTF-16 code units。

已观察到 Inspector 的 attribute definitions、registry 构造、field projection 与 rows sync；
phase 8 有 `apply_property_receipt → arrange → update_inner`。此 N32 样本尚未直接出现
typed geometry-map collect 帧；phase 5/6/7 也未被该稀疏采样选中，不代表成本为零。
来源为 `analysis/web-r3-n32-all-wasm-names-symbolized.json` 与对应薄摘要，Native typed
collect 仅作互证，不升级成 Web 该分支已直接验证。

正式 Web N1024 已另用计划 seed `20261026` 完成解析，actual module URL 为 origin
`18735` 下同一 exact Wasm。682 张 ticket 无截断／身份／JS correlation 错误；20,278 个
匹配 module 的 index/offset 全部落实际 code body，19,937 帧有函数名、341 帧缺名而
保留 unresolved；最多 81 条 at 帧（77 个 Wasm）、19,695 UTF-16 units。

这次直接观察到 `String::clone → hierarchy_keys::collect` 的 43 B 请求（6 张 observed
小请求票，p=1/2048），以及 `roots::build`、`same_roots + Debug::fmt` 同栈。
phase 8 实际出现 `apply_property_receipt → arrange → update_inner` 与
`WidgetTreeIndex::build`；Web typed geometry／DisplayContext `from_iter` 名称仍未单独
暴露，不将 Native 的具体类型栈冒充 Web 直接分支证据。后续预览方案同时保留运行索引
职责和该精度边界。源为 `analysis/web-formal-r3-n1024-all-wasm-names-symbolized.json`
及对应薄摘要；所有 observed ticket 数量仍不代表 exact 流量比例。

首个 Web phase N32 尝试完成 100 条局部样本后，可见 proof 发现 zoom 从 100% 漂至
31.3%，整次被拒绝。controller 已知动作只有初始标题位置点击、phase 字符串轮询与窗外
截图，具体漂移来源未定位；不把它归因于某个 actor，也不放宽可见门。原 partial report
及实际 post-failure PNG 保留，接受 fresh origin 的完整 retry1。所有正式 run 的初末
Inspector 值、可见几何及缩放须重新相等，不能拼接旧样本。

## 账本与栈的口径

`cell_editor/allocation-diagnostics` 为非默认 feature，依赖原读取侧 QA 驱动及
`cell_perf/allocation-diagnostics`。Native 通过 `CELL_UI_ALLOCATION_MODE=phases|stacks`，
Web 通过 `allocation_mode` query 显式开启。旧 Config wire 不增加作者字段。

`phases` 模式在原 Rust GlobalAlloc bookkeeping 点对每次事件记账。每事件只进入一个
leaf-exclusive bucket；16 个 bucket 对每个原始计数字段的和必须等于同窗 process 总账。
inclusive 对相同祖先编号去重，不能相加。事件在当前执行线程的同步词法范围归因；guard
不能跨 await，未标注 worker 与后端工作归 unclassified，不推断其 Command 所有权。

| ID | 应用阶段 | 实际覆盖范围 |
| ---: | --- | --- |
| 0 | other_process_unclassified | 未标注线程、后端及其它未覆盖工作 |
| 1 | UiUpdate_other | 外层 UI update 中未被子阶段覆盖的同步工作 |
| 2 | ProcessFrame_other | process_frame 中未被子阶段覆盖的同步工作，含后续预览候选 |
| 3 | InspectorFieldPrepare | 原 Inspector 字段提交与准备 |
| 4 | InspectorRefresh | UI Inspector rows/context 同步，不包含 Blueprint Inspector |
| 5 | HierarchyRoots | UI 层级 roots 投影 |
| 6 | HierarchyKeys | 层级 key 与 paste-target 集合准备 |
| 7 | HierarchyReconcile | 共享 Hierarchy 的比较、选择及必要安装 |
| 8 | PreviewDocumentSync | EditorDocuments 中 UI document 的 receipt/full 分支 |
| 9 | ReceiptProjection | 正常已接受回执/字段 patch 投影 |
| 10 | ObserverRust | 显式标记 UiObservations 和采栈回调内重入的 Rust 分配 |
| 11 | HierarchyRefresh_other | 层级同步内未被上述子阶段覆盖的工作 |

释放按执行 free 的阶段归类；不能从阶段 alloc−free 得出该阶段拥有的 live/peak。原 process
requested-live/peak 继续单列。请求流量为 alloc 请求字节 + alloc_zeroed 请求字节 + realloc
新大小请求字节，包含多次扩容请求，不等于净存活、物理 heap、RSS、JS heap 或 GPU 内存。
增长贡献使用等样本数的原始和或均值差，保留带符号项，不能把各阶段 median 相加闭合。

固定 TLS/数值结构不在计账锁内分配、记录日志或符号化。已有 Core recorder 部分开销仍在
执行阶段内，不能宣称所有 observer 都被剔除；计量不会减去猜测的观察器开销。溢出、乱序、
TLS 不可用、未完成回调及丢栈均显式令对应 complete 为 false，保留原始无效尝试。

`stacks` 模式仅在正式索引 0/49/99 开启真实采栈；其它样本继续记录 exact 阶段账本。
小成功 alloc/zeroed/realloc 使用固定 seed 的 hash-Bernoulli 1/2048，大于等于 4096 B 的
成功请求使用 p=1。R3 每窗口最多 1024 票、每票最多 128 帧；两轮 seed 不同且保留在 plan/report。
当前 seed 与 eligible ordinal 的混合会令相邻 seed 的确定性选点近似平移；两轮不能称为
统计独立的随机重复。本轮小请求栈只佐证真实 caller，不从频率推置信区间或分配比例；
exact phase 账本和 large p=1 口径不受此限制影响。
失败请求仍进入 exact 账，不进入采样分母；free 不采栈。每层分母、selected、cap drop、
collector drop、truncated、reentrant 与 endpoint inflight 都要核对。概率不能补偿有界槽丢失，
栈数不能直接当成精确分配占比。

Native 在锁外调用固定 buffer 的 `libc::backtrace`，窗外按实际 `dladdr(self Rust fn)` 的
image path/load address，结合精确 Mach-O SHA/UUID 用 atos 和 llvm-cxxfilt 离线解析。
当前路线只保证函数级来源；无 DWARF 时不宣称准确源码行或完整内联链。范围外 PC 保留
unresolved；直接 C/unwinder 分配不在 Rust 总账中。

Web 在真实 Wasm 分配点同步调用 primitive-only JS import，JS bounded ring 保留
`Error.stack`，窗外才回传字符串。保留原 Wasm frame/index/offset，绑定精确实际执行
Wasm 的 name 信息解析；不以人为阶段树替代实际调用栈。保名步骤须证明所有非 custom
section 字节相同。JS Error/string 及 transient 内存不在 Rust 总账内，截断上限不等于
JS 临时分配上限。R3 保留文本上限为每票 65,536 个 UTF-16 code units（String.length/slice
的单位，不冒充精确字节），不是 JS heap 上限。Native/Web 后端都先执行真实路径预热与 known-site smoke。

端点立即冻结原 wall 与 exact 账；晚到栈在窗外排空，ticket epoch/correlation 必须对应
原 snapshot。endpoint 有 inflight 的样本仍为无效，不能事后回填成完整；等待有独立 30 s
watchdog，不延长原 wall，也不重发作者 Command。collector panic 在 GlobalAlloc 边界
前中止，受控子进程回归验证该安全合同。

## 实验前候选调用路径

下表保留最初的源码定位问题，实际结论以上述两平台阶段数据及正式栈为准。

| 区域 | 当前源码调用与集合 | 需要实际数据回答的问题 |
| --- | --- | --- |
| Inspector | `frontend/ui/src/inspector_rows.rs::sync` 在 presentation 命中判断前构造 snapshot；`inspector_schema::project_inspector_fields_with_registry` 投影选中节点字段 | 同选一节点时分配是否随 N 增长，还是固定字段成本；`parent_of` 全树扫描本身只说明 CPU 候选 |
| 层级 roots | `frontend/ui/src/hierarchy.rs::roots` 递归构造完整 TreeNode，包括折叠/隐藏后代的 label/key/children | 每次文本修改是否重复生成全树；线性增长是否主要来自字符串和 Vec |
| 层级 keys | `app/cell_editor/src/ui/hierarchy.rs::hierarchy_keys` 复制 key 并建立 BTreeSet | 集合项数、请求数与扩容量是否对应隐藏节点增长 |
| 层级 reconcile | `frontend/shared/src/hierarchy_tree.rs::same_roots` 比较时 `format!("{:?}", icon)`；变更时才 clone roots/stable_ids/set_roots | 实际是 debug-format 比较成本还是重新安装；不能假定折叠树等于没有投影 |
| 预览 | `author_preview::apply_property_receipt` 与 `update_inner`；后者条件性构造 display BTreeMap 和 PreviewNodeGeometry | 当前合并候选已有几何复用，哪些真实操作仍触发全节点投影，或主要增长落在其它执行阶段 |

`PreviewDocumentSync` 仅包围 document 接入，不覆盖后续 render/update 中所有 Preview 工作；
若增长落在外层 remainder，要先用真实栈确认，再决定是否有必要加更窄观测点，不能把它
直接命名为 Preview 成本。当前没有为此新增 frontend 依赖边。

## 资格验证与保留尝试

已完成的源码与编译门：

- 独立源码审查 `SOURCE REVIEW READY`；记录为产物根 `code-review-r1.md`，列出最终 SHA。
- perf `allocation_diagnostics`、`allocation_collector_abort` integration 各 1 passed。
- App Native feature-on all-targets、wasm32 feature-on bins、默认生产 feature-off lib check
  均 exit 0；全部使用锁定工具链及 `--locked`，未更新 Cargo.lock。
- 旧 R3 Wasm 的保名路线试验：48,052 个函数名，全部非 custom section 字节 SHA 相同；
  只证明符号路线可行，不能替代本候选真实 allocating-site 栈。

本轮分别完成的运行门包括：当前精确应用包与 Wasm 构建、真实栈和符号资格、observer 校准、每事件
阶段闭合、800 次阶段样本、独立 stack 样本、正常作者历史/维护/保存、初末真实图片与可见值。
编译或测试通过不替代实际运行，图片文件存在不替代像素审查。

Native `candidate-r1` 已构建、装配并签名，实际签名后 image SHA-256 为
`a691434b00f4a2fbd0bda3e16ec0d6ce2f185554cdc23e2a920802665dbf8a4e`，arm64 UUID 为
`3E7C369A-716D-31AF-83CC-3C0A170728BC`。首个 `native-stacks-r1-B-n32` 在真实 focus
观察后因 `actual host GPU frame DPR not observed` 资格失败，0 个正式样本、0 个 visible
proof；原报告位于产物根 `stacks-r1/native/native-stacks-r1-B-n32/report.json`，保留并排除。
这是启动资格失败，不能当成有效栈或阶段数据；DPR 必须来自实际 `encode_gpu_frame` 回调，
不能从显示器推算默认值放行。

原进程已正常 Quit、exit 0；窗外 2 s 线程 sample 的主线程 1271/1272 观察位于正常
NSRunLoop/mach_msg 等待，没有证明 `visible_proof` 或 Mutex 阻塞。最后一个 status 不包含
完整 driver stage，不能仅凭停留的 status 推断死锁。

为区分首帧尚未就绪与持续不可用，R2 仅修改非默认读取侧诊断的 Setup 资格：真实前台 focus 成立后，等待
首个实际 Host GPU frame 写入 DPR，再进入原 visible proof；发布 `awaiting_first_gpu_frame`
窗外状态，从首次等待起 30 s 超时。没有默认 DPR、合成 frame 或作者修改，失焦也不重置
这个 watchdog。该变更需要新候选及源 SHA，不能继续以 R1 的二进制身份登记新数据。
窄修已独立审查通过；它只使资格等待有界，不证明首帧缺失的产品原因已修复。

R2 `stacks-r2/native/native-stacks-r1-B-n32/report.json` 已实际通过首帧/焦点与可见状态门，
完成 100 次正式编辑；主代理已查看首末系统截图，visible-label/READ-A00、hidden-content
折叠、100% 缩放、800×600 画布及 Inspector 值一致。原始报告 SHA-256 为
`bc778f210960bbeceeb5599624d5322ffe19405b16ddf356a7ebbe9865d61e0a`。
100 条 exact phase 对每个原始字段均闭合，阶段及 allocator accounting 都完整。

然而三个采栈窗口 0/49/99 分别保留 212/216/218 条真实栈，达到 64 帧上限的条数分别为
18/18/19；cap drop、collector drop、endpoint inflight 均为 0。完整性门因此正确令
`report.complete=false`，这次运行保留为 **截断 pilot**，不纳入正式 stack 矩阵，也不用
其 stack-on wall 充当阶段模式或产品延迟。独立复核为产物根
`root-analysis/native-r2-pilot-audit.json`。R3 将诊断帧预算提高至 128、Web 保留文本上限提高
至上述 65,536 UTF-16 units；所有丢失/截断门继续生效，不能据此预先宣称新预算一定足够。

在 QA 明确无计时窗口的空档，旧 R2 pilot 已做有界部分符号化：绑定实际 signed image
`ef751881e144b0cc3cdaa6fc9d7d5dedb931a7bf90411dc233d6643008b2f13b`、UUID
`AD51F2CE-CCBB-3F88-9AFF-86CED8A432BE` 和实际 load base `0x100298000`，只解析精确
Mach-O instruction sections 内 64 个唯一 PC。646 张 ticket 中保留 55 条截断；466 个
self-image 唯一 PC 中另有 402 个因本次离线预算未解析。

实际符号已出现 `ui_editor_frontend::hierarchy::roots::build/roots`，以及 Inspector 的
`attribute_definitions`、`project_inspector_fields_with_registry`、`state_inspector_fields`、
`UiInspectorRows::sync` 等，证明真实分配现场的函数级解析链可用。输出为产物根
`analysis/native-r2-invalid-pilot-max64-symbolized.json`，显式标记 `invalid_pilot_partial`。
这不是完整来源矩阵；采样栈数不能当成 exact 字节份额，未解析出 Preview geometry 不能
作为排除 Preview 的证据。增长归因仍须 R3 阶段规模对照及完整栈验证。

R3 N1024 qualification run 已实际完成 100 条有效样本，三个窗口分别保留 251/255/257
张票，最大真实栈深 88，无 truncated/cap drop/collector drop/inflight。其 signed image
SHA 为 `d8d585883f4b9cd5bc209fa120fbef3bd38579471076d76e034f01ef64a5355d`，UUID 为
`A42DA1BB-F3D1-3347-B42E-CCB1CF61DF7B`。763 张票的身份均匹配，558 个自身 image
唯一 code PC 全部完成离线函数级解析，外部 image/non-code 帧仍明确 unresolved。

| 实际阶段 | 真实 allocating-site 函数证据 | 当前可确认范围 |
| --- | --- | --- |
| 5 HierarchyRoots | `hierarchy::roots::build`，`Vec<TreeNode>::from_iter`；观察到 237,568 B realloc 请求 | 全树投影中的 TreeNode Vec 扩容确实发生 |
| 7 HierarchyReconcile | `same_roots` 与 `TreeNodeIcon as Debug::fmt`、`String::write_str` 同栈 | 图标 Debug 字符串比较确实产生 alloc/realloc |
| 8 PreviewDocumentSync | `BTreeMap<Uuid, DisplayContext>::from_iter`，`Vec<(UiNodeId, PreviewNodeGeometry)>::from_iter`，对应 BTreeMap 构造及 driftsort | 已定位到 display/geometry 集合构造，超出仅有 `update_inner` 的模糊范围；不需要为这一点追加 frontend 探针 |
| 3/4 及部分 2 | Inspector registry/FactoryRegistration 的 HashMap reserve/rehash、FieldSpec Vec clone/extend、字段行 BTreeMap collect/sort、snapshot/begin_action_batch | Inspector 的实际分配来源已见；是否随 N 增长仍需 exact 阶段差值 |

完整自身 image 解析结果为产物根
`analysis/native-r3-n1024-all-self-image-symbolized.json`，薄摘要为
`analysis/native-r3-n1024-symbolized-hotspot-summary.json`。阶段 6 在这三个窗口没有被采到
ticket，不代表 keys 集合成本为零。上表请求大小是个别实际事件，不是阶段均值或贡献比例。

这次运行 actual seed 为 `20261025`，与原计划 entry 的 `20261026` 不同，因此只接纳为
qualification/符号来源证据，**排除正式 stack 矩阵**。原报告、初次派生 plan、
`stacks-r3/qualification-exclusion.json` 与参数偏差均保留；不能通过回填 plan 把参数偏差
改称原计划合格。正式 `stacks-formal-r3` 和 `phases-formal-r3` 使用新独立计划，逐 entry
显式传参并核对，Native/Web 各自按正反两轮完成。

随后正式 Native N1024 已按计划 seed `20261026` 单独符号化，记录在
`analysis/native-formal-r3-n1024-all-self-image-symbolized.json` 及薄摘要。它独立绑定
正式报告与本进程 load base `0x100ac4000`，不是复用 qualification 的地址；559 个
self-image 唯一 PC 全部解析，760 张票无截断／身份错误，最长实际栈 90 帧。正式栈
重现上述 roots Vec、same_roots Debug、typed DisplayContext／PreviewNodeGeometry collect
和 Inspector registry／FieldSpec 构造。phase 0 还见正常宿主的 MacAccessibility
publish／NodeMapping，与 Agent 主动 AX 快照不同；系统／其它 image 帧继续 unresolved。

## 观察器校准

四组 global-only 使用同一 R3 Native image／Wasm、相同驱动和可见条件，各 100 个样本；
runtime allocation mode／采栈参数缺失，report 及 sample diagnostics 字段均确实缺失。
它仍有原 GlobalAlloc／Core／GUI 诊断，不是无观察器的生产程序。每档 phases 使用正式
两轮 200 个样本；所有维护交叠与慢点保留。

| 平台／节点 | global-only 请求流量均值 B | phases 请求流量均值 B | global-only P95 ms | phases P95 ms |
| --- | ---: | ---: | ---: | ---: |
| Native 32 | 7,386,991.81 | 7,152,570.33 | 36.481 | 16.995 |
| Native 1024 | 10,819,864.87 | 10,704,294.58 | 17.205 | 18.775 |
| Web 32 | 5,634,360.97 | 5,607,707.61 | 12.160 | 16.115 |
| Web 1024 | 8,529,214.30 | 8,549,770.14 | 16.095 | 22.370 |

global-only 的 32→1024 请求流量差仍为 Native 3,432,873.06 B、Web 2,894,853.33 B，
支持两种观测设置下都存在规模相关请求增长。阶段 bookkeeping 的空窗／作用域回归不产生
Rust 分配；现有 Core／GUI observer 仍包含，实际 UI 帧和背景调度也会改变窗口内总量，
不能把两种设置的总量差全归为 observer 自身分配。

本轮 Web phases 的描述性时延明显高于 global-only，阶段记录的 wall 扰动需要单列，
不能视作零成本。
Native 32 global-only 有 P95 36.481 ms／max 38.22 ms 的有效慢尾及 12 个维护标记，
保持原样，不以 phases 较低的 P95 宣称负开销或优化收益。校准每档仅一轮、执行次序非
随机，不能从差值估计固定纯开销；不从阶段计数／时延中减掉校准值。stack 模式始终
不发布 P50/P95。这些数据均不能代替无观察器产品时延或 GPU 呈现时间。

原始入口为 `observer-controls-r3/plan.json`／`observer-controls-r3/summary-all.json`、
`controls-evidence-index.json`、`observer-calibration.json`；主代理另派生
`root-analysis/observer-calibration-exact.json`。正式和控制合计 20 run／2,000 样本，
QA 均通过每 run 124 次唯一 accept/dispatch、实际值／可见状态／焦点／环境与保存维护门。
最终独立控制审计已通过，见 `observer-calibration-independent-r3.json`；此表只作描述性
校准，不能替代无观察器产品性能测试。

## 验证与交付范围

| 门禁 | 实际结果 |
| --- | --- |
| 源码安全／计账审查 | R3 SOURCE REVIEW READY；当前冻结绑定 HEAD 加两项精确工作树 SHA，review 记录与最终 source identity 复核一致 |
| 分配器回归 | `allocation_diagnostics`、`allocation_collector_abort` 各 1 passed；最终 `allocation_observation` 在 diagnostics feature 下再补 1 passed，验证 forwarding、lifetime 与空观察器兼容 |
| 编译 | Native feature-on all-targets、Wasm feature-on bins、default-off lib check exit 0；R3 Native 实际 release／签名包和 Web release／保名产物构建通过，均使用锁定工具链与 `--locked` |
| 格式／文档／静态闭包 | `cargo fmt --all -- --check`、check_docs（910 Markdown）、format baseline（100 families／99 headers）、P1 完整 source closure、diff check 均通过；完整 format self-test 及 7 项 policy 回归已通过且 checker 此后未变 |
| Native 实际运行 | phases 4＋stacks 4 正式 run／800 样本；global-only 2 run／200 样本；正常维护／保存／ACK 和退出证据保留 |
| Web 实际运行 | phases 4＋stacks 4 正式 run／800 样本；global-only 2 run／200 样本；每个 fresh origin 0 DB→单项目 index 与 namespace／原始字节对应，最后回 blank 并关闭专用 Chrome |
| 视觉 | 每 run 都有初末真实窗口／页面 PNG，时界绑定对应 proof；主代理实际查看 Native/Web 32／1024 代表正式图，READ-A00、选中 Label、折叠 hidden-content、Inspector 值、100% 缩放及固定画布匹配。状态栏、hover、Undo enable 和 OS 按钮变化不称为像素完全相同 |
| 运行清理 | owned Native PID、专用 Chrome、HTTP server／端口和环境 watcher 均已退出，`cleanup-verification.json` 已核不存在 |

总入口为产物根 `qa-final.md`、`formal-evidence-index.json`、`controls-evidence-index.json`、
`final-source-identity-check.json`。Native 独立阶段／stack 审计见
`data-review-native-r3.md`、`data-review-native-stacks-r3.md`；Web／全量／控制最终审计见
`data-review-web-r3.md`、`observer-calibration-independent-r3.json`，均已 READY。
本轮没有新增作者操作、作品格式、依赖边或输入旁路，现有 GUI／Project Command 路径
保持原样；不将本次诊断扩大成全部 CLI／跨平台功能验收。

这些结果只覆盖单 UI、当前合法容量内的 32／1024 节点、空隐藏叶文本及单一选中 Label。
没有测隐藏长文本、多个复杂资产或所有组件；Rust 请求流量不覆盖 JS heap、FFI、GPU 或
allocator usable size。CPU UI endpoint 不等于屏幕呈现时间，函数名不等于源码行。

## 最小优化方案

后续前两项的实施与同条件验收记录见
[层级树临时分配优化](hierarchy-allocation-optimizations-2026-10-25.md)。本页保留诊断时点的证据与方案。

本节仅提出后续实现范围，本轮没有修改投影算法、缓存、Query、作者容量或写入路径。
第一版建议只做两个可独立测试、提交和回退的小改动：

| 顺序 | 正式入口 | 最小修改 | 数据依据与边界 |
| --- | --- | --- | --- |
| 1 | `frontend/ui/src/hierarchy.rs::roots::build` | 用当前节点已知的 `children.len()` 预留子 TreeNode Vec，然后保留原过滤／递归语义逐个 push | 直接针对实际 `Vec<TreeNode>::from_iter` 多轮扩容；Native roots 增量约 1.136 MB、Web 0.690 MB。预留已验证文档的上界，不提高容量，继续保留深度、缺失 link 等原防御行为 |
| 2 | `frontend/shared/src/hierarchy_tree.rs::same_roots` | 对 None、IconRef、Glyph 使用借用值比较，移除当前 UI 常用图标路径的 Debug 临时字符串；SVG/SvgStroke 保留原比较语义或另行证明等价 | 正式 Native/Web 栈均见 same_roots 与 Debug::fmt。对应 reconcile 阶段增量约 0.701／0.626 MB，但整个阶段还包括选择及必要状态同步，不承诺能全部消除 |

这两项保持完整树投影、context/revision、selection、writable、paste-target 与 drag 退役
规则。复杂度仍为 O(N)，先减少已证实的临时分配，不引入投影缓存或新的作者事实来源。
根据下一版同条件数据再决定是否值得缓存 hierarchy projection；不能直接跳过整条 sync，
因为当前作者 revision 与交互权限仍需更新。

第二版再处理 `frontend/ui/src/author_preview.rs` 的本地构造缓冲：保持原完整几何计算与
发布条件，复用 display lookup／PreviewNodeGeometry 构造所需的临时容量或已有节点存储，
减少 fresh bulk collect、排序临时 Vec 与 map node 的反复申请。现有 display-context scratch
Vec 已经复用，不重复实现这部分。复用缓存只属于 disposable preview，由当前 source/
widget 身份和 generation 校验，完整替换或关闭时释放；失败不发布部分新几何。

预览改动需保留 document revision、geometry/automation leases、可见与隐藏节点的观察语义、
clip/scroll、Grid/Dock 父单元格 content rect、主题／字体／Plot 失效和错误后重建。当前
`apply_property_receipt` 清除 geometry 后 arrange，随后 `update_inner` 构造索引和映射；
简单跳过 layout pass、隐藏节点或 geometry 失效会改变这些规则。Web 真实栈还显示
`WidgetTreeIndex::build`，第一版先保留它的 active/all_paths/duplicates 更新语义，不把
整个 PreviewDocumentSync 的 44.8%／50.7% 都当成某一张 geometry map 可回收的收益。

Inspector 的 registry／schema 重建是高固定成本候选，可另立后续工作；当前两档增量接近
零，不优先为本轮规模增长新增 getter 或缓存。

每个后续小改动先跑相关投影／图标比较回归，再用相同 profile 的 Native/Web 32/1024、
正反两轮正常 UI 操作复验阶段请求流量、次数、临时峰值与完整可见 proof。全树／子节点
顺序、折叠／选择／重命名／增删／撤销重做、图标或主题变化及保存重开应与原行为相等；
预览另验字体／文本导致的父布局变化、Grid/Dock、隐藏切换和 stale source 拒绝。
保持 GUI 与原 Project Command 共享入口、每次确认一个事务，比较 author/history/保存结果。
不预先承诺消除全部阶段增量，也不把分配请求流量下降直接当成 RSS 或产品 P95 改善。
