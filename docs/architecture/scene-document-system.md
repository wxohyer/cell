# 轻量 Scene、Prefab 与 3D 资源文档系统

当前 Scene/Prefab 权威文档与纯校验位于 [`cell_3d::document`](../../three_d/README.md)，
Project Adapter、语义发现与编辑位于 [`scene_editor`](../../editor/scene/README.md)。
当前唯一格式为 schema 1，使用[当前稳定材质绑定](../../three_d/docs/material-bindings.md)。
完整参数化几何、四灯、Camera 与控制器均属于当前基线，旧格式/转换/epoch 门禁已删除。
[格式登记与相机运行合同](format-baseline.md)给出当前支持边界。

> 状态：Scene 内核与单根 Prefab Definition 已实现；完整 Viewport、定义自动传播、嵌套/variant
> 和 Unpack 仍是后续方向。当前格式/能力见[Prefab Definition](prefab-definition.md)。现有
> 旧 `render::Scene`/`SceneGraph` 实验已退役；`cell_core::World` 不进入文档迁移路径。
> 决策记录见 [ADR-0018](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0018-lightweight-scene-document.md)。

## 产品原则

新 Scene 系统遵循以下优先级：

1. 轻量、实用、组织清晰；
2. 灵活扩展，不以重型引擎机制为默认；
3. 采用 Unity 风格的项目资源与场景层级，不复制 UE 的大型工具链；
4. Definition 与 Instance 分离：Prefab 是资源定义，拖入场景后形成可追踪的实例；
5. Scene 文档是权威数据，ECS、GPU、空间索引和渲染批次均可重建；
6. 从第一天支持大模型/Agent 读取、查询和执行稳定语义 Action；
7. Scene、Blueprint、UI 与 Explorer 共享 ProjectSession、Revision、Diff 和 Undo/Redo。

本文的“参考 Unity”表示采用简洁的资源/层级/Prefab 心智模型，不表示兼容 Unity 序列化格式、
组件全集、导入管线或包管理器。

## 项目资源组织

```text
MyProject.cell/
└── Content/
    ├── Scenes/                 # .scene 场景文档
    ├── Prefabs/                # .prefab 可复用对象定义
    ├── Assets/
    │   ├── Materials/          # .material 材质定义
    │   ├── Textures/           # 图片/纹理资源与导入描述
    │   ├── Models/             # glTF/FBX 等模型导入资源
    │   ├── Animations/         # AnimationClip/Controller 等资源
    │   └── Audio/
    ├── UI/
    ├── Blueprints/
    └── Documents/
```

物理目录只负责作者可见组织。引用始终使用 `AssetId`，移动或重命名资源不改变引用。模型可以携带
Mesh、Skeleton、Skin 和 AnimationClip 导入结果，但 Scene 文档只保存资源引用与实例覆盖，不复制
大块网格、贴图或骨骼数据。

`AssetKind` 第一阶段显式包含 Scene、Prefab、Model、Material、Texture、Animation、Audio；未知
类型仍可使用 Custom。Explorer 按 AssetKind 路由图标和编辑器，不依赖扩展名猜测类型。

## 权威文档与稳定身份

```text
SceneDocument
├── schema_version
├── name
├── roots: [SceneEntityId]
├── entities: Map<SceneEntityId, SceneEntity>
└── components: Map<SceneComponentId, SceneComponent>

SceneEntity
├── id: SceneEntityId
├── name
├── active
├── parent: Option<SceneEntityId>
├── children: [SceneEntityId]       # 明确的同级顺序
├── components: [SceneComponentId]
└── prefab_source: Option<PrefabSource>
```

- `SceneEntityId` 和 `SceneComponentId` 是持久化类型化 ID；
- 运行时 ECS Entity、渲染 NodeId、GPU Handle 不得序列化为文档身份；
- 所有集合确定性排序，编码结果可做 golden test、Diff 和 Agent 比较；
- 删除实体默认进入 Project ChangeSet，可由 Undo 恢复同一 ID；
- 文档坐标约定为右手、Y-up、米制；旋转使用规范化 quaternion `[x,y,z,w]`。

## 组件模型

第一版内建组件保持精简：

| 组件 | 权威字段 |
| --- | --- |
| Transform | translation、rotation、scale |
| MeshRenderer | model AssetId、materials AssetId 列表、shadow flags |
| SkinnedMeshRenderer | skinned model AssetId、materials、skeleton/skin 选择 |
| Animator | controller/clip AssetId、autoplay、speed |
| Camera | projection、FOV/size、near/far |
| Light | kind、color、intensity、range |
| PrefabInstance | prefab AssetId、instance ID、override patch |
| Custom | 稳定 type name 与可序列化属性 Map |

组件必须有独立 `SceneComponentId`。自定义组件使用字符串 type_name 与类型化 `SceneValue`，避免
`Any`、原始 Rust 类型名或不透明指针进入持久文档。

## Prefab Definition / Instance

Prefab 是独立 Asset Definition。当前支持以下第 1–2 项的实例根引用；第 3–6 项为后续产品方向：

1. Scene 创建稳定实例根 Entity；
2. `PrefabInstance` 保存 prefab `AssetId` 与 instance ID；
3. Prefab 局部实体通过稳定 local key 映射到 SceneEntityId；
4. Scene 只保存显式 override，不复制未修改字段；
5. Prefab 更新时按 local key 重新解析；冲突必须显式呈现；
6. “Unpack” 是独立事务，移除定义链接但保留当前实体和组件 ID。

第一阶段允许实例以根实体 + override 表达；完整嵌套 Prefab 与 variant 延后，不阻塞基本场景编辑。

## Agent-native 语义

Scene Adapter 暴露稳定路径与类型化 Action：

```text
scene/entity/{SceneEntityId}
scene/entity/{SceneEntityId}/component/{SceneComponentId}

scene.entity_create
scene.entity_delete
scene.entity_reparent
scene.entity_reorder
scene.transform_set
scene.component_add
scene.component_remove
scene.component_property_set
scene.prefab_instantiate
scene.asset_reference_set
```

所有 Action 带 expected Revision，支持 dry-run、权限检查、Diff 和可逆 ChangeSet。Agent 可先读取
组件 schema/当前值，再提交最小 Action；不得直接编辑 JSON 字节或运行时 ECS。

## ProjectSession 与派生状态

```mermaid
flowchart LR
    Explorer[ProjectExplorer] --> Session[ProjectSession]
    SceneUI[Hierarchy / Inspector / Viewport] --> Session
    Agent[Agent / Semantic Action] --> Session
    Session --> Document[Scene Working Copy]
    Document --> Projection[ECS / Render Projection]
    Projection --> GPU[GPU Resources]
```

进入 Project ChangeSet：实体、层级、组件、Transform、Prefab 实例、AssetId 引用和 override。

不得进入 Project ChangeSet：GPU Handle、可见性缓存、渲染批次、BVH/空间分块缓存、临时 Gizmo、
选中/Hover、运行时 ECS Entity 和导入器中间数据。

连续 Gizmo 操作用 `merge_key = scene.transform:<entity>` 合并；结束拖动后只保留起点与终点语义。

## 与旧 3D 代码的关系

- 新三维 renderer 消费文档的可重建投影；旧 Scene/SceneGraph 实验不保留兼容入口；
- `cell_core::World` 可以成为运行时实例容器；
- 它们不提供持久 ID、文档格式或编辑历史；
- 新 `scene_editor` 不依赖 `render` 或 `cell_core::World`；
- 不迁移旧示例状态，不为兼容旧 API 扭曲新文档；
- 旧实验已依据 [ADR-0027](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0027-three-d-domain-and-effects.md) 直接退役，替代此前等待投影稳定后删除的安排。

## 第一阶段验收

- 确定性 JSON roundtrip；
- Entity/Component ID 在 rename、reparent、Undo/Redo 后稳定；
- Transform、组件、资源引用和 Prefab 实例可逆；
- Scene 与 Explorer 操作共享一个 HistoryState；
- 保存、关闭、重开保持场景和 AssetId 引用；
- 1,000 Entity 固定 Fixture；
- Scene Workbench 的 Hierarchy/Inspector 摘要来自同一 Working Copy；
- WASM 构建通过；
- `scene_editor` 依赖图不出现 `render`、`wgpu`、`winit` 或 app crate。
