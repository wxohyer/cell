# M6E2 正式无状态数值资格与 Native 实例复用

2026-10-17 在 Main E1 正式提交 `bbf37707` 上仅接入本阶段 Native 实例资格与共享调用类型。
实际 `sync_reuse` 14 项、引擎 feature 闭集 1 项均通过（15/0/0），共享 wasm32 lib 检查 exit 0；
原始命令、源码与日志见[精选组件证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-instance-qualification-e2-2026-10-17/README.md)。
默认仍为 Fresh；本版没有 Editor 行为变化，既有 C3/C4 双端 GUI 证据保留原身份。
新增 Web 同步执行与作者/App 接入由 D3/E3/E4 接续，共享 wasm 检查不代替 Chrome 运行。

## 资格及作品映射

复用只消费 D2 不可伪造的 `CertifiedSyncModule`。唯一静态权威 `sync_policy` 从
`ValidatedPackage` 找精确成员，验证正式 `cell.sync-number.v1` canonical section、唯一
entry 0、完整 Pure Function/Compute/Invocation 数值合同，再剥离 metadata、闭集重派生、
独立重解析计费覆盖。证书绑定正式 package、原 module/path、entry、contract、policy、
预算和派生代码；调用方不能用旧 module 或一段自报 reset-success 获得证书。

原模块仅直接数值 ABI `run(f64)->f64`，不含 memory、global（包括不可变）、table、
data/element、start、guest imports、间接调用、递归、未知 custom 或未收费指令。
派生代码只增加受控 `cell_sync.charge:()->()`。没有 arena、分配器、SDK TLS 或用户状态
需要恢复；局部值栈/locals 在正常同步返回后退出。Host 新建的 limiter 还要求 memory/table 0。

旧 scalar/typed/buffer 作品仍使用原路径，不能传入本 executor。新 profile 是显式新增能力，
没有既有格式升级、资产重写、UUID/contract 漂移或隐藏迁移。D1 `7f88182d` 是政策研究来源，
本模块的正式运行只消费 D2 证书，未将 D1 探针当作 App 或生产授权。

## 准备、绑定和默认回退

`PreparedSyncCode::compile(&cert)` 在运行前准备阶段编译锁定 Wasmtime 模块，保存不可变
证书绑定、合同约束及成本；不要求 RunOwner，不使用虚假 owner 占位，不创建实例。
App 可将 `Arc<PreparedSyncCode>` 放入已冻结准备结果。编译仍由外部监督约束，不宣称可抢占。

真实 RunOwner/调用来源存在后，`NativeSyncRuntime::from_prepared(prepared, identity, mode)`
只绑定作用域，不编译、不实例化。`compile(cert, identity, mode)` 是独立调用方便利入口，
App 不应在同步求值时使用它。调用 `invoke` 是普通同步 Rust/Wasmtime 调用，没有后台 Task。

`ReuseMode::default()` 是 `Fresh`；每次实际新建 Store/Instance。显式选择
`QualifiedOneSlot` 才能保留一个闲置实例。切回 Fresh 或 `retire_idle()` 立即销毁闲置实例；
禁用后再启用从新实例开始。执行器由 `&mut self` 独占借用，不引入第二调度队列或并发借出。
生产 App 选择开关、Worker 池、跨项目/撤权后的应用路由继续由后续接入独立验证。

## 完整身份与接纳

`CallIdentity` 的 owner 是实际 96 字节，固定顺序如下，所有整数使用原始字节身份或 LE u64：

| 字段 | 字节 |
| --- | ---: |
| RunId | 16 |
| OwnerId | 16 |
| OwnerGeneration | 8 |
| BehaviorInstanceId | 16 |
| InstanceGeneration | 8 |
| InvocationId | 16 |
| TaskId | 16 |

另携带原 Project/Asset/Revision 48 字节来源、当前非零 grant generation 和证书 binding。
这些是不透明宿主数据，不铸造授权或运行身份。调用方必须从当前正式作用域完整编码，不能
截断 RunOwner、丢 generation、用固定 task 或缩短哈希替代。`TaskId` 来自真实 InvocationScope。

闲置池只保存 `CallScope`：前 64 字节 Run/Owner/Instance 及 generations，加精确来源、
grant 与 binding。它不保留任何旧 InvocationId/TaskId。每次借出都传完整当前 CallIdentity，
由必传 `authorize(identity, BeforeExecution/BeforeAcceptance)` 与实际 App 权威分别核验。
两个阶段都收到完整 96 字节；scope 相同不意味着 invocation/task 当前仍有效。
不同 RunOwner/Instance、来源、grant 或证书直接拒绝并淘汰旧闲置实例。

input/output 使用证书的共有 `ScalarConstraints::validate_value`；有限数值和范围均检查，
负零归一化，输出直接复制成宿主 f64。成功不携带 guest 指针或 memory view。
`SyncOutput` 持有原 caller output-credit guard；旧结果保留时可复用数值实例，因为结果
已经完全独立且该 guard 仍留在原结果。execution guard 至实际同步调用返回和 frame 清理后释放。

## 预算、取消和清理

平台共用数据位于 `sync_execution`，不依赖 Wasmtime。`CallAdmission` 消费一次原 admission；
Native 用 Instant，Web backend 用 `performance.now()`，不在 wasm32 调用 std Instant::now。
不含 Web backend 的静态 wasm 构建返回过期 admission。浏览器时钟不提供强实时抢占保证。

每次调用创建全新 Frame，只有本次 gas/used、deadline、Cancellation 和同步 ChargeHook，
没有 Run、grant、业务对象、Host handle、issuer、来源或持久 payload。执行前精确 `set_fuel`，
正常返回后 `set_fuel(0)`。Store 保留时 Frame 必须已经 take/drop，所有旧 meter/cancel hook
已经移除；fuel、错误状态、输入/输出与 guest TLS 不跨调用继承。异常路径不归池。

`Ledger::new(initialization_units, execution_units, output_bytes)` 是调用方给定的累计后端
预算；新 Frame 不重置它。每次调用包括复用都预扣证书的完整初始化 units、最多本次 gas
预约和 8 字节数值输出预算；所有已收费工作与输出预约不退款。对已知终态仅释放证明没有
使用的 gas 预约，未知完成/展开保留预约；错误 gas_used 只表示已观察前缀，不等于全部预约。
初始化与 gas 分列，不把热池的静态初始化成本清零。

必传 `ChargeHook = Arc<dyn Fn(SyncCharge)->bool + Send + Sync>` 同时把 Initialize、Output
和每条 Execution(1) **同步**扣入原 VM/Run 账本。初始化/输出在 guest 前，Execution 在对应
指令执行前；任一拒绝就停止，不允许先执行算法、返回后再汇报成本。没有生产默认 true hook。
本地 Ledger 与原 VM meter 双重收紧，不依赖 guest 自报，不在 WASM crate 重建 VM 权威。
初始化/输出拒绝时仍保留已做的本地预约，原 VM 已消费额度不退。

Cancellation 是一次 token：只能 claim 一次，失败/展开也退休；旧 token 无法绑定下一调用。
每个 charge 和接纳时检查取消/原 deadline，BeforeAcceptance 后再次检查；最后使用原子
CAS 将 Active 变成 Accepted，取消与成功有一个线性化终点。接受后迟到取消不会污染后继调用。
循环的每条回边都经 D2 静态证明的 charge；还有独立 Wasmtime fuel 防线。Compile 与引擎
私有分配不是客体 charge 的可抢占范围，不声称硬 CPU/RSS cap。

正常成功且完成 frame/fuel 清理、原授权接纳后才归池。trap、fuel/gas、取消、截止、非有限/
约束输出、协议错误、撤权、身份改变及 Rust 展开一律不归池；slot 先从 runtime 取出，
所有早退/未知结果通过所有权销毁。只有成功的清洁路径重新设置 idle。

## 中心验证入口与边界

本版 Main 的实际最窄门如下，均使用锁定工具链、`--locked --offline` 与专用构建缓存：

```bash
cargo test --locked --offline -p cell_blueprint_function_wasm --no-default-features --features native-backend --test sync_reuse -- --test-threads=1 --nocapture
cargo test --locked --offline -p cell_blueprint_function_wasm --no-default-features --features native-backend --lib sync_reuse::engine_tests::native_engine_feature_closure_accepts_sync_shapes_and_rejects_gc -- --test-threads=1 --nocapture
cargo check --locked --offline -p cell_blueprint_function_wasm --no-default-features --target wasm32-unknown-unknown --lib
```

`sync_reuse` 回归直接构造正式封包与证书，执行实际 Wasmtime：

- 显式池两次使用相同实际 Store/Instance id；默认 Fresh/关闭后不同 id。
- 旧输出及其信用仍保留，下一调用输出独立；execution 信用实际返回后释放。
- 每次新 meter，初始化/gas/output 累计，hook 在归池前 drop，不随 idle Store 存活。
- 运行中有界 loop 取消、fuel/gas 拒绝、deadline、接纳期间取消与已消费 token。
- trap、NaN/合同范围输出、撤权和展开后下一次强制新实例。
- 当前 Invocation/Task 完整前后核验，RunOwner/Instance/来源/grant/package 任一变化拒绝。
- 共享 VM 初始化与逐指令拒绝先于对应 guest 工作。
- 旧 arena profile，以及伪装正式 profile 的 hidden memory/global/table/data 均不能静态合格。

本次 15 项实际通过，首门 `-vv` 出处为 Main 09ff，逐门源码与 index 保持。测试中的 owner/source/credit/hook 是受控 fixture，不代表
真实 App grant、作者发布/保存重开或 GUI 验收。Web 只复用公共类型，实际同步 Web 执行与
App 作者闭环由 D3 接入；本版不声称 Web Worker/instance 池完成。
没有新性能结论或复用收益；[E1 基线](instance-baseline-e1.md) 的真实成本收据与此后的
同发布、同输入 fresh/reuse 比较仍由中心独立采集，保留无收益时默认 Fresh 的回退。

2026-10-16 源码复审补丁：初始化/输出 Hook 返回后、实际 export 入口前分别重验原
admission/取消门。若 Hook 已关闭调用，不再创建 Store/Instance；若实例设置耗尽余量，
不再进入 export。成功返回还必须有至少一次 instruction charge 且未压制 Host 失败。
新增 Native 回归在 Output Hook 内取消，要求 instances_created 与 Execution hook 都为零，
旧 meter 已 drop、预付初始化/输出不退。该回归已包含在本次 `sync_reuse` 14 项实际通过记录中。
