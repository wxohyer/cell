# cell_blueprint_function_wasm

WASM 函数库的静态包校验、打包工具与有界 Native/Web 执行器。它消费
`blueprint_definition` 的唯一函数合同和 `cell_blueprint_function` 的共享 Wire，不拥有项目
作者状态、权限权威、编辑器节点或 Blueprint VM。M2 提供双宿主探针；M2A 的
项目导入、冻结准备、执行权限和运行 ticket 由 `blueprint_editor` / `cell_editor` 接入，
当前验证状态见阶段进展，使用边界见[项目函数库](../app/cell_editor/docs/function-libraries.md)。

设计入口：[统一设计](../docs/architecture/blueprint-function-library-design.md)、
[标量契约](../docs/architecture/blueprint-function-library-contract-v1.md)、
[阶段进展](../docs/development/blueprint-function-library-progress.md)。

2026-10-18：D4/D5/E4 已分别交付并合并至 `15e7ad2c`；以下各阶段保留其交付时的能力边界，
其中“后续接入”不表示该能力当前仍未实现。E5a合并产品作用域分源回归与双端实际已完成并提交`5693864b`；
E5b新的Native/真实Chrome同包App十二行与pair核对已通过，见[App成本](../app/cell_editor/docs/sync-instance-cost.md)
与[E5b证据](../docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)。
批准的M6五类受限方案实现与验证已完成，见[范围矩阵](../docs/development/blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵)；
五个正式样本不证明Release或稳定全产品收益，Fresh继续默认、Qualified显式。旧memory ABI不因此获得复用资格，
Native2ms/Web4ms、原权威/账本/退池政策不变。[E5a证据](../docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)保持其准确产品来源。

M6D2 的正式独立 Number Function profile、SDK 源语言、精确原包证书与 VM 累计计费入口见
[同步 Number Function 合同](docs/sync-number-function-d2.md)。Main 本阶段 Native 组件16项与
共享 wasm 静态检查已通过；Native/Web 执行器和 Editor 作者接入仍属后续 E2/D3/E3，
既有 C3/C4 双端 GUI 证据保留原来源，详见
[D2 组件证据](../docs/evidence/blueprint-sync-number-d2-2026-10-17/README.md)。

## 原 Native process 的排空观察

`process::Supervisor::drain_state` 返回非serde的SupervisorDrainState(active_jobs,
owned_credits,quarantined)，ProcessBackend只薄转发。owned_credits包原execution/output
opaque guard，先析构原guard返回再退观察数；cancel/drop本地Task不等于原child已reap/
输出credit退休，也不退款或增加预算。is_settled只取jobs与credits均0，sticky quarantine
可在settled后仍禁止新执行；clone共享原supervisor，不能用新Run重置隔离。

Player公开读取口沿原OnceLock.get，不初始化backend/helper/授权。源码阻塞Drop与stickyq
fixture、实际OS fault peer、真实原runner的cancel/reap/late output各自验证；C6当前接口
与本轮macOS限定验收及限制见[C6记录](../docs/development/cell-editor-cli-c6-evidence.md)。
该观察不新增wire/header/family；SDK/Player/OSpeer/原runner七项分层、旧Native与最终
诊断/GUI窗口分别登记，不由有限guest非零→排空推断Stop当刻仍有child或已验证kill。

## 静态入口

- `ValidatedModule::validate` 先限制原始字节和解析预算，再执行 Core WASM/profile 验证，
  校验最终 JCS section、完整合同、完整类型表和 entry 映射，返回不可变模块。标量与 typed profile 拒绝 imports；buffer profile 仅允许精确八个受控传输 imports。三个 profile 均拒绝 start、
  非白名单 exports、未限制的 memory/table 与禁用提案。
- `pack::seal_module` 读取 SDK 的固定静态 raw 记录，生成最终
  `cell.blueprint.functions.v1` section，再重验最终模块。全程不实例化、不调用客体。
- `ValidatedPackage` 校验 manifest、nodes、index 与每一文件的长度和 SHA-256，以及模块间
  唯一函数分布和合同一致性。ZIP 和目录输入都经过同一包校验；许可文件必须被索引。
- `cell-function-pack` 提供 `seal`、`pack`、`pack-dir`、`inspect`。创建输出使用新路径，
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
两种能力以保留探针命令。Workspace 依赖默认关闭这两项，Editor 只消费静态校验，
应用按目标显式选择后端。`native_backend` 回归与 Native probe examples 同样受 feature 守卫，
静态使用方不链接 Native 执行器。

## 可选 Native 进程监督

`native-process` 在 Unix 非 wasm32 目标提供父端有界 IPC 与一次退出回执；组合根显式注入
受控 helper 的绝对路径与 SHA-256。C1 保留候选及 credit 到实际 wait/reap，完整候选仍由父
profile 层重验。`process-fault-peer` 提供独立故障驱动；正式 B2c 基线的中心协议 5/0、
父监督 6/0 与 shared/Web wasm library 编译已通过。阶段证据不包含 App 后端切换或完整
OS sandbox。协议、截止、复制预算、回收限制与中心命令见
[Native 进程监督 C1](docs/native-process-c1.md)。

M6E1 的独立成本 harness、真实观测口径与下一版资格库存见
[实例成本基线与资格合同](docs/instance-baseline-e1.md)。本版只引入成本工具与受限资格清单，
不开放生产实例池；真实组件运行记录保留其原发布/源码身份。

M6E2 的正式无状态证书消费、默认 Fresh / 显式 Native 单槽复用及逐调用权威/预算合同见
[实例资格与 Native 复用](docs/instance-qualification-e2.md)。本版仅增加 Native 后端资格，Main 实际 15 项与共享 wasm 静态检查通过；
Web 同步执行器、作者与 App 选择仍由 D3/E3/E4 接续。


M6E3 的 Web 同步单槽池、完整身份/预算复核和同发布双端 oracle 见
[Web 实例池与双端基线](docs/web-instance-pool-e3.md)。默认 Fresh，显式资格才复用。
早期组件 Native12 rows、真实 Chrome5 及三类篡改拒绝已验证；Debug并发时间不作收益依据。
Native 沿 D3 r3 原产品身份；E3 r3 两次实际 Deadline 拒绝保留，Web-only 调用时钟优化已接入，
r4 clock3、新 ChromePool5 通过，新 Web 实际输出7、保存冷开输出7及撤权拒绝已闭合；
首Run Deadline 保留，详情见[本版证据](../docs/evidence/blueprint-web-instance-pool-e3-2026-10-17/README.md)。

## 执行与所有权

Native 使用锁定的 Wasmtime 49.0.2 与 Cranelift，禁用 WASI、组件、线程与全局磁盘缓存。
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
Web staging 计数覆盖响应校验与接纳；返回值保留期间的 Runtime 预算属于 M2A。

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

新运行门禁使用 `native_buffer`、`buffer_profile` 及同字节
`native_buffer_fault_vectors`。[`buffer_functions`](../examples/blueprint/buffer_functions/README.md)
由同一标签实现提供真实 gzip/gunzip、UTF-8 来源与还原以及混合 tuple。
`native_buffer_vector_probe` 消费它的共享计划，核对封口模块摘要、控制消息、每个 payload
文件的完整字节与 SHA-256、业务错误，以及失败/退出后的 transport 回收。
真正 Native/Web 与编辑器验收仍须阅读阶段证据；合成 ABI 故障回归不代表算法或项目作品已经验收。

## 可复现探针

[实际 Rust guest](../examples/blueprint/wasm_functions/README.md) 同时生成直接 Rust 对照值与
零导入 WASM。`native_vector_probe` 和 Web 页面消费同一份 `probe-vectors.json`，核对原始
模块摘要、成功 Wire 与完整业务错误；不会将文件缺失或摘要替换算成静态拒绝成功。
`native_fault_vectors` 导出实际 ABI 故障模块，`static_fault_vectors` 导出 profile 负向模块。
后者包含 Core 合法但 Cell profile 禁止的提案，避免因无关 Core 格式错误而假通过。
[`assemble_probe.py`](examples/assemble_probe.py) 将直接 Rust 对照和两组故障导出整理到新目录，
在复制前复核模块摘要，生成两端共用计划，包含四类标量、零输出、多输出和资源生命周期。

所有本机生成物写入 `/Volumes/App/codex/cell/blueprint-function-library/m2`。
使用仓库锁定工具链与 `--locked`，guest 单独按包构建，避免 Cargo feature 合并引入系统 ID
生成器。`cell_id` 的 `system-generator` 隔离理由见 [ID 模块](../id/README.md)。
测试入口为 `cargo test --locked -p cell_blueprint_function_wasm` 和
`node --test blueprint_function_wasm/web/runner.test.mjs`；实际浏览器、执行性能与平台支持
以阶段证据为准，单元测试不替代双端运行。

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
Chrome 对照；[阶段进展](../docs/development/blueprint-function-library-progress.md) 分开报告
执行器、App 接入与编辑器验收。`native_typed` 覆盖真实 WASM ABI 故障、fresh Store、
staging output drop与取消退出；`typed_profile_package` 验证声明布局篡改和排序等价。
`typed_web` 是显式 HTTP fixture 的实际 Chrome Worker 门，Node doubles 仅验证宿主生命周期。

M4C2C 增加 `submit_typed_leased`：调用方peak credit随queued/running作业以及完整
NativeTypedOutput保留，错误或取消在真实job退出后drop。原始reply有界复制完成后，
先销毁Store再解析候选，避免guest最大32MiB与DTO/JSON最大36MiB解析峰值叠加。
fuel、原deadline和取消状态在Store数据中保留，退出后仍检查迟到结果；编译cache/RSS
继续采用原边界。Native scalar也在回复复制后退出Store，旧真实ABI/lifecycle回归通过。

## 显式 Native 子进程候选适配

`native-process-profiles` 提供正式专用 `cell-function-runner` 和三 profile
`real_profiles::ProcessBackend`，复用 [C1 唯一监督器](docs/native-process-c1.md)，
由父保留精确合同、授权与原信用，在实际退出后重验候选。主树 C1 基线上的联合门
fault6/0、实际 Wasmtime helper8/0、旧 Native API 三专项及 shared/Web wasm 编译已通过；
它不切换现有 App 后端。实现边界、完整业务错误、typed/buffer 分块与阶段证据见
[三 profile 子进程适配](docs/native-process-profiles.md)。

## 显式受控进度 Host Task

`cell.host.task.v1` 是独立无 imports 的 cooperative Task ABI，SDK 的真实 finite-fold 进度
通过 yield/request/reply/resume 路径接入原 Native 监督器与 Web Worker。旧三 profile 不开放
Host，UI 公开 Number 与 Animator 业务仍属后续切片。本版实现和实际 guest/负向验收配方见
[受控进度 Host Task](docs/controlled-host-task.md)；所有实际中心验收仍单独记录。

正式 Web App 的 Host progress session 经同一个已初始化的 `WebValidatedModule` wrapper
创建，不额外要求全局 `WebHostSession` constructor，也不创建第二个 validator 实例。
wrapper再次核验确切profile、函数与32字节上下文；原序号、ACK、预算与截止不变。
App桥与生产runner的组合回归位于
`app/cell_editor/web/function-task-host-integration.test.mjs`，仍不代替本轮正式Web Editor验收。

## 公开 UI Number 业务 Host Task

显式 `cell.host.public_number.task.v1` 只允许一次 read 或 write 的 typed 请求/回执，复用原
`cell_host_step`、唯一 Native Supervisor 与 Web Worker 让出恢复。父端绑定原公开属性端点并
裁决当前 read/write 权限，guest 没有目标字段或 Runtime 地址；旧三 profile 与 C3b progress
保持原合同。实现、真实 SDK/故障 guest 与中心待验收门见
[公开 UI Number Host 平台](docs/public-number-host-task.md)，Animator 仍属后继 C3d。

Main C3c按最终同版源码接入，保留Native有效生产闭包与原cfgtest正文身份；两个独立测试模块
声明排序以机械正规化证明等价，不为此重复大App编译。旧C3cWeb缺少后补Host factory修补，
本轮共享validator及正式Web r2必须新建并实际验收；候选首轮/冷开与旧红仍保持原来源。

## Scene Animator Host Task

`cell.host.animator.task.v1` 显式提供一次 read_seconds 或 seek_seconds 的受控 Task 通路。
Guest 仅拿本次 opaque token 和有限标量；原 SceneHost、短借用 proof、真实范围与授权仍由
父安全点裁决，Prefab 不在本版允许范围。Native/Web 复用原监督与让出恢复，旧 profile 保持。
[Animator 平台配方](docs/animator-host-task.md)分别列 SDK/实际 guest、平台参考 Host 与
正式 SceneHost/App 待验收门，不能用编译或 Node doubles 代替。

Main C3d已最小接入，保留最新Host wrapper和早期所有修补；Native模块机械等价及Wasm目标
闭包相等只允许按原组件/产品身份复用，不等于新跑。C4差异受实际Native owner cfg和独立bin
目标排除，不能只按文件名推断。本轮固定Web产品的新Actor字节版本窗口收据仍待Root完成，
未提前接C4/DE，也不将旧呈现异常归因为已修复。

## Native helper可信启动资源策略

M6C4仅在专用runner的Job前安装CORE/CPU/FD及macOS非root NPROC策略，设置/回读失败exit71；保留原更严格继承、wall/fuel与reap。原signed88来源/实际组件及两轮Native证据按scope继承，父GUI RLIMIT、failure71及完整沙箱未验证。Wasm目标不编入这三Native路径，继续继承C3d产品，不重复Trunk。源码合同与限制见[资源策略](docs/native-process-resource-policy.md)，[精选证据](../docs/evidence/blueprint-native-resource-policy-c4-2026-10-17/README.md)保留原source/产品身份。

M6D4 新增独立声明错误profile与冻结索引内部终止；Native/Web共享静态政策及首系统失败优先，
Business必退池，保留E3r4保守调用窗口。见[声明错误合同](docs/sync-number-errors-d4.md)与
[双端后端](docs/sync-business-backends-d4.md)。新clock BusinessChrome5已实5/0；Native r5仅将store-independent Linker/InstancePre前移准备期，
仍每call真实新Store/Instance。sharedPre2/business5已绿，opt3对照export通过但旧lease失败；
测试close/drain/Weak0修正后原exact1通过，原红保留。Native r06首CODE/7/9及新进程冷CODE已实际闭合，Web r10必要实际已完成，冷首系统Timeout限制与有限控制均保留。

D4 Web r09准备对象只储备最多一份无Frame/Owner/Run的Host imports，一次性移取；
真正GuestInstance/收费/2ms仍在invoke，Fresh不变。新bindings2和独立Business5已实际2/0、5/0，
正式产品与r10必要GUI已完成，冷首软2ms限制见本阶段证据。
