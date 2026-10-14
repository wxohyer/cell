# M3B Runtime Bytes 验收

2026-10-14，基线 `79ebff7f`，分支 `codex/blueprint-function-library`。
M3B 的低层值、RunSession 所有权、预算和原子完成已通过 Native 与真实 Chrome 回归。
[收据](receipt.json)绑定源文件与证据。完整日志与审计位于
`/Volumes/App/codex/cell/blueprint-function-library/m3/bytes/`，下文称 Q。

## 实现边界

[Runtime Bytes 契约](../../architecture/runtime-bytes.md)说明身份、生命周期和预算。
Value::Bytes 为具体 opaque lease，真实 RunSession 私有 issuer 验证 allocation identity 与
完整 Run/Owner/generation；外部同公开身份的 issuer 不能伪造。Bytes 不进入作者默认值、
参数、作品 codec，也不能通过 Any/String/Object/None 或嵌套值跨 Owner。

实体 resident 收一次，控制槽、实际交付量、staging、复制、pin 与 metadata 分别计量。
Owner/Run 退休立即拒新访问，已有执行 pin 到实际 drop 才释放正文；最后消费者回收实体。
completed 真值随 Owner/Run 退休，后台资源不因取消票据提前退额度。

Bytes permit 从真实 VM dispatch 捕获输入，绑定精确冻结调用与 suspended ticket。
完整 scalar/alias/staging 候选预检全部端口、类型、长度、作用域、额度和原 FIFO，并预建
输出 key/slots，再一次 transfer、入队和消费 ticket。队列满保留同一候选，交付重试不重跑。
确定失败回滚未发布 stage；原 ticket 仍须由调用方交付 typed 失败或取消，不能把拒绝当已结束。

## 验证

| 验证 | 结果 / Q 原始记录 |
| --- | --- |
| Blueprint Native all-targets | 167 通过；`value/tests-final.log`，154 unit + 13 integration |
| 不透明类型外部构造/FromVec/正文读取 | 3 个 compile-fail 通过；`value/doc-compile-fails.log` |
| Runtime Native 全量 | 164 通过；`runtime/tests-full-final.log`，含 12 个新增同源 Bytes 回归 |
| Chrome 低层 Bytes / VM / binding | 14 通过；[实际 browser 日志](chrome-core-bytes.txt) |
| Chrome Runtime 真实票据/FIFO/store | 12 通过；[实际 browser 日志](chrome-runtime-bytes.txt) |
| Definition 最终完整测试 | 59 通过；`descriptor/definition-tests-final.log` |
| Descriptor/SDK/macros/static WASM 联合 | 122 通过；`descriptor/scalar-tests-final.log`；与其他行有重叠 |
| SDK default、真实宏与数值黄金 | 38 通过；`descriptor/sdk-default-tests.log`；不重复累加 |
| Bytes/Schema 结构回归 | 4 通过；`descriptor/bytes-schema-tests.log`；没有独立通用 Schema validator |
| Editor / Frontend all-targets | 221 / 263 通过；Frontend 2 个既有跳过；`consumer/editor-frontend-all-tests.log` |
| App bytes 过滤调用方 | 9 通过；`consumer/consumer-bytes-tests.log`，包括新 Runtime Bytes 脱敏回归 |
| Native / wasm32 Editor、Frontend、App 编译 | 通过；`consumer/check-pass-4.log`、`consumer/web-consumer-check.log` |
| 无窗口实际生命周期演示 | 通过；`consumer/native-lifecycle-final.log`，[观测结果](native-lifecycle.json) |
| 文档、格式、依赖、fmt、diff | 最终门禁结果见收据与 Q/consumer 对应日志 |

Chrome 使用实际 wasm-bindgen-test-runner 0.2.128 和 ChromeDriver 155，不以 wasm 编译
替代运行。12 项 Runtime 覆盖相同 Native 生产 API：外国 authority、跨 Owner、第二输出
非法、resident 总额失败、真实 FIFO 占槽后释放、同候选重交付、输出进入下一真实 Task 和
Invocation、暂停/停止、迟到取消、8 MiB 与原 scalar 门、嵌套接收边界、completed 清退和
暂时移出 Scheduler 的 VM 预算。这里的 HostDispatcher 是回归驱动，没有声称已执行 WASM 算法。

无窗口演示通过正式 RunSession 创建 8 MiB 输入，一个 alias 与一个 pin 仍只占一个实体；
跨 Owner 与 Owner 关闭后的新读取被拒绝。drop 普通 lease 后，后台 pin 仍保留 8388608 字节，
内容可安全读取；drop pin 后 resident/objects/staging/copy 全部归零。
元数据墓碑仍有限保留，不将它隐去成整个 ledger 的全部零。

## 已复现并修复

8 MiB Task 在初版累计 16 MiB 处理门下被拒。保留原数据和失败日志后，将集合与 Invocation
处理量分开：单块 8 MiB、集合 16 MiB、累计处理 128 MiB；普通值 1 MiB、retained 16 MiB
没有放宽。实际入口、库输入、resume 与返回四次交付累计 32 MiB；普通缓存验证不重复收费。
同一 8 MiB Task 最终 Native/Chrome 通过。

预算回归还证明 Host slice 暂时移出 Scheduler 的真实 VM 原先未纳入 Bytes reservation。
现在整体预留使用真实 inflight VM 费用，修复前后同回归日志均保留。独立只读审计提出的
Drop 先返账窗口、metadata、permit 控制副本、共享 reservation 竞争、None 约束分叉等问题
已由源码所有者修复并复核；Q/`m3b-code-audit.md` 记录全部范围与限制。

Schema 同步 Bytes 与 Number32。Number32 枚举是 M3A 实现与结构 Schema 的遗漏差异，
此阶段补齐；既有数值摘要和 scalar golden 回归通过。所有格式仍为版本 1。

## 后续门禁

当前 scalar SDK、NativeLibrary、GuestLibrary、Wire/raw/static 和 cell.scalar.v1 显式拒 Bytes，
正确 JCS/摘要不能绕过。新增 Inspector 为只读连线提示和安全脱敏，本阶段没有在实际应用
窗口完成 Bytes 作者/视觉验收，没有实际 SDK buffer、gzip/gunzip 或真实 guest 取消退出确认。
这些继续在 M3C/M3D 验证；M3B 不能代表整个 M3、M4 或 M5 已完成。
