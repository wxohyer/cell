# Blueprint 冷恢复性能审查与对照

## 已通过的基线与当前候选

本轮以 `5f48b02e9221f48b2cdb6f91a6413c3fb2afca8b` 为固定基线。该提交在
[运行 41800291261](https://github.com/wxohyer/cell/actions/runs/41800291261) 完成正式
Native 100／600／800 节点的全部四进程生命周期，再独立构建新的 600／800 项目并
重复完整流程。五份样本各完成恢复、续编保存、13 次 Undo、13 次 Redo 和最终保存
后的冷开，共有 20 个独立冷子进程；每步比较原冻结的完整正文、身份、revision、
cursor 与公开历史。180 项定向 Rust 回归、真实 Chrome 后端 13 项、wasm 和预检
也在该提交通过。早期基线、历次失败与原验收判据见
[生命周期记录](blueprint-cold-lifecycle-verification.md)。

`perf/cold-open-600-800-20261104` 在这个已通过的基线上改善打开效率和资源消耗。
本页记录候选实现、必须保留的验收门和可复现的比较方法；写入本页时，候选尚无
本轮实测加速或 RSS 降幅。最终是否通过、是否改善以及具体数值，以同一候选 SHA
的 CI 原始收据和性能对照产物为准。基线的绿色只证明基线，不向候选继承。

## 两组改动与不变的合同

### 合并已知长度检查与字节读取

Storage 增加中立的 `read_if_length_matches`／`read_if_length_matches_async`，
完成时返回 `Result<Option<Vec<u8>>, StorageError>`：已观测对象不满足文件／长度条件时
返回 `None`，实际读取错误保留原错误。默认实现按原 metadata → read 顺序执行，
供已有后端和带语义的包装器兼容使用。`Some` 不授予内容身份；默认两次操作之间
仍可能发生变化，Core 必须继续核对返回字节的真实长度与 hash。

Desktop 复用一次完整路径与符号链接检查所得的末端 metadata，再打开文件；实际
读取绑定同一 FD，并复核它的类型和长度，沿原有界读取与 EOF 检查拒绝增长或截断。
这样省去 metadata 与 read 分别解析和检查同一路径的重复工作。取消点、大小限制、
字节预算、根路径和 symlink 限制保持。打开后的 pathname 替换不会把当前读取切到
另一文件；原有 lstat → open 间的路径竞态边界仍适用。

IndexedDB 条件读取沿原只读事务取得一次浏览器端值，等待 request 和 transaction
完成，核对长度、大小、取消与字节预算后再复制到 WASM，省去原先两次取同一值的
事务。Hybrid 的非 Content 路径透明转发；Content 路径保留原 IDB metadata、
stamp、OPFS 及鲜读 IDB fallback 顺序，不把 metadata 阶段取得的旧值跨 await
带入最终 fallback。具体后端合同和失败测试见 [Storage 说明](../../storage/README.md)。

Project 的透明 Host 和 borrowed storage 转发组合入口，`read_raw` 使用该接口；
Project 不按具体存储实现分叉。读取前仍执行原完整 ObjectRef 检查和访问／逻辑
I/O／Work／Stage 预付，之后仍独立验证鲜读正文的实际长度和 digest。
`CAS logical length` 与 `CAS original byte identity` 的诊断边界保持。
实现入口见 [Core 字节读取](../../project/src/reference_format/codec.rs) 和
[Project Storage Host](../../project/src/project_storage_host.rs)。

### 删除历史账本的临时所有权

普通 `HistoryLedger::define` 和可续接 stepper 只为最终接受的 Fact 构造一个 Arc，
删除旧 eager `unwrap_or` 无论是否已有值都会构造、随后又丢弃的临时 Arc。
原 full／shallow／baseline 计数、不可变事实替换条件、旧边扣减与新边增加顺序、
分配前预算预收均保持。

同步冷恢复 transition 使用 `ObjectBatch::borrowed_ledger_plan`，从原不可变事实
数组按原顺序逐项 clone 小载体，省去整份计划 Vec 的复制。原 ObjectBatch 继续
留存供后续闭包检查；可续接作业仍使用 owning 计划。两个入口共用同一预收函数，
保留原事实数上限、Work 和整份计划 Stage 费用，后续事实与边的处理也照常收费。
实现见 [历史账本](../../project/src/reference_format/history_ledger.rs) 和
[stepper](../../project/src/reference_format/history_ledger/stepper.rs)。

这两组修改不改变 Reference 格式、作者／Saved 权威、历史内容、恢复配方、身份、
当前权限、freshness 或完整性要求，也不提高预算、重置作业额度或增加跨打开缓存。
预算公式与准入规则沿用基线；实际类型布局影响的容器费用仍按原公式计算，不能
据此把费用余额解释为相同字节数的堆或 RSS 节省。共同边界见
[内存权威契约](../architecture/project-memory-persistence-contract.md)和
[存储类型独立契约](../architecture/storage-type-independence-contract.md)。

## 逻辑预算与物理测量

冷开总限额保持访问 1,000,000、逻辑 I/O 2 GiB、Work 16 GiB、Stage 2 GiB、
Resident 256 MiB；每个原冷子进程仍限 120 秒，构建和每个完整样本仍限 1200 秒。
这些限制保护原作业的有界执行，与操作系统指标分别记录。

| 指标 | 实际范围 | 可以支持的结论 |
| --- | --- | --- |
| `open_ms` | Rust harness 中一次 `open_project` | 同一输入、同一环境下的打开耗时变化 |
| `child_wall_seconds` | 新子进程启动至退出 | 包括打开、完整 oracle 核对和退出的总时间 |
| `user_cpu_seconds`／`system_cpu_seconds` | `wait4` 返回的该精确 child | 整个 child 的用户态／内核态 CPU 时间 |
| `max_rss_bytes` | Linux 对该 child 的峰值 RSS，转换为字节 | 整个 child 的物理驻留峰值，包含打开后的验证 |
| minor／major page faults、block inputs／outputs | 同一 child 的 OS 计数 | 进程缺页和块操作观察；block 计数不是字节数或系统调用次数 |
| `remaining_budget` | 原作业五轴剩余额度 | 原费用合同内的余量，不能换算为 RSS、CPU 或物理磁盘读取量 |
| 窄范围 allocator observer | Native 单元测试内实际生产函数调用 | 局部成功分配／重分配请求次数和请求字节，对照移除的真实分配 |

Stage／Resident 是受控作业的预留和累计费用边界；RSS 还受 allocator、页映射、
共享库和进程其他工作影响。局部分配测试使用委托 System 的 observer，保留结果
存活并提供旧路径对照；它不覆盖完整冷进程，也不替代容量守卫或 RSS 观测。
相关测试见 [账本分配对照](../../project/src/reference_format/history_ledger/allocation_tests.rs)
和 [Desktop 读取对照](../../storage/src/desktop_conditional_read_tests.rs)。

## 同一输入的 ABBA BAAB 比较

[对照脚本](../../scripts/run_blueprint_cold_comparison.py) 使用两份精确且 tracked
干净的 checkout。基线固定为 `5f48b02` 的完整 SHA，候选绑定本轮通过生命周期门的
完整 SHA；两者必须不同。Cargo.lock、rust-toolchain.toml、原 S0 harness 和原
gate launcher 的 SHA 必须完全相同。构建命令仍为原 `--locked --release -j2`
的 `blueprint_editor`／`blueprint_storage_s0`，没有替换生产入口。

先从已通过候选 gate 的 Cargo 收据定位实际二进制，复制并冻结它，再构建和冻结
基线。这个先后顺序必须保留：两个 checkout 可能共用 `CARGO_TARGET_DIR`，先构建
基线可能覆盖候选产物。每份 `binary.json` 绑定源码、实际二进制、Cargo 原日志、
收据和精确测试列表，比较前后均重新核验。

每个节点规模都使用候选原完整 gate 留下的最终工程。脚本核对 gate 事件和冻结
oracle，复制整个 `project.cell` 及原 recipe、final request 和完整 expected 正文，
生成逐文件清单并归档一次。每次试验再复制为独立工程，全部字节核对后运行原
`s0_cold_final_reopen_child`。这里保留正常 maintenance 的既有结果，不删改 WAL、
历史或 CAS，不强制 checkpoint，也不根据 26 次历史命令推断物理 WAL 恰有 26 条。

每个规模的固定顺序为 A B B A B A A B：A 是基线，B 是候选。600 和 800 各执行
8 次，即每个二进制、每个规模 4 次，总计 16 个独立 final child。两侧都打开
`CELL_REFERENCE_BUDGET_TRACE=1`，保持原 120 秒限制、完整正文与身份比较以及原
预算。任一试验失败、超时、收据不完整或 oracle 不符即失败，不输出残缺样本的
性能汇总。全部通过后输出各原样本、最小／中位／最大值及基于中位数的差值。

固定交错顺序有助于观察环境漂移，但四次样本的中位数不保证任意机器上的收益。
`status=passed` 表示比较过程与原 oracle 完整通过；提速和资源改善要分别阅读数值。
每个 child 都是新进程，OS 页缓存没有清空，复制样本本身也可能暖缓存，因此这是
新进程冷恢复测量，不是磁盘冷缓存测量。

## 可复现命令

在 Linux、Python 3.11 以上且支持 `wait4`／pidfd／`/proc` 的环境执行，使用仓库
固定工具链、锁文件和已准备的 LFS／依赖。先检出已提交的候选完整 SHA，并按
[验证矩阵](validation-matrix.md)准备构建环境。所有输出目录由本次脚本独占新建，
源码、证据和 disposable work 分开；不要把旧 run 的输出目录作为新输出。

以下从候选仓库根目录执行。候选首次完整门和独立重建门均保留，随后冻结首轮
gate 的候选二进制和输入，再构建基线。比较完成前保留两个 checkout、原 gate
work root、二进制和证据文件，不修改其内容。

```bash
set -euo pipefail
perf_candidate_source="$(pwd -P)"
perf_candidate_head="$(git rev-parse HEAD)"
perf_baseline_head="5f48b02e9221f48b2cdb6f91a6413c3fb2afca8b"
perf_run_root="$(mktemp -d /tmp/cell-cold-performance.XXXXXX)"
perf_script="$perf_candidate_source/scripts/run_blueprint_cold_comparison.py"
export CELL_REFERENCE_BUDGET_TRACE=1

python3 scripts/run_blueprint_cold_gate.py \
  --work-root "$perf_run_root/candidate-work" \
  --output-root "$perf_run_root/gate" \
  --nodes 100,600,800 --edits 12 \
  --case-timeout-seconds 1200 --build-timeout-seconds 1200 \
  --archive-failed-max-mib 128

python3 scripts/run_blueprint_cold_gate.py \
  --work-root "$perf_run_root/repeat-work" \
  --output-root "$perf_run_root/repeat-gate" \
  --nodes 600,800 --edits 12 \
  --case-timeout-seconds 1200 --build-timeout-seconds 1200 \
  --archive-failed-max-mib 128

python3 "$perf_script" prepare \
  --source-root "$perf_candidate_source" --expected-head "$perf_candidate_head" \
  --output-root "$perf_run_root/candidate-build" \
  --binary-output "$perf_run_root/binaries/candidate" \
  --gate-root "$perf_run_root/gate"

git worktree add --detach "$perf_run_root/baseline-source" "$perf_baseline_head"
python3 "$perf_script" prepare \
  --source-root "$perf_run_root/baseline-source" --expected-head "$perf_baseline_head" \
  --output-root "$perf_run_root/baseline-build" \
  --binary-output "$perf_run_root/binaries/baseline" \
  --build-timeout-seconds 1200

python3 "$perf_script" compare \
  --baseline-build "$perf_run_root/baseline-build/binary.json" \
  --candidate-build "$perf_run_root/candidate-build/binary.json" \
  --gate-root "$perf_run_root/gate" \
  --sample-work-root "$perf_run_root/candidate-work" \
  --work-root "$perf_run_root/comparison-work" \
  --output-root "$perf_run_root/comparison" \
  --nodes 600,800
```

`prepare` 的 `--gate-root` 只用于复用已成功且来源一致的候选构建；基线调用会实际
构建原 locked Release 测试二进制。比较模式使用精确 final 测试和原 final
request，按原 harness 核对完整 Author／Saved、revision、cursor、历史与 dirty。
原 gate 必须已经 `passed`，并确认为 formal 构建、12 个编辑和四冷进程。

## CI 门与证据产物

[冷开收敛 workflow](../../.github/workflows/cold-open-convergence.yml) 保留原门，
并增加独立性能回归与比较；以下是候选必须完成的验收范围，不是尚未运行候选的
通过声明。

| 门 | 保留及新增范围 |
| --- | --- |
| 原 Native 生命周期 | 正式 100／600／800 全四阶段，随后独立重建 600／800 再跑全四阶段 |
| 原定向回归 | 保留原列表下限 180 项：SemanticName 3、Blueprint 42、Core 135 |
| 额外 Native 回归 | 独立执行 48 项，覆盖 ledger、Core 条件读取以及 Storage 兼容／真实文件／分配路径，逐项核对实际运行 |
| 原真实 Web 门 | 保留原 13 项 IndexedDB／OPFS／Project／SDK 测试及其独立精确收据检查 |
| 新真实 Web 门 | 独立 integration 文件增加 3 项条件读取测试，不修改原 13 项冻结清单 |
| 格式与边界 | 原闭合 Enum／Parameter 门 43 项、S1 预算门 6 项、依赖／文档／环境检查和相关固定工具链 rustfmt |
| wasm | 共享 Core／Blueprint／Storage 路径保持 wasm 编译检查 |
| 对照 | 相同最终输入的 600／800 ABBA BAAB，16 个 final child 全部通过原 oracle |

三项新真实 Chrome 用例是 `conditional_indexeddb_read_preserves_bytes_and_metadata_rejections`、
`conditional_indexeddb_read_preserves_cancellation_and_limits` 和
`conditional_hybrid_read_preserves_authority_and_stamp_fallback`，见
[Web 条件读取测试](../../storage/tests/web_conditional_read.rs)。它们依赖真实 Chrome、
匹配的 ChromeDriver 和锁文件版本对应的 wasm-bindgen-test-runner；编译或零项测试
不能代替实际浏览器调用。

对照证据包含：

- 每侧 prepare 的 `binary.json`、`source-before.json`／`source-after.json`、原
  build stdout／stderr／receipt 以及 test-list 原始日志与收据。
- CI 的 `performance/binaries/candidate` 和 `performance/binaries/baseline` 保存
  两份实际执行的 Release ELF；下载后可以独立复算文件字节数与 SHA256，并与绑定、
  Cargo 产物及逐次 child 命令核对。
- 比较根 `summary.json`，以及 `case-600`／`case-800` 下各自的 `summary.json`、
  `input.json`、`input-manifest.json` 和整份 `input-project.tar.gz`。
- 每个 `trial-01-baseline` 等目录的 child 与 observer 原 stdout／stderr／receipt、
  `events.jsonl` 和 `result.json`，可从精确 PID 追溯到原完整校验。

输入归档的 128 MiB 上限针对展开后的普通文件总字节。成功试验的 disposable clone
及完成后的临时 frozen 目录会清理，每个规模保留一份冻结输入归档。原生命周期
成功产物没有完整 CAS 归档，不能只下载旧成功日志就推定拥有可比较的字节输入；
本轮必须在原 gate 的最终工程仍存在时冻结并归档它。

## 剩余风险与结论范围

本轮删除了重复系统调用路径、短命载体和整份计划复制，尚未改变 WAL／索引重建的
复杂度。若有 W 个待恢复状态、各状态需要验证 H 量级历史，逐状态恢复与索引／账本
核对仍可能重复 O(W × H) 的工作；实际范围还取决于正式 maintenance、覆盖边界和
项目形状。进一步改变它需要独立证明当前权限、完整材料、原预算、历史身份与
freshness 均成立，不能靠跨状态缓存信用或截去历史获得数字。

两侧同一最终输入的比较可以隔离本轮实现差异；独立重建的第二轮生命周期继续
检查项目／索引形状变化，二者覆盖不同风险。正式无窗口 Native 600／800 结果
不构成 GUI 打开耗时或浏览器 600／800 性能承诺。真实 Chrome 门证明相应后端和
恢复语义，GUI 与大规模浏览器性能仍需各自实际运行和同输入测量。

本页在候选验证前固定实现和判据。最终数值及是否达到效率目标由 CI artifact 与
该提交的交付报告记录，避免在绿色之后为补写数字再产生未经验证的源码版本。
