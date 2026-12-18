# Cell Project Browser 产品规范

## 元数据

- 状态：`implemented-core`（核心浏览、重命名、两阶段删除和右键菜单已实现；DnD 与性能能力见后续计划）
- 最后更新：2026-09-07
- 目标平台：macOS / Windows / Linux / Web
- 默认区域：Workbench Bottom Panel
- 默认高度：280 logical px；同一运行态最大化还原原几何，跨启动 Panel 高度/完整布局尚未持久化
- 关联架构：[项目会话、单一 Project Browser 与统一事务系统](../../architecture/project-session-explorer.md)
- 关联设计系统：[UI 设计系统](design-system.md)
- 关联 ADR：[ADR-0017](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0017-project-session-single-explorer.md)
- 主要参考：[Unity Project 窗口两列模式](https://docs.unity3d.com/cn/current/Manual/ProjectView.html)

本文取代旧版“Primary Side Bar 中的全文件 Project Explorer”表现规则。当前
`ProjectBrowser` 已实现两列浏览、分别显隐、目录导航、Tiles/List、选择/打开分离以及同实例
最大化，并已接入 `cell_editor`。`ProjectExplorer` v1、项目事务和 `ProjectSession` 仍是迁移
基线；搜索、用户可调缩略图、可见项虚拟化、真实指针拖放和外部文件接收尚未完成，不能从已有
底层命令或辅助方法推断为可用 GUI 能力。

## 目标

- 一个项目工作台只有一个 `ProjectBrowser`、一个 `ProjectSession` 和一条项目级 History；
- 采用 Unity 风格的两列结构：左侧 `Source Tree` 负责来源与目录，右侧 `Asset View` 负责当前目录内容；
- 默认停靠 Bottom Panel，把 Primary Side Bar 留给 Scene、UI、Blueprint 等当前编辑器的业务结构；
- Source Tree 与 Asset View 可以分别显示或隐藏，不因布局切换复制 Browser 或业务状态；
- 使用项目快照与稳定资源 ID，不把 Widget Tree 当作权威数据；
- 所有资源修改输出语义 Action，并由 `ProjectSession` 事务执行；
- 为未来只读 Library / Package source 保留统一的浏览和使用入口。

## 非目标

- 不直接读写 `std::fs`、`ResourceCatalog` 或 `cell_storage`；
- 不保存项目正文、Undo 历史或权限策略；
- 不决定资源使用哪个具体编辑器打开；
- 不显示 `.cell/objects`、journal 和缓存等内部实现；
- 不与三个应用共享完整 Workbench 页面布局文件；
- 本规范不宣称 Library 后端、包发布格式、版本解析或挂载协议已经实现。

## Workbench 位置与空间结构

```text
┌────────────────────────────────────────────────────────────────────┐
│ PROJECT  ←  →  ↑  Project / Assets / Materials       T A  ▦ ≡ ⛶ ↻ │
├───────────────────┬────────────────────────────────────────────────┤
│ Source Tree       │ Asset View                                     │
│ ▼ Project         │ [Folder] Shared   [Mat] Metal   [Tex] Normal  │
│   ▸ Scenes        │ [Mat] Glass       [Model] Robot                │
│   ▸ Blueprints    │                                                │
│   ▸ UI            │                                                │
│   ▼ Assets        │                                                │
│     ▸ Models      │                                                │
│     ▸ Materials   │                                                │
│     ▸ Textures    │                                                │
└───────────────────┴────────────────────────────────────────────────┘
```

Project Browser 默认是 Bottom Panel 中的 `Project` View。Activity Bar 的 Project 入口负责打开、
聚焦或折叠该 Panel；它不在 Primary Side Bar 创建第二份项目树。当前 Browser 工具栏提供：

- 前进、后退、向上和面包屑；
- Source Tree 显隐；
- Asset View 显隐；
- Tiles / List 切换；
- 最大化/还原；
- 刷新当前项目投影。

当前没有搜索/过滤输入，也没有面向用户的缩略图尺寸滑杆。Tile 尺寸只能由声明式样式配置，运行时
缩放属于后续计划。

文件夹和资源类型使用正式单色图标，不以 `DIR`、`B`、`U`、`S` 等字符充当图标。
文件夹随目录展开状态切换关闭/展开轮廓；蓝图场景使用分支节点，UI 场景使用分栏画布，
3D 场景使用等距立方体。Source Tree 与 List 使用 16 px 图标，默认中等 Tile 使用居中的
48 px 图标；默认与选中着色遵循控件主题。图标按可见区域准备，复用共享图集。
设计源、尺寸变体和验收见 [Browser 与 Hierarchy 图标 v1](../../../design/components/cell-icon-system/browser-hierarchy-v1/README.md)。

最大化只改变 Workbench 几何：Project Browser 占满整个 Workbench bounds；Title Bar、Status Bar、
Activity Bar、两侧 Side Bar 和 Editor Area 都变为零几何。还原后恢复此前 Panel 高度和各区域显隐。
整个过程保留同一个 Browser Widget、ViewModel、CurrentLocation、Selection、NavigationHistory、
Session 和 History；“最大化”不是操作系统窗口全屏，也不创建另一份资源视图。

## 两层表现与显隐组合

### 两列模式

Source Tree 与 Asset View 同时显示时：

- Source Tree 只显示 source root 和文件夹，不显示具体资源文件；
- 单击 Tree 文件夹更新 `CurrentLocation`、面包屑和 Asset View；
- Asset View 显示 `CurrentLocation` 的直接子文件夹和直接资源，不递归混入后代；
- 同一资源不会同时出现在 Tree 和 Asset View。

### Asset View 单列模式

隐藏 Source Tree 后，面包屑、前进、后退和 Asset View 中的文件夹承担完整目录导航。Tree 的展开与
滚动状态保留，重新显示时不重建 Browser。

### Source Tree 单列模式

隐藏 Asset View 后，Source Tree 退化为紧凑的一列浏览：展开目录时可以显示其中资源叶子，以保证
仍能选择和打开资源。资源叶子只在 Asset View 隐藏时出现，不制造双列重复信息。

Source Tree 与 Asset View 的显隐是 Browser 内部表现状态；Project Panel 的显隐属于 Workbench。
两列都隐藏时保留 Browser 工具栏和恢复入口，推荐直接折叠 Project Panel。

## Source 与目录投影

项目 source 默认将物理 `Content/` 扁平到项目根：

```text
Project/
├── Scenes/
├── Blueprints/
├── UI/
├── Documents/
└── Assets/
    ├── Models/
    ├── Materials/
    ├── Textures/
    ├── Prefabs/
    └── Animations/
```

Browser 只显示项目实际存在的目录，不为缺失分类生成虚假节点。默认隐藏：

- `project.json`；
- `.cell/`；
- `objects/`、`refs/`、`journal/`、`migrations/`；
- `cache://`、`temp://` 和派生产物；
- 应用私有恢复和平台元数据。

“显示系统文件”是后续可能提供的高级只读检查能力，当前没有对应开关；未来实现时也不得允许用户
绕过项目命令直接编辑内部数据。

## 展示模型与身份

Browser 的概念模型分为 source、目录和资源三层：

```text
ProjectBrowserSource
├── source_key
├── display_name
├── origin
├── capabilities
└── root_location

ProjectBrowserEntry
├── stable_key
├── source_key
├── parent_location
├── display_name
├── relative_path
├── kind
├── status
└── capabilities
```

- 项目根使用 `ProjectId`；
- 受管资源使用 `AssetId`；
- 文件夹第一阶段使用 `source_key + 规范化相对路径`；
- Loading、Error、Importing 等临时项使用 Session key；
- 不同 source 的 ID 不能仅靠相对路径比较，以免未来库资源与项目资源冲突。

资源类型包括 Blueprint、UI Document、Scene、Prefab、Code、Model、Material、Texture/Image、
Animation、Font、Audio、Document 和 Generic Binary。资源类型由 `AssetKind` 决定，扩展名只作为
导入提示。

## 视觉与排序

Source Tree 沿用 EUI 既有 TreeView、Theme、间距和 Focus 规则，不引入独立视觉语言：

- 行高 24 logical px，类型图标 16 logical px；
- 文件夹使用 Chevron 表达折叠，Hover、Selected 和 Focus 采用现有 Workbench token；
- Source Tree 可显示来自现有条目状态的简洁 Badge；Asset View 的完整状态标记尚未补齐；
- Browser 专用的完整路径/类型 Tooltip 尚未实现；
- 资源 Drop Target 与全局 DragPreview 尚未接入当前 Browser 的指针交互。

Asset View 默认使用固定的中等 Tiles，也可切换 List。两种模式使用同一份 Selection，默认文件夹
优先、其余按自然名称排序。当前 Tile 使用资源类型字形占位；真实缩略图加载与用户缩放尚未实现。

## 状态覆盖

### 未打开项目

Browser 显示“尚未打开项目”，不显示假资源树；打开/新建项目当前从应用菜单进入，Browser 内嵌
按钮尚未实现。

### Loading（目标状态）

- 保留已经提交的稳定内容；
- 正在加载的目录或 source 显示局部 Loading；
- 过期 generation 不覆盖新结果。

当前 Browser 仍一次接收每个 source 的完整 `ProjectExplorerModel`，尚未实现目录级异步查询和
generation 丢弃；以上是后续数据投影要求。

### 空目录与空项目

- Tree 只显示实际存在的 source 和目录；
- Asset View 当前可以显示“当前目录为空”；内嵌的新建/导入入口尚未实现；
- 不自动生成虚假分类或资源。

### Error / Read-only / Conflict

- 当前可显示 source 级状态消息；条目级 Retry / Diagnostic 仍是后续计划；
- Read-only source 的能力模型会阻止 Browser 辅助方法生成修改/导入 Action；完整菜单禁用态尚未实现；
- 冲突期间禁止静默覆盖；尚无结构化解决能力时，目标项目会话退化为只读并给出原因。

## 导航、选择与打开

| 输入 | 行为 |
| --- | --- |
| 单击 Source Tree 文件夹 | 更新 CurrentLocation、面包屑和 Asset View；不打开编辑器 |
| 单击 Tree Chevron | 展开/折叠，不改变 CurrentLocation |
| 单击 Asset View 文件夹 | 只选择 |
| 双击 Asset View 文件夹 / Enter | 进入文件夹并写入 NavigationHistory |
| 单击资源 | 只更新 AssetSelection，并由显式焦点更新 Inspector |
| 双击资源 / Enter | 输出 `OpenAsset`，由应用按 AssetKind 路由编辑器 |
| 前进 / 后退 | 在 BrowserNavigationHistory 中切换位置，不进入项目 Undo |
| 单击面包屑段 | 进入对应祖先位置 |

不支持当前应用的资源类型时，应用显示明确的“不支持”或通用只读查看器。Project Browser 不自行
启动进程，也不在单击时隐式打开 Preview Tab。

Inspector 使用焦点优先规则：只有用户在 Browser 中显式选择或操作资源时，Browser 才成为
Inspector owner；后台刷新或项目 Diff 不得抢走 Inspector。未来加入缩略图异步加载后同样遵守
这一规则。

## 键盘

- Up / Down / Left / Right 和 Enter 已接入当前 Tree/Asset View 的焦点移动与激活；
- F2 会打开 Browser 内重命名输入并聚焦；Enter 提交，Escape 或失焦取消，成功后输入区收起；
- Delete / Backspace 使用两阶段确认：第一次展示影响提示，第二次对同一目标提交删除；
- 右键菜单当前提供按 capabilities 启用的“重命名 / 删除”，并使用同一组 Action；
- 复制、粘贴、Undo/Redo 继续由应用命令系统处理，不应表述为 Asset View 自身已经完整实现的交互；
- Escape 同时可以取消重命名和 Browser 的程序化拖动状态。

快捷键只产生 Action。导航、选择、展开、滚动和表现模式不进入项目 History。

## 资源操作

当前 v2 Browser 已实现重命名输入、F2/菜单聚焦与取消、成功后收起、两阶段删除确认和实际右键菜单；
Duplicate、程序化拖放和导入也有受 capabilities 约束的 Action 辅助方法。真实指针拖放、全局
DragPreview 和外部文件接收尚未实现。当前和后续资源操作都必须遵守：

- 创建流程为“选择类型 → 合法默认名 → 内联重命名 → 一个 Create ChangeSet → Diff 选中新资源”；
- 重命名成功后由 ProjectDiff 更新 Tree、Asset View 和面包屑，不直接改本地 Widget 节点；
- 文件夹和多选删除显示影响数量；普通删除可 Undo，永久清理不进入常规菜单；
- Tree 与 Asset View 内部拖动默认 Move，按住 Option/Ctrl 请求 Copy；
- 外部文件拖入产生 Import Action；多项导入形成一个 ChangeSet；
- Drop 到 Scene、UI 或 Blueprint 时，由目标编辑器把资源引用转换为领域 Action，再经同一个
  `ProjectSession` 提交；Browser 不直接修改领域文档。

当前右键菜单按 source 与条目 capabilities 启用重命名和删除；其它菜单项后续扩展。UI 中的禁用状态
只是 affordance；权限、Revision、引用影响与路径安全仍由 ProjectSession 在提交时重新检查。

## 状态所有权

Browser 状态明确分为：

- `CurrentLocation`：当前 source 与文件夹；
- `AssetSelection`：Asset View 或一列 Tree 中的单选/多选资源；
- `BrowserNavigationHistory`：前进、后退和面包屑位置历史；
- `AssetQueryState`：未来的过滤文本、排序和异步 generation；当前未实现；
- `PresentationState`：当前已保存两列显隐、Tiles/List、Tree 展开与两侧滚动位置；面向用户的缩略图
  尺寸状态尚未实现。

Panel 高度、Panel 显隐和最大化的权威状态由 Workbench 持有；Browser state 中的 `maximized` 只镜像
按钮表现。应用当前按 `ProjectId + view key` 将 Browser 的导航与表现状态保存到 `user://`，但尚未
持久化完整 `WorkbenchLayoutState` 或跨启动 Panel 高度。所有 UI 状态都不得进入 Project ChangeSet；
切换表现、最大化或编辑器不能创建第二个 Browser、Session、Selection 或 History。

## 多源模型与未来 Library / Package 后端

当前 `ProjectBrowserSourceModel` 已支持一次传入多个 source，并定义 Project、Library、Package、
Custom origin 及 browse/mutate/import/instantiate capabilities。组件可以浏览和打开只读 Library source，
并阻止其生成修改或导入 Action。`cell_editor` 目前只提供项目 source，尚未连接真实类库。

未来打开或导入类库、内容包时，后端应把它们作为额外的只读 source 挂载到同一个 Project Browser：

- Source Tree 显示项目根与已挂载 Library / Package 根；
- 目录与资源仍遵循相同的两列、面包屑、Tiles/List 和选择规则；
- Library source 默认不可重命名、移动、删除或写回；
- 将库资源拖入 Scene、UI 或 Blueprint，只提交目标项目的实例化、引用、依赖声明或受控导入事务；
- Library source 本身不进入目标项目的 Undo/Redo，也不因使用资源而被修改；
- 卸载 source 前需要检查目标项目依赖，并给出明确诊断。

这一方向类似 Blender Asset Browser 的资源库与 Catalog 使用方式，但 Cell 不在本阶段承诺具体
Catalog、依赖锁定、授权、远程下载或包格式。`cell_storage::Package` 等存储基础能力不等于已经实现
Library 发布、发现和挂载；相关后端、发布管线与版本协议均尚未实现，必须另行设计和验收。

## 组件边界

建议的共享 UI 边界为：

```rust
pub struct ProjectBrowser { /* two-pane EUI composite widget */ }
pub struct ProjectBrowserState { /* navigation + presentation only */ }
pub struct ProjectBrowserSourceModel { /* source and directory projection */ }
pub enum ProjectBrowserAction {
    Explorer { /* source id + existing ProjectExplorerAction */ },
    MaximizeRequested { /* requested Workbench state */ },
    StateChanged,
}
```

`ProjectBrowser` 可以复用现有 `ProjectExplorer` / TreeView 能力，但不得依赖 `cell_project`、`db`、
`cell_storage` 或领域模型。应用把项目查询结果转换为 ViewModel，并将 Action 路由到
`ProjectSession` 或 EditorRegistry。

```xml
<SideBarPage key="project" title="PROJECT">
  <ProjectBrowser id="project-browser" class="project-browser"/>
</SideBarPage>
```

该页面默认放入 Workbench `PanelRegion`。Primary Side Bar 由各编辑器自行组合 Scene Hierarchy、
UI Hierarchy 或 Blueprint Members/Palette。

## 性能与无障碍（后续计划）

当前 Asset View 会为当前目录的所有直接子项建立布局边界并逐项绘制，不是可见项虚拟化；Source Tree
也由传入的完整模型重建。现阶段不得宣称 10k/100k 目录性能已经解决。后续需要：

- 目录级查询或分页，并只为可见 Tiles/Rows 生成图形；
- 选择、Hover、缩略图完成和 Inspector owner 切换不重建完整 Browser；
- generation 过期结果不应用；
- 为 Tiles/List 补齐可命名 item、状态与 source/AssetKind 语义；
- 为拖放提供键盘或命令菜单等价操作，并用固定 Fixture 建立容量基线。

绝对毫秒阈值由固定设备与 Fixture 的同机基线确定，不在规范中虚构。

## 验收规则

- [x] Project 默认位于 Bottom Panel，Primary Side Bar 不再重复项目资源树；
- [x] Source Tree 与 Asset View 可分别显隐，两列同显时 Tree 只含目录；
- [x] Asset View 只显示当前目录直接子项，并支持面包屑、前进和后退；
- [x] Tiles / List 共用选择，默认固定中等 Tiles；
- [x] 单击资源只选择，双击或 Enter 才打开；
- [x] 最大化/还原复用同一个 Browser Widget，并保持 Browser 视图状态；
- [x] F2/右键菜单重命名、取消与成功收起，以及两阶段删除确认；
- [ ] 搜索、用户可调缩略图和真实缩略图加载；
- [ ] 可见项虚拟化以及 10k/100k 固定 Fixture 性能验收；
- [ ] 真实指针 Move/Copy、全局 DragPreview 和外部文件接收；
- [ ] Desktop 实际交互与 Web 构建分别验证；
- [x] 组件具备多 source、Library/Package origin 与只读 capabilities 模型；
- [ ] Library / Package 的发布、发现、版本解析、下载与实际挂载后端。
