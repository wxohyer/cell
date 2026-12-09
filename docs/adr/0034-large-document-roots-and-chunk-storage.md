# ADR-0034：大文档作者根、分块发布与受预算历史

- 状态：Accepted（P0–P6 方案已批准；实现按阶段验收，P0 不启用新格式或清理）
- 日期：2026-10-23
- 审查基线：`e2bb9cbd`，`codex/large-document-p0`
- 详细合同：[P0 冻结合同](../architecture/large-document-p0-contracts.md)
- 设计：[大文档编辑与存储](../architecture/large-document-authoring-and-storage-design.md)
- 阶段：[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)

2026-10-26 更新：用户取消旧项目格式兼容要求。本 ADR 中的兼容读取、旧恢复转换、双版本
能力升级及迁移退出要求由 [ADR-0035](0035-single-project-format-baseline.md)替代；共享根、
唯一作者、预算与故障保护目标继续有效。下文相关旧策略保留为实施过程追溯。

## 背景

当前部分 typed 命令能局部更新，但普通 UI 属性、完整回执/Inspector、隐式字节物化、跨 epoch
恢复历史 seed 和完整 Content/Catalog 发布会重新引入正文或历史规模成本。物理压缩降低字节
常数，不能消除全量逻辑编码、验证、复制与无限保留根。

既有 ProjectSession/Command/Domain Adapter/OperationHistory/Publisher 是演进边界。
通过新增 Editor 作者仓库、双历史、旁路保存或平台专属作品规则解决性能问题，会破坏已确认
未保存作品与 GUI/CLI/Agent 的同一执行语义。

## 决策

1. 沿用唯一 ProjectSession。不可变 owning root 同时涵盖宿主与附件关系；纯局部 effect 通过
   Project 原子安装作者、cursor、历史及恢复待写状态。P1 先用已有 sparse overlay 与 UI
   属性 overlay 实现最小合同，P2 在合同后替换持久集合/分页结构，不等待全量数据结构重写。
2. 接受回执与展示投影分离。前端只读来源绑定切片/lease；完整 Diff 以小值或不可变结果引用
   返回，不截断。显式、有预算 materialize 服务保存/导出/编译兼容；普通热查询、比较和日志
   不触发全文编码。投影失败不撤销已接受结果，不重试原写入。
3. Undo/Redo、WAL 与长期版本共享不可变条目/根引用，各有独立预算和生命周期。P3 的
   `BodyRef` 先支持一次完整 LegacyBlob，P4 再扩展 ChunkedDocumentRoot；每帧不复制正文
   或全部历史。Preserve、UndoSave、保存 tail 与 saved-through 的现行语义保持。
4. 目标采用版本化分块正文与分页 Catalog。P4 的 Content 改为有身份/版本的受管描述或包根；
   完整领域 JSON 是显式导入/导出或带精确来源的派生镜像。兼容阶段保存仍 O(B)，不提前
   宣称局部保存。5k/10k 与 20/100 MiB 作者正文在 P4 通过整组容量能力正式开放。
5. 快速可编辑根需受控 Session 或本机可信验证来源；来源绑定 schema、validator、预算及
   依赖版本。陌生/失效来源先有预算完整验证。hash/Merkle 不证明语义或授权；保存与重开
   维护同一不变量，局部验证证据复用经过差分回归。
6. 自动/近期保存版本采用滚动条数、时间与唯一字节预算；命名/pin、当前、Undo、精确引用、
   active readers、Pending/Unknown 均为独立保护根。首版默认 Undo 1000 条/64 MiB，近期
   保存版本最近 10 个且 24 小时内、账目唯一逻辑字节至多 256 MiB；每账目闭包内去重、
   仅扣 live 基线，跨账目共享不同时免单，全局报告再去重。完整默认表见 P0 合同。
7. GC 是 Project/db 的受审阅维护命令，使用原 writer lease、完整 reader roots、写屏障与
   可恢复 quarantine/sweep。Native 进程与 Web Tab/Worker 同合同，心跳超时不证明可删除。
   未决结果无 TTL；终态结果索引与正文引用分离，详情过期不能把旧请求当未执行重放。
8. 最早的新持久语义是 P1 UI property delta，故项目门前移 P1：Manifest `format_version: 2`
   与 Head `schema_version: 2` 强制携带一致的 `required_capabilities`，首版仅要求
   `cell.project.ui-author-delta.v1`；旧 v1 reader 在写租约前拒绝。v2 reader 同样必须拒绝
   未知必需能力；P3 再追加 history-roots/WAL 能力，P4 追加 chunk/catalog/Content/capacity
   能力，而非 optional 字段。具体键见 P0 合同第 4 节。P1 仍复用现有 ApplyDomainDelta
   容器与 legacy 正文，不提前实施 P3 共享历史/WAL；P1/3 的新语义不能隐藏在旧信封中。
   迁移经独立生命周期 Command、staging、原子根切换与备份/回退；两个信封切换中的合法
   半态仅由验证原 intent 的专用 migration-recovery Command 在唯一 lease 下修复，
   普通打开与未知 capability 仍拒绝，不能把恢复入口堵在不可完成的双文件一致性检查之外。
   迁移和清理分别验收。原作品格式切换/真实历史清理需要确切候选、保留集合和用户授权。

## 对当前格式基线的限定替代

以下是目标决策的替代映射；对应阶段源码、登记和消费者门禁通过前，旧文档仍描述当前产品。
不能因本 ADR 已采纳，就把尚不存在的新 loader、迁移入口或安全 GC 写成已实现。

| 旧约束及具体位置 | 本 ADR 的替代范围 | 继续保留的约束 |
| --- | --- | --- |
| [格式基线](../architecture/format-baseline.md)开头与“保持的作品合同”：所有已登记格式 v1、无旧 decoder/显式迁移 API/opt-in | P1 先为新领域 delta 建项目 v2 能力门，P3/P4 为实际变化的协议/schema 演进；显式迁移当前支持的 v1 项目 | 完整身份、必填版本、严格当前结构校验；不恢复已退役 RON/旧代际模型 |
| [根 README](../../README.md)“工作区”后的统一 v1/不提供转换或迁移说明 | 新能力验收后更新当前支持范围及迁移入口 | README 只报告可验证事实，不把设计状态当发布状态 |
| [工程容器](../architecture/project-container-format.md)“目录结构”中的 Content 完整作者文件、末段无迁移 | P4 Content 采用受管描述/包根；完整 JSON 显式导出，外改经 Command | Content 路径不是 AssetId；Project/Adapter 是唯一作者入口 |
| [项目状态格式](../architecture/project-state-format.md)当前版本与旧迁移接口删除说明 | 引入新版本 history/WAL/root/index 与受控当前基线迁移 | Head 原子发布、恢复前只读检查、单写者与同一提交/重开不变量 |
| [Project README](../../project/README.md) Manifest/Catalog/Head/Session/journal 均 v1、无升级入口及永久历史说明 | 以已登记新 envelope/能力演进；长期版本与终态结果按政策保留 | 结果未知不重试、Applied 耐久意义、权限/身份/完整 Diff 与作者来源 |
| [db README](../../db/README.md)当前版本/旧转换器退役 | 新 Catalog/BodyRef/历史对象按所属 codec 版本化 | db 不执行图业务；storage 不理解资源/格式；旧 raw/压缩逻辑身份不变 |

schema 版本、项目发布 generation、EditCursor、AssetRevisionId、派生 stamp 与诊断报告版本
保持各自语义；不重新引入全局 `format_generation` 来代替所属 codec 校验。
项目 envelope v2 与强制能力键由本 ADR 定义，P1.0 登记项目门与 UI delta 边界；HistoryRoot、
WAL 及 chunk/page 等对象的字段/所属 codec 版本仍由 P3.0/P4.0 对应合同提交补齐机器登记。
必须同步真实旧程序拒绝测试，不能用仅检查版本常量替代。

P1 前置审查确认：旧 `ApplyDomainDelta.delta` 是 opaque JSON；恢复 preflight 和 retained
history 打开不会执行领域 transition。严格 NodeDelta/EmbeddedWorking 只能在实际回放时
拒绝新 UI variant，不能证明项目在旧 writer 下安全。旧 SetWorkingCopy/RecoveryCopyPatch
需要完整镜像、CRC/字节重组，不能作为维持局部成本的现成替代。P1 因而先完成最小能力门、
明确旧 delta 兼容及升级故障验收，再开放新 variant 的正式接受；不是在 P0 实施新格式，
也不因该前置调整而自行增加整体预算。详见 P0 合同第 2.4 节。

## 与既有 ADR 的关系

[ADR-0029](0029-editor-input-command-authority.md)的 Input、Draft、Command 和唯一作者
边界不变；[ADR-0030](0030-memory-first-editor-authoring.md)的 AcceptedInSession /
RecoverySynced / Published 分层及保存 tail 不变；
[ADR-0022](0022-project-publication-and-resource-lifecycle.md)的原子发布、完整闭包与恢复
保证不变。本 ADR 演进其内部存储与保留方式，不使内存接受等同耐久发布。

## 后果与验收

需要改造所有 Content/资源版本读取消费者、旧 reader 拒绝路径、可信验证来源、历史/结果索引、
跨进程/Tab reader lease 与故障恢复。当前 Publisher 的 parent Head 链用于 outcome proof，
须先提供独立终态证明与过期防重合同，再允许历史根回收。

P0 仅产出合同、清单与观测基线。每阶段报告源码/编译、自动测试、真实 Native/Web/CLI、
GUI 回显、保存重开、逻辑/物理字节和未验部分；仅 wasm 编译、纯容器 microbench 或一次目录
下降不代表端到端通过。正式原项目切换或历史清理之前，展示已验候选、可恢复备份、保留集合、
预计清理量和回退路径；日常可逆实现与隔离副本演练沿已批准范围自主推进。

## 不采用的替代方案

增加线程池、全文缓存、release profile 或物理压缩可以减少常数，但不能替代局部事务与有界
保留。整 JSON 固定字节切块会受插入偏移放大，不能独自承担长期领域索引。每个字段独立物理
文件会放大元数据/I/O 成本。Editor 自有 Undo/持久化或第二个 Worker writer 破坏现行权威，
均不采用。物理 packing 在对象图/GC 成立后按测量决定，不作为本期正确性的前置条件。
