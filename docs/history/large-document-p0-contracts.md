# 大文档 P0 冻结合同

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

> **历史阶段合同。** 保留用户授权与当时的 P0–P6 冻结边界，不用于判断当前工程的
> 版本、历史上限或迁移支持。现行入口见[文档分区存储](../architecture/document-scoped-project-storage.md)和
> [格式基线](../architecture/format-baseline.md)。

状态：P0 设计合同，2026-10-23。用户已批准 P0–P6 实施；本文冻结后续实现边界，
不表示新作者接口、持久格式、容量或清理能力已经上线。源码基线为
`e2bb9cbd`，工作分支 `codex/large-document-p0`。P0 的诊断实现和实际测量另行验收。

本合同细化[总体设计](../architecture/large-document-authoring-and-storage-design.md)与
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)，由
[ADR-0034](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0034-large-document-roots-and-chunk-storage.md)记录长期决策。
[输入、Command 与作品权威契约](editor-interaction-command-contract.md)及
[ADR-0030](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md)继续有效。
下文的合同名表示职责与数据，不宣称已有同名 Rust 类型或 wire 字段。

## 1. 当前事实、目标及生效阶段

| 接缝 | 基线事实 | 冻结的目标 | 首个验收阶段 |
| --- | --- | --- | --- |
| 作者正文 | `ProjectWorkingCopy` 托管 `ProjectDomainWorkingState`；部分操作支持 typed delta | 同一会话托管完整 owning root，UI 属性与嵌入图共享宿主身份和关系 | P1 |
| 字节投影 | `ProjectDocumentBytes` 的 `Deref/Serialize/PartialEq` 可能触发全文编码，`OnceLock` 随旧 root 存活 | 显式、有预算、可退役的物化；普通热操作不得隐式编码 | P1 热路径，P2 接口收口 |
| Blueprint 规模 | 整个 definition 累计 64 图、4096 节点、16384 连接/端口；文本 16 MiB、声明 4096 | 新能力显式支持 5k/10k 和相应边、端口及大正文 | P4 |
| UI 规模 | 作者正文 8 MiB，UI 节点 10k、depth 128；不等于附件 Blueprint 可有 10k 节点 | 宿主和全部附件预算分别计数并累计，统一能力发现 | P4 |
| 历史 | `HistoryLimits` 默认 1000 操作、64 MiB 估算字节；完整回执与恢复种子另有存储 | 不可变条目与历史根共享，独立预算与结果保留 | P3 |
| 正文/目录 | 现行格式 v1、完整 Content 正文与 Catalog、严格当前 codec | 新领域 delta 的项目 writer 能力门先行；Legacy 正文引用后接入，再扩展分块正文与分页 Catalog | P1 能力门 / P3 / P4 |
| 保留/清理 | retention 报告不等于安全 GC；archive/parent 链仍参与结果证明 | 可审阅政策、完整强根、跨读者租约、可恢复回收 | P5 |

源码依据：`project/src/working_document.rs`、`project/src/domain.rs`、
`project/src/session_edit.rs`、`project/src/session_recovery.rs`、
`project/src/session_save.rs`、`project/src/publication.rs`、
`db/src/operation_history.rs`、`blueprint_definition/src/data.rs` 与
`editor/ui/README.md`。当前实现中的字节估算、固定大小数组或进程缓存，均不能直接当成
新格式的完整内存、唯一对象或全项目磁盘预算。

## 2. P1 最小 owning root 与局部 effect

### 2.1 所有权与身份

Session 在现有 `ProjectWorkingCopy` 内托管唯一不可变 owning root。UI owner 同时涵盖
UI 树/属性、Inline Blueprint、Shared 引用、Plot 绑定和资源/声明来源；附件不是第二个
可写文档仓库。独立 Blueprint、Library 与嵌入图使用相同纯领域 reducer，经各自 owning
Adapter 验证宿主约束。Editor 只能获得只读切片、租约与可丢弃 Draft。

一次读取或候选至少绑定 ProjectId、AssetId、Session 身份及其生命周期、确切作者 root、
EditCursor/作者文档 revision；图/节点等子对象继续携带 Definition/Graph/Node/Pin 等完整身份。
精确保存来源另带 AssetRevisionId 和 PublishedRevision。root identity 是 Session 为不可变
状态提供的定位依据；不新增由前端维护的作者 revision，也不能把内容 hash 当作权限证明。
不同项目、不同 owning asset、重开 Session、同名库不同来源均不得复用同一裸 ID 缓存项。

### 2.2 查询、准备和安装

| 合同 | 输入与输出 | 不变量 |
| --- | --- | --- |
| `read_slice` | 精确 root lease、稳定成员 ID、字段/页选择、响应预算 → 有来源的不可变切片 | 不返回可写全文；分页有完整范围、续页与结束证明；单页不能用于推断完整权威 Diff |
| `prepare_effect` | 原基线、当前权限上下文、语义意图、精确旧值、预算 → 纯候选 effect/依赖集合 | 不写 root、历史、dirty、恢复或存储；失败保留原态 |
| `transition` | 原 root、完整 forward/reverse effect、依赖版本 → 新 root | 复用稳定身份；校验旧值/目标/关系；Undo/恢复不重跑非确定算法或重新分配 ID |
| `accept` | Project 复核候选基线、权限及预算预留 → 原子安装 | root、EditCursor、history entry、待恢复记录全成或全败；无第二写者 |
| `materialize` | 精确 root、用途、输出/临时内存预算、取消信号 → 完整编码或有界流 | 明确 O(B) 边界；取消和失败不改作者；普通查询、相等比较、日志不隐式调用 |

effect 包含原 command ID、base root、完整目标、实际 read dependencies、before/after 小值或
不可变对象引用、正反语义 Diff 和失效范围。大型字段只引用有预算对象，不在 JSON 数字数组里
反复嵌入全文。no-op 必须证明 root、领域、依赖与完整 Diff 均未变化；空 Diff 本身不是证明。

局部验证依赖已验证的原 root：geometry 检查目标与有限数值；普通字段检查类型、范围和直接
关系；拓扑与签名检查实际受影响闭包。Plot/Shared 关系由 owning root 的来源与索引维护，
不能仅以“含 Plot/附件”触发全文回退，也不能跳过它们的约束。未知或失效验证来源按第 5 节处理。

P1 使用已有 immutable base + sparse overlay，加 UI 属性 overlay 与宿主关系索引；它不要求
先完成 P2 分页集合。P2 在同一查询/effect 合同后替换稳定 ID、顺序、tombstone、节点/边和
声明索引的表示。高扇出变更、大子树删除的成本可随真实依赖闭包增长，不能声称所有命令 O(1)。

### 2.3 显式物化与兼容路径

物化用途固定为保存兼容正文、显式完整导出、导入/迁移验证、编译/运行准备以及尚未完成迁移的
已登记兼容调用。调用方须报用途和 byte/work budget；超限返回有作用域的预算错误。
小属性热路径的物化/全定义验证/全历史克隆次数必须为零，不能因缓存命中而掩盖一次隐式全文请求。
未迁移的结构操作可显式 fallback，须有原因、输入规模、物化计数和预算，不计入普通属性通过范围。

完整字节不附着于每个历史 root 永久驻留；物化缓存独立受预算控制，可按精确 root 重新产生。
canonical codec 继续由 owning Adapter 唯一定义，现行 schema 1 导出保持两空格 JSON、稳定字段/
map 次序和业务数组顺序。typed/兼容/Undo/恢复导出必须语义一致；统一 codec 不代替局部 effect。

### 2.4 P1 新领域 delta 的持久兼容前置

P1 UI property delta 是新的持久语义，即使它仍放在现有 `ApplyDomainDelta`、RecoveryFrame
或 schema 1 的作者正文之外。旧 `NodeDelta` 的 `deny_unknown_fields` 和
`EmbeddedWorking::locate/transition` 能拒绝错误执行，却不能证明旧程序在取得写租约前拒绝：
`ApplyDomainDelta.delta` 是 `serde_json::Value`；`session_recovery::preflight` 只解码外层
RecoveryLog；`session_refs::decode` 读取 retained Undo/Redo；`history::open` 通过
`ProjectChangeSet::from_recovery_record` 与 `OperationHistory::from_entries` 安装历史，
不预先执行每条领域 transition。拒绝可能直到 Undo/replay 才发生，普通打开/其它写入已经通过。

因此 **P1 在首次接受会进入 recovery/history 的新 UI delta 前，就必须建立第 4 节的项目 v2
writer 能力门**，不能等到 P3。不能仅保留旧 working schema key、换一个 key，或增加旧程序
会忽略的 JSON 字段来声称兼容。新 reader 必须显式兼容现有 Blueprint delta；若沿用原 working
key，只能在项目必需能力门保护下严格分派旧 payload 与新 UI variant；若改变 key，先完成
同 owner 的确定性旧历史 schema 适配，不以空历史、byte fallback 或重新分配 ID 掩盖不兼容。

已有 `SetWorkingCopy` 的历史镜像仍含完整 before/after；`RecoveryCopyPatch::between/apply`
读取完整 bytes、计算全量 CRC 并重组正文，回放后成为 bytes 状态。复用这些现行实现不能保持
局部热路径成本；另建增量字节绳/CRC 索引也不是 P1 最小方案。采用新能力门后仍复用现有
`ApplyDomainDelta` 和 typed transition 容器承载局部 effect，不提前引入 P3 的共享 Entry、
HistoryRoot 或 WAL v2。旧 seed/兼容保存的成本继续单列，不能把 P1 宣称为全生命周期 O(变化量)。

P1.0/1.2 的接入顺序固定为：只读检查原项目/未决事务 → 显式升级命令冻结并保护当前作品、
Undo/Redo 和有效恢复材料 → 在唯一 writer lease 下耐久安装 v2 信封与必需能力并复核重开 →
失效旧 prepared/来源/writer epoch → 才允许新 UI delta 的作者接受、恢复同步和保存。
仍有效的旧 writer 必须先正常释放或可靠 fencing；不能绕过已有租约。Unknown 先 reconcile，
失败不发布新 delta、不丢已有作者或历史。缺少该能力的现行项目可继续已有兼容路径，但不得
写入新 variant，也不计为 P1 增量门禁通过；不得临时关闭恢复或撤销来绕过能力门。

必测旧 P0 reader / 新 P1 writer 矩阵：未保存但已 flush 的新 delta、保存后 retained history、
跨兼容 fallback 的 Undo/Redo、冷重开和升级半态。旧程序须在普通作者打开/恢复写入前明确
拒绝，作品/Head/恢复材料不变；新程序须保留旧 delta 的完整含义、稳定身份和可撤销性。
Source review 不代替旧二进制实测；能力门验收前只允许纯 effect/codec/fixture 前置工作。
本节是 P0 合同的风险收口，不在 P0 实施升级，也不授权切换原项目。

### 2.5 P1 实施定标（2026-10-24）

本节记录 P1 实施中已明确的预算与展示成本边界，不改写 P0 的诊断结果，也不表示 P1
构建、运行或性能验收已经完成；当期证据见 [P1 实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)。

| 操作或交付 | P1 硬上限与行为 |
| --- | --- |
| `ui.property_set` | 持久 effect 不超过 64 KiB；完整正反 SemanticDiff 的组合编码不超过 128 KiB |
| `ui.properties_set` | 原 1–256 项、参数 64 KiB 与持久 effect 64 KiB 限制保持；完整正反 SemanticDiff 的组合编码独立限制为 1 MiB |
| 常规接受回执 | 整个 inline 回执不超过 16 KiB；超过后返回精确结果引用，完整 Diff、诊断与结果来源通过受预算读取交付，不截断 |
| UI 正文与容量 | 8 MiB 正文、4 MiB 累计文本、10,000 节点、depth 128 和每节点 128 attributes 保持；本次不开放 P4 容量 |

正反 Diff 组合按紧凑 JSON 实际编码字节计量。单字段与批量使用不同门槛的依据是：两个普通
Label 交换名称时，保留原 `NodeUpdated` 完整语义的正反 Diff 已实测为 191305 B；不能为
压低回执删掉其属性、affordances 或其它真实元数据。已有 Blueprint move batch 也采用独立
delta/Diff 预算。1 MiB 只定标 UI 原子批次的完整 Diff，不扩大 effect、正文、文本或节点预算；
超过相应 Diff 门槛的操作走已登记的完整 Adapter 回退并记录原因，不计入增量通过范围。

普通 Blueprint move 及其 Undo/Redo 在 P1 热路径中也不得复制整个 selected graph。
前端使用独占、可丢弃的图展示 cache，以已消费接受结果和精确 root lease 提供的局部 geometry
patch 更新；Project 仍拥有唯一作者正文、Revision 与历史。已发出的旧 immutable snapshot 和
旧 root 读取必须保持自洽，不得原地修改共享快照，也不得用 `Arc::make_mut` 的整图复制掩盖
热路径成本。冷打开、切图时构建整图投影另列成本；P2 的空间索引、可见集合与 LOD 不提前。

独立验收须观察完整正文请求、codec、Definition/Layout/history payload clone、全定义验证以及
selected graph clone；普通 property → move → property 与对应 Undo/Redo 的这些热计数均须为零。
局部 patch 的实际节点、group 与字节工作量单列；没有相应索引或运行测量时，不由零 clone
计数推导所有查询、绘制或依赖闭包均为 O(变化量)。共享快照、来源冲突或投影失败必须明确
退休/重读投影，保留已接受事实且不重发 Command；普通受支持 move 不能以常态完整回退代替
graph clone 零门。

Diff oracle 分别遵循其已发布合同：新 UI 属性的正反 Diff 与完整 owning Adapter 严格一致；
Blueprint move 保留 P0 已有的局部位置/presentation Diff，不重新携带全文 attachment 镜像。
其验证须同时满足 fresh-cold 既有 typed reducer 的正反 Diff 等价、完整 canonical 正文等价，
以及完整持久变化覆盖：按确切 before/after presentation 和完整身份重放后，其余正文、关系、
声明与绑定不变。完整 Adapter 的额外 `ui.attachment`、`behavior.attachment_record` 或
`behavior.graph_record` 只能在证明其内容正好由相同局部变化推导后视为重复投影，未知差异
仍须失败。查询裁剪/摘要函数不能参与权威 Diff oracle；所属 root/revision/lease 和实际
geometry/presentation 投影仍须失效或重绑定，不能把未重建的完整镜像宣称为当前正文。

## 3. 小回执、来源租约与投影

最小接受回执包含 command ID、Project/Session、from/to EditCursor、PublishedRevision、
受影响 document root/revision、结果状态、history cursor/canUndo/canRedo，以及完整 Diff 的
inline 值或 `ChangeSetRef`。常规小命令首版 inline 上限为 16 KiB；超限转精确结果引用，
不能截断 Diff。引用读取按原 request/result/root 绑定，分页包含覆盖范围、摘要与结束标识。
这个 16 KiB 是接口目标，不是把现有大回执静默截短，也不代表 P0 已实现。

`AcceptedInSession`、`RecoverySynced`、`Published` 和原 `Applied` 保持各自耐久含义。
接受成功先被消费，再异步构建图/Inspector 投影；投影失败报告“已接受、视图待恢复”，重读
原 root，不能把命令改报失败或自动重发。切图后的迟到成功仍更新原项目状态，不覆盖新选择。

来源 lease 保留精确 root 与所需对象的强根，单独承载读取主体、范围和到期/撤销状态。lease
不授予写权限；每次 Command 重新验权和基线。geometry/value/topology/signature/binding/
presentation stamps 只失效派生投影，不产生新的作者权威。Inspector 只取选中字段及相关声明/
库签名切片；geometry 变化不重建全定义声明和绑定验证。

进程内只读 `Arc` 只能保护内存，不能自动保护磁盘对象；P4 持久读取及 P5 GC 使用第 9 节的
Project 级 reader lease。全文兼容回执接口在迁移期必须显式版本化，不能改变旧客户端字段含义。

## 4. P1 项目能力门、P3 BodyRef 与 P4 扩展

`BodyRef` 表示不可变正文的持久位置，不包含可变作者状态；`RootDescriptor` 组合正文、
published 基线、作者 cursor、HistoryRoot、恢复高水位、结果索引及必要来源依赖。

| 表示 | 必需信息 | 成本及拒绝行为 |
| --- | --- | --- |
| `LegacyBlob` | owning Project/Asset、领域 codec/schema、逻辑 byte length、内容摘要/BlobId、完整声明来源 | P3 一次写入完整基线可 O(B)；后续 frame 引用，不再嵌入全文或 history seed |
| `ChunkedDocumentRoot` | owning 身份、root codec/schema、根对象引用、逻辑规模/长度、目录索引与依赖闭包 | P4 按已验证索引加载页；未知种类/版本、缺块、错 owner 或摘要明确拒绝 |
| `HistoryRoot` | 不可变 EntryId 索引、Undo/Redo 顺序与分支、当前位置、条目/对象预算 | effect 实体只保存一次；多个 checkpoint/epoch/栈根引用同条目，不复制 Vec 深正文 |

逻辑字节长度、物理封装长度和驻留大小分别记录；压缩只改变物理表示，不改变对象身份与预算
校验语义。弱缓存、历史元数据 parent 和强正文引用必须类型化区分；不能从 parent 链自动保留
全部祖先正文。对象闭包枚举属于 Project/db 与领域 codec，`cell_storage` 不理解图或 History。

P3 checkpoint 冻结作者、Undo/Redo 和恢复状态，但不推进 saved-through；WAL frame 只记
连续 seq、command/effect ref、必要新对象、长度/校验与 epoch。恢复验证最大连续完整前缀后
一次安装，不能跳过中间坏帧继续重放。覆盖前缀只在新 checkpoint 耐久且重开验证后退役。
P3 不进行跨版本全局 GC，也不宣称 Legacy 正文保存变为增量。

最早的新持久语义从 P1 UI property delta 开始，因此项目级强拒绝门前移到 P1：**Manifest
`format_version: 2` 与 Head `schema_version: 2` 先行，Content 仍为现行完整 JSON**。
两个必读信封都包含强制、排序、无重复的 `required_capabilities`；彼此须一致并绑定同一
Project/root 发布。P1 仅要求 `cell.project.ui-author-delta.v1`；不提前宣称共享历史、WAL v2、
BodyRef 或分块正文已实现。P3 才在同一信封上追加 `cell.project.history-roots.v2` 与
`cell.project.wal.v2`，只支持 P1 的 reader 因未知必需能力拒绝。普通打开对未知必需能力、缺字段或
不一致全部在取得 writer lease/普通恢复写入前拒绝，取得租约后再次复核。能力名称是本 ADR 冻结的目标协议，
P0 不把它加入当前机器登记或产品支持列表。

Manifest 与 Head 不假定能跨文件原子替换。Native 在两者切换之间崩溃可能留下一个已支持的
合法迁移半态；这不是普通作者打开成功。唯一例外是**显式 migration-recovery Command**：
先只读验证原迁移 intent、确切 before/after 身份与摘要、已支持旧/新 envelope 及其完整闭包，
再取得唯一 writer lease、复核 intent/根没有变化，幂等完成或回退原迁移；恢复完成前不接受
普通作者命令。未知必需能力、无有效 intent 或不匹配半态仍拒绝，不尝试猜测/补造格式。
迁移 intent 必须在第一次可见信封修改前耐久写入；两个信封每次写/flush 前后 kill 均是强制门禁。

P4 保持该项目 envelope v2，增加 `cell.project.chunked-documents.v1`、
`cell.project.paged-catalog.v1`、`cell.project.content-descriptor.v1` 与
`cell.project.large-author-capacity.v1` 必需能力；仅支持 P3 的 v2 reader 因未知必需能力拒绝，
不需猜测正文类型。`BodyRef` 变体和其独立 codec 仍严格校验自身版本，必需能力不能代替解码。
新增不兼容 envelope 字段时仍须另行升其 schema；不能把未来任意结构都塞进 v2。

当前可复用拒绝入口已经存在：`db/src/project_layout.rs::ProjectManifest::validate` 对
非 1 `format_version` 拒绝；`project/src/publication.rs::validate_head` 对非 1 Head
schema 拒绝；`project/src/open.rs::open_with_read_admission` 和
`project/src/web_session.rs::open` 均在获取写租约前执行 Manifest 与 managed preflight，
随后再复核。P1 必须以这些现行 reader 的实际拒绝测试证明没有写入；不能仅靠 recovery
header 让旧 writer 可能忽略新日志。v1→v2 是独立项目迁移，不能先写 v2 历史再补版本门。
新 reader 仅为这次迁移显式读取现行 v1，不恢复所有历史 decoder；旧 ancestor 元数据需受控
版本解析，不能因此把新 root 伪装成旧格式。P1 仅登记其项目 envelope/能力门与 UI delta
边界；其余 HistoryRoot、WAL、descriptor/page 字段布局与新 codec 的机器登记仍在
P3.0/P4.0 完成，不再重新选择是否需要项目级拒绝门。

## 5. 可信验证来源与预算层次

### 5.1 信任规则

快速打开可编辑只接受两种来源：当前受控 Session 已验证并产生的确切 root；本机可信验证记录
绑定且仍有效的已完整验证 root。记录至少绑定 Project/Asset/root 完整身份、schema/validator
版本、能力与预算策略、关系依赖版本。记录由受控验证器产生，不能从项目自带 stamp 直接接纳。
Merkle/hash 证明“读到指定字节”，不能证明领域语义、依赖完整性或当前权限。

陌生导入、外部修改、缺失/失效记录先进行有预算、可取消的完整验证；完成前只展示已安全解析的
只读片段与进度，不接受作者命令。已有可信旧根的外改必须由系统比较真实根/页并验证差异闭包，
不能相信外部提供的 changed-pages 列表。缓存删除可以重建投影；可信验证依据删除会触发重新验证。
保存与重开验证相同持久不变量；未变化页的证明复用须经差分 oracle 和故障门禁，不能先删全校验。

### 5.2 独立预算轴

| 预算轴 | 必需计数/作用域 | 超限处置 |
| --- | --- | --- |
| 项目能力 | 所有 owner/附件的总节点、边、端口、图、声明、文本、逻辑正文与依赖规模 | 解码前准入并在累加解析时复核；错误报实际值、上限、作用域和能力版本 |
| 单页/单对象 | 压缩前后长度、字段深度、解析工作与单次分配 | 在解压/分配前检查，禁止超长对象伪装小引用 |
| 单事务 | effect、变化闭包、临时对象、验证工作、可逆历史与最低恢复空间预留 | 原子安装前拒绝；不接受后再删历史或丢恢复材料凑空间 |
| 单次响应 | slice/Diff/export 分页字节、成员数、cursor 寿命 | 返回有覆盖证明的页或预算错误；不把缺页当完整结果 |
| 并发工作集 | root/page/cache/encoder/Worker transfer 和作业临时内存 | 调度背压/取消、显式低能力，不能把 cache cap 声称进程 RSS 硬上限 |
| 保留与恢复 | Undo、WAL、checkpoint、自动版本、staging、Unknown 与 reader 根 | 分账并保护强根，默认值见第 8 节 |

GUI、CLI、导入、Undo、恢复、保存、编译和 Native/Web 必须从同一 Session/Adapter 能力取得
预算。平台可公开更低资源能力并拒绝，不能截断作品或私自放宽约束。加法/乘法采用 checked
计数；流式数据仍有累计逻辑预算、深度与 work budget，不能仅依靠单 chunk 大小限制。

P4 必须正式覆盖 1k/5k/10k 总 Blueprint 节点、单图与多图、约 1.1N/4N 连线，及
2/20/100 MiB 结构化作者正文；因此节点、边、端口、文本、嵌入宿主和导出预算必须作为一组
能力验证，不能只改 `DefinitionLimits.nodes`。100 MiB 是正文测试规模，不代表单属性允许
100 MiB inline 值。首版页目标 32–128 KiB，具体硬上限/分裂策略由 P4.0/P4.1 测量定标后
冻结到 codec；超大值使用有界 blob。P1/P2 保持当前正式限制，更大内部压力 fixture 明确标记。

## 6. Content、版本门与迁移

已选择目标合同：P4 新项目格式中的 Content 保存明确可识别、版本化的受管文档描述/包根，
精确指向权威正文 root。内建读取一律经 Project 的授权来源和 BodyRef，不以扩展名直接把
descriptor 解为旧 JSON。`AssetId` 不由 Content 路径决定。

“导出完整源文件”显式产生原领域 schema JSON；可选 JSON 镜像须带 materialized-through/root
来源，属于可重建输出。手工改 JSON 镜像不会静默改作者；变更经正式外改接收/导入 Command，
核原基线、权限、完整语义及新根。外部 descriptor 或块修改同样不能自行成为可信根。
兼容阶段 Content 仍为完整 JSON，保存仍有 O(B) 成本，不能宣称完成大正文局部保存。

迁移是同一 Command 系统中的独立生命周期命令：取得原根与 writer lease、预留预算、建立
staging、校验所有当前正文及拟保留历史、写新根/闭包、核语义/身份、一次切换可见根。
失败保留可打开旧状态；未知结果查询/恢复。迁移保留可验证备份或旧只读根，并先验收当前作品、
Undo、指定版本、精确 pins 与运行/导出；清理是后续独立 Retention Command。

P1 的封闭信封迁移已执行的领域准入、当前正文与有效恢复前缀检查，以及尚未覆盖的完整历史分支语义，见[迁移前的领域材料验证](../../project/README.md#迁移前的领域材料验证)；该阶段范围不替代上述长期迁移合同。

旧程序必须在写租约/恢复/作者写入前拒绝新格式；不能让它打开 descriptor 后覆盖。旧完整
schema 1 JSON 继续通过显式导入/导出支持，不恢复已经退役的 RON、旧代际 v1 或任意历史 decoder。
原项目切换只针对用户授权的确切候选；P0–P6 实施授权包含可逆代码、测试和隔离副本演练，
不等于授权立刻迁移原 Parabola、覆盖 r11 ZIP 或删除原作品历史。

## 7. UndoSave、保存与长期版本

普通编辑仍一次 Command/Transaction；Draft Update/取消不改作者、dirty、cursor、历史或 WAL。
Undo/Redo 通过同一 reducer、原身份、精确旧值与当前权限执行，不能任意回退全 Project 根，
误撤销后来无关修改。保存冻结 cursor，完成仅推进 saved-through；新 tail 保持 dirty。

| 操作 | 作者历史与版本语义 |
| --- | --- |
| `Preserve` 保存 | 保留当前 Undo/Redo 顺序和可撤销行为，不追加改变作者的 checkpoint，不清 Redo；发布/保存 metadata 单独推进 |
| 现行可撤销 Save / UndoSave | 保留现行保存 checkpoint 合同；Undo 恢复保存前的 saved baseline/dirty 关系且保住已确认作者正文，Redo 恢复该保存；精确行为由既有回归作 oracle |
| 手动普通保存 | 不自动变成永久版本；其发布根可进入第 8 节近期滚动集合，UndoSave 引用另受 Undo 强根保护 |
| 自动保存 | 同一发布协议与 saved-through，进入近期滚动集合；不无限永久保留每次保存全文 |
| 命名/固定版本 | 显式版本操作建立长期强根；自动策略不得删除，解除固定/删除须明确命令与审阅 |

保存频率不能改变这些语义。历史去重不得以重写全部 history metadata 实现；保存前后、
每次/每 10 次保存、Undo→保存→Redo、保存期间 tail 均为 P3 必测序列。

## 8. 首版默认保留政策

下表是已批准方案内的首版实施默认值，尚未在 P0 执行清理。调整由版本化政策和审阅结果公开，
不能悄悄改变已承诺保留的集合。数字按二进制 MiB/GiB；它们约束相应账目，不是全项目物理上限。

| 账目 | 默认值与顺序 | 保护/超限行为 |
| --- | --- | --- |
| 作者 Undo + Redo | 合计最多 1000 条且 64 MiB；两者先到为限 | 本账目闭包内去重、仅扣当前 live 基线共用页；单操作超限安装前拒绝，沿用现有操作准入语义 |
| 近期保存版本 | 当前根之外，手动/自动保存合计最近 10 个、且年龄不超过 24 小时、且账目唯一逻辑字节不超过 256 MiB | 三个限制同时满足；按发布 generation 从旧到新退出滚动集合，GC 另行验证；本账目闭包内去重，不能因同时属于 Undo/pin 就免单 |
| 命名/pin 版本、精确资源 pins | 不自动淘汰；单独展示唯一字节和共享量 | 不纳入可删除自动额度；占用使平台空间不足时拒绝新增写入/提示调整，不能删保护根凑 cap |
| 未覆盖 WAL | 256 帧或 8 MiB 新增逻辑 payload 触发 checkpoint；64 MiB 为未覆盖 payload 准入上限 | 达阈值调度 checkpoint；达上限背压/拒绝新的接受，已接受与 Unknown 不删除；首次 Legacy 基线单独计费 |
| checkpoint | 当前已验证 checkpoint + 切换中的前驱/候选 | 新根耐久并完成恢复验证后前驱才能退役；任一 Unknown 保留全部所需材料 |
| materialize cache | 每 Session 64 MiB 可驱逐缓存 | 超大合法导出用预算化流/作业临时空间，不能为缓存永久固定所有历史正文 |
| staging/维护预留 | 同时最多一个迁移/GC 执行作业；默认总临时空间 2 GiB | 按实际计划预留增量空间并可显式调高；不足在作业/作者安装前拒绝；不能挪用未知写与活跃读者根 |
| 终态结果详情 | 最多 4096 条且 16 MiB，最长 7 天，最早触及者进入过期状态 | 仅可退役已证实终态的详情；去重/过期证明独立，见第 9 节；Unknown 无 TTL |

**准入账目与全局展示分开**：Undo/Redo 和近期版本各自计算完整对象闭包、在各自账目内去重，
仅扣当前 published/accepted live 基线已拥有的页。一个历史块同时被 Undo、近期版本或命名
版本引用时，在每个受预算账目中分别计入；不能因“还有另一根引用”在所有账目里同时计为零。
全局磁盘展示再对所有强根的 union 去重，另报共享量与某根实际退出后的可回收量；各账目
保守费用不能直接相加成物理占用。live 基线变更或根退出前重新核账并预留，不能使已接受
操作事后超额而静默删历史。共享对象、压缩物理字节、对象索引/元数据与可回收但未 sweep 的
字节分别列账；不能把只占 1 KiB 的 ref 当作其 100 MiB 闭包成本。
准入使用保守账本与预留，完整可达性审计后台校正；每个小命令不能为了计费再全图 mark。

当前 root、已接受作者、活跃读者、UndoSave、Unknown 等强根可能使总占用超过自动版本 cap。
报告必须说明被哪些根保护；达到 cap 只退出合资格滚动版本，不绕过保护。磁盘目标公式仍是
live unique + retained unique + bounded Undo/WAL/staging + metadata/compaction slack。

## 9. Unknown、结果过期与 GC roots

### 9.1 请求结果与正文生命周期分开

请求身份绑定 Project、真实授权 Principal、Session 颁发的请求 scope/epoch、command ID、
操作 schema 与含原基线的请求摘要。同 ID 不同参数/基线/主体始终拒绝；相同输入在有效结果
窗口返回原结果，结果读取仍验当前权限。终态小索引记录身份、确定状态、结果摘要及发布/
作者 cursor 证明；它不是旧正文的永久强引用。完整 Diff 详情可以过期，不能使成功变成未执行。

`Pending/Unknown` 在这里专指**内核尚未结算的事务**，保留原/候选 root、journal、effect、
history 与 SaveFlight 所需材料，直到确定结算；经过 7 天或日志额度满也不自动变为失败/
NotApplied。观察缓存被淘汰导致调用方暂时 Unknown，不等于内核仍未决；反之未收到调用方
ACK 也不要求已确定终态的全部正文永久保留。长时间未决会产生可见阻断，
新的写入按恢复门禁拒绝，或仅允许可证明独立且原合同允许的操作；不以删除 journal 解锁。

结果详情退役、终态证明仍在时返回确定状态并标注 `PayloadExpired`；连终态详情也不可查询时
返回 `OutcomeExpired`/明确不可确定结果，要求 reconcile。不得因查无回执而重新执行。
新写入必须持当前会话颁发的请求 scope/epoch 资格；关闭或过期 scope 的写入一律拒绝，
scope 关闭不解除该 scope 的未决事务根。轮换准入资格与作者 EditSessionId/恢复 cursor 分离；
崩溃仅恢复已同步前缀，不能为了使旧请求失效而改作者身份，也不能自动补发未同步 Accepted。
过期 epoch 不可复活。为旧 ID API 保留精确防重/tombstone 索引；在调用协议未升级并证明
过期请求可拒绝前，
该索引不能按 TTL 删除。无界外部 UUID、无限期防重和有限存储不能同时保证；通过版本化请求
窗口/epoch 收敛，不能把 UUID 随机碰撞概率当成防重协议。

当前 `ProjectPublisher::includes`/prepared outcome proof 依赖历史 parent Head 和 archive。
终态压缩顺序固定为：依据原 journal 确认终态 → 耐久写入 proof/防重索引 → 读回并复核原
commit 证据 → 解除 journal 正文强引用 → GC 无其它根的对象 → 退役 archive。任一失败保留
原根并可恢复继续；结果 proof 的旧正文 hash 是证据弱边，不由字符串扫描变成内容强边。
P5 在清除旧 Head/archive 前必须完成该证明/过期/去重索引与 crash/reconcile 回归。
不能先删祖先链，再把查询失败宣称为“结果已经过期”。

### 9.2 最低强根集合

| 根 | owner 与释放条件 |
| --- | --- |
| 当前 published、所有 accepted author roots | 唯一 ProjectSession；新完整状态原子替换后仍核其它引用 |
| Undo/Redo、UndoSave、命名/pin/近期版本、精确 AssetRevision 闭包 | History/Retention/领域来源；按各自政策退役，不从 parent 元数据猜测 |
| checkpoint/WAL 连续恢复前缀、SaveFlight、Pending/Unknown journal | 恢复/发布状态机；确定覆盖/结算后才释放 |
| import/迁移/staging/准备中发布、GC nursery | 作业 owner；成功转正式根或已证实失败且无未知 I/O 后释放 |
| 有效窗口内的完整 receipt/Diff payload | 结果索引；按承诺窗口保留其内容强边，到期改报 PayloadExpired 后释放 |
| Editor 查询、只读进程、运行/Player、导出/发布包、远端交付 | 注册精确 root 的 reader lease；读完释放或经撤销/fencing 证明不能再读取 |

只读进程和不同 Tab 必须参与同一根保护协议，不能依赖各进程自己的 `Arc`。reader 在读取首块
前原子注册或取得有界快照票据；同一票据的续读必须检查有效 epoch/授权，并在检查到实际 I/O
结束之间持 operation pin，不能“先检查 lease、await 后无保护读块”。缓存可重建不代表
来源块可在 reader 仍工作时删除。

Native 依据 owner 生命周期、可证明进程身份或 broker fencing 退役；PID、旧 heartbeat 或
超时本身不足以证明 reader 死亡。Web 后台 Tab/Worker 可长期暂停，不能以心跳未到当作死亡；
Web Locks/同一 broker 管理租约，Worker 只通过窄平台适配使用。到期后禁止启动新读取，已有
in-flight 读取须完成/取消并确认 fencing 后才释放；不能 fencing 的活跃读者继续保护根并阻止 GC。
无租约的外部无限快照不受支持；完整导出为自包含对象闭包后可脱离项目租约。

### 9.3 回收执行

Retention Command 先生成精确根 generation/政策、保留集合、候选对象/字节、阻断租约和异常
的只读 plan。GC 复用 writer lease；mark 期间新对象进入 nursery，新引用已有旧对象须写屏障/
根日志保护。每批 sweep 前复核根与 lease 变化，增量重标或重做；只按文件创建时间判定安全不够。

quarantine→sweep 带可恢复 journal，并适配 Native/IDB 而非假定 rename。未知 schema、缺块或
无法完成闭包证明时不删。kill 后可确定恢复/重做，不遗失 root；压实 pack 等原 reader 退役才删。
实际回收通过保留版本、Undo/Redo、运行/导出与保存冷开验证，目录变小不是正确性证据。

## 10. P0 观测合同

P0 埋点只观察现有执行，不调用额外全文 encode/decode/Serialize/clone/validate 来测大小。
`ProjectDocumentBytes` 的 `len/Deref/PartialEq` 可能触发物化；计数只读取已存在缓冲长度或
maintained upper bound，并区分 exact/estimated/unavailable。alloc、RSS、GPU 或物理占用
未实际采集则写 unavailable，不能用逻辑长度代替。

命令归因使用显式 command ID；UI 尚无 command ID 时先分配本地 TraceLink，获得正式回执后
显式关联。全局 materialize/validation 事件没有 CID 时保留 process 级未归因，不能按时间邻近
塞进某命令。异步 span 的 wall duration 可跨等待和线程；它不等于线程 CPU。队列等待、执行
线程/执行单元、submit、receipt 到达和投影耗时分别记录，不用创建 future 的线程冒充执行线程。

终点至少区分 command 接受、receipt received、projection applied、frame update completed、
render CPU、submit/present call。`frame update` 不等于实际 present，更不等于 GPU/屏幕显示完成。
无真实 source revision→frame→present 关联时，只报告确认到投影或 update，visible/present
指标保持 unavailable；不能把已有 Session 单轮 wall time 改名为 GUI 松手到显示延迟。

采样默认关闭，启用后有容量上限、dropped/overflow 标志和失败隔离。未覆盖路径/样本丢失单列；
日志导出不改作者、dirty、Revision、history、命令结果或执行顺序。CPU 线程时钟、全局分配器
观测、完整存储 I/O 追踪若未实现，不以普通 span 代替。诊断开/关使用相同命令核作者与保存结果。

## 11. P0 退出清单与工作量校准

下表是收口检查单，不是本文件的自动签署。文档通过只证明合同可审阅，不证明实现/运行通过。

| 门禁 | 交付证据 | P0 未满足时的结论 |
| --- | --- | --- |
| 基线固定 | live commit、profile、硬件、数据副本摘要、原件只读、样本数与机器负载 | 不给可比性能结论 |
| 操作与消费者完整 | 普通/结构/依赖闭包分类，正式 Command、fallback、Content 直读与所有读取 owner | 不能签后续 scope 完整 |
| 合同冻结 | 本文、ADR、来源/预算/Content/UndoSave/保留/Unknown/reader 边界 | 文档冲突未标明或关键决策仍隐含则不通过 |
| 诊断纯度 | 无额外物化、线程/CID/终点正确、开关前后作者与结果一致、溢出可见 | 不采用受污染/误标的基线 |
| 实际链路 | 真实 GUI 代表操作与无窗口路径，普通属性→移动、保存/恢复阶段；未采指标明确 | Session harness 不能替代 GUI；仅编译不能签运行 |
| 进入 P1 | 最小纵切面 owner、核心文件集成顺序、预算/规模边界与独立 QA 门清楚 | 先补最小缺口，不用预支 P4 容量证明 P1 |

当前估算仍以实施计划的 P0 8–12、全工程 193–295 工程人日为范围基线。
P0 合同细化没有证明总量可减少：P5 的 parent-chain 结果证明替换、旧 API 防重退役、跨进程/
Tab/Worker reader fencing 是既有 WBS 的必需成本，须明确记入 P3.0、P4.0/4.3、P5.1/5.2。
项目 v2 强拒绝门原拟前移 P3；P1 新 UI delta 审查进一步确定，P4.0/4.4 的生命周期迁移壳、
Manifest/Head 原子切换、旧 reader 拒绝及回退基础约 3–5 工程人日应直接前移 P1.0/1.2。
现实施计划将 P1 调整为 25–39、P3 维持 26–40、P4 调整为 52–80 人日；P0+P1 为
33–51 人日，全工程 193–295 不变。P3 复用能力门追加历史/WAL 能力，P4.4 保留
Legacy→chunk 正文/Catalog 转换。它们复用同一迁移内核，不能只改版本常量，也不能重复计费。
这只是既有基础工作的排程调整与风险登记，不增加总预算或 P0 实现范围；实际耗时仍由
P1 接缝实施校准。P1 的最小纵切面现在明确依赖该门，P3 仍倾向原区间上半部；
P5.1/5.2 在 P4 已接齐 reader 的前提下，建议分别按原区间的 9–11/11–14 人日计划。
若清单发现无法 fencing 的长期裸文件/OPFS/mmap 读取，或必须重建结果证明消费者，另记
约 3–6 人日集中适配风险，依据实际发现从储备释放，不先把所有最坏值相加。
P0 若只有 spans 而未得到 alloc/物理 I/O/present，则分别登记缺测与后续 owner，不能把它们记为
测量包完成后再重复估算。新埋点、构建、真实运行、审查/返修工时单独记录；一轮多代理墙钟
不能换算为传统工程人日或全部实现速度。P1 真实纵切面后按这些成本重估，超过 20% 偏差或
复用假设失效才调整剩余范围/关键路径，不压缩验收来维持原数。
