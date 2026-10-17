# M6C2 三 profile 真实 Native 子进程适配

日期：2026-10-16。以正式 B2b `e14b555e` 及独立 C1 整合提交为基础，增量合入
`fedb828a`、`498ecc6d`、`e364ef6d`、`e4a32a75`。不重复 C1 索引修补 `81409099`。
本记录对应可选执行器；没有完成整个 M6C 的 App 接入、产品发行或 GUI 验收。

## 范围与使用

`native-process-profiles` 显式组合 `native-process` 与原 `native-backend`，提供专用
`cell-function-runner` 和 `real_profiles::ProcessBackend`。原应用默认后端和 public submit
行为保持不变。父端持有精确冻结合同、原来源、原 admission 和调用方信用，在实际 wait/reap
之后重验三 profile 的完整成功 tuple 或声明 Business。IPC/进程失败继续是系统错误。
完整 API、容量、稀疏槽、Business、退出和发行限制见[模块使用说明](../../../blueprint_function_wasm/docs/native-process-profiles.md)。

准备 helper 的中心命令：

```bash
cargo build --locked --offline -p cell_blueprint_function_wasm --no-default-features --features native-process-profiles --bin cell-function-runner
```

调用方从受控目录取得 helper 的绝对路径和 SHA-256，经 C1 `HelperPlan::new` 注入；
不是在运行期搜索 PATH/Cargo/checkout。然后沿唯一 `Supervisor` 构造 `ProcessBackend`，
`submit` 传入原 Admission、nonce、ValidatedModule、entry、包摘要、48 字节冻结来源、严格
Wire/原 sparse input slots 与两份已预约 guards；保持同一 ProcessCall 到实际终态，成功对象
经原 App/Runtime 完成接纳门使用。此处不提供未经实现的 App 配置开关。

C2 没有新增 Cell crate 依赖、第三方包或 Wire 版本。manifest 只增加 feature 组合与独立
runner binary；C1 的现有可选 libc 边保持。新增 JSON 调用仅在 helper 内对已经由原 Native
严格验证的有界 buffer completed control 恢复稀疏 slot 身份，随后再次验证长度集合；已补
原格式 registry 的 serialization-boundary 审计，不将该 DTO 另立作者格式。

## 真实中心门与历史红

原始收据在 `/Volumes/App/codex/cell/blueprint-function-library/m6/parallel/center/logs/`。
所有下列 JSON 均 `source_equal=true`，但 head 字段可能早于当时未提交修补；本次用实际
watched_sources_after 逐文件比较，没有把 head 当作唯一已测源码身份。

| 原始日志名（省略 .log/.json） | 事实与对应修补 |
| --- | --- |
| c2-real-process-profiles-first | exit101，E0603：引用 SDK 私有 buffer::wire；498ecc6d 改用正式 re-export，并修 byte range 类型 |
| c2-real-process-profiles-compile-fix | exit101：wasm_encoder::Ordering 遮蔽 atomic Ordering |
| c2-real-process-profiles-ordering-fix | 早期中间候选仍有 ImportSection/EntityType 缺失与 Ordering 编译红；e364ef6d 收口对应导入 |
| c2-real-process-profiles-imports-fixed | 实际 6 passed / 2 failed；16 MiB sparse input 准备超时、typed backing capacity 触发既有 1 MiB 守卫 |
| c2-real-buffer-sparse-diagnose | 单项 0/1，原准备 wall deadline 到期 |
| c2-real-buffer-sparse-sender-diagnose | 仍 0/1；观测到 sender part6、data_offset3931440、prepared=false；Starting→Sending→10秒 Reaping |
| c2-real-process-profiles-readiness-fixed | e4a32a75 的实际源码修补已在此轮运行，真实 helper 8/0；不按该收据旧 head 误归因 |
| c2-final-real-and-fault-processes | 最终联合门：fault peer 6/0，真实 Wasmtime helper 8/0，两门互不混写为 mock-only |
| c2-final-docs | 当时旧开发树全 docs exit1：M5-F22 历史日志链接缺失；本整合正式基线的文档结构子门另行通过 |

生产修补用原有 FD readiness poll 替代每次 partial write 后固定 TICK 睡眠，保留原准备/执行
wall 截止；不增加预算或重放请求。typed fixture 将已编码 Wire 的 backing capacity 收紧到
实际长度，并断言容量/回复长度不超过 1 MiB，继续保留原生产守卫。临时 sender 诊断输出
没有加入最终源码。不能从这项修补泛化出所有超时的共同原因。

最终中心命令：

```bash
cargo test --locked --offline -p cell_blueprint_function_wasm --no-default-features --features native-process-profiles,process-fault-peer --test native_process --test real_process_profiles -- --test-threads=1
```

真实 helper 门包括 scalar/typed/buffer 成功与声明 Business、恶意 ABI/fuel、独立 child crash、
取消/晚到、STOP 后父截止与实际 reap、output guard 保留、近 1 MiB typed 原始 Wire 双向分块、
16 MiB buffer 原稀疏槽输入。它确实启动 Wasmtime helper，并非仅检验 fake peer。
联合日志 SHA-256 为 `f70835f7d1b972463127fe64f8f26d33d278ad5b017425b1f5a9f45c96a9dd30`。
各历史日志的完整 argv、exit、head、log SHA-256 已重新核对并整理进本机整合收据。

## 源码等价与未验证项

2026-10-16 的独立整合任务未执行 Cargo。该整合树本 crate 全部 42 个 Rust 文件及 Cargo.toml 共 43 个文件与最终
联合门收据逐个 SHA-256 相等，无额外 Rust 文件。规范化路径→摘要 JSON 双方 SHA-256 为
`b378c0a8ef9df7f533cf341af05e78af6cdf38bf8f5702e2d2d278daf9ab55d7`。
逐文件清单、原始门摘要和锁文件版本检查在
`/Volumes/App/codex/cell/blueprint-function-library/m6/parallel/c1-c2-integration/receipts/c2-source-equivalence.json`。
同目录 `audit_integration.py` 可重新核对；本次新增文档/格式登记不在上述源码 manifest 内。

原完整 workspace watch 有 747 路径因正式 B2b 基线等差异而不同，不能据本 crate 等价宣称
新组合工作区全量已测。静态 Python 格式门、二进制常量回归、无 Cargo 的文档结构子门与
whitespace 检查单独记录；该独立任务当时未运行完整 check_docs、依赖图及 Cargo/wasm 组合门，
2026-10-17 主树实际补测见下文。
App 发行、签名/干净环境 helper 定位、原 ticket/撤权/FIFO 接纳、GUI、Linux 实机与完整 OS
sandbox 尚未在 C2 验收，不把 parent wall deadline/进程分离等同硬内存隔离。

## 2026-10-17 正式 C1 主树上的实际补测

本轮 HEAD 为正式 C1 `a4f13357cdeb1ebbff1b515600d2a15694670977`，C2 增量已暂存。
HEAD 标识整合底座；完整实际源码身份由各门 watch map 的前后摘要确定，三个门均
exit0/source_equal=true。未用旧 crate 等价摘要代替新 SDK/Definition 依赖闭包的实际编译。

| 主树门 | 真实结果 | 精选原始日志 | 提取元数据 |
| --- | --- | --- | --- |
| c2-closeout-joint-main | fault peer 6/0/0ignored；真实 Wasmtime helper 8/0/0ignored；332.16s | [raw gzip](center-closeout/c2-closeout-joint-main.log.gz) | [metadata](center-closeout/c2-closeout-joint-main.meta.json) |
| c2-closeout-legacy-native-main | native_backend 8/0/0ignored、native_typed 4/0/0ignored、native_buffer 6/0/0ignored；192.01s | [raw gzip](center-closeout/c2-closeout-legacy-native-main.log.gz) | [metadata](center-closeout/c2-closeout-legacy-native-main.meta.json) |
| c2-closeout-wasm-main | wasm32 shared/Web library check 成功（非测试/浏览器运行）；17.95s | [raw gzip](center-closeout/c2-closeout-wasm-main.log.gz) | [metadata](center-closeout/c2-closeout-wasm-main.meta.json) |
| c2-format-main | exit0/source_equal=true；19.78s | [raw gzip](center-closeout/c2-format-main.log.gz) | [metadata](center-closeout/c2-format-main.meta.json) |
| c2-dependencies-main | exit0/source_equal=true；1.38s | [raw gzip](center-closeout/c2-dependencies-main.log.gz) | [metadata](center-closeout/c2-dependencies-main.meta.json) |
| c2-environment-main | exit0/source_equal=true；3.10s | [raw gzip](center-closeout/c2-environment-main.log.gz) | [metadata](center-closeout/c2-environment-main.meta.json) |

每个旧 Native binary 均有非零实际 passed 且 failed0；逐 binary 的 passed/failed/ignored
保存在 compact metadata，未用三个 binary 的总数掩盖零命中。联合门覆盖 readiness 修改后
真实 helper 与父监督生命周期，旧公开 API 专项另验证 crate-private candidate 通路未改变
原 submit 行为；重复 fault6 和旧开发树联合门不累加覆盖数。

raw gzip 解压后与原日志 SHA-256 完全相等。metadata 明确为提取摘要，保留原完整 JSON
路径/SHA-256 及完整 watch map 的规范化摘要与文件数，不冒称包含完整 source maps。
center-history 保留原编译红、6/2 运行红、sender超时诊断、readiness修复8/0、最终联合6+8
及旧开发树 docs 链接失败；这些历史原始结果没有被本轮成功覆盖。

本版真实 helper 使用实际 Wasmtime 执行三 profile，按原字节/Wire和声明 Business 对照，
并观察退出/回收与 credit。wasm 明确选择 web-backend,native-process-profiles,process-fault-peer，
仅证明该组合不将 Unix/Wasmtime API 泄漏到共享/Web library 编译，没有运行 Chrome、GUI
或新的 App。App 默认后端、ticket/撤权/FIFO接纳、Native发行/签名/干净环境、Linux与
完整 OS sandbox 仍需后继层实施和独立验收；C2切片完成不代表整个M6C完成。
最终格式、依赖、环境/LFS、workspace fmt、文档和暂存/未暂存 diff 检查均通过；
文档门保留中心 `c2-docs-final-main` 原始收据，与上表源码/运行门分列。
