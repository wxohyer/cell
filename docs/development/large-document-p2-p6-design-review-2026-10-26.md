# P2–P6 设计重审记录（2026-10-26）

状态：**只读审查已完成；用户于2026-10-26批准修订方案及作者 canonical 入库，恢复分阶段实施。**
以下内容保留审查当时事实。2026-10-27用户将UI属性行级更新移出本次、后续统一规划
界面刷新；原审查中的后续UI排程已被该范围调整替代，当前执行以实施计划为准。
本轮未改生产或测试源码，未运行 Cargo、应用、故障注入或数据清理。
文档检查不计为功能验收。用户后续明确把 P4/P5/P6 一并纳入，并授权调整设计与计划；
该审阅已完成，后续按批准计划执行，不追溯改写原审查或失败记录。

主要交付：[总体设计](../architecture/large-document-authoring-and-storage-design.md)、
[实施计划](large-document-authoring-implementation-plan.md)。此前各阶段提交与原失败记录保留，
[旧阶段记录](large-document-p2-p3-progress.md)不作为当前候选总体通过证明。

## 1. 本次审阅基线

| 位置 | 实际基线与用途 |
| --- | --- |
| Main：`/Volumes/App/worktrees/86d3/Cell` | HEAD `f49b5b3c`；新格式 Core 约 A15、Host R12，加 Catalog 测试；格式工具绑定 A15。不是最新私有实现 |
| private：`/Volumes/App/worktrees/large-document-p3-history/Cell` | HEAD `6febdfe4`；A18 Core、B13 Host/test 候选。B13 最后历史断言修改尚未执行 |
| 已提交基础 | P2 部分持久集合；P3 codecs、共享历史、前缀读取、对象传输与 producer-origin；Inspector 仅设计提交 |
| 未提交规模 | 审阅起点 Main 128 个变更文件/111 个 Rust（包含工具fixture）；private 94 个 Rust；private reference_format 约8811行（含测试） |
| 原始产物 | `/Volumes/App/codex/cell-large-document-p2-p3-20261025/`；本次冻结和独审在其 `p3-design-review-20261026/` |

源码 SHA 与 Git 状态在 `p3-design-review-20261026/baseline.json`。这不是两份作者权威，
但多份候选交错造成了额外验证和解释成本；后续按一个明确阶段候选收敛。

## 2. 已验证与仍阻塞

| 项目 | 当前准确结论 |
| --- | --- |
| A18 Native | feature all-targets通过；result budget实际1例、quota3、真实Catalog CAS2、正式fullpair1通过 |
| A18长链 | later checkpoint场景在cursor151→151被BudgetExceeded拒绝；还没到later CP及其cold causal断言；raw-512未运行 |
| B12 Host | Native App/CLI检查与22项recovery-host测试通过；实际App pointer→Save→Open到末端旧history断言失败 |
| B13测试修正 | 源码确认手动非空Save另增Checkpoint历史、作者cursor不前进；已分段修正期待，未执行 |
| Native/Web与GUI | 旧候选有Chrome正向链、Native并发等证据；不能算A18/B13同版本双端/真实GUI完成 |
| 格式门 | Main A15快照134 families/118 headers通过；不覆盖A18及未来wire修改 |
| Inspector | stable rows存在；定向字段投影和行级ACK未实现，不能宣称属性面板问题已修复 |
| P4/P5/P6 | 有可复用零件，尚无完整作者chunk、正式新容量、新图安全GC或最终联合交付证明 |

A16/A17/A18 的失败位置分别为9/131/151；每次实际charged均256、attempt含最后失败次。
A18阶段attempt为 Domain11、HistoryProjection17、HistoryLedger67、ResultIndex10、
StateIndex24、WalIndex128。它们是访问计数，不是CPU/毫秒/RSS；同逻辑场景的对象ID/树形
也会变化，失败位置后移不能单独作为配对性能提升结论。FactEncode为0次visit不表示零编码。

## 3. 源码发现与调整决定

| 发现与依据 | 调整建议 |
| --- | --- |
| `reference_format/runtime.rs::event_with_saved` 接受前完成历史投影、结果、各索引、StateRoot、WalFrame与配额 | 保小型语义事实/稳定Entry必要编码，试验把可派生CAS投影移原worker；接受前必须有可兑现预留，不先许诺再丢修改 |
| `reference_format/load.rs`逐WAL frame重新state；`load_save`再次验证frozen/proof状态 | 按确切ref及上下文共享解码/验证结果，增量验证变化路径；hash不是语义授权证明 |
| `flush.rs::freeze_flush`在pending_count0返回；维护阈值可能晚于接受预算失败 | 明确无需新编辑也能执行的checkpoint/维护，以及类型化背压/原plan恢复；不要求用户盲重试 |
| `schema.rs::SavedOwner/Image`与读取路径混合语义Image和当前表示 | Saved从AssetRevision确切不可变anchor读取；新作者canonical化已获本次批准，实现仍待分阶段验证 |
| `reference_session`noop为ResultOnly，仍生成结果/StateRoot/WAL | 作者无变化与CID事实持久成本分开，保幂等、不造全作者投影；独立结果流改wire不得夹入保wire首步 |
| `runtime::initialize`和load/witness有限owner/依赖，BP descriptor只nodes_move | 首片与normal-project能力分开；一般合法功能补齐属于P3接入，不推给P4新增容量 |
| `frontend/ui/inspector_rows`先fullfields、整presentation缓存再全行mutable | 复用keyed rows，先分类失效、按字段投影、同CID/Draft世代ACK；值未变不回写输入 |
| UI adapter没有新格式descriptor/canonical，width属于layout/StoredSlot | 最小正式UI能力为行级验收前置；BP X/Y不能替代用户UI需求 |
| 当前CAS/FullDelta、资源/发行chunk、zlib压缩 | 保留复用，但不视为作者正文语义页；P4另验局部读取/脏页保存 |
| `storage/web.rs`range先取整value；`task_host`Web spawn_local；Hybrid只Content镜像 | IDB独立page key优先；Worker按CPU门决定；OPFS/pack按测量后置 |
| `retention.rs`按blob字符串扫描且deletion_authorized=false | typed根/强浅弱规则前移；旧扫描只作诊断，新CAS实际删除须P5独立验收 |
| 格式checker锁住部分ObjectBatch字段、impl分区和模块顺序 | 短期守住已审边界；后续单独收敛到wire/schema/codec入口和受保护符号，保所有已复现负例，不自动刷新expected |

来源入口：
[Session接受](../../project/src/reference_session.rs)、
[引用Runtime](../../project/src/reference_format/runtime.rs)、
[flush](../../project/src/reference_format/flush.rs)、
[load](../../project/src/reference_format/load.rs)、
[保存](../../project/src/reference_save.rs)、
[UI行](https://github.com/wxohyer/cell/blob/b1dbf9daf83c2c3526e00915d18121408f352bf7/frontend/ui/src/inspector_rows.rs)、
[UI作者视图](../../frontend/ui/src/author_view.rs)、
[Storage](../../storage/README.md)、
[Retention](../../project/src/retention.rs)。细行号与私有快照SHA见本次各专项报告。

## 4. 推荐方案与备选

**推荐有限分层改造：**保留ProjectSession、OperationHistory/EntryArc、领域reducer、CAS、
唯一Head与原publication语义。先列出live/durable source依赖，保持当前wire做最小投影
延后试验，验证预算预留、原请求和Save N/tail M；不要同时更换整个日志模型。

**备选是有限event-patch wire：**仅当上述切分必须保留大量同步根投影、无法兑现准入上界
时再评估。它需要新的before/after/结果/冷重放证明，不能为了少几次访问直接删当前Save
proof、完整Diff或来源验证。是否采用须另有具体合同和成本证据，不能默认为本次已批准实现。

**不推荐继续逐个索引换结构或整体换存储引擎。**前者已把失败推迟却未闭合长期编辑，
后者丢弃现有正式事务/权限/恢复接缝并扩大消费者改造。QuotaSet等已验证结构可保留，
问题在全路径职责与上界，不需要为简洁而删除有效验证。

作者canonical策略值得采用，但必须承认现有API/资源包的Saved精确镜像合同。
按批准合同新作者落盘先canonical，所选revision仍指确切表示；外部源需要保留则独立保存。
二进制资源不变；浮点位、顺序、ID和显式缺省由领域规则决定，不做通用JSON清洗。

## 5. P4/P5/P6 调整的实际含义

- **P4**保留领域页/Catalog页/全消费者/正式容量，删除旧项目迁移和双格式握手。
  首个页版本可让Run/Publish/完整导出显式有界物化，Editor/查询必须局部读。
  未知根完整验证与可信根快开分开，reader-root生命周期随端口接线建立。
- **P5**不是从零：复用只读报告、受控旧GC测试和Storage删除原语。真正缺口是新CAS
  精确根/强浅弱依赖、读者lease、计划复核和未知删除结果。先typed dry-run，再lease，
  后逻辑quarantine/sweep。不得用全archive/parent保留掩盖无限增长，也不得删除仍必读证明。
- **P6**由贯穿式证据和最终同源联合验收组成。保真实窗口、Chrome、CLI、故障/冷开与GC
  后正确性；删除旧迁移/旧reader回退。性能用可比重复run和归因，不能为变快而降低正确性门。

这不是只把原P4/5/6换名称：迁移工作被删除，根/lease合同被前移，平台可选优化被后置，
正式容量和产品功能欠账被拆开，最终验收从“最后再测”改为持续建立证据。

## 6. 交付流程的纠偏

共享target曾让private测试列出零个新用例；当时未计通过，随后分workspace缓存并核对
实际新exe。今后不再交替复用目标目录。测试名/数量、源码和产物身份都属于验收输入。

当前fixture错误包括非法领域标识符与遗漏手动Save历史条目；修正均须有合同依据和原始
失败记录。它们不能解释成生产全部有问题，也不能把修后的SourceReady算运行通过。

一个候选闭合一个有限包；按依赖图阻断，不把所有测试串成一条永远跑不到末端的队列。
独立测试继续独立，已通过且未受变更影响的慢门不反复跑；最终产品候选仍完成必要联合门。
旧人日/日历估算含已取消的兼容工作，现不继续作为承诺。

## 7. 本次文档与证据

本次专项审查位于任务产物 `p3-design-review-20261026/`：

- `core-review.md`：Core、热/冷、Saved/canonical、no-op、P4/P5衔接。
- `host-inspector-review.md`：Command/Host/Inspector及UI前置。
- `p4-consumers-review.md`：领域chunk、10类消费者与平台边界。
- `delivery-review.md`：候选/缓存/格式门/验收组织。
- `p5-p6-review.md`：retention、lease、真实删除、联合验收。
- `baseline.json`及各source-bindings：本次读取基线与引用源。

运行事实来自已有 `private-core-r18-functional-r1/qa-result.json`、
`main-host-recovery-gate-r12-r1/qa-result.json`、`host-source-r13/source-ready-r13.json` 等，
没有在设计重审中继续运行或改写原日志。原设计/计划文档备份在本次 `before-docs/`。

用户已同意修订方案。执行第一步为R0批准合同与单一Main候选；随后按计划分阶段实现、测试、实际验收并独立提交。
