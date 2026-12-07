# M6E3 Web 实际实例池与双端同发布基线

本版在 Main D3 正式提交 `c83e2bc0` 上初次接入 E3 的 8 个源码路径，当时逐路径与已封存
E3 r3 `b47fb2f9` 产品源相等；后续r4只改共享Web时钟helper与pool两文件。保留 D3 已验证的数学坐标与首次实际工作计时修复；
`sync_web` 只保存准备对象与 pool re-export，同步调用唯一实现在 `sync_web_pool`。
默认仍为 Fresh。早期 E3（D4 错误政策前）实际 Native12 rows、Chrome5/0/0，完整
archive/package/module/certificate、IEEE754 bits、语义账本和实例计数核对通过；
oracle、reused count、archive 三类篡改均拒绝。原始组件来源保留，Debug并行时间不作为
release收益证据。Native有效cfg沿D3 r3原产品及本阶段实际验收，E3 r3新Web产品已封存，
r3两次quiet实际Deadline拒绝保留原记录，未验收通过；现接入Web-only一次性调用窗口，
省去逐指令重复elapsed→Duration转换，按原start保守end（1ns及向下ULP）收紧。
finite/backward检查、取消/预算优先次序与Core原绝对deadline保留，Fresh不变、Native生产cfg不变。
r4纯clock3/0、新ChromePool5/0/0通过，新Web实际saved3输出7并保存冷开再次输出7。
r4首Run同步browser trap的Deadline原红保留，后继一次同saved3独立Run成功；不抹首次拒绝。
撤销原digest授权后prepare实际拒绝；可见saved3/3nodes2wires及原包保持，未操作作者。
Web未提供machinefull权威Query/history/cursor，不将可见检查扩写为完整作者权威比较。最终见[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-web-instance-pool-e3-2026-10-17/README.md)。

## 真实同步执行及实例资格

`sync_web::PreparedSyncCode::compile(cert).await` 是运行前异步准备，唯一编译和证书来源。
新 [sync_web_pool](../src/sync_web_pool.rs) 通过其不可替换的 `module()/certificate()`
只读接口创建实际 `WebAssembly.Instance`，保存真实 Instance、导出 run Function 与受控
charge Closure。`invoke` 直接同步 `run.call1`，返回普通 `SyncOutput`；求值不返回
Promise、不创建 Worker、不使用 Task 结果冒充同步 Function。

复用限定在 D2 `cell.sync-number.v1` 的静态无状态子集。没有 memory/global/table/
segments/start/guest imports，派生模块唯一增加受控 charge，局部栈和 locals 随调用退出。
旧 scalar/typed/buffer arena 与 guest reset 不能获得资格，旧 Task 路径保持原样。

`ReuseMode::Fresh` 默认每次新实例；`QualifiedOneSlot` 显式保留一个清洁实例。
切换模式、`retire_idle()`、作用域/授权失败都会移除旧闲置实例。池持有的只有精确
certificate binding、Run/Owner/Instance 前 64 字节及 generations、source48、grant，
不保存旧 InvocationId/TaskId；每次完整 96 字节身份交给原权威的前后授权门。
新 Run/Owner/Instance、来源或 grant 需要新的 runtime 绑定，不能重标旧池进入新项目。

Closure 只捕获 `Rc<RefCell<Option<Frame>>>` 间接槽；Frame 只在实际调用期间存在，
保存本次 admission/wall、gas、cancel 和 VM meter。每次借出创建新 Frame，返回后 take/drop；
保留 Instance 时该槽必须为空，旧 meter/信用/输入/输出均不留在 Closure 中。
调用方的 execution guard 在同步返回和清理后释放，output guard 随完全复制的 f64 返回。
旧输出保留时仍可安全复用数值实例，其值和信用不归入下一调用。

共享 `sync_execution` 提供原 admission、完整身份、一次 Cancellation claim 和原子
acceptance CAS、累计 Ledger、必传 ChargeHook 及闭合失败类型。初始化成本每调用都收费，
包括热复用；Initialize、Output(8)、每条 Execution(1) 均在对应 guest 工作前同步扣原 VM
token。本地 Ledger 双重收紧，不新建原 VM 权威，不在执行之后才补报成本。
input/output 使用原合同数值约束，完整 IEEE754 oracle 比较前统一负零。

trap、gas、取消、deadline、NaN/约束输出、协议异常、授权拒绝全部淘汰该实例。
进入 JS/WASM 前先取走 idle，并标记 unknown completion；只有实际返回、取走 Frame、
完成接纳/清理的已知终态才清除此标记。未知跨边界退出不能恢复池；后继调用 Unavailable。
Rust/JS 非局部退出、panic-abort 不能被描述为已回收堆；本版不承诺 JS GC、RSS 或硬内存 cap。
浏览器主线程在同步调用中不能处理新的 UI event；安全界限来自预先冻结 gas、每个 charge
的取消/时间门和完成接纳，不能宣称主线程可被外部异步取消抢占。

## 实际测试与同发布 oracle

[browser harness](../tests/sync_web_pool.rs) 是 wasm-bindgen 的真实浏览器测试，五组覆盖：

- 实际同一 Instance 重复调用、不同值输出、原输出 guard 保留；旧 VM meter 在归池前 drop。
- trap、NaN 协议失败、真正循环中的 charge 取消和 VM 预算拒绝后，下一次必须新实例。
- RunOwner/source/grant 变化拒绝；当前 Invocation/Task 完整前后校验；撤权和接纳取消竞争。
- 同一已编译模块的 Fresh / QualifiedOneSlot 对照，固定 warmup1 + 每模式5样本，交替次序，
  完整保留逐次 duration、实例 id/reused、gas/初始化/输出账本与失败。
- Output Hook 内取消后，不再创建 Instance/进入 guest；旧 meter 在错误返回后已 drop，
  已预约初始化/输出不退。Hook 后与 export 前均重验原 admission，成功必须实际发生 charge。

D3 `eeff29a8` 原 Fresh browser tests 继续使用本 driver，不改旧 oracle。
未知非局部 Rust 退出的实际 browser 注入尚未运行，不能把 known trap 测试扩大为所有未知
退出的动态证明；未知门目前由所有权和先 take/poison 顺序保证，中心仍需审阅该边界。

Native [sync_instance_compare](../examples/sync_instance_compare.rs) 与 Chrome 使用同一个
[静态 fixture builder](../tests/support/sync_pool_fixture.rs)：同 canonical Number module、
完整 package/license、archive、证书、输入 bit patterns 与独立 Rust identity/zero oracle。
实际结果比较完整 64 位 f64 bits，不用 guest 输出生成 expected，不只比较 JSON 数值。
Native 导出实际 `identity.cellfn`；报告包含 archive/package/module/certificate 全摘要。
两个平台独立重建后必须逐字节身份一致，否则核对器拒绝。

[check_sync_instance_reports.py](../examples/check_sync_instance_reports.py) 检查 Native 完整
JSON 与 Chrome JSON/唯一日志 marker；要求真实 Chrome User-Agent、全部12条通过、每模式
5个正式样本、完整 bit oracle、相同 gas/初始化/output 累计值，以及 Fresh6 实例/Reuse1
实例+5次复用。它另验 Native 保留 archive 的 SHA，不修补失败报告或合并不同发布。
输出新的严格核对收据，只分列两平台样本统计，不计算不公平的平台性能倍率。

计时是实际 backend 单个数值调用；`instantiate_ms` 包含本 driver 的新 Slot/Host imports/
实例构造与 export 查找，不是引擎纯 constructor 的唯一成本。复用项为零表示本次没有创建
实例，不意味着整个调用零成本。分位数 nearest-rank，失败不剔除成成功，零值/粗计时照留。
Native 与 Chrome 编译优化、时钟、负载不同；这不是 App/VM 高频吞吐，也不是复杂算法基准。

## 中心配方

以下全由中心串行执行，输出/缓存仍在 `/Volumes/App/codex`。以下保留组件复现配方；本版早期组件实际记录见精选证据，Editor 产品另列。
整合顺序：D2 → E2 → D3（含 getters）→ E3 driver → D3 的 re-export 窄接线。
`src/lib.rs` 同时保留 `sync_web` 与受 wasm/web-backend cfg 的 `sync_web_pool`。
还需 D3 的 `web-backend` wasm-bindgen-futures 正式依赖；不自行升级锁定版本。

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/e3/target cargo build --locked -p cell_blueprint_function_wasm --example sync_instance_compare
/Volumes/App/codex/cell/blueprint-function-library/m6/e3/target/debug/examples/sync_instance_compare /Volumes/App/codex/cell/blueprint-function-library/m6/e3/native-run-01
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/e3/target cargo test --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown --test sync_web --test sync_web_pool -- --nocapture
python3 blueprint_function_wasm/examples/check_sync_instance_reports.py /Volumes/App/codex/cell/blueprint-function-library/m6/e3/native-run-01/raw-native.json /Volumes/App/codex/cell/blueprint-function-library/m6/e3/chrome-run-01.log /Volumes/App/codex/cell/blueprint-function-library/m6/e3/cross-receipt-01.json
```

中心沿既有 wasm-bindgen-test-runner/Chrome 配置启动真实 Chrome，不把 wasm compile 当 browser
通过。原始浏览器报告同时输出 `M6E3_BROWSER_REPORT=<JSON>`，并保留在测试页面对应 realm 的
`m6e3InstancePoolReport` JSON 字符串；保留完整 stdout/stderr、版本、源码/binary SHA 与构建
profile。原始日志含多个 marker 时核对器拒绝，需按实际单轮原件分开保存。
Native compile 也需外部进程截止监督；本 harness 不创建 helper 子进程。

中心还应执行：错误 oracle bit/篡改 archive/假 reused count 的新副本应被核对器拒绝；
保留首次失败，不重命名旧报告为新通过。共同回归至少包括 E2 `sync_reuse`、D2
`sync_number_profile`、D3 `sync_web` 和本版 `sync_web_pool`，再检查静态 wasm 无 backend/
含 web-backend 两配置及完整 check_docs。

## E2 对 D2 的静态 API 复核

本版直接读取 `cc71652d` 的共享权威源码和 D3 `ef4b7f58`，没有等中心才核对接口：

| E2 消费点 | 已核对来源 |
| --- | --- |
| `CertifiedSyncModule::validate(&ValidatedPackage, &str, SyncBudget)` | D2 返回 `Result<_, ModuleError>`，私有字段，正式包成员和合同绑定 |
| `derived_bytes/binding_digest/budget/initialization_units/section` | D2 均提供对应只读签名，budget Copy，section 返回 ModuleSection |
| `MAX_EXECUTION_UNITS/MAX_INIT_UNITS/MAX_OUTPUT_BYTES/OUTPUT_BYTES` | D2 均为 u32，分别 1M / 500k / 8192 / 8，与 E2 类型和收费一致 |
| `ScalarConstraints::validate_value(Number, Number)` | 既有公共约束验证返回归一化 ScalarValue，E2 未另写范围规则 |
| Web `PreparedSyncCode::module/certificate` | D3 提供 pub(crate) 只读 getters；E3 不替换原模块或证书 |

这只是源码签名/所有权核对，不代替 Cargo/wasm/Chrome。当前没有性能数值、收益或生产池
验收结论；[E2 合同](instance-qualification-e2.md) 的 Native 资格与应用权威验收仍开放。

2026-10-16 源码复审核准的权威边界：RuntimeHost 在 dispatcher 前后原有
`library_preflight(scope,call,binding)` 才是当前完整 scope/source/grant 的正式双门；
App 薄闭包依赖此门，不新建或重入 RunSession。复审另确认旧候选的 meter 仅扣累计 steps、
App 每 call 默认 2 秒，没有继承原单 slice/2ms 余量。D2 `058cfb28` 已按源码修正：原 slice
与累计 instructions 同步扣除并进入 StepResult，初始化库存独立累计，output 按字节计；
原 advance absolute deadline 绑定一次，每门重验，App 后端 wall 只取原剩余时间，原 meter
sticky failure 保留 Cancelled/Timeout。相应早期组件回归已实际执行，保留原阶段来源。后端有限 gas 不能作为
2ms 墙钟证明，实例构造/引擎调用也不提供硬实时抢占。
组件 Native12 与 Chrome5 已实际通过；未知非局部退出注入、Editor 产品和性能资格不由这些结果覆盖。
