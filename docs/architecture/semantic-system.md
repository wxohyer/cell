# Cell 语义系统

Cell 语义系统让人类界面、自动化测试和大模型在不依赖内部字段或屏幕坐标的情况下，读取
系统当前含义并执行受约束操作。对应决策见
[ADR-0015](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0015-cell-semantic-system.md)。

## 核心原则

1. 领域模型拥有真实语义，公共协议不复制领域业务规则。
2. 视觉、文本、无障碍树和 Agent JSON 是语义投影，不是第二份业务状态。
3. 查询返回当前状态和当前可用 Affordance；修改使用类型化 Action。
4. Action 先验证，再在正确的权限、Revision 和事务边界内应用。
5. 稳定 key 和 ID 用于调用；显示文字、翻译、顺序和坐标只用于表现。

## 公共语义构成

| 构成 | 说明 |
| --- | --- |
| SemanticRef | 持久 ID、Session 运行时引用或迁移路径 |
| SemanticName | `blueprint.flow.branch` 等受验证的命名空间名称 |
| SemanticValue | 可确定性序列化的类型化值 |
| SemanticNode | kind、名称、状态、属性、关系、来源和 Affordance |
| ActionDescriptor | 参数 schema、前置条件、权限、风险和可逆性 |
| ActionRequest | 目标、操作、参数、expected revision 和 dry-run |
| SemanticDiff | 创建、删除、属性与关系变化 |
| Diagnostic | 稳定原因码、说明、相关对象和修复 Action |
| SemanticSnapshot | schema version、scope、revision 和确定性节点集合 |

## 领域适配

### Blueprint

Blueprint 继续拥有运行图和执行语义，Editor 继续拥有可视图与交互状态。节点定义 Registry
集中提供稳定 kind、面向人的意图、分类、Pin、属性和 Action schema；Editor 适配器把当前
图投影为语义节点，再沿现有 `compile_runtime_graph` 边界生成运行图。

面向初学者的默认分类使用“当……发生、获取、判断、计算、修改、等待、显示”等意图，
专业节点名和精确类型在高级视图显示。Pin 除类型外还应表达必需性、默认值、单位、允许
来源、转换规则和推荐目标。

### EUI

EUI 现有 `WidgetSemantics` 负责无障碍快照，`WidgetDescriptor` 负责声明式构建 schema，
`UiAction` 负责应用输出。后续适配器在同一 retained state 上补充当前值、约束和可执行
Affordance；纯布局与装饰节点可以从机器语义树折叠，Dialog、Navigation、Toolbar 和输入
控件等语义区域保留。

### 程序语言（设计方向，尚未作为当前领域实现）

程序语言按 lossless CST、结构 AST、完成名称/类型/Effect 分析的 HIR 和可执行 Program IR
分层。结构化编辑使用 Symbol 或 Syntax Node 引用，重新解析和类型检查成功后才提交。CST
保存格式和注释，SourceMap 保存源码、HIR、IR 与 Blueprint 节点/Pin 的来源关系。

Blueprint-native、Code-native 和受限 dual-mode 文档分别保留自己的权威来源。只有明确的
结构化子集承诺图与代码往返；共同 IR 的执行等价不代表表现信息无损。

## 人类与大模型入口

普通用户界面强调识别而不是记忆：自然语言节点名、合理默认值、合法目标高亮、即时预览、
渐进式高级参数、可解释错误和一键修复。系统目标是让首次用户无需手册完成典型任务，而不
虚构“任何复杂系统完全零学习”的保证。

大模型调用遵循：

```text
query_domain -> schema/affordances -> prepare_command -> review(preview) -> apply_prepared -> diff/undo
```

项目入口的当前契约见[领域发现与准备命令](project-domain-discovery.md)。低层 Provider 自身不授权。
项目快照在权限检查后生成；非法或过期请求零副作用。Trace 保存 observation、选择的 Action、
验证、Diff、结果和恢复步骤，用于回放、固定任务评测和审计。

## 模块边界

- `cell_semantics`：纯协议和 Provider trait，不执行领域操作；
- `blueprint`、`eui`、未来 `cell_language`：拥有领域定义和语义适配；
- `blueprint_editor`：拥有 Blueprint 可视编辑与结构修改；
- `cell_permission`：判定能力，不理解领域节点结构；
- `db`：保存文档 Revision、事务和历史，不执行领域规则；
- `cell_core::control`：系统设置和命令，不替代文档语义 Action；
- `app/*`：装配 Provider、授权、事务、Agent 和 UI。

## 验证

- 公共 schema 的 JSON 往返、确定性排序、版本拒绝和非法名称测试；
- 每个领域的 snapshot golden test 和 Action dry-run/零副作用测试；
- Blueprint Registry、节点库、Inspector、编译器和 Agent schema 一致性测试；
- EUI 固定任务优先通过 Role、stable key 和 Action 完成，不使用坐标；
- AST/HIR/IR 来源映射、类型错误和结构化重写测试；
- 权限拒绝、Revision 冲突、Undo、重放和敏感字段过滤测试；
- 大树使用子树查询、分页和增量 Diff 的性能基线。
