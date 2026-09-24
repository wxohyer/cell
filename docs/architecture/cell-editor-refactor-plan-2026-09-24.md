# Cell Editor 按功能模块重构方案

> 状态：**第二版，待用户审核；尚未实施代码迁移**。2026-09-24，基线 `main@08fae7fa`，
> 起始工作区干净。本版替代同路径的上一版：模块边界以**编辑器功能**为中心，不再以
> Controller 的运行链路作为一级拆分原则。上一版可从 Git 历史查看。

## 目标与判断

`cell_editor` 最终是**启动、装配和工作区总控制器**：创建唯一项目会话，初始化 EUI/渲染
Host，注册功能模块，管理 Workbench、文档页签、菜单、跨模块路由和平台生命周期。它不再
直接实现 Blueprint、UI、Scene 的画布/Inspector/Hierarchy，不再直接实现资源浏览和各类
资源预览。一个编辑器的功能、声明式界面、交互状态、命令翻译和测试应能在自己的模块中
被完整定位；共用机制只抽一次。

这不是把 9 万行代码按文件名搬家。迁移后的可观察标准是：新增一个 Blueprint 属性控件只
改 Blueprint 前端的 XML/CSS、绑定与领域命令映射；新增一种资源预览主要改预览模块及
注册信息；`cell_editor` 只增加一次装配或路由声明。现有
[ProjectSession 唯一作品权威](editor-interaction-command-contract.md)和已批准的
[内存优先施工门禁](editor-memory-first-authoring-proposal-2026-09-23.md)继续成立。

## 当前功能实际在哪里

| 功能 | 现有核心 | 仍留在 `app/cell_editor` 的前端代码与后果 |
| --- | --- | --- |
| Blueprint | [`blueprint_editor`](../../blueprint_editor/README.md) 已有作者图、Pin、语义、编译和 Project Adapter；Cargo 不依赖 EUI/render。 | `blueprint_surface.rs`、`blueprint_paint.rs`、`blueprint_palette.rs`、`blueprint_actions.rs`、`blueprint_runtime.rs`、`project_controller/blueprint_author.rs` 等实现画布、绘制、库、交互和回显；`blueprint_surface.rs` 约 6,222 行。 |
| UI | [`ui_editor`](../../ui_editor/README.md) 已有布局作者文档、Slot、语义操作和 Project Adapter；虽依赖 EUI 校验布局，不拥有运行 Widget/GPU。 | `ui_author_view.rs`、`ui_author_preview.rs`、`ui_widget_palette.rs`、`project_controller/ui_author.rs` 实现画布、层级、组件库、Inspector、预览和 Draft；`ui_author_view.rs` 约 5,503 行。 |
| Scene/Prefab 作者编辑 | [`scene_editor`](../../scene_editor/README.md) 已有 Scene/Prefab Adapter、编辑准备、导入、只读资源快照；[`cell_3d`](../../three_d/README.md) 拥有正文。`scene_editor` Cargo 不依赖 EUI/render。 | `scene_ui.rs`、`scene_preview.rs`、`scene_interaction.rs`、`scene_gizmo.rs`、`scene_tools.rs`、`scene_display.rs`、`scene_effects.rs`、`scene_execution*.rs` 与 Controller Scene 分支实现视口、Inspector、Gizmo、运行和工具。 |
| 资源浏览 | [`eui_components::ProjectBrowser`](../../eui_components/src/project_browser/mod.rs) 是纯展示 Widget；[`eui_project`](../../eui_project/README.md) 转换 Project 快照。 | `ui.rs:446–560` 解释 Browser Action，`project_controller.rs` 管导航/选择/项目命令，缩略图兴趣、文件选择及导入/导出分散在多处。已有基础不能直接当作独立资源浏览功能模块。 |
| 资源预览 | [`scene_editor::AssetResourceSnapshot`](../../scene_editor/src/asset_resource_snapshot.rs) 和 `resource_cache` 负责授权资源图/共享 CPU 块；`render` 有 GPU 绘制基础。 | 图片、模型/高斯、材质、特效的读取、解码、页签、工具、GPU 资源分别散在 `project_controller/*previews.rs`、`*_document.rs`、`*_preview.rs`、`asset_thumbnail.rs` 和 `editor_documents.rs`。 |
| 通用工具 | [`eui_components::ViewportTools`](../../eui_components/src/viewport_tools.rs) 已有通用浮动容器与声明式 `<Content>/<Tools>`。 | [`editor_toolbar.rs`](../../app/cell_editor/src/editor_toolbar.rs) 仍是 app 私有的无领域宽度约束/按钮样式包装；四种文档工具栏由 [`EditorDocuments`](../../app/cell_editor/src/editor_documents.rs) `:240–465` 逐个 `push` 创建。 |

总 Workbench 已由 [`cell_editor.eui.xml`](../../app/cell_editor/ui/cell_editor.eui.xml) 和 CSS
声明，但 XML 中仍硬编码三个领域的 SideBar/Scene Inspector；动态文档的画布包装、工具条
和预览页则主要由 `EditorDocuments` 用 Rust 构造。因此“已有声明式 UI”不等于每个编辑器
都能独立看清自己的界面结构。

`EditorKind::Prefab` 虽在 [`editor_registry.rs`](../../app/cell_editor/src/editor_registry.rs)
路由，但 `project_controller.rs:3652–3685` 不把它列为可打开文档，
`editor_documents.rs:222–465` 也没有 Prefab `Surface`。**Prefab 预览是待新增能力，
不能写成现有预览的搬迁。**只读 Prefab 预览归资源预览模块；Prefab Definition 的作者编辑
仍归 Scene 编辑器前端，二者状态和命令分开。

## 目标模块图与所有权

推荐保留现有三个**无窗口领域核心 crate**，新增各自的**前端 library crate**。直接把
EUI/wgpu/窗口实现塞进 `blueprint_editor`、`ui_editor`、`scene_editor` 会破坏现有无窗口
命令测试与依赖约束；也不把旧独立可执行编辑器应用重新建回来。
从产品和目录导航看它们仍分别是一个 Blueprint/UI/Scene 功能模块；“核心 + 前端”是每个
模块内部的依赖分层，不让用户面对两套编辑器或两套命令。

```mermaid
flowchart TD
    APP["cell_editor<br/>启动/装配/Workbench/唯一 Session/平台 Host"]
    BPV[blueprint_editor_frontend]
    UIV[ui_editor_frontend]
    SCV[scene_editor_frontend]
    BR[resource_browser]
    PV[asset_preview]
    SH[editor_ui_shared]
    COMP[eui_components]
    BP[blueprint_editor]
    UI[ui_editor]
    SC[scene_editor]
    PJ[cell_project]
    APP --> BPV
    APP --> UIV
    APP --> SCV
    APP --> BR
    APP --> PV
    APP --> PJ
    BPV --> BP
    BPV --> SH
    UIV --> UI
    UIV --> SH
    SCV --> SC
    SCV --> SH
    BR --> PJ
    BR --> COMP
    PV --> PJ
    PV --> SC
    PV --> COMP
    SH --> COMP
    SH --> PJ
    COMP --> EUI[eui]
```

| 目标 crate / 层 | 明确负责 | 明确不负责 |
| --- | --- | --- |
| `blueprint_editor_frontend` | 蓝图画布、节点/Pin 绘制与命中、Hierarchy、Palette、Inspector、Draft、运行控制、领域 Action→Project Command、回执投影、自己的 XML/CSS 与测试。 | 持久化、独立 Undo、窗口主循环、第二 ProjectSession。 |
| `ui_editor_frontend` | UI 设计画布/保留式预览、组件库、层级、Inspector、Slot 拖动 Draft、预览输入桥、领域命令映射、自己的 XML/CSS 与测试。 | 第二份 LayoutDocument 权威、Project 发布、Workbench 外壳。 |
| `scene_editor_frontend` | Scene/Prefab Definition 画布、Hierarchy、Transform/Gizmo、材质与特效 Inspector、播放和相机视图、领域命令映射、自己的 XML/CSS 与测试。 | `cell_3d` 正文、独立资源存储、全局 GPU 提交；只读 Prefab 资产预览另归 `asset_preview`。 |
| `resource_browser` | Project Browser 功能组合：授权投影、目录导航/选择、资源操作意图、浏览状态、可见缩略图兴趣、资源包操作入口；复用现有 EUI Widget 和 `eui_project` 转换。 | 创建第二 ProjectSession、系统文件选择器、场景投放规则、缩略图生成、Project Undo。 |
| `asset_preview` | 图片、Model/PBR/Gaussian、Material、Effect 预览文档与缩略图；后续 Prefab 只读预览；版本化读取/解码、播放/逐帧和有预算的 CPU/GPU 驻留。 | 作品修改、GPU Device/submit 所有权、浏览器导航。 |
| `editor_ui_shared` | 动态声明式子树挂载、文档/ViewId/回执生命周期合同、共用选择/焦点/输入租约及纯 UI 适配；只放三编辑器都真正复用的机制。 | 三领域字段 schema、Gizmo/相机算法、文件格式、项目会话所有权。 |
| `eui_components` | 下沉通用 `EditToolbar`，保留既有 `ViewportTools`、`ProjectBrowser` 等复合 Widget；各前端复用 EUI 的基础 TreeView/Inspector。 | `scene-save` 等命令含义、领域节点、权限、Project Command、GPU 绘制。 |
| `cell_editor` | 启动、Native/Web Host、唯一 `ProjectSessionHandle`、模块注册与 AssetKind 路由、Workbench/Tab/ToolView、全局菜单与跨模块意图、统一帧预算和 GPU submit、整体集成测试。 | 各编辑器内部 Widget 树、领域编辑规则、Browser 导航细节、预览器实现。 |

应用用一个编译期模块注册表装配上述功能，**首期不做动态插件系统**。各模块贡献支持的
AssetKind、文档/工具视图工厂、声明式模板、命令/菜单描述和领域 Adapter；Shell 注入同一
`ProjectSessionPort`、项目身份、任务/存储 Host 及 GPU 帧接口。它只路由模块发出的
“打开资源、请求文件选择、拖入当前文档、执行项目命令”等类型化意图；处理仍由目标模块和
统一 Project Command 完成。模块不得反向依赖 `app/cell_editor`，不得各自打开可写项目。

`resource_browser` 与 `asset_preview` 不直接双向依赖：Browser 只发
`ThumbnailInterest(ProjectId, AssetId, version, size)` 并接受已授权缩略图回执；
Shell 将该请求交给预览模块。Browser 向 Scene 拖资源只输出冻结的资源身份和落点意图；
Scene 模块在释放时复核项目、资源、权限和场景版本。导入/导出文件选择仍由 Host 提供，
包格式及正式写入复用 `cell_project`。
目前 `ProjectBrowser` 的右键菜单仍内置“导入 3D/资源包”等产品项；迁出时应先保留行为，
随后由资源浏览功能模块向纯 Widget 注入类型化菜单项和能力状态，避免 `eui_components`
继续累积领域规则。

预览模块复用 `scene_editor::AssetResourceSnapshot`、既有共享 `ResourceCache` 和 `render`
的 `DeviceResources`，不复制第二份缓存或另创 wgpu Device。当前 `scene_editor` 核心不
依赖预览前端，因此 `asset_preview → scene_editor` 没有循环；若以后 Scene 前端也要直接
依赖预览模块，先将共享资源快照/缓存提升到中立读取层，再建立新边。打开的文档保留受预算
约束的资源引用，隐藏只暂停动画和帧准备；关闭最后引用、预算驱逐或设备丢失时回收/重建。
CPU 块命中仍需对当前项目、资源版本、权限和请求 generation 重新授权。

## 声明式 UI 的落地方式

Shell XML 只声明 Workbench、全局菜单、文档网格及可挂载的 ToolView/Inspector Host；
Blueprint/UI/Scene 及资源预览分别在自己的 crate 内维护 `ui/*.eui.xml`、`ui/*.eui.css`。
每个模板至少能看清画布容器、工具条、Hierarchy/Palette、Inspector 行、状态区的层级；
领域画布和 GPU 视口仍作为**自定义叶 Widget**，不强迫 XML 绘制节点或三维画面。

现成 EUI 已有 `UiDocument::parse`、`StyleSheet::parse`、`UiDocument::build_with_theme`、
`BuildOutput::take_root/id/commands/apply_bindings`，可将模块模板构成 Widget 子树，插入同一
`WorkbenchViewGrid`/`SideBarHost`。不在每个模块另建 `UiRuntime/UiScene`。先在
`editor_ui_shared` 做小型 `DocumentTemplateInstance`：每个动态页签保留自身 BuildOutput，
按 ProjectId/AssetId/ViewId 设稳定作用域，向 Shell 汇报 ID、命令和绑定；Shell 分发输入、
主题更新与焦点交接。外层 `DeclarativeUi` 目前只知道根 BuildOutput，**不会自动识别后挂
子树的命令**；这条接线必须先有测试，不可只把 XML 文件移动出去。若子树主题更新需扩展
EUI API，只增加通用最小接口并由 `ui_showcase` 验证，不在 app 复制构建器。

通用工具条第一步从 [`editor_toolbar.rs`](../../app/cell_editor/src/editor_toolbar.rs)
迁至 `eui_components::EditToolbar`，注册声明式单子树容器，例如
`<ViewportTools><Content>…</Content><Tools><EditToolbar>…</EditToolbar></Tools></ViewportTools>`。
宽度约束、按钮视觉、焦点和通用动作展示属于组件；按钮 key、启停条件、保存/运行语义属于
对应功能模块。已有 `ViewportTools` 的拖动、停靠和输入遮挡行为保持不变。层级树若确有
重复视觉逻辑，复用 EUI TreeView 与通用树 ViewModel/拖放意图；Blueprint/UI/Scene 的
节点投影与增删重排命令仍分别归其前端，不造万能 `HierarchyController`。

## 分阶段迁移与交付门槛

每阶段对应可独立审查与回退的提交。先搬一个完整功能切片及测试，再删除 app 中对应旧入口；
不要让旧/新两套作者命令长期并存。用户尚未批准本版方案，以下为建议施工顺序。

| 阶段 | 具体迁移 | 可验收结果 |
| --- | --- | --- |
| M0 固定基线与依赖约束 | 列出现有文件→目标模块的清单、跨 crate 新边与 `workspace-policy.json` 理由；固定 Native/Web 编译、各编辑器操作/Undo/Save/重开、页面视觉和性能样本。 | 当前行为与已知失败分开记录；搬迁过程不靠“行数减少”判断成功。 |
| M1 共用基础 | `eui_components::EditToolbar`、`editor_ui_shared::DocumentTemplateInstance` 与静态模块注册合同；Shell 改用泛化文档/ToolView 挂载，但仍由旧模块生产当前 View。 | XML 子树在同一 UiScene 的 ID、命令、绑定、主题、焦点和动态 Tab 全通过；无业务行为变化。 |
| M2 Blueprint 功能模块 | 迁画布/Pin/连线、节点库、Hierarchy、Inspector、运行/反馈、Draft、领域命令翻译及 XML/CSS 到 `blueprint_editor_frontend`；删除 app 旧实现。 | 完整蓝图编辑、遮挡/命中、撤销/重做/保存重开、macOS 触控板与 Web 画布验收；模块单独可建 UI。 |
| M3 UI 功能模块 | 迁 UI 作者 View/保留预览/组件库/层级/Inspector、局部 Slot Draft 与 XML/CSS 到 `ui_editor_frontend`；保留 `ui_editor` 作者文档。 | 真实控件预览、IME/剪贴板、拖拽取消、保存重开和多文档切换与旧版一致；UI 结构不再硬编码在 Shell。 |
| M4 Scene 功能模块 | 迁视口、Gizmo、Hierarchy、材质/特效属性、Scene 运行与 XML/CSS 到 `scene_editor_frontend`；`cell_3d`/`scene_editor` 正文和 Adapter 保留。 | Prefab 放置、Gaussian/PBR、动画/特效、TRS、材质绑定、只读/失败状态在真实 Native/Web 视口通过；共享帧预算不分叉。 |
| M5 资源预览模块 | 迁图片解码与浏览、Model/Gaussian、Material、Effect、缩略图读取/绘制及页签 UI 到 `asset_preview`；按资源版本统一驻留。另开 Prefab 只读预览切片，明确不是搬迁旧功能。 | 切 Tab 不无故重读未变资源；多个场景/预览共享 CPU 块与设备预算；关闭/驱逐/权限变更正确回收。Prefab 可预览且不修改作品。 |
| M6 资源浏览器模块 | 复用 `ProjectBrowser` Widget 和 `eui_project` 投影，将导航、选择、菜单/包操作意图、缩略图兴趣与状态持久化适配迁到 `resource_browser`；Shell 只处理跨模块路由和文件选择。 | Tiles/List、文件夹/资产拖放、导入导出、重命名、权限、切项目状态恢复及缩略图显示均等价。 |
| M7 收薄装配层 | 用模块注册替代 `EditorDocuments::Surface` 的大类型匹配和 `ProjectController` 三域状态；清理旧文件/依赖、迁模块 README 与测试，保留应用级端到端验收。 | `cell_editor` 只剩启动、Workbench、统一 Session/Host、模块注册和跨模块路由；三个编辑器模块互不依赖，项目仍只有一套 Undo/保存权威。 |

与正在施工的内存优先架构相接时，先让新前端使用同一现有 `ProjectSessionPort`；
`AcceptedInSession`、Save All、自动恢复及 Web Worker 达到既有门禁后，再由共用命令桥逐域
切换。模块化不应成为绕过保存/恢复或重新给每个编辑器建 Session 的理由。

## 风险、验证和审核重点

- **依赖循环**：前端 crate 只依赖各自领域核心、`editor_ui_shared` 和底层 UI/渲染；
  `eui_components` 不依赖领域，`cell_project` 不依赖任何编辑器前端。新增边同步更新依赖
  政策与检查器，不靠文档宣称无环。
- **动态声明式子树**：验证多 Tab 同名局部 ID、命令映射、CSS/主题更新、焦点与剪贴板
  lease、关闭和重新打开；不能以静态 XML 能解析代替工作台交互通过。
- **模块所有权**：每个功能前端既拥有自身 UI 结构，也拥有领域意图与只读投影，Project
  Command 仍是唯一作品写入。共享层只抽真实共用机制，避免一个更大的万能前端库。
- **资源生命周期**：预览缓存复用不能绕过权限；页签失活不应无界驻留 GPU，关闭最后引用
  或预算驱逐才按策略释放。Browser 缩略图优先级低于作者编辑和活动预览。
- **验证**：每阶段运行 `cargo fmt --all -- --check`、受影响模块测试、
  `cargo check --locked -p cell_editor --target wasm32-unknown-unknown`、依赖/文档检查；
  完整迁移再跑 Native 真实窗口和 Web 浏览器的三编辑器、资源浏览/预览、分屏/Tab、
  拖入、Undo/Redo、保存/重开及视觉回归。编译不能代替运行和视觉验收。

本方案的架构选择是：**五个功能模块（三编辑器前端、资源浏览器、资源预览器）+
一个小型共用前端层 + `eui_components` 通用工具条，`cell_editor` 保留启动装配**。
审核通过后按 M0–M7 分阶段施工，先不提交产品代码。

本轮仅审查和改写文档：`cargo check --locked -p cell_editor --lib` 与
`cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 通过，
`python3 scripts/check_docs.py` 通过；没有运行窗口、浏览器或重构后的功能测试。
