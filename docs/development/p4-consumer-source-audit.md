# P4 三类生产读取消费者源码复核

2026-10-29。源码基线为 `9ce1a26e`，审计期间 `af5ce0dd` 只更新证据文档。
这是 CLI/Agent、Run 冻结输入和资源交换导出的静态接线准备，不是生产接入、性能或运行验收。
现有 [A0 作者读取](p4-full-author-read-job.md)与[精确 Saved 读取](p4-exact-saved-read-job.md)
已分别按接口片验收；本页不重复计作消费者通过。总体门见[消费者清单](p4-document-reader-checklist.md)。

## 1. 实际入口与来源语义

| 消费者 | 实际调用链 | 需要保留的来源边界 |
| --- | --- | --- |
| CLI 本地 Query | [LocalTransport](../../app/cell_editor_cli/src/local.rs) → Session `query_domain` / `query_saved_domain` → [domain_query](../../project/src/domain_query.rs) | Author 与 Saved 分派明确；Saved 查询使用 Published state，并按当前权限验证，不能换成当前作者 Catalog |
| Agent 投影 Query | [automation engine](../../app/cell_editor/src/automation/engine/mod.rs) → 原共享 Port → domain query / [projected](../../project/src/domain_query/projected.rs) | 投影字段与公开分页限制响应；完整来源、权限、关系与完整权威 Diff 不能被分页截断 |
| Run 冻结输入 | [publish input](../../publish/src/input.rs) 的 `resolve_main/resolve_asset` → `read_author_document` / `read_saved_publication_blob` / `read_resource_blob` | SavedPublished 冻结已发布 metadata；ConfirmedAuthor 浮动作者与历史 pinned revision 分开；完整依赖闭包与精确 blob 身份继续保留 |
| 资源交换导出 | [resource_package](../../project/src/resource_package.rs) → 原 source reader / [source evidence](../../project/src/resource_package_source.rs) | SavedOnly 使用当前 metadata/catalog 加 exact Saved bodies；这与 Run 的 Published metadata 合同有区别，不能因同为 Saved 而共用一个错误 selector |

`FrozenRunAsset` 当前保留完整字节；`read_payload_at` 后续仍按冻结 key、role、revision 和摘要
读取载荷，并验证返回身份。冻结输入不等于持久 reader 注册或 GC pin，延迟载荷仍需要原
权限和来源复核。导出的 source evidence 也不是新的作者、授权或全文缓存权威。

## 2. 局部读取与费用的真实缺口

CLI/Agent 当前在完整正文读取、关系验证及领域 snapshot 构建之后分页或投影。`schema_only`
可避免构建节点 snapshot，但当前查询准备仍先读取和验证完整正文；不能由返回小 JSON 推导底层
只读少量字节。原完整 Diff 继续使用完整快照，不能复用公开分页结果作权威比较。

Run 和导出的完整源冷物化可以保留，但应分开记录正文、原始载荷、依赖数量、暂存与保留
内存、重复读取以及取消点。现有请求上限、OperationContext、全局累计预算各有所有者，
单次 `max_bytes` 或一个 A0 Full wrapper 不能自动覆盖整次冻结/导出的所有工作与 I/O。

当前 query Port 未传 OperationContext，正文/关系阶段自建 default；Host 的30秒来源
复核范围不等于查询全过程取消。A0 Author 只覆盖已有 working copy，未暴露原冻结器
需要的全部作者元数据；A0 exact Saved 仅 Blueprint Full，要求 strict PR/idle，且不自动
选择 SelectedSaved 或 Published。消费端必须先明确映射，不能泛化替换。

本次检查的三条生产链尚未调用 `ProjectFullAuthorReader` 或 `ProjectFullSavedReader`。
Port 默认实现、平台转发及接口测试中的调用不计生产消费者接线；Full API 已验收也不构成
持久页读取、CLI 热路径收益或容量开放。没有运行性能测量，CPU/RSS/物理 I/O 不作推断。

## 3. 后续实施包的边界

1. 先为原查询/冻结/导出形成明确的来源与作业上下文映射，保留原 Port、当前权限、精确
   revision/cursor、取消和迟到结果检查。无新 wire 的读取接入可独立设计，但必须实际覆盖
   每条来源分支，不能直接将 Blueprint-only exact Saved 读器用于所有领域或发布 metadata。
2. CLI/Agent 的生产局部读取依赖相关 producer、稳定身份、原 CID/保存恢复及 P4 页设计；
   新 manifest/page/schema 仍先按合同审阅。协议分页与字段投影继续独立记录，不先宣称收益。
3. Run/导出先保明确 Full 冷物化语义，逐消费者测试来源等价、权限、取消、累计预算与完整
   闭包。不得因接 reader 改写 SavedOnly 与 SavedPublished 差异，也不取消精确载荷后续验证。
4. 实施后按受影响范围补 Native 真实文件、真实 Chrome IndexedDB 和 CLI/无窗口证据。
   本页没有执行这些门；GUI、属性面板、渲染及 Preview 继续按既定范围后置。

后续无新 wire 的有限候选是资源交换 `verify_fresh` 对已经选定的 exact Blueprint content
接入 A0 Saved；这是接线建议，仍须在总体任务依赖内决定范围。必须保留原 SourceEvidence、
current metadata、每 owner/pin/role 的授权及外层累计预算，不能按子 reader 重置额度。
Run 接线还需先冻结 author_revision/dirty/saved_revision 与旧 pin 生命周期映射。

详细 source binding、符号/行范围和审计报告保存在
`/Volumes/App/codex/cell-p4-consumer-audit-20261029/`。该绑定说明静态依据，不能代替完整
transitive call graph、动态授权竞争或后端运行证明。未来改动应重核涉及的来源分支，复用
不受影响的既有证据；P4 容量、P5 根覆盖与真实删除不因本审计开放。
