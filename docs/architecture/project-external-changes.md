# 外部作者文件的接收

Desktop 的 Content 文件可以被外部工具修改，但 Catalog、保存 Revision 和领域草稿仍由
ProjectResourceSession 发布。接收外部正文必须通过受管事务，不能只重读 Catalog 或清除告警。

## 观察与准备

Desktop watcher 对 Content 和关键元数据做流式 SHA-256；等长且修改时间不变也可检测。
初次打开用已发布的保存基线建立已知 Content 期望，关闭期间的外改及未登记文件不会被当成本地提交。
遍历上限 100,000 项、深度 256，拒绝 Content 符号链接。

`ProjectSessionExternalPort::prepare_external_changes` 返回内存中的 `ExternalChangePlan`。
计划绑定项目 Head、generation、Principal、规范化路径及原始正文摘要；最多 4,096 个路径、
正文合计 64 MiB。条目区分更新、新增、删除，另外报告 dirty、解析诊断和疑似移动来源。
相同摘要只能用于提示疑似移动，不能自动将新增文件认定为已删除资产。
计划中的正文和身份字段不可由调用方修改；计划失效后重新准备。

## 明确选择

`apply_external_changes` 要求每条路径恰好一个选择：

| 选择 | 已有资产 | 未知文件 |
| --- | --- | --- |
| AcceptExternal | 校验外部正文，原 AssetId 上创建新 Revision；缺失文件走 tombstone 和依赖检查 | 按导入创建新 AssetId/Revision，父目录纳入项目 |
| KeepLocal | 将本地草稿或保存基线发布为新的保存 Revision，覆盖该路径的外部内容；草稿变 clean | 拒绝，没有本地镜像可保留 |
| SaveLocalCopy | 先在选定目录保存本地基线/dirty 草稿的独立副本，再接收外部版本；共享一个 ChangeSet | 拒绝，没有源资产可复制 |

结构化正文必须有支持该 kind 的 Adapter 并通过提交校验；未知 Custom 格式不冒充普通二进制。
无效外部正文仍可选择 KeepLocal，但本地内容也必须通过校验。所有拒绝保留作者文件。
普通“重载”快捷入口只接收有效且 clean 的已知更新；新增、删除和 dirty 需要显式计划。
本阶段提供现有重载入口与类型化会话 API，没有新增冲突面板；高层编辑器可独立呈现选择。

## 发布、权限与并发

准备需要项目 reconcile，已知资产需要 asset.view，未知路径需要 import。
应用按当前策略重新检查 ChangeSet 的全部资产作用域要求；布局创建、删除、恢复及
副本创建使用对应项目能力，已有资产的正文接收需要 domain.edit/commit。
策略变更推进 generation，因此原计划也会过期。

应用先重查 Head 与全部文件摘要；发布捕获 before-image 时再次核对计划摘要。
普通资源命令同样核对 Content 保存基线，不能通过 rename/move 覆盖尚未接收的外改。
捕获之前的内容冲突不将会话误标为需要日志恢复，允许重新准备接收计划。
逐文件后端每次安装前检查目标，所有安装完成后、Head 发布前再检查目标最终摘要；
已记录 Applying 的不确定结果进入 RecoveryRequired，不继续新写入。

成功后 watcher 只确认事务回执中的精确路径和摘要，不扫描并接受其他路径的当前值。
接收前镜像保存在发布日志引用的内容对象中；Undo/Redo 恢复项目逻辑基线并发布新代次。
日志及迁移备份不按时间删除。

单写租约约束 Cell 会话，无法锁住不遵守协议的任意外部程序。摘要检查能拒绝观察到的并发变化，
不提供操作系统级文件 compare-and-swap；文件替换与外部程序同时写入的极小竞态窗口仍存在。
Head 的原子发布不能被解释成任意外部文件树事务；发生已观察到的冲突时保留镜像和诊断。

## 平台能力

Desktop Session 实现计划和接收入口。共享 ResourceSession 协议可在 IndexedDB 使用，
真实 Chrome 回归验证接收后只读重开、计划后再次修改的拒绝与正文保留。
Web 高层 Session 的外部变化能力仍为 BroadcastChannel generation 通知，未开放本机目录监听；
Web/Remote 的外部文件计划接口默认返回 Unsupported，不能虚构文件系统访问能力。

格式与恢复见[受管项目状态](project-state-format.md)，权限见[权限系统](permission-system.md)。
