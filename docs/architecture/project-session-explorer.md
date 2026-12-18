# 项目会话、单一 Project Browser 与统一事务系统

> **长期所有权决策与早期实施记录。** 一项目一作者会话、一个 Project Browser、统一事务入口继续适用。
> 下文的 M0–M8、Catalog/Content 联合发布及全局历史是早期实现；现行工程的可写门槛、
> 目录和按文档历史见[文档分区存储](document-scoped-project-storage.md)。

> 状态：已批准架构，M0–M8 基础实施完成。批准日期：2026-08-31。M1 契约和 M2 Desktop
> MetadataOnly 会话、进程内 Registry、单写者租约、Explorer 投影、共享 ProjectExplorer v1、
> 三个独立应用的可写 Explorer 接入、M4A 同后端资源事务、M4B Catalog/Content 联合发布和
> M4C 全局资源历史以及 Blueprint、UI、Scene 三个领域接入已经实现；M7 `cell_editor` 已完成单一
> 组合根；M8 已补齐会话层恢复、外部变化检测以及供 v1 Explorer 使用的批量 DnD/Import 语义。
> 2026-09-03 已用 Project Browser 两列表现取代 Primary Side Bar 全文件树。两列浏览核心已经实现并
> 接入 `cell_editor`，重命名、两阶段删除和右键菜单也已闭环；真实指针拖放、外部文件接收和大目录
> 性能仍未完成。
> 长期的一项目一会话、一资源视图、一历史决策记录见
> [ADR-0017](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0017-project-session-single-explorer.md)，具体执行见
> [项目会话与 Explorer 实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/project-session-explorer-implementation-plan.md)。

所有作品改变（包含已确认但未保存的编辑）同时遵守
[Editor 输入、Command 与作品权威契约](architecture-contract.md)。历史计划中的示意类型
不能替代当前 ProjectCommand / ProjectDomainAdapter 正式入口；存量对齐见[收敛记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md)。

## 目标

Cell 由 `app/cell_editor` 提供统一项目级工作台；Blueprint、UI 与 Scene 的编辑均在该应用组合。
历史上的三个独立 Arena Workbench 包已移除。目标系统必须满足：

- 一个打开的项目只有一个权威 `ProjectSession`；
- 一个项目工作台只有一个 Project Browser；
- Project Browser 与所有编辑器读取同一份项目快照；
- Project Browser、Blueprint、UI、Scene 和后续编辑器的所有数据修改都经过同一事务入口；
- 撤销/重做属于项目，而不是属于某个 View、Panel 或编辑器实例；
- 重命名、移动和撤销不改变持久资源的 `AssetId`；
- 各领域编辑区域由正式应用组合，不依赖独立 Arena 工作台；
- 统一应用只组合已验证的系统和编辑器，不通过复制状态完成合并。

对应组件方向见
[Project Browser 组件设计](../../design/components/project-explorer/README.md)，已确认 UI 行为见
[Project Browser 产品规范](../product/ui/project-explorer.md)。底层工程和资源格式见
[工程容器格式](project-container-format.md)与[文档与资源管理系统](document-resource-system.md)。

## 已批准决策

本架构采用以下决策：

1. 新增正式 `cell_project` crate，负责项目会话编排，不把 `ProjectSession` 放入 `db` 或应用；
2. 一个 `ProjectId` 在一个宿主进程中最多对应一个可写 `ProjectSession`；
3. 正式 `cell_editor` 只创建一个会话与一个 Project Browser；
4. 项目级写操作统一提交 `ProjectChangeSet`，并进入一个 `OperationHistory`；
5. 领域编辑使用 `cell_semantics` 的类型化 Action，但由 `ProjectSession` 提供权限、Revision、
   事务和历史边界；
6. Project Browser 是项目快照的展示投影，不直接扫描并修改磁盘；
7. 项目内容采用单写者租约，不允许多个进程同时写同一 `.cell/` 工程；
8. `rollback`、会话 Undo/Redo、恢复日志和永久 Checkpoint 保持不同生命周期。
9. 编辑器业务逻辑只持有 `ProjectSessionPort` 高层 Handle；接口由 Query、Command、Adapter、
   External Change 四个子端口组成，Desktop、Web 与远程 Session 的存储、租约、日志和同步策略
   必须留在实现侧。
10. 项目发现、创建、打开和项目级用户状态通过 `ProjectStoreProvider` 隔离；业务层使用
    `ProjectLocator`，不得把原生路径、IndexedDB 数据库或远程对象键当作统一文件系统。
11. 远程系统通过 `HttpRemoteProjectGateway` 的 REST v1 注入 Session Handle；URL、认证、
    DB/对象键和重试策略属于 Gateway 实现，未配置远程宿主时必须显式不支持，不能伪装成本地路径。
12. Session/Store 错误必须携带稳定错误码；`cell_editor` 的项目 Future 统一由
    `ProjectTaskHost` 调度，Controller 不直接选择平台执行器。
13. Project Browser 默认位于 Bottom Panel，组合可独立显隐的 Source Tree 与 Asset View；两者
    同显时 Tree 只显示目录，Asset View 只显示 CurrentLocation 的直接子项。
14. Browser 最大化只改变 Workbench 几何并占满整个 Workbench bounds，其它区域变为零几何；必须
    保留同一个 Browser、ProjectSession、Selection、NavigationHistory 和 OperationHistory。它不是
    操作系统窗口全屏；单击资源只选择，双击或 Enter 才打开。
15. 未来 Library / Package 只能作为额外只读 source 挂载；使用库资源只提交目标项目事务，不修改
    source。Library 后端、发布和挂载协议尚未实现。

## 当前实现基线

Snapshot：2026-09-05。下表描述当前实现；历史实施步骤不作为当前 API 依据。

| 范围 | 当前事实 | 与目标的差距 |
| --- | --- | --- |
| 工程容器 | Implemented：Workspace、Catalog 在 staging 内完整初始化后原子发布，失败不留下半初始化最终目录 | 平台目录刷盘保证见 Storage 文档 |
| 项目会话契约 | Implemented：Revision、Command/Result、Snapshot、Diff、三个领域 Adapter、资源事务、联合发布和统一 OperationHistory | 远程服务部署由 Gateway 提供方负责 |
| Desktop 项目会话 | 只读与可写打开均持有 ProjectResourceSession；规范化路径 Registry、非抢占写租约和动态 Explorer/Browser 投影统一读取当前内核 | 大项目延迟加载仍待后续阶段；外部变化接收走当前摘要绑定计划 |
| 资源目录 | `ResourceCatalog`、显式文件夹投影、tombstone、AssetRecord、不可变 Revision、内容寻址对象和 Checkpoint 已实现 | 文件夹仍以规范化路径为身份；延迟子树与增量索引待大项目阶段 |
| 存储 | `cell_storage` 已提供 Desktop、Memory、Package 和 IndexedDB 异步契约；Memory/Web 已支持原子批量变更，Desktop 由 M4B journal 协调；Web Session 通过 Web Locks 持有跨 Tab 写租约 | 大文件分块和外部写入结构化合并仍未实现 |
| 操作历史 | Implemented：资源与 Blueprint/UI/Scene 领域写操作接到同一 ProjectResourceSession，权限与 Revision 在 Session 重检 | 当前新项目保留同一历史与恢复；旧项目已退出支持 |
| 文件格式 | 当前仅版本 1 与完整所属格式；不写入格式代际标记，旧 ProjectRepository 与旧格式转换删除 | 作者历史/事务恢复继续由 ProjectSession 维护 |
| 语义协议 | Implemented：Action、expected Revision、Diff、Provider、三个领域 ProjectAdapter 和统一 EditorRegistry 已组合 | 新领域按同一契约注册 |
| TreeView | M3A/v1 已支持稳定 key、图标、辅助文字、Badge、Tooltip、Activated、右键目标和键盘导航；M4C 的内联重命名由 ProjectExplorer v1 组合 TextInput | ProjectBrowser 已组合自己的重命名输入和右键菜单；完整 Tooltip 与指针拖放仍未接入 |
| ProjectExplorer v1 | 已实现纯 ViewModel、10k 模型、Preview/Pinned、写工具栏、二次删除确认、内联重命名、Undo/Redo、Pending/Error 状态和声明式 factory | 作为迁移基础保留；旧的全文件树和单击 Preview 不再是现行产品行为 |
| ProjectBrowser v2 | Partial：两列导航、多选、最大化、重命名、删除、菜单、目录级查询、可见项绘制、按可见内容判断重建及 10k/100k 基准已实现 | 无搜索、用户可调/真实缩略图、真实指针 DnD/DragPreview 和外部文件接收；Library/Package 后端未接入 |
| 应用 | `cell_editor` 已组合一个 Session、Bottom Panel 中的一个 ProjectBrowser、History 和 AssetKind EditorRegistry，Primary Side Bar 已用于领域结构；Web GUI 已完成本轮交互验收。旧的三个领域 Workbench 包已移除 | 指针 DnD、外部文件接收、桌面原生视觉验收、大目录性能，以及跨启动完整 Workbench/Panel 高度持久化仍需补齐 |
| 恢复与发布 | M4B/M8 已实现 generation journal、幂等重放、Checkpoint、stale lease 接管、Desktop 外部变化 Conflict、Web generation channel 和跨 Tab 非抢占写租约 | `.cellarchive`/`.cellpack` 发布挂载与实时协作另立里程碑 |

实现时必须先复现和核对这张表，不得把目标类型写成已存在 API。

## 范围

### 本文负责

- 项目会话的所有权、生命周期和 Revision；
- 项目命令、事务、Diff、Undo/Redo 与 Checkpoint 交接；
- Project Browser 的只读投影、导航和修改 Action；
- Blueprint、UI、Scene 领域适配器的注册方式；
- 三个独立应用到一个统一项目工作台的迁移路径；
- Desktop/Web 的单写者、刷新和故障边界；
- 分阶段实现、测试、运行和验收计划。

### 本文不负责

- 具体 Blueprint 节点、UI 控件或 Scene 组件的业务规则；
- `.cellarchive` 压缩算法和 `.cellpack` 签名格式；
- 多用户实时协作、远程分支合并和服务器协议；
- 最终品牌视觉稿和每种资源图标的完整设计；
- 在评审前创建新 crate、修改 Cargo 依赖或迁移现有应用。

## 目标系统

```mermaid
flowchart TD
    UnifiedApp["app/cell_editor 统一编辑器组合根"]
    Browser["eui_components::ProjectBrowser<br/>Source Tree + Asset View + BrowserAction"]
    Editors["Blueprint / UI / Scene Editors"]
    Project["cell_project::ProjectSession"]
    Semantics["cell_semantics<br/>Action / Snapshot / Diff"]
    Adapters["领域适配器注册表"]
    DB["db<br/>Catalog / Revision / ChangeSet / Checkpoint"]
    Storage["cell_storage<br/>project:// / user:// / cache://"]
    Permission["cell_permission"]

    UnifiedApp --> Browser
    UnifiedApp --> Editors
    Browser -->|ProjectBrowserAction| Project
    Editors -->|ProjectCommand / SemanticAction| Project
    Project --> Semantics
    Project --> Adapters
    Project --> DB
    Project --> Permission
    DB --> Storage
    Adapters --> Semantics
```

箭头表示运行时调用或适配关系，不全部代表新的 Cargo 依赖。具体依赖规则如下。

## 依赖与模块边界

### `cell_project`（M1 契约已实现，后续能力待实施）

根目录 `project/`、Cargo package `cell_project` 已创建。它是 UI 无关的项目会话
编排层，负责：

- `ProjectSession` 生命周期和单写者租约；
- 当前项目 Revision、工作副本和打开资源注册表；
- `ProjectCommand` 验证、权限、事务和执行；
- `ProjectChangeSet`、全局 Undo/Redo 和历史预算；
- 多个领域 `SemanticProvider` / 资源适配器注册；
- `ProjectSnapshot`、`ProjectDiff` 和订阅；
- Explorer 目录投影所需的 UI 无关查询；
- Checkpoint、自动保存和恢复日志的上层调度。

允许依赖：`cell_id`、`cell_permission`、`cell_storage`、`cell_semantics`、`db` 和必要序列化库。
不允许依赖：`eui`、`eui_components`、`eui_winit`、`render`、`app/*`、Blueprint/UI/Scene
具体实现。

`cell_project` 不直接依赖各领域 crate。领域规则通过应用注册的 adapter/provider 进入，避免
形成 `project -> blueprint/editor -> project` 的循环。

### `db`

继续负责持久化资源内核：

- 稳定 ID、Catalog、Revision、Blob、Dependency 和 Checkpoint；
- 可逆操作与历史容器；
- 资源读写、校验、目录发布和持久化策略；
- 权限持久化和受控资源访问。

`db` 不持有活动编辑器、Explorer、Widget、打开页签或 ProjectSession 生命周期。

### `cell_semantics`

继续只定义协议：

- `SemanticActionRequest`、expected Revision、dry-run；
- `SemanticActionResult`、`SemanticDiff` 与 Diagnostic；
- Snapshot、Affordance 和 Provider trait。

它不执行事务、不记录历史，也不选择编辑器。`ProjectSession` 是多个 Provider 的高层编排者。

### 领域模块与适配器

Blueprint、UI、Scene 各自提供领域规则，组合根通过 ProjectSessionAdapterPort 注册正式
ProjectDomainAdapter；作品请求经同一个 ProjectSessionCommandPort 执行：

```text
ProjectCommand::ApplySemanticAction
    -> ProjectDomainAdapter：schema / 校验 / 候选字节与正反 Diff / 编解码
    -> ProjectSession：权限 / 基线 / Transaction / 发布 / History
```

资源操作由 `ProjectResourceOperation` 组成 `ProjectChangeSet`，复用 `db::OperationHistory`。
领域 Adapter 不直接保存文件、提交 Catalog / Head 或维护独立历史；修改候选与发布权威状态分离，
最终由 ProjectSession 一次提交。

### `eui_components::ProjectBrowser`

共享组件只负责：

- 组合可独立显隐的 Source Tree 与 Asset View；
- 渲染 source/目录投影和 CurrentLocation 的直接子项；
- 维护面包屑、前进/后退、Tiles/List、纯选择和表现状态；
- 输出选择、导航、打开、刷新、表现状态和最大化请求；组合重命名输入、两阶段删除与右键菜单，并
  提供 Duplicate、拖放和导入 Action 的程序化构造方法；
- 复用 `ProjectExplorer` v1 / TreeView 的稳定 key、行视觉和通用交互能力。

它不依赖 `cell_project`、`db` 或 `cell_storage`。应用把项目查询结果转换成纯 ViewModel，并把 Action
交回 `ProjectSession` 或 EditorRegistry。Panel 高度、显隐和最大化由 Workbench 持有；Browser 中的
`maximized` 只作为按钮状态镜像。`cell_editor` 尚未持久化完整 `WorkbenchLayoutState` 或跨启动 Panel
高度。Browser 不得创建第二份 ProjectSession、Selection 或 History。

### 正式编辑器组合

- Blueprint、UI 和 Scene 均由 `cell_editor` 的 `EditorRegistry` 按 `AssetKind` 路由；
- 正式应用只创建一个 `ProjectSession` 和一个 Project Browser；
- 编辑器切换不复制 Browser 状态或项目会话；
- 正式 crate 不依赖 `arena/*`。

早期的三个 Arena Workbench 曾分别承担视觉试炼与项目接入回归，现已移除；相关能力由领域 crate
测试和正式 `cell_editor` 集成验证。

## ProjectSession

当前内核是 `ProjectResourceSession<S, G>`，平台宿主通过 `ProjectSessionPort` 暴露能力：

| 权威或宿主职责 | 当前拥有者 |
| --- | --- |
| Catalog、目录、WorkingCopy、Revision、领域 Adapter、Undo/Redo | `ProjectResourceSession` |
| 命令准备、权限与关系校验、发布后的状态安装 | `ProjectResourceSession` 与内部事务实现 |
| 单一 Head、不可变对象、当前发布日志恢复 | `ProjectPublisher`，由会话编排 |
| Desktop 写租约、外改通道、规范化路径 | `DesktopProjectSession`；只读与可写打开都必有资源内核 |
| Web 锁、存储借用与 generation 通知 | `WebProjectSession` |

Desktop 的当前 Catalog、Explorer/Browser、历史和 Revision 均查询同一资源内核；
不会在缺少内核时返回打开时快照或初始版本。仅访问模式独立为 `ProjectAccessMode`，
它不持有或模拟作者状态与命令执行。

### 生命周期

```text
Closed
  -> OpeningMetadata
  -> ReadOnly | Writable
  -> Dirty
  -> Saving
  -> Writable
  -> Closing
  -> Closed

任意可写状态
  -> Conflict | RecoveryRequired | Faulted
```

规则：

- 打开先读取 `project.json` 和 Catalog，不加载全部资源正文；
- 只有取得写租约后才能进入 `Writable`；
- `Dirty` 表示存在未建立永久 Revision 的工作副本，不等同于事务正在执行；
- 关闭前必须明确保存、丢弃或保留恢复日志；
- `Faulted` 会话不得继续接受写命令；
- 只读 `.cellpack` 永远不进入可写状态。

### 项目 Revision

会话维护单调递增的 `ProjectRevision`，用于并发和陈旧请求检测。它与持久化
`AssetRevisionId`、`ProjectCheckpointId` 不同：

| 标识 | 生命周期 | 用途 |
| --- | --- | --- |
| `ProjectRevision` | 当前会话 | expected Revision、Diff 顺序和 UI 同步 |
| `AssetRevisionId` | 永久 | 指向不可变资源内容版本 |
| `ProjectCheckpointId` | 永久 | 固定一组资源 Revision |

每个成功的写事务、Undo 或 Redo 只推进一次 ProjectRevision。失败、dry-run 和权限拒绝不推进。

## 项目命令

目标命令分三组。

### 资源与 Explorer 命令

- `CreateFolder`
- `CreateAsset`
- `RenameEntry`
- `MoveEntries`
- `DuplicateAssets`
- `DeleteEntries`
- `ImportFiles`
- `ReplaceAssetContent`
- `RestoreEntries`
- `SetEntrypoint`

### 领域编辑命令

- `ApplySemanticAction`：把类型化 `SemanticActionRequest` 路由到对应 Provider；
- 领域候选变更由正式 Adapter 产生并由项目验证；不存在可供前端绕过该路径的 `ApplyDomainChangeSet` 命令；
- `CommitWorkingCopy`：把工作副本建立为新的 Asset Revision。

### 会话命令

- `Undo`
- `Redo`
- `CreateCheckpoint`
- `SaveAll`
- `ReloadExternalChanges`
- `CloseProject`

目标请求信封：

```rust
pub struct ProjectCommandRequest {
    pub command_id: ProjectCommandId,
    pub expected_revision: ProjectRevision,
    pub principal: PrincipalContext,
    pub label: String,
    pub merge_key: Option<String>,
    pub dry_run: bool,
    pub command: ProjectCommand,
}
```

所有 UI、自动化和 Agent 入口最终使用同一命令，不提供绕过事务的 Widget 专用写接口。

## 事务模型

### 提交流程

```mermaid
stateDiagram-v2
    [*] --> Received
    Received --> Validated: schema / target / revision
    Validated --> Authorized: permission
    Authorized --> Prepared: dependency + path + budget
    Prepared --> Applied: apply to isolated working state
    Applied --> Persisted: stage blobs / catalog / source files
    Persisted --> Published: publish authoritative refs
    Published --> Recorded: append history / audit
    Recorded --> Emitted: emit ProjectDiff
    Emitted --> [*]

    Validated --> Rejected
    Authorized --> Rejected
    Prepared --> RolledBack
    Applied --> RolledBack
    Persisted --> RecoveryRequired
    Rejected --> [*]
    RolledBack --> [*]
    RecoveryRequired --> [*]
```

详细规则：

1. 校验命令参数、目标存在性和 expected Revision；
2. 通过 `cell_permission` 重新授权；
3. 解析依赖、引用影响、目标路径和资源预算；
4. 在隔离工作状态中执行适配器操作；
5. 在同级 staging 或底层存储事务中写入新正文和 Catalog；
6. 只在全部写入成功后发布新的权威引用；
7. 记录 `ProjectChangeSet`、审计和历史预算；
8. 推进一次 ProjectRevision 并广播一个有序 `ProjectDiff`。

任一步骤失败不得发布部分 Diff。第一阶段若底层无法为跨多个物理文件提供完整原子性，必须
通过 staging、提交清单和恢复标记保证“旧版本或新版本可识别”，不能假装多文件 rename 已经
具备数据库事务语义。

### ProjectChangeSet

`ProjectChangeSet` 保存 ID、标签、合并键、受影响资产与依赖影响；内部操作使用
`db::ChangeSet<ProjectResourceOperation>`，同时携带正反语义 Diff、授权要求、对象与关系证明。
候选在统一会话内准备，成功发布后才进入历史；没有独立的低层 Adapter 事务入口。

一个命令可以修改多个资源，但只能进入一个 ChangeSet。典型示例：移动一个文件夹时，同时更新
目录投影、多个 AssetPath、入口角色和必要的派生索引，任一子操作失败则全部回退。

### 删除

删除默认是可恢复操作：

- 从活动 Catalog/目录投影移除条目；
- 保留原 `AssetId`、Revision 和 Blob 可达信息，直到历史与回收策略允许清理；
- 源文件使用事务 staging/tombstone，而不是立即不可恢复删除；
- Undo 恢复同一 `AssetId` 和原父目录；
- 存在外部引用时按策略拒绝、级联或创建明确的修复 ChangeSet，不能静默破坏引用。

永久清理属于垃圾回收和维护操作，不进入普通 Explorer 删除路径。

## Undo、Redo、Rollback、恢复和版本

| 机制 | 触发者 | 生命周期 | 是否推进 ProjectRevision |
| --- | --- | --- | --- |
| Rollback | 发布前事务失败或取消；不包括已经 Applied 的迟到结果 | 单次事务 | 否 |
| Undo/Redo | 用户或受权命令 | 当前项目会话 | 是 |
| Recovery journal | 异常退出恢复 | 跨进程重启 | 恢复后统一决定 |
| Asset Revision | 提交资源版本 | 永久 | 由提交事务推进 |
| Project Checkpoint | 里程碑、发布、显式保存 | 永久 | 由创建事务推进 |

规则：

- 项目只维护一个 Undo/Redo 历史；
- Explorer、Blueprint、UI、Scene 的 ChangeSet 进入同一时间序列；
- 新操作发生在 Undo 之后时清空旧 Redo 分支；
- 连续文字/节点/Transform 交互定义明确的 Draft 完成边界，更新期间不改权威状态，确认时一次命令与事务；
- `merge_key` 仅可压缩相同目标、相同语义且相邻的已确认离散命令，不跨授权/冲突边界，不代替 Draft；
- Undo 重新执行权限检查，不能借历史绕过当前策略；
- Undo/Redo 也通过事务、持久化和 Diff 流程，不直接改 UI；
- 历史预算超限时压缩为 Checkpoint 或淘汰最旧操作，不克隆整个项目。

## ProjectDiff

目标 Diff 是 UI、编辑器、Agent 和测试同步的唯一提交结果：

```rust
pub struct ProjectDiff {
    pub from_revision: ProjectRevision,
    pub to_revision: ProjectRevision,
    pub changes: Vec<ProjectChange>,
    pub history: ProjectHistoryState,
}
```

变化至少包括：

- 条目创建、删除、重命名、移动和排序变化；
- Asset 当前 Revision 变化；
- 属性、关系和入口角色变化；
- WorkingCopy dirty/clean 状态；
- 权限、只读、冲突和诊断状态；
- Undo/Redo 可用性变化。

订阅者按 Revision 顺序应用 Diff。发现缺号或旧 Revision 时停止增量更新并请求新 Snapshot，
不能猜测补丁顺序。

## Project Browser 投影

Project Browser 不直接以磁盘路径为权威。当前项目 source 的目标投影来自：

```text
ProjectManifest
+ Content 组织结构
+ ResourceCatalog / AssetRecord
+ WorkingCopy 状态
+ Permission affordances
+ 当前 Diagnostic
= 项目 source snapshot / query
```

应用把 UI 无关的项目 snapshot/query 适配为 `ProjectBrowserSourceModel`。Browser 的
`CurrentLocation` 决定 Asset View 查询哪个目录的直接子项；Source Tree 只消费 source root 和
目录投影。现有 `ProjectExplorerSnapshot` 可以作为迁移输入，但不能继续决定 v2 的布局或打开语义。

### 节点身份

| 节点 | UI 稳定身份 | 说明 |
| --- | --- | --- |
| 项目根 | `ProjectId` | 一个项目一个根 |
| 受管资源 | `AssetId` | 重命名和移动保持不变 |
| 文件夹 | 规范化相对路径或未来 `DirectoryId` | 第一阶段路径仅用于组织，重命名事务需迁移视图状态 |
| 临时状态 | Session key | Loading、Error、Importing 等不持久化 |

### 默认可见 source 与目录

- 项目 source root 显示项目名称和项目类型字形；真实项目缩略图尚未实现；
- 默认将 `Content/` 扁平为项目根下的 UI、Blueprints、Documents、Scenes 和 Assets；
- 默认隐藏 `.cell/`、`project.json`、缓存、对象存储和恢复数据；
- “显示系统文件”是高级只读视图，不允许绕过资源命令直接编辑内部文件；
- Source Tree 与 Asset View 同显时 Tree 只显示目录；
- Asset View 只显示 CurrentLocation 的直接子目录和资源，文件夹在前并按自然名称排序；
- 只显示 Source Tree 时可以把资源作为目录下叶子显示，避免资源不可达；
- 资源图标由 `AssetKind` 决定，不以扩展名作为权威类型。

### 加载

- Session 打开仍可使用 MetadataOnly Snapshot；
- 当前 ProjectBrowser 接收每个 source 的完整 `ProjectExplorerModel`，并在模型更新时重建 Tree 和
  当前目录直接子项；
- 当前快照/恢复会保留位置、选择、展开、视图模式和两侧滚动状态；
- 目录级按需查询、分页、异步 generation 和过期结果丢弃尚未实现，属于大目录阶段。

### ProjectBrowserAction

源码中的顶层 `ProjectBrowserAction` 当前只有三类：包装已有 `ProjectExplorerAction` 的
`Explorer { source_id, action }`、`MaximizeRequested` 和 `StateChanged`。用户交互已经可以产生
选择、目录展开/折叠、打开、上下文请求和刷新；前进/后退/向上、面包屑、两列显隐及 Tiles/List
由 Browser 更新状态后产生状态或位置 Action。

组件通过 `begin_selected_rename_action`、`request_selected_delete_action` 与右键菜单完成重命名输入、
取消、成功收起和两阶段删除；`selected_duplicate_action`、`begin_drag/drop_on` 和 `import_files` 等
方法继续基于 source/entry capabilities 构造既有 Explorer Action。真实指针拖动、全局 DragPreview
和外部文件 Drop 尚未接入。单击资源只产生选择，双击或 Enter 才产生打开 Action；选择、导航、展开、
滚动和表现状态不进入项目历史。

### 未来 Library / Package source

Project Browser 的组件模型已经允许同时传入一个可写项目 source 和多个只读 Library / Package
source，并已有 Project/Library/Package/Custom origin 与 capabilities 表达。每个 source 必须有稳定
`source_key`、来源类型、根位置和 capabilities；资源引用必须包含 source 身份，不能假设相同相对
路径或 AssetId 属于同一命名空间。当前 `cell_editor` 仍只提供项目 source。

打开或挂载 Library 只增加只读查询来源，不创建第二个目标项目 Session 或 History。把库资源拖入
Scene、UI 或 Blueprint 时，应用根据策略在目标 `ProjectSession` 中提交实例化、资源引用、依赖声明
或受控导入 ChangeSet；库 source 不参加目标项目 Undo/Redo，也不能在该操作中被写回。如果需要下载、
复制依赖或锁定版本，这些变化必须与目标领域写入形成可诊断、可回退的目标项目事务。

当前 `cell_storage::Package` 只是存储后端基础能力；Library 发现、发布、签名、依赖解析、缓存、下载、
授权和 mount provider 尚未实现。本架构只保留 source 边界，不把未来能力描述为当前可用功能。

## 编辑器路由与统一工作台

目标 `EditorRegistry` 位于应用组合层：

```rust
AssetKind -> EditorDescriptor {
    editor_kind,
    open_mode,
    factory,
    supported_actions,
}
```

统一 `cell_editor`：

- 一个 Workbench；
- 一个 ProjectSession；
- 一个默认位于 Bottom Panel 的 Project Browser；
- 一个 EditorRegistry；
- 多个资源编辑 View；
- 一个项目级 Undo/Redo 命令入口。

合并时只改变应用组合和路由，不迁移项目格式，也不合并三份历史。

应用组合层同时拥有 Inspector 的焦点路由。只有用户在 Browser 中显式选择或操作资源时，资源才成为
Inspector subject；Snapshot/Diff 和 source 后台刷新不能抢走当前编辑器的 Inspector。未来加入
异步缩略图后，缩略图完成事件也必须遵守同一规则。

## 单写者、外部变化与冲突

### 多进程单写者租约

多进程打开同一项目时采用单写者租约：

- 第一个可写会话取得工程租约；
- 第二个进程默认只读打开或提示用户切换；
- 租约记录宿主、进程、时间和心跳，但不能只凭 PID 判断有效性；
- Native回收核同一已知host、完整owner记录与OS进程启动身份；确认进程已死，或两个合法
  启动身份确实不同，才构成接管证据。活进程即使停止heartbeat也不能只凭时间接管；
- 畸形/未知身份拒绝接管；macOS可选boot信息缺失不能证明同一start token已换进程；
- claim锁内及归档后复核完整owner，heartbeat与Drop同样绑定acquisition时的不可变记录。
  `.cell/session.reclaim-*`是保留的协调inode，不能为清理日志删除后让竞争者锁不同文件；
- 接管只取得writer资格，原项目仍须经过完整恢复/领域/闭包校验；不能重发未知作者命令或
  把未发布Save判为Applied。GUI强制接管交互不在本轮CLI核心范围。

### 统一 `cell_editor` 进程

同一进程内通过 `ProjectId -> ProjectSessionHandle` 注册表保证唯一会话。打开同一项目只返回
现有 Handle，不创建第二份 Catalog 或 History。

### 外部变化

- Desktop 通过文件监控把外部变化转换为候选事件；
- Web 通过 IndexedDB generation、BroadcastChannel 或宿主消息检测其它 Tab；
- 有未提交工作副本时不得静默 reload；
- reload、keep-local、compare 和 conflict 都是明确命令；
- 第一阶段可以限制为单进程/单 Tab，并把外部写入标为不支持，不能假装已解决合并。

## 权限与审计

- Project Browser ViewModel 的 capabilities 只用于展示禁用状态，不是安全边界；
- 所有命令在 `ProjectSession` 中重新调用 `cell_permission`；
- Create、Rename、Move、Delete、Import、Undo、Redo、Checkpoint 和接管租约分别声明能力；
- Snapshot 和 Diff 在输出前执行权限过滤；
- 审计记录 command id、principal、目标、Revision、结果、拒绝原因和恢复步骤；
- 受保护资源可以显示但隐藏实现或禁用结构修改，具体由策略决定。

## Desktop 与 Web

共享契约：

- `ProjectCommandRequest`、Snapshot、Diff、History 状态和 Adapter；
- `cell_storage::AsyncStorage`；
- Project Browser ViewModel 与 Action；
- 权限和 expected Revision。

平台差异：

| 能力 | Desktop | Web |
| --- | --- | --- |
| 工程容器 | 本地 `.cell/` 目录 | IndexedDB/宿主目录授权映射 |
| 单写者 | 锁文件/宿主租约 | generation + Tab 租约 |
| RevealNative | Finder/Explorer 定位实体条目，缺独立文件的逻辑资产定位工程包 | 不可用或宿主提供 |
| 外部监控 | 文件 watcher | IndexedDB/宿主事件 |
| 外部拖入 | 文件系统路径/句柄 | Browser File API |
| 原子发布 | staging + rename + journal | IndexedDB transaction |

平台适配不得改变 ProjectSession 的命令和 Diff 语义。

## 性能与容量

以下是后续目标，不是当前 ProjectBrowser 已实现能力。当前 Asset View 会为当前目录全部直接子项
建立布局边界并逐项绘制，Source Tree 也由完整输入模型重建；尚无分页或可见项虚拟化。

目标策略：

- MetadataOnly 打开不读取全部正文；
- Source Tree 目录按需加载，Asset View 分页或虚拟化当前目录直接子项；
- Snapshot 确定性排序，Diff 只包含变化条目；
- 选择和 Hover 只重绘受影响 Tile/Row；
- 展开/折叠只使 Source Tree 布局失效；
- 资源类型图标复用缓存；
- 大文件导入不把完整字节复制进 Undo 记录；
- 历史按操作数和估算字节双预算限制。

最低基准场景：

| 场景 | Small | Medium | Large | Stress |
| --- | ---: | ---: | ---: | ---: |
| Catalog 条目 | 100 | 1,000 | 10,000 | 100,000；目标是目录查询与可见项虚拟化，当前未验收 |
| 单次跨资源事务 | 1 | 10 | 100 | 1,000 个受影响资源 |
| Undo 历史 | 100 | 1,000 | 10,000 或预算上限 | 长时间编辑会话 |

阈值应由同一机器和固定 Fixture 建立，不在设计文档中虚构绝对毫秒数。

## 一致性不变量

实现和测试必须始终维护：

1. 一个会话 Revision 只对应一个完整提交状态；
2. 失败、拒绝、dry-run 和 Revision 冲突零副作用；
3. 一个命令最多发布一个 ProjectDiff；
4. Diff 的 `from_revision` 必须等于订阅者当前 Revision；
5. 重命名、移动和 Undo 不改变 AssetId；
6. Project Browser 不能比 Catalog/WorkingCopy 更权威；
7. Undo/Redo 不直接修改 Widget；
8. 领域适配器不能绕过 ProjectSession 发布 Catalog；
9. 同一项目最多一个可写会话；
10. UI 视图状态不进入持久项目历史；
11. Checkpoint、Undo 历史和恢复日志不能互相冒充；
12. 权限拒绝不能被 Undo、导入或恢复绕过。
13. 最大化、两列显隐和 ViewMode 切换不能复制 Browser、Session、Selection 或 History。
14. Library source 的使用只能改变目标项目；只读 source 不参与目标项目 Undo/Redo。

## 建议源码映射

现有源码职责与 Project Browser 迁移目标：

```text
project/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── session.rs
    ├── command.rs
    ├── transaction.rs
    ├── change_set.rs
    ├── diff.rs
    ├── snapshot.rs
    ├── history.rs
    ├── explorer_projection.rs
    ├── adapter.rs
    ├── lease.rs
    └── error.rs

eui_components/src/
├── project_explorer.rs        # v1 树组件与迁移基础
├── project_browser.rs         # 两列 Browser 组合与纯表现状态
└── declarative.rs             # 注册共享组件 factory

arena/cell_*_workbench/src/
├── project_controller.rs      # Arena 试炼应用适配
├── editor_registry.rs
└── ui.rs
```

统一组合根位于 `app/cell_editor`。

## 历史实施记录

最初的 [M0–M8 实施规划](../history/project-session-m0-m8.md) 已归档。当前事实以本文基线和源码为准。

## 迁移映射

| 当前 | 目标 | 迁移方式 |
| --- | --- | --- |
| 旧的独立应用各自持有业务状态 | 一个 ProjectSession，统一应用持 Handle | 先接只读，再逐领域迁移写操作 |
| Primary Side Bar 的 `ProjectExplorer` v1 | Bottom Panel 的单一 `ProjectBrowser` | 复用树能力，迁移选择和展开状态，不复制 Session/History |
| 旧 `ProjectRepository` 快照历史 | ProjectChangeSet + OperationHistory | 保留只读导入，停止新增调用后删除旧写路径 |
| 领域直接修改模型 | ProjectCommand + Adapter | 增加适配层，完成测试后关闭旧入口 |
| UI 根据本地模型刷新 | 应用 ProjectDiff | 先双写断言一致，随后移除旧通知 |
| 多个进程独立打开项目 | 会话契约一致、单写者 | 只允许一个可写进程 |
| Blueprint/UI/Scene 多领域入口 | 统一应用 + EditorRegistry | 统一组合，不迁移数据格式 |

“双写”仅指在测试期间比较新旧结果，不允许同时向两套持久化权威写入。

## 验证矩阵

| 层 | 自动化 | 运行时 | 视觉/交互 |
| --- | --- | --- | --- |
| cell_project | 状态机、Revision、权限、事务、Diff、History | 内存与 Desktop Storage Fixture | 不适用 |
| db | Catalog、Blob、Revision、Checkpoint、故障注入 | 实际 `.cell/` 重开 | 不适用 |
| ProjectBrowser | 当前：两列 ViewModel、Action、导航、键盘、直接子项、重命名与删除；后续：DnD 与大目录 | Desktop/Web EUI 构建；GUI 运行另验 | 当前：两列显隐、Tiles/List、全 Workbench 最大化、右键/重命名/删除；后续：DnD、Dark/Light、DPI 与大目录 |
| Blueprint Adapter | 语义 Action、Diff、Undo、编译 | `cell_editor` | 节点与 Explorer 同步 |
| UI Adapter | 层级/属性/绑定、Undo、序列化 | `cell_editor` | 画布与 Explorer 同步 |
| Scene Adapter | 实体/组件/Transform、Undo、序列化 | `cell_editor` | Viewport 与 Explorer 同步 |
| 统一应用 | 跨领域命令、布局恢复、关闭重开 | Desktop/Web | 单 Browser、Inspector 焦点、跨编辑器 Undo 顺序 |

## 风险与缓解

| 风险 | 后果 | 缓解 |
| --- | --- | --- |
| Content 文件与 Catalog 形成双权威 | 树和引用不一致 | ProjectSession 统一投影和提交，禁止 UI 直接 fs 修改 |
| 新 `cell_project` 反向依赖领域 | crate 循环、边界失控 | Adapter trait + app 注册，核心不依赖领域 crate |
| 多文件事务被误认为原子 | 崩溃后半完成 | staging、提交清单、恢复标记和故障注入测试 |
| 三个进程同时写 | Catalog、历史和源文件冲突 | 单写者租约，第二会话只读 |
| Undo 保存大二进制副本 | 内存爆炸 | 保存 Blob/Revision 引用和可逆元数据，不复制正文 |
| Browser 为大 Catalog 全量创建 Widget | 首帧和选择卡顿 | 目录查询、稳定映射、增量 Diff、可见 Tiles/Rows 虚拟化 |
| Library source 被当作可写项目 | 库内容损坏或生成第二条历史 | source capabilities + 只向目标 ProjectSession 提交事务 |
| 领域迁移一次完成 | 难定位、难回退 | Blueprint、UI、Scene 分里程碑接入 |
| UI affordance 被当作权限 | 安全绕过 | 会话层每次重新授权 |
| 统一应用过早创建 | 把三套临时状态硬拼接 | 先统一系统契约和历史，最后合并组合根 |

## 已解决的评审问题

| 问题 | 结论 |
| --- | --- |
| `cell_project` | 新增正式 UI 无关 crate |
| Browser 位置 | 默认位于 Bottom Panel；Primary Side Bar 留给领域结构 |
| Browser 两层表现 | Source Tree 与 Asset View 可独立显隐；同显时 Tree 仅目录，Asset View 为当前目录直接子项 |
| Browser 根 | 默认扁平显示 `Content/`，隐藏系统内部目录 |
| 文件夹身份 | 第一阶段使用规范化相对路径并在重命名事务中迁移视图状态；出现文件夹引用、独立 ACL 或跨会话稳定身份需求时再引入 `DirectoryId` |
| 第二进程 | 默认只读打开并说明当前写入者；不静默抢占租约 |
| 删除保留 | 至少保留到 Undo 历史淘汰、Checkpoint/Revision 不可达且恢复窗口允许 GC；第一阶段不设置武断固定天数 |
| 打开行为 | 单击资源只选择并更新 Inspector；双击或 Enter 才按 AssetKind 打开 |
| 最大化 | 同一个 Browser 占满整个 Workbench bounds，其它区域零几何；还原后恢复位置、选择、模式、滚动和导航历史；不是操作系统窗口全屏 |
| Library / Package | 未来作为只读 source 挂载；后端、发布、版本解析和挂载尚未实现 |
| 三个独立应用 | 已迁入 `arena/` 作为试炼和诊断入口；成熟能力提升到正式 crate 后由 `cell_editor` 集成，后续是否删除单独评审 |
| M4 事务范围 | 先完成同一存储后端内的资源事务，再扩展到 Content 源文件与跨后端 staging |
| 统一应用命名 | 延迟到 M7 开始前确认，避免提前固定组合根名称 |
| ADR 与 UI 规范 | ADR-0017 继续约束单一会话/资源视图；现行 Project Browser 行为以 `docs/product/ui/project-explorer.md` 为准 |

## 实施前置条件

- 所有模块所有权和依赖方向无歧义；
- 当前事实与目标能力分开；
- 一项目一会话、一 Project Browser、一历史的原则被明确接受；
- 跨资源事务、失败回退和删除恢复策略可测试；
- 三个独立应用到统一应用的迁移不要求改变项目格式；
- Desktop/Web 的差异有明确适配层；
- 每个里程碑可单独实现、测试、运行、视觉检查和回退；
- 具体 M1–M8 工作项、提交边界和停止条件已形成可审阅实施计划。
