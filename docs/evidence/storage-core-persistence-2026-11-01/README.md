# 不可变 CAS 写入确认：核心持久化验收

2026-11-01，基线 `87c0a615` 加本片；限定 S3-P 的 P1/P2，格式仍为 Reference v4。
[实现范围与读取清单](../../development/storage-core-persistence-progress.md)。

原 `ObjectBatch::persist` 在 Publisher 已完成不可变对象处理后，再对每个对象完整读取。
本片去掉这一重复读取；已有 CAS 的 metadata、长度和完整字节验证全部保留。原冻结
批次、CID、HEAD／intent／reconcile、缓存确认时点和 Saved 语义不变。

| 验收门 | 实际结果 |
| --- | --- |
| 真实 Native 对象写入 | 6 项通过：新对象零正文回读、已有对象一次验证、三类坏占位拒覆盖、掉回执原批次续接与 cache 边界 |
| 真实 Chrome／IndexedDB 对象写入 | 同六项通过 |
| 原 Native reader | 9 项通过；仅将既有 pollster 测试模块限定到原 Native harness，不新增 wasm 依赖 |
| 既有发布故障 | 5 项通过 |
| Save N／Author M／精确 Saved／cold | 1 项通过 |
| 正式 SDK 新进程 | 父 2028、子 2031，保存、完整历史、冷开继续编辑通过 |
| 真实 IDB 故障 | abort、intent Unknown、final Unknown 三项通过 |
| 编译与静态 | 默认 App／匹配 helper pin 的 CLI、直接调用方 wasm、受改 Rust fmt、依赖与格式检查通过 |

这里的 0／1 次是 Storage 边界的 `read_async` 正文调用，**不是** IndexedDB 内部 get
次数、实际磁盘流量或预算单位。两遍 work／logical-I/O 仍是保守准入上界。
Web 等待事务完整提交，但现有后端未启用 strict durability，不扩称断电耐久等同 Unix。

## 实际 GUI 闭环

隔离 GUI PID 4267，以 cursor29 为基线；GUI 将 gain1 确认为2后 cursor30，完整 attachment
仅该参数变化。正规授权后，物理运行输出精确 `SDK affine=8`，零诊断和零丢弃。
[首次运行](run8-observe.json)及[参数差异](gain2-diff.json)保留原始回执。

保存后为 publication7、cursor／saved-through30、fully published，正常退出0。
新 PID4720 冷开完整 attachment／节点／Pin／连接／精确来源相同，重新授权并运行仍
输出8，随后正常退出0。见[保存状态](final-status.json)、[冷开状态](cold-status.json)
及[冷开运行](cold-run-observe.json)。源 fixture 407文件在复制前后与结束后均不变。

验收前 cursor27→29 有两个节点位置变化，完整原始差异已保留，未归因于用户或工具；
用户明确允许继续后，以29作为本轮基线，不撤销这些位置。关闭后的实际历史树为
undo14／redo0，未保存关闭前的历史树快照，因此不宣称 GUI 历史条目前后逐项比较；
独立 Native SDK／N-M 门仍验证其各自完整历史不变量。

## 证据与保留边界

[结构化收据](receipt.json)包含源码摘要、测试计数、真实运行、进程及观察限制。
完整日志、工具摘要和应用包位于本机任务目录
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-framework-20261101`。
没有修改工具链或依赖锁，不提交构建缓存、应用包或 `.cell` 项目。

无 feature lib 的既有 cfg 问题、旧 publication-state fixture 缺 writer guard 的原始
失败日志保留；正式 memory-first 配置及有效 N/M 门单独通过，不扩展修这些基线问题。
本轮不声称新浏览器 OS 进程恢复、S2完整输入／背压、整个S3-P、持久页、600／700长
历史冷恢复或GC完成。
