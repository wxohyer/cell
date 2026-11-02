# G4 R5c 删除预算形状复核

**结论：允许按实际数据形状拆分预算窄修；未证明实际 forward 成本超限，也不保证修后一定过门。** 不改语义、fixture、64 MiB / 256 Mi work caps 或 Reference4 cold 策略；本次只读，无 Cargo/源码写入。

基线 `g4-r5c-candidate-manifest.json`：12,796 文件，digest `b037fbeae34c307794af73711cde32eecf5f54baf9a66328fbe8ffa35fe79d71`，声明变更文件当前哈希匹配。预算源 SHA-256 `446c71ce7d3aced5185b8bb466fd475357b4ba71de99cdce2d9f3991d5c3b8c0`。[100 节点矩阵](r5c-scale-100-before-budget-fix.json)：ordinary 两组完成；aux forward 预约 133,093,908 / 135,104,204 B、work 538,214,132 / 551,840,820；16-edge prepare 预约 98,793,720 / 99,420,074 B。aux **仅 prepare** 已测 total 272,865 / 325,242 B、peak 81,144 / 104,262 B；forward/reverse 及 600/700 未跑。upper 零分配，执行窗 full codec/clone 零。

## 证据与最小修法

以下文件均位于冻结 `source/editor/blueprint/src/incremental_adapter/`。

| 放大证据 | 通用 derived bound |
| --- | --- |
| `node_budget/node_delete_budget.rs:229–248,401–413`：所有 node refs 乘全局 max children，全部 aux 又乘最大 row。实际 `node_delete.rs:650–675` 只为真正删空的 Group 扩 children。 | prepare 借用 locator 按 Comment/Group/GroupPin/EventEntry/Handler **引用角色**枚举真实行，只有删空 Group 加真实 children，再加真实 empty groupPin 集合。每行用自己的 metrics/member/Pin 数；无节点名或 SDK 特判。 |
| `node_delete_budget.rs:1089–1090`：JSON `entries/list_elements` 都成为 locator_updates，geometry/普通字段被送进 COW。 | JSON 全结构继续支付 DTO/native/codec/compare；仅 members、groupPin `(node,pin)`、parent、entry、handler/event、wire endpoints 等实际引用字段贡献对应索引修改计数。 |
| `raw_node:716,776–848` 先计 live source 后再计 payload node/pins/COW；`transition:1075–1081` 又计 patch edges/routes。 | source inspection 与 incoming DTO 分开计；候选 mutation 只按一次真实 closure。forward 必须支付来源 replan；inverse 缺失行按 incoming 实际结构支付，不能因 cold after 不含行而免除。 |
| `current_members.rs:1017–1044` 把 rows 扇出所有 aux 根，metrics/empty 与 groupPin helper 重叠；`node_indexes.rs:218–245,380–400` 又把同 updates 套 node/pin/parent 全部及多操作，末 `combine:615–616` 乘 6。 | 分根 `U(root,insert,replace,remove)`：comment、group、groupPin、event、handler/count 各用真实次数；group/node 整批外根当前只写一次。真实 layout/growth upper 保留；outer key 空与否未知时保留该根分支上界，不对所有根同乘。 |

**不能把 unique mutation 理解为净差。** `ReverseReferences::replace_node_row:285` 在整行 before/after 不同时，确实全删旧 members、再加新 members；`replace_group_pin_row:146` 每个旧/新 Pin 实际修改 node 外/内与 pin 外/内四层。必须付这些真实动作。parent 仅变更时付旧移除/新添加；NodeIndexes reference-count、稳定身份、Parameter-role 与 cold/restore 维护独立保留。候选相同行只计一次 mutation，重复发现仍付遍历费用；可用借用 first-occurrence 重扫保持 upper 零分配，并计重扫工作，不能预约前调用 owning planner/建集合。raw 重复行可保守逐项计，正式校验仍拒绝；不信 `before_*` 或 payload 自报数字降费。

将 Shape 拆为固定数字组件：**输入解码比较、来源读取/plan、候选根修改、输出验证、Diff/codec**。调用次数依现源码：prepare 初次 plan + apply 内 forward replan + 一次 mutation + 验证 + 双向 Diff/序列化；forward replay 来源 replan + 一次 mutation + 验证；inverse 一次 restore + 验证 + 恢复后 replan。逐组件证明份数后替换全局倍数，不盲降 `×6/×12`；DTO clone、exact comparison、raw/source 两侧费用不能删。

parent/peer、合法空行、存活 Parameter 与恢复后来源规则保持。验证费用按真实行与输入增长上界计；`attachment_validation_upper:456` 从 `existing_field_paths_upper(0)/(12*256)` 反推树高还混入 Parameter COW bytes，应改用实际 lookup height 及恢复增长界，不能把字节当高度。inverse peer/parent/source 需含 incoming restored rows 与当前未改行，不能只看 cold after。

可增加仅测试使用的固定数字 component trace（DTO、source、各根 paths、validation、codec、调用次数），无需 profiling 框架。修后先复跑原 100 aux/16-edge，并核准入实际执行阶段的 allocation/collection edits、失败原子性和 cold inverse；再接原 600/700 门。以上是静态审查，未量化各项占比，不将 prepare 测量冒称 forward 实测。
