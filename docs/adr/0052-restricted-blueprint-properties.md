# ADR-0052：普通独立蓝图受限属性的历史分支方案

> 集成说明：本记录来自 WIP 分支原 ADR-0048，为避免与主线同号决策冲突重新编号。
> 当前普通节点属性以 [ADR-0048](0048-blueprint-node-properties.md) 的第四版为准；
> 本文保留原阶段范围和证据，不将主线能力收窄到旧四标量 profile。

- 状态：Superseded（主线属性范围见 [ADR-0048](0048-blueprint-node-properties.md)）；用户于 2026-10-29 授权旧分支的 R4D-P1，实施、动态验收和提交分别登记。
- 起始基线：`07b90056`，分支 `codex/large-document-p1`。
- 范围：默认 Reference 项目的普通独立 Inline Blueprint Program，仅 title、enabled 和四种标量节点 value。
- 当前动态门：限定领域、Native/Web公共链及实际CLI验收已通过；候选、收据与限制见[交付记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-restricted-properties.md)。

## 决策

复用正式 `blueprint.property_set`、Project Command、原 NodeDelta、完整语义 Diff 和唯一
ProjectSession 的历史／保存／恢复链。GUI、CLI、Agent 构造相同业务请求；本片先接无窗口
producer，不以旧 Inspector 或 DTO 可识别性证明新项目已支持全部属性。
遵守[输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)。

属性准入分两层：persistence descriptor 登记 operation，`supports_incremental_action` 继续核
实际 property name 和 SemanticValue 类型；resident reducer 再以完整 owning Ref、原作者
revision、目标节点模板与现有 NodeProperty 核具体能力。operation 出现在 descriptor 不是通配授权。

| property name | 节点／字段要求 | 请求值 |
| --- | --- | --- |
| `blueprint.title` | 沿原 NodeDelta 目标范围与标题规则 | `SemanticValue::Text` |
| `blueprint.enabled` | 沿原范围；函数图 required_enabled 的 FunctionEntry／Return 不允许禁用 | `SemanticValue::Bool` |
| `blueprint.value` | `NodeTemplate::Float` ＋ `NodeProperty::Float` | `SemanticValue::Number` |
| `blueprint.value` | `NodeTemplate::Integer` ＋ `NodeProperty::Integer` | `SemanticValue::Integer` |
| `blueprint.value` | `NodeTemplate::Boolean` ＋ `NodeProperty::Boolean` | `SemanticValue::Bool` |
| `blueprint.value` | `NodeTemplate::Text` ＋ `NodeProperty::Text` | `SemanticValue::Text` |

value 必须同时满足三元组，不按可共用的字段形状或泛称 scalar 放行。String／Name 即使
底层使用 Text 也不在首片，Object／Color／Vector／Duration、Library 输入／参数／上下文、
声明与其它复合值不开放。Library／Shared、UI／Scene／Prefab 内嵌作者不因本片扩权；
其既有 Adapter 能力仍按各自合同，不由本片重定义。

## 无变化、浮点与版本

同值也经过完整身份、类型、权限、原 revision、范围、required_enabled 和预算校验。
以精确 JSON 前后像比较，而不是浮点 PartialEq 或仅凭空 Diff 判定相同；不归一负零，
`+0.0 → -0.0` 是作者变化，应有完整正反 Diff、历史和保存重开语义。

仅受支持的普通 Program 同值请求可生成临时 `property_noop`，封存原 revision、完整原
request 和原 NodeDelta，并要求正反 Diff 均空，整个 proof 不超过 64 KiB。接受前重新走
同一有界 reducer，精确比较重算 proof，不能从请求形状、旧缓存或任意空 Diff 直接推导 no-op。

验证成功只走原 ResultOnly：不推进作者 cursor、文档 revision 或 Undo／Redo，不生成空
Domain effect。CID／binding／结果事实仍沿原有界结果协议保留；“零作者变化”不等于零持久
成本或无配额。`property_noop` 是临时证明，persistent validator 与 transition 均拒绝。
原持久 NodeDelta schema／wire 不变，不新增格式 family、作者版本或保存权威。

已达到最大作者 revision 的合法精确同值仍能核验；真实变化必须 `checked_add`，溢出拒绝，
不以空 Diff 或溢出后的值绕过版本规则。

## Core 接入、预算与能力展示

Core command preview 沿相同 `supports_incremental_action` 准入，先经原来源重算
`verified_noop_action`；只有真实变化才校验持久 delta 并 transition。临时 proof 不送入
持久 decoder；其它修改仍保留完整校验。本决策中的 preview 是 Command 的准备／变化查询，
不恢复 PreviewDocumentSync 或 GPU／界面预览优化。

保留 32 MiB 正文及原项目 owner／身份／quota。属性快路仍受 64 KiB NodeDelta／proof、
128 KiB 正反 Diff 合计和 touched-node／文本等原预算约束；descriptor 的 4 MiB delta、
8 MiB paired Diff 是现有领域总体上界，不放宽属性快路。大 touched-node 或不支持请求明确
不具备本 producer，不能偷偷走完整正文旁路。

有效能力沿现有 limitations 字符串注明 title Text／enabled Bool、四种 value 三元组和请求／
节点准入要求，不新增 capability wire；`normal_project_ready=false` 和两 owner 等原 profile
不变。调用者必须保留完整 Asset／Definition／Graph／Node Ref 和 expected_revision，
不能用展示字段可见或 operation 被列出代替当前授权与执行准入。

## 验证要求与后续

独立 oracle 对每个允许字段比较完整 reducer、正反 Diff、精确作者结果、重复准备和 Undo。
覆盖请求类型与模板错配、完整 Ref／旧 revision／权限／required_enabled、同值 proof 篡改和
不可持久化、最大 revision、负零及预算原子拒绝。Native 真实文件和真实 Chrome IndexedDB
公有链分别验证正式普通创建、全部允许属性、同值 ResultOnly、Save／UndoSave／Redo、
关闭重开和继续编辑；实际 CLI 原命令链单列，不以公有 Session 测试替代。

本 ADR 记录批准的长期边界，不声明上述动态门通过。GUI 属性面板、视觉、渲染及其它领域
后置；R4E 多 owner／依赖、R4F 其它接入、P4 容量和 P5 删除不随本片开放。状态见
[历史能力矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md#历史记录r4d-p1-受限属性分支)。
