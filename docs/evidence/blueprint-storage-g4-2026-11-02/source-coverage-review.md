# G4 R7 来源覆盖闭口复核

结论：**上一轮 P2 在源码层闭合；本次五路径窄审未发现新增确定问题，可以继续独立 QA。** 未运行 Cargo、未改源码，不把新增测试源码当运行通过。

冻结基线：`g4-r7-candidate-manifest.json`，12,796 rows，digest `1540661dee73c926d997c5cb0ae79b3bcc11d91e3966725c2b16407728120f79`；patch SHA-256 `203bee363607cd287284ea4415d987ec70191ece1615aeb941752ba5d4b189d6`。已重算 rows digest / patch hash，声明变更文件哈希匹配，R6→R7 实际恰为五条 revision_changes。

以下路径相对冻结 `source/editor/blueprint/src/incremental_adapter/`。

- `node_delete.rs:1198` 在原输入 DTO/local 校验后、原 forward owning replan/exact serializer 前调用 `validate_delete_source_coverage`；guard 本身只借用 roots 与 incoming typed 行，不构造来源 DTO、候选或集合。缺失大 comment 在查找 incoming 行失败时即拒绝，不再进入原 source clone。
- `node_delete.rs:944–1180` 正向覆盖实际 NodeData/presentation、Pin adjacency 的 edge/route，以及 Comment/Group/GroupPin/EventEntry/Handler locator；真正删空 Group 扩实际 children 和 groupPin，全部当前 empty-groupPin 行也要在 paid before 中存在且内容相等。因此原来源计划所需的 owning 行已有 incoming 布局覆盖，或在分配前失败。
- 同一 guard 的 inverse 分支先拒绝当前仍 live 或仍有辅助引用的恢复 endpoint，核当前被替换行等于 incoming after；检查当前 empty 行，以及 incoming before 将删空 Group 的当前 children/groupPin。恢复后的来源由 incoming before 与已核当前行组成；未付费的当前行不能通过 final replan 才被发现。原有效当前图不变量仍承担“已缺失 endpoint 不存在合法现存 wire”等前提，未放宽它。
- typed 相等仅证明布局/内容覆盖，不替代 canonical 校验：原 forward exact comparison、输出不变量以及 `node_delete.rs:1558–1560` 的 inverse 输出校验/恢复后 replan exact 比较仍在。正负零的最终语义保持原 exact 路径。
- `node_budget/node_delete_budget.rs:981–1010,1048` 将 guard 的身份搜索、成员/正文比较及实际 lookup heights 计入独立 `source_guard_work`；`current_members.rs:663` 与 `node_indexes.rs:129` 提供真实来源树高。新增项只进入 work，不改变 stage/resident/native/codec 系数、candidate I/R/D 或一次 apply COW，不恢复 JSON 字段→locator 的旧膨胀。
- `node_delete_tests.rs:889` 保留了有意义的反例：1 MiB comment 从合法 delta 中漏掉，persisted/local validation 仍通过；要求 upper 零分配，guard 在原 32 KiB scratch 内拒绝，正式 transition 未克隆遗漏正文且 root 不变；另覆盖 inverse 当前额外 empty 行。原合法 inverse/cold、Pin/parent/peer/source 回归保留。

本签字只覆盖最后一项来源漏计及其修复，不改 R6 既有实测标签，不宣称 R7 negative/local/scale100 已通过，也不延伸到旧 Reference4 cold 或 joint 新格式恢复。由 QA 按冻结 R7 取得对应收据。
