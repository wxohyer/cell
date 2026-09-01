# 项目会话与 Explorer 实施计划

> 状态：M0–M8 已执行完成。架构和 UI 方向已于 2026-08-31 批准，见
> [ADR-0017](../adr/0017-project-session-single-explorer.md)。M0、M1、M2、M3A、M3B、M3C、
> M4A、M4B、M4C、M5、M6U、M6S-0、M6S、M7 和 M8 已完成。

## 目标

按可独立测试和回退的顺序实现：

1. UI 无关的项目会话契约；
2. MetadataOnly 打开、单一会话和单写者；
3. 共享 ProjectExplorer 只读组件；
4. 资源事务、ProjectDiff 和一个项目级 Undo/Redo；
5. Blueprint、UI、Scene 依次接入；
6. 合并为一个项目工作台和一个 Explorer；
7. 最后加入恢复、外部变化、拖放与导入。

权威架构见[项目会话、单一 Explorer 与统一事务系统](../architecture/project-session-explorer.md)，
权威交互见[Project Explorer 产品规范](../product/ui/project-explorer.md)。本文不复制全部设计理由。

## 执行原则

- 每个任务完成后依次：格式检查、自动化测试、跨平台检查、实际运行、视觉/交互检查、提交；
- 一次提交只改变一个可解释边界；
- 三个 Arena Workbench 继续独立布局，不引入共享 Scaffold；
- 新旧写路径不能同时成为权威；双轨期只允许测试比较；
- 失败、权限拒绝、dry-run 和 Revision 冲突必须零副作用；
- 没有完成当前 Stop Gate 不进入下一任务；
- 不以“后续会修”绕过原子性、身份或 Undo 测试；
- 不在本计划中顺手清理无关警告、格式或旧模块；
- GUI 验收分别报告编译、自动化、启动和真实视觉证据。

## 分支、工作区和提交策略

开始 M1 前：

```bash
git status --short --branch
git switch -c codex/project-session-explorer
```

如果当前位于 detached worktree，先创建分支再提交。现有用户改动必须保留；与任务无关的 dirty
文件不纳入提交。

建议提交序列：

```text
docs: accept project session and explorer architecture
feat(project): add project session contracts
feat(project): open metadata-only project sessions
feat(project): enforce single-writer project leases
feat(eui): extend tree view for explorer presentation
feat(explorer): add read-only project explorer component
feat(workbench): mount explorer in the three editor apps
feat(project): add reversible resource transactions
feat(explorer): connect resource actions and project history
feat(blueprint): route edits through project session
feat(ui): route edits through project session
feat(scene): route edits through project session
feat(app): compose the unified cell editor workbench
feat(project): add recovery and external-change handling
```

实际提交可因独立风险进一步拆分，不能为了匹配列表而合并不相关代码。

## 前置清理

### P0.1 工作区基线

执行：

```bash
git status --short
cargo metadata --no-deps --format-version 1
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
```

如果全 workspace fmt 已存在漂移：

- 不在功能提交中批量格式化；
- 先用定向 rustfmt 验证目标文件；
- 如必须恢复 workspace fmt，单独建立纯格式提交并经用户确认。

检查 `eui/assets/fonts/simsun.ttf` 为 10,499,104 字节真实字体而不是 LFS pointer；需要构建时用
`git lfs checkout eui/assets/fonts/simsun.ttf` 物化，不为清洁状态把它恢复成 pointer。

### P0.2 固定 Fixture

在实现前规划测试 Fixture，禁止临时随机拼树作为唯一证据：

- `project-small.cell`：100 资源；
- `project-medium.cell`：1,000 资源；
- `project-large.cell`：10,000 Catalog 条目、按需加载；
- 引用图 Fixture：Blueprint → UI → Scene/Assets；
- 权限 Fixture：可写、只读、部分受保护；
- 故障 Fixture：Catalog 损坏、Blob 丢失、存储写入失败、陈旧 Revision。

Fixture 放置位置在 M1 评审时确认，正式 crate 不依赖 `app/*` 或 `arena/*`。

Stop Gate：工作区状态和已有失败已记录；Fixture schema 可确定性重建。

## 任务依赖

```mermaid
flowchart LR
    M1["M1 Contracts"] --> M2["M2 Read-only Session"]
    M2 --> M3A["M3A TreeView"]
    M3A --> M3B["M3B ProjectExplorer"]
    M3B --> M3C["M3C Three Apps"]
    M2 --> M4A["M4A Resource Tx"]
    M4A --> M4B["M4B Content Staging"]
    M3C --> M4C["M4C Explorer Actions"]
    M4B --> M4C
    M4C --> M5["M5 Blueprint"]
    M5 --> M6U["M6U UI"]
    M6U --> M6S["M6S Scene"]
    M6S --> M7["M7 Unified App"]
    M7 --> M8["M8 Recovery / External / DnD"]
```

M3 的只读 UI 与 M4A 的底层事务可以在独立 worktree 并行，但合并到 M4C 前必须共同通过契约测试。

## M0：文档与决策固化

状态：已完成，等待本计划执行确认。

交付：

- ADR-0017；
- 已批准架构文档；
- Project Explorer 产品规范；
- 本实施计划；
- 相关索引与模块边界链接。

验证：

```bash
python3 scripts/check_docs.py
git diff --check
```

不包含：任何 Rust、Cargo、XML、CSS 或运行时行为变更。

## M1：`cell_project` 契约骨架（已完成）

目标：先固定 UI 无关的类型和依赖边界，不接 `db` 实际打开工程。

### M1.1 新 crate

新增：

```text
project/Cargo.toml
project/README.md
project/src/lib.rs
```

更新根 `Cargo.toml`：

- workspace member `project`；
- workspace dependency `cell_project = { path = "project" }`；
- 依赖只包含 `cell_id`、`cell_permission`、`cell_storage`、`cell_semantics`、`db`、serde 和必要错误库。

禁止：依赖 `eui`、`eui_components`、`eui_winit`、`render`、Blueprint、Editor、应用或 Arena。

### M1.2 基础类型

新增建议：

```text
project/src/revision.rs
project/src/command.rs
project/src/diff.rs
project/src/snapshot.rs
project/src/error.rs
```

最小公共类型：

- `ProjectRevision(u64)`；
- `ProjectSessionState`；
- `ProjectCommandId`；
- `ProjectCommandRequest` / `ProjectCommandResult`；
- `ProjectCommand` 基础枚举；
- `ProjectSnapshot` / `ProjectDiff`；
- `ProjectHistoryState`；
- 稳定错误码和 Diagnostic。

要求：serde 往返、未知 schema/version 拒绝、确定性排序、零值与溢出策略明确。

### M1.3 Adapter 契约

新增：

```text
project/src/adapter.rs
project/src/transaction_context.rs
```

定义：

- 资源类型和 SemanticName 匹配；
- validate、dry-run、apply、revert；
- enumerate dependencies；
- encode/decode working copy；
- estimated history bytes；
- merge key；
- capability 声明。

Adapter 不得直接拿到可提交的 ResourceRepository；只操作受控 TransactionContext。

### M1.4 Mock Session

新增纯内存 `ProjectSessionCore` 或 test harness，只验证状态机和契约，不打开实际工程。

测试：

- expected Revision 成功/冲突；
- dry-run 零副作用；
- 权限拒绝零副作用；
- Adapter apply 失败后 revert；
- 一个命令一个 Diff；
- Diff 连续 Revision；
- 不支持的 AssetKind 稳定错误；
- schema JSON golden。

验证命令：

```bash
cargo fmt --all -- --check
cargo test -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
cargo tree -p cell_project
python3 scripts/check_docs.py
git diff --check
```

运行时：无 GUI；运行内存示例或测试二进制输出一次 Snapshot/Command/Diff 往返。

Stop Gate：依赖边界无领域/UI 反向依赖；所有拒绝路径 Revision 不变。

提交：`feat(project): add project session contracts`

回退：单独 revert 该提交即可，不影响现有应用。

## M2：只读会话、唯一 Session 与单写者（已完成）

目标：可以安全打开现有 `.cell/`，输出 MetadataOnly Snapshot，但不允许资源写操作。

### M2.1 ProjectWorkspace 接入

新增建议：

```text
project/src/session.rs
project/src/open.rs
project/src/catalog_snapshot.rs
```

步骤：

1. 使用 `ProjectWorkspace::open` 校验容器；
2. 挂载 `ProjectLayout::resource_storage_root()` 为 `project://`；
3. 打开已有 ResourceCatalog；
4. 只读取 Manifest、Catalog 和目录元数据；
5. 构造 ProjectSnapshot；
6. 明确 Catalog 尚未初始化、版本未知、文件缺失和权限拒绝错误。

禁止：自动创建缺失 Catalog、自动迁移旧工程、读取全部 Blob 正文。

### M2.2 进程内 Session Registry

新增：

```text
project/src/registry.rs
```

使用规范化工程身份映射 `ProjectId/path -> Weak<ProjectSessionHandle>`。重复打开返回同一 Handle；
最后一个 Handle 释放后按关闭策略退出。

测试：重复打开、路径别名、关闭重开、不同项目、并发 open 去重。

### M2.3 Desktop 单写者租约

新增：

```text
project/src/lease.rs
```

第一版：

- 记录 project id、host identity、process、session id、created/heartbeat；
- 已存在有效租约时默认只读；
- stale lease 只报告，不自动强制接管；
- close 正常释放；
- crash 后由后续恢复里程碑处理完整接管。

Web 第一版曾只允许单 Tab Writable；当前正式 Web Session 已使用浏览器 Web Locks API 获取
`ProjectId` 级非抢占写租约，并继续以 generation channel 检测陈旧状态。Web Locks 不可用时显式
拒绝可写打开，不把 generation 通知伪装成租约。

### M2.4 ExplorerSnapshot 投影

新增：

```text
project/src/explorer_projection.rs
```

输出 UI 无关节点：ProjectRoot、Folder、Asset、Loading/Error。默认扁平 Content，隐藏系统目录，
按文件夹优先和自然名称排序。受管资源使用 AssetId；文件夹使用规范化相对路径。

测试：100/1k/10k Fixture、确定性排序、隐藏系统文件、权限过滤、重复名称和增量 generation。

验证：

```bash
cargo test -p db -p cell_project
cargo check -p cell_project --target wasm32-unknown-unknown
```

运行：创建/打开实际临时 `.cell/`，打印只读树；用两个进程验证第二个默认只读。

Stop Gate：打开工程不写磁盘；同进程没有两个权威 Session；第二进程无法写。

提交拆分：

```text
feat(project): open metadata-only project sessions
feat(project): enforce single-writer project leases
```

## M3A：TreeView 通用能力（已完成）

目标：只增加通用树控件能力，不加入 Project/Asset 语义。

修改范围：

```text
eui/src/widgets/tree.rs
eui/src/declarative/builder.rs
eui/docs/ 或 README（公共行为变化）
examples/eui/widgets/（独立状态验证）
```

任务：

1. 支持调用方提供稳定 Tree key 映射；
2. leading icon；
3. trailing badge/status；
4. Tooltip/secondary text；
5. `Activated` Action；
6. 右键 target Action，右键先定位目标但不误触主激活；
7. 键盘 Up/Down/Left/Right/Enter；
8. 视图状态 snapshot/restore；
9. 保持 preferred-size cache 的精准失效；
10. 不在本阶段实现项目重命名或文件拖放。

测试：键盘、图标/Badge、稳定选择、展开状态恢复、右键、语义树、1k/10k 性能基线。

验证：

```bash
cargo test -p eui
cargo test -p widgets
cargo check -p eui --target wasm32-unknown-unknown
```

运行：只运行 `widgets`，视觉检查 Dark/Light、16/20/24 图标、高 DPI、长名称和焦点。

Stop Gate：选择/hover 不使全树结构失效；无 Project 依赖进入 EUI。

提交：`feat(eui): extend tree view for explorer presentation`

## M3B：只读 ProjectExplorer 组件（已完成）

目标：共享组件读取纯 ViewModel 并输出 Action，不依赖 ProjectSession。

新增建议：

```text
eui_components/src/project_explorer.rs
eui_components/src/declarative.rs
design/components/project-explorer/（视觉资产）
```

公共 API：

- `ProjectExplorerModel`；
- `ProjectExplorerItem`；
- `ProjectExplorerItemKind/State/Capabilities`；
- `ExplorerAction`；
- `ProjectExplorerStyle/Patch`；
- `ProjectExplorer` Widget；
- 声明式 `<ProjectExplorer>` factory。

只读行为：未打开、Loading、空、正常、Error、ReadOnly、展开、选择、Preview/Pinned、Refresh、
Collapse All、Copy Path/Asset ID。修改菜单显示 disabled reason，不执行写命令。

测试：模型替换保留稳定视图状态、Action 路由、空/错/只读、语义、Theme Patch、1k/10k。

验证：

```bash
cargo test -p eui_components
cargo check -p eui_components --target wasm32-unknown-unknown
```

运行：在专用 example 或 widgets 页检查，不先接三个应用。

Stop Gate：`cargo tree -p eui_components` 不出现 `db`、`cell_project` 或应用。

提交：`feat(explorer): add read-only project explorer component`

## M3C：三个应用只读接入（已完成）

目标：每个应用独立布局中组合同一组件，连接同一会话契约。

修改：

```text
arena/cell_blueprint_workbench/{Cargo.toml,src/project_controller.rs,src/ui.rs,ui/*.xml,ui/*.css}
arena/cell_ui_workbench/{...}
arena/cell_scene_workbench/{...}
```

步骤：

1. 各 app 依赖 `cell_project`；
2. 各自实现薄 `ProjectExplorerController`，只做 Snapshot -> ViewModel 和 Action -> Session；
3. 各自 XML 把项目管理空页替换为 `<ProjectExplorer>`；
4. 各自 CSS 使用 `bpw-*`、`uiw-*`、`scw-*` 页面布局，不共享文件；
5. Preview/Pinned Action 路由到本应用支持的 Editor；
6. 不支持类型显示明确提示，不启动其它进程；
7. 组件在模型刷新时保留稳定 key 对应的运行期视图状态；按 ProjectId + app key 写入
   `user://` 的持久化与 M4C 修改控制器一起完成。

测试：三个 app 各自结构测试、同 Fixture 树一致、Window title/status、只读命令 disabled。

验证：

```bash
cargo test -p cell_blueprint_workbench -p cell_ui_workbench -p cell_scene_workbench
cargo check -p cell_blueprint_workbench -p cell_ui_workbench -p cell_scene_workbench --target wasm32-unknown-unknown
```

运行：依次启动三个应用，检查同一项目树、项目图标、展开/选择、Preview、属性页和空 Panel。

Stop Gate：三 app 无共享 XML/CSS；Explorer 数据来自 Session，不是硬编码 TreeNode。

提交：`feat(workbench): mount explorer in the three editor apps`

## M4A：同一存储后端内的资源事务（已完成）

目标：先建立可靠项目 ChangeSet，不同时解决 Content 多文件原子发布。

新增建议：

```text
project/src/transaction.rs
project/src/change_set.rs
project/src/history.rs
project/src/resource_operation.rs
```

第一批命令：CreateFolder、CreateAsset、RenameEntry、MoveEntries、DuplicateAssets、DeleteEntries、
RestoreEntries、SetEntrypoint。操作范围限制在 ResourceCatalog/对象存储/同一受控后端。

要求：

- prepare/apply/revert；
- expected Revision；
- 权限；
- dependency impact；
- tombstone；
- 同一 ChangeSet 多操作；
- HistoryLimits；
- Undo/Redo 事务化；
- ProjectDiff；
- 故障注入。

测试矩阵：每个操作 apply/revert、序列组合、失败位置、权限、Revision、同名冲突、路径安全、
AssetId 保持、Undo 后新操作清 Redo、历史预算。

Stop Gate：任意注入失败后重新打开得到旧状态或明确 RecoveryRequired，不出现无标记半提交。

实现说明：M4A 使用单个原子替换的 `project://.cell/session/resource-state.json` 验证隔离候选状态、
ChangeSet、History 和失败重开的完整语义；它不宣称现有 `catalog.json` 与作者可见 Content 已经
联合发布。后者严格留给 M4B staging 协议。

提交：`feat(project): add reversible resource transactions`

## M4B：Content 源文件 staging（已完成）

目标：把作者可见 Content 与 Catalog 统一到一个可恢复提交协议。

步骤：

1. 定义 source mutation plan；
2. 在同级 staging 写新文件；
3. 写 commit manifest 与旧/新 generation；
4. 持久化 Catalog/Blob；
5. 发布 Content 路径；
6. 完成 commit marker；
7. 崩溃时能识别旧、新或 RecoveryRequired；
8. 删除使用 tombstone，不立即永久清理。

先覆盖 Desktop/Memory；Web 用 IndexedDB transaction 实现同语义。不要以多个独立 rename 冒充
事务。

测试：每个 I/O 点故障注入、进程重开、重复恢复幂等、同名/跨目录、超大文件不进入历史副本。

实现说明：`ProjectCommitPlan` 把 Session State、`.cell/catalog.json` 和 Content mutation 合为同一
计划。Memory 与 Web 使用原子 batch（Web 为单个 IndexedDB read-write transaction）；Desktop
先写不可达 before/after stage 与权威 commit manifest，再按 phase 发布，失败重开时幂等完成或
返回 RecoveryRequired。删除正文保留在 journal before tombstone，Undo History 只需持有提交引用。

提交：`feat(project): stage content and catalog mutations atomically`

## M4C：Explorer 修改与全局历史（已完成）

目标：把 ProjectExplorer 的修改 Action 接入 M4 事务。

任务：

- New Resource/Folder；
- inline Rename；
- Duplicate；
- Delete Impact/Confirm；
- Undo/Redo command；
- Pending/Error；
- Diff 驱动更新；
- 全局菜单/快捷键状态；
- 不含多选和拖放。

测试：Action -> Command 映射、成功/失败 UI、Rename 失焦取消、Delete Undo、跨 Explorer 操作顺序。

运行：三个应用逐一完成“新建 → 重命名 → 删除 → Undo → Redo → 关闭重开”。

Stop Gate：Explorer 不直接修改 TreeNode 作为提交结果；所有成功变化来自 ProjectDiff。

实现说明：三个应用各自保留 controller/UI 文件，通过同一 DesktopProjectSession 执行资源命令；
ProjectExplorer 只发语义 Action，成功后 controller 重新投影 Session Snapshot。工具栏与 F2、Delete、
Cmd/Ctrl+D、Cmd/Ctrl+Z、Shift+Cmd/Ctrl+Z 共享相同命令路径；删除需要二次确认，Enter 提交重命名，
Escape 或失焦取消。视图状态按 ProjectId + `CARGO_PKG_NAME` 写入 `user://`。

提交：`feat(explorer): connect resource actions and project history`

## M5：Blueprint 接入（已完成）

目标：Blueprint 写操作进入项目会话和同一历史。

步骤：

1. 补齐 Blueprint SemanticProvider 可写 Revision；
2. 定义 Blueprint ProjectResourceAdapter；
3. Working Copy 从 Asset Revision 打开；
4. 节点 Create/Move/Property/Connect/Delete 生成可逆操作；
5. 编译运行图只读取已验证工作副本；
6. Explorer Rename/Move 后引用仍按 AssetId；
7. Blueprint 与 Explorer 订阅同一 Diff；
8. 旧直接写入口先加入 parity assertion，再移除或改为只读。

测试：语义 dry-run、expected Revision、操作 Undo/Redo、跨 Explorer/Blueprint 历史顺序、编译结果、
引用、保存重开。

运行：仅 `cell_blueprint_workbench`，执行真实节点操作和项目文件操作。

Stop Gate：不存在第二套可写 Blueprint 历史；旧入口不能绕过 Session。

实现说明：`BlueprintEditSession` 只负责 Revision 化语义写入，不保存 Undo 栈；
`BlueprintProjectAdapter` 把稳定文档路径、编码工作副本、SemanticDiff 和编译校验接到
ProjectResourceSession。节点 Create/Move/Property/Connect/Delete、Explorer Rename 和保存进入同一
OperationHistory；保存写作者可见 Content、内容寻址 Blob 和不可变 AssetRevision。Blueprint
Workbench 的 M5 工具栏用于实际运行验证，完整图画布仍由后续产品阶段组合。

提交：`feat(blueprint): route edits through project session`

## M6U：UI 编辑器接入（已完成）

目标：UI 层级、属性、布局和绑定进入项目会话。

步骤：

- 定义 UI Adapter 和稳定 Widget/Document ID 映射；
- hierarchy create/delete/reparent/reorder；
- 属性、布局、绑定、命令元数据；
- 连续输入/拖动 merge key；
- XML/CSS 编码和 Working Copy；
- Preview 由模型重建，不直接改运行时 Widget 作为权威；
- 移除独立快照历史写入口。

测试：序列化、层级、引用、Undo、跨 Explorer/UI 顺序、1k 节点性能。

运行：仅 `cell_ui_workbench`，实际检查 Hierarchy/Canvas/Inspector 同步。

Stop Gate：UI 改动和 Explorer 改名共享一个 HistoryState。

实现说明：原 app 内文档模型提升为正式 `ui_editor` crate；`UiProjectAdapter` 使用稳定 NodeId
编码层级、属性、布局与绑定，ProjectResourceSession 统一执行 create/delete/reparent/reorder、
property/binding、Undo/Redo 和提交。提交验证 XML/CSS 并发布 Content/Blob/AssetRevision；旧
`cell_ui_editor` 的快照历史和直接保存入口已禁用。1k 节点编码 Fixture 与跨 Explorer/UI
历史顺序测试已通过。

提交：`feat(ui): route edits through project session`

## M6S-0：新 Scene 文档前置（已完成）

用户明确授权放弃旧 3D Scene/ECS 迁移。新方向记录于
[轻量 Scene、Prefab 与 3D 资源文档系统](../architecture/scene-document-system.md)和
[ADR-0018](../adr/0018-lightweight-scene-document.md)：Unity 风格资源组织、Definition/Instance、
Prefab 实例、稳定 Entity/Component ID、Agent-native Action，以及权威文档与 ECS/GPU 投影分离。

提交：`docs(scene): define lightweight scene and prefab model`

## M6S：Scene 编辑器接入（已完成）

前置：Scene 领域文档和稳定 Entity/Component ID 必须先有独立设计与测试；没有成熟模型时停止，不在
ProjectSession 内发明 Scene 业务结构。

步骤：

- Scene Asset Adapter；
- Entity/Component/Transform 可逆操作；
- 连续 Gizmo 操作 merge；
- Mesh/Material/Texture 使用 AssetId 引用；
- 空间分块和派生渲染数据不进入权威 Undo；
- Viewport/Hierarchy/Inspector 由同一 Scene Working Copy 投影。

测试：实体层级、组件、Transform、资源引用、Undo、保存重开和固定场景性能。

运行：仅 `cell_scene_workbench`，检查 Viewport 与 Explorer/Inspector 同步。

Stop Gate：Scene 派生 GPU 状态不进入 ProjectChangeSet；权威 Scene 文档可确定性序列化。

实现说明：新 `scene_editor` 只依赖 ID、语义、项目和资源契约，不依赖 render/ECS/wgpu/winit。
SceneEntityId、SceneComponentId、PrefabInstanceId、层级、Transform、Mesh/SkinnedMesh、Animator、
Camera、Light、Custom 与 PrefabInstance 都可确定性编码。Scene/Prefab/Model/Material/Texture/
Animation/Audio 使用显式 AssetKind；连续 Transform merge、跨 Explorer 历史、保存重开和 1k Entity
Fixture 已通过。Scene Workbench 的工作区与属性摘要都投影同一 Working Copy。

提交：`feat(scene): route edits through project session`

## M7：统一应用组合根（已完成）

开始前先确认应用名称和目录。建议候选：`app/cell_editor` 或 `app/cell_workbench`，不得与
`eui_components::Workbench` 概念混淆。

交付：

- 一个应用；
- 一个 ProjectSession Registry；
- 一个 ProjectExplorer；
- 一个 EditorRegistry；
- Blueprint/UI/Scene EditorDescriptor；
- 统一打开、Preview/Pinned、Save、Undo/Redo、关闭和布局恢复；
- Unsupported Asset 通用预览；
- Desktop/Web 入口。

迁移步骤：

1. 新组合根先依赖现有三个成熟编辑器模块；
2. 不复制 app 私有业务，必要时先提升为正式领域/组件 crate；
3. 用同一 Fixture 做三编辑器交叉操作；
4. 达到功能与视觉验收后运行一个完整里程碑；
5. 将三个独立 app 移入 `arena/` 作为诊断入口（已完成）；
6. 是否最终删除另行评审。

Stop Gate：统一应用中只有一个 Explorer、一个 ProjectSession 和一个 HistoryState；项目格式未因 UI
合并改变。

提交建议拆分：

```text
feat(app): add unified editor composition root
refactor(app): move standalone editor workbenches to arena
```

实现说明：采用批准建议名 `app/cell_editor`。统一 app 拥有独立 `ce-*` XML/CSS，不复用三个过渡
app 的页面布局；只创建一个 DesktopProjectSession、一个 ProjectExplorer、一个 History 和一个
EditorRegistry。Blueprint/UI/Scene 三个 Adapter 注册到同一 Session，AssetKind 路由不会重开项目
或重建 Undo。三个独立 Workbench 已移入 `arena/`，保留为领域开发、视觉试炼和回归入口；成熟
能力提升到正式 crate 后再由 `cell_editor` 集成，是否删除这些 Arena 应用另行评审。

## M8：恢复、外部变化、拖放与导入（已完成）

在基础事务和统一应用稳定后实施：

### M8.1 Recovery

- journal append；
- Checkpoint；
- crash replay；
- corrupted tail；
- lease stale takeover；
- recovery UI。

实现：commit phase journal 已在 M4B 完成；M8 增加持久 checkpoint、同宿主死亡 PID 的 stale
lease 归档/接管、heartbeat API、corrupt stage 的 RecoveryRequired，以及应用错误/恢复状态展示。

### M8.2 External changes

- Desktop watcher；
- Web generation/BroadcastChannel；
- Reload/Keep Local/Compare；
- dirty conflict；
- 不支持结构化合并时明确报告。

实现：DesktopProjectWatcher 对 Manifest、Catalog、Session State 和 Content 做确定性轮询指纹；
clean 会话可显式 reload，本地存在 Working Copy/History 时进入 Conflict 并拒绝继续写。Web 提供
ProjectRevision generation 的 BroadcastChannel 通知契约；跨 Tab 实时协作仍不在本计划范围。

### M8.3 Multi-select / DnD / Import

- 多选；
- 树内 Move/Copy；
- 外部拖入 Import；
- 进度、取消和预算；
- 一个批量 ChangeSet；
- 引用影响。

实现：ProjectExplorer 保存稳定 key 多选与 drag payload，Drop 输出批量 Move/Copy Action；外部文件
输出带 bytes 的 ImportFiles。Controller 映射为一个 ProjectCommand，ProjectSession 在一个
ChangeSet 中创建 Asset、Blob、AssetRevision、Content 与 Diff；Undo/Redo 覆盖完整批次。当前应用
宿主尚未暴露平台文件选择器和进度 UI，但语义、预算、原子性与取消 drag 状态已经与平台事件解耦。

每个子阶段独立提交，不把 recovery、watcher 和 DnD 混成一个功能提交。

## 每个里程碑的统一验证模板

```bash
git status --short
cargo fmt --all -- --check
cargo test -p <affected-packages>
cargo check -p <affected-web-packages> --target wasm32-unknown-unknown
python3 scripts/check_docs.py
git diff --check
```

跨 crate 修改在可行时增加：

```bash
cargo test --workspace --all-targets
```

如果全 workspace 被已知无关问题阻止，必须：

1. 复现；
2. 证明与本次 diff 无关；
3. 运行覆盖本次作用域的替代命令；
4. 在交付中分开报告，不能写“全部通过”。

GUI 阶段必须：

- 启动目标应用；
- 检查实际窗口；
- 执行本里程碑关键交互；
- 区分自动化、运行时和视觉证据；
- 截图或诊断产物放 `exports/`，不作为项目权威数据。

## Stop Conditions

出现以下任一情况立即停止当前里程碑，不向后扩展：

- 需要让基础 crate 依赖 UI、应用或领域实现；
- 同一操作存在两个可写权威入口；
- 失败后无法证明旧状态或新状态完整；
- AssetId 因重命名、移动或 Undo 改变；
- 第二个可写 Session 可以绕过租约；
- Undo/Redo 绕过权限或不产生 Diff；
- Explorer 直接调用文件系统；
- 10k Catalog 必须在首帧 materialize 全树；
- Web 通过条件编译删除了核心事务语义；
- GUI 只编译通过但无法实际启动检查；
- 需要覆盖或清理用户无关修改。

## 回退策略

- M1/M2 新 crate 未接应用，可直接 revert；
- M3 TreeView 与 ProjectExplorer 分提交，组件失败不回退 Session；
- M3C 每个 app 独立接入，单独 revert；
- M4 新旧写路径在迁移前保持 feature/adapter 边界，但只能一个权威写入；
- M5/M6 每个领域单独迁移，失败只回退该 Adapter；
- M7 新统一 app 在独立应用保留期间可整体回退；
- M8 每个恢复/外部/DnD 子能力独立 feature 和提交。

不使用 `git reset --hard` 或覆盖用户工作树作为回退手段。

## 每次交付报告

每个里程碑完成时按以下格式：

```text
结果：完成/部分完成/阻塞
范围：实际修改的 crate 和文件
自动化：测试命令与结果
跨平台：Desktop/Web/Windows 检查
运行时：启动了什么、执行了什么
视觉：实际观察与未验证项
产物：报告、截图、Fixture
提交：commit hash 与 message
风险：剩余问题和下一 Stop Gate
```

## 执行确认

本计划批准后，从 P0 基线和 M1 开始。不得直接跳到 ProjectExplorer UI 或统一应用；M1、M2 的
项目会话、Revision 和单写者契约是后续所有行为的前置条件。
