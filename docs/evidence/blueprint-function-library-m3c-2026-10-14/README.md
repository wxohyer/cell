# M3C scoped buffer 与真实双宿主算法验收

2026-10-14，分支 `codex/blueprint-function-library`，基线 `4a71c881`。
M3C 已实现独立 SDK/宏/raw、cell.buffer.v1、Native/Web 有限传输及同模块真实算法。
[收据](receipt.json)绑定源文件和精选证据；完整日志、向量、模块、包及审计位于
`/Volumes/App/codex/cell/blueprint-function-library/m3/buffer/`，下文称 Q。

## 共源算法与明确 profile

五个带标签 Rust 函数是 gzip、gunzip、byte_info、from_utf8、to_utf8。算法实际位于 guest，
使用锁定 flate2/rust_backend，不由 Host shim 替代。文本转换提供后续 GUI 可用的合法
String 来源与还原，Bytes 本身仍无作者默认值、参数或 Runtime ID 编码。

SDK Bytes 是本 call 的私有 marker+direction+slot，不能从 Vec、serde 或原始字段构造。
BufferContext 在调用栈内提供 readonly input read 与 owned output create/write/seal，
Reader/Writer 共用局部有限上下文，无新增 global/TLS。真实 sealed Rust trait 解析别名、
tuple、NodeResult 和 min/max/max_bytes，Native/static/raw 同源，不扫描源码猜类型。

新 cell.buffer.v1 严格限制八个 imports 的 module/name/kind/signature 与专用 exports，
拒 start、未知 imports、越界、状态错配、未封口、重复完成和不完整输出。新 raw section
使用 CELLBBF1，旧 scalar Wire/raw/profile 的零 imports 与 Bytes 拒绝保持原样。
两类新协议人工登记至同一格式机器目录，版本均为 1。ImplementationRef 与 retained
LibraryImport 共用 profile 语义核验，不将 scalar Bytes 自动升级为 buffer。

## 同一模块与真实结果

最终 guest 为 2211402 字节，摘要
`sha256:6dd7e13906238328ae4243ec1b040350e7aeb886616f5c900823e7dcb97da9d2`。
CLI 实际 sealed/pack 的 package digest 为
`sha256:2ebba84761efa4a00fdcd2d0a65a99860a7c8c68e20b19bdd48fb1cb7210c9e0`，
包文件 SHA 为 `91821b8304be1fa4f52b830e612618552ef6ca718a90f1136e8dd0abae9fd5cb`。
Native/Web 实际使用同一个 module，25 个共享向量逐项通过，16 个成功的完整 control 和
全部 payload SHA 与 Direct SDK 相同。见[双端逐项比较](native-web-compare.json)、
[Native 报告](native-codec-report.json)与[Web 报告](web-codec-report.json)。

向量覆盖空、二进制、重复、随机 64 KiB、大 1 MiB、真实 gzip 头/CRC、截断/尾随、
解压 bomb、零/小容量、mixed tuple、Unicode、空文本、非法 UTF-8 与错误 input type。
损坏编码为 5 项已声明 Business error；3 项 SDK 本地限额拒绝为 ABI/Protocol；
1 项错类型在入队前拒绝。未将请求拒绝伪称执行成功，未声称测试了 8 MiB 压缩性能。

ABI 固定 0 成功、1 声明业务失败、2 系统/协议拒绝。SDK 本地先拒、Host 尚未观察超额时，
宿主诚实报 ABI/Protocol，不凭 guest 返回码伪推断 Host Budget；实际 Host capacity/calls/fuel
超限及监督端 deadline 分别保留 Budget/Timeout。业务 code/field 仍完整核验和保留。

## 所有权、预算与退出

SDK 每块 8 MiB、输入/输出各 16 MiB、control 64 KiB、error 4 KiB、chunk 64 KiB、
4096 imports、128 MiB 累计处理、256 slots，调用方仅可收紧。Native 另有有限 fuel 200M、
2 秒 deadline/10ms epoch，使用旧 2 active/16 queued 和编译缓存。两份 execution/output
credit 分开；取消仅请求终止，terminal receipt 等真正 Store/HostCall/job 退出。结果正文不可
无 guard 拆走，inputs/outputs transport 各 32 MiB，返回值仍收费至 drop。

Web 输入与全部输出在 clone/Worker/allocate 前预约独立总额度，各 32 MiB。outputCapacity
只收紧，实际上限再 clamp 到冻结合同的 Bytes 输出总量；无 Bytes 输出默认 0。
SDK Limits 自身须正数，Web 的 0 是独立 caller credit overlay。接受后仅保留真实 capacity，
直到 releaseBuffers 执行 ArrayBuffer.transfer(0) 且检查 detach 才退款；浏览器须支持该 API。
请求拒绝、排队取消、超时、运行中取消、迟到与结果失败均明确回收。
length-only Rust validator 核验全套 control/type/slot/actual extent，无额外大 payload copy。
TypedArray/ArrayBuffer 用捕获的内置 getter 和同一 normalized view，子类伪报普通属性不能
造成少预约多复制。这里计 owned allocation，未声称整个进程 RSS 或任意 caller allocation 上界。

真实 codec 最大 Native fuel 91152494、最大 guest memory 1572864 字节、最多 137 imports。
这些是本次向量观测，不能写成所有压缩输入的普遍上界。每 case 退出/释放结果后 transport
计数归零；Web saturation 同时证明 held output 保留额度、释放后可恢复。

## 检查与证据

| 验证 | 结果与 Q 原始记录 |
| --- | --- |
| SDK/macros/fixture、旧 scalar 黄金及 compile-fail | 57 通过；sdk/sdk-fixture-five-functions-tests.log |
| Native/static 完整门禁 | 43 通过，加每 call capacity 增量 1 通过；native/final-backend-tests.log、capacity-test.log |
| 真正 Native / Chrome 算法 | 各 25/25；native/codec-probe.log、web/chrome-guest-25.log 及最终 aggregate/intrinsic gate |
| 同字节 ABI/owned-output 恶意 guest | 双端各 16/16；10 ABI + 6 owned，未将其替代真实算法 |
| 最终 Node Worker/Runner | 40 通过；web/intrinsic-host-tests.log |
| 最终 Chrome wasm-bindgen、include-ignored | 1 通过、0 跳过；[日志](chrome-gate.txt) |
| Chrome 实际生命周期与 saturation/refund | 5 通过；[aggregate 报告](web-aggregate-report.json) |
| Chrome 每 call output credit | 5 通过；[capacity 报告](web-capacity-report.json)；Native 同字节双 8 MiB case 另通过 |
| Chrome 实际 intrinsic capacity 伪装 | 4 通过；[报告](web-intrinsic-report.json)；拒绝发生在复制前 |
| Root profile/retained author boundary | 5 通过；app/descriptor-profile-tests.log |
| Native/wasm32 Editor、Frontend、App 调用方编译 | 通过；app/native-consumer-check.log、web-consumer-check.log |
| 共享调用方与 App function 回归 | 最终结果见收据与 app 对应日志 |
| 环境、文档、71 格式类、依赖、fmt、diff | 最终门禁结果见收据与 app 对应日志 |

两项 Web 计费问题经独立审查、正式实现和实际 Chrome 闭环：held output 总额饱和后下一次
入队前拒绝，释放一份后同 handle 恢复；capacity getter 伪装按真实超额拒绝。
Q/m3c-code-audit.md 记录源码不变量、61 个实现来源指纹核对和明确未验范围。

## 后续范围

M3C 不包含 App buffer Task bridge、实际 GUI 作者操作或冷重开。M3D 将在原 FunctionTaskHost
安全点等待 Runtime 真正 suspended ticket，再取得 permit/完整 credits 启动 guest，结果通过
原 staging/FIFO 接纳；Native/Web 实际导入、连线、运行、停止、保存重开与视觉分别验收。
整个 M3、M4 和 M5 尚未完成。完整原始生成物在 Q，正式包可供随后真实文件选择器导入。
