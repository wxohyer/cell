# 项目领域格式迁移

代码入口：[domain_migration.rs](../../project/src/domain_migration.rs)。
UI 与 Blueprint 作者格式 schema 2 使用类型化 UUID。UI 层级保存 UiNodeId，Blueprint
节点与连线保存 BlueprintNodeId/BlueprintPinId，运行时仍使用解析后的索引。

## 准备与发布

`ProjectResourceSession::prepare_domain_migration(principal, assets)` 只读取并返回不可替换的
计划。它绑定 Head、当前状态、权限主体，列出活动/退休资产、保存/草稿镜像、源与目标摘要、
身份映射、Checkpoint 和将导出的历史大小。最多 4,096 个不同资产、256 MiB 转换/备份材料。
准备检查 project.migrate、project.checkpoint、相关资产读取/编辑/保存权限；应用再次检查。

Adapter 只转换隔离字节。AssetId 与旧对象 ID 决定迁移映射；同一对象的保存版和 dirty 草稿
共享身份，副本则使用目标 AssetId 命名空间。普通解码拒绝 schema 1，旧数字写引用不能作别名。

应用先保存原状态、转换状态、当前 Undo/Redo 只读记录、改变的正文/草稿和映射。
`.cell/domain-migrations/objects/` 按 SHA-256 保存这些材料，`active.json` 记录恢复意图。
然后经正常发布内核提交两个代次：

1. Head schema 3 屏障与迁移前 Checkpoint；旧作者正文尚未替换。
2. 转换后的 Catalog/Session、保存基线 Content 和新 Revision；dirty 草稿不被隐式保存。

Head 版本 3 独立于 Catalog/Session schema 2 和 manifest format_version 2。
新建项目直接使用 Head 3；旧 Head 2 上的新 UI/Blueprint 写入要求先显式迁移。
完成记录保存在 `.cell/domain-migrations/records/`，后续迁移不会覆盖旧备份。

## 恢复与历史

未完成意图使只读加载拒绝；持有写租约的打开路径验证所有摘要，幂等继续屏障/转换发布。
未知外改、缺失备份或代次分叉进入恢复诊断，不覆盖证据。备份不按年龄清理。
迁移完成开始新的项目级 Undo 段，普通 Undo 不越过格式屏障；其他文档的旧历史同样导出。
已完成且没有待转换镜像的重复迁移为无操作，不再次清空历史。

历史备份不是可执行导入接口，不承诺重建过去已不存在的 Undo 数据。
RestoreCheckpoint 当前不支持直接还原旧格式；如需回退，使用隔离项目副本与对应旧版本，
先导出迁移后的新增内容。不得把旧正文直接覆盖到当前项目。
