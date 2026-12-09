# 编辑器共享前端基础

`editor_ui_shared`（`frontend/shared`）提供 Blueprint、UI、Scene 和 Cell Editor Host 共用的
注册、模板、字段行、层级交互及颜色编辑能力，让各领域保留自己的作品规则和界面结构。

## 职责、范围与边界

- **负责**：声明式模板解析/实例化、挂载后的命令与绑定元数据、稳定字段身份、通用层级和颜色候选交互。
- **不负责**：作者文档、领域校验、ProjectSession、权限授予、历史、持久化、运行执行或 GPU 设备。
- **组合方式**：领域前端贡献模板与只读展示数据，Host 挂载到 Workbench 共用 UiScene；不创建第二套 UI Runtime。
- **输入边界**：窄适配器把 EUI 归一化事件转为前端意图；领域操作解释和最终 Command 保留在对应领域及 Host。

## 功能模块与核心类型

| 模块 | 核心类型 | 主要作用 |
| --- | --- | --- |
| [`lib`](src/lib.rs) | `EditorKind`、`EditorDescriptor`、`EditorModuleRegistration` | 编译期登记资源匹配、编辑器描述和属性/侧栏贡献；匹配只读 Catalog 元数据 |
| [`lib`](src/lib.rs) | `EditorInspectorContribution`、`EditorSidebarContribution` | 提供领域 XML/CSS 和层级/组件库挂载内容；停靠布局由 Workbench 管理 |
| [`lib`](src/lib.rs) | `ParsedTemplate` | 共享已解析 XML/CSS；模板版本独立于项目或作者修订 |
| [`lib`](src/lib.rs) | `TemplateInstance` | 以当前主题实例化模板，保留控件 ID、命令和绑定元数据，供 Host 挂载及主题更新 |
| [`inspector`](src/inspector.rs) | `InspectorDomain`、`InspectorController`、`RowSpec`、`RowState` | 属性面板的可见行依赖索引和展示值比较。字段变更只读取订阅该字段的已挂载行 |
| [`field_rows`](src/field_rows.rs) | `FieldRowKey<T>`、`KeyedFieldRows<T>` | 按完整目标/字段/编辑器身份增删与排序动态行，保留未变控件、光标和 IME |
| [`hierarchy_tree`](src/hierarchy_tree.rs) | `HierarchyViews`、`HierarchyFrame`、`HierarchyAction` | 共用 TreeView 的选择、改名、菜单与拖放展示，只输出身份绑定意图 |
| [`hierarchy_tree`](src/hierarchy_tree.rs) | `HierarchyContext`、`HierarchyReferenceTarget` | 冻结来源、版本及目标画布几何租约，供跨区控件引用请求核验 |
| [`hierarchy_intent`](src/hierarchy_intent.rs) | `HierarchyPlacement` | 表达目标之前、之后或内部的放置位置，不包含领域重排规则 |
| [`color_editor`](src/color_editor.rs) | `ColorEditController`、`ColorEditorControls`、`ColorSourceFormat` | 管理归一化 RGBA 候选及色板/通道同步；格式化规则区分 CSS 与蓝图浮点颜色 |
| [`input_intent`](src/input_intent.rs) | `PointerIntent`、`WheelIntent`、`KeyIntent`、`SelectionIntent` | 归一化 UI 输入的窄适配与通用选择词汇，不提供作品写入能力 |
| [`scene_create_kind`](src/scene_create_kind.rs) | `SceneCreateKind`、`SceneCreateGroup` | Scene 创建菜单的共享分类与描述，不自行创建实体 |

## 关键使用规则

- 模板根挂载后仍由 `TemplateInstance` 保留命令/绑定元数据；主题与绑定更新走 Host 的统一场景路径。
- `RowKey` 使用完整持久目标身份，构造时会对多选目标排序、去重。`field_rows::FieldRowKey` 复用同一类型。作者版本和选择代际由编辑租约校验。
- 渲染配方和 Scene 特效绑定弹窗仍使用 `KeyedFieldRows` 管理模板行及其命令。四类编辑器 Inspector 的挂载与字段订阅见[属性投影](../../docs/architecture/editor-projection-invalidation.md)。
- 层级根与拖放规划由各领域提供；跨区引用只输出请求，完整身份、授权、坐标和事务由 App/Domain 核验。
- UI、Scene 和蓝图层级共用 EUI 的紧凑树样式。行内改名沿用名称槽，并随树滚动。
- 相同层级/菜单投影避免可变 Scene 访问；真实来源或可用性改变仍退休旧拖放/菜单并刷新呈现。
- 颜色拖动结束不等于确认。CSS 模式保留 HEX/token/none 和 8 位编码，蓝图模式保留浮点颜色；前端冻结目标/版本后经原 Project Command 接受。

## 依赖关系

主要**直接依赖**如下，完整列表见 [`Cargo.toml`](Cargo.toml)。

| 依赖 | 用途 |
| --- | --- |
| [`eui`](../../eui/README.md) | Widget、模板构建、主题、绑定、场景及统一事件 |
| `input`、`math` | 设备无关动作词汇与几何值 |
| `cell_id`、`db`、`cell_project` | 类型化身份、资源种类和项目修订契约；仅引用这些合同，不拥有会话 |

本包不依赖任何具体领域 frontend、Editor 或 App；具体前端与 Host 依赖本包，避免反向依赖。
领域专属 schema、标签和 Command 规划继续保留在所属模块。

## 验证与详细说明

```bash
cargo test --locked -p editor_ui_shared
python3 scripts/workspace_dependencies.py --check
```

边界以[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)为准。
模板装配背景见[前端模块化方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-implementation-plan-2026-09-26.md)，
层级投影优化与证据见[层级分配记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/hierarchy-allocation-optimizations-2026-10-25.md)。
历史记录用于追溯，不能代替本次功能、保存重开或 Native/Web 运行验收。
