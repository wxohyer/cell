# 蓝图断点调试设计方案

> 后续状态：用户已批准 2026-10-11 的扩展方案，实施进度见
> [蓝图调试与 VM 改进记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)。
> 下文保留为旧提案；其中 SourceLocation 自带冻结版本、命中相位与逐实例安装的描述
> 不作为当前协议依据，新的精确版本和原子校验以源码及实施记录为准。

> 状态：2026-10-07 提案，未经批准。核对基线：`main@dac12938`，工作区干净；
> `cargo test --locked -p blueprint -p blueprint_definition -p blueprint_editor -p blueprint_editor_frontend` 全部通过。
> 本文只描述当前缺口与拟议方案；现有 API 以源码为准，历史阶段文档不构成当前行为。

## 1. 目标与范围

让作者在蓝图画布上直接设置、查看、管理断点，运行命中后在画布上定位到真实节点，
并能暂停、单步、查看变量。覆盖独立 Blueprint 与内嵌行为（UI/Scene/Prefab 主行为）。

不在本轮范围：条件断点与命中计数、数据观测点（watch）、跨运行持久化的正式格式、
多人协作场景。调试不引入第二执行器，不把断点写入作品文档。

## 2. 当前事实

| 层 | 已有能力 | 证据 |
| --- | --- | --- |
| `blueprint`（VM） | 非阻塞调试协议完整：`DebugPolicy{breakpoints, stop_on_entry}`、`debug_request_pause/debug_resume(generation)/debug_snapshot(limits)`；`DebugPhase`（BeforeNode/BeforeEffect/AfterEffect/CallReturn/AwaitInstall）；`DebugSourceKind` 区分作者节点与合成节点；sealed `DebugInstallIdentity` 安装协议 | [debug.rs](../../blueprint/src/debug.rs)、[invocation.rs](../../blueprint/src/invocation.rs) |
| `runtime`（RunSession） | Stop-world 调试：`set_debug_policy`（按实例、校验冻结来源闭包、每实例 1024 / 每运行 4096 断点预算、运行中可更新并传播到该实例全部任务）；`debug_pause/debug_control/debug_advance`；`debug_frames/debug_variables`（分页、限额）；sealed `DebugInstallPermit`；`debug_targets` 目录 | [runtime/src/debug.rs](../../runtime/src/debug.rs) |
| `app/cell_editor` | 调试面板已接线：启动调试（`debug_on_start`）、选择调用、暂停/继续/单步；`ToggleBreakpoint` 只能在**已暂停**时切换当前游标节点；每次调试访问经 `authorize_debug_access` 重新授权（principal + 冻结来源闭包 + 宿主代际） | [ui/debugger.rs](../../app/cell_editor/src/ui/debugger.rs)、[ui/debugger_host.rs](../../app/cell_editor/src/ui/debugger_host.rs) |
| `frontend/blueprint` | retained `DebuggerView` 面板（目标选择、控制按钮、变量文本、值脱敏）；画布无断点交互与绘制 | [frontend/blueprint/src/debugger.rs](../../frontend/blueprint/src/debugger.rs) |

**缺口**：

1. 画布上无法设/删断点——目前只能暂停后在调试面板对当前游标切换；
2. 画布无断点徽标、无命中节点高亮、无"跳到命中节点"导航；
3. 无断点列表管理（逐个删除、全部清除、未绑定呈现）；
4. 断点生命周期未定义：仅存于 RunSession 策略，运行停止即丢失；作者编辑后的陈旧断点无处理规则；
5. 多实例语义未呈现：策略按 `InstanceHandle`，共享 Library 的多个实例需明确作用域。

## 3. 核心决策

### 3.1 断点不是作品状态

断点不经过 Project Command，不产生 dirty、Revision 或 Undo。断点是调试会话状态，
权威保存在 RunSession 的实例策略中（现有 `set_debug_policy` 即唯一写入口）。
跨运行保留（M3）按用户本地状态处理，与画布 pan/zoom 偏好同级，用
`BlueprintEditContext::view_key()` 作键，不进作品文档。

### 3.2 断点身份与粒度

断点 = 节点级 `SourceLocation { owner, graph, node: Some(AuthorNodeId), pin: None, port: None }`。
命中相位为 BeforeNode / BeforeEffect。合成节点（`DebugSourceKind::GeneratedDefault` /
`ImportedProjection`）不可断——`debug_checkpoint` 已对非 Authored 来源短路，UI 同样不提供
断点入口。数据节点在输入齐备、即将求值时同样产生 BeforeNode 检查点，可以命中；
v1 允许对所有作者节点设断点，但列表中标注节点类别（数据/执行）。

`owner` 必须是运行实例实际冻结的代码来源（`FrozenResourceRef`，精确 revision 或作者
fingerprint）。运行中编辑作者图后，旧断点相对冻结代码仍有效、相对当前作者镜像可能
已失效（见 3.4）。

### 3.3 作用域：应用到该资源当前运行的全部实例

画布断点意图携带完整 `BlueprintEditContext`（project/asset/GraphTarget）与 AuthorNodeId。
宿主把其解析为"该代码来源在当前运行中的全部存活实例"，逐实例调用
`set_debug_policy`（与 `debug_on_start` 的现有做法一致）。共享 Library 被多处实例化时
一次设置全生效；调试面板的目标选择器继续提供单实例精调。v1 不做"仅指定实例"的
画布交互。

### 3.4 陈旧与未绑定断点

- 设置时：Host 校验当前作者快照中存在该节点且节点未被禁用；不存在则拒绝。
- 作者删除节点后：断点在运行策略中相对冻结代码仍有效（冻结代码不变）；对当前
  作者镜像变为"未绑定"，画布不绘制，调试面板列表中标灰显示"未绑定"，保留待作者
  决定是否删除，不静默清理。
- 运行重启（重新冻结）后：按节点 AuthorNodeId 重绑定；身份不再存在的转入未绑定。
- 命中高亮映射回画布时按 `SourceLocation.owner` 的 fingerprint/revision 与当前作者
  镜像比对，不一致时只列在调试面板、不做画布导航。

### 3.5 命中联动

RunSession 进入 `RunState::Paused` 且选中调用存在稳定暂停租约时，宿主把
`DebugTarget.cursor.source`（节点级来源）与命中原因作为只读投影推给 BlueprintViews；
画布高亮对应节点并提供"定位到命中节点"导航。前端不读取运行状态、不持有第二执行器，
迟到的投影按 `pause_generation` 与宿主代际退休。用户 Continue 或运行终止后高亮清除。

## 4. 交互与数据流

```
画布节点断点区点击
  → frontend 产出 BreakpointToggleRequest { context, node }      （设备无关意图，同 EventOnceRequest 模式）
  → Host（CellEditor）authorize_debug_access(Control)
       + 校验当前作者快照含该节点、节点为 Authored
       + 解析该代码来源在当前运行中的实例集合
  → 逐实例 set_debug_policy（追加/移除节点级 SourceLocation）
  → 回执：更新后的断点集合只读投影回画布与调试面板
```

- 无运行时：断点先记入"待生效断点"用户状态（见 3.1），启动运行时由宿主随
  `debug_on_start`/实例创建逐实例安装；安装失败的标为未绑定。
- 预算：沿用每实例 1024 / 每运行 4096；超限设置被拒绝并在列表呈现原因。
- 调试中的写冲突：`set_debug_policy` 在 pending install 时返回 NotReady；UI 显示
  "等待当前效果的确切安装结果"，不重试不排队。

## 5. 前端呈现

- 画布：节点标题栏左侧断点徽标（点击切换）；命中节点外框高亮 + 相位指示
  （BeforeNode/AfterEffect 图标差异）。绘制走现有 paint 缓存键扩展，
  断点集合变化仅使对应节点重绘。
- 调试面板（现有 DebuggerView 扩展，不新增窗口）：断点列表区（来源图/节点名、
  类别、绑定状态），支持删除单个、清除全部；变量区沿用分页与脱敏。
- 全部文本与选择项走 retained 控件与租约，运行/作者版本变化退休旧来源。

## 6. 阶段划分

每阶段一个可解释、可回退的中文提交；GUI 与无窗口路径共用 Host 校验函数。

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| M1 画布设置与可视化 | `BreakpointToggleRequest` 意图、Host 校验与逐实例安装、徽标绘制、策略只读投影 | 点击设置/取消；运行中设置即时生效；预算与 NotReady 拒绝可见 |
| M2 命中联动与列表管理 | 暂停命中高亮、定位导航、调试面板断点列表（删单个/清空/未绑定标灰） | 命中后画布定位到真实节点；Continue 后高亮清除；未绑定呈现正确 |
| M3 生命周期 | 无运行时的待生效断点、跨运行重绑定、本地用户状态保留（view_key，有界） | 保存/重开作品不含断点；运行重启后断点按 AuthorNodeId 重绑定 |
| M4 增强（可选，另行批准） | 条件断点、命中计数、数据观测点 | 另行设计 |

## 7. 验证

- `blueprint` / `runtime`：协议层已有回归；新增只限策略校验分支，沿用
  `cargo test --locked -p blueprint -p cell_runtime` 与 wasm 检查。
- `frontend/blueprint`：意图产出、投影退休、绘制缓存键的包内测试。
- `app/cell_editor`：GUI 验收（设置→运行→命中→定位→继续）与无窗口等价调用
  同一 Host 校验函数；验证断点不产生项目 dirty/Revision/Undo。
- 回归重点：保存/重开不含断点；运行中增删的传播；作者删除节点后的未绑定语义；
  pending install 期间的拒绝路径；共享 Library 多实例同时命中。

## 8. 风险与限制

- **Stop-world 语义**：暂停是整个 Run 的；调试单个实例时其他 Owner 同步段同样冻结。
  这是当前运行时的既定行为，UI 需明示"调试会暂停整个运行"。
- **冻结代码与作者镜像分叉**：运行中编辑后，断点对冻结代码仍有效但对画布可能
  未绑定；3.4 的呈现规则是唯一的语义来源，不做自动迁移。
- **共享实例爆炸**：大量实例共享代码时逐实例设置策略的成本与 4096 总量预算相互
  约束；超限时拒绝而不是部分生效。
