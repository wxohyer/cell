# ADR-0053：启用状态的局部语义变化与严格 Diff 格式

- 状态：Accepted
- 日期：2026-11-01
- 实施状态：代码检查点997e82cb及冻结候选小图Native验收已有证据；整体存储目标仍按实施记录推进。

## 背景

普通Blueprint修改enabled时，局部编辑器没有图中真实连接，但旧比较器在metadata变化
后输出完整`NodeUpdated`。Pin行因此漏掉`connected_to`，完整before不能匹配真实快照。
补回全部关系可修正语义，却会重复编码未变化的关系：700节点高连接度样本的配对Diff
估计约8MB，数百次启用操作仍可能产生GB级历史。该估计须由真实codec验证，不是性能结果。

本决策扩展[ADR-0021](0021-complete-semantic-diffs.md)的无损变化表达，保持
`NodeUpdated`完整行替换语义，遵守[输入与作者权威契约](../architecture/editor-interaction-command-contract.md)。

## 决策

新增`NodeEnabledChanged { target, before, after }`，完整目标Ref和两个bool均必填，
before与after必须不同。消费方在同一权威基线核对完整身份和原enabled值，只替换
`SemanticState.enabled`，保留其它state、metadata、属性与关系；不存在的目标、错原值
或未知变体不得静默忽略。它不是独立作者写入入口，领域修改仍由Project Command执行。

完整比较器借用比较metadata及property描述shape；除enabled外的metadata相同时，
输出新变体并继续正常属性值和关系Diff。其它metadata变化仍输出完整`NodeUpdated`。
不先克隆整行来删字段比较；相同关系集合不重复执行逐项contains查找。Blueprint局部
enabled路径无需复制未变化的outgoing关系，成本以实际节点及Pin变化为界。

`SemanticDiff`的Rust调用面保留`{ changes }`，序列化采用唯一当前嵌套格式：
必填`schema_id=cell.semantic_diff`、`schema_version=2`和`changes`。只接受对象与当前
明确字段，拒绝旧无头对象、旧版本、缺失/重复/未知字段；新变体的target使用局部严格
Ref decoder，不借此机械修改所有已有Ref DTO。空Diff字节数由实际Rust serializer
golden冻结，所有依赖该大小的费用公式同步校准。

SemanticSnapshot结构及当前schema1不变，Blueprint descriptor切为5；作者正文、
working及Project Reference不机械升版。所有嵌入SemanticDiff的原owning codec只接受
当前新格式，不保留双reader、迁移器或版本回退。旧候选QA项目保留原二进制及证据，
当前候选按相同配方重建，不改写用户旧项目。

## 实施边界与阶段

1. 先保留原connected Enabled首红与补完整关系的小图正确性证据。
2. 联合实现语义codec/比较器、Core native allocation visitor、Blueprint费用证明、
   UI visible-only producer、App Blueprint/UI镜像及完整目标分类；检查wildcard消费者，
   不能仅以穷尽match编译发现遗漏。共享协议与各调用方分别由唯一owner修改。
3. 同候选验证严格decode、独立完整投影正反应用、身份/前值/基线拒绝、既有Title/value/
   wire预算、100/600/700同闭包大小、正式Provider保存/新进程重开、实际GUI及共享wasm。
4. 代码、格式登记、文档和实际验收同片交付，再继续Pin身份、删除/Pin局部化、回显与
   页恢复。任何局部绿灯不关闭600/700长历史cold或整个存储方案。

## 后果与风险

公共Diff不再为一个bool重复保存未变的连接关系，原NodeDelta的64KiB/128KiB等限制
保持。新格式影响所有包含Diff的消费者和费用计数，必须联合切换；只改Blueprint或
让未知变体走默认忽略均不合规。新变体的before校验不替代外层Project/作者revision、
来源和权限检查。原正反Diff重建、cause绑定、hash及完整Saved/恢复验证继续生效。

## 替代方案

保留完整NodeUpdated并新增4MiB/8MiB Enabled receipt可容纳部分高出度样本，但仍重复
未变关系，不作为本目标的最终表示。提高原预算、截断关系、把NodeUpdated改为隐式
partial替换或伪造Pin属性，都不能同时满足效率、完整性和当前格式要求。
