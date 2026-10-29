# R4D 完整领域候选的 Effect 消费者审计

2026-10-29。绑定生产源码基线 `9ce1a26e`；后续 `af5ce0dd` 仅改证据文档。
本片按[待审实施计划](r4d-full-candidate-plan.md#2-可先独立完成的只读准备)做静态盘点，
不新增 `DomainFull`、版本、profile 或 writer。[具体提案](../architecture/r4d-bounded-full-candidates-proposal.md)
仍为 Proposed；用户对总体方向的批准不替代其中 G0 的具体持久格式决策。

## 1. 当前闭集与必须联合处理的消费者

[schema](../../project/src/reference_format/schema.rs) 当前 Effect 闭集为
`ResourceTopology / AssetPaths / Folders / Settings / Domain / SavedSelection` 六项，Role 共22项。
权限库的 Allow/Deny 与恢复传输中的其它 effect 枚举不是这个持久闭集。

| 层次 | 当前正式入口 | 新完整候选必须同包验证的内容 |
| --- | --- | --- |
| 准入与 producer | [reference_session](../../project/src/reference_session.rs)、[reference_lifecycle](../../project/src/reference_lifecycle.rs)、[runtime](../../project/src/reference_format/runtime.rs) | prepare/preview/accept 同候选；typed 准入错误不能被 Full fallback 吞掉；身份与 source 只分配、冻结一次 |
| 冷开与 WAL 重放 | [load](../../project/src/reference_format/load.rs) 的 entry/verify_frame/validate_stack_endpoints | 正文、完整原请求、双向 Diff、原 before/after 身份及历史端点重算；不能只加一个反序列化分支 |
| Undo/Redo 安装 | reference_session 的反向/正向准备、[change_set](../../project/src/change_set.rs) | 当前单一 ApplyDomainDelta 操作形状不能直接套 Full；端点缓存、资源 metadata 与授权需重新证明 |
| Save 与来源 proof | [reference_save](../../project/src/reference_save.rs)、[load_save](../../project/src/reference_format/load_save.rs)、[save_replay](../../project/src/reference_format/save_replay.rs) 的 interpret_effect / AssetPathsReplay::read_effect、[save_witness](../../project/src/reference_format/save_witness.rs) | 冻结 N、原 tail、M/K、直接 parent、精确 Saved 内容锚与完整历史原因；通用收集函数也要确认包含新用途 |
| 对象闭包与计费 | [history_ledger](../../project/src/reference_format/history_ledger.rs)、[closure](../../project/src/reference_format/closure.rs) 及 [declared](../../project/src/reference_format/declared.rs)::verify_payload | 新 Full Image/RawBody、原 request、source witness 和双 Diff 的真实边；强/浅/验证依赖各自用途不能遗漏 |
| 传输与能力 | 原 Project Command/Port、领域 descriptor、原结果消费与恢复入口 | 不另建 GUI/CLI writer；完整结果、迟到终态、原 CID 与 Unsupported 行为保持一致 |
| 机器登记 | 格式 baseline registry、P5 source/holder inventory 与各自 checker | 新 Effect/wire/profile 及受影响源码先审再登记；登记 PASS 不证明完整根覆盖或可删除 |

## 2. 提案必须显式补齐的检查点

1. `load::verify_frame` 末尾仍有只认 Domain 的路径，不能假定前面增加新分支便覆盖全部
   frame 校验；最新 Save proof 的调用链必须实际经过新分支验证。
2. `validate_stack_endpoints` 有自己的 Effect 闭集；Undo 与 Redo 两栈以及空栈边界都需覆盖，
   不能用当前头状态正确替代完整历史端点正确。
3. `state_with_prior` 对缺少 selected_settings 的旧形状存在 Effect 允许列表，新增 effect
   必须逐处明确其状态变化范围，
   不能放宽为任意 metadata 差异都允许。
4. reference_session 的 Domain Undo/Redo 依赖单个 `ApplyDomainDelta` 形状；完整候选需
   同一套正式安装语义与权限重算，不伪造 delta 或以裸正文替换绕过原 Command。
5. 新增 Full 分支必须复用现有 Image→RawBody 强边，并加入必填 source、双 Diff；
   不能因为没有 Delta 对象而漏记正文或 source 用途。原 source 和 latest proof 的必读材料
   必须纳入实际收费与校验；declared 的 typed decode 仅给对象自身字节信用。
6. `change_set::requirements_for_history`、端点缓存、引用/权限验证与反向安装同样是
   消费者；首 Full profile 不改 metadata，四类 with_* 缓存 helper 对它应保持拒绝。只让持久 schema
   编译通过会留下热接受正确而 Undo/冷恢复失败的缺口。

上述是实施覆盖要求，不是已执行的缺陷复现或全量语义证明。即使某通用收集函数不需要
新增 match 分支，也必须用新候选的实际对象与来源证明其行为，不能仅按函数名判断无影响。

## 3. 对实施与验收计划的修正

首个完整候选生产包应把 producer、全部冷恢复/历史端点、Save proof、实际对象闭包、
权限与机器登记作为一个可回退边界交付；不得先发布可写新 effect，再后补恢复消费者。
G0 后先固定 wire/ID/source/profile 和拒绝政策，再实施共享 Core 与 UI 首片。Scene、Prefab
与 fragment 仍按原依赖分片，不因完整 Full 通道存在而默认启用。

新增有意义的门应包括：当前 Full/Delta 混合历史的双栈端点、WAL 与两次真实 Checkpoint、
Save N/tail M/latest proof、坏 Full body/source/nonce/双 Diff/声明对象拒绝，以及 Undo/Redo
后继续写与新 Provider/新进程恢复。Native 真实文件与真实 Chrome IndexedDB 分别留证；
GUI/属性/渲染后置，Preview 不动。未受影响的已验分支按精确源码及断言范围继承。

审计原产物为 `/Volumes/App/codex/cell-r4d-effect-audit-20261029/` 的 report 与 source bindings，
保留文件摘要、符号/行范围及基线相等证明。静态搜索和逐处阅读不是 Rust 类型检查、
完整 transitive call graph 或实际运行；本片没有产品编译、测试、Native/IDB 或 GUI 通过声明。
P5 仍 BLOCKED、真实删除关闭，`normal_project_ready` 继续 false。
