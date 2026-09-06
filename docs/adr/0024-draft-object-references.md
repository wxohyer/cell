# ADR 0024：草稿对象引用与独立格式屏障

- 状态：已实现
- 对应：系统改进计划 P1

## 决策与原因

Desktop 基线中，256 KiB 草稿执行 100 次单字段编辑写入约 107 MB；Session 2 将正文
序列化为 JSON 字节数组。Session 3 只存 domain、revision、dirty、blob、len，活动与退休
草稿共享 `.cell/publication/objects/<sha256>` 原始字节对象。正文仍以整份不可变对象写入，
不引入增量日志；内存编辑与 Undo 仍使用完整正文，并受既有 HistoryLimits 限制。

Head 新版本为 4，Catalog 2、manifest 2 与领域文档版本分别管理。新建/v1 安装直接产生
Head 4/Session 3；已有 Head 2/3 的可写打开，在租约内升级：

1. 校验旧状态，将新引用和对象暂存并重新解码验证。
2. 持久化 `.cell/migrations/draft-refs/intent.json`，记录原 Head、两个提交身份、新 Session
   摘要和完成状态。原 Head/Catalog/Session 保留为逐字节回滚检查点。
3. 发布 Head 4 屏障，仍指向 Session 2 的原正文；旧程序从此拒绝打开。
4. 发布 Session 3，再核验摘要和代次后标记完成。Content 和领域身份不变。

未完成意图阻止只读打开；写入打开按持久计划恢复，不能丢弃 Applying。升级消耗两个项目
代次，普通 Undo 在重开时本来即为空；不会把格式升级插入普通撤销段。
领域身份迁移必须保留更高 Head 版本，不能将 4 降回 3。

## 保留与回滚

迁移原始对象、意图、历史 Head 和正文不自动删除。回滚从 before Head 及其对象导出到新
项目目录，并单独导出升级后新增内容；不能原地 `git revert` 后继续写新格式。
故障测试覆盖每个写入/flush 边界、重试、摘要损坏和退休草稿；旧二进制实际拒绝另属综合验收。

日志归档与只读可达性报告是后续独立步骤。对象引用本身不意味着可以删除旧草稿或备份。
