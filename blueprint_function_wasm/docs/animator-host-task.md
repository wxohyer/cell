# 外部 Scene Animator Task 平台（M6C3d）

> 历史设计。该独立业务 Task 已退役，文中的 Web 脚本、探针与部署步骤已失效。当前可用接口见 [WASM 函数包](../README.md)。

日期：2026-10-16。平台基线 `a49fe994`，依赖 Definition/SDK `549f9e16`。
本页记录源码合同和中心配方；尚未运行 Cargo、实际 helper、浏览器或正式 App 验收。

## 显式合同与父权威

新增 `cell.host.animator.task.v1`，复用原六参数 `cell_host_step` ABI、原 24/16 字节让出/
回执布局；旧三 profile、C3b progress、C3c public Number 的字节和入口不放宽。
唯一 codec/validator 在 [Animator SDK](../../blueprint_function/docs-animator-host-task.md)。
read_seconds 与 seek_seconds 各为独立 Task，原 `BoundObject { Animator }` Context、Write
Effect、None epoch、Invocation state，cap 分别恰 `animator.get_phase` / `animator.seek`。
read 无普通输入/一个 Number seconds 输出，seek 一个 Number seconds 输入/无输出。

| Wire | 固定小端布局 |
| --- | --- |
| GuestAnimatorRequest24 | seq u32=1、op u32=4 read/5 seek、value f64、reserved u64=0 |
| HostAnimatorReply16 | seq u32=1、status u32=0..6、value f64 |
| AnimatorRequest frame17 | 原本次 token32 + GuestAnimatorRequest24，总56B |
| AnimatorReply frame18 | 原本次 token32 + HostAnimatorReply16，总48B |

read request 必须正零；seek request 只接受 finite 并归一零。read Ok reply 返回真实有限秒数，
seek Ok reply 正零；非 Ok value 正零。系统 status 与 C3c 一致：0 Ok、1 Permission、2 Budget、
3 Cancelled、4 Unavailable、5 InvalidInput、6 Protocol。系统失败不能变成 Business。

范围、Scene/Prefab 与目标解析全部留在父端：只能从原真实 Scene Owner、冻结 plan/
source/object/call/VM ticket 重建原短借用 proof，逐请求检查当前执行和 read/seek grant，
再调用原 SceneHost。Prefab 必须拒绝，seek 严格 [0,duration] 由真实 SceneHost 裁决。
平台不复制对象解析，不以 token 冒充 proof，不读取 Widget、Project 或运行对象状态。
Guest Wire 没有 target、对象地址、Owner/Instance/RuntimeHandle 或作品写入入口。

## Native 与 Web 真实挂起恢复

Native 新 `ProcessBackend::submit_animator` 和
`ProcessCall::try_animator_request/reply_animator`。`controlled_animator::Session` 保存原
module/entry 的精确 spec，用 SDK 在交给 App 前核验 op/cap；一次合法请求后永久 seen，
ACK 不清除此门。每 Job 只激活其对应 profile 的 exchange，仍只有 C1 原 Supervisor 与
原 job/信用/截止，没有第二调度器或队列。

helper 保留同一 Store/实例和累计 fuel，frame17 让出、frame18 后真实 SDK 恢复。父原
非零 typed 回执保持到 actual reap；guest 吞掉 Permission/Unavailable 后伪成功也不能
覆盖父失败。截止不因排队、请求、等待、回复或恢复续期。执行/input 信用到真实回收后
才退；成功 output guard 跟随原完整候选直到原完成门接纳或丢弃。取消和未知/迟到回执
不允许重试 seek。seek ACK 已接纳的运行值不能因随后 guest trap 被撤回或重新执行。

Web 新 `invokeAnimator`，由原 `WebValidatedModule.animator_session(functionId, token)`
冻结 callable 后生成父 `WebAnimatorSession`：

```javascript
await executor.invokeAnimator(handle, functionId, originalWire, {
  signal,
  hostContext: {
    token: originalOpaqueCallToken32,
    onAnimatorRequest: async ({seq, op, value}) => {
      return await originalSceneSafePointAndTypedAcknowledgement(seq, op, value);
    },
  },
});
```

callback 返回 `{status, value}`，须转原 App 安全点，不重入 RunSession。Worker 返回
事件循环，父真实 typed ACK 后恢复同一实例，不新增共享内存/Atomics/COOP-COEP 前置。
父保留 typed failure 到实际 Worker terminal/terminate，取消/Stop/Owner/revoke 后晚回复
不能恢复退休实例。正式 Web 发布须新增复制 `animator-task.js`，旧两个 Host 脚本仍保留。

## 中心验证与生成物

target/tmp/log/HTTP/QA 使用 `/Volumes/App/codex/cell/blueprint-function-library/m6/c3d-center`。
按锁定 toolchain、`--locked` 和仓库环境/LFS 预检，由中心运行：

```bash
cargo test --locked -p cell_blueprint_function --test animator_host
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --test animator_profile
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --lib controlled_animator
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test animator_process -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test number_process --test host_process --test real_process_profiles -- --test-threads=1
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown
node --test blueprint_function_wasm/web/runner.test.mjs blueprint_function_wasm/web/worker.test.mjs
```

非忽略 Native 门执行真实 Core WASM，覆盖正确读/seek、错能力、NaN/-0/reserved/seq、重复
seek、ACK 后 trap、取消/晚回复、无回执原截止、父六类系统失败不能被 guest 伪成功吞掉。
父参考 [0,1] 明确拒绝 seek=-1，证明范围由父裁决，不冒充真实 SceneHost duration 验收。
测试代码存在不等于实际通过。

SDK `animator_guest` 是真正宏/TaskFactory cdylib；按其例子文档 release/panic abort/
最大内存配方构建后封口。设置 `CELL_ANIMATOR_MODULE` 为 sealed 原始模块；设置
`CELL_ANIMATOR_VECTORS` 为 `animator_vectors` 独立直接 Rust oracle stdout，再运行
`animator_process -- --ignored --test-threads=1`。oracle 固定 read=.25 / seek=.75，逐字节
核 input Wire → Hostreq24 → typed reply16 → final Wire，绕过 Guest factory/continuation
生成 expected。另一个规格门 read42.25/seek.75 明确为平台参考，二者不混用。

```bash
cargo run --locked -p cell_blueprint_function_wasm --example animator_fault_vectors -- /Volumes/App/codex/cell/blueprint-function-library/m6/c3d-center/animator-faults
```

实际 Chrome：构建匹配 wasm-bindgen validator，复制全部 web 脚本（含 animator-task.js）
与 `animator-probe.html/js`。fixture/animator.wasm 为原封口 SDK 模块，
fixture/animator-manifest.json 写实际 `{"module_digest":"sha256:..."}`；导出的敌对模块
目录放 fixture/animator-faults。打开 `animator-probe.html?autorun=1`，保存
`window.cellAnimatorProbeReport`、模块摘要、浏览器版本和截图。页面明确写
`platform-reference-scene-only`，其 .25/.75 参考值不代表真实 SceneHost/短借用 proof。

正式 App 必须另证真实 Scene read/seek、Prefab 拒绝、短借用来源变化、分别撤权、Paused/
Stop/Owner、未知/晚 ACK、原完成 FIFO、一次 seek、Native/Web，以及运行值不写作者/Undo。
本版 Rust 仅完成静态 fmt，JS syntax/diff 通过；Node 宿主/Worker doubles 已运行 60/0。
首轮 54/6 的失败来自新 Worker fixture 的 profile 字段被 VM 常量注入误改，窄修后完整
60 项通过，原始与修正日志位于本机 codex 的 m6/c3d-platform-unit；该结果不代替真实 guest/
浏览器/SceneHost。C4 OS policy 是独立提交，需保留它的模块声明与
入口接线。C1 的 RSS/FD/后代/不可中断回收局限不因新增 Animator 而扩大安全声明。
