# 不可见结构增长的读取侧对照验收

本轮落实 [P1 读取侧放大对照](large-document-p1-progress.md#读取侧放大对照建议)：在现行合法容量内，
保持实际可见内容与操作相同，只增加同一 owning UI 的隐藏节点，分别测纯 Command 与正常 UI
刷新。先记录结果，再决定是否需要优化。本轮不调整产品容量，也不实施读取侧优化。

当前观测代码已通过独立源码审查并冻结为 `read-scale-source-freeze-20261024-r3`。Native/Web
各 24 组、各 2,400 个正式样本已完成，全部 48 组、4,800 个唯一 CID 的严格汇总通过，结果
分开报告。两平台都观察到 UI 路径的分配请求随隐藏结构增长，尚未定位具体调用方，也未实施优化。
本轮之后的执行阶段与真实分配栈定位另见[UI 分配来源诊断](ui-allocation-hotspots-2026-10-24.md)，
后续候选包含合并修复，不以跨候选差异解释本报告的性能收益。

## Native 正式结果

每行均为 4 轮×100 个有效样本。分配请求次数为 alloc + alloc_zeroed + realloc；请求流量为
alloc 请求字节 + alloc_zeroed 请求字节 + realloc 新大小请求字节，先逐样本相加后取中位数。
该流量包含反复扩容的请求，不是净 live 或物理内存；不能把分项的中位数直接相加代替逐样本统计。
响应与窗口峰值的 P95 均使用 nearest-rank。

| 路径 | 节点 | 分配请求次数中位数 | 请求流量中位数 B | requested-live 超起点峰值 P95 B | 响应 P95 ms | 维护交叠样本 / 400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7,956 | 578,541 | 193,366 | 0.908208 | 0 |
| A | 256 | 7,980 | 579,597 | 193,630 | 0.664500 | 0 |
| A | 1024 | 7,996 | 580,301 | 193,806 | 0.426791 | 0 |
| B | 32 | 73,880 | 6,514,496.5 | 826,368 | 17.129917 | 46 |
| B | 256 | 81,306 | 7,339,744 | 928,442 | 16.951000 | 50 |
| B | 1024 | 106,143 | 10,098,614 | 1,069,418 | 17.311542 | 55 |

三档 UI canonical 正文分别为 **32,252 / 261,404 / 1,047,068 bytes**，均实际经正式创建、
升级和冷接入，没有放宽容量。2,400 个测量窗内全文请求、实际物化、完整 encode/decode、
layout clone 等计数均为 **0**。每个条件的 400 条修改有 400 次 property prepare、800 次
局部校验。单列的维护与预热记录保留了 **2,304 次全文请求、120 次实际物化与 120 次保存完成**；
热窗为零不代表保存没有全文工作。

从 32 到 1024 节点，A 请求流量只增加约 0.3%；B 请求流量中位数增加约 **55.0%**，请求次数
增加约 **43.7%**。分项中，B 的 alloc + alloc_zeroed 成功请求字节 P50 从 4,922,513 增至
6,774,579 B（约 37.6%），realloc 新大小请求 P50 从 1,593,635 增至 3,324,145 B（约 108.6%）。
这些计数表明正常 UI 链存在隐藏结构规模相关的分配工作；约一帧的响应 P95 没有同步显著上涨，
不能据此把额外分配忽略。A 时延没有随规模上涨，也不应解释成“大文档更快”。

独立审计确认 2,400 个 CID 唯一，逐条 marker、cursor +1、root/lifecycle、allocator
恒等式、work epoch、ACK、B 焦点，以及跨规模/跨轮次可见语义和几何一致。主代理复核了
三档代表的真实窗口图片。通用查询次数仍未安装，B−A 也不能直接用来定位某个查询；本轮
结论是需要进一步定位 UI 链中的分配与扩容来源，本轮保持实现不变。

逐轮响应 P95，顺序为 round 1→4：

| 条件 | 各轮 P95 ms |
| --- | --- |
| A32 | 0.801417 / 0.909917 / 0.918417 / 0.918667 |
| A256 | 0.589875 / 0.677833 / 0.684167 / 0.663500 |
| A1024 | 0.384291 / 0.429375 / 0.414416 / 0.445292 |
| B32 | 16.775125 / 17.218208 / 17.273583 / 16.789875 |
| B256 | 17.049666 / 16.813625 / 16.960000 / 16.820875 |
| B1024 | 17.671250 / 17.045750 / 17.177750 / 17.543541 |

Native 正式输入为生成物根下 `source-r3/accepted-plan.json`、`summary-native.json` 与
`attempt-ledger.json`；独立审计为 `data-review-native-r3.md` / `data-review-native-r3-numeric.json`，
主代理派生统计为 `root-coordination/native-measurements-r3.json`。原 plan 及 hash 仍保留。
R1 B32 的 original 与 retry1 排除，接受的是 `native-r1-B-n32-retry2`；补跑实际发生在原计划
Native attempts 之后，属于明确记录的顺序例外。B256 最后实际截图后观察到的额外 `9` 输入
及物理项目状态保留，不能借 TSM 日志把其时刻说成已证实的报告后；不影响已经结束的采样与截图。

## Web 正式结果

Chrome 每个 run 使用全新 port origin，起始 0 DB、最终项目 index 仅一项且 ID 等于 fixture。
每行同样为 4×100 个有效样本，统计定义与上表相同。Rust profile、Wasm 产物、viewport、
DPR、初始条件与观察器在 Web 内部固定；不据两平台绝对值判断平台速度。

| 路径 | 节点 | 分配请求次数中位数 | 请求流量中位数 B | requested-live 超起点峰值 P95 B | 响应 P95 ms | 维护交叠样本 / 400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 32 | 7,951 | 352,889 | 118,582 | 0.440 | 0 |
| A | 256 | 7,975 | 353,561 | 118,750 | 0.350 | 0 |
| A | 1024 | 7,991 | 354,009 | 118,862 | 0.345 | 0 |
| B | 32 | 81,063 | 5,273,558 | 543,162 | 11.250 | 32 |
| B | 256 | 88,483 | 5,939,114 | 542,650 | 12.200 | 32 |
| B | 1024 | 114,801 | 8,504,886 | 658,944 | 14.940 | 35 |

从 32 到 1024 节点，A 请求流量只增加约 **0.32%**；B 增加约 **61.3%**，请求次数增加约
**41.6%**。B 的响应 P95 从 11.25 增至 14.94 ms，增加约 **32.8%**。热测量窗的全文请求、
实际物化均为 **0**，与 Native 同样不能据此推导读取或分配成本恒定。

逐轮响应 P95，round 1→4：

| 条件 | 各轮 P95 ms |
| --- | --- |
| A32 | 0.450 / 0.425 / 0.430 / 0.450 |
| A256 | 0.325 / 0.345 / 0.360 / 0.355 |
| A1024 | 0.345 / 0.335 / 0.355 / 0.345 |
| B32 | 10.580 / 10.740 / 11.790 / 11.575 |
| B256 | 11.795 / 12.000 / 11.825 / 12.480 |
| B1024 | 15.195 / 14.940 / 14.780 / 14.940 |

跨 run 历史门检出唯一污染项 `web-r3-B-n256`：第一测量批次后的维护期内出现 9 条不属于
该控制脚本动作集的真实 `ui.layout_set`，cursor 47–55，使余下 75 条样本的历史深度恒定多 9；
Inspector 垂直对齐从 Start 变为 Stretch，Label bounds/clip 保持相同。其具体来源未定位，
不能把 9 条 Command 直接说成 9 次物理按键。原 origin 18223、项目、报告和诊断保留并排除，
以 origin 18234 的完整 fresh `web-r3-B-n256-retry1` 替代；没有减 9、Undo、拼接旧样本或
放宽历史比较。补测的历史、初末实际字段值/可见语义、图片时界、环境与 index 均通过，Web
重聚合通过。该补测同样是明确记录的实际执行顺序例外。

Web 输入与总表为 `source-r3/summary-web.json` / `summary-all.json`；逐 run 固定证据索引
为 `source-r3/proof-index.json`，全部唯一 CID 为 `cid-index.json`。旧失败汇总日志
`aggregate-web.raw.log` 与新成功日志 `aggregate-web-retry1.raw.log` 均保留，选择记录位于
`web-attempts-ledger.json` 与总 `attempt-ledger.json`，原始报告未覆写。

最终独立 Web/全量审计为 `data-review-web-r3.md` / `data-review-web-r3-numeric.json`：
48 组的 4,800 个 CID 与 index 逐条匹配，Native 已审报告的 hash 不变；Web 24 组均为
124 次接受（20 预热、4 次保存后预热、100 正式），没有额外布局操作。所有 B 的实际
Inspector value、visible nodes 在初末、跨规模、跨轮次一致；全部 Web origin 的 0 DB→
单项目原 index 字节/base64/SHA/namespace、图片双 phase/时界与环境记录通过。
Web 热窗全文请求/物化为 0；窗外维护/预热另保留 **2,304 次请求、120 次物化、120 次保存完成**。
两平台合计窗外为 **4,608 次请求、240 次物化、240 次保存完成**，不与热窗混算。

## 数据判断

本轮维持了相同作者可见内容与字段，隐藏叶数量为 29 / 253 / 1021（加上固定三节点得到
32 / 256 / 1024）。同平台同路径各档的四轮样本均保留正常维护交叠，P95 不剔慢点。
两平台共同显示：纯 Command 的请求流量近乎恒定，正常 UI 链的分配请求和扩容流量随隐藏
结构增长；Native 响应受约一帧节奏影响而近似平坦，Web 本轮同时出现响应增长。

下一步应先定位 UI 读取、集合投影与扩容的实际调用方，再决定是否缩小查询范围。本轮没有
添加零散 getter 或进行性能优化。实验只覆盖单 UI 中隐藏结构增长与当前三档合法容量；
未测隐藏长文本、复杂 Blueprint/资源增长、通用查询次数、JS/GPU 分配或无观察器产品响应。
UI endpoint 为 CPU 更新完成，不能当作屏幕呈现时间。

## 规模与固定条件

每个项目仅含一份目标 UI，分别为 32、256、1024 个节点。固定 root、可见 Label 与隐藏容器；
其余节点位于 `visible=false` 的隐藏容器中，Hierarchy 折叠该分支。隐藏叶文本为空，名称长度
固定，因此本轮测量节点与结构字节增长，不覆盖隐藏长文本增长。完整初始正文的字节数与 hash
在窗外记录；创建、升级、保存、重新接入均走正式 Project/Provider/Adapter。

同平台各档保持窗口、viewport、DPR、zoom、pan、选中对象的角色、可见节点集合、Inspector
字段、层级展开状态、文本长度与操作序列一致。实际 ID 随正式创建变化，比较时保留身份记录并按
固定角色归一化。初始与最终可见证明及真实截图均在采样窗外采集；不能仅凭 `visible=false`
声明可见内容相同。Native 与 Web 各自比较，不把不同 DPR 或平台的绝对耗时混合。
`comparison_signature` 只覆盖固定几何与字段 keys，不能单独替代实际字段 value、可见节点
语义/bounds/clip 与真实图片核查；本轮最终独立审计另行核对了这些实际值。

B 必须实际处于前台。驱动只读取既有 Scene 中经 Input 更新的窗口焦点，不伪造事件或改变
scheduler；初始等待真实激活，正式样本开始后失焦使整轮无效，保留原始结果。逐样本记录
dispatch、正常 pending update 中的焦点累计与 endpoint 消费时的焦点，不声称捕获 OS 两帧
之间的每次瞬时切换。初末 proof 同时要求实际 focused=true。

## 端点与采样

| 路径 | 起点 | 终点 | 范围 |
| --- | --- | --- | --- |
| A：纯 Command | 完整请求已构造，调用正式 session accept 前 | 正式接受回执 | 没有 Window/Widget；包含 Core prepare、验证、transition、回执与历史 |
| B：正常 UI | 正常 Inspector 的 `submit_inspector_field` 前 | 匹配 Command 的 `ui_update_complete` | 包含字段验证、语义降低、Command 以及正常选择、Inspector 与可见预览刷新 |

B 的驱动器提交正常 Inspector 意图，作品修改仍通过统一 Project Command；没有直接改 Widget
来替代作者修改。B 的分配与计时由实际刷新端点冻结，之后读取结果、输出 JSON、AX、截图或
全文 oracle 均不在样本窗内。两个起点范围不同，不能用 B−A 直接算出查询成本。

每个平台、路径、规模执行 4 轮，每轮 100 个有效接受样本；先做 20 次预热，采样分为 25 个样本的短
批次，以免原有有界 capture 截断。操作在两个等长文本间交替，每次均须真实接受一个修改。
路径顺序与规模顺序交错；正式采样前记录构建与进程负载。P95 使用 nearest-rank：排序后取
第 `ceil(0.95 × n)` 个样本，每轮独立报告，合并结果明确样本数。

AutoSave、Recovery 与真实时钟保持产品策略。批次边界等待真实保存与恢复 ACK，并对齐历史
和游标；保存后的下一次修改在窗外单列，再进入下一批热样本。维护成本单列。所有原始样本
和背景活动保留，不按耗时删点。未知写、Noop、拒绝、
超时、身份/游标不匹配、窗口被替换、计数溢出、capture 截断或 pending 未清空均使运行无效，
保留原始记录，不能只过滤后声称 100 样本完成。

每次 dispatch 前等待上一条作者操作、发布及已启动恢复 IO 完成，准备好当前 cursor 与
Inspector lease 后再开窗；这段样本间等待不计入接受或 UI 响应。窗口内新发生的正常维护
仍记录并标注交叠。因此这里是该起点下的受控串行响应，不是任意快速输入在队列中等待的总延迟。

## 统计口径

默认关闭的 `read-scale-benchmark`/`allocation-observation` feature 在应用组合根安装
`ObservedAllocator`。Native 保持 System，wasm 保持锁定 Rust 标准库的 dlmalloc；未替换
后端、存储或作者格式。实际请求计数包括 alloc、alloc_zeroed、realloc 的次数、字节、成功与
失败、dealloc 次数及字节；realloc 的旧/新大小单列。

启动以来的 Rust GlobalAlloc 请求存活量提供窗口开始、结束、绝对峰值和超出起点峰值。
它是逻辑 requested-live，不是物理 heap、usable size、RSS、JS heap、Wasm 线性内存容量或
GPU 分配；也不覆盖绕过该边界的 FFI。全线程口径包含正常 worker、AutoSave/Recovery 和
既有 Core/GUI diagnostics，不能当成单条 Command 的独占分配。新增数值 bookkeeping 本身
不分配；各档使用相同 profile、feature、观测器与容量，保留既有观测开销的事实。

全文请求与首次实际物化分别统计，缓存命中不能掩盖全文请求；同时记录领域 encode/decode、
Definition 验证、整图/历史复制和可用的 work counters。原始 Core stage、CID、接受 cursor、
root、生命周期与 B endpoint 关联保存。未安装的通用查询计数器应标明未测，不由零物化推导
所有读取或分配恒定。UI endpoint 是 CPU 更新完成，不代表屏幕呈现或 GPU 执行完成。

各档 P95 均为启用同一观察器时的实测响应；本轮没有把它换算成无观察器的产品响应。

## 证据与验收状态

本机生成物统一位于 `/Volumes/App/codex/cell-read-amplification-2026-10-24`，包括配置、
隔离项目、构建缓存、原始日志、逐样本报告与截图。保留此前 P1 原包、原始证据及用户作品。

| 门 | 当前状态 |
| --- | --- |
| allocator 契约回归 | 已通过独立 integration test，1 passed；不代替 App 验收 |
| 源码安全、端点、身份与采样协议审查 | SOURCE REVIEW READY；合法冷开、实际可见集由运行门继续验证 |
| 端点、失配与窗口替换回归 | 新增 3 项及原 capture epoch 边界 1 项通过；首次错误 filter 匹配 0 项的窗口保留但不计通过 |
| Native 编译/测试与实际 A/B | 默认配置、测量 feature all-targets check、正式双 bin release 构建与签名通过；24 组 / 2,400 样本及独立审计通过 |
| Web 编译/测试与实际 A/B | 默认 features + 测量 feature 的 wasm lib/bins check、Trunk 构建通过；24 组 / 2,400 样本、严格重聚合与独立审计通过 |
| 32 节点 Native/Web 链路冒烟 | 两平台 A/B 完整记录；Native 前台条件经额外校准，旧后台节奏结果不纳正式 P95 |
| 初末及跨档真实视觉一致性 | 两平台四轮三档 QA 逐组核图，主代理复核三档代表；结构/字段值与图片时界独立核对 |
| 数据复核与优化决定 | 独立全量审计 DATA READY，全 4,800 CID 唯一；两平台分配增长已记录，未归因具体查询、未优化 |

最终 docs、formats、P1 inventory、`diff --check` 均通过，冻结的 21 个非 Markdown 源码/配置/
验证文件 hash 全部一致，无未冻结源码变化。所有正式 Native 实例正常 exit 0，专用浏览器
session、HTTP server 与环境 observer 已关闭，未触碰其它任务实例。旧全局 thumbnail cache
前后均为 865 文件，新增/删除/内容或 metadata 变化均为 0；UI-only fixture 不生成 Model/
Material 缩略图，实际没有把本轮生成物写入旧缓存。相关原始记录在 `final-checks/` 与 `logs/`。

静态门已通过：格式登记 100 families / 99 header types、完整格式 checker self-test、
7 项 P1 format policy、P1 source closure 指纹、workspace dependency graph、fmt 与 diff。
源码冻结清单及 review 位于生成物根的 `root-coordination` 与 `measurement-review-r1.md`。

r1 的 Native 构建成功；正式 Web Trunk all-bin 构建发现新增 Native QA 入口在 wasm 中调用
已 cfg-out 的函数，原始错误保留。r2 仅为该入口加平台 cfg 与 wasm stub，并刷新源指纹清单，
未改测量逻辑或作者路径；wasm bins check 已通过。r2 正式候选另存，不混用 r1 数据。

r2 Native B 冒烟记录了约 100 ms 的帧节奏。分段计数显示 dispatch→receipt P95 为
5.275 ms，而刷新后等待下一 UI endpoint 的 P95 为 93.927 ms；帧节奏与后台 10 fps 策略
吻合。实际激活后的独立诊断校准有 focused=true 与约 16.67 ms 帧节奏，100 条样本的
P95 为 19.351834 ms。该校准开启了额外 Host debug 日志，和旧后台节奏冒烟一起排除于
正式矩阵。r3 新增真实焦点证据及完整性门，未修改 Input、scheduler 或作品行为。

Web 冒烟的实际视口为 1280×900 / DPR 1，Native 为 1440×900 / DPR 2；两者均为
100% zoom、800×600 作者画布。正式各平台沿用自己的固定条件。首个 Native 冒烟的长
Unix socket 目录导致 IPC 启动失败，正常作者/UI 测量仍完成；正式配方改用任务根下的短
`e/` 目录（0700），已验证实际 endpoint 创建，不把早期失败标作 IPC 通过。

工作区入口 `python3 scripts/read_scale_benchmark.py plan --name <唯一目录名> --visual-hold-ms 45000` 产生两平台共
48 个配置与顺序表；`native-one --config <配置> --binary <精确候选>` 驱动一次 Native，
`aggregate --plan <顺序表> --platform native|web` 复核全部样本。Web A/B 分别通过同源配置
URL 的 `read_scale_command` / `read_scale_gui` query 进入。正式构建须显式启用
`read-scale-benchmark` 并保留默认 features；Native/Web 统一 opt-level=3、debug=0、
strip=none、LTO=false、codegen-units=16，原始命令与候选 hash 由 QA 保存。
Web 保留既有 HTML 规定的 `wasm-opt -Oz` 后处理；同一平台各路径与规模使用同一产物，
不把跨平台最终处理流程称为完全相同。

正式 B 首末各保留 45 秒窗外截图 hold，覆盖实际 CUA 单次截图曾耗时 22 秒的情况；截图调用
前后的 phase/时间均须处于对应 hold，不能跨入热样本。A 不设截图 hold。每个 Web run 使用
独立 localhost port origin，保留各自 IndexedDB；冷起始数据库为空，保存后 project index
只含本 fixture，避免此前运行累积的项目或 Recent 状态成为额外变量。Native 每次使用私有
用户状态目录，并绑定唯一实际 PID 与 bundle ID，避免按路径定位时启动额外空白实例。

正式阶段又实测到 CUA 调用达 48.49 秒，因此 Native 图片改由独立只读窗口枚举及系统
`screencapture` 旁路采集：精确绑定测量 PID / CGWindowID，保留真实 bounds、PNG 尺寸和
前后 phase/时间。系统 TCC 与锁屏规则照常生效，没有改变焦点或调度。CUA 只在必要时实际
激活窗口、以及报告完成后正常退出；其可能附带的 AX 读取也必须有热窗外的时界证据。
Web 继续用真实浏览器 screenshot。45 秒 hold 与全部计时端点保持不变。

失败或不完整的 attempt 另存，不能覆写原始报告或补图冒充原轮通过。最终使用带原 plan hash
及 attempt ledger 的 accepted-plan 选择每个条件的可信运行；重试的实际顺序如实记录。
Native A 没有 GUI Recent 文件；B 的私有 Recent 实测仅一项且 ID 等于 fixture。该固定差异
属于 A/B 范围差异，各路径内部保持相同，不人为替 A 创建 GUI 状态。

编译、自动测试、实际运行、视觉证明与性能数据分别给出
结论；前一轮 P1 的增量写入验收不替代本轮读取侧规模对照。
