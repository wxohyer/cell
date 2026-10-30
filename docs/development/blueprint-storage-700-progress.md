# 600～700 节点蓝图存储实施记录

2026-10-30。实施入口：[设计](../architecture/blueprint-storage-700-design.md)、
[分阶段计划](blueprint-storage-700-implementation-plan.md)。本页记录实际执行，
不以阶段工具完成冒充产品性能或容量完成。

## 1. 基线与授权

用户已授权从 S0 开始实施，模型分工为 Astra/high 处理设计和困难问题、
GPT-6.1 Sol/high 编码、GPT-6.1 Sol/low 测试、GPT-6.1 Terra/high Computer Use。
原源码基线 `d7d6913c`；设计与执行边界独立提交为 `241b8dd9`，生产源码未因此改变。
开始时原有八份文档已完整保全，生成物根为
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s0`。

项目和领域作者文档只支持各自唯一当前格式，不增加旧 reader、迁移或双写。
所有项目在任务生成物目录创建，不打开、转换或清理用户旧项目。

## 2. S0 证据口径

S0 的退出是输入、指标、工具来源冻结，旧候选实际结果和首红可重复；不要求旧候选先通过
最终 700 节点目标。否则写放大或恢复缺陷会让 S1/S3 永远无法开始。
正式逐节点造图发生拒绝时，保存此前成功状态、原 CID、游标、请求与错误，后续门标明
被前置阻断。补充 seeded 规模图只允许经当前 codec 和正式创建事务，必须独立标记其
初始历史差异，不冒充逐节点造图成功，也不只在优化候选中清空历史。

无窗口 runner 的 accept、作者读取和 flush 是不同计时边界，不能称 GUI 确认到回显。
目录扫描及 oracle 物化在相应操作计时外；单命令 flush 归因实验不能替代正常合批。
内部编码次数、Storage 调用、活跃内存峰值或物理块未接仪器时写 unknown/null，不填零。
小样本只报告原始数据，不报告稳定 p99。失败诊断正常完成不等于冷开通过。

## 3. 当前运行环境

环境采集为只读；原始命令、退出码与输出位于任务根 `s0/*.json`。

| 项目 | 已观察结果 |
| --- | --- |
| 工具链 | Rust/Cargo 1.99.0，锁定 workspace metadata 可读 |
| 设备 | Apple M4 MacBook Air，16 GB；GPU/Metal 信息仅设备枚举，不代表渲染运行通过 |
| 浏览器 | Chrome 156.0.8078.74；PATH 未发现 chromedriver/wasm-bindgen-test-runner |
| 环境检查 | 首轮 exit 1，LFS 未实体化；随后从本地 cache checkout 957 项，clean blob hash 全与 index 一致，复验 exit 0，无资产内容变化 |
| 文档冻结 | check_docs 987 Markdown 通过，diff/新增文档尾空白通过 |

LFS 缺失未作为核心无窗口数据路径的通过前提，但 EUI 实际应用验收前仍须完成实体化检查。
Web 和 GUI 尚未运行，不能从 Native 编译或无窗口结果继承通过。

## 4. S0 首轮 Native 采集

新增 opt-in `editor/blueprint/tests/blueprint_storage_s0.rs`，使用真实 Blueprint Adapter、
正式创建模板、Desktop Provider 及 Session Command，不改生产预算、格式或历史策略。
Release r1 no-run 通过（291.33 秒），未执行已知缺少子进程超时的首版。
r2 补齐超时、原子运行目录、完整请求日志、操作后态 oracle、分阶段现有 codec/Definition
计数、冷开游标/历史/Saved 核对，再短重编；binary 名单精确为主基线和冷开子测试两项。

运行 `baseline-r1` 的 100 节点样本 exit 0（58.353 秒），99 次正式构造及 12 组编辑通过，
父进程释放 Session/Provider 后的新 PID 正式可写打开并继续一次标题修改，子进程 exit 0。
它不代表 kill 后恢复、系统冷缓存或 GUI 可编辑。原始 `baseline-r1-result.json`、
stdout/stderr 和 `baseline-r1/100/events.jsonl` 位于任务生成物 `s0` 下。

| 观测 | 单轮结果与限制 |
| --- | --- |
| 初始规模 | 100 节点（含 ready），226 Pin，8 类节点，初始边/route 为 0；canonical 96,345 B |
| 逐节点构造 | 99 个样本，accept 中位 16.96 ms，最大 26.90 ms；单步 flush 中位 405.55 ms，最大 521.25 ms |
| 普通字段/移动 | accept 约 0.92～1.47 ms；不代表 UI 确认到回显 |
| 连接 | accept 约 25.93 ms；delta 83,008 B，配对语义 Diff 约 364,020 B |
| Pin 增长 | accept 约 56.43 ms；delta 82,724 B，配对 Diff 365,261 B；观察到完整 encode/clone/validate |
| Save | 两次 Preserve 约 377.53 / 404.06 ms |
| 新 PID 打开 | 单次约 3,761 ms，超过建议单次参考 3 s；样本不足，不能声称 p95 失败或通过 |

语义断言通过不表示性能门已达标；上述是每操作单独 flush 归因实验，尚无正常合批实验、
5×200 分组样本、GUI/IDB、route/高连接度矩阵。大规模补充样本另见下文。

### 4.1 正式逐节点 600 目标的首红

同一 r2 binary 的 `baseline-600-r2` 实际运行 58.307 秒，exit 101。总节点数达到 124
（ready 加 123 次成功创建）后，index 124 的下一创建返回 Rejected：
`result detail unique logical bytes; compaction/backpressure required`。
该请求 cursor 保持 123，无新增文件/CAS，完整作者仍可读；正文 118,744 B，目录逻辑
字节 42,778,416 B。造图首红及完整请求已保全，后续 12 组、保存/冷开均被前置失败阻断。
这是产品准入拒绝，不是超时或 runner 编译问题，不把诊断正常记录算作样本通过。
`baseline-700-r2` 独立运行 56.629 秒，exit 101，在相同 index、节点数与诊断处拒绝。

初始历史未清空、未插入 Save 改变主配方，预算也未提高。正式 700 将独立复现；
补充 seeded 大图只用于测量该规模上的局部操作，明确不同初始历史，不代替此首红。

Astra 只读核对 123 条 terminal 引用：Request 与 actual Diff 去重共 16,712,836 B，
其中 Diff 16,570,077 B、Request 142,759 B，距 16 MiB 上限只剩 64,380 B。
最新成功 actual Diff 为 248,538 B；graph_record、attachment_record、全 node_order 的
JSON 重编码分项约占 96%。实际 CP 已覆盖 51/76/95/111，均不重锚/退休结果详情。
这不是 checkpoint 未运行；不通过调大 cap、清空历史或插入额外 Save 修改主配方。

### 4.2 正式创建模板补充大图诊断

r3 增加显式 `CELL_S0_CONSTRUCTION=seeded`，由真实 ProjectCreationTemplate、当前 codec
和正式创建事务生成 100/600/700 节点；初始作者历史为零。r3 把初始无修改 Save 的合法
Validated 误判失败，三个原始收据保留为工具断言首红，不冒充产品失败。
r4 仅在 dirty=false 且 cursor/revision/history/Saved 精确不变时接受此 no-op Save；
非空 Save 仍要求 Applied。相应三组 12 编辑、Save、独立新 PID 打开与继续编辑均通过。

| 观测 | seeded 100 | seeded 600 | seeded 700 |
| --- | ---: | ---: | ---: |
| 初始 canonical B | 96,345 | 570,921 | 665,818 |
| Pin 数 | 226 | 1,365 | 1,593 |
| 连接 accept ms | 35.01 | 140.47 | 157.93 |
| 连接新增 CAS B | 475,117 | 2,659,414 | 3,096,419 |
| Pin 增长 accept ms | 65.14 | 317.00 | 384.69 |
| Pin 增长新增 CAS B | 477,369 | 2,661,708 | 3,098,703 |
| 新 PID 打开 ms | 369.00 | 2,006.92 | 2,400.41 |

700 节点连接的 delta 为 568,794 B、双向 Diff 为 2,499,190 B；节点创建的新增 CAS
为 3,303,898 B。相对 100 节点，拓扑载荷约放大 6.74～6.90 倍；普通字段/移动载荷
保持固定。700 的连接 accept 观察到 Definition clone14/validate24、document decode4/
encode1；Pin 增长 clone29/validate60、decode6/encode3。计数有嵌套，不相加冒充独立调用。
逐组原始指标为任务目录 `s0/seeded-r4-metrics.json`，不视作足量延迟分布或 GUI 数据。

可重复入口如下，每次使用全新运行名；正式模式是默认值，seeded 必须显式指定：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s0/build \
CELL_S0_RUN=unique-run-name CELL_S0_NODES=100,600,700 CELL_S0_EDITS=12 \
cargo test --locked --release -p blueprint_editor --features memory-first-authoring \
  --test blueprint_storage_s0 -- --ignored --exact blueprint_storage_s0_native_baseline --nocapture
```

只读汇总工具 `scripts/blueprint_storage_s0_report.py` 的 `--run-root` 与 `--output` 均限在
任务 s0 目录内，拒绝输出覆盖和路径逃逸，保留失败、unknown 和未运行状态。独立 Sol/low
工具 QA 已验证真实报告和负例；它不运行产品或修改项目。汇总文件不替代原始日志与源码指纹。

### 4.3 长负载首红与 S0 Native 收口

同一 r4 binary，seeded600/700 分别请求 1000 次编辑，在计划的 Save500 前各自发生产品
拒绝：600 接受 32 条后在 index32 `pin_shrink` 拒绝；700 接受 29 条后在 index29
`connect` 拒绝。均为相同 result-detail cap 诊断，cursor 不变、拒绝新增 CAS/文件为零。
保留作者分别 570,991/665,822 B，目录逻辑字节 42,045,648/39,490,390 B。
余下编辑、Save500 和冷开未运行，不称完整 1000 条通过。长负载与短矩阵的 Save 时点不同，
只用于各自配方的首红比较。原始与整理收据见 `s0/seeded-long-r4-metrics.json`。

S0 的限定 Native 基线现已收口：配方、指标边界、构建指纹、100/600/700 实测及长负载
首红均已取得；不是产品门完成。GUI/Web、完整声明操作、route/高连接度/大值分组及充分
分布采样仍未测，后续对应阶段继续补齐，不能从本轮绿色语义断言继承其通过。
最终单文件 rustfmt、文档、diff 和报告工具检查通过，r4 与实际运行后的 Rust/Cargo
指纹一致，未修改生产源码/格式/预算。LFS 实体化不改变资产 clean blob。

## 5. 首个 S1 修复边界

根据真实首红，先做 `node_create` 的局部作者成员根、可逆插入 delta、完整局部 Diff，
跨过原 index124 并验证创建后继续改属性/移动、Undo/Redo、保存和冷回放，再接其它拓扑。
必须一起消除完整 graph_record、attachment_record 和全 node_order；不能只减少其中一项。
Working 的 materialize、base_image 和 typed graph views 同片支持新增/退休成员，避免
创建成功却无法继续编辑或保存漏节点。共享 Core cap、结果保留与 Save 节奏不在此片修改。
持久顺序前提使用稳定 NodeId 邻接/末尾锚，不能只冻结 Working 内部 ordinal：后者不在
canonical GraphData 中，Save/冷开后会重建，可能与历史值漂移。全 Definition Node/Pin
身份索引也必须随当前增删、退休和参数 Pin 变化更新，不能只依赖 cold 基数集合。

NodeDelta、移动、声明/Library/embedded 既有规则保持能力边界；QA 七种节点不是新产品
能力上限，完整 S1 候选仍须覆盖所有现有合法创建。单一新 schema 的具体字段与解码分派
经 Astra 复核冻结后再实现，不增加旧文档兼容或允许不完整 Diff。

## 6. 阶段状态

| 阶段 | 状态 | 已完成／剩余 |
| --- | --- | --- |
| S0 | NATIVE BASELINE CAPTURED | Native 配方、原始结果及首红已冻结；GUI/Web 等未测轴如上单列，不称产品门通过 |
| S1 | READY FOR FIRST SLICE | 先 node_create；新增 Working 成员根、局部 delta 和完整局部 Diff 待实现 |
| S2 | NOT STARTED | 权威回显、可再编辑与真实输入验收 |
| S3 | NOT STARTED | 页格式、精确 Saved、消费者和恢复同片闭合 |
| S4 | NOT STARTED | 完整保留根、读者屏障和隔离安全回收 |
| S5 | NOT STARTED | 最终同候选性能、空间和可靠性门 |

S0 原始记录尚未构成 600/700 节点性能通过证据；新增拓扑、页格式和 GC 尚未实现。
