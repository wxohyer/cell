# 模块边界

所有 Editor 的 Input、Command、Draft、Project/Document 和 Storage 边界以
[强制契约](architecture-contract.md)为准。以下模块职责不授予任何作品写入旁路。

## 正式模块

| 模块 | 负责 | 不负责 |
| --- | --- | --- |
| `cell_id` | 持久 ID 格式、类型化包装、解析、序列化和生成器 | 领域对象目录、内容存储和运行时句柄分配 |
| `cell_semantics` | 稳定语义引用、快照、Action、Diff、Diagnostic 和 Provider 协议 | Blueprint、Widget、AST 业务规则、权限判定和事务执行 |
| `cell_permission` | 身份上下文值类型、能力、作用域、策略、角色关系、权限判定与审计格式 | 登录、网络、持久化、加密和领域语义 |
| `cell_storage` | 虚拟路径、字节读写、范围读取、原子替换和平台存储后端 | Asset、版本、权限和领域格式 |
| `cell_project` | 项目会话契约、Desktop/Web 会话、资源事务与恢复、单写者租约、领域 Adapter 和 Explorer 投影 | UI、平台窗口、具体领域规则 |
| `cell_graphics` | CPU 二维绘制协议、UI Mesh 与 SVG | Widget、GPU 生命周期、图标目录、三维模型 |
| `math` | 数学类型、几何与通用算法 | 窗口、GPU 生命周期、编辑器状态 |
| `cell_icons` | 图标包、分类与稳定引用、注册校验、SVG/PNG CPU 光栅化与缓存预算 | Widget、GPU、文件或网络加载、项目资源事务 |
| `cell_core` | ECS、系统设置、注册命令、来源层、设置快照交接、权限调用、请求/响应与控制事件 | UI、渲染、网络、文件 I/O 或领域命令 |
| `cell_console` | Console 会话、脱敏输入历史、补全、输出、过滤和展示模型 | 设置/命令注册、权限、UI Widget 和网络传输 |
| `blueprint` | 运行时图、节点语义、执行、调试接口 | 画布交互和节点绘制 |
| `db` | 工程模型、事务、历史与持久化 | Blueprint 执行或渲染 |
| `input` | 输入采集、Context、Action、Trigger 和帧快照 | 业务命令和窗口布局 |
| `eui` | Widget、布局、事件传播、样式和 UI 绘制描述 | 应用业务状态和 Blueprint 执行 |
| `eui_components` | 应用级复合 Widget、展示 ViewModel 和共享工作区结构 | 领域服务、命令执行、平台生命周期和 GPU 提交 |
| `eui_project` | 项目快照到 EUI 展示模型、Explorer 集成适配 | 领域语义、三编辑器页面布局、独立事务历史 |
| `eui_control` | Control 命令到 EUI 宿主帧策略的适配与原子状态交接 | Widget、窗口循环、GPU 提交和任意 Shell |
| `eui_winit` | EUI 桌面窗口、InputFrame、帧调度、IME 和 GPU 提交装配 | Widget 语义和应用业务状态 |
| `render` | GPU 上下文、UI、图集、规范三维资源预览和绘制流程 | 工程持久化和编辑器业务规则 |
| `blueprint_editor` | 可视图状态、选择、连接校验和运行时图编译 | 平台事件循环和 GPU surface |
| `blueprint_definition` | 纯作者 DTO、稳定 Definition/Graph/Node/Pin ID 与结构预算 | Project、Widget、运行状态、图编译 |
| `ui_editor` | UI 作者文档、稳定 Widget ID、层级、属性、绑定和编码 | Workbench 布局、平台事件循环和 GPU surface |
| `cell_3d` | Scene/Prefab 与静态资源文档、稳定 ID、纯校验和只读实例展开 | 项目写入、编辑器、GPU、来源格式 SDK |
| `cell_3d_tools` | 三维来源 bytes/resolver 转换、预算和身份 sidecar、逐块 Sink 输出 | 项目/Catalog/Head、原生文件系统、UI、GPU |
| `scene_editor` | Scene/Prefab Project Adapter、语义发现与 Action、来源转换接入和项目错误映射 | 第二份文档内核、ECS World、渲染图、GPU、窗口和旧 Scene 兼容 |
| `cell_editor_protocol` | 跨 Host 共享线格式、格式注册清单与标准 MCP (2025-11-25) JSON-RPC stdio 传输骨架 | 项目会话执行、领域编辑器、GUI、渲染、音频与窗口 |
| `cell_editor_host` | 零 GUI/GPU 的正式 `ProjectSession` 装配、自动化引擎、无窗口宿主 `HeadlessHost`、发布/交换/恢复服务与可插拔运行驱动接口 | `wgpu`、`render`、`pathtrace`、`eui_winit`、`rfd`、`cell_audio`、GUI 前端与 `wasmtime` |
| `animation` | UI/渲染无关的曲线、补间、序列、目标绑定和按帧调度 | Widget、窗口和应用主循环所有权 |
| `cell_perf` | 性能样本、统计摘要和报告格式 | UI、GPU、场景与应用生命周期 |

## 已接受的目标模块

以下模块或职责迁移尚未反映在当前 Cargo workspace 中，不能作为现有 API 使用：

| 模块 | 目标职责 | 不负责 |
| --- | --- | --- |
| `cell_control_remote` | Control 协议、连接、认证适配、订阅、限流和传输 | 领域状态直接修改、TLS 托管和任意 Shell |

- `cell_id` 是新的最低层基础节点，不依赖其它 Cell crate；
- `cell_permission` 只依赖 `cell_id`；
- `cell_storage` 不拥有资源或权限语义；
- `cell_core::control` 已依赖 `cell_permission`，不再拥有通用权限算法；
- `cell_core::control` 只生成和应用设置快照，实际文件或浏览器持久化属于适配层；
- `db` 持久化权限策略，但把判定委托给 `cell_permission`；
- Blueprint、场景等模块声明自己的能力和资源适配，基础模块不硬编码领域词汇。

详细设计见[统一 ID 系统](id-system.md)、[统一权限系统](permission-system.md)、
[跨平台存储系统](storage-system.md)、[文档与资源管理系统](document-resource-system.md)
、[项目会话、单一 Explorer 与统一事务系统](project-session-explorer.md)和
[Cell Console 系统](console-system.md)。

## 图标资源边界

`icons/` 是共享图标的正式运行时源目录。`cell_icons` 依赖 `cell_graphics` 的共享 CPU SVG 后端；清单记录
稳定 key、分类、来源、许可证、颜色模式、默认尺寸与变体，应用通过字节回调装载图标包并
显式注册。分类和源文件路径可以调整，已发布的 key 不随之改变。

`eui` 依赖注册机制，在 Scene 绘制前收集当前控件与活动子树的图标请求，按逻辑尺寸和
设备像素倍率准备光栅并绑定到该图集。Widget 只持有 `IconRef`，Renderer 只消费已准备的
图像；解析器和注册表不进入 GPU 层。`Icon`、`TreeView`、`TabView` 及
`eui_components::ActivityBar` 已接入；SideBar、ViewGrid 与 Workbench 负责在页面转移和
拖动浮层中保留引用，不复制注册表。

小图标保留光栅路径；画布由同一注册表取得默认设计源，经 graphics 有界三角化、render 局部
MSAA 准备后按 UI 原顺序合成。旧 SVG 与 UiMesh 已从 math 迁入 graphics；直接 SVG 控件
仍保留兼容行为。三维 Scene/Prefab 内核现由 cell_3d 拥有；其余资源与渲染按三维实施计划推进。
设计目录保存评审与版本快照，不是第二份运行时源。具体 API 和限制见
[Cell Icons](../../icons/README.md)与[图标资源 ADR](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)。

## 组合与实验

- `app/*` 可以依赖正式模块，负责窗口、平台生命周期和模块装配。
- EUI 应用复用 `eui_winit` / Input Host；原始平台事件不穿过宿主接口。`InputFrame` 中归一化的
  UI 子输入只供路由与窄输入适配使用，Editor 用例只接受设备无关意图；不以 app crate 为整体豁免。
- `app/*` 和 `arena/*` 可以依赖 `eui_components`；`eui_components` 只通过 ViewModel
  接收展示数据，不依赖应用、Arena、领域服务或平台宿主。
- `arena/*` 用于探索和回归验证；正式模块不得反向依赖它。
- Cell Editor 与 Scene Workbench 在应用内组合 `SceneResourceSnapshot`、`render::three_d` 和通用
  `ImageViewport`：前者经同一 ProjectSession 加载授权快照，render 只消费规范数据，
  控件报告的逻辑像素/手势仍需经窄输入适配解释为导航或编辑意图，不应直接作为上层用例协议。
  GLB 对话框属于组合根的 Host Adapter；无外部依赖 GLB 的有界校验、独立导入身份、
  候选路径前缀和清理由 `scene_editor` 共享流程负责，不增设项目写入入口。
  正式 Cell Editor 通过同一 `ProjectTaskHost` 执行跨平台 Scene 读取与修改；完成事件绑定
  Project/Scene/请求代次，已发布修改即使随后切换 Scene 也必须消费其项目 Diff 和历史。
- 实验成熟后应先迁移实现和测试，再由正式模块对外暴露稳定 API。

## Core 边界

- 使用 ECS 或 Control 的模块按职责依赖 `cell_core`，纯算法不强制依赖；`cell_core` 不反向依赖高层 crate。
- `cell_core` 不使用 `math`、`eui`、`render`、`blueprint`、Winit、wgpu 或网络类型。
- 通用控制机制位于 `cell_core::control`；`render.*`、`blueprint.*` 等具体注册内容由
  对应领域 crate 定义，并由应用组合根完成注册。
- Console 是控制系统的一种前端。终端、EUI、远程和自动化测试共享同一个结构化 API。
- 系统命令只调用已注册处理器，不提供任意操作系统 Shell。

## 编辑器边界

```mermaid
flowchart LR
    UI["Input 语义意图"] --> Command["统一 Project Command"]
    Command --> Editor["Project 托管的可视图 Document"]
    Editor --> Compiler["compile_runtime_graph"]
    Compiler --> Runtime["Blueprint runtime graph"]
    Editor --> Shape["Shape 只读表现"]
    Runtime --> Result["日志、消息与调试状态"]
    Result --> UI
```

- `blueprint_editor` 提供可视图模型、校验与编译；Project 托管的 Document 是作品权威。Editor 可以拥有
  选择、画布导航与 Interaction Draft，但不能另存作者正文、历史或作品 Revision。
- Shape 根据状态绘制，不保存另一份业务真相。
- Runtime 只执行编译后的图，不直接读取 UI 控件状态。
- 平台事件循环负责推进输入、时间和重绘，但不拥有领域语义。

三维来源接入由 `scene_editor → cell_3d_tools` 调用纯转换器，并通过
`cell_project` 正式端口暂存/准备原子候选图；`scene_editor → cell_storage` 仅复用
OperationContext 的预算和取消权威。工具库复用 `db` 的 BlobId 和 `cell_id` 的稳定 ID，不依赖 project，也不获得项目字节存储或原生路径能力。

`render → cell_3d` 消费静态资源、只读投影与安全解码，不依赖 `scene_editor`、
`cell_project` 或具体来源 SDK。应用通过 `SceneRenderSource` 提供一次调用内冻结的授权快照；
GPU 层验证完整资源身份及 pin，不查询实时 Head。测试专用 `render → db/cell_id` 用于规范
Blob 与可重复身份 fixture，不授予正式绘制代码项目 I/O 能力。
