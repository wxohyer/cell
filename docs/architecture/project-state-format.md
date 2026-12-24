# 受管项目状态格式（历史）

> **历史实现说明。** 本文记载旧 `ProjectResourceSession` 的 Catalog/Session 发布布局；引用的
> 基础实现并不代表产品默认工程仍走此布局。正式可编辑工程见[文档分区设计](document-scoped-project-storage.md)。

此代合同使用版本 1，不写入格式代际标记，当前各格式的身份与字段映射见
[格式基线](format-baseline.md)和[机器登记](format-baseline-registry.json)。
实现入口：[publication.rs](../../project/src/publication.rs)、managed.rs（`../../project/src/managed.rs`）、
session_refs.rs（`../../project/src/session_refs.rs`）。

## 唯一发布与读取

`ProjectResourceSession` 以 `project://.cell/HEAD.json` 为唯一发布指针。
Head 保存单调 generation、commit_id、父 Head 摘要、Catalog 摘要和 Session 摘要。
Catalog 与 Session 存于 `.cell/publication/objects/<sha256>`，草稿正文以内容寻址对象引用。
读取校验显式 generation、当前版本、对象摘要、完整身份与项目不变量。
新项目在创建时发布完整 Head；打开不隐式补造缺失 Head，旧工程也不进入转换路径。

普通 JSON 使用两空格缩进；摘要仍绑定实际字节及相应规范编码。外改观察器使用实际存储像
摘要，不能把本次自身写入误判为外改。单调发布 generation 和 Revision 都不是格式版本。

## 原子发布与恢复

提交在 `.cell/publication/journal/<commit-id>.json` 保存 before/after Head、阶段和目标摘要。
准备、应用和恢复校验同一不变量；错误保留完整旧状态或完成完整新状态。
未知外部内容、同代次竞争意图、损坏摘要或不明父链阻止恢复写入。

Desktop 写入者持有租约，替换并 flush 正文目标后发布 Head；支持原子批次的后端一次提交。
IndexedDB 是 Web 权威，OPFS 是镜像；Head 原子性不代表外部文件树跨介质原子性。
只读读取不执行恢复写入。迟到 Applied 仍须消费，未知结果查询回执，不盲目重复提交。

## 当前作者状态、历史与保留

当前 WorkingCopy、完整语义 Diff、稳定 ID、Undo/Redo 和 AssetRevisionId 由 ProjectSession 维护。
保存前已接受的修改仍是作品状态；普通 Draft 则属于单次可取消交互。
保存与重开恢复同一作者正文，不依赖原 Widget 或进程内编辑器缓存。

现有发布日志、当前会话恢复日志、Checkpoint、退休资产与历史根继续维护新作品安全。
`retention_report` 提供保守的只读可达性报告，不授权删除，也不把文件树扫描当作稳定快照。
旧项目/领域转换、迁移备份、epoch 屏障及其注册接口已经删除。
