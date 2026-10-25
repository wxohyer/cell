# 层级树临时分配优化与双端对照

本轮执行 [UI 分配来源诊断](ui-allocation-hotspots-2026-10-24.md#最小优化方案) 的前两项：
先为 UI 层级子节点 Vec 预留容量，再将常用图标比较改为借用值比较。每项完成相关测试、
实际 Native/Web 同条件对照与独立证据复核后分别提交。预览优化留待后续工作。

当前状态：第一项源码、相关回归、双端编译／构建与正式 Native/Web 8 runs／800 样本
已完成；主代理对基线和候选共 1,600 formal CID 的 Fraction 复算通过，独立完整数据审计
结论为 `PHASE1_DATA_READY`。第一项完整包测试有三项失败，均已在未优化基线隔离复现。
第一项完成实施与验收，按独立提交交付；第二项尚未实现。

## 范围与作者边界

第一项仅修改 `frontend/ui/src/hierarchy.rs::roots::build`：以当前节点的
`children.len()` 为子 TreeNode Vec 预留容量，再按原顺序递归并 push 有效子节点。
保持原深度上限、缺失 link 过滤、stable key、图标和完整树投影。新增 65 个 child link
的回归，在中间节点缺失时检查余下 64 个节点保序，防止容量调整改变过滤语义。

第二项计划修改 `frontend/shared/src/hierarchy_tree.rs::same_roots`：对 None、IconRef、
Glyph 使用借用值比较，保留 SVG/SvgStroke 原有比较语义。实施与验证记录在第一项
完成并提交后补充。

两项继续通过现有层级同步入口更新 context/revision、selection、writable、paste-target
和 drag 状态；不引入投影缓存或新的作者事实来源。Command、事务、历史、保存和项目格式
沿用当前路径，节点容量及资源预算不变。复杂度仍为 O(N)。

## 对照方法

起点为 `7296d6b39b32282dc791d88031157a1be933f282`。上一轮 R3 两个诊断源增量已在该提交
中，因此可复用其精确应用包与 Wasm 重新运行本轮基线；这不等于复用上一轮测量数值。
每个平台分别比较三个候选：基线、仅容量预留、容量预留加图标比较。第二项的主要前后
比较使用第一项候选，保留单项效果的归属。

每个候选各 8 runs：Native/Web 分开，每端 32/1024 节点各两轮，顺序为
32→1024、1024→32，每 run 20 次预热、100 次正式操作、25 次短 capture。
每 run 仍接受 124 次作者修改（含保存后 4 次预热），保留正常 Recovery/AutoSave、正式
Save、真实前台焦点、初末完整 Inspector 值、可见结构、截图时界与正常退出证据。
不并行执行编译与测量，不删除异常原始尝试或放宽原 proof 门。

Native 固定 release opt-level 3、debug 0、strip none、LTO false、codegen-units 16；
Web 使用同一锁定源码和原 `-Oz` 配方。两端均保留默认 feature 并启用同一
`allocation-diagnostics` 的 phases 模式，不将采栈模式开销混入对照。阶段 schema、
采样配置、seed、作者 fixture 和 UI driver 与基线保持一致。

候选使用隔离项目，但逐条件保持 Config 中所有字符串的 UTF-8 字节长度与接受的基线相同，
减少路径／run ID 长度给固定元数据复制带来的分配差异。第一项正式计划为
`phase-01-phases/plan.json`，其 `path-length-control.json` 记录八组映射；之前仅准备的
`phase1-phases/plan.json` 原样保留，没有运行。Web origin 使用相同位数的独立端口。

指标为每条 Command 窗口的 Rust 请求流量：alloc requested + zeroed requested + realloc
new requested。它不是净存活内存、RSS、JS heap 或 GPU 内存。按原始整数字段／Fraction
复算 200 样本均值，规模增量为 mean(1024)−mean(32)，同时核对 alloc/zeroed/realloc
次数与字节及 exclusive 阶段闭合。不能把 realloc 的减少全部当作净节省，因为预留容量
会改变初次申请。正常 UI frame/guard 次数可变，结果不是单次 traversal 的成本。

全部本机生成物位于
`/Volumes/App/codex/cell-ui-allocation-hotspots-2026-10-24/opt-20261025`；历史 R3 产物保留。
`baseline-phases/accepted-plan.json` 与 `phase-01-phases/plan.json` 声明本轮独立运行。
最终候选数值、源码身份、排除尝试和独立审查结论随各项验收补齐。

## 本轮基线

独立结论为 `BASELINE_DATA_READY`，异常数 0。8 个正式 run 共 800 formal CID、992 个
含预热的作者 CID 均唯一；每 run 124 次接受与 dispatch、历史、五次保存／恢复 ACK、完整
Inspector 值、可见集、焦点三时点、首末截图边界与参数相符。19 个计数字段逐条 exclusive
闭合，阶段错误为 0；本轮热窗全文请求／实际物化均为 0。Native／Web 实际产物 hash 分别
与保留 R3 的 `d8d585…5355d`／`f52cdb…2001` 相同。

| 平台／规模参数 | Process 请求流量均值 B | HierarchyRoots 均值 B | Process 请求次数均值 | HierarchyRoots 请求次数均值 |
| --- | ---: | ---: | ---: | ---: |
| Native／32 | 7,169,867.550 | 37,151.030 | 85,169.350 | 336.980 |
| Native／1024 | 10,801,018.040 | 1,181,578.505 | 118,793.865 | 10,492.895 |
| Web／32 | 5,936,824.310 | 22,562.000 | 93,340.870 | 332.000 |
| Web／1024 | 8,877,096.885 | 712,994.000 | 126,048.265 | 10,262.000 |

以上均为每条件两轮共 200 样本均值，保留三位小数；精确分数见产物根
`root-analysis/baseline-exact.json` 与独立 `baseline-data-review-numeric.json`。
`baseline-data-review.md` 记录逐项审计范围。外层 `UiUpdate_other` guard 在采集窗前已进入，
800 个窗口各记录 `clipped_entries=1`，这是正常边界信息；其他 phase 的 clipped 为 0，
并非截断／丢样，不能因此筛样或把 guard 次数称为一次 traversal。

Native 第一轮两档的原尝试分别因 AX 观察时界未知和激活晚于首 hold 整次排除，原件保留；
接受各自完整 retry1。Web 首次 daemon 因临时 socket 路径过长在应用采样前失败，原始错误
保留，随后改用 `/Volumes/App/codex/cell-hier25/pw` 短 IPC，采样与容量条件不变。
正式选择由 `baseline-phases/attempt-ledger.json` 和 accepted plan 声明，没有局部拼接。

## 第一项请求流量结果

以下是接受的正式 8 runs，与本轮基线逐条件比较；每格为两轮共 200 样本的每条 Command
窗口均值。主代理重读两候选全部原始报告、Config 与实际诊断参数，1,600 个 formal CID
唯一，19 字段逐条 exclusive 闭合、分配失败为 0；完整 Config 的字符串字节长度相等。
精确输入与全部分数结果见产物根 `root-analysis/phase1-exact.json`。

| 平台／规模 | Roots 基线均值 B | Vec 预留后均值 B | 带符号变化 B | 请求流量下降 |
| --- | ---: | ---: | ---: | ---: |
| Native／32 | 37,151.030 | 21,769.025 | −15,382.005 | 41.40% |
| Native／1024 | 1,181,578.505 | 690,177.670 | −491,400.835 | 41.59% |
| Web／32 | 22,562.000 | 14,378.000 | −8,184.000 | 36.27% |
| Web／1024 | 712,994.000 | 458,794.000 | −254,200.000 | 35.65% |

1024 条件的两轮 Roots 请求流量变化，Native 分别为 −486,133.890／−496,667.780 B，
Web 两轮均为 −254,200.000 B。Native 规模增量由 1,144,427.475 降到 668,408.645 B，
Web 由 690,432.000 降到 444,416.000 B，均仍是完整树投影 O(N)。

预留会增加初次申请、减少多轮扩容，所以不能把 realloc 的减少全部称为净节省：

| 1024 条件／Roots 字段 | 基线均值 B | Vec 预留后均值 B | 带符号变化 B |
| --- | ---: | ---: | ---: |
| Native alloc requested | 123,675.465 | 600,792.710 | +477,117.245 |
| Native realloc new requested | 1,057,903.040 | 89,384.960 | −968,518.080 |
| Web alloc requested | 119,010.000 | 370,730.000 | +251,720.000 |
| Web realloc new requested | 593,984.000 | 88,064.000 | −505,920.000 |

这些 Roots 的 zeroed requested 均为 0，两个字段变化相加才分别得到净 −491,400.835／
−254,200.000 B。Roots 请求次数由 Native 10,492.895 降为 10,399.690、Web 10,262.000
降为 10,246.000；这项主要减少扩容请求的字节，不能把请求流量百分比当作请求次数降幅。

Process 总账同时保留其他正常工作及其带符号变化：

| 平台／规模 | Process 基线均值 B | Vec 预留后均值 B | 带符号变化 B | 相对变化 |
| --- | ---: | ---: | ---: | ---: |
| Native／32 | 7,169,867.550 | 7,184,211.110 | +14,343.560 | +0.20% |
| Native／1024 | 10,801,018.040 | 10,234,382.280 | −566,635.760 | −5.25% |
| Web／32 | 5,936,824.310 | 5,935,280.555 | −1,543.755 | −0.03% |
| Web／1024 | 8,877,096.885 | 8,644,156.215 | −232,940.670 | −2.62% |

Native 的 Roots entries 多数为 2、少量为 3：32 档基线有 194 个 entries=2 的窗口、6 个
entries=3 的窗口，候选变为 191／9；1024 档由 191／9 变为 194／6。keys／reconcile guard
则对应 6／9，不等同于单次 traversal。
Native 其余正常阶段也随帧与调度改变，不能把整窗 −566,635.760 B 全部归给预留一行。
Web Roots 全部为 2 entries，1024 的 reconcile／keys／preview 请求流量完全不变，
未分类及其他帧工作抵消了部分 Roots 收益。Native 32 的整窗甚至略升，全部原样报告。

## 第一项峰值、时延与视觉边界

| 平台／规模 | requested-live 超起点峰值 P95，前→后 B | instrumented endpoint P95，前→后 ms |
| --- | ---: | ---: |
| Native／32 | 831,086 → 838,572 | 18.607750 → 18.871292 |
| Native／1024 | 966,753 → 969,594 | 23.658584 → 18.321333 |
| Web／32 | 546,288 → 476,132 | 15.625000 → 15.615000 |
| Web／1024 | 631,093 → 658,944 | 21.075000 → 21.380000 |

这项已减少目标阶段请求流量，但不能宣称所有峰值或所有响应分位都下降。两端 1024 的
process requested-live 峰值 P95 均略升；该峰值也不是物理内存。Native 的 endpoint 分位
变化跨越约六小时中断，且受正常帧与维护工作影响，不作为未带观察器产品速度的因果证明。

每个正式 run 的完整 Inspector 值、可见集、选择、折叠、100% 缩放与 Label 几何均核对；
Native／Web 使用各自固定窗口、viewport 与 DPR。系统状态提示、保存与 Undo 可用状态
按实际生命周期变化，不将整张 PNG 声称为像素相同。所有正式 Native 组保留本轮基线相同
的完整前置 CUA/AX 初始化；省略 AX 的两个尝试只保留诊断，因为 AccessKit 激活会影响
后续 Host 更新，不能把观察条件差异算成优化。工具 `timeout_ms=40000` 只调整等待上限，
完整调用仍须在首次预热／正式采样前结束，且 end 早于初始 proof 加 45 秒；不要求调用
start 晚于 proof 起点，不放宽原 warmup 前初始化的时界。

正式输入为 `phase-01-phases/accepted-plan.json`，原始尝试由 `attempt-ledger.json` 保留；
`path-length-control-final.json` 核对实际八组 Config。锁屏、超时、环境缺口、取消及零 AX
尝试全部排除，没有从它们选取局部数据补入正式矩阵。

辅助 HostFrame 记录与核心账本分开：所有正式 batch 的 HostFrame 明细完整；部分预热／
五秒维护窗达到固定 128 条明细容量，按原 `detail_complete`／dropped 标记保留，不据此
声称维护窗帧明细完整或推导 presented-frame/GPU 延迟。Core、UI endpoint 与 allocator／
phase 的正式计数仍完整闭合。

四个 Web 原 provenance 的描述性 `candidate` 字段沿用 `candidate-r3`，属于非阻断标签
错误，原记录保留。实际 200 module 请求、固定 serve 目录映射和精确 Wasm 字节均绑定
phase1 的 `2b777…37ad`，以这些实际身份为准，不用旧标签推断运行了旧包。

独立完整结果为产物根 `phase1-data-review.md`／`phase1-data-review-numeric.json`，结论
`PHASE1_DATA_READY`。审计重读基线与候选各八组：1,600 formal／1,984 含预热作者 CID
唯一、全部原始字段闭合、32 张 PNG 完整性、实际 source／镜像／环境锚点及完整 AX 原文
均通过。八个 Native run 的九次原始成功调用逐条核对来源、实际时界与文字，只有应用
显示名不同，0…123 的整棵 AX 树一致。phase1 的十个旧尝试保持排除，未回收为正式数据。

## 验证进度

第一项实际执行 `cargo test --locked -p ui_editor_frontend`，结果为 191 passed／3 failed／
1 ignored；新增宽分支缺失 link 回归与既有两个 hierarchy 回归均通过。另已通过
`cargo check --locked -p ui_editor_frontend --target wasm32-unknown-unknown` 和带诊断 feature
的 Native App all-targets check。环境与 LFS、workspace fmt、依赖政策和文档检查通过。
这些编译检查不替代正式应用构建和实际运行。

三项失败在独立 detached `7296d6b3` checkout、相同默认 features、相同工具链与 LFS 校验
通过的环境中，分别通过 `cargo test --locked -p ui_editor_frontend --lib <完整名称> -- --exact`
再次执行，均只运行 1 个测试并在相同断言处失败：

| 既有失败 | 未优化基线的相同结果 |
| --- | --- |
| `author_view::tests::layout_icons_are_specific_and_aliases_keep_their_semantics` | ColorPicker 仍返回 `cell/editor/node`，不满足专用图标断言 |
| `inspector_rows::tests::inspector_color_modal_uses_global_portal_and_palette_is_inline_in_light_theme` | `picker.bounds().width() >= 280.0` 失败 |
| `runtime_instance::tests::runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events` | Text("over") 更新没有返回测试所期待的 Err |

原始结果为产物根 `logs/ui-frontend-phase1-tests.raw.log`、
`baseline-failure-reproduction.json` 与 `logs/baseline7296-failure-{1,2,3}.raw.log`。
本轮保留这三项基线失败及 1 ignored，不将完整包测试写成全绿，也不修改这些功能来扩大范围。

第一项正式构建源为 HEAD `7296d6b3` 加唯一的已审查工作树增量
`frontend/ui/src/hierarchy.rs`，SHA-256 为
`3a452c4b715ef37c2b00c24c7b40be8a9b16c80224460eed8808bca9ad9e59ed`。
`candidate-phase1/source-guard.json` 绑定 24 个源文件，保持图标比较、预览、诊断与构建配置
一致。正式产物为：

| 产物 | 实际身份与结果 |
| --- | --- |
| `candidate-phase1/UI Hierarchy Phase1.app` | signed executable SHA `daa1ec1d0c8419fe5e6938377d7011069d3e5aa4a27c94474489dccb859bdfeb`；UUID `BA381102-C8E6-3AEC-A2DB-7EB3754DC16E` |
| `candidate-phase1/web-named` | 实际 Wasm SHA `2b77729b72a51a677e12c8dd9db4db829f7489adba1c78091f4ad90c903d37ad`；48,393 个函数名，同输入 named/control 非 custom section 完全相同 |

身份与完整命令分别见 `candidate-phase1/native-exact-image.json`、
`candidate-phase1/app-native-build.provenance.json` 和
`candidate-phase1/web-name-proof/section-identity-proof.json`；Native／Web 的实际 release
构建均成功，未在正式采样窗口并行执行构建。

首次候选 Native 验收在 CUA 入口被系统锁屏阻止；只读状态为
`awaiting_foreground_focus`／0 样本。该测试进程经原 launcher 身份确认后以标准 SIGTERM
结束，明确记录为非正常退出的排除尝试，保留原 fixture／错误／进程证据；不纳入正式计划
接受数据，也不将此状态称为已完成运行。用户于 2026-10-25 08:17（Asia/Shanghai）明确
确认手动解锁，恢复后使用 fresh 进程与完整首末 proof，重新核对环境／视口／DPR／焦点。
中断约六小时，跨中断的 instrumented CPU endpoint P95 保留调度与环境限制，不将裸时延
变化全部归因于容量调整；请求账本、目标阶段与整窗仍分开核算。

恢复后首个 CUA 调用超时并重置服务，相关完整 run 亦排除。随后完成的四个 Native run
在环境门复查中发现原 watcher 已停止、对应时间窗为 0 条快照；虽然作者／账本／视觉完整，
它们全部只保留为诊断数据，不能事后用新环境日志补认。等待环境门复核期间另一个 0 样本
启动已结束并明确排除。正式候选重新采集，不回收这些尝试。

环境记录现按同一个 detached watcher 的 PID、脚本与固定日志绑定，每 run 启动前核新
心跳，退出后等待新心跳括住完整区间，检查原始 UTC 顺序、Native PID、一致来源和全程
相邻间隔／两端 lag 均小于 6 秒。Native 在启动前完成 binary hash，start 时间紧贴
Popen 前；退出后立即强制环境审计，失败不能开始下一组。Web 在实际导航前重新核对。
采样间隔仍为 2 秒，不修改产品探针或采样条件。独立结论 `ENV_GATE_READY` 只允许开始
fresh 运行，不代表任何候选 run 已通过；具体记录见产物根 `environment-gate-review.md`。

| 门 | 第一项：Vec 预留容量 | 第二项：图标借用比较 |
| --- | --- | --- |
| 独立源码审查 | SOURCE READY；原递归／过滤与有界容量通过 | 尚未开始 |
| 受影响包回归与 Native/Web 编译 | 层级回归、wasm frontend 与 Native App check 通过；完整包 191 pass／3 个已复现基线 fail／1 ignored | 尚未开始 |
| 正式 Native/Web 产物构建 | 两端 release 成功，精确身份已记录 | 尚未开始 |
| 实际 Native/Web 同条件对照 | 基线与候选各 8／8，正式共 1,600 样本 | 尚未开始 |
| 可见、作者与保存证据 | 随每个正式 run 采集 | 尚未开始 |
| 原始账本及参数独立审计 | PHASE1_DATA_READY，数值／参数／身份／环境／AX 原文闭合 | 尚未开始 |
| 文档与分项提交 | 本文与模块导航、来源闭包同步，作为第一项独立提交交付 | 尚未开始 |
