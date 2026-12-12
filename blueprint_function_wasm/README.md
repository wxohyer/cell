# cell_blueprint_function_wasm

负责 WASM 函数包的静态校验、打包和有界 Native/Web 执行。函数合同来自
[`blueprint_definition`](../blueprint_definition/README.md)，guest 包装和共享 Wire 来自
[`cell_blueprint_function`](../blueprint_function/README.md)。应用准备工程来源与运行授权，
[`cell_player`](../player/README.md) 持有执行 Host，[`cell_runtime`](../runtime/README.md)
接纳完整候选；本 crate 不拥有作者状态、作品权限、Widget 或 VM。

| Profile | 用途和隔离边界 |
| --- | --- |
| `cell.scalar.v1` | 无 imports 的标量计算 Task。 |
| `cell.buffer.v1` | 有限 Bytes Task，只提供八个固定传输 imports。 |
| `cell.typed.v1` | 无 imports 的有限复合值 Task，不接收 Bytes。 |
| `cell.host.task.v1` | [受控进度 Task](docs/controlled-host-task.md)，显式让出并恢复，不开放任意 Host。 |
| `cell.sync-number.v1` / `cell.sync-number-errors.v1` | 独立的同步 Number Function；后者增加声明式业务错误。参见[同步合同](docs/sync-number-function-d2.md)、[错误合同](docs/sync-number-errors-d4.md)和[双端实现](docs/sync-business-backends-d4.md)。 |
| `cell.node.v2` | 独立的节点清单与二进制调用帧，使用 [NodeContractV2](../blueprint_function/src/node_v2.rs) 声明能力。 |

## 节点清单与调用

`cell.node.v2` 是节点二进制帧的协议标识。节点清单固定物理入口。模块、节点和端口都使用
具名 JSON 对象，所有字段必填，未知字段、重复键、同方向端口重名、重复能力与重复错误码均拒绝。
没有声明的能力、输入、输出、错误码写成空数组。不同语言生成的 Wasm 使用同一清单。

使用 `cell-function-pack seal-node INPUT.wasm MANIFEST.json OUTPUT.wasm` 将清单写入
Core Wasm。输入模块和成品各限 8 MiB，清单限 512 KiB。输出必须是新文件。
`cell-function-pack inspect OUTPUT.wasm` 按自定义段选择协议。两条命令对统一节点都返回
包含 `digest` 和完整 `manifest` 的 JSON，不实例化模块，不授予执行权限。
单独的节点清单可用于执行器测试。项目导入要求完整的 `.cellfn`，其中的 ABI 2 模块必须同时包含下述对象契约。

快照对象使用 `cell-function-pack seal-object INPUT.wasm API.json OUTPUT.wasm`。
[ObjectApi](../blueprint_function/src/object.rs) 描述一个库中的一个对象类型、公开字段、构造器、
方法和事件。封装端生成规范 JSON 段 `cell.blueprint.api.v1` 和物理节点段，各限 512 KiB。
`inspect` 在 `object` 中返回语义描述。加载时逐项重建和比对物理段，禁止所有宿主导入。
为保证对象可在原生助手和 Web Worker 上执行，最多允许一张函数表，必须声明上限且不能超过 4096 项。
构造器位于索引 0，按字段顺序接收标量并返回状态记录。方法按声明顺序编号，
第一个输入是状态记录。写方法先返回新状态，然后是业务输出，有事件声明时末尾追加
最多 32 个 i64 索引组成的数组。索引从 0 开始，对应本方法的 `emits`，每个事件携带提交后的快照。
读方法只返回业务输出。支持布尔、i64、有限 f64 和最多 4096 字节的有界 UTF-8。
原生执行器在调用前后核对字段顺序、类型、约束和事件下标，并检查三块 ABI 内存互不重叠。

[静态校验](src/unified_v2.rs) 要求导出本模块的内存和以下三个本地函数。
所有函数均返回单个 i32，宿主导入还须声明对应能力，同一操作只能导入一次。

| 函数 | 参数 |
| --- | --- |
| `cell_node_v2_abi_version` | 无 |
| `cell_node_v2_alloc` | i32 |
| `cell_node_v2_invoke` | i32 × 4 |
| `cell.cap.bytes.read`、`cell.cap.object.call` | i32 × 4 |
| `cell.cap.bytes.write` | i32 × 2 |
| `cell.cap.progress.report` | f32、i32、i32 |

[原生执行器](src/unified_v2/native_executor.rs) 在进入客体前核对所选节点的输入数量和类型，
返回后核对输出或声明的业务错误码。模块的导入集合用于链接，实际宿主回调还要求所选节点声明
相应能力，并由运行宿主授权。复合值端口只检查顶层类别，内部结构由具体合同处理。

## Profile 注册与 ABI 边界

作者引用、静态包和发布注册共用 [ABI 与 profile 分类](../blueprint_definition/src/function_library.rs)。
只做静态校验的构建无需创建执行器的取消令牌占用状态或进度会话。

| 入口 | Native 与 Web 的判定范围 |
| --- | --- |
| [ModuleSection](src/section.rs) 与 [ValidatedPackage](src/package.rs) | `cell.blueprint.functions.v1` 只接收 ABI 1，允许表中四种 v1 Task 和两种同步 Number。ABI 2 仅从已验证的双段对象生成 [项目目录](src/section/object.rs)。 |
| [Editor 发布](../editor/host/src/publication_service.rs) 与 [Player Task](../player/src/application_runtime_host/function_tasks.rs) | 共用 [supports_task_or_node_release_profile](src/release_profile.rs)，注册四种 v1 Task 和 `cell.node.v2`。[发布构建](../publish/src/build.rs) 对程序调用和包内模块分别检查。 |
| [Player 外层](../player/src/application_runtime_host.rs) | `supports_function_release_profile` 额外注册两种同步 Number，供[独立运行器准备](../app/cell/src/prepare.rs)核对实际调用。 |

注册仅检查目标与名称。v2 节点经 [ValidatedNodeV2Module](src/unified_v2.rs) 校验，
普通 `seal-node` 的产物可用 [PreparedNodeV2Libraries](../player/src/functions/unified_v2.rs) 显式登记。
`seal-object` 的产物可以用 `cell-function-pack pack OUT.cellfn --license license.txt=LICENSE_FILE --module code/engine.wasm=SEALED_WASM`
打包。归档保留原始模块字节，读取时重建并核对目录与物理入口。模块在项目中的可见性和执行授权分开管理。

[对象任务](../player/src/application_runtime_host/function_tasks/object.rs) 使用相同的二进制帧。
Native 走固定摘要的 [独立助手](src/real_profiles.rs)，Web 走 [同源 Worker](src/unified_v2/web_executor.rs)。
项目调用的单帧上限为 64 KiB。Worker 不接收宿主导入，只接受至多一张显式限长到 4096 项的表。
当前页面最多同时持有两次 Worker 调用，准备限时 10 秒，执行和回执校验限时 2 秒。

[公开 UI Number](docs/public-number-host-task.md) 与 [Scene Animator](docs/animator-host-task.md)
记录旧版独立业务 profile。当前 v1 静态入口和上述产品注册均拒绝这两个旧名称。

Profile 独立验证，不从旧 profile 推断新能力。同步后端默认 `Fresh`；Native 与 Web 的显式
单槽复用需要相应资格、当前执行授权以及正确的调用身份，失败不得把污染实例归还池。
见[Native 资格](docs/instance-qualification-e2.md)、[Web 池](docs/web-instance-pool-e3.md)与
[实例成本基线](docs/instance-baseline-e1.md)。Task 的 fresh 实例/Worker 不因此复用。
产品导入流程见[项目函数库](../app/cell_editor/docs/function-libraries.md)；交付时各端的实际运行、
异常与限制见[阶段证据索引](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。

## 静态入口

- `ValidatedModule::validate` 先限制原始字节和解析预算，再执行 Core WASM/profile 验证，
  校验最终 JCS section、完整合同、完整类型表和 entry 映射，返回不可变模块。标量与 typed profile 拒绝 imports；buffer profile 仅允许精确八个受控传输 imports。三个 profile 均拒绝 start、
  非白名单 exports、未限制的 memory/table 与禁用提案。
- `pack::seal_module` 读取 SDK 的固定静态 raw 记录，生成最终
  `cell.blueprint.functions.v1` section，再重验最终模块。全程不实例化、不调用客体。
- `ValidatedPackage` 校验 manifest、nodes、index 与每一文件的长度和 SHA-256，以及模块间
  唯一函数分布和合同一致性。ZIP 和目录输入都经过同一包校验；许可文件必须被索引。
- `cell-function-pack` 提供 `seal`、`seal-node`、`pack`、`pack-dir`、`inspect`。创建输出使用新路径，
  不覆盖已有发布物。包摘要绑定规范索引，模块摘要绑定最终原始 WASM 字节。

包上限为 128 文件、展开总量 16 MiB、单模块 8 MiB、nodes 1 MiB、index 64 KiB、解压比
100:1。ZIP 在构造归档对象前核对条目预算，拒绝 ZIP64、链接、重复/越界/重叠条目与路径穿越。
静态校验成功仅表示满足当前合同和 profile；批准加载与项目发布不由本 crate 决定。
目录 CLI 要求调用方提供稳定目录：检查后再打开路径不能防御恶意并发替换。正式项目导入
应读取已取得的包字节或受控快照，不能把该便利目录入口当作 rooted/no-follow 安全边界。
`pack-dir` 的 I/O 失败可能留下未完成的新输出目录；Project 发布必须另走 sealed import。

## 后端 feature

静态包、section、profile 与打包 API 不要求执行后端。`native-backend` 只在非 wasm32
目标引入 Wasmtime，`web-backend` 只在 wasm32 目标提供浏览器绑定；独立 crate 默认启用
两种能力以保留探针命令。Workspace 依赖默认关闭这两项；静态使用方不链接执行器，
产品运行由 Player 和应用组合根按目标选择后端。`native_backend` 回归与 Native 探针也受 feature 守卫。

## Native helper 与退出保证

`native-process` 在 Unix 非 wasm32 目标提供父端有界 IPC 和一次退出回执；
`native-process-profiles` 另提供 `cell-function-runner` 及受控 profile 适配。组合根注入
已验证的 helper 路径与摘要；父端保留候选和 credit 到真实 wait/reap，并再验证候选。
见[父端监督](docs/native-process-c1.md)、[三种计算 profile 的子进程适配](docs/native-process-profiles.md)
和[可信启动资源约束](docs/native-process-resource-policy.md)。这不是完整 OS 沙箱或进程 RSS 保证。

`process::Supervisor::drain_state` 只读观察 `active_jobs`、`owned_credits` 和 `quarantined`，
不初始化 helper，不授执行权限或额度。credit 在原 guard 析构后才退出计数；取消或丢弃
本地 Task 不等于子进程已回收。jobs 与 credits 均归零才算排空；sticky quarantine 独立，
重新建 Run 不会解除。真实进程与运行器验收边界见 [C6 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c6-evidence.md)。

## 执行与所有权

进程内 Native 后端使用锁定的 Wasmtime 与 Cranelift，禁用 WASI、组件、线程与全局磁盘缓存。
`NativeBackend::submit` 只接受已校验模块，先验证完整请求，再进入有界队列；返回的 task
支持取消和一次终态接收。每次调用使用全新 Store/实例，版本查询、alloc、invoke 共用
10,000,000 fuel 和 2 秒客体截止，epoch tick 为 10 ms。准备阶段含排队共 10 秒，
编译 1 并发/4 排队，调用 2 并发/16 排队。

缓存按原始模块摘要索引，最多 8 模块/32 MiB 原始字节；它不等于编译代码 RSS 上限。
热缓存命中直接取得不可变模块，不排在冷编译后面；被执行准备持有的条目不可淘汰，
全部条目被占用时新缓存插入明确返回预算错误。取消待处理任务同步移除队列项、释放其
原始字节引用与排队槽，不等待工作线程逐项取出。
响应经有界复制、Wire 校验后一次发布，完整 tuple 或已声明业务错误才可见。
NativeOutput 持有 staging permit 直到释放，累计 staging 上限 1 MiB。
取消、迟到结果、关闭和错误路径释放队列与 staging；已开始的编译仍受引擎调用本身约束，
不能将拒绝迟到结果描述为可抢占编译或进程级内存隔离。

Web 使用相同 Rust 静态与 Wire 校验；受控 `worker.js` 执行无 imports 的原始 guest，
每次调用新 Worker/实例，主控持有截止与取消。具体 API、缓存/队列限制、CSP 和浏览器
计时边界见 [Web 执行器](web/README.md)。它不将 guest JavaScript 或任意 Host 接口接入页面。
Web staging 计数覆盖响应校验与接纳；返回值保留期间仍由 Runtime 单独计费。

## Buffer Native 传输

`cell.buffer.v1` 是显式独立 profile：只允许 `cell.buffer.v1` 模块内的
`control_len`、`control_read`、`input_len`、`input_read`、`output_create`、
`output_write`、`output_seal`、`complete` 八个精确签名的函数导入；导出仅为 memory、
`cell_buffer_abi_version`、`cell_buffer_invoke` 与可选不可变 linker globals。
静态封包保留 profile 身份，并核对 manifest 与实际 WASM profile。它不自动升级
`cell.scalar.v1`，旧 profile、Wire、零 imports 与 Bytes 拒绝继续有效。

Native buffer 使用同一个编译缓存、单编译队列和 2 并发 / 16 排队的执行通道。
每调用全新 Store 内放短命 SDK `HostCall`；没有 Runtime issuer、跨调用 token 或持久
payload store。有限读写从当前 memory view 取得范围，零长度允许空指针；负整数、
越界、重复完成、状态错配、未封口、伪造 output slots 与不完整 tuple 均拒绝。
控制消息 64 KiB、单 chunk 64 KiB、单块 8 MiB、单调用输入/输出各 16 MiB、
4096 imports / 128 MiB 累计处理、256 slots 来自 SDK 的有限 `BufferLimits`。
buffer 独立累计 fuel 为 200,000,000，仍用 2 秒截止与 10 ms epoch；scalar fuel 未改。

`NativeBackend::submit_buffer` 需要冻结 module/entry、已验证 `HostCall` 和两份调用方
credit guards。execution guard 覆盖 guest memory 与输入 transport，直到实际 Store /
HostCall / job 退出才释放；output guard 随不可拆出的 `NativeBufferOutput` 保留。
`outputs()` / `control()` 只读借用使调用方不能取走 payload 后提前归还 credit。
取消只请求逻辑终止；`try_recv` 和 `is_finished` 要等实际 job 退出后的 receipt。
Host 实际观察到的容量、处理或调用预算失败保留预算类别与 SDK code / field。
SDK 在 guest 内部先拒绝而只返回 ABI 2、没有完成控制消息时，Host 只能报告 ABI / 协议失败；
不能从这个返回码推断具体预算原因，也不接受 guest 自报的 Host 预算权威。
Backend 另有各 32 MiB 的累计输入 transport 与 output staging 预算；输出容量在分配前
预约，返回值保留期间继续收费。`buffer_transport_stats`、返回 timings / stats 可观察
实际计数。该执行器不代替应用的 RunSession resident / staging 权威和原子发布。


## Typed Native / Web Task

`cell.typed.v1` 是显式 host-free Task profile，沿 scalar 的三个 ABI exports 与零 imports，
使用独立 SDK typed Wire 和静态 raw 记录，支持有限 Record/List/无载荷 Enum、Color/Vector
及声明中的 f32/窄整数。Definition 的 `validate_wasm_callable_in_library` 是精确调用引用与 LibraryImport 的同一门，
Section 经 `validate_wasm_library_profile` 对本模块全部函数使用它；scalar/buffer 拒绝非空类型表和 compound，typed 拒绝 Bytes。
多模块封包与 nodes.json 必须保持完整类型表等价，不能只比同 namespace/TypeId/函数字段。

`NativeBackend::submit_typed` 和 Web `invokeTyped` 复用既有编译缓存、2 并发/16 排队、
新实例、fuel/截止/取消和完整接纳路径。Native 请求的 backing capacity 在入队前限制为
2 MiB，响应复制前预约 SDK 固定 36 MiB，累计 64 MiB；输出借用期间保留费用。
NativeTypedTask 的取消终态在实际 TaskJob 与 Store 退出后才可接收，迟到结果不发布。
Web 在 typed 验证前终止实际 Worker，按相同 36 MiB 费用预约同步解析阶段；返回 JS 值
不继续保留 host staging，必须由 App/Runtime 对后续候选和运行值计费。
这些守卫不隔离任意 Native 业务私有分配，也不代表浏览器进程 RSS 上限。

实际 [typed Rust guest](../examples/blueprint/typed_functions/README.md) 生成同一封包供 Native/
Chrome 对照；[阶段进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md) 分开报告
执行器、App 接入与编辑器验收。`native_typed` 覆盖真实 WASM ABI 故障、fresh Store、
staging output drop与取消退出；`typed_profile_package` 验证声明布局篡改和排序等价。
`typed_web` 是显式 HTTP fixture 的实际 Chrome Worker 门，Node doubles 仅验证宿主生命周期。

使用 `submit_typed_leased` 时，调用方peak credit随queued/running作业以及完整
NativeTypedOutput保留，错误或取消在真实job退出后drop。原始reply有界复制完成后，
先销毁Store再解析候选，避免guest最大32MiB与DTO/JSON最大36MiB解析峰值叠加。
fuel、原deadline和取消状态在Store数据中保留，退出后仍检查迟到结果；编译cache/RSS
继续采用原边界。Native scalar也在回复复制后退出Store。

## 验证与可复现探针

```bash
cargo test --locked -p cell_blueprint_function_wasm
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles,process-fault-peer --test real_process_profiles --test native_process
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown
node --test blueprint_function_wasm/web/runner.test.mjs blueprint_function_wasm/web/worker.test.mjs
```

子进程测试需要 Unix；实际浏览器测试还需要与锁定的 wasm-bindgen 版本匹配的 runner、
Chrome/driver 和相应 HTTP fixture。Node 测试不代替真实 Worker 或产品运行。

[实际 Rust guest](../examples/blueprint/wasm_functions/README.md) 同时生成直接 Rust 对照值与
零导入 WASM。`native_vector_probe` 和 Web 页面消费同一份 `probe-vectors.json`，核对原始
模块摘要、成功 Wire 与完整业务错误；不会将文件缺失或摘要替换算成静态拒绝成功。
`native_fault_vectors` 导出实际 ABI 故障模块，`static_fault_vectors` 导出 profile 负向模块。
后者包含 Core 合法但 Cell profile 禁止的提案，避免因无关 Core 格式错误而假通过。
[`assemble_probe.py`](examples/assemble_probe.py) 将直接 Rust 对照和两组故障导出整理到新目录，
在复制前复核模块摘要，生成两端共用计划，包含四类标量、零输出、多输出和资源生命周期。
[Bytes](../examples/blueprint/buffer_functions/README.md)和[复合值](../examples/blueprint/typed_functions/README.md)
示例也提供封包和实测对照。guest 单独按包构建，避免 feature 合并引入系统 ID；
见 [ID 模块](../id/README.md)。
