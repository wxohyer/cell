# 外部诊断进度 Host Task（M6C3b 第一切片）

日期：2026-10-16。平台基线 `7fa6c1bc`；依赖 Definition/SDK/macros 的 `fa03188c`、
`340b5d86` 与真实 guest/oracle `d0be46d0`。本页记录实现及中心验收配方，所有 Cargo、
实际 helper、浏览器和正式 App 验收仍待中心运行，不把静态检查写成执行通过。

## 最小范围与合同

新增显式 `cell.host.task.v1`，唯一能力为 `cell.host.progress`；无 imports，只允许
`memory`、`cell_abi_version`、`cell_alloc`、`cell_host_step` 与原不可变 linker globals。
旧 scalar、typed、buffer 的合同、导出与无业务 Host 限制保持，不能借导入此版打开旧 profile。
此版只允许诊断进度请求/回执，不提供 UI 公开 Number read/write、Animator read/seek、
对象地址、文件、网络或作品写入；这些业务 Host 属于后续 C3c，不能据此关闭整个 M6C。

唯一 SDK 实现在 [Host Task SDK](../../blueprint_function/docs-host-task.md)。真实 guest 复用
`OwnedTaskContext::finite_fold(...).with_progress(...)` 的实际 completed/total，并通过
标签 `observations = true` 导出独立 profile；没有新增自报百分比的业务 API。任意外部 guest
发出的计数仍是诊断数据，不成为业务授权、作品事实、成功结果或算法真实性证明。

ABI：`cell_host_step(entry, input_ptr, input_len, reply_ptr, reply_len, descriptor_ptr) -> i32`，
六参数均 i32。input、reply16、descriptor8 在首步前分配；第一步 reply=0/0。status 2 表示
让出，descriptor 指向固定 24 字节 SDK `GuestRequest`；收到原回执后才对同一实例再次 step。
status 0/1 分别是原严格 scalar success/Business Wire，系统错误不能伪装 Business。

| Wire | 固定字段（小端） | 长度 |
| --- | --- | --- |
| GuestRequest | seq u32、op u32=1、completed u64、total u64 | 24 |
| GuestReply | 原 seq u32、status u32=0 Ack/1 Deny、原 completed u64 | 16 |
| 父端 HostRequest | 父创建 opaque token32 + GuestRequest | 56 |
| 父端 HostReply | 同一 token32 + GuestReply | 48 |

seq 严格 1..32；total 非零且同一调用不变，completed 不倒退且不超过 total。每调用至多
32 次让出，32×(56+48)=3328 字节，不超过 SDK 4096 字节累计上限；仅一份请求等待回执。
Host envelope 先检查固定长度/token，再由 SDK 唯一 decoder 校验原始计数与状态。

## Native 唯一监督与父权威

新入口 `ProcessBackend::submit_host` 显式接受父 `Context` 和原两份 credit guards。
旧 `submit` 不能接收 Host profile。`Context::new([u8;32])` 拒绝零 token；token 应由可信
组合根每次调用签发并绑定原 scope/Run/包与 grant，不能仅凭 token 放行业务或本次授权。

C1 Job profile 新 tag=4；新帧 HostContext=12（32B）、HostRequest=13（56B）、HostReply=14
（48B）。链为 Job/Ready → Module/Control → HostContext → InputsEnd → Prepared →
(HostRequest/HostReply)* → 原 Candidate。旧三 profile 在 InputsEnd 后仍关闭输入写半边；
新 profile 保留有界父回复通道。错阶段、错 nonce、未知 op、错 token、重复/乱序/超量请求、
候选抢在未答复请求前到达均拒绝。帧头先限制长度，不能先预约任意 Host JSON/字节向量。

C1 原 Supervisor 中增加一个 pending exchange，没有第二调度器或后台业务 callback。
`ProcessCall::try_host_request()` 在父安全点一次取请求；调用方检查当前 grant、完整原来源、
Run/Owner/Instance/Invocation、原 ticket 与暂停/停止策略后，调用
`reply_host(request, request.response(accepted)?)`。重复、外来、取消、已退休和迟到回执拒绝。
新请求触发原 HostWaker 一次，terminal 仍在实际 reap 后触发一次，晚注册不丢通知。
后台 waker 只通知事件循环，不直接进入 RunSession。

helper 用同一个新 Store/实例执行所有 steps，累计 10,000,000 fuel 不续期。编译/实例化在
Prepared 前，随后 C1 原累计执行 wall 覆盖 guest、Host 等待与回复传输；等待时没有 guest
指令运行。memory 上限 32 MiB，三份 ABI 分配与输出区域完整校验并禁止 alias。
拒绝回执成为系统故障并结束，不继续 step，不接受 guest 自报授权或目标。

原 execution/input guard 到实际退出/reap 才释放，output guard 随最终严格候选继续保留到
完成接纳或丢弃。Host 请求不会造成提前完成、提前退款或重跑 guest。App 的原 FIFO、
Paused 不 Step、Stop/Owner/revoke/late 接纳规则须在组合根接入后由中心分别验证。

## Web 真正让出与恢复

`WasmTaskExecutor.invokeHost(handle, functionId, request, options)` 使用独立显式入口：

```javascript
await executor.invokeHost(handle, "sum", request, {
  signal,
  hostContext: {
    token: perCallOpaqueUint8Array32,
    onProgress: async ({seq, completed, total}) => {
      // completed/total 是完整十进制字符串。交给原 App 安全点裁决。
      return await originalParentAdmission(seq, completed, total); // 必须 true/false
    },
  },
});
```

Worker 在 status2 时 postMessage 一份有界请求并返回事件循环；不阻塞等待父回复，不使用
SharedArrayBuffer、Atomics.wait 或额外 COOP/COEP 前置。父 `WebHostSession` 复用 SDK
decoder/token/序号/计数校验，保留唯一 pending；父 async 回执确定后给同一 Worker 发
host_reply16，再恢复同一 guest 实例。callback 仅诊断，不持 Runtime 地址；App callback
应转交原安全点，不能直接重入 RunSession。

准备截止从接纳计时，包括排队；执行截止在 go 前固定，Host 等待、callback 和恢复消息不
续期。取消/close/超时先 seal 并 terminate，随后迟到 Promise/Worker 消息不能继续 step、
不能进入新调用或接受输出；最终先 terminate，再运行原完整 scalar Wire 校验。浏览器
terminate 的物理调度限制保持原声明，不冒称操作系统进程 reap 或硬实时回收。

## 中心生成与验证

所有目录/缓存/日志在 `/Volumes/App/codex/cell/blueprint-function-library/m6/c3b-center`。
先按仓库验证矩阵做环境/LFS 检查，使用锁定 toolchain，不改依赖。以下由中心执行：

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/c3b-center/target
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m6/c3b-center/tmp
mkdir -p "$TMPDIR"
cargo test --locked -p cell_blueprint_function --test host_task
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --test host_profile
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --lib controlled_host
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test host_process -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test real_process_profiles -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features process-fault-peer --test native_process -- --test-threads=1
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown
node --test blueprint_function_wasm/web/runner.test.mjs blueprint_function_wasm/web/worker.test.mjs
```

实际 SDK guest 和 direct Rust oracle 分开构建，避免 testharness imports。使用 SDK examples
文档指定的 guest release/panic abort/最大内存参数，然后以 `cell-function-pack seal INPUT OUTPUT`
封口为 `host-task.wasm`。用 `host_task_vectors` 输出 `host-task-vectors.json`；该 oracle 直接
运行共享 arithmetic，绕过 TaskFactory/调度/ACK。以**实际封口原始字节 SHA-256**写
`host-task-manifest.json`：`{"module_digest":"sha256:实际摘要"}`。设置
`CELL_HOST_TASK_MODULE` 与 `CELL_HOST_TASK_VECTORS` 后运行：

```bash
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test host_process -- --ignored --test-threads=1
cargo run --locked -p cell_blueprint_function_wasm --example host_fault_vectors -- /Volumes/App/codex/cell/blueprint-function-library/m6/c3b-center/host-faults
```

Native 非忽略回归执行真实 Core WASM yield/ACK，验证只有实际回复才恢复、两次 waker、
actual reap 前 credit 不退、最终 output guard、错序/未知 op/非法 counter/重复请求/deny/
cancel/无回复截止及 ACK 后 trap。独立 `controlled_host` 单测验证错 token、回执序号/
计数篡改与 32 次预算。测试代码存在不等于已经运行通过。

Chrome 实机：构建对应 wasm-bindgen validator，将 web 全部脚本（包括 `host-task.js`、
`host-probe.html`、`host-probe.js`）复制到 codex HTTP 目录，fixture 中放上述 guest、oracle、
manifest，并将导出的 `host-faults` 整目录复制为 fixture/host-faults。打开
`host-probe.html?autorun=1`，保存 `window.cellHostProbeReport`、原 module digest、浏览器版本
及截图。报告仅当真实 SDK 各向量与 Rust oracle 一致、真实故障模块符合预期才 passed。
Node Worker doubles 仅验证取消/晚回复/错 token/重复/截止和让出恢复，不代替真实浏览器。

本版未运行 Cargo/helper/Node 回归/浏览器。正式 App 授权、暂停/停止/撤权/FIFO、Native
可信签名发行和 Web 集成由中心与 App 切片继续验收。旧 OS/RSS/后代/FD/不可中断回收
边界见 [C1](native-process-c1.md)，本版没有新增完整 OS sandbox 或业务 Host 权威。
