# M5 F22：SDK、Native 与 Chrome 性能证据草稿

2026-10-15。源码基线 `6a176cdc10e558e04b018aacc23a8a84ebd76c47`，工作区存在未提交修改。
[manifest](manifest.json) 固定两个 example 的采集时 SHA、dirty 状态以及每份原始证据和仓库副本的 SHA。
`phase_commit` 为 null，等待主代理整合；当前源码快照不冒充既有 debug 可执行文件的完整构建证明。

本组证据验证真实 SDK 调用、Native Wasmtime Bytes 与 scalar 探针，以及 Chrome Bytes backend。
**没有验证 Blueprint VM/App 高频函数性能、完整 GUI 性能或逐轮 OS 内存回收趋势，也不关闭整个 M5。**
本次不调整生产限额；Native debug host、SDK release 与 Chrome 的预算、编译优化和计时区间不同，不能直接计算平台性能倍率。

## 1. 实际来源与正确性

| 路径 | 实际执行与校验 | 证据 |
| --- | --- | --- |
| Native SDK release | lerp、Unicode describe；每路径 100000 次计时、5000 次预热、25 批；每次检查真实输出 | [原始 JSON](short-functions/native-function-release-01.json)、[首构建日志](short-functions/native-function-release-build-first.log) |
| 既有 M2 scalar debug host | 冻结 guest，82 项 conformance/fault 全通过；独立 warmup 后 hot50 正确且 cache hit | [原始 JSON](short-functions/native-scalar-hot50-debug.json) |
| Native Bytes debug host | 首次24阶梯为17算法成功、6 Fuel、1预提交 InvalidInput；另冻结正式预期，单次严格验证24/24 | [首次观察](native-bytes/native-ladder-observed.json)、[正式计划](native-bytes/native-ladder-formal.json)、[正式结果](native-bytes/native-ladder-formal-report.json) |
| Chrome Bytes | 24项指定预期全部满足，含22算法成功、1 protocol错误、1预队列 budget；gzip/gunzip各 warmup1 + hot50，均正确 | [阶梯](chrome/web-ladder-first-report.json)、[gzip](chrome/web-warm50-gzip-report.json)、[gunzip](chrome/web-warm50-gunzip-report.json) |

Bytes 使用同一冻结 M3 guest，SHA256 `6dd7e13906238328ae4243ec1b040350e7aeb886616f5c900823e7dcb97da9d2`，
成功输出对照独立 flate2 Rust reference。Native 还比较完整输出字节；Chrome 原始报告保留完整输出 SHA。
Chrome 为 155.0.8059.79 / arm / macOS 27.0.1、cross-origin isolated；各报告保存实际浏览器身份。

Native 首次探索报告自身是24 observation、0 passed、0 failed，不将探索冒称正式通过。
后续正式冻结的是成功/拒绝分类，成功 oracle 没有被 guest 输出替换。
[额外严格分类核验](native-bytes/formal-classification-validation.json) 保留17/6/1；24 checks 不等于24算法成功。

Chrome 的 `gzip-random-8388608` 原始错误为 `cell.wasm.protocol` / `missing or inconsistent buffer completion`；
`gunzip-random-8388608` 为 `cell.wasm.budget` / `probe input asset budget`，输入压缩文件 8,389,951 B 超过8 MiB。
不将前者改写为算法成功或更友好的预算错误。阶梯后统计 accepted22、failed1，另1项在队列前拒绝。

## 2. 热调用测量

| 路径和真实计时区间 | p50 | p95 | 单位 |
| --- | ---: | ---: | --- |
| SDK release lerp 直接 Rust，批平均 | 4.604 | 7.760 | ns/call |
| SDK release lerp invoke_exact，批平均 | 618.865 | 1080.386 | ns/call |
| SDK release describe 直接 Rust，批平均 | 134.750 | 149.458 | ns/call |
| SDK release describe invoke_exact，批平均 | 779.354 | 811.354 | ns/call |
| M2 scalar debug host report median/p95 | 1321 | 1397 | μs |
| Native gzip 1MiB重复，混合 ABI | 2.959 | 3.054 | ms |
| Native gunzip 1MiB重复，混合 ABI | 1.077 | 1.177 | ms |
| Chrome gzip 1MiB重复，混合 invoke | 5.930 | 8.750 | ms |
| Chrome gunzip 1MiB重复，混合 invoke | 3.490 | 4.985 | ms |
| Chrome gzip 整项 elapsed | 16.335 | 19.610 | ms |
| Chrome gunzip 整项 elapsed | 14.590 | 18.145 | ms |

SDK 分位数来自25批各4000调用的批平均，**不是单调用尾延迟**。验证和输出销毁在计时内，精确引用查找在热循环外。
SDK JSON encode 使用预建输出，lerp/describe 批p50为53.708/169.115 ns，只代表序列化，不含 invoke，也不是 Wire 编码。
[短函数完整说明及命令原件](short-functions/native-short-functions-actual-validation.md.txt) 记录构建、输入、注册成本、binary SHA 与计时界限。

Native Bytes 每算法5个独立冷进程 compile/lookup p50 为624.667/633.225 ms；hot50每次仍新建 Store/instance，
实例化p50为46.292/67.125 μs。submit→receipt p50为4.540/1.517 ms，含1ms轮询。
每个case仍执行debug静态验证，中位约80ms，不能把约85ms的case total当App复用冻结模块后的热成本。
[Native汇总](native-bytes/native-summary.json) 和 [原说明](native-bytes/native-results.md.txt) 保留所有分段与5次冷样本。

Chrome hot50排除按名称识别的warmup，nearest-rank分位数，不剔除慢样本；[计算结果](chrome/hot50-summary.json) 保留 min/max 和细分字段。
Chrome `instantiate_ms` 仍包含ready/go/version间隔，不能当纯实例化。
两端 ABI/invoke 都混合 guest JSON、算法、imports复制和完成校验，不能当纯压缩算法时间。
Chrome 本组没有独立冷浏览器/进程五次试验，不将首个warmup等同Native冷编译测量。

## 3. 边界、内存与失败保留

Native阶梯最大**已测成功点**：gzip重复2MiB、随机256KiB；gunzip重复输出8MiB、随机输出4MiB。
Native限额为200M fuel、guest2秒、线性memory32MiB、单Bytes块8MiB。
Chrome除8MiB随机这两项外均成功，但这不构成跨数据、平台或App的容量承诺。

| 观测 | 数值 | 含义 |
| --- | ---: | --- |
| SDK release进程最大RSS | 3,358,720 B | 含注册、全部路径与报告 |
| scalar debug进程最大RSS | 70,631,424 B | 含82测试、fault、compile、warmup与hot50 |
| Native Bytes正式阶梯进程最大RSS | 90,832,896 B | 含编译器、缓存、oracle与额外clone |
| Native Bytes gzip/gunzip hot进程最大RSS | 50,184,192 / 50,888,704 B | 全进程高水位 |
| 1MiB重复成功guest线性memory gzip/gunzip | 1,572,864 / 1,245,184 B | guest地址空间实测，与OS RSS不同 |
| 单结果预留capacity | 8,388,608 B | gzip实际输出1052B，仍预留8MiB |
| Runtime resident/staging/copy credit | 本组未验 | 不从backend计数推导App信用额度结论 |

Native样本结束后backend input/output transport归零；Chrome三份报告结束时 active/queued/preparing、staging、typedStaging、
input/output transport、outputReserved均归零，保留1个2,211,402B模块缓存。
这是本次backend账目归还证据，不证明OS立即还页。Chrome OS RSS未采集；不得把guest memory或credit当RSS。
Native Bytes允许与Root App构建并发，短SDK/scalar顺序运行于获授权的独立计时窗口，二者的负载环境不等价。

旧25向量第一次兼容检查因原Web目录缺14个完整oracle文件而退出1；
[原stderr](native-bytes/native-old-m3-compatibility.stderr)、[stdout](native-bytes/native-old-m3-compatibility.stdout) 原样保留。
从原SDK独立fixture恢复并核验14个SHA后，仅重验一次，得到25/25指定预期通过（16算法success、8错误、1预提交拒绝）。
[恢复收据](native-bytes/m3-compat-copy-receipt.json) 与 [结果](native-bytes/native-old-m3-complete-fixture.json) 不掩盖原失败，不扩大为full GUI验收。

## 4. 复跑与归档

完整数据仍在 `/Volumes/App/codex/cell/blueprint-function-library/m5/performance/native-debug-01`，
SDK/scalar原件在 `/Volumes/App/codex/cell/blueprint-function-library/m5/f22`。
仓库仅归档精选JSON、stdout/stderr、日志、配方与截图，不重复纳入大payload、oracle二进制或Wasm。
Native命令见 [cold commands](native-bytes/cold-commands.json)、[artifact manifest](native-bytes/artifact-manifest.json)；
SDK/scalar实际命令见上文原说明。复跑请写入新的 `/Volumes/App/codex` 子目录，保留这批首次证据。

Chrome原服务为 `/Volumes/App/codex/cell/blueprint-function-library/m5/performance/serve-web.py`，
入口 `http://127.0.0.1:18126/`。原web目录保留相对布局和3份计划，
[服务脚本副本](chrome/harness/serve-web.py)、[页面副本](chrome/harness/page.js)、runner/worker副本固定本次执行逻辑。
需同时保留原web目录的pkg验证器、code、inputs与outputs；仓库证据目录本身不是可独立运行的完整包。

Chrome可视佐证：[阶梯截图](chrome/web-ladder-first.jpg)、[gunzip热调用截图](chrome/web-warm50-gunzip.jpg)。
截图证明实际浏览器执行页面，不能替代App作者交互、保存重开或Blueprint VM高频调用验收。
