# P1 普通属性端到端增量实施记录

状态：P1 本阶段实现、独立验收与主代理联合复核已完成。r3 冻结源码的受影响自动回归、
Native/CLI/Web 正式构建、真实旧 reader 矩阵、双端作者/历史/冷开与严格 canonical 等价通过。
普通热窗口、完整 Save、冷前缀及明确回退分别记录；本页不宣称未执行的规模/分配/P95 扩展门通过。
基线：`ee81cc35`（P0），分支 `codex/large-document-p1`。开始于 2026-10-23，2026-10-24 持续实施。

依据：[实施计划](large-document-authoring-implementation-plan.md)、
[P0 冻结合同](../architecture/large-document-p0-contracts.md)、
[ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)。
P1 不启用 P2 大图结构、P3 共享持久历史/WAL 或 P4 分块与新增容量，不执行原课件迁移或清理。

## 工作划分与集成顺序

| 工作线 | 所有权 | 当前交付边界 |
| --- | --- | --- |
| Core | project/db 的根身份、租约、结果、历史内存、格式准入与 Provider | 实现与受影响包回归通过 |
| Migration | format_migration.rs、lifecycle.rs | 原能力、故障/中断、终态证明、双端实际升级及真实旧 reader 矩阵通过 |
| Domain | editor/ui owning root、effect、Adapter；Blueprint component helper | 普通字段、批量与嵌入安全子集的 oracle、身份和热计数通过 |
| Codec | UI composition、author_codec、font cache | 单一 borrowed canonical writer；局部与真实课件 oracle 通过 |
| Frontend | UI/Blueprint 投影、Inspector、作者预览、必要 player 窄接点 | 局部投影、来源、Busy 重试、真实 Draft/作者链及冷开通过 |
| Migration UI/CLI | 菜单、确认面板、已关闭项目选择、CLI 生命周期 | 共用正式 Provider，双端菜单与最终 CLI 真实迁移链通过 |
| QA | 独立测试、构建、Native/Web/CLI、证据 | 本阶段门已完成；排除窗口、基线限制与未测扩展项单列 |

编码使用 GPT-6.1 sol high；协议与复杂不变量审查使用 Astra Ultra；测试和 Computer Use 使用
GPT-6.1 sol low。领域、codec、前端和独立 fixture 并行；共享 Core 由单一 owner 集成。
构建前先核 profile、依赖实体和源码冻结；重构建限制并发，采样单独记录外部负载。

## 实现范围与明确回退

同一个 ProjectSession 持有 UI owning root，组合冻结基线、稀疏字段覆盖、名称索引和已有
embedded Blueprint 根。普通字段不通过整个宿主 JSON 进行 prepare/transition；当前 UI 字段
与当前 Blueprint 定义在完整保存/导出时交给同一个 canonical writer。

覆盖普通 `text/name/visible`、可局部证明的 `attribute.*` 与有界 `ui.properties_set`；验证字段类型、
完整引用、旧值、最终名称唯一性、局部工厂/布局约束与字节预算。真实 child Slot 与 CSS 依赖不能用
不完整的单节点代理绕过。Plot 显示字段与改变曲线绑定/函数来源的操作分开处理。

以下回退保持可观测，不能据此宣称所有操作均为增量：

- 结构、Slot、binding、来源变化及无法局部证明的关系变更。
- 超过当前 effect/Diff 预算的操作，不静默扩大原正文容量。
- 带 Inline attachment 的 owning-root `name/visible`：原完整 `NodeUpdated` 协议包含附件，
  构造该 Diff 会复制完整定义；普通非根容器、Shared/无 attachment 根另按局部合同验证。
- 首次冷开、显式保存/导出、登记的完整领域回退仍允许 O(正文) 工作。

结构操作走完整回退后，新正文尚未具有 typed working state 时，随后首次属性修改会承担一次
typed 冷建。App r12 的该冷窗口实测 Definition clone 1、完整 validate 9、Blueprint decode 4、
typed decode/encode 各 1，graph clone 与 UI 全文计数为 0；不能把它报告为属性零全文工作。
热窗口从正式冷建完成后开始，连续普通修改和 Undo/Redo 仍须满足严格零门；此划分不允许
把每次普通修改都重新冷建，也不把结构回退纳入 P1 增量通过范围。

2026-10-24 基于正式 oracle 定标：两个普通 Label 名称互换的完整双向 Diff 为 191,305 B，
原 128 KiB 单操作额度无法覆盖正常小批次。P1 将 `ui.properties_set` 的双向 Diff 独立限制为
1 MiB；`ui.property_set` 仍为 128 KiB，两者 effect 仍为 64 KiB，作者正文仍为 8 MiB。
完整 NodeUpdated/affordance 保留；超额仍明确回退，超过 16 KiB inline 回执则取完整结果引用。
这属于事务预算分离，不扩大正文或节点容量；正式合同同步于 P0 合同的 P1 实施定标小节。

普通 Blueprint move/UndoRedo 的展示模型也必须按变化节点/组更新，不将 selected graph
的整图 clone 留作未说明的热成本。首次冷装/切图完整构建单列；此要求不提前实现 P2 的
空间索引或 LOD，也不把零 clone 计数等同于所有渲染/遍历均为 O(变化数量)。

普通 Blueprint 标题、启用状态及固定 Pin 的安全字面量接入内容增量投影；涉及成员、类型、
签名、Library、上下文或结构的操作继续完整回退。内容变化仍使正文求值与运行来源失效，
不能套用仅几何变化的缓存规则。FunctionEntry/FunctionReturn 不允许禁用。
只要 owning UI 的 `plot_curves` 非空，整个内嵌 Definition 的所有图都仅接入几何、标题和
Float/Integer 安全字面量；当前不分析各节点是否属于 Plot 调用闭包，Enabled 统一完整回退。
独立 `.bp`、独立 Library 或无 Plot 绑定的 UI 可使用普通安全 Enabled，函数 Entry/Return
仍不得禁用。新持久 wrapper 受同一 P1 项目能力门保护，旧公开 codec 对 Plot 的非几何原始
delta 继续拒绝。该子集的热成本与完整语义等价独立验收。

前端展示缓存必须独占、可丢弃、绑定确切作者来源，不提供下次 Command 的可信旧值。
共享快照不得原地修改；无法取得独占展示缓存时必须记录回退，真实 GUI 验收要确认普通路径
不会因长期共享引用而持续回退。已证明声明、签名及相关结构约束不变的局部变化才免重复完整
验证；内容变化仍使依赖正文的表单读集失效。

已接受结果的局部投影读取遇到瞬态 Busy 时，直接编辑与对应 Undo/Redo 共用一个待投影槽位。
它只重试读取/安装，保留原 Result、Session、scope、cursor 与有限预算，不重发 Command，
不再次登记接受、历史、恢复或其它界面副作用。初始尝试之外最多三次 Busy 重试，退避为
25/50/100 ms；已知 I/O 等待不消耗次数。安装前再核当前 cursor、原 baseline 与精确根；
更新来源退休旧结果，耗尽预算才进入明确的完整读取。Native/Web 使用相同调度逻辑。

## Core 与迁移边界

- root identity 与克隆共享，失败、no-op 或不适用的 prepare 不改变原作者根。
- 只读 lease 绑定实际 Principal、scope、Project/Asset、Session 生命周期及确切 root；当前
  授权和来源检查不能被公开字段或 caller 构造替代。旧 accepted root 的读回不能误绑到最新根。
- 小回执保留确定接受状态与完整结果引用；超限结果按有界页读取，不能截断 Diff/诊断。
  投影失败不重新执行已接受的修改，迟到结果仍消费原项目的权威状态。
- 历史 entry payload 在内存中通过 Arc 共享。恢复 seed 仍有 O(H) 句柄列表枚举，必须记录；
  它不再深复制整批 entry payload，但不是 P3 的 O(1) HistoryRoot。原持久历史/恢复编码仍保留。
- 首次新 UI delta 之前，显式迁移建立 Manifest 2 / Head 2 及一致必需能力
  `cell.project.ui-author-delta.v1`。普通修改不偷偷迁移，不把旧 prepared 的来源改成 latest。
- 迁移来源合法性以原 Head 的能力集合判断。正式 Host 与 Session 共用同一 Adapter 工厂，
  迁移按领域严格解码 retained Undo/Redo、恢复帧、外置 payload 与 seed 内的 delta，
  同时对已注册领域的当前正文作有预算验证。新能力不能使原本非法的旧来源变合法；
  pending intent 的显式恢复也经过同一来源门。未注册的 delta 明确拒绝。
- 有效恢复日志沿原 `materialize`、typed working-state 初始化和 `apply_to_state` 在临时状态
  中重建连续候选，核来源与每步正文；迁移检查不发布这些候选。拟保留历史的严格 codec、
  身份与能力检查不等于重放所有 Undo/Redo 分支；精确旧值、权限、历史栈和跨资源关系仍由
  正式恢复/Undo 执行路径验证，不能把本阶段描述为完整历史语义证明。
- 迁移先保护原/新材料并耐久写 intent，再切信封；普通打开拒绝未完成半态。明确恢复只处理
  验证过的原 intent。终态证明要在唯一租约下确认耐久，不能将仅可读但未 flush 的 proof 当作成功。
- 回退后的新 attempt 保留旧 CID 的终态/去重证明，不靠删除旧 proof 解锁。预算与可重试
  行为须在正式产品入口显示，并经每个 write/flush 前后故障矩阵验证。
- 原件与 r11 ZIP 保持只读；真实迁移、故障注入和旧 P0 reader 拒绝只在隔离副本执行。

## 验收要求与当前限制

自动门包括完整 reducer 差分、canonical 字节 oracle、完整身份/权限/旧值、no-op、批量原子性、
预算与 escaping、mixed UI/Blueprint Undo/Redo、保存/恢复/冷重开、旧 writer 拒绝、迁移半态、
Unknown、重复请求、rollback 后新 attempt，以及迟到/失败投影。

前一冻结候选 `p1-source-freeze-20261024-r2` 的作者链自动验证结果如下，各行独立计数，不相加为
一个总数。后续 r3 迁移/Storage 修复及其实际验证另列于下文；完整命令和原始日志由
[独立 QA 记录](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p1/qa-summary.md)维护。

| 验证范围 | 当前证据 |
| --- | --- |
| Project/db 受影响包 all-targets | r5 默认并行：日志记录 539 passed、0 failed、4 ignored（含隔离子进程，不作唯一测试总数）；实际 20 个 SIGKILL 用例同轮再次通过 |
| 领域既有库回归 | Blueprint 108 passed；UI 96 passed、2 ignored，均无失败 |
| 迁移原能力与恢复正文 | beforecap r6：3/3；UI/Plot live ops、history、seed、外置 payload 和 retained history 拒绝非法新语义，坏 byte fallback 正文被真实 Adapter 拒绝；原字节不变 |
| 合法旧恢复材料 | 旧 Blueprint typed delta + 完整字节回退的迁移、恢复、Undo/Redo 正例通过 |
| Plot 安全子集 | r6：1/1；独立完整正反 Diff、完整 UI canonical、inverse、signed zero 与热计数严格零 |
| 真实 App/CLI 测试 | r16：App 4/4、CLI 3/3；含自动保存后继续热编辑、完整结果页、五 schema 旧 delta、真实函数草稿负/正例 |
| App 普通 Blueprint 热窗口 | 正式预热后六条 literal/title/enabled Commands，全文请求、clone、validate、codec、整图 clone 严格为零；原 r12 冷成本另列 |
| 前端与租约 | 最新前端定向 7/7；真实 Program/Library 两种组件租约 2/2，含 schema、预算、旧根与重开失效 |
| 既有输入与来源 | 最终共享入口候选：Blueprint Host 19/19、read-lease closing/source 22/22；原断言保留 |
| 有界投影重试 | 4/4：一次 Busy 严格零全文、四次总预算耗尽、真实新 cursor 退休旧 after、Undo/Redo 各一次 Busy 严格零全文；全部验证接受/历史不重放 |
| 编译与静态检查 | 最终 App check r5、wasm check r3、fmt r3、文档 r2、依赖和 diff 检查全部 exit 0 |
| 正式平台构建 | r2 冻结源码的 Native r3 官方打包及签名、CLI release 和 Web r3 构建均通过；Native/CLI 使用与保留 P0 包一致的显式 release profile |
| CLI 真实项目迁移 | 隔离副本 Plan 前后 28 文件完全不变；Apply 一次发布，原 CID Query 返回相同 proof，saved source 冷开通过；不替代 GUI Cancel |

这些自动门不能单独替代实际平台门；下文另列现场发现、修复及最终运行结果。

2026-10-24 实际平台验收曾被 macOS 锁屏阻断：CUA 返回
`Mac is locked and automatic unlock could not unlock it`。正式 Native 包已启动，Web 服务已就绪，
锁屏窗口没有执行 Native 作者交互或 Chrome 验收。用户确认解锁后，继续 GUI 迁移 Plan 的取消/
完成、混合编辑与历史、保存冷开、GUI/CLI 完整正文等价以及实际旧 P0 reader 拒绝检查。
当时的终端尝试没有取得旧 P0 reader 的明确 Unsupported 证据，因此没有判通过，也没有
提交该候选；不能以无输出或无写入推断拒绝已通过。后续真实旧 reader 结果另列于下文。

解锁后旧 Native 长驻进程的窗口读取超时且 CPU 偏高；系统 `sample` 工具本身两次 SIGBUS，
相关原始日志与工具崩溃报告保留。停止本任务旧进程后，用相同精确应用包冷启 r4，窗口与项目树
正常读取，CPU 观测约 0.1%。旧跨锁屏窗口不计为性能基线，暂不据此归因产品缺陷。

实际 Native 的 closed Plan→Cancel 已通过，35 个文件前后哈希/字节相等；随后确认一次升级，
取得持久 Complete proof 并重新打开项目。真实旧 P0 包对新 delta 未保存但已恢复同步的副本、
以及真实 SIGKILL 产生的 Manifest 2 / Head 1 半态均明确拒绝，文件不变且无写租约。
但同一旧包对 Manifest 1 / Head 1 且 intent 已持久化的准备窗口成功打开，创建租约并在启动时
改写 Head 等文件。该窗口不计为通过；原始中断副本与旧 reader 修改后的副本分开保留，
该结果触发了写序、旧版可识别拒绝机制与原 CID 恢复边界的复审。不得以自动故障测试通过
覆盖此实机失败；r2 原始失败证据持续保留。

r3 将唯一权威 Pending 记录原子写入旧 P0 已扫描的 publication journal，严格分派独立的
migration journal v2，普通 publication journal 仍为 v1。Complete/RollBack 均先耐久保存
proof 与终态索引，再移除阻断记录并确认目录项；有 proof 的 Pending 只清理，不重装根。
新增 Storage 父目录耐久确认 Port，未知后端在首次 guard 前拒绝；Native 同步实际父链，
Web/Hybrid 经 IndexedDB 事务完成屏障。可见删除后同步失败仍返回 Unknown，原 CID 再确认
必须完成目录屏障。新协议与存储实现已独立静态复核；迁移定向 14 passed / 1 ignored、
Storage Native/Memory 17 单测 + 3 集成测试通过。真实旧 P0 半态门须用新 binary 的实际事件
重新定位，不能复用 r2 的固定故障索引或旧私有 intent 判断。

r3 的 Project 完整 all-targets 门已通过（59 个 harness，511 passed 记录 / 0 failed /
4 ignored，含子进程，不能当作唯一用例数）；App 8 项、CLI 3 项定向调用方和完整 App wasm
检查通过。WebStorage 另在真实 Chrome 中执行 7/7，包含父目录确认后的 IndexedDB/Hybrid
重开。Native、CLI 与 Web 的独立正式包均已完成；原 P0 包和 r2 包保持不变。

新协议的 16 个实际 P0 reader 场景全部完成：14 个阻断/新格式场景前置拒绝，所有文件不变且
无 lease；两个已清理回滚的 v1 正例可以正常打开。旧 P0 正常 bootstrap 产生后来 Head 后，
新 CLI 查询原 CID 返回原 proof，且当前作者与控制文件均未被回写；此处没有执行用户改名，
字节不变也不代表查询没有 lease/flush I/O。最终 CLI fresh-v1 的 Plan→一次 Apply→原 CID
Query→saved 冷开完整链通过。最终 Native 的 fresh-v1 Plan Cancel 为 28 文件全等、无 lease，
随后一次 Complete 已重开且 active journal 清空。Native 临时字段尚未确认时曾再次锁屏，
检查点作者 cursor 0 / dirty=false；解锁后重新核对原正文与 buffer，再明确 Escape 取消，作者状态未变。

最终 Native 与 Chrome 均以正式层级选择和 Inspector 完成纯 ONE→move→TWO，实际作者序号
1/2/3，项目 Undo2/Redo2 为 4–7；保存后重新打开的完整正文与保存前相同。两端分别用当前
r3 Core/Storage 编译的独立 Session companion 比较完整 canonical 字节，均 1 passed。
双端另以独立 `.bp` 的普通 Float 验证安全内容：Native Title/literal/OFF/ON、Undo/Redo、
保存冷开通过；Web OFF/ON、保存重载通过。额外完整复核只出现预期字段变化，未用连接集合
相等替代数组顺序及完整字节比较。

正式热窗口显示：Native 的 warm move、UI text、保存后下一 UI text，以及独立 `.bp` 的
warm literal/Enabled，在 dispatch→UI update-complete 范围内没有 Core 全文请求/物化，
Definition/UI/Blueprint 全文工作轴为零。Web warm Float、Title、独立 `.bp` Enabled 和保存后
下一普通 literal 同样取得完整 endpoint 与零全文轴。冷打开、结构创建后的第一条准备和
完整 Save 的非零工作单列；恢复保持开启，实际短窗口保留恢复写入与 ACK。
这些是有限实际窗口，不是响应分位或不可见规模复杂度证明；Native 截断的 Host frame 明细
全部排除，不报告其帧分位或屏幕呈现。

跨兼容回退的补充链也已闭合：同一正式 Native 会话先接受新 UI text delta，再执行含 Plot
宿主 Float Enabled 的完整回退；Undo2 恢复完整初始正文，Redo2 只重放预期 text/Enabled。
Save 后由新进程冷读全字节相同；保留旧 P0 对该交错历史副本明确拒绝，所有文件不变且无
lease。原始结果见独立 QA 记录，不以新 reader 的自报替代旧二进制实测。

首个 Native canonical companion 窗口未通过：真实 GUI 序列在两次属性修改与 Inspector 移动
之间额外发送了两次 Connect，和三条命令的独立 oracle 不同。通过该项目自身 Head 祖先链及
恢复帧确认初始正文一致、首次 UI 属性不重排连接；连接顺序变化来自既有结构 Connect 的
`retain + push`，该行为在 P0 基线已存在。保留失败窗口，使用干净副本重新执行限定序列，
不放宽完整字节断言。重复连线的作者字节/历史幂等问题列为后续结构编辑事项，不纳入 P1
普通属性增量实现，也不把它描述为已修复。

Chrome r2 在 1280×720 下的真实属性→Inspector 移动→属性、Undo/Redo、保存与重载已通过；
独立 Session companion 完整 canonical 字节相等。1920×1080 / DPR 1 下进入蓝图视图会触发
`font glyph atlas dimensions or limits are invalid` 并暂停内容输入；保留的真实 P0 Web 包在
相同视口、原始 v1 课件与操作下同样复现，原包 15 文件哈希不变。该字体准备问题作为已有
基线限制单独保留，不归为 P1 新增回归，不以降低视口或重载表示根因已修复。

后续既有回归揭示并修复了 r1 后的几何投影连续性问题：当旧 graph 被强持、局部投影安全回退
为完整读取时，原本丢失的已接受几何边现在只在确切 after root/cursor 与后像到达后发布。
原组合拖动的四种 busy/release 时序及受影响的完整 19/22 组已通过；最终平台包使用 r2，
不以历史 r1 指纹代替。

恢复维护的控制测量另行记录：带旧字节回退的首次 flush 产生 2 次已缓存正文请求（逻辑字节
4,549 B），实际 materialize 与领域 codec 均为零；后续 typed-only flush 的全文请求也为零，
真实持久游标、关闭重开恢复和 Undo 通过。它证明维护可以产生这类请求，不构成对先前无完整
调用来源记录窗口的反向归因。作者热窗口需先通过正式 flush 与 lifecycle ACK 完成冷前缀；
Recovery 继续运行，Save 窗口与保存后的下一次普通修改分别验收。

实际门包括 Native 与 Chrome Web 的项目升级、普通属性→移动→属性、取消 Draft、一次确认、
项目级 Undo/Redo、保存和重开；CLI 使用同一能力。正式容量仍保持现行限制，不拿内部放宽
fixture 冒充 5k/10k 产品支持。

计数必须区分全文请求与首次实际编码，缓存命中不能掩盖热路径请求了全文。领域同线程
计数不直接代表跨 worker 的整个 GUI；应结合全局观测、真实调用路径和保存根证明。
性能采用同 profile 的受控窗口；P0 原始样本有外部构建负载，不能直接用于精确提速倍率。
本轮一次保留 P0 包的重新测量也因外部构建及 Native nextDrawable 等待/CUA 超时被排除，
原始 sample、异常窗口与隔离副本保留，不将其当作 P1 回归或有效性能样本。

全部本机生成物位于 `/Volumes/App/codex/cell-large-document-p1`。实际结果以独立 QA 的最终
证据为准；本页的实现描述不替代编译、测试或运行通过结论。

## 读取侧放大对照建议

参考 VS Code 官方 [Text Buffer Reimplementation](https://code.visualstudio.com/blogs/2018/03/23/text-buffer-reimplementation)
（2018-03-23，已随 1.21 发布）：Piece Tree 接入后的真实热点是 `getLineContent`；部分调用
只需要首字符，却先生成完整行字符串再丢弃，小文件的简单数组也可能更快。此处采纳的是
实际调用方的排查方法，不推导 Cell 已有同样缺陷，也不决定移植文本树。

建议在当前合法容量内增加下列成对验收，先固定操作与读取范围，再增加不可见内容：

| 路径 | 结束边界 | 需要分开的工作 |
| --- | --- | --- |
| A：仅执行相同属性 Command | 正式接受回执 | prepare、验证、transition、回执、历史 |
| B：执行相同 Command 并完成正常可见刷新 | `ui_update_complete`，投影与更新 pending 均为空 | A 加上 Inspector、选择状态、可见预览与必要查询 |
| C：保存，以及保存后的下一次普通修改 | 保存完成；下一次 UI update-complete | 完整保存的允许成本与恢复热路径，分别统计 |

对照项目须保持所选对象、可见节点集合、属性面板字段、viewport、DPR、zoom、展开状态、
可见文本长度及操作序列一致；只增加画布外内容或不展开的非目标内容。记录每组实际节点/
字节规模，并核可见内容确实不变。初始化方式、历史深度、恢复前缀、权限、构建 profile 与
缓存预热也须对齐，避免把新增节点的历史或自动 fit 引起的视口变化混成读取成本。
自动化/AX 快照与显式全文读回应放在采样窗外，或作为独立场景记录；观测器不得为统计
主动展开作品全文，把自身的读取与分配误归给正常可见刷新。

同时记录分配次数/分配字节与峰值、全文请求与实际物化次数、全文 codec/Definition 验证/
整图及历史深复制，以及热点查询调用数、请求范围和返回量。分配量不能用 RSS、GC 次数或
Wasm 线性内存容量替代；没有实际观测能力时标未测。冷前缀、热窗口、恢复刷新和完整 Save
独立记录。响应 P95 分别计算接受回执与 UI update-complete，记录样本数、重复轮次和分位
算法；样本不足时只报告单次观测或区间，不报告 P95，更不把 UI update 当成屏幕呈现。

若 A 稳定、B 随不可见规模增长，优先定位 Inspector、选择与展示查询是否枚举、展开或复制
超出所需范围；若 A 也增长，则先检查作者侧验证、索引和历史工作。全文物化为零仍不能单独
证明读取分配与不可见规模无关。只有定位实际热点后，才考虑批量窄投影、按范围迭代或稳定
的类型化只读视图；继续绑定 Principal、Session、Asset、root/cursor 和预算，不绕过统一
Session 权威，也不截断完整语义 Diff。避免为每个 Widget 新增零散 getter，把接口维护成本
纳入取舍。

**当前状态：实际完成 Native/Web 各 24 组、各 2,400 样本，完整四轮与严格汇总通过。**
两平台纯 Command 的请求流量近乎恒定；正常 UI 链从 32→1024 节点的请求流量分别增长约
55.0% / 61.3%，热窗全文请求与物化均为 0。Native UI P95 约 17 ms，Web 从 11.25 增至
14.94 ms；本轮未优化，下一步先定位 UI 读取/集合投影与扩容来源。运行合同与独立 Native/Web 数据见
[读取侧对照验收](read-amplification-acceptance-2026-10-24.md)。既有 P1 的 Command/正常 UI endpoint 及全文工作计数证据按原实际范围保留；
不能把它们升级为该扩展门已经通过，也不据此声称 5k/10k 容量支持。本次未复制 VS Code
源码；若未来复用其实现，按原 [MIT 许可](https://github.com/microsoft/vscode/blob/main/LICENSE.txt)
保留版权与许可声明，并核对实际复用文件。
