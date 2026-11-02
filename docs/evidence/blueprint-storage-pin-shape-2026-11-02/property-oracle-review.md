# Main property oracle 闭口复核

结论：源码复核通过；同意将两项旧全文 Diff 等同断言改为已批准 PinShape 稀疏协议的独立精确 oracle，无新增 P1/P2。此签字不是测试运行通过。

- 审查基线：Main HEAD `d909f3d7d805a12e00f925b8b5bc2a225bf1f4ab` 上的独占测试文件 `editor/blueprint/src/incremental_adapter/property_tests.rs`，SHA-256 `d82469da02a8c0238aa55e58b18f39a46f9b8fb1caab8e2801473acf3d89d576`；按本文件冻结，不要求并行工作树匹配旧整树 manifest。
- 旧红证据：`main-integration/qa/qualified-main-pin-property.stderr`（本机任务原始日志），SHA-256 `14a83f655724c090c029d58ade64902b2657229f300bf7e4d4ef61b46177d8d2`；已核两处失败分别为 FormatText arguments 与 Convert type 的完整 Diff 等同断言。逐项归因见 [property-oracle-cause.json](property-oracle-cause.json)：公共项分别 5 / 3，全量相同；旧 full 另有 attachment/graph 聚合记录，新结果按原协议提供 node/presentation 局部作者记录。
- oracle 从独立 before 与原 full reducer 的 after DTO 取得期望值；先核两个聚合记录的完整 target、before/after 文本且各恰一次，仅替换这两个精确项，其余 full 公共项全部保留。未调用 PinShape planner、delta 行或生产 Diff 生成器构造期望。
- 独立枚举所有 node、presentation 与 groupPins 的变化；节点数量/身份/顺序显式不变。完整 NodeData 文本包含属性、动态 Pin 定义和稳定 Pin ID；公共属性及 Pin 派生变化仍与 full Diff 全项精确比对。行比较使用 canonical JSON 文本，保留正负零差异。
- 双向 canonical change vector 比较保留全部 identity/value，并拒绝重复；缺项、额外项、foreignRef 或错误前后值均无法通过。随后直接将 actual 行回填独立 before/after DTO，按完整 Program canonical bytes 比较；未表示的顺序、wire、declaration、comment、route 或其它辅助状态变化也会失败。不是仅过滤全文字段后比较。
- 原全正文结果、Undo、cold history/continue 等硬断言保持；本次 helper 仅接入两项旧失败测试，不扩大生产解释器或加回全文记录，不改变已批准 Diff 策略。

限制：本次只读审查源码与旧红 artifact，未运行 Cargo、未修改测试/生产源码；新候选编译和两项及受影响回归运行结果由独立 QA 补交。拒绝能力为断言逻辑复核，未声称执行了额外变异测试。

本仓库归档仅规范化上述证据链接；原审查及日志仍在任务目录，源码 SHA 和审查结论未改。
