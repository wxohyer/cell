# 领域格式迁移退役说明

自 2026-10-04 起，Cell 采用[当前格式基线](format-baseline.md)。旧项目全部退出支持范围，
不再读取或转换旧作者格式。`ProjectDomainMigration`、`MigrateDomains`、迁移准备/应用端口、
最低 epoch 与格式 opt-in 已删除。

历史实现位于基线提交 `501b7a09` 的 `project/src/domain_migration.rs`，已从当前源码移除。
它不构成当前 API。新格式目录与所属实现见[机器登记](format-baseline-registry.json)。

新项目的事务失败恢复、当前会话恢复、权限、身份和 Undo/Redo 继续适用；这些是当前作品合同，
与已经删除的旧格式迁移无关。新格式的更改须遵守领域 Adapter 与 Project Command 边界。
