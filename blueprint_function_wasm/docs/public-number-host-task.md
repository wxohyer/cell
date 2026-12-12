# 公开 UI Number 业务 Host 平台（M6C3c）

> 历史设计。该独立业务 Task 已退役，文中的 Web 脚本、探针与部署步骤已失效。当前可用接口见 [WASM 函数包](../README.md)。

日期：2026-10-16。平台基线 `18b0dd59`，依赖 Definition/SDK 合同 `f1cac0dc`。
本文记录源码合同与中心配方；原候选实测保留原source，当前Main正式Web r2仍待新运行收证。
正式父 Runtime endpoint/目标 FIFO/授权由独立 App 切片接入，平台参考 Host 测试不冒充它。

## 范围与唯一合同

新增显式 `cell.host.public_number.task.v1`，复用 C3b 六参数 `cell_host_step` 让出/恢复 ABI。
旧 scalar/typed/buffer 保持原限制，C3b progress 的 profile、24/16 字节 Wire、32 次/4KiB
预算与行为保持。此版只含公开 UI Number read/write；Animator read/seek 仍属后续 C3d。

[SDK 唯一合同](../../blueprint_function/docs-public-number-host-task.md)拥有
`public_number_host` decoder/validator。read_number 与 write_number 是两个真实独立 Task，
各至多一次业务请求：read cap 恰 `ui.public_property.read`，write cap 恰
`ui.public_property.write`；都使用原 `UiPublicPropertyNumber` Context、Write effect、
None epoch、Invocation state。read 无普通输入/一个 Number 输出，write 一个 Number
输入/无输出。guest 不包含目标字段；原公开 Property ImportId / `public_target`、实际
Owner/Instance endpoint 与运行授权继续由父编译和 Runtime 绑定，不解析 Widget 地址。

| 字段 | 固定布局（小端） |
| --- | --- |
| GuestNumberRequest24 | seq u32=1；op u32=2 read/3 write；value f64；reserved u64=0 |
| HostNumberReply16 | seq u32=1；status u32=0..6；value f64 |
| NumberRequest frame15 | 父本次 opaque token32 + GuestNumberRequest24，总56B |
| NumberReply frame16 | 原 token32 + HostNumberReply16，总48B |

read request value 必须正零；write value 有限且零归一。read Ok reply 是有限 Number，
write Ok reply 正零；所有非 Ok value 必须正零。status 固定为 0 Ok、1 Permission、2 Budget、
3 Cancelled、4 Unavailable、5 InvalidInput、6 Protocol。不携带自报 target、message、运行地址
或任意错误 code。Host 系统失败不能变成声明 Business；本版合同不声明 Business errors。

## Native：同一监督器与真正回执

新入口 `ProcessBackend::submit_number`、`ProcessCall::try_number_request/reply_number`；
旧 `submit_host` 仍只接 C3b progress，不能借旧入口执行新业务 profile。C1 Job profile tag5，
发送原 HostContext32，之后仅允许 frame15/16 与原终态；两向固定帧在正文分配前校验
kind/nonce/length。每个 Job 只初始化其对应 profile 的单 pending exchange，没有第二队列
或监督器。父从原精确 module/entry 冻结 spec，在请求交给 App 之前复用 SDK 校验 op/cap。

父安全点一次取 `controlled_number::Request`，通过 `guest()` 取得 typed request。父每次
执行前核验真实 Run/Owner/Instance、当前 grant、冻结完整 endpoint/import 来源与权限，
沿原目标 FIFO 接纳写入，等原 typed ACK 后构造 `request.response(status, value)` 并
`reply_number`。平台不调用 Runtime、没有 Host callback 重入、不能因为等待或满 FIFO
重新运行 guest 或重新提交写操作。

Session 的 seen 门在首次合法请求时永久置位，reply 后也不清除；重复 seq1、额外读/写、
跨 cap op、NaN/Inf/-0、reserved、错 token/nonce、乱序/重复/迟到回执均拒绝。
helper 保留同一个 Store/实例、原 fuel 和 wall，收到 typed reply 后恢复真实 SDK 一步。
每个 Task 的准备/执行截止都不续期。

父端保留原非零 typed 回执为权威失败，actual reap 后才交终态；guest 忽略 Permission/
Unavailable 后返回成功也不能覆盖原失败。新增 Process ErrorKind Permission/Unavailable/
InvalidInput，其余复用 Budget/Cancelled/Protocol；这些分类来自父回执，不能由 child
选择。取消原 job 仍优先返回 Cancelled。原 execution/input 到实际回收才退款，output
继续随最终严格候选保留。非零 ACK 后 guest ABI -1 不会把原 Permission 降格成 Protocol。

写 ACK 表示原运行值修改已经接纳。guest 在 ACK 后 trap 不会撤回已接纳的运行值，亦不能
以重跑或未知结果重试制造第二次写；整个 Host Task 不等于可回滚的作品事务。运行值与
作者/保存/Undo 的原边界不变。

## Web：异步父 FIFO 回执后恢复

新增 `WasmTaskExecutor.invokePublicNumber`：

```javascript
await executor.invokePublicNumber(handle, functionId, wire, {
  signal,
  hostContext: {
    token: originalCallToken32,
    onNumberRequest: async ({seq, op, value}) => {
      // 投递原 App 安全点；以真实 endpoint/current grant 裁决，并等待原目标 FIFO ACK。
      return await originalTypedAcknowledgement(seq, op, value); // {status, value}
    },
  },
});
```

`WebValidatedModule.number_session(functionId, token)` 从原冻结 spec 创建父 Rust
`WebNumberSession`，调用方不能另选能力或目标。Worker 在 status2 发 number_request 并
返回事件循环；父 typed reply 后恢复同一实例。原 `host-task.js` 不改变旧进度 schema，
新 `number-task.js` 只镜像这一有限 ABI。正式 Web 发布必须一并复制两个脚本。

父只允许一次回执；非零 typed failure 在父保留，等原 Worker 结束或实际 terminate 调用后
覆盖恶意成功候选。取消、Stop、撤权、过期 reply 不能恢复退休 Worker；等待父工作不
续原准备/执行截止、不引入 SharedArrayBuffer/Atomics 或额外 COOP/COEP 前置。浏览器
terminate 不是 Native wait/reap 或物理硬实时保证，沿 C3b 原限制记录。

## 中心配方与独立验证门

使用 `/Volumes/App/codex/cell/blueprint-function-library/m6/c3c-center` 存放 target/tmp/
日志/HTTP/QA。执行环境/LFS 预检后，由中心按锁定工具链运行：

```bash
cargo test --locked -p cell_blueprint_function --test public_number_host
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --test number_profile
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --lib controlled_number
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test number_process -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test host_process --test real_process_profiles -- --test-threads=1
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown
node --test blueprint_function_wasm/web/runner.test.mjs blueprint_function_wasm/web/worker.test.mjs
```

`number_process` 非忽略回归执行真实 Core WASM：真实回复后才恢复、actual reap/guard、错
能力/NaN/-0/reserved/序号、第二次写、写 ACK 后 trap、取消/无回复原截止，以及父六类系统
失败被恶意 guest 伪成功吞掉时仍失败。它的父 Number 值是显式平台参考 Host，不是 Runtime。

按 SDK example 配方独立编译 `public_number_guest` cdylib，封口 `cell-function-pack seal`；
将原始 sealed 模块路径设置为 `CELL_PUBLIC_NUMBER_MODULE`，运行 `number_process` 的
`--ignored --test-threads=1`。该门消费真正宏/TaskFactory/SDK read/write，在父真实 typed
reply 后恢复，并核对完整原 scalar response。独立参考值 42.25、写入 0.75 与空写输出来自
测试规格，不以 guest 输出反推 expected。

另有 `actual_sdk_number_envelopes_match_independent_parent_oracle` 门：设置
`CELL_PUBLIC_NUMBER_VECTORS` 为 SDK `public_number_vectors` 直接 Rust oracle 输出，同时
保留上述 module 环境变量。该独立向量固定 read 3.25 / write 42.5，逐字节核对原输入 Wire、
24B Host request、16B typed reply 和最终 Wire，不与前一规格的 42.25/0.75 混用。

```bash
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test number_process -- --ignored --test-threads=1
cargo run --locked -p cell_blueprint_function_wasm --example number_fault_vectors -- /Volumes/App/codex/cell/blueprint-function-library/m6/c3c-center/number-faults
```

实际 Chrome：构建对应 wasm-bindgen validator，把 web 脚本与 `number-probe.html/js`
放到 codex HTTP 目录。fixture/public-number.wasm 为实际封口 SDK guest；
fixture/public-number-manifest.json 写实际 `{"module_digest":"sha256:..."}`；导出目录放
fixture/number-faults。打开 `number-probe.html?autorun=1`，保留
`window.cellNumberProbeReport`、模块摘要、浏览器版本和截图。页面明确标注
`platform-reference-host-only`，不冒充 B2c 真实公开端点/FIFO/授权验收。

正式 App 还须由中心证明真实 opaque endpoint、独立 read/write 授权、目标 FIFO 反压、
Paused 不 Step、Stop/Owner/revoke、变更来源、未知/迟到 ACK、一次写入、实际 Native/Web
以及作者/Undo/保存不受运行值污染。平台测试、Node doubles、编译或本页均不能代替它。
C1/C3b 的 OS/RSS/FD/后代/不可中断回收限制继续适用；本版未扩大 OS sandbox 声明。

Main C3c接入说明：本页的开发命令继续作为配方，不能把旧候选绿色改挂Main。
最终Number guard、SDK/故障夹具、原方向/readiness/reborrow及App正式合同修补已按同版
封存源接入；原Native生产/cfgtest组件和实际首轮/冷开由严格源等价证明保留原身份。
本轮Main Web仍需包含最新Host wrapper修补的新共享validator/Trunk r2及正式应用运行。
旧单独probe或旧C3cWeb不能代替此门，也不提前接Animator/C4/D/E。
