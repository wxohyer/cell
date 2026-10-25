# P2 作者结构与 P3 共享历史实施记录

状态：2026-10-25，用户确认继续已批准的大文档 P2／P3 主线。P3.0a 已独立提交
`8a2b204bb38e6b2cab9bbeb11953e13b5054257d`。P2.1a 的源码审查、相关测试、实际
Native/Web 作者／历史／保存／冷开与独立数据复核已通过，本次提交独立交付 P2.1a。
P3.1a 在隔离工作树继续验证，尚未合入；整个 P2／P3 尚未完成。

实施起点为 `7568364d1674bbd7c1d516f582857c127b1d5685`，当前分支
`codex/large-document-p1`。P1 已完成独立验收；后续层级临时分配优化分别提交于
`89f962df` 和 `7568364d`，不是 P2／P3 的替代交付。

依据：[已批准实施计划](large-document-authoring-implementation-plan.md)、
[P0 冻结合同](../architecture/large-document-p0-contracts.md)、
[ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)和
[P1 实施记录](large-document-p1-progress.md)。

## 范围与所有权

- P2：在现有 owning root／effect／lease 合同后演进稳定 ID 持久集合、顺序、删除状态与
  索引，接入结构 delta、可见图切片及有界调度；GUI／CLI／Agent 继续共用 Project Command。
- P3：共享不可变历史条目与栈根，以 BodyRef／checkpoint／WAL 引用消除跨 epoch seed
  重复；沿用唯一 ProjectSession、保存 tail、UndoSave、Unknown 与显式迁移内核。
- Project／db 的共享 Core 保持单一写入 owner；领域与前端只消费冻结接口，不并行改写
  Core。独立 QA 继续拥有构建、测试与实际 Native／Web 验收。
- 按本次用户指定，本对话所有子智能体最高采用 Astra／high，不使用更高推理档位。
  Read scale review 协议审查已按此接续；编码 Sol／high、QA 原较低配置保持。
- 前一轮暂停的 UI PreviewDocumentSync 优化不纳入本次。P2 的 Blueprint 可见图切片
  按其独立设计推进，不借此修改 UI 预览同步算法。
- 正式容量保持现有限制，5k／10k 及新大正文能力待 P4。原课件与历史不迁移、不删除；
  实际演练使用 `/Volumes/App/codex/cell-large-document-p2-p3-20261025` 内隔离副本。

## 分项推进与门禁

| 工作包 | 当前状态 | 本项退出要求 |
| --- | --- | --- |
| P2.1 持久集合与分页内存结构 | P2.1a r6 全部本项门通过，本次独立交付；声明／组／边后续迁移 | 真实 owning root 接入、稳定身份／顺序／删除语义、结构共享计数、canonical 等价及调用方回归 |
| P2.2 结构 delta | 尚未实现 | 节点／边增删与批量闭包、完整 Diff／Undo、原子失败与来源校验 |
| P2.3 可见图切片与索引 | 尚未实现 | 可见集合、mesh／hit 同版本、局部失效及真实交互 |
| P2.4 有界调度与显式物化 | 尚未实现 | 取消／迟到结果、预算／缓存上限、Native／Web 共用语义 |
| P2.5 联合验收 | 尚未执行 | GUI／CLI 等价、Draft／取消、结构历史、切图、保存与重开、双端运行 |
| P3.0 历史根与 codec 合同 | P3.0a 未接线 codec 已提交 8a2b204b；capability 升级另行接入 | 不可变身份、严格 codec、预算、能力升级／旧 reader 拒绝及坏样本 |
| P3.1 共享条目与栈根 | 隔离候选 P3.1a 源审与首轮定向测试通过，公开契约 Chrome／融合实际门待完成；尚未合入 | Undo／Redo／checkpoint 语义等价，根克隆不枚举全部历史 |
| P3.2 引用 WAL 与连续恢复 | 尚未实现 | 有界 frame、checkpoint 耐久、连续 prefix、背压与损坏处理 |
| P3.3 保存交错与迁移 | 尚未实现 | Preserve／manual save／tail、旧恢复迁移或安全拒绝、半态恢复 |
| P3.4 联合验收 | 尚未执行 | 1000 混合操作、每次／每 10 次保存、flush 故障、kill／重开及双端运行 |

实现、协议审查、测试、编译、实际运行、视觉和生成物分别登记。每个可独立验证的实现边界
在所需门通过、文档同步后单独提交；容器微基准或 codec 测试不代替正式应用接入。

## 首个实现边界

P2.1a 将现有 UI 私有 AVL 抽为 `blueprint_definition::author_collections` 的纯 std／Arc
作者集合，沿已有依赖供 UI／Blueprint 使用。UI 成员由稳定 ID 表决定，退休成员不能回落
到旧 base；Blueprint 节点表保留业务顺序与精确身份。旧根保持不可变，普通 root clone
只共享根，单成员更新记录实际路径复制。内部 ordinal／tombstone 不进入原作者 JSON。
新插入不能复用 retired ID；restore 必须明确恢复原身份与顺序，不原地清理历史租约。
当前结构 Command 不因容器就绪而提前接受新 delta；其持久准入属于 P2.2。
当前 UI 全节点迭代仍逐 ID 查询，不宣称所有读取已变为可见规模成本；声明与 group
的整表复制仍待 P2.1b，空间／邻接与可见投影仍待 P2.3。

P3.0a 固定纯对象 codec，不接当前 writer／recovery，也不把未来 capability 加进产品支持
列表。不可变 EntryId 与原 Command／ChangeSetId 分开，栈节点链接与 entry 内容分开，
发布上下文不能通过覆写同一个 EntryId rebase。LegacyBlob 仅表示精确完整基线的引用，
新 checkpoint／frame 不复制全文或历史 seed。codec 的局部结构校验不证明引用闭包存在、
领域语义、权限或耐久；这些门随 resolver、历史、WAL 和迁移接线逐项完成。

当前迁移仅支持 v1 到 P1 的 UI capability，并拒绝已升级项目再次迁移。P3 后续必须通过
现有生命周期内核增加确切 v2 到 v2 能力升级及旧 P1 reader 拒绝，不能只添加能力常量。

## 首批验证记录

P3.0a 的[对象 codec 合同](../../project/docs/history-objects-codec.md)经独立 Astra／high
源码审查，无剩余源码阻断。九组共享用例实际在 Native public integration、真实 headless
Chrome Wasm integration 和原 Native lib 三个入口执行通过；这是同一组九例的跨入口验证，
不是 27 个独立用例。原全 lib Wasm 测试编译被既有 native-only `pollster` 调用阻断，
改用现有依赖支持的独立 public integration target，没有修改旧 suite 或新增依赖。

P2.1a 的 Native 完整库结果为 definition 73 passed、Blueprint 109 passed、
UI 104 passed／2 ignored；新增六例在 Chrome 实际执行为 4／1／1，全部通过。
其后新增的 embedded group-only 编码回归在 Native／Chrome 各 1 passed；两次真实
nodes_move 令节点精确返回基线，但 group 由 f32 累加留下差异，必须拒绝错误的原字节
快径，完整 canonical 与独立 flat reducer oracle 相同，旧租约与两条 Undo 也保持精确。
P1 hot／session／runtime-equivalence 三个 integration 入口各 1 passed，另保留 1 ignored。
领域 all-targets、默认 features Native App all-targets、Wasm App lib／bins 均通过；
App 自动保存后继续编辑 Controller 回归实际命中一例并通过。workspace fmt 通过。
这些检查没有被记作真实 Native/Web Editor 交互，App 候选与运行证据另行登记。

原编译错误与测试失败日志保留。P3 首轮为测试 seed 类型错误，损失为零地转换到 u128；
P2 的接缝编译窄修保留原断言。新 Blueprint 顺序测试曾错误地假设空图含默认节点，
独立核对真实 fixture 后改为显式空图断言、完整成员数量与全部 ID 顺序比较，production
未因此放宽。测试修复与每次源码 SHA 分别记录，不将失败尝试覆盖为通过。

新格式登记保留全部旧条目，新增的八个 codec-only family 使用实际嵌套 header，
没有虚构 `schema_id` 或开放 production capability。静态检查器审查曾发现 Serde
snake_case 属性可被注释伪造的漏报，已改为实际 attribute token 匹配并新增拒绝反例。
独立 Astra／high 复现原坏例已被拒绝，r3 完整静态检查通过：108 个 family／108 个
header type，保留全部原 self-test，新增 31 个 nested-source 坏例、5 个登记形状坏例，
registry 负例总计 26 个。文档、依赖政策、workspace fmt 与 diff 检查通过。

P3.0a 的 `8a2b204b` 包含四个 codec／测试文件、机器登记与严格检查器，以及相关说明。
没有修改当前生产 OperationHistory、会话接受、保存、恢复、迁移或 capability 支持列表。
该提交没有混入当时的 P2 工作树增量；P2 Native/Web 候选以它为基线并单独冻结来源。

当前本机证据入口为 `/Volumes/App/codex/cell-large-document-p2-p3-20261025`：
`p3-core/qa-result-r2.json`、`p2-qa-tests-pre-runtime-r5.json`、
`p3-source-review-r2.json`、`p2-source-review-r5.json` 和 `p3-registry/`。

## P2.1a 实际运行与独立收口

精确候选基于已提交的 P3.0a `8a2b204b` 加 r6 的十一份冻结文件；不是复用旧 P1 binary。
Native/Web/CLI 均保留默认 features，使用同一锁定源码和显式 release profile。签名后的
Native 主程序 SHA 为 `f0bb905992f6a04e201883b1fdde64dab273f06ca40bfae835d12c1fdfe36735`，
UUID `439631DC-DB6F-3C07-8F43-878E0663EF72`，深度严格签名校验通过。
Web 实际 Wasm 为 `cell_editor-2b5296d804d454ad_bg.wasm`，SHA 为
`eb34f408f8662506314f59e78862e3fd45d695af885e950276ca4a7f4e6f1d0d`。

| 实际门 | Native | Web |
| --- | --- | --- |
| 作者输入与取消 | 真实 Draft／Escape，作者 cursor 保持 0 | 正式导入与打开，Draft／Cancel 无 accept、Saved 不变 |
| 三次作者确认 | P2-ONE → 指定节点 X120→240 → P2-TWO，cursor 1／2／3 | 相同三项实际确认，cursor 1／2／3 |
| 历史 | Undo2／Redo2，cursor 4…7，每步同源码 CLI 后像核对 | Undo2／Redo2，cursor 4…7，每步实际 accept／receipt 与后像核对 |
| 保存与重开 | 完整保存／恢复 ACK 后正常退出，新进程打开项目及 Main | 完整 Save，页面 reload 后经打开项目选择器重新打开 Main |
| 冷态可见值 | 真实 Inspector 为 P2-TWO，两进程正常 exit 0 | 真实 Inspector 为 P2-TWO，冷开 Preview→Design 后再次 Draft／Cancel，Saved 不变 |

Native 最终、Native 冷开、Web 最终和 Web 冷开四份完整 Saved 正文均为 2,173,821 字节，
SHA-256 均为 `096764881546d6d7ea218bf72291fb893c91f2333ea76ea4a9ca693007f8a79c`，
逐字节相同。独立完整解析树递归比较保持类型、数组次序与 f64 bits，仅课题文本和指定
节点 X 两处变化。逐步分页 snapshot 只作相应后像证据，不代替完整正文比较。
这不是独立 Rust canonical producer 的运行 oracle；canonical 语义另由上述领域差分回归验证。

Web 的实际路径保留以下限制，不回写成理想化流程：

- 返回设计时曾出现灰色只读／资格问题；Escape 清焦点并正式重选 Design 后恢复，
  根因未唯一归属。两次没有 Command 的输入先核已存状态后保留，不计为成功或未知写重发。
- 历史动作没有普通属性的 UI observer endpoint，使用真实 accept、精确回执 cursor 与
  可见／正文后像证明；七个正式动作观察窗口均无 Core／observer dropped。
- Undo2 后存在一次正常文档 Save，之后 Redo 分支保留、两次重做各接受一次。
  不能将该路径称作没有 Save 交错；原始时序完整保留。
- 使用独立 profile／origin，但未采导入前空 DB 库存，不宣称该项证据。
- 编辑器画布／Inspector 目视不等于课件运行、声音、GPU 呈现、性能倍率或正式容量验收。

独立 Astra／high 复核结论为 `DATA_READY`，已重算十一份源码及实际 Native/Web/CLI
文件身份、原始接受日志、完整字节、全树预期差异、正常退出和原图。主代理也复看两端
冷态图与取消后态。原课件及旧验收包不变，专用应用、浏览器、服务器与 caffeinate 已回收。

证据在本机根的 `candidate-p2a-r6/`、`runtime/{native,web}/runtime-result.json`、
`p2a-final-qa-handoff.json`、`p2a-independent-runtime-review.json` 和
`p2-r6-test-delta-result.json`。本项不声明 P2.1b／P2.2–P2.4 或 P3 生产接线已完成。

## 前置证据与限制

P1 的三项既有 UI frontend 测试失败已在未优化基线隔离复现，详见
[层级分配优化记录](hierarchy-allocation-optimizations-2026-10-25.md#验证进度)。后续受影响
回归仍保留原断言，不将其隐藏或顺带改为通过。

Native／32 整窗请求流量及 Web 峰值的只读分析保留为独立证据：现有两轮数据不足以唯一
判定代码因果；Web 尾部与 Recovery 时序交叠，另有未归因的小幅固定峰值差异。本次不通过
关闭维护、过滤样本或扩大优化范围消除这些现象。
