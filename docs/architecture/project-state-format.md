# 受管项目状态格式 v2

依据：[ADR 0022](../adr/0022-project-publication-and-resource-lifecycle.md)。
代码入口：[publication.rs](../../project/src/publication.rs)、[managed.rs](../../project/src/managed.rs)。

## 发布与读取

`ProjectResourceSession` 以 `project://.cell/HEAD.json` 为唯一发布指针。
新建 Head 使用格式版本 4（草稿引用屏障），仍支持读取版本 2/3；它记录单调 generation、commit_id、父 Head 摘要、Catalog 摘要和 Session 摘要。
Catalog 与 Session 分别存于 `.cell/publication/objects/<sha256>`，Session 不再内嵌 Catalog。
读取验证对象摘要、Session generation 与 Catalog/项目不变量；只读读取不执行恢复写入。

新的普通 Catalog/Session 对象与人可见 JSON 元数据采用两空格缩进。磁盘 HEAD 使用可读
存储像；父链和授权校验的 canonical Head 编码/摘要继续沿原合同。提交回执携带实际
HEAD 存储像摘要，外改观察器用它建立文件基线，不能以 canonical 摘要误报本次自身写入。
旧紧凑对象仍按原字节与摘要读取，历史对象不重编码；中断格式屏障仍按其冻结字节计划恢复。
本排版调整不增加 epoch，领域文档写入规则见[JSON 格式化实施](../development/project-json-formatting-2026-10-02.md)。

每个提交在 `.cell/publication/journal/<commit-id>.json` 记录 before/after Head、阶段及目标的
前后摘要。正文前后像也是内容寻址对象。领域提交目标仅允许 `Content/` 和 `.cell/objects/`
下的文件，不允许修改 Head、发布日志、元数据祖先或其它虚拟挂载。

- Prepared：没有发布意图；恢复终止准备，不修改 Content。
- Applying：持久记录发布意图；验证目标仍为 before/after 后完成发布。
- Applied：Head 或其可验证祖先链包含该提交；不回写历史 Content。
- Aborted：终止的准备，不可重新发布。

同一 generation 的多条提交意图、链关系不明、摘要损坏或未知外部内容均阻止恢复写入。
未完成 Applying 也阻止普通读取/竞争发布；写入者先恢复，再打开会话。

Desktop 调用方持有写租约，逐文件替换并 flush，最后原子替换 Head；支持原子批次的后端
把目标、Head 与完成标记放入同一批次。IndexedDB 为 Web 权威；OPFS 是 Content 镜像。
Head 原子性不代表任意外部文件树或 OPFS 跨介质原子性。

## Catalog 与历史身份

Catalog schema 为 2。`assets` 保存活动身份，`retired_assets` 保存退休身份，两者 ID 互斥。
只有活动路径占用名称；Revision 及 Checkpoint 可以引用退休身份。当前依赖和入口必须指向
活动资源，Revision 父链必须无环且属于同一资源。反序列化 AssetPath 即校验相对路径。

删除把 AssetRecord 移到退休表；tombstone 只保存 AssetId、目录、入口、草稿和依赖恢复信息。
Undo/Redo 发布新 Head，保留已发布 Revision 与其身份；未发布的内存事务仍能完整回滚。
恢复检查名称和入口冲突。普通内容复制建立属于新 AssetId 的 Revision，复用不可变正文块；
Content 使用保存基线，dirty 草稿不会被隐式保存。复制准备是异步读取，Asset/Revision ID 由
command_id 命名空间稳定派生；保存基线和草稿经同一目标资产命名空间重映射。
Scene Adapter 重映射实体、组件、Prefab 实例和内部引用；UI/Blueprint schema 2
重映射作者节点与持久 Pin，保存基线和草稿使用相同映射；批量范围外的 Asset 引用保留。
领域没有复制实现时拒绝携带正文的复制。复制输入限制为 4,096 个资产、合计 64 MiB。
Checkpoint 不进入 Undo 历史；时间戳不作为 Undo 的并发令牌，成功历史操作刷新 Catalog 时间。

`ResourceRepository` 保留独立仓库的 `catalog.json` 格式。挂载受管 `.cell/` 时，它从 Head
加载只读 Catalog；所有旧写 API 在写入对象前拒绝受管项目。`ProjectStaging` 只服务旧格式，
存在受管 Head 或迁移意图时拒绝其 prepare/publish/revert/reapply/recover 写入口。

## 版本屏障与迁移

受管项目的 `project.json` format_version 为 2；旧固定 Catalog 和 Session 路径保存
schema_version 0 的屏障，不能继续作为权威状态使用。旧版本应拒绝这些版本或结构。

可写打开先取得租约，再进行版本探测和旧格式恢复，之后才严格加载 Catalog。v1 原始输入
先复制到隔离 MemoryStorage；旧日志按真实 Session generation 排序、校验链和目标摘要，
区分旧初始化的 0→1 日志/Session revision 0。代次分叉或旧 Reverting/Reverted 歧义返回诊断，
不猜测覆盖。孤立 Revision 缺少身份也拒绝迁移；可证明的 tombstone 身份恢复为退休记录。

校验通过后，`.cell/migrations/v2/objects/<sha256>` 保存原始输入及安装对象，`intent.json`
记录备份索引、文件前后像、初始提交身份和完成状态。写屏障，再发布初始 Head，最后验证并标记
完成；中断后按该记录继续。迁移期间未知外改不被当作已接受内容。备份不会自动删除。

当前隔离迁移有 256 MiB 输入与 100,000 文件/目录预算；超限返回诊断并保留原项目。
正常受管打开不读取全部资源正文。旧项目中已登记 Content 与保存基线不符时保留原文件并返回
外部内容诊断；不会通过迁移悄悄覆盖作者文件。

UI/Blueprint 的数字 ID 升级和项目级历史屏障见[领域格式迁移](project-domain-migration.md)。
Head 版本独立于 Catalog schema 2、Session schema 2/3 和 manifest format_version 2。
Session 3 的草稿对象引用与 Head 4 迁移见 [ADR 0024](../adr/0024-draft-object-references.md)。

外部作者文件的观察、接收和并发边界见[外改接收协议](project-external-changes.md)。

## 完成日志归档与对象保留报告

Applied/Aborted 完成日志在验证后迁往 `.cell/publication/archive/<commit-id>.json`。
顺序为确保持久化、写归档、flush、移除活动日志、flush；重复记录必须字节一致。归档失败
仍保留可恢复状态，重开继续整理。旧准备句柄按 ID 查询归档，不能复用已经存在的提交 ID。
正常提交只扫描活动目录；历史 Head 与归档对象全部保留，归档不等于删除历史。

`ProjectResourceSession::retention_report` 合并当前状态、Undo/Redo、所有持久元数据与迁移
备份根，保守遍历 Blob 引用，报告可达对象、未引用候选和缺失摘要。512 MiB/100,000 条目
预算超限返回错误；读取前后 Head 必须一致。未知格式和正文中的 Blob 字符串可能多保留对象。
报告始终 `deletion_authorized=false`，没有清理 API；未变 Head 不代表外部文件树快照。
稳定诊断应在宿主持有写租约时运行，并加入额外准备对象根。

磁盘只读报告（不含另一个进程的内存 Undo/Redo）：

```bash
cargo run -p cell_project --example retention_report -- /path/to/existing-project.cell
```
