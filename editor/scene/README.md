# scene_editor

`scene_editor` 拥有 Scene/Prefab 的项目 Adapter、语义发现、Command 和资源读取。
`SceneProjectAdapter::new()` 与 `PrefabProjectAdapter::new()` 使用当前完整格式：
必填独立 `schema_id` 与 `schema_version = 1`，不写入格式代际标记。
领域 codec 不自动读取或转换旧正文；领域版本不等同于[工程容器版本](../../app/cell_editor/README.md#工程保存与历史)。
格式契约见 [当前格式基线](../../docs/architecture/format-baseline.md)。
作者 JSON 使用两空格缩进；紧凑与格式化编码在相同当前合同下具有相同语义和身份。

权威文档、稳定 ID、层级、组件、Transform 和纯校验由
[`cell_3d::document`](../../three_d/README.md) 提供。本包不依赖 UI、渲染或运行 ECS。
投影、空间索引、选择、Gizmo 和 GPU Handle 都不进入持久文档或 Undo。
所有作品修改经 ProjectSession 统一 Command；连续交互先建立临时 Draft，确认后提交一次完整候选。
新建 Scene 和 Prefab 的资源创建命令同时初始化所属的空蓝图，首次切到蓝图表面即可编辑。

空间 UI 表面使用 `scene.ui_surface_add` 和 `scene.ui_surface_set`。参数
`scene.ui_surface` 是完整配置 JSON。Scene Inspector 的「应用」一次提交整个草稿，
「取消修改」恢复最后接受的参数。ProjectSession 校验资源身份、类型和读取权限，发行编译
按冻结版本验证可选稳定容器。配置和运行几何见[空间 UI 表面](../../three_d/docs/ui-surfaces.md)。

## 默认项目的空白创建与基础编辑

本节记录局部作者根与 reducer 接入；正式文档工程的分页和加载路径见下一节。

Scene／Prefab 的正式创建现提供 canonical profile、64 KiB 初始正文上界及无附件的
真实 immutable owning root。空 Scene 不分配实体；Prefab 保留 AssetId 派生的单根
Entity／Transform。没有为了建立 working state 伪造 Blueprint 附件。

普通无依赖空间编辑接入同一 Project Command：Entity 创建／删除／命名／启用和
层级、局部 TRS、基础参数几何与曲线、灯光、Camera／控制器和安全组件字段。
实际操作清单在 `blueprint_incremental::spatial_working` 的 Scene／Prefab profile，
不把旧 schema 的全部操作冒充新持久 producer；Prefab 根、主相机及父子关系仍由
原正式 Adapter／codec 验证。带资源来源的旧作品继续使用原 sources-aware 路径。

空间修改使用原 working schema 下显式 `cell.scene.spatial_effect` 增量，冻结原请求、
owner 和 canonical 前后正文；提交、Undo 和冷重放执行同一完整领域 reducer，
再核对所有结果字节和资源引用集合。正文上界 64 MiB、单 Delta 4 MiB、正反 Diff
合计 8 MiB，超限原子拒绝。它是有界完整候选，不宣称已完成大场景稀疏编辑优化。

正式创建的局部 ID 按原请求、owner、实际作者 revision 和分配序号稳定派生，
重新准备、确认及冷重放一致；旧 API 缺省 expected revision 时仍使用实际 revision，
不改变原接口合同。组件的只读精确 `author_record` 使 `+0.0`／`-0.0` 等持久区别
进入完整语义 Diff，Undo 恢复精确旧值。

同值请求经完整 reducer 验证后，用当前 immutable root 内单槽、有界的验证缓存
证明零修改；缓存仅保留不超过 1 MiB 的请求 metadata 和临时证明，不是作品／历史。
no-op hook 不重新编码正文，临时证明不可持久化或重放。原内嵌 Blueprint root
继续委派，未新增一份完整 Host 正文或原始字节副本，亦未扩大其 Reference producer。

RenderRecipe 同步提供 `cell.render_recipe.working` 根，预算为 256 KiB 正文、
1 MiB Delta／2 MiB 正反 Diff；camera／settings／environment／definition 修改保持
原引用集合，`source_set` 和新增跨资产依赖本阶段未开放。未绑定 source 的配方
是合法可保存作者正文，实际渲染仍须绑定来源。普通创建、编辑和 Native 的实际
交付结果由本轮全局验收记录分别列出，源码入口不代替运行证明。
完整范围、默认项目与 Native 门见[资源创建与基础编辑交付记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/resource-creation-basic-editing.md)。

## 按文档打开的工程

按文档打开的 ProjectSession 独立保存 Scene 的根与主相机／监听器元数据、按稳定身份组织的
实体组与组件组、行为 Attachment。选中 Scene 时验证该 Scene 的层级和组件归属。模型、
材质等资源仍以原 ID／修订引用，由 ProjectSession 解析依赖元数据；各 Scene 可共享资源正文。

实体创建、移动、复制、删除、命名、启用、变换和剖切，以及基础组件、参数网格、灯光与相机
的创建和调整使用原 Scene 命令与 reducer，Project 接受后回显。候选在内存中验证完整的
选中 Scene，持久化只替换正文实际变化的页组。

Scene 的 `behavior.local_reference_create` 按完整的所属图与目标身份验证局部引用，
在一次事务中创建绑定声明、目标槽和取值节点。`scene.gaussian_instantiate` 在一次
事务中创建实体与 GaussianRenderer，ProjectSession 核对来源类型及读取权限。
两种操作均使用现有命令、语义差异与文档历史。

Prefab 使用同一空间页组保存单根层级和组件，内嵌蓝图保存在所属 Prefab 的 Attachment 中。
编辑器可以从逻辑页建立 `prefab.ready`、编辑图节点，并按 Prefab 文档撤销、保存与重开。
新增外部引用和 Shared Behavior 需要跨资产的授权来源。

### 内嵌蓝图分页

Scene、Prefab 和 Effect 共用内嵌蓝图分页。内联图合计超过 32 个节点或 32 条拓扑记录时，
附件拆成清单、图头、节点组和按需生成的[拓扑组](../blueprint/src/document_pages/topology.rs)。小图与共享来源保留单个附件组。读取所选文档时重组并校验
整个文档，包含场景层级、节点归属和规范正文大小。特效正文上限为 1 MiB，场景和预构建为
64 MiB。页头、紧凑载荷、两空格缩进的作者正文分别计量。

Project 准备蓝图环境后，符合组件预算的图在打开时建立带索引的内联定义。冻结的宿主只保留外壳、
槽位、声明与资源引用。普通节点创建、单个或批量删除、移动、属性、接线、断线以及宿主开放的库错误模式复用蓝图的
不可变工作态。每次确认只替换受影响的记录和索引路径，历史由 ProjectSession 管理。
正反向语义 Diff 记录节点、引脚、显示属性、顺序锚点和连接变化，不附带完整宿主或图正文。
按变更记录修正规范正文长度时，额外计入 Prefab 的一层、Effect 的两层缩进和空集合边界。

变更按原页范围合并。删除保留顺序空位，追加读取原尾节点的序号。删除事件入口时，同步更新清单中的
事件和处理器。大图改线只更新涉及的拓扑组和有变化的图头。首次超过阈值时从候选索引借用节点，按作者顺序生成序号并写出初始页组。
缩小后沿用已有分页，重开仍按实际页布局更新。紧凑附件内部修改仍重编单个附件组。
未准备环境的直接调用仍可使用轻量移动覆盖。涉及宿主节点、资源或槽位变化的复合命令、
超出组件索引范围的文档和整文档替换保留完整领域校验与更新路径。
内嵌图的 `behavior.graph_actions` 在同一候选上按序解析局部别名，支持普通节点创建、移动、
属性和连线子操作。各步使用上一候选的实际引脚，合并受影响的记录键后只写一次页组，
反向 Diff 按相反的步骤顺序撤销。任一步失败不发布候选，净结果不变时沿用原根。
完整正文导出、完整语义查询和其他宿主编辑仍可能物化选中文档，借用的场景组件按版本延迟生成。

[工作态实现](src/embedded_blueprint_pages/working.rs)与[局部页更新](../blueprint/src/document_pages/inline.rs)
共用同一个定义根。[工作量回归](tests/effect_move_sharing.rs)独立统计连续编辑时的完整定义
克隆和校验次数。[结构回归](tests/effect_paging_benchmark/structural.rs)逐步比对正反 Diff、
编码长度、未改页共享和重开结果。

工程内 Effect 主体使用带资产身份的 CFXD 壳页。外部 `.fx` 仍按领域 JSON 导入。
先前直接将 JSON 分块放在角色 1 的工程内作者页不能由 CFXD 解码，当前没有自动迁移。
见[分页与保存重开测试](tests/effect_paging_benchmark.rs)及[边界回归](tests/effect_paging_benchmark/regressions.rs)。

特效的[声音对象](../../three_d/README.md)与发射器使用相同的本地蓝图绑定。查询中的 `effect.sound` 对象以所属文档和 `effect/sound/{id}` 标识，提供 `effect.sound.id`、`effect.sound.clip`（项目资产 ID）、`effect.sound.volume` 和 `effect.sound.looping`。修改声音槽通过 `effect.replace_document` 提交，创建「获取绑定」使用 `behavior.local_reference_create` 和完整的 `effect_sound_ref`。删除前须先解除蓝图绑定。多个槽可共享同一声音资源，复制时只重映射项目资源与所属文档，不改变槽的本地 ID。

Scene 和 Prefab 可引用同一份包含 `ParticleSystem`、`FireSimulation` 与 `FluidSystem` 的 `.fx`。
`scene.effect_instantiate` 和 `prefab.effect_instantiate` 在一个命令中创建实体与组件，
将资源声明的锚点绑定到新实体的 Transform。已有实体使用对应域的 `effect_add`，
修改已有绑定使用 `effect_set`。Scene 锚点包含作者文档身份，Prefab 锚点保留本地身份，
展开时再加上实例身份。命令和重开检查本地归属，投影时按实际资源校验锚点与相位范围。
模拟网格状态和粒子样本不写入文档。
[浅水项目回归](tests/effects_project.rs) 使用[水面波纹样本](../../three_d/src/effects/fixtures/shallow-water.fx)，
覆盖 `effect.replace_document`、撤销重做、保存重开和 Scene / Prefab 的独立实例。
运行 `cargo test --locked -p scene_editor --test effects_project fluid_` 时，可将
`CELL_FLUID_EFFECT_PROJECT_FIXTURE` 和 `CELL_SCENE_FLUID_PROJECT_FIXTURE` 指向已有空目录，
分别生成 `Water Preview.cell` 和 `Scene Fluid.cell`。场景中左槽额外设置蓝色调和 90 tick 相位偏移，
右槽通过 Prefab 挂载，保留原始颜色和相位。

## 作者能力

- 完整 Material Definition 支持薄片/实体透射与体积吸收参数；基础、高光三字段与纹理操作保留完整参数块，见[作者合同](docs/material-transmission-authoring.md)。
  清漆标量同样通过完整定义保存，权重 0 保留其它参数；活动组合由渲染消费者验证，
  见[清漆作者合同](docs/material-clearcoat-authoring.md)。
  各向异性提供强度与弧度旋转的独立操作及完整定义入口，关闭时保留方向，
  见[各向异性作者合同](docs/material-anisotropy-authoring.md)。
  布料微纤维光泽与次表面散射通过同一完整定义入口保存，关闭时保留参数，
  见[布料光泽作者合同](docs/material-sheen-authoring.md)与[次表面作者合同](docs/material-subsurface-authoring.md)。
  可保存参数不代表渲染器支持对应散射模型。
- Entity、层级、完整局部 TRS、实体启用、组件添加/删除、Prefab 实例化、片段复制/粘贴、批量删除。
- 实体子树剖切使用 `SetSectionPlane` / `scene.section_plane_set`，完整参数进入语义 Diff；
  缺省继承，关闭停止继承。Draft、确认、复制和保存重开见[剖切合同](../../three_d/docs/scene-section-plane.md)。
- Point、Sun、Spot、Area 独立灯光组件与 Camera 光学参数、显式主相机引用。
- 八种独立参数化 Mesh 与 Bézier/NURBS 的 Circle/Free 组件；模板转换、闭合变化和普通参数编辑各有明确 Command。
- Orbit、PlanarMove、Fly 相机控制组件，使用完整 JSON 参数。
  `scene.controlled_camera_create` / `CreateControlledCamera` 在一个事务中创建 Entity、Transform、Camera 和控制器；
  保留已有主相机引用。普通 `CreateCamera` 独立可用。
  `scene.camera_controller_add/set/replace/remove` 与类型化 `SceneEditRequest` 共用相同执行路径。
  Set 保留相同类型和 ID；Replace 要求不同类型并分配新 ID；删除 Camera 同事务删除控制器并清除主相机。
  任何仍绑定退休组件的精确引用均导致候选拒绝，调用方须先显式解绑。
- 稳定材质槽经 `material_binding_set` 编辑；参数化组件的 `surface` 槽持有真实 Material 引用。
  MeshRenderer 使用具名绑定；SkinnedMeshRenderer 使用 Model 默认材质。
- Animator、Gaussian 和 Effect 绑定经正式类型化参数与资源引用修改。

创建几何、灯光或相机一次产生 Entity、Transform 和具体组件；普通曲线修改保留点 ID。
复制、片段和资源包统一重映射实体、组件、Prefab 实例、曲线点及闭合别名；引用固定版本时
必须提供真实 revision 对应关系。完整语义 Diff 描述持久正文变更，资源复制不猜测外部身份。

## 行为与资源关系

Scene/Prefab 仅使用 `attachment`：Inline 持有定义，Shared 持有真实 Library 资源与宿主 Slot。
编辑委托 blueprint_editor 的共享 reducer 和来源解析器，以所属 Scene/Prefab 的一条
`ApplySemanticAction` 提交完整作者候选与正反 Diff。局部目标校验实际 Entity/Component/Animator。
Inline 函数库的 `blueprint.library_error_mode` 复用 Blueprint 的同一个签名 reducer；
Scene/Prefab 冻结附件路径与完整 NodeRef 的校验保持不变。同模式经实际合同核验后成功受理，
保持作者正文、Revision、历史和会话游标；空 Diff 不作为跳过权限或来源验证的依据。
`behavior.extract_shared` 经 Project 的原子提取入口建立 Library 与替换来源；其 owner 正文仍须明确保存。

Scene 公开 `scene.ready/closed`，Prefab 公开 `prefab.ready/closed`；AudioSource 局部目标公开
`audio.ended(serial: Integer, reason: Text)`。其他实体/组件没有通用局部事件。
来源解析经 Project 授权描述符，固定版本不回退 current，浮动引用绑定同一冻结候选。
绑定目标子树不能携带 Owner 行为复制；完整资源复制保留行为并重映射其所有稳定身份。

`ThreeDResourceAdapter` 接入 Model/Material/Texture/Animation，`EffectAdapter` 接入 Effect，
`ImportRecordAdapter` 保存来源与固定 baseline。只读资源发现暴露真实节点、片段、材质槽与通道元数据，
不返回顶点或关键帧载荷，不建立作者工作副本。
可移植资源包校验描述符和附属块清单，引用改为导入事务分配的新资源与精确 revision。

## Material 基础参数作者入口

`ThreeDResourceAdapter::prepare_material_action` 复用原 `ProjectSessionPort` 的授权读取、
准备与版本检查；`material.pbr_parameters_set` 一次确认完整六字段 PBR 参数块。
`material.parameters` 对象使用 `material.base_color/metallic/roughness/emissive/normal_scale/occlusion_strength`
六个独立的带命名空间键；linear 数值保留 f64，HDR emissive 允许大于 1。

默认 Cell Editor 内存作者路径将同一 Material 语义请求交给 `prepare_session_edit` /
`apply_prepared_session_edit`，以原作者 cursor 接受一次 `AcceptedInSession`；显式 Save 才发布。
上述 `prepare_material_action` 返回的发布计划仍供明确的 PublishedOnly 调用者使用，不能绕过当前
会话的未保存作者状态。保存及 Undo/Redo 后，App 重新读取 Material/RenderRecipe 作者投影。
完整 SemanticRef、作者 Revision 与 ProjectRevision 必须匹配，纹理顺序、精确 pin、alpha 和双面保持。
无变化返回无计划；raw Action 返回明确 no-change 错误，不增加空事务。
语义值受 16 KiB、128 节点、4 层和 32 数字预算约束；不能精确表示为 f64 的整数拒绝转换。

正文、正反 Diff、Undo/Redo、保存和只读权限均由现有 Project 管理。
`material.pbr_extensions_set` 以 `material.extensions` 一次确认恰好三键
`material.ior/specular_weight/specular_color`，保持六个基础字段及全部引用。
Snapshot 始终投影有效默认值；canonical 正文仍在精确中性时省略扩展块。
`material.pbr_anisotropy_set` 通过唯一 `material.anisotropy` 参数一次确认恰好
`material.strength/material.rotation` 两键；强度为 [0,1]，旋转为 [-π,π] 弧度，均为有限 f64。
它保留基础参数、其它扩展与全部纹理；旧 IOR/specular 三键操作也保留各向异性。
强度为 0 时改变合法旋转仍产生作者 Diff；完全无变化才不增加事务。
`material.texture_binding_add/set/remove` 编辑完整七用途绑定；Add 由 Project 分配新 LocalId，
Set 保留 ID、用途与顺序，固定 pin 不回退 current。Material-only 关系根读取实际 Texture 描述并验证授权。
完整目标、完整正反 Diff、无变化与保存重开复用同一 Project 路径，
[作者合同](../../docs/architecture/material-authoring-actions.md)记录已实现操作与后续 Inspector／HDR 范围；后端合同测试不代表 GUI 或画面验收。

`material.definition_set` 通过 `MaterialDefinitionEdit` 一次确认完整 PBR 基础参数、扩展、
Alpha、双面与至多七个完整纹理绑定。DTO 是 Command 输入，不是新持久格式。保留绑定必须保留
真实 LocalId、用途与相对顺序；新增项显式 `existing_id = None`，由 Project nonce 与用途派生
不同的新 ID。删除后重新添加不复用身份。全部来源仍做授权与精确 pin 校验，无变化不产生事务。
该操作独立使用 16 KiB／512 节点／7 层／128 数字预算；原基础、扩展及逐纹理 API 与预算保留。
完整 extensions 要求 IOR、specular weight/color、transmission、clearcoat、volume、
anisotropy、sheen 与 subsurface 九个键；各块必须提供完整字段，作者允许合法参数组合，
渲染准入由消费者判断。字段、独立命令、渲染准入及
回归入口见[各向异性作者合同](docs/material-anisotropy-authoring.md)。

## RenderRecipe 作者入口


`RenderRecipeProjectAdapter` 提供独立 Custom(`cell.render_recipe`) 作者合同和
`prepare_render_recipe_action`，沿现有 Session/Command 编辑完整 source、environment、camera
与五组 settings。未绑定 source 可保存但不可渲染；Model/Texture 类型与精确 pin 由 Project
关系读取校验，环境描述仅接受 RGBA16F/TopLeft。完整 Diff、NoChange、Undo/Redo 和保存重开
复用统一 Project。复制/包重映射缺精确 pin 映射拒绝，不持久化 prepared material index。
详见[Recipe 作者合同](docs/render-recipe-authoring.md)。App 注册、GUI 和环境渲染接入仍需竖向闭环。

## 静态读取与来源转换

在资源会话中，`ThreeDResourceAdapter` 以完整、规范化的描述符保存模型、材质、纹理与动画，
并保留引用的资源身份和版本。几何与像素数据走独立的资源块预算。材质编辑仍执行完整的来源
和候选文档校验。配方检查工具在只读打开工程前注册配方和资源适配器。

`AuthorMaterialAnchor` 独立核实真实 Material 根 metadata，不读取旧贴图像素；封闭 key 保留
原 PR/cursor/hash 与 saved/dirty，支持后续修复 Draft 的读取基线。完整 Author proof 可以合法
派生 Anchor，warm reuse 仍重新授权。详见[Material Draft 来源](docs/material-draft-resources.md)。
`MaterialDraftDependencies` 独立核实候选 Texture 来源与已发布 payload role，复用封闭 raw/mips；
最多七完整引用共享8 MiB描述／64 MiB像素预算。浮动 dirty 与精确 pins 共存，未提交候选不伪装
Author 或 Saved Material 根。相同依赖可无 IO 派生，但当前权限和 Host lease 仍由调用方维护。

`AssetResourceSnapshot::load_texture` 可读取独立的精确 Texture 根版本。
`TextureSnapshotDemand::Metadata` 只授权和校验描述符，不读像素块；`Pixels` 读取完整规范像素，
提供共享 `ResourceCache` 时复用封闭 mip 证明。两条路径均冻结 Catalog／ProjectRevision，
缓存命中后仍重新授权并在结束复核根版本。纹理格式证明不等于环境映射或非负 radiance 证明；
这些角色由消费方另行检查。独立 Texture 不以材质贴图用途推断需求。

`SceneResourceSnapshot` 从授权端口读取作者正文与固定资源版本，展开实例并复用不可变 CPU 块。
`SceneLoadPlan` 分批读取完整校验后的描述符与载荷，保留独立就绪度、预算、授权、取消和故障边界。
单读退避耗尽后的 Busy 不终止载荷计划：已确认批次保持原资源、计数和任务游标，未确认批次须
重新授权后重试；取消、权限、身份与预算错误仍终止计划。只有批次末校验成功才统一安装候选，
不会以部分 IO 完成为由跳过任务。错误标注 author/catalog 或 step 阶段及已确认批次的读取字节。
`SceneSnapshotReadPort` 统一正式 Project Reader 与冻结运行 Reader；Busy 有界退避不改变冻结身份。
Scene Host 可在单次异步 author/catalog/generation/descriptor 调用上等待 Busy，保留原
describe future 已取得的完整输入；不能用整图重新读取代替这种逐读入场，也不能跳过末尾复核。
来源含确切领域、作者来源与授权资源来源；没有来源证明的纯 fixture 不能用作运行输入。
缓存命中仍需当前描述符授权，复用快照必须核对依赖、物理 Head 和 ProjectRevision。

冻结的 ConfirmedAuthor 资源使用私有投影版本，包括内容未改动的 Model 和 Animation；
这些版本不冒充正式发布。Effect 模型节点锚点或 Clip phase map 持有精确 Published pin 时，
`SceneResourceSnapshot::resolve_effect_current_version` 仅在同一授权闭包同时保有两个完整版本的
描述符与来源证明、当前 Author 未 dirty、`saved_revision` 恰为该 pin、ProjectRevision 相同，
且 Author fingerprint 等于该 Published content hash 时，允许派生只读的当前 view 映射。
节点映射只进入 `SceneEffectAnchor`，原 Scene/Prefab、Effect 绑定和持久 pin 均不改变；
Animator 与 phase map 的比较复用同一证明。旧 pin、不同正文、dirty 或缺失 Published 证明均拒绝，
不会按 AssetId 单独匹配或额外读取闭包外资源。Effect 纹理/体积 mask 继续读取其精确 Published
版本，不使用此映射。私有 view key 不得用于作者 Command 或保存。

`AssetResourceSnapshot` 可独立读取 Model、Material、Effect 及纹理依赖，供资源预览和缩略图使用。
`StaticGltfImport` 与正式 glTF/GLB 导入接入同一准备/暂存/发布端口；有动画时生成真实 TRS/Skin 资源，
同时建立 Prefab 和来源记录。未知发布结果保留暂存清理句柄并查询回执，不能盲目重试。
普通导入、资源包导入与复制均沿 Native/Web Storage Port 的同一作品规则执行。

## HDR 纹理导入

`ProjectHdrTextureImport::begin` 冻结来源身份、ProjectRevision、实际目录及两个相对输出路径；
`prepare` 通过共享 ProjectBlobSink 调用规范 HDR 转换器，准备一个 Texture 与真实来源 Record。
Record 固定绑定该 Texture 的事务分配版本，原来源 SHA、顺序块与报告留存；不制造 Model、
Prefab 或 scene/0。默认 Cell Editor 对原 ProjectPreparedCommand 使用
`accept_prepared_session_edit(command, cursor)` 一次接受到作者会话，显式 Save 才发布；
明确的 PublishedOnly 调用者才使用 `apply_prepared`。准备与取消不增加作者历史。
准备失败用新 OperationContext 清理，清理失败保留原因；未知 apply 结果保留原 job/receipt，
不得隐式取消或重放。`HdrImportTarget` 由调用方审阅，路径冲突由 Project 原规则拒绝，不静默改名。
会话接受结果未知时，持久 Head 未推进不证明未接受，不能退休暂存或借发布恢复重置历史。
Native/Web 与无窗口调用共享此入口；GUI、GPU 和浏览器完成状态需要各自实际验收。

## Memory-first 会话与 Inline typed shell

真实 Cargo feature `memory-first-authoring` 转发
`blueprint_editor/memory-first-authoring` 和 `cell_project/memory-first-authoring`。
组合根须启用 `scene_editor/memory-first-authoring`。Accepted 作者修改与正式发布分离，
ProjectSession 唯一拥有作者状态、edit cursor、Undo/Redo、保存和恢复；没有 GUI 作者 shadow。

[SceneProjectAdapter](src/project_adapter.rs) 与 [PrefabProjectAdapter](src/prefab.rs) 的
`open_working_state` 通过 [blueprint_incremental](src/blueprint_incremental.rs) 复用
[EmbeddedBlueprintHost](../blueprint/src/embedded_incremental_adapter.rs)。冻结的 typed shell 保留
完整宿主和 wire image；Scene 的 `/attachment`、Prefab 的 `/scene/attachment` 路径、slot、
bindings 与完整资源引用不能由增量 delta 改写。宿主/引用完整校验在冷打开完成，引用授权由 Project 负责。

受支持的 Blueprint scalar、move、member delta 校验完整语义 scope、声明类型及引用不变性；
warm 编辑及 Undo/Redo 不做整宿主 codec/snapshot。Shared、无 Inline 附件或其他宿主修改保留
完整 Adapter fallback，不丢失已接受的 pending 修改。字节读取、保存及完整 fallback 可以 materialize
当前宿主，保持所有 Entity、Component、Transform、settings 与附件身份。

当前 generic cold opener 仍有一次 `encode_with_definitions`，用于 canonical 字节预算上界；
不将这次冷编码计入 warm 零 codec 承诺，也不声称结构编辑或所有读取都无需完整编码。

### 正式 Scene session planner

[editing](src/editing.rs) 的 `prepare_scene_session_edit` 与原 `prepare_scene_edit` 共用同一领域
operation mapper。新入口读取当前 accepted author document，保留调用方的 published revision，
并在异步读取及返回时校验精确 `ProjectEditCursor`；返回 `Option<ProjectCommand>`，自身不修改
作者状态、历史或发布 Head。调用方经正式 `accept_session_edit` 在相同 baseline 接受命令。

结构修改允许受控完整 materialization/Adapter fallback，不强制保存，不复制 App 领域语义，
不丢弃 pending Blueprint 编辑。`SceneEditRequest::Save` 不进入此 planner；保存使用独立的
`save_all_session_edits` lane。`created_scene_entities_from_changes` 从 accepted changes 提取新建
实体供选择，不伪造具有耐久发布含义的 `Applied` 回执。

契约与回归导航：[Memory-first 决策](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md)、
[文档分页与跨资源引用回归](tests/document_pages.rs)、[资源快照与缓存边界回归](tests/asset_resource_snapshot.rs)。

## 导航与验证

- [场景编辑与自包含 GLB 接入](docs/scene-editing.md)
- [静态场景快照](docs/static-scene-snapshot.md)
- [渐进场景读取](docs/progressive-scene-loading.md)
- [共享 CPU 资源](docs/shared-cpu-resources.md)
- [轻量 Scene、Prefab 与 3D 资源架构](../../docs/architecture/scene-document-system.md)
- [输入、命令与作品权威契约](../../docs/architecture/architecture-contract.md)

```bash
cargo test --locked -p scene_editor
cargo test --locked -p scene_editor --all-targets --no-fail-fast --features memory-first-authoring
cargo check --locked -p scene_editor --target wasm32-unknown-unknown
```

## 声音作者入口

`SceneEditRequest` 的 Source 创建/添加/替换、Listener 添加/替换/主引用设置，
统一映射 `scene.audio_*` 语义 Command。数字交互先 Draft，确认一次事务；
未绑定 clip 的 Source 可保存，绑定后依原始 Audio 资源路径授权读取，固定版本不回退。
声音仍是 WAV/MP3/OGG 原始内容，无额外声音描述文件或 Audio Adapter。
完整配置进入语义 Diff，Undo/Redo/保存沿用 ProjectSession；运行绑定与播放生命周期由
`cell_player` 的共享 Scene Host 处理，解码/混音/设备复用 `cell_audio`，App 负责平台组合。

Scene scalar 回显保留 Core image 的完整作者游标和已有资源 Arc，正文投影本身不授予会话租约。
来源、累计统计与完整 codec 限制见 [静态场景快照](docs/static-scene-snapshot.md)。

[布料光泽作者合同](docs/material-sheen-authoring.md)说明 Sheen 的完整 Definition、Diff、
Draft/Apply、来源转换与历史保存边界。

## Scene Animator 函数对象作者边界

`behavior.binding_create(local_target)` 与 `behavior.local_bind` 复用完整 `ComponentRef`，
不持久化运行句柄。Scene owning Adapter 校验 `LibraryCall` 的实际组件类别，
Animator context 只能绑定同一 Scene 的真实 Animator，普通组件/Entity 拒绝；Prefab 的
Animator `LibraryCall`（包括未配置占位）明确拒绝，普通 Prefab Animator Host 能力不受此限制。

`library_binding_context(&SceneDocument, is_prefab)` 只投影已校验 slot 的绑定类别，供 Inspector
metadata 使用，不读取 Widget、不更改作者正文。稀疏编辑冻结同一 owning Scene 的类别索引，
准备、确认、inverse 与同选验证遵守相同类别守卫，保存和重开由 ProjectSession 与领域 codec 管理。

## 共享资源与运行边界

CPU 缓存、预算、sealed prepared 值、Effect/Animator 纯展开、快照拾取和 Gaussian 边界的
唯一实现位于 [`cell_resources`](../../resources/README.md)。本包通过 `editor_resources`
的 Project 适配与同类型重导出复用它们，不维护第二套运行算法。
`ProjectSceneReadPort` 的确切版本块读取经过共享 `ResourceReadPort` 和有界身份校验；
Project 适配器继续执行原 Session 授权及 generation 检查，缓存命中不授予权限。

`cell_resources::scene::SceneRuntimeSnapshot` 拥有中立运行数据。本包的
`SceneResourceSnapshot` 包装其 Arc 和作者/Project 来源、Revision、dirty、统计信息，
保留 scalar 编辑、Catalog、渐进 `SceneLoadPlan` 与再授权入口；Deref 读取同一份数据。
`freeze_runtime_source` 在 App 完成原冻结来源核验后导出带来源戳的中立数据；该戳仅用于
身份比较，不能充当授权。后续作者投影通过 copy-on-write 更新，运行输入保持冻结。

纯资源引用扫描由 `cell_3d::document::resource_refs` 提供；Project 授权和作者变更观察留在
本包。独立发行描述使用 `cell_3d::runtime::scene_data`，发行来源通过
`cell_resources::scene_release` 构建快照，不依赖本包或作者 attachment decoder。
唯一的 Scene runtime Host、相机/动画执行和呈现适配位于
[`cell_player`](../../player/docs/scene-runtime.md)；App 组合平台设备与窗口策略。

这些源码边界和合同测试独立于平台验收；实际 Native/Web 运行、音频设备、真实窗口
交互、独立分发以及性能/体积门另行验证。

## 关闭项目 typed delta 准入

Scene 与 Prefab 的正式 `validate_persisted_delta` 分别只接受
`cell.scene.embedded-blueprint-working.v1` 与
`cell.prefab.embedded-blueprint-working.v1`，复用 Blueprint 的现有严格
`NodeDelta / MoveBatch / MemberDelta` codec。合法当前 payload 完成结构准入，不返回格式协商 capability；
错误 schema/owner、未知 variant/字段和畸形局部载荷拒绝，不借迁移引入 UI wrapper 语义。

该门仅检查关闭历史的格式、完整 scope 与局部预算；不重放整段历史，不 materialize 宿主，
也不替代 transition 对精确旧值、冻结 attachment/slot、Animator context 或资源来源的验证。
该领域 hook 不处理项目容器升级。
