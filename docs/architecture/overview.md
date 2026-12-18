# 系统架构概览

> **系统分层导读。** 项目部分已按文档分区入口更新。其他领域的能力、平台与 API 以各 crate
> 的 README、Cargo manifest 和源码为准；2026-09 的产品及成熟度记录不作为当前验收。
> 规范、当前实现与历史设计的入口见[架构导航](README.md)。

Cell 是一个以 Rust 构建的图形化编程语言与编辑器工作区，目标是在桌面端与 Web 端提供统一的
项目管理、节点编辑、UI 编辑、Scene/Prefab 编辑、执行、调试、输入和渲染体验。
当前唯一正式编辑器组合根是 `app/cell_editor`。Blueprint、UI 和 Scene 的产品编辑流程均在其中；
之前的三个独立 Arena Workbench 包已移除。

## 架构原则

Cell 采用以下强制开发约束：

1. **应用只做组合。** `app/*` 负责平台生命周期、依赖装配和产品工作流；正式 crate 不依赖
   `app/*`、`arena/*` 或 `examples/*`。
2. **每类状态只有一个权威来源。** ProjectSession、领域文档、EUI retained state 和 GPU 资源
   分别拥有自己的状态；视图、Shape、语义快照和 Inspector 都是投影，不复制第二份业务真相。
3. **作品修改经过统一 Command 与事务入口。** 包括已确认但未保存的编辑；GUI、Agent、CLI
   共享同一 ProjectSession 执行路径，统一权限、Revision、事务与项目历史。连续交互先更新临时 Draft，
   确认时一次提交，不用每帧修改作者状态再合并 Undo 代替。
4. **身份与路径分离。** 持久对象使用类型化 ID；路径和显示名用于组织与展示，重命名、移动和
   撤销不改变 `AssetId`、节点 ID、Widget ID 或 Entity ID。
5. **核心逻辑保持平台无关。** Desktop、Web 和远程系统共享领域模型和高层端口；线程、文件系统、
   IndexedDB、OPFS、Web Locks、窗口和 HTTP 只存在于窄平台适配器中。
6. **当前事实与目标演进分开。** 已实现能力写入权威架构文档；尚未完成的能力进入 Issue、里程碑、
   实施计划或明确标记的目标章节，不能被调用方当作现有 API。

所有 Editor 另须遵守[输入、命令与作品权威强制契约](architecture-contract.md)：
人机输入由统一 Input 解释为设备无关意图；Project/Document 是唯一作品事实来源，Domain Adapter
接入 Project Core，Storage Port 隔离平台。上述规则是开发约束；现有设备语义残留等缺口见
[收敛记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md)，不能视作已经全库验收。

## 当前编译期结构

下图展示主要正式 crate 的依赖方向。箭头表示主要编译期依赖，省略了第三方依赖、部分可选 feature
以及各应用的完整装配边；精确事实见[依赖规则](dependencies.md)。

```mermaid
flowchart TD
    Apps["app/*\n产品组合根"]
    Arena["arena/* / examples/*\n试炼与验证"]

    BlueprintEditor["blueprint_editor\nBlueprint 可视编辑"]
    UiEditor["ui_editor"]
    SceneEditor["scene_editor"]

    Project["cell_project\n项目会话与事务编排"]
    DB["db\n资源目录、版本与历史"]
    Blueprint["blueprint\n运行时图与执行"]
    Console["cell_console"]

    EuiComponents["eui_components"]
    EuiControl["eui_control"]
    EuiWinit["eui_winit"]
    EUI["eui\n保留式 UI"]
    Render["render\nwgpu 渲染"]
    Input["input"]
    Animation["animation"]
    Icons["cell_icons\n图标包、引用与准备策略"]
    Graphics["cell_graphics\nCPU 二维绘制与 SVG"]

    Math["math"]
    Perf["cell_perf"]
    Core["cell_core\nECS + Runtime Control"]
    Semantics["cell_semantics"]
    Storage["cell_storage"]
    Permission["cell_permission"]
    Id["cell_id"]

    Apps --> BlueprintEditor
    Apps --> UiEditor
    Apps --> SceneEditor
    Apps --> Project
    Apps --> EuiComponents
    Apps --> EuiWinit
    Apps --> Render
    Apps --> Blueprint
    Apps --> Console

    Arena --> EuiComponents
    Arena --> EuiWinit
    Arena --> Render
    Arena --> Blueprint
    Arena --> Icons

    BlueprintEditor --> Project
    BlueprintEditor --> Semantics
    BlueprintEditor --> DB
    BlueprintEditor --> Blueprint
    BlueprintEditor --> Math
    BlueprintEditor --> Core

    UiEditor --> Project
    UiEditor --> Semantics
    UiEditor --> DB
    UiEditor --> EUI
    UiEditor --> Math

    SceneEditor --> Project
    SceneEditor --> Semantics
    SceneEditor --> DB

    Project --> Id
    Project --> Permission
    Project --> Semantics
    Project --> Storage
    Project --> DB

    DB --> Core
    DB --> Id
    DB --> Permission
    DB --> Storage

    EuiComponents --> EUI
    EuiComponents --> Math
    EuiControl --> Core
    EuiControl --> Render
    EuiWinit --> Core
    EuiWinit --> EUI
    EuiWinit --> Input
    EuiWinit --> Math
    EuiWinit --> Render
    Render --> Core
    Render --> EUI
    Render --> Input
    Render --> Math
    Render --> Graphics
    EUI --> Animation
    EUI --> Input
    EUI --> Math
    EUI --> Icons
    EUI --> Graphics
    Icons --> Graphics
    Graphics --> Math
    Animation --> Math
    Input --> Core
    Input --> Math

    Perf --> Core
    Console --> Core
    Core --> Id
    Core --> Permission
    Semantics --> Id
    Permission --> Id
```

## 分层与职责

| 层级 | 正式模块 | 当前职责 |
| --- | --- | --- |
| 身份基础 | `cell_id` | 类型化持久 ID、解析、序列化、确定性与系统生成器 |
| 权限基础 | `cell_permission` | Principal、能力、作用域、策略、角色关系、判定与审计格式 |
| 存储基础 | `cell_storage` | 虚拟路径、同步/异步字节存储、范围读取、原子替换及 Desktop、Memory、Package、Web 后端 |
| 语义协议 | `cell_semantics` | 跨领域 SemanticRef、Snapshot、Action、Diff、Diagnostic 与 Provider 契约 |
| 通用运行时 | `cell_core` | ECS、运行时设置、观测量、注册命令、来源层、Control 请求/响应和权限交接 |
| 基础算法 | `math`、`cell_perf` | 数学、几何、通用算法，以及与应用无关的性能样本和报告格式；二维 UiMesh 已迁至 graphics |
| CPU 二维绘制 | `cell_graphics` | UiMesh、保序绘制数据、共享 SVG 规范化、光栅/有界矢量输出与 CPU 几何缓存；不拥有 Widget 或 GPU |
| 图标资源 | `cell_icons` | 分类、稳定引用、图标包与源修订、变体选择、SVG/PNG 图标准备与有界缓存；共享 SVG 后端由 graphics 提供 |
| 持久化资源内核 | `db` | Project/Asset 目录、内容寻址 Blob、不可变 Revision、依赖、ChangeSet、History、Checkpoint 和迁移基础 |
| 项目会话编排 | `cell_project` | ProjectStoreProvider、ProjectSession 端口、单写者、项目命令、领域 Adapter、统一历史、Explorer 投影、外部变化和远程 Gateway 客户端 |
| 三维作者内核 | `cell_3d` | Scene/Prefab 文档、稳定 ID、层级、组件和纯校验；模型/动画/特效按三维计划后续实现 |
| 领域运行时 | `blueprint`、`animation` | Blueprint 运行图、执行与调试；平台无关的曲线、补间、序列和调度 |
| 输入与表现框架 | `input`、`eui`、`render` | 平台输入归一化、保留式 UI、布局与事件、wgpu 设备、UI 绘制与图集 |
| UI 组合与宿主 | `eui_components`、`eui_project`、`eui_control`、`eui_winit` | 可复用工作区组件、项目 UI 投影适配、Control 到宿主策略适配、winit 窗口/Input/GPU 提交与多窗口装配 |
| 领域编辑器 | `blueprint_editor`、`ui_editor`、`scene_editor` | Blueprint 可视图与编译、UI 文档与绑定、Scene/Prefab Project Adapter 与语义编辑 |
| Console | `cell_console` | 平台无关的 Console 会话、脱敏历史、补全、搜索、过滤、输出和展示模型 |
| 产品组合 | `app/*` | 选择平台后端、注册领域 Adapter、装配窗口、命令、项目会话、UI、渲染和产品工作流 |
| 试炼与示例 | `arena/*`、`examples/*` | 实验、独立交互验证、性能验证、回归和使用向导；不作为正式依赖来源 |

详细职责及反向依赖禁令见[模块边界](module-boundaries.md)。

## 项目工作台的权威数据流

统一编辑器围绕一个项目级写入边界工作。Project Browser 和各领域编辑视图共享该项目的
会话权威。当前文档工程以 `ProjectDocumentProjectHandle` 打开工程，以文档会话句柄打开
编辑文档。同一文档的多视图共享一份内存历史；不是每个 Widget 一份，也不是工程复用一个全局栈。

```mermaid
flowchart LR
    User["用户输入"]
    InputBoundary["统一 Input：设备适配与意图解释"]
    Agent["自动化 / Agent"]
    Browser["Project Browser\nSource Tree + Asset View"]
    Editors["Blueprint / UI / Scene Editors"]
    App["app/cell_editor\n命令与组合"]
    Store["ProjectStoreProvider\n发现 / 创建 / 打开 / 用户状态"]
    Session["ProjectSession\n项目与文档命令 / 查询"]
    Policy["Revision + Permission + Validation"]
    Adapter["领域 Adapter\nSemantic Action"]
    ChangeSet["原子作者事务与完整 Diff"]
    History["每个打开文档的 Undo / Redo"]
    DB["作者根 / Saved 根 / 检查点"]
    Storage["cell_storage 后端"]
    Projection["Explorer / Catalog / Semantic Diff"]

    User --> InputBoundary
    InputBoundary --> Browser
    InputBoundary --> Editors
    Agent --> App
    Browser -->|ProjectBrowserAction| App
    Editors -->|ProjectCommand / SemanticAction| App
    App --> Store
    Store --> Session
    App --> Session
    Session --> Policy
    Policy --> Adapter
    Policy --> ChangeSet
    ChangeSet --> DB
    ChangeSet --> History
    Adapter --> ChangeSet
    DB --> Storage
    DB --> Projection
    History --> Projection
    Projection --> Browser
    Projection --> Editors
    Projection --> Agent
```

### ProjectStoreProvider

`ProjectStoreProvider` 隔离项目位置和平台差异，负责：

- 列举、创建、打开和删除能力声明；
- `ProjectLocator::DesktopPath`、`BrowserProject` 和 `RemoteProject` 的类型化路由；
- 通过 `create_document_project` / `open_document_project` 创建或打开正式文档工程；
- 保存 Project Browser 等项目级用户状态，但不把这些视图状态写入项目 Undo 历史。

应用不得把原生路径、IndexedDB 数据库名或远程对象键当作一个伪统一文件系统。

### ProjectSession

既有 `ProjectSessionPort` 按以下职责分组；当前文档工程由 `ProjectDocumentSessionPort`
提供工程和文档会话入口。编辑器接线见[选择工程](../../app/cell_editor/src/project_controller/saved_open.rs)。

- **Query**：Manifest、Explorer Snapshot、Catalog、History 状态，以及授权领域发现；
- **Command**：项目命令与 prepare_command / apply_prepared 审阅后应用；
- **Adapter**：注册 Blueprint、UI、Scene 等领域适配器，属于应用组合根职责；
- **External**：轮询外部变化、准备/应用外改接收计划及显式重载。

Desktop、Web 和远程 Session 可以采用不同存储、租约和同步策略，但编辑器 Controller 只依赖上述
端口，不按具体 Session 类型分支执行业务逻辑。
原始 Catalog/Snapshot 方法是可信宿主视图，不等于面向外部 Agent 的授权读取接口；
外部消费者应使用受约束的领域查询与命令，不直接获得组合根的全部能力。

### 命令、事务与历史

Project Browser 的创建、重命名、移动、复制、删除、导入、撤销和重做，以及领域编辑器的结构化
修改，都必须形成 `ProjectCommand`；领域 `SemanticAction` 经正式项目命令路由执行，不能作为
另一条作品写入入口。Interaction Draft 的 Update 不执行这条写入链，确认后才提交。Session 在提交前：

1. 校验目标、名称、路径、依赖和命令参数；
2. 校验调用 Principal 的能力和作用域；
3. 校验 expected Revision，拒绝陈旧写入；
4. 通过领域 Adapter 应用业务规则；
5. 为实际修改生成完整 Diff，原子安装新的作者状态并更新适用历史；
6. 返回带原命令身份的结果。作品接受、恢复性持久化和精确 Saved 均按各自边界报告。

文档历史由会话托管，Undo/Redo 合计最多 100 步；最后一个编辑视图关闭后释放，冷重开不恢复该
内存列表。精确 Saved 与已达到恢复边界的作者状态分别恢复。Browser 的导航、滚动与显示偏好
不进入作品事务历史。见[内存与恢复契约](architecture-contract.md)。

## 工程容器与资源模型

正式可编辑工程使用 `cell-document-project` v3。Desktop 以 `.cell/` 目录容器持有
Bootstrap、原子 HEAD 和数据段，Web 用已登记工程的浏览器存储承载同一文档格式。
打开时检查项目提交点和有界日志；具体文档通过目录按需读取。版本及 Native 离线工具见
[格式基线](format-baseline.md)。核心身份和生命周期如下：

| 对象 | 含义 |
| --- | --- |
| `ProjectId` | 工程稳定身份 |
| `AssetId` | 资源稳定身份；重命名和移动后不变 |
| `AssetRevisionId` | 一次不可变资源版本 |
| `BlobId` | 按 SHA-256 内容寻址的二进制对象 |
| `ProjectRevision` | 当前项目会话的乐观并发版本 |
| `ProjectChangeSet` | 一次原子、可撤销的项目修改 |
| `ProjectCheckpointId` | 一组一致资源状态的持久检查点 |
| `WorkingCopy` | 尚未形成永久资源版本的领域编辑状态 |
| `Tombstone` | 可由历史恢复的已删除资源或目录信息 |

Project Browser 的资源路径是目录投影，不是可以替代工程提交的 `Content/` 源树。
`.cellpack` 用于作者资源交换，`.cellapp` 用于发布运行，两者均不是可直接编辑的工程；
`.cellarchive` 是规划的工程归档。可重建 `cache://` 不作为权威项目数据。

资源内核、工程布局和加载目标分别见[文档与资源管理系统](document-resource-system.md)与
[工程容器格式](project-container-format.md)。

## 统一编辑器与 Project Browser

`app/cell_editor` 是当前 Blueprint、UI 和 Scene 的统一正式组合根：

- Bottom Panel 中只有一个 `ProjectBrowser`；
- Primary Side Bar 显示当前领域的 Blueprint Members/Palette、UI Hierarchy 或 Scene Hierarchy；
- Secondary Side Bar 用作 Inspector；
- EditorRegistry 按 `AssetKind` 将资源路由到 Blueprint、UI、Scene/Prefab 或通用 Inspector；
- 所有编辑器共享项目会话和目录权威，Undo/Redo 按文档会话定位；
- Native 项目 Future 在线程执行器中完成，Web 使用 `spawn_local`，Controller 通过统一队列轮询结果。

以下 Project Browser v2 清单保留早期工作台的对照范围，不是当前能力表。该阶段已提供：

- 可分别显隐的 Source Tree 与 Asset View；
- 两列同显时，Tree 只显示 source 与目录，Asset View 显示 CurrentLocation 的直接子项；
- 面包屑、前进、后退和向上导航；
- Tiles/List 视图和共享多选；
- Asset View 按可见范围绘制并支持键盘滚动定位；当前目录查询返回目录骨架和直属资源；
- 单击只选择，双击或 Enter 才进入目录或打开资源；
- 内联重命名、两阶段删除、右键菜单和程序化 Duplicate/Drop/Import Action；
- 同一 Browser 实例在 Bottom Panel 与 Workbench 最大化几何之间切换；
- 多 source、Library/Package origin 和只读 capability 数据模型。

当前尚未闭环：

- 真实指针拖放、全局 DragPreview 和外部文件接收；
- 搜索、真实缩略图和用户可调缩略图尺寸；
- Library/Package 的实际后端、发布、版本解析和挂载；
- 大目录分页、增量子树查询和跨启动完整 Workbench/Panel 几何持久化。

当时 Desktop/Web 的目录投影遍历 Catalog，Remote 从完整缓存快照裁剪。可见范围绘制与
底层查询复杂度仍须分别验证，不能从此旧记录推断当前分页成本。
详细行为见[项目会话、单一 Project Browser 与统一事务系统](project-session-explorer.md)和
[Project Browser 产品规范](../product/ui/project-explorer.md)。

## EUI、输入与渲染边界

EUI 使用 retained state。Widget 拥有交互与表现状态，`UiScene` 负责焦点、命中、Overlay、事件路由、
布局、脏标记和 Mesh 生成。UiAction 若仍携带键鼠映射，只是输入适配内部协议；应用用例消费
经过解释的设备无关意图，不从绘制几何反推业务操作。以下为需要收敛的职责数据流，存量缺口见上述记录。

```mermaid
flowchart LR
    Platform["winit / Browser Events"]
    Input["input::UiInputFrame"]
    Runtime["eui::UiRuntime / UiScene"]
    Actions["UiAction / 窄输入适配"]
    Intent["设备无关意图"]
    App["应用用例 / 统一 Project Command"]
    Mesh["cell_graphics::UiMesh"]
    Render["render / UiMeshRenderer"]
    GPU["wgpu Device + Surface"]

    Platform --> Input
    Input --> Runtime
    Runtime --> Actions
    Actions --> Intent
    Intent --> App
    App --> Runtime
    Runtime --> Mesh
    Mesh --> Render
    Render --> GPU
```

职责边界：

- `input` 提供语义 Action 与有序 UI 输入；归一化设备事件只供输入路由/适配内部消费，不拥有作品命令；
- `eui` 不拥有 ProjectSession、领域文档或平台窗口；
- `eui_components` 只消费 ViewModel 和输出 Action，不直接依赖领域服务；
- `cell_graphics` 拥有 CPU 二维绘制数据与共享 SVG 后端，不依赖 Widget、GPU 或项目事务；
- `cell_icons` 拥有图标引用、包与准备策略，依赖 graphics；应用选包，EUI 管理图集绑定；
- `eui_winit` 拥有窗口、IME、剪贴板、帧调度、Surface 和 GPU 提交装配；
- `render` 拥有 GPU 上下文、场景和绘制资源，不拥有项目持久化和编辑器业务规则；
- `blueprint_editor`、`ui_editor` 和 `scene_editor` 保持平台无关，不创建窗口或 wgpu Surface。

共享 SVG 已有受限光栅与矢量输出，矢量支持有界线性/径向渐变；render 在原绘制位置合成局部
MSAA 结果。小尺寸注册 UI 图标继续使用 EUI 光栅图集；这不意味着任意 SVG 特性或多来源实时
准备调度已经完成。能力、预算与显式拒绝范围见 [graphics](../../graphics/README.md) 和
[render](../../render/README.md)。

## 语义层与 Agent 边界

`cell_semantics` 是人类 UI、测试、自动化和大模型共享的跨领域协议。领域模型仍然拥有业务规则，
语义层只提供稳定引用、快照、Affordance、类型化 Action、Diff 和 Diagnostic。

需要审阅后提交精确候选时，调用链为：

```text
query_domain / affordances
  -> prepare_command(expected_revision)
  -> review preview / diff
  -> apply_prepared
  -> diff / undo / trace
```

`dry_run` 仍是仅校验入口，不是后续提交令牌。`apply_prepared` 消费已准备候选，并重新核对版本、
当前授权与相关状态；不能把“曾经检查通过”当成现在可以无条件写入。

Blueprint、UI 和 Scene 通过领域 Adapter 接入 ProjectSession。Agent 不应通过屏幕坐标、显示文字、
私有字段或直接文件写入修改系统；它必须使用权限过滤后的语义快照和受约束 Action，并接受与人工操作
相同的权限、Revision、事务和审计边界。

当前已建立公共语义协议和领域接入基础；独立的生产 Agent 编排、长期记忆、任务 Graph、评测和远程
工具治理尚未形成正式 Workspace crate，应由应用层在语义与权限边界之上逐步装配。

详见[Cell 语义系统](semantic-system.md)。

## Runtime Control 与 Console

`cell_core::control` 是运行时设置、只读观测量和注册命令的唯一控制语义来源。设置按来源层合成：

```text
Default < Project < Platform < User < CommandLine < Session < CodeOverride
```

Core 负责稳定 Setting/Command ID、约束、权限、结构化请求/响应、事件和设置快照交接，但不执行文件
I/O、网络传输、任意 Shell 或 UI。

`cell_console` 是平台无关的交互前端，负责脱敏历史、补全、输出、搜索、过滤和会话目标；
`eui_components::ConsoleDrawer` 提供服务无关的 EUI 表现，`arena/console` 和
`arena/cell_eui_console` 提供验证入口。`eui_control` 当前提供 Control 到宿主帧策略的正式适配。

远程 Control 协议、认证、限流和 WebSocket 传输仍处于目标设计阶段；不得绕过 Core 权限，也不得提供
任意系统 Shell。详见[运行时控制系统](runtime-control.md)和[Cell Console 系统](console-system.md)。

## 平台实现

| 平台 | 项目与存储 | UI/窗口 | 当前边界 |
| --- | --- | --- | --- |
| macOS | 原生 `.cell/` Workspace、DesktopFsStorage、进程级单写者租约 | winit + wgpu；原生全局菜单；原生辅助窗口 | 首要 Desktop 交互基准，重点验证触控板、IME、窗口与菜单 |
| Windows | 与 macOS 共用 Desktop 项目、Widget、命令和多窗口协议 | EUI Title Bar Menu、系统标题栏、原生辅助窗口 | 不从“非 Web”推断 macOS 专属菜单能力 |
| Web | IndexedDB 逻辑 ProjectId、WebStorage、OPFS 镜像/回退、Web Locks 与 generation channel | 单 Canvas；EUI Title Bar Menu；`spawn_local` | 不拥有可复用的原生目录路径；Floating View 请求保留在原 Group |
| Remote Project | `RemoteProjectStoreProvider`、HTTP REST v1、统一 Session 缓存 | 复用当前应用 UI | 客户端协议和 HTTP 实现已完成；生产服务、账户和部署地址尚未接入 |

Desktop 与 Web 共享领域文档、项目命令、EUI 组件和编辑器逻辑；平台差异必须留在 Provider、Session、
Transport 或 Host Adapter 内。具体能力矩阵见[平台模型](platform-model.md)，远程项目协议见
[远程项目 Gateway 与会话协议](remote-project-gateway.md)。

## 2026-09 成熟度快照

以下列出早期系统集成的历史范围，不用于判断当前功能或支持平台；现在从[各模块与契约入口](README.md)查证。

| 范围 | 当时状态 | 当时结论 |
| --- | --- | --- |
| 类型化 ID、权限、虚拟存储 | 已实现 | 已形成低层基础 crate 和明确反向依赖禁令 |
| Resource Catalog、Blob、Revision、ChangeSet、History、Checkpoint | 已实现基础 | 高级迁移、派生产物、发布包和大文件分块仍需继续完善 |
| Desktop ProjectSession | 已实现 | 支持可写会话、Registry、单写者租约、事务、历史和外部变化检测；平台失败见审查记录 |
| Web ProjectSession | 已实现基础 | IndexedDB/WebStorage、Web Locks、generation channel 与统一异步调用已接入 |
| 远程 Project 客户端 | 已实现客户端 | REST v1、错误映射和 Session 缓存已建立；生产服务未部署 |
| Blueprint/UI/Scene Project Adapter | 已实现基础 | 已接统一 Session；各领域完整编辑体验仍持续演进 |
| `app/cell_editor` 统一组合根 | 已实现基础 | 一个 Session、Browser、History 和 EditorRegistry 已接通 |
| Project Browser v2 | 已实现核心 | 导航、多选、重命名、删除、上下文菜单、状态恢复及可见范围绘制已接入；真实 DnD、搜索、缩略图和分页未完成 |
| EUI retained runtime 与 wgpu 宿主 | 已实现基础 | 布局、事件、Overlay、焦点、Mesh 缓存和平台宿主持续优化 |
| 图标包与 EUI 资源准备 | 已实现首期 | 共享源包、注册、光栅缓存及产品控件接入；真实 DPI、视觉和交互需单独验收 |
| CPU graphics 与可缩放 SVG | 已实现受限路径 | 共享规范化、紧凑几何、缓存、有界渐变和局部 MSAA 合成已接入；严格 SVG 范围、多来源调度及平台 GPU 验收仍有边界 |
| Runtime Control 与本地 Console | 已实现基础 | Core、ConsoleSession、终端和 EUI Drawer 已有；远程控制未实现 |
| 语义协议与 Agent 接口基础 | 已实现协议 | 领域 Action 与 Diff 基础已建立；生产 Agent 编排和评测体系未完成 |
| `.cellarchive` / `.cellpack`、Library 挂载 | 规划中 | 类型和目标边界已定义，完整发布与挂载协议尚未落地 |
| 多用户实时协作 | 规划中 | 当前采用单写者和 Revision 冲突模型，不宣称实时协作能力 |

## 不可破坏的模块边界

- `cell_id` 不依赖其它 Cell crate。
- `cell_permission` 只依赖 `cell_id`；不包含登录、网络、存储或领域词汇。
- `cell_storage` 不拥有 Asset、Revision、权限或领域格式。
- `cell_semantics` 不执行领域操作，不依赖 UI、存储、权限或应用。
- `cell_core` 只依赖 ID 与权限基础，不反向依赖数学、UI、渲染、Blueprint 或平台 API。
- `cell_graphics` 依赖 math，拥有 CPU 二维绘制与共享 SVG；不拥有 Widget、GPU 或项目事务。
- `cell_icons` 依赖 cell_graphics；共享图标源在 `icons/`，稳定 key 不等于文件路径；
  EUI 拥有图集绑定，应用拥有包选择，设计快照不参与运行时加载。
  graphics 抽取后的约束见 [ADR-0026](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0026-cpu-graphics.md)，不再沿用首期“零 Cell 依赖”描述。
- `db` 可以持久化权限策略，但不拥有 ProjectSession、活动编辑器、Widget、网络或领域执行。
- `cell_project` 不依赖 EUI、渲染、应用或 Blueprint/UI/Scene 具体实现；领域能力通过 Adapter 注入。
- `blueprint` 不依赖 `blueprint_editor`；运行时图不引用画布表现类型。
- `eui_components` 不依赖 `eui_winit`、领域服务、`app/*` 或 `arena/*`。
- `blueprint_editor`、`ui_editor` 和 `scene_editor` 不拥有窗口、Surface 或平台事件循环。
- `app/*` 是依赖装配和平台生命周期的唯一组合层。
- 正式 crate 不依赖 `arena/*` 或 `examples/*`；试验成熟后先提升到正式 crate，再由应用组合。
- 共享代码默认保持 Desktop 与 `wasm32-unknown-unknown` 兼容；平台专属能力必须使用窄 `cfg` 隔离。

新增跨 crate 依赖前，必须同时更新[依赖规则](dependencies.md)，说明责任归属、替代方案和
Desktop/Web 影响。

## 验证边界

先按[构建预检](../development/build-and-test.md)确认仓库工具链的 rustfmt/clippy 已安装。
基础验证命令：

```bash
python3 scripts/check_docs.py
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings
cargo test --locked --workspace --all-targets
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
git diff --check
```

验证声明必须区分：

- Native/Wasm 编译是否通过；
- 自动化测试是否通过；
- Desktop 窗口或浏览器页面是否真实启动；
- GUI 视觉和交互是否实际检查；
- 生成物、持久化文件和恢复路径是否验证。

原生编译不证明 Web 可用，wasm 编译不证明浏览器页面完成加载，进程启动也不证明 GUI 交互正确。
构建与测试要求见[构建与测试](../development/build-and-test.md)。

## 详细文档

- [模块边界](module-boundaries.md)
- [依赖规则](dependencies.md)
- [CPU 二维绘制与 SVG](../../graphics/README.md)
- [CPU graphics 所有权 ADR](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0026-cpu-graphics.md)
- [图标资源与 EUI 接入](../../icons/README.md)
- [图标资源注册与准备 ADR](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)
- [平台模型](platform-model.md)
- [统一 ID 系统](id-system.md)
- [统一权限系统](permission-system.md)
- [跨平台存储系统](storage-system.md)
- [文档与资源管理系统](document-resource-system.md)
- [项目会话、单一 Project Browser 与统一事务系统](project-session-explorer.md)
- [远程项目 Gateway 与会话协议](remote-project-gateway.md)
- [Cell 语义系统](semantic-system.md)
- [运行时控制系统](runtime-control.md)
- [Cell Console 系统](console-system.md)
- [架构决策记录](../adr/README.md)
- [2026-09-07 项目结构与可靠性审查](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-project-review-2026-09-07.md)
