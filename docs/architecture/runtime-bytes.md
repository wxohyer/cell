# Runtime Bytes 所有权与接纳契约

M3B 扩展现有 Blueprint 值与 RunSession，不增加 App store、全局表或另一种 Owner。
SDK buffer/Wire、双端 guest 算法与作者 GUI 闭环分别在 M3C/M3D 验收；本页描述低层值与正式 Runtime。

## 身份与生存期

Blueprint 提供具体 `BytesIssuer`、`BytesLease`、`BytesReadPin`、`BytesStaging` 和
`BytesCopyReservation`。Runtime 在 RunSession 构造时私有安装唯一 issuer，App 不能替换。
跨 crate 需要公开低层机制，但外部 issuer 的 lease 即使带相同公开 Run/Owner 身份，也因
真实 authority allocation 不同而被 RunSession 拒绝。Lease 无 serde、raw ID resolve/mint、
FromVec、直接正文读取或外部可实现的 authority trait。

Clone 保留既有实体，PartialEq 比较实体 allocation，Debug/显示不读取正文。读取须由
当前 RunSession 校验完整 OwnerHandle 后签发 pin。Owner Closing 或 Run Stop 后拒绝新
使用；已有后台 pin 持有物理正文，到真正执行退出并 drop 后才释放。取消票据不是退出证明。
frame、变量、缓存、resume FIFO 与 completed 保留实际引用；最后 lease/pin 释放实体。
Owner 退休清除该 Owner 的 completed 真值，Stop 清除全部。外部已取得的引用逻辑失效，
物理仍计费。Drop 先释放 backing，再归还额度，避免并发复用仍存活的物理额度。
元数据域墓碑有界保留，旧身份不能重新激活。

## 独立预算

| 预算 | M3B 默认与硬上限 | 意义 |
| --- | --- | --- |
| 单块 | 8 MiB | 正文长度/预留容量 |
| resident | 32 MiB | backing 收一次，alias 不重复收实体 |
| staging | 32 MiB | 分配/写入前预留输出容量 |
| peak | 64 MiB | resident + staging + copy + 保守 metadata |
| 实体、pin | 各 4096 | 空块、后台保留同样有限 |
| 集合逻辑量 | 16 MiB | 每个 alias 按长度计处理/传输量 |
| Invocation 累计处理量 | 128 MiB | 入口、库输入、同步输出/异步 resume、Frame 返回累计 |
| 普通值/control | 单值 1 MiB，retained 16 MiB | 保留标量/控制结构限制 |

配置只能收紧低层硬上限。`ValueVisitCost.bytes` 表示控制结构与引用槽，`logical_bytes`
另计正文交付量；Run.live_bytes 加唯一 store 的 resident/staging/copy/metadata。不能重复
收正文或只计小句柄。缓存验证不重复收处理量，8 MiB Echo Task 四次交付累计 32 MiB。
输入复制先预留复制峰值，上游借用输入仍由上游授权/预算管理；此 ledger 不声称测量任意
外部 allocator 的全部 RSS。整体 Run 剩余额度也在预留前核验，包括 Host slice 暂时移出
scheduler 的真实 VM；副本、binding 和候选容器保守费用通过 guard 保留。

## 唯一完成门

RuntimeHost 在真实库 Task dispatch 捕获输入 pin，绑定实际 scope/ticket；VM 挂起后
`prepare_library_task_bytes` 一次取得不透明 `LibraryTaskBytesPermit`。外部不能提供假 scope
或替换冻结 binding。`reserve_library_task_output` 预留容量，permit 有界写入并 seal；
`seal_library_task_outputs` 冻结完整 scalar/alias/staging 候选。

`complete_staged_library_task` 与原完成门共用 scope、预算和同 Owner FIFO：先验证票据、
冻结 binding、全部 PortId/类型/长度/Owner/Run、实体总额、控制载荷与队列，准备输出 key/slot，
再整批 transfer、入 FIFO 并消费票据。任一输出非法不能发布前一个。队列暂满返回
`RetryableNotAccepted`，保留同一候选与票据，不重跑算法；接纳返回 `Accepted`。
暂停可以接纳但不推进 VM。取消/拒绝/重复/迟到候选回收未发布 staging；输入 execution pins
的物理释放仍与真正退出绑定。

start、变量、事件、Host、局部值、完成与恢复边界递归校验接收 Owner；没有接收 Owner 的
查询/公开边界拒 Bytes。Any、String、Object、None 或嵌套复合值不能绕过。作者常量、默认、
参数与 codec 不发行 lease；编译后变量的 None 占位表示未初始化，读取不产生伪造空块。

## 开放范围

Bytes 描述只允许 input/output，Inspector 显示只读“仅连线输入”。旧 scalar 注册/调用、
Wire/static raw 和 `cell.scalar.v1` 继续拒 Bytes。M3C 通过独立 `new_buffer`、有限 Context、
buffer raw/Wire 与 `cell.buffer.v1` 开放真实双端 guest 算法；不把原 scalar profile 放宽。
M3B 的自定义 HostDispatcher 回归只验证 Runtime；M3C SDK/backend 与 M3D App/GUI 分别验收。
阶段和实际平台证据见[函数库进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。
