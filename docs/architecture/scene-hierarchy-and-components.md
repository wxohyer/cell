# 3D 场景层级、组件与代码导读

核对日期：2026-10-03。原始源码审查基线 `08fae7fa`；灯光与相机增量见
[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/scene-lights-camera-implementation-plan-2026-10-03.md)。

本文解释当前实现，供组织场景和阅读代码使用。示例名称是组织建议，并非仓库中已有的场景文件。
当前功能的自动化、GPU、离屏视觉与平台验收状态以实施方案和证据记录为准。

## 1. 先分清四种结构

当前场景采用“实体挂组件”的作者模型。一个 Scene 是有序的多根实体树集合，实体通过组件引用资源；
ProjectSession 管理作品修改，渲染所需的展开树和绘制列表由作者文档派生。

| 结构 | 保存什么 | 身份与代码 |
| --- | --- | --- |
| 项目资源目录 | Scene、Prefab、Model、Material、Texture、Animation、Effect 等资产 | `AssetId`；[项目会话](../../project/README.md) |
| Scene 作者层级 | 根实体、父子关系、名称、激活状态、组件与实例放置 | `SceneEntityId`、`SceneComponentId`；[scene.rs](../../three_d/src/document/scene.rs) |
| Prefab 定义层级 | 可复用资产内部的一棵单根实体树 | `PrefabDocument.root` 与内部实体/组件 ID；[prefab.rs](../../three_d/src/document/prefab.rs) |
| Model 内部层级 | 模型节点、局部变换、mesh、primitive、材质槽及可选骨骼 | 资源内 `LocalId`；[model.rs](../../three_d/src/asset/model.rs) |

资源目录中的“把模型移到另一个文件夹”，与场景中的“把实体拖到另一个父实体”是两种不同操作。
前者改变资源组织，后者改变场景父子关系。资源引用用 ID，不靠目录或显示名称定位。

Model 的节点也不是 SceneEntity。一个 Scene 实体可以用一个 MeshRenderer 引用含很多节点的 Model，
因此屏幕上看到多个零件，不代表 Scene 作者树里存在同样数量的实体。

## 2. 如何组织场景层级

### 推荐的组织示例

```text
Lesson.scene                         Scene 资源，不是一个实体
├── Environment                      普通实体，用于分组；Transform
│   ├── Ground                       Transform + MeshRenderer → Ground Model
│   └── MainLight                    Transform + PointLight
├── Engine_A                         Transform + PrefabInstance → Engine Prefab
│   └── LabelAnchor                  作者额外添加的子实体；Transform
├── Engine_B                         另一个 Prefab 实例，有独立位置和实例 ID
└── Airflow                          Transform + Effect → Airflow Effect
```

这是数据组织示例。GUI 已提供四种灯光和 Camera 的右键创建；分组可以直接使用只有 Transform
的普通实体，不需要额外定义一个“文件夹组件”。场景根可以有多个，根和兄弟的顺序均显式保存。

### 实际数据结构

[SceneDocument / SceneEntity / SceneComponent](../../three_d/src/document/scene.rs) 的关系是：

```text
SceneDocument
├── name、schema_version
├── roots: Vec<SceneEntityId>                   根实体顺序
├── entities: BTreeMap<SceneEntityId, SceneEntity>
│   └── id、name、active、parent、children、components、prefab_source
└── components: BTreeMap<SceneComponentId, SceneComponent>
    └── id、entity（owner）、kind（组件正文）
```

- `roots` 和 `children` 决定树的顺序；不能用 BTreeMap 的 ID 排序代替兄弟顺序。
- `parent` 是反向关系，必须与父实体的 `children` 或文档 `roots` 一致。
- 实体保存组件 ID 列表，组件正文放在文档的独立组件表中；组件只能属于一个实体。
- 每个实体必须且只能有一个 Transform。`create_entity` 自动创建它，`remove_component` 禁止删除它。
- `validate` 检查循环、重复或不可达实体、父子关系、map key 与 ID、组件 owner、唯一 Transform 等。
- `delete_entity` 删除整棵作者子树及其组件。正式编辑需要通过 Project Command，纯文档方法是领域内核实现。

对应入口：`SceneDocument::{create_entity, delete_entity, reparent, reorder, add_component, validate}`。

### Transform 与父子关系

`SceneTransform` 保存 f64 的 `translation`、四元数 `rotation: [x, y, z, w]` 和 `scale`。
默认值为零平移、单位四元数和单位缩放；校验拒绝非有限数、零缩放及非归一化四元数。
负缩放允许保存。坐标约定采用右手、Y-up、米制。

[场景投影](../../three_d/src/projection.rs) 按 `父世界矩阵 × 自身局部矩阵` 计算世界变换，
以 f64 仿射矩阵保留非均匀缩放产生的剪切。某个祖先 inactive 时，后代保留结构但不产生可见绘制。

当前 `ReparentEntity` **保持局部 Transform**。把对象挂到具有不同变换的父实体下，其世界位置可能改变；
这不是“自动保持世界姿态”的重新挂接。只调整兄弟顺序使用 `ReorderEntity`。
类型化请求及该约定见 [editing.rs](../../editor/scene/src/editing.rs)。

### 当前 Hierarchy 显示什么

[hierarchy_views::scene_roots](../../frontend/shared/src/hierarchy_tree.rs) 只遍历作者文档的
`roots → entities[id].children`。组件不作为独立树节点；Prefab 展开的定义实体和 Model 内部节点
也不会自动进入这棵作者树。

当前视口点中 Prefab 内部投影实体时，会沿投影父链找到作者实体作为选择目标，见
[EditorDocuments::pick_action](../../app/cell_editor/src/editor_documents.rs)。因此常规选择与
TRS 编辑操作的是 Scene 内的实例放置根，不能理解成已经支持编辑 Prefab 的每个内部零件。

组织时可采用以下规则：

1. 需要作为独立对象选择、挂接、命名或设置场景 TRS 的对象，组织成独立 SceneEntity。
2. 需要反复放置的对象组合，组织成 Prefab 资源；每次放置产生独立实例根。
3. 模型导入时带来的零件、骨骼和动画目标，可继续留在 Model 内部；不要假定它们已经成为可独立操作的场景实体。
4. 需要对 Model 的某个内部零件做 Scene 层级编辑时，必须有明确的拆分或作者化能力；当前导入不会自动完成这一步。

## 3. 重要组件及当前支持边界

所有作者组件统一定义于 [SceneComponentKind](../../three_d/src/document/scene.rs)。枚举中的类型存在，
不等于 Inspector 已开放完整编辑，也不等于场景运行已经执行该类型。

| 组件 | 主要数据与职责 | 当前需要注意的边界 |
| --- | --- | --- |
| **Transform** | 局部位置、四元数旋转、缩放 | 每实体唯一；Inspector 与 Gizmo 的核心编辑对象 |
| **MeshRenderer** | `model: AssetId`、稳定材质绑定、cast/receive shadow 标志 | 引用整个 Model；几何不内嵌 Scene。旧按位置 `materials` 列表已删除；稳定材质槽经正式绑定命令编辑 |
| **PrefabInstance** | Prefab AssetId、PrefabInstanceId、root 映射、覆盖数据 | Scene 保存实例放置根；Definition 子树在投影时展开。当前支持稳定材质覆盖，不支持任意字段 override/Unpack |
| **Animator** | `controller`、有序 `clips`、`autoplay`、`speed` | 关联模型动画；正式运行拒绝非空 Animator Controller，并校验片段与目标模型身份 |
| **SkinnedMeshRenderer** | Model AssetId、skin 选择字段 | Scene 直接组件可做只读 rest-pose 归一化；Prefab Definition 内同类型仍被静态展开拒绝。不要把此枚举等同于完整蒙皮编辑器 |
| **PointLight / DirectionalLight / SpotLight** | 分别持有 cd+range、lux、cd+range+锥角；共享 `PunctualLight` 运行投影 | 作者组件保持独立类型，Sun 是 Directional 的界面名称；Spot 锥角在作者值中是半角 radians |
| **AreaLight** | 线性颜色、总光通量 lm、矩形局部宽高 | 单面朝本地 -Z；运行使用有界采样近似，不包含面积阴影 |
| **Effect** | Effect 资源引用、enabled、seed、tint、intensity、锚点、时钟和动画相位映射 | 支持绑定 Scene/Prefab 实体、组件及 Model 节点；采样结果和播放时间不写回组件 |
| **GaussianRenderer** | Gaussian 资源 AssetId | 产生单独的高斯投影，交给 GaussianRenderer 绘制；并非普通 MeshRenderer |
| **Camera** | 透视垂直 FOV 或正交高度、near/far、世界位姿 | 以精确 ComponentId 引用可空主相机；未指定时运行使用冻结的编辑后备视角，不存储该后备相机 |
| **Orbit / PlanarMove / Fly CameraController** | 同一 Camera Entity 的独立导航配置 | 每实体至多一个；运行修改副本姿态，作者参数通过 Command 编辑；替换类型分配新 ID |
| **Parametric Mesh / Bézier / NURBS** | 八种 Mesh 参数与两类曲线的 Circle/Free 模式 | 派生几何可重建，参数及曲线点 ID 是作者数据；Inspector、Gizmo 与无窗口 Command 共用验证 |
| **Custom** | `type_name` 与类型化 `SceneValue` 属性表 | 可保存、查询和扫描引用；不会自动执行脚本。当前运行遇到激活实体上的 Custom 组件会明确拒绝启动 |

组件细节入口：

- [light.rs](../../three_d/src/light.rs)：`PunctualLight`、单位与校验。
- [effects.rs](../../three_d/src/document/effects.rs)：`EffectComponent`、`EffectTarget`、锚点与时钟。
- [material_bindings.rs](../../three_d/src/document/material_bindings.rs)：`MeshMaterialBinding` 与 `PrefabMaterialBinding`。
- [scene_execution.rs](../../frontend/scene/src/scene_execution.rs)：`execution_animation` / `inspect_document` 的运行支持范围。
- [scene_execution_view.rs](../../frontend/scene/src/scene_execution_view.rs)：运行从显式主相机或内存后备相机生成 Mesh/FX/Gaussian 共用位姿。
- [projection.rs](../../three_d/src/projection.rs)：直接 SkinnedMeshRenderer 归一化、Prefab 展开和绘制组件分支。

当前 Scene/Prefab 仅接受 schema 1 的完整当前格式。旧版本、转换与
能力 epoch 门禁已删除，所有组件的具体字段、预算与运行限制继续由领域独立校验。

## 4. Prefab 与 Model 怎么组合

### Definition、放置根与派生实体

[PrefabDocument](../../three_d/src/document/prefab.rs) 在 SceneDocument 外增加 `format`、版本和固定
`root`，要求只有该单根。创建时，根实体和 Transform 的 ID 从 Prefab AssetId 的命名空间派生。
领域 Adapter 限制破坏固定根的操作；Definition 不能包含 PrefabInstance 或 prefab_source，因此
当前不支持嵌套 Prefab。

`SceneDocument::instantiate_prefab` 创建的作者记录是：

```text
Scene 作者实体 Engine_A
├── Transform                          实例放置变换
├── prefab_source                      定义 AssetId + 实例 ID + local_key="root"
├── PrefabInstance
│   ├── prefab                         定义 AssetId
│   ├── instance                       稳定实例 ID
│   ├── local_to_entity                仅映射 "root" → Engine_A
│   └── material_bindings              明确的实例材质覆盖
└── 作者自行增加的子实体
```

Definition 后代不会复制到 Scene 的作者实体表。投影时，实例的内部身份为
`ProjectedEntityId::Prefab { instance, entity }`，组件身份同理；普通作者实体使用
`ProjectedEntityId::Author`。

```text
渲染展开后的关系
Engine_A（作者放置根）
├── DefinitionRoot（实例 ID + 定义根 ID）
│   └── DefinitionChild（实例 ID + 定义实体 ID）
└── LabelAnchor（作者自行添加）
```

Definition 根的局部 Transform 叠加在作者放置 Transform 之后；作者自行添加的子实体只跟随放置根，
不继承 Definition 根的局部变换。完整绘制变换还会叠加 Model 节点的局部层级变换。

### Model 内部组织与导入结果

[ModelAsset](../../three_d/src/asset/model.rs) 包含 `nodes`、`meshes`、`material_slots`、规范数据块及
可选 lighting/skinning。ModelNode 用 `LocalId`、`parent`、局部 Transform 和 mesh 引用构成模型层级；
一个 Mesh 又可包含多个 primitive，每个 primitive 引用顶点/索引 typed stream 和材质槽。

[PrefabImportDraft::resolve](../../three_d/src/document/prefab_import.rs) 当前生成单根 Prefab，
在根上挂一个引用 Model 的 MeshRenderer；存在动画时再挂 Animator。它不会将来源模型的每一个节点
生成为 Prefab 中的 SceneEntity。

多个 Scene 实例可以共享同一 Model、Material 和 Texture；每个实例保留独立变换与身份。
`PrimitiveKey` 使用 Model 的 AssetId、Revision 和 primitive LocalId 标识几何，
`DrawIdentity` 使用投影组件、Model node、primitive 标识具体绘制实例。

### 材质和资源引用

材质继承顺序为 **Model 默认值 → Renderer 覆盖 → Scene 中的 Prefab 实例覆盖**。
没有覆盖记录表示继承；存在记录且 `material: None` 表示明确停止继承。
覆盖按 Model/slot 或 Prefab/entity/component/Model/slot 的完整身份定位，不按 Vec 下标定位。

Scene 的 Model/Prefab 等 AssetId 引用在一次授权快照中解析为版本；材质、贴图、Effect 等使用
[AssetRef](../../three_d/src/asset/mod.rs) 的位置可以显式固定 Revision。`ResourceVersion` 则是读取后
已经确定的 AssetId + Revision。不能把这些不同类型的引用一概理解成全部固定版本。

## 5. 编辑、加载、运行的代码分工

```text
Hierarchy / Inspector / Viewport
        ↓ 编辑请求；连续操作先进入临时 Draft
ProjectController
        ↓ SceneEditTarget + SceneEditRequest
scene_editor::prepare_scene_edit
        ↓ ProjectCommand / prepared command
ProjectSession + SceneProjectAdapter / PrefabProjectAdapter
        ↓ 权威文档、Diff、Revision、History、保存
SceneLoadPlan / SceneResourceSnapshot
        ↓ 授权资源版本、完整投影、payload 就绪度
ScenePreview 或 ApplicationRun 的 RuntimeSceneState
        ↓ 临时变换、动画/Effect 采样、相机与显示选项
render::StaticSceneRenderer / EffectRenderer / GaussianRenderer
```

| 模块 | 拥有的内容 | 关键入口 |
| --- | --- | --- |
| `cell_3d`（目录 `three_d`） | 作者格式、纯校验、资源内部数据、实例投影与动画/特效计算内核 | [document](../../three_d/src/document/mod.rs)、[projection](../../three_d/src/projection.rs)、[asset](../../three_d/src/asset/mod.rs) |
| `scene_editor` | Project Adapter、语义操作、资源依赖验证、有预算的读取与编辑准备 | [editing.rs](../../editor/scene/src/editing.rs)、[project_adapter.rs](../../editor/scene/src/project_adapter.rs)、[prefab.rs](../../editor/scene/src/prefab.rs) |
| `cell_project` / `db` | 会话、作品修改的权限和版本、事务、历史、发布与恢复 | [Project 文档](../../project/README.md)、[作品权威契约](editor-interaction-command-contract.md) |
| `app/cell_editor` | 工作区组合、活动文档/选择、Inspector、每文档视口与播放会话 | [project_controller.rs](../../app/cell_editor/src/project_controller.rs)、[editor_documents.rs](../../app/cell_editor/src/editor_documents.rs) |
| `render` | GPU 资源、视图目标和绘制提交 | [scene.rs](../../render/src/three_d/scene.rs)、[静态场景绘制合同](../../render/docs/static-scene-preview.md) |

`SceneResourceSnapshot` 是已授权的只读输入，包含作者 Scene、版本化资源、共享字节块、SceneProjection
和就绪度；它不建立另一套作者历史。`SceneLoadPlan` 先验证完整描述图，再分批准备 payload，
尚未就绪资源只影响显示，不应删掉作者 Hierarchy。

编辑视口的观察相机、hover、高亮、Gizmo、临时 Draft 和播放时钟属于视图/运行状态。自由 Orbit
随每个文档视口保留；“从此相机查看”只临时切换观察投影，导航可返回自由视角。活动实体选择由
SceneControllerState 管理，切换 Scene 时会清空选择。场景中的 Camera 组件是作者数据，
不能和 Orbit 状态混作同一对象。

### 常用操作去哪找

| 要理解或扩展的内容 | 代码位置与检索符号 |
| --- | --- |
| 实体创建、删除、父子重挂与排序 | [scene.rs](../../three_d/src/document/scene.rs)：`create_entity`、`delete_entity`、`reparent`、`reorder` |
| 给组件增加持久字段或新类型 | [scene.rs](../../three_d/src/document/scene.rs)：`SceneComponentKind`；随后核对 Adapter、Diff、资源引用及当前基线登记 |
| 组件操作与可发现的语义能力 | [project_adapter.rs](../../editor/scene/src/project_adapter.rs)：`component_from_request`、`edit_document`；[discovery.rs](../../editor/scene/src/discovery.rs)：`referenced_assets` |
| 无窗口实体/组件编辑请求 | [editing.rs](../../editor/scene/src/editing.rs)：`SceneEditRequest`、`prepare_scene_edit` |
| GUI 命令提交 | [project_controller.rs](../../app/cell_editor/src/project_controller.rs)：`execute_scene_edit`、`scene_set_transform` |
| Hierarchy 如何生成和派发选择/拖动 | [hierarchy_views.rs](../../frontend/shared/src/hierarchy_tree.rs)：`scene_roots`；[ui/hierarchy.rs](../../app/cell_editor/src/ui/hierarchy.rs) |
| Inspector 与 TRS Draft | [scene_ui.rs](../../frontend/scene/src/scene_ui.rs)：`SceneUi` |
| Gizmo 的交互和几何 | [scene_interaction.rs](../../frontend/scene_view/src/scene_interaction.rs)、[scene_gizmo.rs](../../frontend/scene_view/src/scene_gizmo.rs) |
| 视口相机、拾取、临时覆盖、GPU 准备 | [scene_preview.rs](../../frontend/scene_view/src/scene_preview.rs)：`ScenePreview` |
| 当前场景如何加载资源 | [resource_snapshot.rs](../../editor/scene/src/resource_snapshot.rs)、[scene_load_plan.rs](../../editor/scene/src/scene_load_plan.rs)、[scene_loading.rs](../../app/cell_editor/src/project_controller/scene_loading.rs) |
| 场景运行与停止、动画/Effect 采样 | [scene_execution.rs](../../frontend/scene/src/scene_execution.rs)、[scene_effects.rs](../../frontend/scene_view/src/scene_effects.rs)、[runtime_scene_host.rs](../../app/cell_editor/src/runtime_scene_host.rs) |
| 模型导入后如何成为可放置资源 | [static_import.rs](../../editor/scene/src/static_import.rs)、[prefab_import.rs](../../three_d/src/document/prefab_import.rs) |

建议阅读顺序：`SceneDocument` → `SceneComponentKind` → `PrefabDocument` / `ModelAsset` →
`SceneEditRequest` → `SceneResourceSnapshot` / `project_static_scene` → Hierarchy / SceneUi / ScenePreview。

## 6. 当前实现边界

- GUI 已接入实体与层级操作、TRS、材质绑定等能力；尚未发现通用“添加任意组件”的 Inspector 面板。
  `SceneEditRequest` 中有灯光、Animator、SkinnedMeshRenderer、Effect 等专用请求，不能据此推断 GUI
  已经提供每一种按钮。工具栏创建普通实体和放置 Prefab 当前均从 Scene 根开始，再通过层级操作组织。
- Prefab 有独立 Adapter 和 `EditorRegistry` 路由，但 [EditorDocuments](../../app/cell_editor/src/editor_documents.rs)
  当前没有专门的 Prefab surface 分支。领域可编辑不等于独立 Prefab GUI 编辑器已经完成。
- 当前没有嵌套 Prefab、variant、通用 override 和正式 Unpack。不要把删除 PrefabInstance 组件视为
  Unpack：该组件与实体 `prefab_source` 是成对记录，删除组件不会自动将展开内容转为作者实体。
- Model 内部节点和展开后的 Prefab 实体不自动成为 Hierarchy 可编辑项；这直接影响零件级装配方案。
- 场景运行目前主要消费模型动画和 Effect，并保留独立观察相机；不是具备任意 Custom 行为、
  Animator Controller 和作者主相机选择的完整游戏运行系统。
- 当前内建组件枚举没有 Rigidbody、Collider、AudioSource 或 BlueprintBehaviour。资源目录中有某类
  资源，不代表场景已经具有相应的组件和执行系统。
- 旧的 [Scene 设计](scene-document-system.md)、[Prefab 设计](prefab-definition.md) 及
  [静态快照说明](../../editor/scene/docs/static-scene-snapshot.md) 存在版本和能力描述滞后。
  例如旧快照说明概括“SkinnedMeshRenderer 全部拒绝”，当前源码已对作者 Scene 直接组件做 rest-pose
  归一化，但仍未同样覆盖 Prefab Definition。连续作品编辑应以当前 [Draft/Command 契约](editor-interaction-command-contract.md) 为准。
