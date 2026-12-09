# M6E1 新实例成本基线与 E2 资格合同（Main工具接入）

原候选基线 `fedb828a` 只用于追溯；当前 Main 在已接受 C4 与 D2 之上引入本独立工具阶段。
遵循 [M6E 顺序](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6-plan.md#m6e-实例优化)：
先采集成本，随后实施新 ABI/静态资格，再分别考虑 Native、Web 的池及跨作用域竞争。
本切片提供可执行 harness 和下版合同，不增加生产池、修改旧 ABI 或宣称复用收益。

## Main本阶段记录

2026-10-17：在D2正式提交057acbdc上仅引入本成本工具、feature guard与测量页面。
Main三工具实际构建exit0；Native/Chrome三旧profile的既有同发布正向与完整字节oracle
保留原19ae release来源（Native36calls、Chrome18rows，各warmup1+正式5），不改称
新Main性能，不重测成本。新增四个最窄负向全部符合预期：错误oracle、module/package
digest明确拒绝，以及独立有限计划的真实1秒外部监督超时/direct-child wait。
负向用同源码的原冻结19ae工具，保留原身份，不声称使用新Main二进制运行；
不修改原正向参数、预算、包、报告或旧未明确隔离的Buffer记录。

本版没有Editor/VM运行行为或生产实例池增量；既有双端GUI保留原C4证据，
E2正式资格与D3/E3同步执行器仍后继。精确命令、原始结果和限制见
[E1证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-instance-cost-e1-2026-10-17/README.md)。

## 可执行测量入口

`native_instance_baseline` 使用同一精确发布、原始模块、请求字节、输入槽及独立 oracle，
交替执行既有 Native 编译 Module 缓存加 fresh Store/Instance，与 C2 fresh helper/IPC/reap。
Native 先显式冷 prepare，warmup 和正式样本均用该缓存；child 每次启动，内部编译不共享。
Module 缓存与实例复用严格分开。每条成功结果完整比较 Wire 原字节及每个输出槽的原字节，
同时经过原后端严格解码；只比 JSON 值、digest 或同一算法的另一次 guest 输出均不替代 oracle。

计划为有限 JSON：64 KiB，samples 1–100、warmup 0–10、budget_ms 1000–600000。
推荐 warmup 1、samples 5、120 秒 admission 预算。每次等待最多 18 秒，另用外部监督器限制
全进程组；编译不可抢占、未知退出与恶意长例不能靠 harness 线程里的 timeout 假装已结束。
失败保留在原始 rows，程序退出非零；分位数只纳入成功的正式样本，并明确成功数量，
首次失败后停止新样本。预算是停止新 admission 的预算，不是硬实时完成承诺。

| 路径 | 实际观测区间 | 解释与限制 |
| --- | --- | --- |
| Native prepare | 独立 prepare wall、原 preparation/compile-or-lookup | 每个新 harness 进程一份冷编译；多冷样本需多进程，不能把一次值说成冷 p95 |
| Native hot call | queue、preparation、compile-or-lookup、instantiation、execution、validation | 直接保留 NativeTimings；instantiation 从 Instance::new 起，不包括 Store::new；execution 是 ABI/JSON/算法/imports 混合区间 |
| Native receipt | submit 前复制/HostCall 到一次 try_recv 成功 | 含 200 μs 轮询与调度；输出逐字节比较及 SHA 在 receipt 之后 |
| C2 | submit→实际 reap 后 receipt，200 μs 观测 phases | Executing 表示父端已收到 Prepared；观测可漏掉短阶段，缺失即 null；不是精确 Prepared 时间戳 |
| C2 内部 | compile、instantiate、ABI、单独 IPC/reap 均 null | 不新增生产遥测协议；聚合值不能归因于其中单一成本 |
| Web prepare | module Rust validation、compiler Worker compile、准备总 wall | 首次 executor 缓存冷；浏览器内部编译缓存未知，不能冒称冷浏览器进程 |
| Web call | fresh Worker constructor、created→ready、worker_setup、invoke、response validation、receipt | constructor 仅同步创建调用；worker_setup 含启动、实例化与 permit；公开 runner 仍执行并裁决 |
| Web instantiate | scalar/typed 保留 worker 的纯 instantiate_ms；buffer 纯值 null | 既有 buffer instantiate_ms 包含 ready/go/version 间隔；原 metrics 不改写 |
| Web termination | terminate() 同步调用耗时；actual reap null | 浏览器没有公开 Worker join，不声称已经实际退出或独立量出 transfer |

所有分位数为 nearest-rank，毫秒，保留 min/max、逐样本、work_units/work_unit。
原生实例化时间等字段可直接比较同平台路径；不同构建优化、负载、时钟来源不得直接计算倍率。
Web 页面使用独立 Worker 子类观察原消息，原地比较 response/payload，不复制输出。
该比较在 runner 接收前增加主控耗时，可能影响 guest wall acceptance；报告明确保留此开销，
Worker 内部指标不包含页面比较。页面不调用或更换 guest exports，不绕过 runner 的成功门。

## 计划与发布身份

`instance_baseline_fixtures` 静态导出三份真正封包的 smoke fixtures，不运行 guest。
标量/typed 使用会修改隐藏 global 与 memory 的 FreshState，独立预期为每次首次调用值 1；
若跨调用直接复用实例，下次会返回 2 并失败。buffer 独立预期为 `abc`，输入槽 7、输出槽 1。
它们测真实后端/ABI/传输的最小固定开销，不代表 SDK 复杂算法、压缩吞吐或完整 App。
算法基线应另用 SDK reference exporter 产生的完整预期字节，并保存其 source/binary SHA。
不能从本次 guest 实测输出生成 expected 文件。

同一 `plan.json` 供 Native/Web 读取，路径相对 plan，正式样例由 emitter 产生。
其键为 `schema_version`、`package`、`package_digest`、`module`、`module_digest`、`function_id`、
`request_wire`、`expected_wire`、`inputs:[{slot,path}]`、`expected_outputs:[{slot,path}]`、
`work_units`、`work_unit`、`warmup`、`samples`、`budget_ms`、`reference_provenance`。
request/expected_wire 是有长度预算的 UTF-8 原字节文件，不自动重排/序列化 JSON。
Native 重验 ZIP 完整闭包、package digest、原模块 digest 与逐字节成员关系；报告 archive SHA。
Web 现有公开 validator 只校验模块，页面同时读取 archive 并记录 SHA；中心必须将其与 Native
成功报告的 archive/package/module/request/input/oracle 身份逐项核对后才能合并平台结论。
Web 单独通过不能宣称完成了 ZIP 发布校验。计划与资产需由中心独占维护，不构成 rooted I/O 沙箱。

内存仅报告实际可测值：Native buffer guest 线性 memory、imports 累计 processed bytes，
Web 既有 metrics.memory_bytes、transport/capacity 账目；scalar/typed Native memory 未暴露即 null。
已知 harness request/input 克隆字节单列，不当作全部生产复制。C2 实际 IPC 累计复制、
引擎编译器私有分配、跨进程 RSS/峰值没有测到即 null；可另由中心外部进程工具采集。
guest memory、容量预留、信用与 RSS 不互换，不编造硬 OS 内存 cap。
probe 使用空 credit guards 和合成 source/nonce，无 App grant、RunOwner 或 Runtime 信用。

## 中心配方

所有路径按本机约定放 `/Volumes/App/codex`。当前 Main 构建、原19ae实际Native/Chrome与
同源码负向记录见上文，本段保留原命令形态。以下 `target` 替换为中心专用缓存；
不在成本配方运行时调用 Cargo。

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/e1/target cargo build --locked -p cell_blueprint_function_wasm --features native-process-profiles --example native_instance_baseline --example instance_baseline_fixtures --bin cell-function-runner
/Volumes/App/codex/cell/blueprint-function-library/m6/e1/target/debug/examples/instance_baseline_fixtures /Volumes/App/codex/cell/blueprint-function-library/m6/e1/fixtures
python3 blueprint_function_wasm/examples/run_instance_baseline.py /Volumes/App/codex/cell/blueprint-function-library/m6/e1/target/debug/examples/native_instance_baseline /Volumes/App/codex/cell/blueprint-function-library/m6/e1/fixtures/scalar/plan.json /Volumes/App/codex/cell/blueprint-function-library/m6/e1/target/debug/cell-function-runner /Volumes/App/codex/cell/blueprint-function-library/m6/e1/scalar-run-01
```

typed、buffer 各重复最后一条，使用各自 plan 和新的 output 目录；每个新进程独立冷 prepare。
监督器为整个 harness 新建 process group，超时 TERM/KILL 后 wait 直接子进程，保留命令、
stdout/stderr、exit code、wall receipt。它不证明已 wait 所有孙进程，不是 OS sandbox。
每次写新目录/报告，保持首次失败。`native_instance_baseline` 的输出文件使用 create_new。

Web staging 复制本目录同级 web 下 `instance-baseline.html/js`、`runner.js`、`worker.js`、
匹配版本 `pkg/` validator 和上述 `fixtures/`，保留相对路径；服务器/构建 recipe 沿
[Web README](../web/README.md)。真实 HTTP(S) 打开
`instance-baseline.html?plan=fixtures/scalar/plan.json`，再分别 typed/buffer，保存下载的完整报告。
每次页面创建新 executor/编译 Worker，每个 call 恰好一个 fresh Worker；无池与多次 guest 调用。
中心应核对完整 bytes 正确、每条 Native hot 的 cache_hit、工作单位、失败数、零 transport 账目，
以及全部发布/请求/oracle SHA，保留浏览器版本、源码/可执行 SHA、构建 profile 与机器负载。

编译后至少执行三份 fixture 正向、故意改变 oracle 一字节的非零退出/失败报告、
module/package digest 错误拒绝、监督器短截止与实际进程清理检查。
算法样本使用原 F22 SDK 独立 reference 的新运行，不能重算旧 M5 记录冒充新执行。
Native/Web 计时只证明后端，不证明 App/VM、GUI 或跨项目授权验收。

## 旧 profile 复用障碍库存

下表依据当前源码；是复用资格问题，不是发现现有 fresh-instance 路径有残留漏洞。

| 状态 | 当前来源与事实 | 旧 profile 为何不能直接进池 |
| --- | --- | --- |
| 线性内存 | [profile.rs](../src/profile.rs) 要求一块 bounded memory32，允许增长；[Native](../src/native.rs)、[buffer](../src/native/buffer.rs) 每次 fresh Store | 增长不可 shrink，旧 request/response、堆及隐藏状态都留在内存；清零选定区间不能恢复完整初始形状 |
| mutable globals | profile 显式允许 MUTABLE_GLOBAL；导出的 linker globals 只允许不可变 i32，不限制所有内部 globals 不可变 | stack pointer、allocator 和其他内部可变值不能通过公开 exports 枚举/重置；不能因导出不可变便推论整个模块无状态 |
| table/element | 允许一张有界 funcref table、element segments 和 reference/bulk 指令 | 表元素与长度、被丢弃 element 的语义状态不等于最初实例；长度增长不可 shrink |
| data/segment 生命周期 | 允许 data/data-count 与 bulk memory，Core validator 再验合法性 | 活跃初始化字节与 passive data.drop 状态、element drop 不可只凭 memory 快照恢复 |
| scalar/typed SDK arena | [guest/abi.rs](../../blueprint_function/src/guest/abi.rs) thread_local ARENA 保存 allocations/input_bytes/invoked；invoke 后拒绝再次调用 | 一次 arena 和 invoked 标记、响应所有权及 Rust allocator 元数据无重置合同；再次 cell_alloc/invoke 不是新调用 |
| buffer SDK/guest | [buffer/abi.rs](../../blueprint_function/src/buffer/abi.rs)、[buffer/context.rs](../../blueprint_function/src/buffer/context.rs) 加 guest 普通 Rust 堆 | 传输 API 不证明 guest 没有自定义全局、堆或静态算法状态；新建 HostCall 不恢复 guest allocator |
| Host 闭包/transport | Native buffer Store 内 HostCall、completion/cancel/shutdown；Web imports 闭包捕获 input/output tables、fault/complete/calls/processing | 重新赋值几个 counters 无法证明旧输入、输出槽、异常和借用全部释放；旧 closure/Store 不能携带下一次权威 |
| fuel/epoch/截止 | Native configure_store、gate/epoch；Web 主控 go、deadline、job identity | 池借出须重新设定精确 fuel 和独立 deadline/取消门；迟到回调不能修改新调用；不信 guest reset |
| Run/Owner/grant/来源 | C2 原父端保留 module/entry/package/source，App 完成门持有 RunOwner、授权、ticket、类型来源和 Bytes issuer | 池不是权威；不得把上一调用的闭包、来源、grant 或 issuer 留给下一次，nonce 只关联，不授权 |
| credit/输出 | C1 execution guard 到真实 reap；C2 output guard 随不可拆输出保留；Native buffer 输出和 Web releaseBuffers 各有生命周期 | 旧 output 仍保留/FIFO 重试时不能提前复用其 memory 或归还信用；新借出前必须证明旧引用、信用、错误诊断完全归属旧调用 |
| trap/cancel/未知终态 | 原监督器实际退出后收据，Web 主控终止 Worker | 不知道执行到哪一步便不能证明已恢复；trap、取消、协议错误、退出未知一律淘汰 |

## E2 最小资格方案（待实施、待评审冻结）

第一版只证明可复用的**无 guest 状态直接数值 ABI**，候选 profile 名
`cell.stateless.scalar.v1`。这不升级现有三 profile，旧作品仍走 fresh-instance。
以 D1 `7f88182d` 的无 memory/global/table/segment 受限函数子集为研究输入；D1 是 arena
探针、源包身份及计费研究，并未完成正式 Cell 发布、实例池或跨 Run 接纳。

1. 宿主重解析原字节，闭集验证 types/functions/operators、直接无环调用、有限参数/结果、
   有界 locals/控制栈；拒绝所有 memory、global（含不可变）、table、data/element、start、
   tag、未知 section、递归、间接调用、guest imports 与 guest reset exports。
   静态 custom 合同绑定正式 package/module/contract/entry 与资格 policy digest；不信 guest 标记。
2. 不使用 JSON 指针、cell_alloc、arena 或 Rust allocator。entry 为固定直接数值签名，
   第一版可仅支持 `run(f64)->f64` 和有限数值，不含字符串、Bytes、业务 Host、诊断缓冲或用户状态。
   一次调用仅局部值栈/locals；WASM 返回后无 guest 持久形状需要恢复。
3. 如采用 D1 计费变换，仅宿主派生的唯一 charge 导入可用；独立重解析派生字节核验完整
   计费覆盖、原/派生映射和 digest。循环/分支必须先计费，不能以“无内存”推论必定有界。
   正式 profile 和 metering policy 需另版合同，不能把 D1 的源包摘要冒称正式 package digest。
4. Host 状态必须在未借出状态无引用地替换为本次 invocation frame，frame 只含本次预算/
   完成标记，不捕获业务对象/RunOwner/grant。每次入口先独立重验原精确身份和当前授权，
   预留新执行/输出信用，再设置 fuel/epoch/取消与 wall；输出立即复制为宿主完整数值结果。
   池条目不可保留 frame、输入、结果、错误或 ticket。首个池仅同 executor/同 RunOwner，
   跨项目/Run/grant 复用仍待后续独立阶段。
5. 清理由宿主证明：无 guest state 的静态证书仍有效、调用已真实返回、frame 无借用且移除、
   原输出/信用生命周期完整、无在途回调/取消/异常。不能调用 reset 后接受 guest 自报成功。
   失败、trap、取消、协议不符、终态/退出未知及授权撤销均淘汰；正常返回也须经过原严格接纳。
6. E2 敌对门至少包括 memory.grow/隐藏 mutable global/table/data.drop 静态拒绝、伪造资格、
   缺 charge/不可达递归、残留 Host frame/旧取消回调、trap 后再次借出拒绝、旧 output 保留、
   package/source/grant 改变、交错并发与预算重复铸造。每例同时有 fresh 路径对照。

只有 E2 静态证书和敌对门完成才进入 Native 池；Web 的共享 Worker 生命周期另版设计和验收。
复杂内存 ABI 的宿主恢复仍无证明，维持不合格。没有实际正收益便保持 fresh 路径为默认。

## 当前验证状态

本分支仅完成源码、静态格式/语法与文档链接检查。没有新性能数值、Native/helper 运行、
浏览器、RSS 或 App/GUI 验收。旧 [M5 F22](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5-f22-2026-10-15/README.md)
用于识别既有 timing 口径和实验缺口，未作为本版新结果。
