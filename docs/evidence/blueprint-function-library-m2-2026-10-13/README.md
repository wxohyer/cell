# 蓝图函数库 M2 双宿主验收

2026-10-13，基于 M1A 提交 `44a218cb` 完成 M2。真实 Rust guest 经静态 seal 后，在
macOS arm64 Wasmtime 49.0.2 和 Chrome 155.0.8059.40 中执行同一组 82 项向量，全部通过。
成功输出与完整业务错误逐项一致；循环分别受 Native fuel 与 Web 墙钟截止控制。
本阶段证明外部标量执行和包校验，项目导入、编辑器 Task 接入与冷重开继续由 M2A 完成。

## 源码与模块身份

源码收据见 [receipt.json](receipt.json) 和 [source-manifest.json](source-manifest.json)。
[原始字节证明](guest-byte-proof.json)分别解析 release guest 与 Web fixture，确认两者
395,583 字节完全相同、无 imports、无 start，只有 memory 与三项 ABI 导出。
唯一 Cell section 为最终 `cell.blueprint.functions.v1`，七个 entry 均为无 Host capability
的 compute Task：整数恒等、插值、字符串拼接、双输出、声明错误、布尔翻转、零输出。

```text
module_digest:
sha256:9c5002671954da8378517623d341f0cd26ce3cc6dab0e712b1370f37a8f178c9

package_digest（ZIP 与目录包相同）:
sha256:dd83971ba6a1ac204b576df1caa3558e29fe8bbe7ab9193d588a8812fcb60fbd
```

客体只依赖 SDK 和纯描述。`cell_id` 的系统 UUID 生成器改为默认启用的独立 feature，
工作区生产使用方显式声明；纯 guest 构建不再带入时间/随机/wasm-bindgen 导入。
已有锁定依赖没有移除或升级，新增 53 个包记录见 [锁文件差异](lock-delta.json)。

## 自动化与实际执行

| 门禁 | 结果 |
| --- | --- |
| SDK、宏、WASM 后端、guest fixture | 73 项 Rust 测试通过，包含真实宏消费者的 2 个正常与 21 个拒绝案例 |
| Web 主控与 Worker | 25 项 Node 回归通过，含实际 Core WASM 递归耗尽 |
| ID 默认／无默认 feature | 9／7 项通过 |
| Scene 内嵌蓝图格式回归 | 5 项通过；补齐测试构造中的 library_imports |
| 全工作区 all-targets check | 通过 |
| Cell 编辑器与 WASM 后端 wasm32 check | 通过；应用保留两项既有编译警告 |
| 真实 Native guest | 82/82，通过 50 次热调用 |
| 真实 Chrome guest | 82/82，通过 50 次热调用和 3 项生命周期探针 |
| 静态打包 | 七函数 ZIP/目录包各 5 文件，包摘要相同，许可被索引 |
| 格式、依赖、文档、fmt、diff | 通过；68 个格式族、76 个 codec/header 类型 |

[共享向量](probe-vectors.json)包含 16 个直接 Rust 正常/业务错误向量、1 个真实算法溢出、
27 个实际 ABI 控制/故障模块、35 个静态拒绝模块和 3 个非法请求。整数覆盖 i64 两端与
JavaScript 精确整数边界；其余覆盖负零、最大有限数、中文与 emoji、空字符串、布尔值、
零输出、多输出及错误 code/message/field。静态负向先核对原始 SHA，不将文件替换算作通过。

完整运行数据：[Native](native-report.json)、[Web](web-report.json)。Web 在同源 HTTP 下运行，
页面与 Worker 响应都附带 [CSP](csp-response.json)，没有远程 CDN 依赖。取消后 active、queued、
preparing、prepareQueued 和 stagingBytes 均为零；队列实际填满 2 活动加 16 排队后拒绝溢出。

![最终 Chrome 探针通过](web-final.png)

## 计时与已修复问题

本次 Native 冷编译约 929 ms，50 次热调用端到端中位数 1.328 ms、P95 2.740 ms。
Chrome 冷静态校验约 162.8 ms、编译约 1.7 ms，热调用中位数 10.7 ms、P95 12.2 ms。
这些是工作机上的探针观测，Native 包含轮询成本，Web 每次新 Worker；不是产品性能承诺。
完整分项和内存字节数保留在原始 JSON 中。

实际验收修复了 V8 将递归栈耗尽报告为 RangeError 的分类差异；只在明确 guest 执行边界
归为 trap，Host 自身的 RangeError 保持 Host 错误。重复浏览器运行发现跨 Window/Worker
绝对时间比较会误拒正常调用，改为 Worker 先实例化并报告 ready，主控在自身单调时钟
固定两秒截止后才发送 go。版本、alloc、invoke 共享这次许可；迟到 started 不重置截止。
回归覆盖不同时间域、大幅时钟偏移、提前/重复消息和计时器尚未触发时的迟到响应。

Native 的待处理队列取消现在同步释放槽位和原始字节引用；热缓存绕过冷编译队列。
缓存中的活动代码被 pin 保留，全部被占用时返回预算错误；关闭后 epoch 持续到活动
Store 退出，避免取消已经发出却停止中断时钟。目录扫描在发现子目录时立即限制队列，
不等遍历出队后才检查预算。

## 复现与边界

所有本机生成物位于 `/Volumes/App/codex/cell/blueprint-function-library/m2`；构建使用任务
`cargo-home`、`build` 和 `m1a/tmp`，固定 Rust 1.99.0、`--locked --offline`。
guest 单独执行 `cargo rustc --release -p cell_function_wasm_fixture --lib --target
wasm32-unknown-unknown -- -C panic=abort -C link-arg=--max-memory=33554432
-C link-arg=--strip-debug`，随后 `cell-function-pack seal`，不能对 seal 后字节再修改 section。

[fixture 说明](../../../examples/blueprint/wasm_functions/README.md)给出算法和直接 Rust 向量；
[后端说明](../../../blueprint_function_wasm/README.md)给出静态校验、打包与执行入口。
`native_fault_vectors`、`static_fault_vectors` 导出故障文件，再用
`examples/assemble_probe.py` 将它们与直接 Rust 结果整理为新目录中的统一计划。
Native release `native_vector_probe` 和 Web 页读取这份计划；Web Rust 校验器由锁定的
wasm-bindgen 0.2.128 生成，实际页面通过 UI 的“运行全部探针”按钮启动。

早期未优化 Native 宿主的准备超时、错误的 freshstate 预期以及 Web 旧计时协议失败记录
保留在本机目录，不将它们作为最终通过证据。未测试的平台包括 macOS x86_64、
Windows/Linux、Firefox/Safari 和移动端。Native 编译不可抢占，缓存原始字节预算不等于
编译器/代码 RSS 上限；浏览器计时器与 terminate 受调度影响，独立的迟到接纳门仍拒绝结果。
Web M2 staging 仅覆盖校验接纳，Promise 返回后的保留预算须由 M2A 的 owning Runtime 接管。

目录 CLI 要求稳定输入，不能防御检查与打开之间的恶意路径替换；pack-dir 的 I/O 失败
可能留下部分新输出目录。正式项目导入将使用已捕获包字节和 sealed Project Command，
不复用目录 CLI 作为作品发布入口。本阶段没有新增项目格式迁移，也没有实现 M3 Bytes、
M4 复合类型或 M5 产品发布验收。
