# M6C3b 显式受控 Host Task 合同（待中心验收）

本切片新增 `cell.host.task.v1`，复用唯一 LibrarySpec/ExactCallableRef，必须是 scalar Compute
Task、Invocation、QueryEpoch::None、无业务 Context、能力恰为 `cell.host.progress`。
旧 scalar/buffer/typed 三 profile 的无 Host 规则和原 raw 黄金字节不变。
库宏必须显式 `guest:true,profile:"cell.host.task.v1"`；函数沿用 `observations=true` 和真实
`OwnedTaskContext::finite_fold(...).with_progress(label)`，没有自报百分比接口。

新 raw section 为 `cell.blueprint.functions.raw.host.task.v1`，魔数 `CELLBHF1`。SDK raw decoder
与静态 const encoder 均检查同一合同；普通 raw decoder 不接纳新魔数。请求和最终回复复用
原 scalar strict codec，只在核验完整 Host Task 合同后构造只读 scalar 投影。最终 status 0
成功、1 严格声明 Business；system error 不转为 Business。

Guest exports 为 memory、cell_abi_version、cell_alloc、cell_host_step。初始分配必须包含
请求区、16 字节回复区、8 字节 descriptor，开始后禁止再分配 Host 区。第一步 reply=0/0；
后续 entry/input pointer/length/descriptor 保持完全一致，reply 指向固定精确分配。
每次 status 2 是一次真实进度候选：descriptor 的 pointer/length 指向 24 字节
`seq:u32,op:u32=1,completed:u64,total:u64`（全部 LE）。恢复是 16 字节
`seq:u32,status:u32=0Ack/1Deny,ack_completed:u64`。拒绝、错序、重复、错误计数后终止本调用；
最终完成只在最后进度 ACK 后交付。地址只能命中本实例精确分配，不能从外部整数构造 slice。

序号严格 1..32；初始化零加最多 31 个真实 work milestone，总数不超过 32。total 非零，
completed 不下降且不超过固定 total。NativeTask 真实 poll 的成功 work counter 是唯一源。
SDK 每次最多推进一个 work unit，再检查进度；无进度的本地工作继续在同一受 fuel 限制的
WASM invocation 内运行。零进度不能被伪造为 Task yield 或完成。单个 fold 仍有限到 1,000,000。
原 builtin 诊断 Task 仍为初始零加 32 milestones，不受此 profile 的 31 门槛改变。

父 Host 的随机 token32 不写入 guest。父 Request56/Reply48，每对104字节，32对3328字节，
上限4096；SDK bounded label/counter observation 同时经原 invocation 字节/Host 次数预算。
父还必须核验 exact release/capabilities/原 Run grant、调用 scope、当前 Owner、取消、Stop、
队列和 deadline；SDK 不签发这些权威。Native helper 和 Web Worker 在同 Store/实例保留
累计 fuel/原 deadline，通过 IPC 或 Worker message 挂起恢复；不允许 Web 主线程等 Worker，
不引入 SAB/COOP/COEP 条件。平台实现、实际进程/浏览器和 App 运行由中心独立验收。

本分支仅运行 owned 文件 rustfmt 与 diff 检查，未运行 Cargo、Native 或 Web。中心建议门：
`cargo test --locked --offline -p cell_blueprint_function --test host_task`、SDK/macros/Definition
受影响整包测试、wasm32 check 和真实 Host profile Native/Worker lifecycle 回归。

## 真实 Rust guest 配方

`examples/host_task_guest.rs` 由真实宏/factory/finite-fold 求和，输入 iterations 1..4096，
输出 `(sum,iterations)`；独立 cdylib example 不含测试 harness。`host_task_vectors` 共享同一
accumulate 算法，直接 Rust 求和生成六组 strict request/response hex 预期，独立于 Task
挂起调度和 ACK。以下配方由中心执行，生成物全部在 codex 路径：

```sh
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/c3b/sdk-build \
RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432' \
cargo build --locked --offline -p cell_blueprint_function --example host_task_guest \
  --release --target wasm32-unknown-unknown
cargo run --locked --offline -p cell_blueprint_function --example host_task_vectors \
  > /Volumes/App/codex/cell/blueprint-function-library/m6/c3b/host-task-vectors.json
```

原 WASM 位于上述 target 下 `wasm32-unknown-unknown/release/examples/host_task_guest.wasm`，
仍须由正式 pack 消费 raw record，生成 canonical section 并验证新 profile 后才执行。
不与 Cell Web App 同次选择构建，避免 Cargo feature 统一带入平台 imports。向量 stdout
不含授权 token；两端必须执行同一 sealed module/request，再比较原始预期，不能把 oracle
输出当作 WASM 运行成功。
