# Cell Project Explorer 产品规范

## 元数据

- 状态：`implemented`
- 最后更新：2026-08-31
- 目标平台：macOS / Windows / Linux / Web
- 目标区域：Workbench Primary Side Bar
- 默认宽度：260 px
- 关联架构：[项目会话、单一 Explorer 与统一事务系统](../../architecture/project-session-explorer.md)
- 关联设计系统：[UI 设计系统](design-system.md)
- 关联 ADR：[ADR-0017](../../adr/0017-project-session-single-explorer.md)
- 参考：VS Code Explorer 的空间组织和文件操作逻辑

本文是已批准的 UI 行为规范。M3/M4 已实现 `ProjectExplorer`、TreeView 扩展、资源事务和三个
Arena 独立应用接入；领域编辑器与统一应用仍以 crate README、Cargo 和实际源码为准。

## 目标

- 一个项目工作台只显示一个 Explorer；
- 在 Blueprint、UI、Scene Arena 试炼应用和统一 `cell_editor` 中提供一致的项目资源浏览和操作；
- 使用项目快照与稳定资源 ID，不把 Widget Tree 当作权威数据；
- 所有修改输出语义 Action，并由项目事务系统执行；
- 保留 VS Code Explorer 的熟悉性，同时表达 Cell 的类型化资源；
- 在大项目中支持 MetadataOnly、延迟子树和增量更新。

## 非目标

- 不直接读写 `std::fs`、`ResourceCatalog` 或 `cell_storage`；
- 不保存项目正文、Undo 历史或权限策略；
- 不决定资源使用哪个具体编辑器打开；
- 不显示 `.cell/objects`、journal 和缓存等内部实现；
- 不与三个应用共享完整 Workbench 页面布局文件。

## 空间结构

```text
┌────────────────────────────────────┐
│ EXPLORER  F+ A+ R D X ← → C ↻    │ 35 px
├────────────────────────────────────┤
│ ▼ MyProject.cell                   │
│   ▼ UI                             │
│       MainMenu.eui                 │
│       LoginPanel.eui        ●      │
│   ▼ Blueprints                     │
│       PlayerController.blueprint   │
│   ▼ Scenes                         │
│       Main.scene                   │
│   ▼ Assets                         │
│     ▸ Models                       │
│     ▸ Materials                    │
│     ▸ Images                       │
│                                    │
└────────────────────────────────────┘
```

顶部工具栏：

1. 新建文件夹、新建通用资源；
2. 重命名、复制、二次确认删除；
3. 项目级 Undo/Redo；
4. Collapse All 与刷新。

首版以紧凑文字符号保证字体可用性；类型菜单、过滤、显示系统文件和 Reveal Native 仍属于后续
More 菜单。

第一版不显示 VS Code 的 Open Editors 分组；打开资源由 Workbench Editor Tab 表达，避免同一信息
重复出现。后续如需要最近打开资源，单独评审。

## 树投影

默认视觉树将物理 `Content/` 扁平到项目根：

```text
MyProject.cell/
├── UI/
├── Blueprints/
├── Documents/
├── Scenes/
└── Assets/
```

默认隐藏：

- `project.json`；
- `.cell/`；
- `objects/`、`refs/`、`journal/`、`migrations/`；
- `cache://`、`temp://` 和派生产物；
- 应用私有恢复和平台元数据。

“显示系统文件”只提供高级只读检查，不允许用户绕过项目命令直接编辑内部数据。

## 节点模型

```text
ProjectExplorerItem
├── stable_key
├── parent_key
├── display_name
├── relative_path
├── kind
├── status
├── capabilities
├── children_state
└── secondary_text
```

节点类型：

- Project Root；
- Folder；
- Blueprint；
- UI Document；
- Scene；
- Code；
- Model；
- Material；
- Texture / Image；
- Font；
- Audio；
- Presentation / Document；
- Generic Binary；
- Loading / Error / Conflict 占位。

受管资源的 stable key 使用 `AssetId`。文件夹第一阶段使用规范化相对路径，重命名事务必须迁移
Explorer 视图状态；只有出现文件夹引用、独立 ACL 或跨会话稳定身份需求后才引入持久
`DirectoryId`。

## 行视觉

| 属性 | 建议值 |
| --- | ---: |
| 行高 | 24 px |
| 左右 Padding | 6 px |
| 每层缩进 | 8 px |
| 展开箭头 | 12 px |
| 类型图标 | 16 px |
| 图标与文字外部间距 | 3 px |
| 状态 Badge | 6–8 px 或紧凑文字 |
| 焦点框 | Theme Focus，1 px |

规则：

- 项目根使用 `project-identity-thumbnail.svg`；
- 文件夹使用向右/向下 Chevron 表达折叠/展开；叶子资源不预留空 Chevron，只显示层级引导线、类型图标和名称；
- 项目根直属的第一级不显示竖线；从第二级开始，同级节点的竖向层级线跨行连续，嵌套节点同时保留祖先层级线；
- 同一级的 Chevron 与资源图标使用同一个 16 px 指示槽，文字起点也对齐；下一级指示槽左边缘与上一级中心对齐，竖线到下一级图标中心保持 8 px；
- Hover 和 Selected 行保持整行反馈，但使用 4 px 小圆角软化边缘；
- 文件夹区分 closed/open，但不使用固定业务颜色；
- 资源图标由 `AssetKind` 决定，扩展名只作为导入提示；
- 文件夹优先，其余按名称自然排序；
- 选中行使用 Field/Selected Surface，当前键盘焦点额外显示 Focus；
- Hover 不覆盖 Dirty、Error、ReadOnly 等状态；
- 长名称单行省略，Tooltip 显示完整路径和资源类型；
- Dirty 使用小圆点，Error 使用错误 Badge，ReadOnly 使用锁，不靠文字颜色单独表达；
- Drop Target 使用 Accent 边框或行背景，禁止把整个 Side Bar 永久高亮。

## 状态覆盖

### 未打开项目

```text
尚未打开项目
[打开项目] [新建项目]
```

不显示空的假资源树。

### Loading

- 显示项目根与 Loading 行；
- 子树异步加载期间只锁定该子树；
- Refresh 不清除当前已显示的稳定内容，直到新 generation 提交。

### 空项目

- 显示项目根和已存在的空分类目录；
- 在内容区提供“新建资源”提示；
- 不自动生成虚假资源。

### Error

- 错误发生在哪个子树就显示在哪个子树；
- 提供 Retry 和 Diagnostic；
- Catalog 或 Manifest 致命错误使用项目级错误状态，不展示可能过期的可写树。

### Read-only

- 项目根显示锁；
- 新建、重命名、移动、删除、导入和粘贴禁用；
- 打开、复制路径、复制 Asset ID 和查看属性仍可用；
- `.cellpack` 默认进入只读状态。

### Conflict / External Change

- 条目显示冲突 Badge；
- 禁止静默覆盖；
- 提供 Compare、Reload、Keep Local 等显式命令；
- 第一阶段未实现冲突解决时，整个会话退化为只读并给出稳定原因。

## 选择和打开

建议采用与 VS Code 接近的行为：

| 输入 | 行为 |
| --- | --- |
| 单击资源 | 选择并在 Preview Tab 打开 |
| 双击资源 | 固定当前 Tab |
| Enter | 固定打开当前资源 |
| Space | 可选快速预览，第一版可以不实现 |
| 单击文件夹 | 选择，不强制展开 |
| 单击箭头 | 展开/折叠，不改变选择 |
| 双击文件夹 | 展开/折叠 |
| Alt/Option + 打开 | Open to Side，交给应用路由 |

不支持当前应用的资源类型时，输出 `OpenAsset` Action，由应用显示“在对应编辑器打开”或通用
只读预览；Explorer 不自行启动其它进程。

## 键盘

| 快捷键 | 行为 |
| --- | --- |
| Up / Down | 上下移动选择 |
| Left | 折叠；已折叠时选择父节点 |
| Right | 展开；已展开时选择第一个子节点 |
| Enter | 固定打开 |
| F2 | 内联重命名 |
| Delete / Backspace | 请求删除并确认 |
| Cmd/Ctrl+C | 复制资源引用/文件 |
| Cmd/Ctrl+V | 粘贴到当前目录 |
| Cmd/Ctrl+D | Duplicate |
| Cmd/Ctrl+Z | 项目级 Undo |
| Shift+Cmd/Ctrl+Z | 项目级 Redo |
| Escape | 取消重命名、菜单或拖放 |

快捷键只产生 Action。Undo/Redo 由 ProjectSession 执行，不由 TreeView 保存历史。

## 内联重命名

- F2、慢速二次点击或菜单进入；
- 输入框只替换名称部分，扩展名是否可编辑由资源类型决定；
- Enter 提交，Escape 或失焦取消；
- 提交前做字符、保留名、同名冲突、路径长度和权限校验；
- 异步提交期间显示 Pending，不提前改变 stable key；
- 失败恢复原显示名并展示原因；
- 成功后由 ProjectDiff 更新树，不直接修改本地 TreeNode。

## 右键菜单

### 项目根

- 新建文件夹；
- 新建 Blueprint / UI / Scene / Document；
- 导入资源；
- 刷新；
- Collapse All；
- Reveal in Finder/Explorer（Desktop）；
- 项目属性。

### 文件夹

- 新建资源；
- 新建文件夹；
- 粘贴；
- 重命名；
- 复制相对路径；
- Reveal Native；
- 删除。

### 资源

- 打开；
- Open to Side；
- 在对应编辑器打开；
- Duplicate；
- 重命名；
- 复制相对路径；
- 复制 Asset ID；
- Reveal Native；
- 删除；
- 属性。

菜单项根据 `capabilities` 显示禁用和原因，但权限仍在项目会话中重新判定。

## 创建

“新建资源”使用类型菜单，不让用户先创建无类型空文件再猜测：

- Blueprint；
- UI Document；
- Scene；
- Code；
- Material；
- Generic Document；
- 由注册 Adapter 提供的其它类型。

创建流程：选择类型 → 生成合法默认名 → 进入内联重命名 → 提交一个 Create ChangeSet →
成功 Diff 选择新资源 → 以 Preview 或 Pinned 方式打开。

## 删除

- 删除始终是事务请求；
- 单资源默认确认，可为安全低风险资源提供设置项；
- 文件夹和多选必须显示影响数量；
- 有引用时展示依赖影响和可选修复；
- 普通删除可 Undo，永久清理不出现在常规菜单；
- 提交前不从树中永久移除，允许显示 Pending 状态；
- 成功后 Diff 移除，Undo 恢复同一 AssetId 和原位置。

## 拖放

M8 已实现平台无关的多选、drag payload、Drop Move/Copy 和外部 Import Action：

- 树内拖动默认 Move；
- 按住 Option/Ctrl 复制；
- 超过拖动阈值后，资源类型图标、名称、多选数量和 Copy 标记进入全局 `DragPreview` 并跟随指针；
- 文件夹 Drop Target 显示整行强调色反馈；
- 同级排序不改变按名称排序策略，除非未来引入手动排序；
- 外部文件拖入执行 Import，不直接复制到最终目录；
- 大文件导入支持进度和取消；
- 多项拖放只形成一个 ChangeSet；
- 不能放入自身后代、只读目录或无权限目标。

Desktop/Web 宿主的原生文件选择器和进度浮层继续作为平台 UI 适配，不改变 Explorer Action 或
ProjectSession 契约；树内拖动预览由共享 `ProjectExplorer` 保持跨平台一致。

## 过滤与搜索

MVP 保留 Refresh 和 Collapse All，不立即加入完整搜索框。第二阶段可以提供：

- 输入即过滤当前已加载树；
- `type:scene`、`type:blueprint` 等类型过滤；
- 按 Asset ID 或标签过滤；
- 搜索结果保留祖先路径；
- 清除搜索恢复此前展开状态；
- 全项目内容搜索属于独立 Search View，不塞入 Explorer 文件过滤。

## 视图状态

以下属于 UI 会话状态，不进入 Project ChangeSet：

- 展开节点；
- 当前选择；
- 滚动位置；
- 过滤文本；
- Panel 宽度；
- 是否显示系统文件。

状态按 `ProjectId + app/view key` 保存到 `user://`。统一 `cell_editor` 使用统一 key；三个 Arena
应用可以保留不同视图状态，但共享权威项目数据和事务历史。

## 无障碍与语义

- 根节点使用 Tree role，每行使用 TreeItem；
- 暴露 level、expanded、selected、disabled 和 busy；
- 图标不作为唯一名称；
- Dirty、Error、ReadOnly 同时提供文字语义；
- Action 使用稳定 key/AssetId，不使用坐标；
- 键盘可以完成选择、展开、打开、重命名和删除；
- Tooltip 和菜单支持屏幕阅读器；
- 拖放必须有键盘等价操作。

## 组件边界

建议公开：

```rust
pub struct ProjectExplorerModel { /* pure presentation snapshot */ }
pub struct ProjectExplorerItem { /* stable key, label, kind, state */ }
pub enum ExplorerAction { /* select/open/create/rename/... */ }
pub struct ProjectExplorerStylePatch { /* explicit visual overrides */ }
pub struct ProjectExplorer { /* EUI composite widget */ }
```

组件不公开 `ResourceRepository`、`ProjectSession`、路径写 API 或领域模型引用。

三个应用分别在自己的 XML 中组合：

```xml
<SideBarPage key="project" title="EXPLORER">
  <ProjectExplorer id="project-explorer" class="..."/>
</SideBarPage>
```

XML/CSS 仍属于各应用；ProjectExplorer 的内部交互和 ViewModel 契约共享。

## 性能要求

- 选择和 Hover 不重建完整树；
- add/remove/展开变化才使 preferred size 和行布局失效；
- 1,000 个已加载节点保持流畅选择；
- 10,000 个 Catalog 条目通过延迟子树避免首帧全部 materialize；
- 只为可见行生成图形和字形；
- 图标解析和 Mesh 缓存复用；
- Snapshot generation 过期结果不应用；
- 使用固定 Fixture 分别记录 open metadata、first tree visible、expand subtree 和 selection。

绝对毫秒阈值由同机基线确定，不在评审稿中虚构。

## 分阶段状态覆盖

| 里程碑 | 覆盖 |
| --- | --- |
| 只读组件 | 未打开、Loading、空、正常、Error、ReadOnly |
| 基础事务 | Pending、Rename Error、Delete Impact、Undo/Redo |
| 拖放与导入 | Drop Target、Import Progress、Cancel、Partial Failure |
| 外部变化 | Stale、Conflict、Reload、Recovery Required |

## 已批准的产品结论

1. 默认将 `Content/` 扁平显示到项目根；
2. 单击 Preview，双击或 Enter 固定 Tab；
3. 内联重命名只有 Enter 明确提交，Escape 或失焦取消，避免误改名；
4. 第一阶段不增加 `DirectoryId`，使用规范化相对路径并在重命名时迁移视图状态；
5. 单文件删除默认确认，未来可以增加用户设置，但文件夹和多选始终确认；
6. Open Editors 不进入 MVP，后续如有明确需求再单独评审；
7. “显示系统文件”不进入 MVP，后续作为高级只读能力；
8. 三个 Arena 应用分别保存 Explorer 视图状态，`cell_editor` 使用统一 key；
9. ProjectExplorer 开发前单独完成资源类型图标设计评审；
10. 多选、树内拖放和外部导入进入 M8，不进入基础只读组件或 M4 基础事务。

## 验收

- [x] 架构提案已批准并记录 ADR；
- [x] 当前能力与目标能力边界明确；
- [x] 三个应用共享组件而不共享布局文件；
- [x] 所有已实现修改 Action 路由到 ProjectSession；
- [x] 资源 ID、路径和目录投影规则明确；
- [x] 空、加载、错误、只读和冲突状态已覆盖；
- [x] 键盘、无障碍和上下文菜单已定义；
- [x] 1k/10k 节点性能 Fixture 已建立；
- [ ] Desktop/Web 构建通过；
- [ ] 三个独立应用完成视觉检查；
- [ ] 统一 `cell_editor` 验证只有一个 Explorer。
