# Native 进程监督 C1

日期：2026-10-16；正式主树补测：2026-10-17。开发基线 `87169fb0`，独立整合基线
`e14b555e`，本版主树基线为 B2c `4605c93c` 加暂存 C1 增量。中心协议 5/0、父监督 6/0
及 shared/Web wasm library 编译已通过，三个门均 exit0/source_equal=true；具体范围见
[验收记录](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c1-2026-10-16/README.md)。
不切换应用现有 NativeBackend，不包含真实三 profile helper、业务 Host 桥、实例池或发行签名。

`native-process` 仅在 Unix 非 wasm32 目标提供 `process` 模块，使用 workspace 锁定的
`libc`，没有升级依赖。共享 `process_protocol` 不调用进程 API。真实 profile
后继层必须重验原合同与 Wire；这里交付的 `ProcessOutput` 始终是未信任候选。

## 唯一父端入口

组合根注入 `HelperPlan::new(absolute_path, sha256, args)`，固定执行策略 1；helper 不从 PATH、
Cargo 或 checkout 查找。只接受最多 8 个、各不超过 128 字节的可信配置参数，路径最多 4096 字节，
helper 文件最多 1 GiB。创建计划与每次启动前流式重验摘要。父创建私有 UnixStream 输入通道与
stdout/stderr 管道，清空 child 环境、工作目录固定 helper 所在目录、为 child 建独立进程组。
不会接受 guest 提供的启动路径或参数。stdio 之外的父 FD 依赖原所有者的 close-on-exec 设置，
本切片没有声称完成整个父进程的继承 FD 白名单。

`Admission::begin()` 必须由唯一调度者在原接纳时调用，早于调用方排队。准备截止为该时刻起
10 秒，整个调用为 12 秒。收到 Prepared 后执行/结果传输截止取原总截止与当前起 2 秒中的较早者；
子进程消息、重排或队列等待不会续期。C1 不另建队列，最多 8 个正在启动/执行/回收的 job；
满额明确拒绝，由上层原调度处理。调用方必须保留原 ticket 与 scope，停止/退休/撤销走 cancel。

`Request::new` 只消费已验证原 module，冻结 entry、profile、原字节 SHA-256、包摘要及
48 字节不透明来源身份；来源不是子进程可使用的 Runtime handle。`with_payload_slots` 接收
原稀疏 BTreeMap，typed 必须 input slot1 与一个 output slot，Control 为空；buffer 不重编号。
`Supervisor::launch` 持有调用方 execution/output 两份 guards。`ProcessTask::try_recv` 一次取走
实际 wait/reap 后的错误或候选；候选按借用暴露 control/payload，output guard 随候选保留。
调用方 FIFO 满时保留该候选并重试原接纳，不再次 launch。失败/取消丢弃候选；父端 profile 层
需严格重验完整 Wire、tuple、声明 Business code 和实际来源，才能进入原 Runtime 完成门。

## 有界帧与状态

所有整数为小端；帧头固定 32 字节：magic `CELLIPC1` 8 字节、version u16=1、kind u16、
nonce 16 字节、body length u32。零 nonce、未知 tag/version、错 nonce、超长与当前状态不准入的
kind 均在正文预约之前拒绝。Job/Ready body 固定 143 字节，Ready 必须逐字节回显整个 Job。

| Job 偏移 | 字段 |
| --- | --- |
| 0 | profile u8：scalar=1 / typed=2 / buffer=3 |
| 1 / 5 / 9 | entry / module bytes / control bytes，各 u32 |
| 13 / 45 | module digest / package digest，各 32 字节 |
| 77 | 不透明 source 身份 48 字节 |
| 125 / 129 / 133 / 137 | input bytes / input slots / output bytes / output slots，各 u32 |
| 141 | policy u16=1 |

严格消息链为 Job → Ready → Module → Control → InputChunk* → InputsEnd → Prepared →
OutputChunk* → Candidate 或 CandidateStatus1；child 在 Ready 后可用 Failed 终止。InputsEnd
及 Prepared body 必须为空，输入结束后父端关闭写半边。Module 最多 8 MiB；Control/Candidate/
CandidateStatus1 每帧最多 64 KiB；stderr 独立最多保留 16 KiB，超额杀死并回收自己的 child。
没有读取无界 stdout/stderr 到 String 的路径。收到一个终态后任何额外 stdout 字节/帧均拒绝。
CandidateStatus1 使用独立 kind=11，保留完整 64 KiB 原 Wire，不能增加一字节前缀挤占原上限。
status1 不准携带 payload。typed status0 的 Candidate 为空、结果恰 slot1，仍由后继父层验证 Wire。

InputChunk=9 / OutputChunk=10 正文为 slot/offset/total 三个 u32 加数据；每帧含信封最多 64 KiB，
每个 payload 最多 8 MiB、slot 身份 1..256、最多 4096 chunks。每 slot 首次出现时必须 offset0，
按声明 total 累计预算后才预约；后续 total 不变且 offset 连续，重复/缺片/乱序拒绝。空 slot 用
一个 total0 空 chunk，重复空 slot 拒绝。typed 输入/输出分别最多 1 MiB，buffer 分别最多 16 MiB；
实际 slots 上限来自本次 Job 且不超过 256。`Payloads::reserved_bytes` 可核对声明预约计数，
`into_values` 可在 helper 局部转移输入所有权。IPC 是显式复制，不是 zero-copy；父请求、sender
至多一个 64 KiB chunk、decoder 至多一个 64 KiB 帧和接收 payload 都属于本层额外驻留。
本层的每 job 上限及 8 job 门不会代替上层总 resident/transport/staging 账本，组合根需计入这些副本。

Failed 正文 2..514 字节，前 u16 只准 1 Protocol、2 Budget、3 Trap、4 Timeout；后部诊断被忽略。
没有可由 child 自报的 Business 枚举，进程/IPC 故障不能变成可捕获业务错误。

## 退出与平台限制

launcher 独立线程处理可能卡住的 OS spawn/exec，父监督线程保持 wall/cancel 观察。错误、取消
或截止只 kill 自己记录的 child/process group，随后实际 try_wait/wait；成功候选也等实际退出、
成功 exit status 与 stdout/stderr 完整 EOF 后交付。execution guard 与 job slot 实际回收后才释放，
output guard 跟随候选。Drop task 请求取消，Drop supervisor 不阻塞调用线程，后台仍负有回收责任。

父循环使用非阻塞 I/O 与最多 5 ms 的 `poll` 等待自身管道就绪；每轮有界处理后重新检查原
wall/cancel，不在每次部分 socket 写入后固定休眠。这样小 socket 缓冲不会人为限制合法大输入
吞吐；原准备 10 秒、总计 12 秒及 Prepared 后至多 2 秒的截止均不增加。

内核不可中断 spawn/wait 无法保证 2 秒内硬回收。取消后回收超过 2 秒，phase 进入 ReapOverdue，
监督器永久 fail-closed，拒绝新 job；原 slot、execution/output guards 一直保留到实际退出。
`try_recv` 此时保持 Pending，不能伪造退出回执。最终成功回收也不自动解除隔离。只在 primary
尚未被 wait/reap 时 signal 其 group，避免向已复用 PID/group 发信号；primary 已退出而后代仍
持有管道时按原 wall 失败并关闭父管道，本切片没有完整子孙进程约束，不能声称所有后代被回收。

helper 稳定受控目录是调用方前提；路径摘要重验不能封闭恶意并发替换的 TOCTOU。macOS
受管 helper/bundle 签名、JIT/沙箱策略、完整环境/FD 与子孙进程限制属于后继发行验证。
本机 OS 准备探针只确认特定 CPU/NPROC 行为，内存限制安装失败；本实现不冒称硬内存 sandbox。
没有 RSS watchdog，也没有将进程分离写成完整 OS 安全隔离。

## 测试中心入口

开发代理仅执行静态 rustfmt/diff 与不调用 Cargo 的文档结构检查；以下由 Root 中心执行，输出、
CARGO_TARGET_DIR、日志、应用及临时工作目录全部放 `/Volumes/App/codex` 对应任务子目录：

```bash
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --features native-process --lib process
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --features process-fault-peer --test native_process -- --test-threads=1
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --target wasm32-unknown-unknown
python3 scripts/check_docs.py
```

`process-fault-peer` 单独构建故障二进制，真实 helper 不包含其行为。回归覆盖 mock scalar/typed
候选、完整 status1 上限、部分头/体、错版本/nonce/profile/digest/policy、超长/未知 kind/乱序、
EOF/crash/Failed/stderr flood、双终态、输出超预算、握手/编译/执行/读取/写入挂起、假成功拒退出、
多阶段取消、drop、实际 wait 与两份 guard 各释放一次。最长组约 36 秒，mock 不执行 WASM，
不等于 C2 三 profile 同字节验收；App ticket、Stop/Owner/revoke、FIFO 原完成接纳、清洁环境
签名分发、Linux 实机、不可中断内核故障和完整作品验收仍需测试中心/后继层补证。
