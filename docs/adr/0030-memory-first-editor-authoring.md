# ADR-0030：内存优先作者会话与延迟项目发布

- 状态：Accepted；保留内存接受和正式发布分离的长期决定。
- 日期：2026-09-23

> 下文记录批准时的旧逐命令发布背景与候选实现。现行 Draft、Accepted、RecoverySynced、Saved
> 及失败保护的承诺以[内存与恢复契约](../architecture/project-memory-persistence-contract.md)为准。

详细迁移、恢复与验收范围见[三编辑器内存优先编辑方案](../architecture/editor-memory-first-authoring-proposal-2026-09-23.md)。

## 背景

Blueprint、UI、Scene 的每次已确认编辑现在都准备和发布完整 Project 事务，随后不同程度地
回读作者文档与展示投影。大工程的项目级校验、工作副本编码、摘要和存储同步阻碍连续编辑。
一次交互中的 Draft 已在内存；瓶颈在 Draft 确认后仍把“作品被会话接受”与“项目已耐久保存”
强制合为同一完成时刻。

## 决策

1. 已确认的编辑仍只通过 Project Command 和 Domain Adapter 进入唯一 ProjectSession。
   ProjectSession 立即完成身份、基线、权限、参数预算及局部领域校验，原子安装内存作者状态、
   完整可逆 Diff、项目 Undo/Redo 和会话 EditSeq。编辑器只有 Interaction Draft 与展示投影。
2. `AcceptedInSession`、`RecoverySynced`、`Published` 是不同的结果。现有 `Applied` 的
   耐久含义不被静默重定义。Head generation 只在手动保存或空闲自动保存时前进；内存 EditSeq
   由 ProjectSession 分配，并与 SessionId 一起构成可验证身份。
3. 完整领域/跨资源验证、编码、内容摘要、Publisher Journal 和 Head/Content 写入只由保存
   路径执行。保存冻结某个 EditSeq 的快照，后台发布；更晚的内存编辑继续响应且保持 dirty。
4. 会话通过有预算、异步批量的小型恢复日志和恢复快照降低崩溃损失。它们只是候选恢复材料，
   不成为第二作品权威，也不替代正式 Publisher。最后一次同步之后的操作可能丢失。
5. Native 与 Web 共享 ProjectSession/Command 规则，平台线程、DedicatedWorker、文件、
   IndexedDB、租约及外改观察留在 Host/Storage Port。Remote 在具备同等服务器会话和恢复
   能力前显式不支持 Deferred 请求，不默默降级。

## 与既有 ADR 的关系

本决策保留 [ADR-0029](0029-editor-input-command-authority.md) 的统一 Input、一次 Draft 确认
形成一次 Command、ProjectSession 唯一权威和前端能力对等；替代其“每次已确认命令都经项目
发布并以 Applied 表示完成”的时序要求。它不削弱 [ADR-0022](0022-project-publication-and-resource-lifecycle.md)
对**正式保存**的原子发布、故障恢复和内容完整性要求。已有未完成的实验 Delta Journal 不
自动启用为本方案的恢复日志。

实施须先建立明确的新回执与版本契约、保存/恢复门禁，并验证 GUI 与无窗口等价。未切换的
路径继续使用原有耐久语义；不能让一个 `Applied` 值同时指内存接受与持久成功。
