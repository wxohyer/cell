# Native 三 profile 子进程候选适配（M6C2）

开发基线 `87169fb0`，独立整合基线 `e14b555e`；2026-10-17 正式主树在 C1 `a4f13357`
上暂存 C2 增量，依赖 [C1 唯一协议及监督器](native-process-c1.md)。代码提供显式
`native-process-profiles` feature。C2 本身不切换应用生产后端；C3a 正式路由接入见
[Native 函数 helper](../../app/cell_editor/docs/native-function-helper.md)，该接入正在中心验收。主树 C2 联合 fault6/0、实际
Wasmtime helper8/0，旧 API native_backend 8/0/0ignored、native_typed 4/0/0ignored、native_buffer 6/0/0ignored，以及
shared/Web wasm library 编译均通过，三个门均 exit0/source_equal=true。
[验收记录](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c2-2026-10-16/README.md)保留原始失败及
修补前后结果。这里没有 App 发行、GUI 或 OS sandbox 验收结论。

## 正式入口与权威

`real_profiles::ProcessBackend` 包装原 `process::Supervisor`；调用方注入已核验
`HelperPlan`、原 `Admission`、精确不可变 `ValidatedModule`、entry、包摘要、48 字节来源，
以及原父端 execution/output credit guards。完成 waker 由原监督器实际回收后一次发布，
迟于完成才注册也可通知，不另设等待线程或队列。`ProcessCall::try_recv` 只消费一次实际 wait/reap
后的收据，使用父保留的完整原合同重验成功或 Business Wire。子进程不拥有 grant、Run、ticket、
permit、Bytes issuer、TypeSource 或 Project 权威；nonce 仅做关联。

`ValidatedProcessOutput` 保留不可拆出的 `ProcessOutput` 和 output guard。buffer Job 输出 ceiling 由原 callable Bytes 约束 checked 求和收紧（至多 16 MiB），
helper 的 HostCall 在 allocation 前按同一 ceiling 拒绝超额。buffer 输出保持原
slot 映射与原控制消息；父端用严格 `validate_completed_lengths` 验证完整集合，后继应用仍须经
原 Bytes issuer/运行类型绑定与统一完成门接纳。FIFO 满时调用方保留同一个对象，只重试完成接纳。
本适配器不重跑算法，也不新建运行调度或监督器。

父端调用方必须在提交前取得涵盖实际 IPC 复制与解析峰值的信用；`Box<dyn Send>` 只持有该信用，
不铸造新信用。typed 原始输入/输出各至多 1 MiB，父端严格解析沿 SDK 固定 36 MiB staging
预算；buffer 输入/输出各至多 16 MiB、单块 8 MiB、256 slots。还应计入有界控制帧、chunk 帧、
module 原始字节与关联表，不能把两个进程的复制计成 zero-copy。编译缓存、Wasmtime 私有分配与
进程 RSS 继续是独立边界；本切片不提供硬 OS 内存上限。

## 专用 helper

`cell-function-runner` 只读一个父创建 Job，无故障 CLI 模式，不搜索 Cargo、checkout 或资源路径。
组合根通过 C1 `HelperPlan` 注入其绝对路径/hash；发行包拷贝、签名、更新和清洁环境定位属于
后继发行子版，本切片未完成实际发行验证。C1 fault peer 与正式 helper 是两个独立 binary。

helper 重验原始模块摘要、静态 profile、entry 与请求，复用现有 workspace 锁定的 Wasmtime、fresh Store、
fuel、epoch 和严格 ABI。编译准备完成后才发送 Prepared。父端 C1 wall 监督始终覆盖实际子进程
启动、准备、guest、读写和退出；helper 不退出时不能提前成功或归还 execution credit。

- scalar 使用原 64 KiB Control/Candidate。
- typed 成功的原始 Wire 固定放 slot 1，用显式 InputChunk/OutputChunk 传输，Control 和成功
  Candidate 均为空；不使用 JSON base64 或一个无界整包 Vec。
- buffer 原输入、输出槽保持 `BTreeMap<u32, Vec<u8>>` 稀疏身份，使用原 SDK 有界 HostCall；
  只在子进程内持有临时 transport，没有业务 Host 或持久 payload store。
- 三 profile 的 status 1 均使用独立 CandidateStatus1 帧，携带完整严格 Business Wire、无输出
  payload。父端重新验证声明 code/field；系统失败只发有限 Failed tag，不伪装 Business。

Native 原公开 `submit`、`submit_typed`、`submit_buffer` 的错误行为保持原样；只有 crate 内部
child candidate 模式对 scalar/typed 保留经过状态、内存范围及预算检查的原始 status0/1 Wire，
在实际退出回收后由父端按冻结合同复用正式 SDK decoder。父端产生的系统 NodeError
保留 SDK 类别、固定 code 和 field，App 复用原 SDK 错误映射；guest 不能自报系统分类。
buffer 仍沿原 HostCall 严格完成校验及候选路径。Failed 仍只有原有限系统 tag，不携带 NodeError。

## 中心验证入口

```bash
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test real_process_profiles -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --lib
cargo test --locked -p cell_blueprint_function_wasm --test native_backend --test native_typed --test native_buffer
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --target wasm32-unknown-unknown
```

实际 helper harness 覆盖三 profile 同字节成功/声明 Business、恶意 ABI、fuel、独立 child crash、
取消/迟到终态、STOP 后父截止与实际 reap、候选保留期间的 output guard、近 1 MiB typed 双向
原始 Wire，以及 16 MiB buffer 稀疏槽输入。STOP 测试每 profile 等待原准备截止，运行约 30 秒。
它们是执行器测试；原 App ticket 接纳、GUI、Native 发行/干净 PATH 和完整 OS sandbox 尚未验收。
