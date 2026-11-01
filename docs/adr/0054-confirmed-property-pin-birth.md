# ADR-0054：属性 Pin 的确认身份与同值求值

- 状态：Accepted
- 日期：2026-11-01
- 实施状态：普通 Program 身份片实现与验证中，不代表局部 PinShape 或大图恢复通过。

实施同时遵守[存储与具体类型解耦契约](../architecture/storage-type-independence-contract.md)。
下述出生身份和当前codec适用于通用Pin变更；节点专有合法性仍归领域规则。专项费用
候选不构成通用化通过，不以Float、固定Host目录或库名作为预算及缓存成立的前提。

## 背景

FormatText和动态签名的新Pin原按semantic request_id、完整target、可回退的作者revision
和最终slot派生。当前正式热会话及重新建立Provider均已复现：扩参A、Undo、用新Project
CID再次扩参B，却复用A的PinId。旧引用因此可能指向新的对象，不能靠清历史或重新打开
掩盖。NodeInsert2已有原Project CID/source cursor，不应再建立并行项目身份机制。

## 决策

普通独立Inline Program的正式property_set贯通现有ProjectDomainPrepareContext。
新Pin的v2派生使用原CID命名空间，并纳入原source cursor、完整已验证owner/Definition/
Graph/Node、原请求及slot；不改semantic request_id，不用当前重放cursor代替原来源。
FormatText与typed signature两个派生点调用同一源明确的helper，存活Pin保持原ID。

内部显式区分Unconfirmed候选与ProgramConfirmed(Some/None)。缺birth时，只有正式
求值确认无新Pin才可继续；实际需要fresh Pin必须拒绝，不能回退旧请求ID算法。
纯/Draft及非Program既有候选API按明确caller边界保留，不新增UI/Scene/Library持久
producer，也不把公开纯函数当作Project写权限。ActionContext没有CID/cursor，不能
冒充PrepareContext；当前复杂Program属性仍走原typed完整topology，未开启Core Full。

新PropertyTopology schema1外层为schema_version/asset/graph/property_topology，内部
为request/birth/before/after。birth必须存在且可null，CID/cursor对象严格校验；实际
fresh差集存在当且仅当birth为Some，无fresh而多给Some也拒。Blueprint descriptor
升6，删除旧Topology.property/standalone property_set reader；NodeInsert2、WireDelta1、
Diff2、Snapshot1和作者正文版本不联动，无旧候选迁移或双reader。

fresh确认还须检查当前可知的全部Pin身份，含已退休者；不能假设哈希绝无冲突。
已接受payload的Undo/Redo恢复与fresh准入分开，沿原Core历史来源授权。冷重放仍由
原before Image及原请求CID/cursor独立重准备并exact核delta、双向Diff和端点，不以
payload自述birth授予恢复权；不引入永久cold身份账本或trusted绕过标记。

## 同值与 revision

ProgramConfirmed property_set链先以真实原revision完整求值、验证候选，再以完整
作者attachment_record及main_graph/schema字段精确判变。真实变化才checked_add，
无变化可保持MAXrevision。Program结构穷尽解构使新增字段必须复核证明。
不使用revision0、saturating、只比较参数值或空Diff作为作者不变证据；同值仍核
目标、权限、类型和来源，不新增作者历史。三层共享defer策略，其它operation及
Unconfirmed/UI/Scene的原revision推进、错误码和诊断保持。

## 成本与实施边界

本片保留完整PropertyTopology前后像、官方reducer及验证成本，另事前收取birth、
派生、fresh集合/known查询与作者记录比较费用，不提高原4MiB/8MiB或Hot/Cold上限。
Typed与Value预检使用相同可证明请求上界；不能信伪造after.pins自报数量减少重执行
费用。集合避免未计量的平方遍历。超限或错误保持原完整状态，不交付半作者修改。

顺序为原hot/fresh首红→双派生点及严格codec→碰撞/同值/MAXrevision与错误纯度→
正式原cause/UndoRedo/新OS进程保存重开→实际GUI。环境限制单列，仍可执行的独立
工作继续推进；未通过不冒充阶段完成。随后才引入稳定NodeId顺序、完整附属根、
NodeDelete和真正局部PinShape，不把本身份修复当作存储扩容。

## 替代方案

仅加入semantic request_id或作者revision仍会复用；替换客户端request_id破坏原请求
及重试语义；只修FormatText遗漏动态签名；只在最终图上换ID会使规则/连接/Diff不一致。
新增Core token或永久账本并非当前普通Program身份片所需，且不能代替原cause验证。
