# M6C1 Native 有界进程协议与父监督

日期：2026-10-16。整合基线 `e14b555e`；只合入 `d1116a3a` 与其索引类型修补
`8408436f`。`81409099` 是同一修补的等价提交，不重复合入。

## 范围与使用

本阶段提供可选 `native-process` 父监督、共享 `CELLIPC1` 二进制协议和单独
`process-fault-peer` 故障驱动。默认 feature 和应用 NativeBackend 选择保持原行为。
入口、冻结来源/摘要、helper 路径、deadline、取消/实际回收、候选与两份 guard 生命周期见
[使用与边界](../../../blueprint_function_wasm/docs/native-process-c1.md)。它不接入 App ticket、
发布包/签名，不把故障 peer 当作真实 WASM helper；真实三 profile 执行属于后续 C2。

新增第三方边只有 Unix 非 wasm32 的可选 `libc`，继承 workspace 版本，由
`native-process` 启用。Cargo.lock 只向本包依赖数组加入现有 `libc`；包集合、版本、来源和
checksum 与整合基线逐项相等。没有新的 Cell crate 边，workspace-policy 和生成内部依赖图
不需增加许可。格式清单登记 fixed-role `cell.function_process`，实际帧版本仍为 u16=1，
policy=1；checker 仅为明确二进制角色允许 u16 常量，既有默认 u32 规则不变。

## 中心验证与历史失败

原始收据和日志位于 `/Volumes/App/codex/cell/blueprint-function-library/m6/parallel/center/logs/`。
以下每项 JSON 的 `source_equal=true`，且本次重新核对其原始日志 SHA-256：

| 原始日志名（省略 .log/.json） | 结果 | 日志 SHA-256 |
| --- | --- | --- |
| c1-process-protocol-first | 5 passed / 0 failed；1 filtered | `2a483afd41917cfaa8d5b889006102e300b3b0c44948eee81aef4a4271468c7b` |
| c1-native-fault-supervision-first | exit101，E0277，Range&lt;u64&gt; 不能索引 byte slice；未运行测试 | `1a7d307f1e029656c67b15c216b4d2eafbf050a27dea9286e20829dd1d46d810` |
| c1-native-fault-supervision-fixed | 8408436f 后 6 passed / 0 failed | `c0cbff84c9948b3f25b528b0e2e7c4e026fee68ce89a429488007244b1b728f2` |

协议门使用 `--no-default-features --features native-process --lib process`；故障门使用
`--features process-fault-peer --test native_process -- --test-threads=1`，均带
`cargo test --locked --offline -p cell_blueprint_function_wasm`。完整 argv 在原始 JSON 内。
这两个门覆盖不同层；不把 mock 候选误报为真实 Wasmtime 执行。

2026-10-16 的独立整合任务未调用 Cargo。该整合树本 crate 的全部 39 个 Rust 文件及 Cargo.toml 共 40 文件
与修复后中心收据逐文件 SHA-256 相等，无额外 Rust 文件。规范化路径→摘要 JSON 的 SHA-256
双方均为 `2cac095d272954baf04e626d5401cc59c50e482e641b83c768ffa7293f1ccdc8`。
完整比较与可复核脚本保存在
`/Volumes/App/codex/cell/blueprint-function-library/m6/parallel/c1-c2-integration/` 的
`receipts/c1-source-equivalence.json` 和 `audit_integration.py`。

该等价比较只涵盖本 crate 的源码与 manifest；新正式 B2b 基线和新增登记/文档使原完整
workspace watch 中 746 路径不同。它不证明新组合工作区已重新编译或全量测试。
整合时执行 Python 格式登记检查、实际 u16 常量/错误宽度/错误版本回归、无 Cargo 的文档
链接/位置/围栏检查及 diff whitespace 检查；完整 check_docs 与 workspace_dependencies
入口会调用 cargo metadata，留给中心执行。

App 发行构建、实际 GUI、Linux 实机、完整继承 FD/后代约束、签名和 OS sandbox 均未由
此阶段验收；进程分离不能扩大为硬内存安全隔离承诺。

## 2026-10-17 正式 B2c 主树的实际补测

本轮 HEAD 为正式 B2c `4605c93cfdc5bb89d73461407b876ddfeb0ebd1c`，C1 增量已暂存；
HEAD 仅标识整合底座，实际已测源码由各门完整 watch 的前后摘要确定。三个执行/编译门及两个静态专项均
exit0/source_equal=true。没有用旧 crate 等价摘要替代新 SDK/Definition 依赖闭包的实际编译。

| 主树门 | 真实结果 | 精选原始日志 | 提取元数据 |
| --- | --- | --- | --- |
| c1-closeout-protocol-main | 5 passed / 0 failed / 0 ignored；281.73s | [raw gzip](center-closeout/c1-closeout-protocol-main.log.gz) | [metadata](center-closeout/c1-closeout-protocol-main.meta.json) |
| c1-closeout-fault-main | 6 passed / 0 failed / 0 ignored；84.05s | [raw gzip](center-closeout/c1-closeout-fault-main.log.gz) | [metadata](center-closeout/c1-closeout-fault-main.meta.json) |
| c1-closeout-wasm-main | wasm32 shared/Web library check 成功（非测试/浏览器运行）；94.06s | [raw gzip](center-closeout/c1-closeout-wasm-main.log.gz) | [metadata](center-closeout/c1-closeout-wasm-main.meta.json) |
| c1-format-main | 75 格式族 / 78 头通过；5.86s | [raw gzip](center-closeout/c1-format-main.log.gz) | [metadata](center-closeout/c1-format-main.meta.json) |
| c1-u16-main | Python 实际 u16/既有 u32 边界回归 1/0；0.36s | [raw gzip](center-closeout/c1-u16-main.log.gz) | [metadata](center-closeout/c1-u16-main.meta.json) |

raw gzip 解压后与原 log SHA-256 完全相等；metadata 是提取摘要，明确保留原完整 JSON 的
绝对路径和 SHA-256、完整 watch map 的规范化摘要与文件数，不冒称携带完整 source maps。
原开发树协议/故障首红及修复成功的日志另保留在 center-history，历史表仍有效。

本版 wasm 显式选择 web-backend,native-process,process-fault-peer，证明 Unix 进程 API
不会泄漏进共享/Web library 编译；没有运行 Chrome、GUI 或 App。C1 fault peer 不执行
真实 Wasmtime 客体；C2 三 profile helper 的其它分支证据不能当作本版主树 C1 已接入产品。
App 默认后端、ticket/撤权/FIFO 接纳、Native 发行/签名/干净环境、Linux 与完整 OS sandbox
仍待后继层实施并独立验收。格式/u16、依赖、workspace fmt、文档与暂存/未暂存 diff 检查均通过；
文档门另留中心 `c1-docs-final-main` 原始收据，源码门与最终文档补齐分别记录。
