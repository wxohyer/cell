# 会话内增量作者正文

`memory-first-authoring` 为会话作者协议提供编译入口，不自动启用 App。
`blueprint_editor/memory-first-authoring` 转发同一 Project feature，并启用该 Adapter 的
真实 Session 回归。产品组合根仍须决定作者命令、保存、退出与恢复的统一路由。

## 权威与物化

`ProjectWorkingCopy.bytes` 使用 `ProjectDocumentBytes`：正文是不可变字节或由 Domain Adapter
创建的 typed 工作态。工作副本拥有该工作态；其缓存字节仅是当前作者正文的惰性投影，
不存在另一份 Editor 作者状态、历史或 Revision。Clone 共享同一正文与物化结果。
持久 Session 仍序列化原有字节数组；正式资源文件的 schema 不由这个容器改变。

Adapter 通过 `working_state_schema` / `open_working_state` 提供 typed 正文，再由
`ProjectDomainWorkingState` 准备、验证与执行可逆 delta。Project 不依赖具体 Blueprint crate。
已有节点与 Pin 的完整身份保持不变；局部更新采用固定深度持久树，复制最多 33 个小分支，
不复制整张图、整个 BlueprintDefinition 或整个项目。首次准备仍需读取、解码、完整校验和
测量编码预算；首次未发布修改保留一份已发布项目基线。

warm `accept_in_session`、其增量 Undo/Redo 和增量 recovery flush 均不进行全文编码、
解码、完整语义快照或项目状态 clone。完整作者读取、语义查询、保存、发布和结构性回退
需要字节时才物化，并共享缓存。保存仍执行正式提交校验、引用授权和跨资源关系校验。

历史中的 `SetWorkingCopy` 回放与工作副本反序列化可以合法地恢复字节正文。随后执行
`ApplyDomainDelta` 的 Undo/Redo 时，Project 从当前权威工作副本的同一字节正文冷打开
typed 工作态，核对 Adapter/schema/Domain、正文预算、领域关系、所读存储对象完整性和
引用身份与授权，再交给原 delta reducer 校验作者 metadata、完整目标身份和精确旧值。
冷打开不是重新执行作者命令，不新建历史或分配作者 ID；失败不推进 EditCursor、epoch
或历史，delta 拒绝时也保留原正文表示。缺失工作副本或不可用 codec 仍明确拒绝。
该边界对所有 typed 领域通用；同 schema 的 warm 增量 Undo/Redo 不额外打开或编码正文。

## 明确优化的范围

- Inline Blueprint Program 与 Blueprint Library 的既有节点 title、enabled 与普通标量 value。
- 普通 value 包括 Float、Integer、Text、Object、Boolean、Color、Vector、Duration。
- 单节点 move 与原子 `nodes_move` 批次只更新 `GraphData.presentation.nodes`，保留真实 size；默认 presentation 缺失
  时首次 move 显式创建记录，Undo 恢复记录缺失。
- 每个直接 delta 不超过 64 KiB；两个方向的语义 Diff 合计不超过 128 KiB。
  过大的节点或回执使用现有完整 Adapter 路径。
- `nodes_move` 最多 4096 个完整唯一引用，delta 最多 4 MiB、双向 Diff 最多 8 MiB；
  迟到坏节点/位置不安装部分结果，整批只推进一次 EditSeq/Undo。
- `interface_set` 名称与 `variable_set` 名称/同类型普通标量 default 使用成员 delta。
  完整不变的 kind、purity、visibility、ports 和关联引用保留快路径，声明表按 COW 更新。
- `blueprint.property_set` 的 `blueprint.library_input`、`blueprint.library_parameter` 与
  `blueprint.library_context` 已接入保留完整 LibraryCall 节点属性的有界 delta；所属定义与宿主
  校验实际字段、类型和 context target。相同 override/context 可以通过领域严格证明返回 no-op。
- `blueprint.library_error_mode` 使用完整节点及 presentation 前后像的有界 delta，保留或新增
  错误/Flow Pin 的真实身份；所属声明与现存连接不满足条件、节点或 Diff 超预算时仍回退。
  相同模式走同一领域校验后的 verified no-op，不新增历史、恢复帧或作者游标。

除上述 LibraryCall 错误模式的特定 delta 外，动态 Pin/签名、Format Text 参数数、Print String 设置、结构性声明修改、Shared 源、增删节点、
连线等操作保留受控物化回退，不能宣称它们已增量优化。
`blueprint.organize` 的 AutoArrange／Align／Distribute 在没有折叠组且纯 reducer 证明只有节点位置变化时，
复用已有 `nodes_move` 增量协议；注释、分组、路由等其它组织变化继续完整回退。
当前 `prepare_organization` 在产出 move delta 前仍克隆、覆盖并扫描当前图，不能由 delta 回执
推导其准备成本已经只与实际移动节点数成正比。
含 Plot 绑定的 UI 宿主只允许这类 presentation move，标量、接口或默认值修改仍完整回退。
回退仍使用同一 WorkingCopy、Project History 和会话接受协议。

逐操作、generic 属性字段族、正式 Adapter schema 集合与格式消费者边界见
[大文档 P0 清单](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p0-inventory.md)。清单记录源码适用性，
不替代对应阶段的 Native/Web、GUI 或性能验收。

局部 Diff 包含节点及 Pin 的有界投影变化，并通过节点完整 SemanticRef 携带实际持久字段
`behavior.node_title`、`behavior.node_enabled`、`behavior.node_property` 或
`behavior.node_presentation` 的 before/after JSON 记录。增量回执不再携带冗余全文
`behavior.graph_record` 或 `behavior.attachment_record`；消费者必须理解上述实际字段记录，
或在需要完整投影时通过正式作者读取重新生成。

成员字段为 `behavior.interface_name`、`behavior.variable_name`、`behavior.variable_default`，
目标为完整 member Ref；before/after 是对应字段的 JSON 字符串。
`project_working_definition` / `project_working_definition_for` 与 `project_working_graph` 提供
只读当前 typed lease，不编码正文。节点、坐标与声明切片从当前 sparse/COW 状态读取。
`EmbeddedBlueprintHost` 与 `open_embedded_blueprint_working_state` 接受经宿主冷边界完整验证的
Inline 定义、精确 slot/location、绑定和引用；宿主提供纯 typed action/delta 检查与物化时重建。
Generic wrapper 不能替代 UI/Scene/Prefab owning Adapter 接线及真实计数验收。

## 接受、发布与恢复

`AcceptedInSession` 只推进 EditCursor 与作者工作态，不能当作 durable `Applied`。
增量 delta 进入现有 `OperationHistory<ProjectChangeSet>`，两个方向都复核作者 metadata、
完整目标身份、精确旧值、权限、引用类型和 pinned revision 归属；失败不安装新正文。
Diff 与 delta 均计入历史预算。

增量 recovery frame 保存同一领域中立 delta 及方向，保持原有 Head、项目、会话、命令 ID、
连续序列、帧 CRC 与整体预算边界。恢复初始化该领域工作态后通过同一 delta reducer 重放，
只在完整候选通过领域关系验证并复核 Head 后安装。未知 schema、未注册 Adapter、错误
目标/旧值、权限撤销或损坏帧不能安装部分结果。完整字节回退仍使用原有 byte patch。

首帧记录原 Undo/Redo seed，每帧记录 Execute 或原 ChangeSet ID 的 Undo/Redo 方向。
恢复校验种子前像、真实逐条操作、方向和预算，再安装原始栈，不制造单条快照 Undo。
Save/资源历史按真实 Catalog/工作副本操作恢复，保留已发布不可变版本。
分段位于 `.cell/recovery/<EditSessionId>/<base-Head-hash>/`，旧/新 Head 使用独立 epoch。

存在未发布编辑时，普通 durable execute / prepare / apply_prepared 拒绝发布。
它们不因无关 UI、Scene 或资源操作而静默发布 Blueprint 工作副本。
组合根若要允许同时编辑 UI/Scene，应把领域作者命令同样交给 `accept_in_session`，
其 Adapter 可使用字节回退。结构性 durable 命令须在显式 Save All 成功之后继续。

`save_all_in_session` 检查冻结的 published revision 和 EditCursor，在完整验证后一次发布。
失败保留正文、游标和历史；未知发布结果保留恢复门禁。退出不能把排队的 recovery flush
或发起的保存当作完成，须等待成功回执并处理失败。会话 Undo/Redo 保留 Save/资源历史合同。
`RecoveryRestoreReport` 返回 saved/recovery-synced 前缀；
`SessionAutosaveScheduler::from_restored` 不把未保存恢复游标误当成 clean。

## 回归入口

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-refactor/target \
cargo test --locked -p cell_project -p blueprint_editor \
  --features blueprint_editor/memory-first-authoring --all-targets

CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-refactor/target \
cargo check --locked -p cell_project -p blueprint_editor \
  --features blueprint_editor/memory-first-authoring --target wasm32-unknown-unknown
```

测试覆盖实际会话上的 2048 节点 warm 修改、移动、Undo/Redo、recovery flush、保存失败、
保存重开、精确身份和旧值保护。App 的真实运行与 GUI/Web 验收由组合根集成另行完成。

### 增量适用性与完整回退

`ProjectDomainAdapter::supports_incremental_action` 是不分配身份、不改状态的适用性检查，
默认保持原有适配器行为。Project 在验证编辑权限之后、cold opener 或 warm 旧引用检查
之前询问它；false 直接走既有完整 byte Adapter。它不接受 Command、不授予来源或权限，
完整候选仍走原始 revision、来源读取和关系校验。这样不适用增量的组合修复动作不会先被
它要替换的旧缓存关系阻断。领域决定其增量范围，Project 不识别具体 UI 操作名。
