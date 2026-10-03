# scene_editor

Scene/Prefab 正式 JSON 作者编码使用两空格缩进，字段与数组顺序沿原合同保留。
旧紧凑 JSON 仍可读，正常新建或编辑后写入保持 schema 和实体/组件/内嵌蓝图身份；
未修改旧正文不自动重写。片段作者候选预算按实际格式化输出检查，片段传输合同保持原状。

`scene_editor` 拥有 Scene/Prefab 的项目 Adapter、语义发现、Action 与历史接入。
`light_camera_authoring` 对新项目创建 v8 Scene/Prefab；`scene.light_create` 在该格式下
一次创建 Entity、Transform 和具体 Point/Directional/Spot 组件，`scene.area_light_create`
与 `scene.camera_create` 采用相同的单事务边界。灯光/相机参数整体替换、显式主相机引用
和实体启用均经过同一 Project Command。旧无单位 `Light` 在 v8 被拒绝。
`parametric_authoring()` 显式为新作品启用 Scene/Prefab v9 和 Project Head epoch16。
八个独立 Mesh 参数组件及 Bézier/NURBS 的 Circle/Free 模式经
`scene.parametric_mesh_create/set`、`scene.curve_create/set/make_editable/closed_set`
提交；创建一次产生 Entity、Transform 和组件，连续编辑只在确认后替换完整合法参数。
普通曲线参数替换保留点 ID；模板转换和 NURBS 解除闭合由命令分配身份，Undo 恢复原身份。
复制及资源包重映射独立点与闭合别名。`surface` 为无 Model 资产的稳定单材质槽，
复用正式 `material_binding_set`（`scene.model` 缺省，`scene.slot=surface`）及材质引用授权。
已有作品不自动改格式；v8 可显式迁移到 v9，更早版本需先完成灯光单位/格式转换。
权威文档、稳定 ID、层级、组件、Transform 与纯校验由
[`cell_3d::document`](../../three_d/README.md) 提供；调用方直接依赖新内核，本包不重导出旧路径。
`SceneProjectAdapter` 将 Scene 接入 ProjectSession。
`ThreeDResourceAdapter` 将 [Model/Material/Texture v1](../../three_d/docs/asset-format-v1.md)
接入候选资源图，校验分块与具名引用。只读领域发现同时覆盖 Model、Animation、Material、Texture：
`cell.resource3d` schema 不提供修改操作，完整 DocumentPath 绑定实际资源及稳定局部 ID。
Animation 公开真实片段名、秒制时长、目标节点与通道插值/键数/时间范围；Model 公开节点层级、
TRS、mesh/primitive/material-slot 身份和边界。Model 自身不持 Animator 或片段绑定，实际关系
须从 Scene/Prefab 的 Animator 查询，不能据片段时长推断曲轴角度。查询不返回顶点或关键帧值。
纯 codec 先校验格式和描述字节预算，Project 再统一授权、分页与响应预算；无作者正文、历史或 Head 写入。
`ImportRecordAdapter` 留存来源与固定 baseline；
`StaticGltfImport` 将 [静态来源转换](../../three_d_tools/docs/static-gltf.md) 接入正式暂存和准备端口；
其 `begin_animated` 入口沿用同一协议导入节点 TRS Animation 与骨骼蒙皮 Model 资源，
同时生成引用真实 Model 的单根 Prefab，并将来源和初始 baseline 纳入同一次发布。
`SceneResourceSnapshot` 从授权端口读取作者草稿与固定资源版本，展开静态实例并复用不可变几何块，
见[静态场景快照](docs/static-scene-snapshot.md)。
`SceneLoadPlan` 提供完整 descriptor 验证后的有界资源批次与独立就绪度，见[渐进场景读取](docs/progressive-scene-loading.md)。
`SceneSnapshotReadPort` 是同一读取器的窄输入边界：正式 `ProjectSceneReadPort` 转发绑定
Project 查询，运行输入可用 `describe_with_reader`／`step_with_reader` 与对等 yielding 入口。
异步计划经可覆盖的 `catalog_async` / `check_generation_async` 读取；默认先检查取消，仍委托
原同步规则。冻结运行 Reader 在每个授权阶段仅对 Busy 有界退避，保留原冻结身份、取消上下文
和已完成 plan 进度；同步接口不等待、不重试，也不跳过授权。载荷读取后的再次授权同样只
重试授权，不重新读取已经验证的载荷。

投影索引明确带 `SceneSourceProvenance`；私有 Author view ID 只作为缓存键，不传回 Project，
dirty／从未保存资源不会冒充 Published。描述和载荷继续校验长度、摘要、类型、角色与预算。
`SceneResourceSnapshot.provenance` 正式读取时为 Some，保留确切 root_domain、作者来源和
已授权读取的资源来源；None 仅表示没有作者来源证明的纯投影 fixture，不能作为运行输入。
已完成的计划可在 Host 证明连续的无关作者 Diff 后调用
`rebase_unrelated_project_revision`：计划自身再核对 Catalog 依赖、Scene 作者
资源与每个描述版本，才衔接新项目修订。未完成计划或来源变化必须重新读取。
`AssetResourceSnapshot::load` 以精确 Model、Material 或 Effect 版本为根读取完整 Material/Texture 依赖图，
供[资源缩略图](../../docs/development/image-resource-browser-plan.md)使用，无需作者 Scene 或工作副本。
它与 Scene 快照共用读取器、来源预算、descriptor/manifest/hash 校验和依赖解析；浮动引用仅在
本次冻结的 Catalog 中解析，精确版本不回退为 current。复用旧快照的不可变块仍需重新授权描述，
完成前再次读取根描述并检查物理 Head、epoch 与 ProjectRevision；调用方核对会话/请求身份后
才替换显示。此快照不创建 Session、Transaction 或 Undo，也不持有 GPU 资源；
应用将解码或离屏结果交给[RGBA 图片合成](../../render/docs/raster-images.md)。

`prepare_scene_edit` 经同一授权端口准备
绑定 Project/Scene/Revision 的实体、完整局部 TRS、Prefab 实例化、稳定材质覆盖和保存操作；完整变换修改形成一次历史。
`plan_scene_scalar_edit` 是它与实验性内存会话共用的纯规划入口，覆盖实体名称和
局部 Transform/平移；只返回带作者基线的 Project Command，不自行提交。
`SceneResourceSnapshot::with_scalar_author_body` 可在确认这类不改变资源引用的
编辑后，用会话作者正文重算静态投影并复用原快照的模型、材质和块资源。
其它 Scene 编辑仍由 `prepare_scene_edit` 的耐久路径处理，不能用局部重投影
冒充新模型/材质资源图的加载。
`import_self_contained_glb` 为无外部依赖 GLB 提供有预算、独立来源身份、暂存清理和原子发布流程。
`import_gltf_source` 通过 Host 的有界 `SourceResolver` 接入 glTF/GLB 来源包，复用同一原子发布与取消路径。
`import_gltf_source_into` 接受经项目会话验证的目标 `ProjectEntryRef`，在指定文件夹下建立独立的 `import-<id>` 来源目录，并把 Model、Material、Texture、Prefab 和来源记录放入其中；原入口继续使用项目根目录。
Cell Editor 使用 `import_gltf_source_auto_into`：来源声明节点动画时选用已有的动画导入配置，将 TRS 片段与静态资源一同发布；未声明动画时保留静态配置。来源预检不放宽导入器的格式和预算校验，morph 动画仍明确拒绝。
`prepare_gltf_source_auto_into` 复用该入口的同一来源预检、静态/动画探测、目录前缀和预算，
返回只含 `ProjectPreparedCommand`、唯一 Prefab ID 与暂存清理所有权的 `PreparedGltfImport`，
不会发布资产或推进作者历史。Host 用 `into_parts` 把命令交给既有审阅/应用注册表，并保留
`GltfImportCleanup`；标准配置的输出预留为 128 MiB，来源读取仍经有界 `SourceResolver`。
TTL 或明确取消通过 `cleanup.cancel(port)` 清理相同 ImportRun；Applied 结果只释放句柄，
未知应用结果保留句柄并按既有 Project 回执恢复，不能清理后盲目重试。直接导入入口同样
不把 provider/transport 错误当作未发布证明；只有明确非 Applied 结果自动清理。

这两者由正式 Cell Editor 与独立 Scene Workbench 组合，文件对话框和视口仍属于应用。
材质资源编辑 Action 尚未提供。
基础作者编辑支持有预算的不可变子树片段、同项目跨 Scene 粘贴、完整子树副本和原子批量删除；
组件、Prefab 实例与稳定材质绑定一并保留，新 Entity/Component/Instance 身份和片段内部实体引用
统一重映射。选择集合由应用视图持有，所有批量作者修改仍是一条正式 Project Command。
Scene/Prefab Adapter 已接入[稳定材质绑定 v2](../../three_d/docs/material-bindings-v2.md)的关系校验、
引用/Diff、复制与显式迁移；新绑定要求项目 epoch 5；快照解析三层继承并加载精确覆盖 Material，正式 Action 维护单目标历史。
调用约束和取消/预算边界见[场景编辑与自包含 GLB 接入](docs/scene-editing.md)。
独立 `PrefabProjectAdapter` 支持[单根 Prefab Definition](../../docs/architecture/prefab-definition.md)，
与 Scene 共享实体/组件操作内核，格式、语义路径和领域注册独立。

加载/操作验证父子双向关系、根归属、ID 与 map key、组件唯一所有权及唯一 Transform。
Action 引用绑定当前文档及完整组件 owner 路径。语义投影保留根/兄弟顺序和完整作者组件记录，
材质、动画与任意自定义属性名的变化均可观察。
Renderer/Animator/Gaussian 的资源替换沿现有 `asset_reference_set`，目标节点的动态 affordance
提供 `asset_slot` 合法值；同节点只读 `scene.asset_slots`（Prefab 为 `prefab.asset_slots`）提供
实际槽名、预期资源种类、当前资产列表、完整组件 owner 引用与替换模式。调用方直接使用查询
返回值，不推测索引或分隔符。现有 material/clip 操作会把整个列表替为一个资产；它不表示单项
索引替换，静态 schema 和查询均明确这一语义。


本 crate 不依赖 `render`、`wgpu`、`winit` 或运行时 ECS。渲染场景、GPU Handle、空间索引、选择与
Gizmo 都是可重建投影，不进入持久文档或 Undo。

```bash
cargo test --locked -p scene_editor
cargo check --locked -p scene_editor --target wasm32-unknown-unknown
```

架构见[轻量 Scene、Prefab 与 3D 资源文档系统](../../docs/architecture/scene-document-system.md)。
当前层级组织、组件支持范围和正式应用代码入口见
[3D 场景层级、组件与代码导读](../../docs/architecture/scene-hierarchy-and-components.md)。

授权查询和审阅后应用使用[项目领域发现端口](../../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。

`EffectAdapter` 以 `Custom("cell.effect")` 接入严格特效描述与依赖校验。
`effect_import_candidate` 把候选的资源别名映射到同次导入的 Candidate 或已有项目资源；
正式候选图一次发布贴图和特效。`effect.replace_document` 支持完整作者替换、语义 Diff 与历史，
原始来源路径和运行脚本不会进入播放器。
`AssetResourceSnapshot` 可直接加载精确 Effect 版本与纹理/静态代理依赖。
`SceneResourceSnapshot::effect_instances` 展开独立实例身份；
`resolve_animator_renderer` 校验 Animator 的子树唯一渲染器和动画节点归属，不按第一个 Model 猜测。

Scene/Prefab v4 的 typed `EffectComponent` 通过 `SceneEditRequest::AddEffect/SetEffect` 或相应
领域 Action 编辑。`SceneProjectAdapter::new_effects` / `PrefabProjectAdapter::new_effects` 注册
迁移能力，仍不会自动升级作者文档；显式 `ProjectCommand::MigrateDomains` 建立 epoch 7 屏障、
保留身份和历史备份后才能保存特效绑定。复制重新映射实体、组件与 Prefab 实例路径，无法保持
精确 revision 的资源复制明确拒绝。格式和预算见[特效规格](../../docs/architecture/courseware-effect-format-v1.md)。

可移植资源包通过 `ProjectDomainAdapter::prepare_package_document` 接入上述领域：
Scene/Prefab 重新分配作者实体、组件和实例身份，3D 描述保留资源内部的模型节点、材质槽与
动画目标 ID；资源引用统一改为导入事务分配的新资源身份，精确引用同时绑定新 revision，
浮动引用仍保持浮动。ImportRecord 的来源块保持原样，来源映射与报告中的 baseline 一同重映射。
此入口校验各领域描述和附属块清单，普通复制仍不会猜测精确 revision 的对应关系。
ImportRecord 通过领域伴随资源声明参与打包闭包，因此单独导出 Model 也保留同来源动画和
精确 baseline 关联；普通 Scene 不声明此关系，使用该模型的场景不会被反向拉入资源包。

[共享 CPU 资源](docs/shared-cpu-resources.md)说明有界共享读取、验证后的解码结果、single-flight取消与保活计费。

## 内嵌行为与正式命令

`SceneProjectAdapter::new_behavior` / `PrefabProjectAdapter::new_behavior` 显式创建 schema 6
文档并注册到 Project epoch 9（basic schema 6 正文最低 8）；旧构造器保留原新建与迁移目标。已存在文档须通过正式
`MigrateDomains` 的保存基线/WorkingCopy 双镜像、备份与历史屏障升级，不在编辑中顺带迁移。

宿主委托 blueprint_editor 的共享行为 reducer、发现与图编辑，仍以所属 Scene/Prefab 的
`ApplySemanticAction` 提交一个完整正文和完整正反 Diff。Transform、材质、特效、Gaussian
等原有修改保留同一行为字段；删除行为绑定的实体或组件拒绝，须先显式解绑。

schema 6 的 `behavior.owner` 快照发布 `behavior.host_events`：Scene 为
`scene.ready` / `scene.closed`，Prefab 为 `prefab.ready` / `prefab.closed`，参数为空，
均不接受 local target。`behavior.local_target_events` 为空；实体/组件可作稳定局部绑定，
尚不宣称有 Animator 或组件事件。目录、参数 allowed 值和提交校验来自同一 Host 声明。
这些是作者能力，运行事件接入仍属于后续 RunSession/Scene Host 阶段。

整资源复制采用 Project 的完整资产/精确 revision map，同时重映射 Definition、图、节点、
Pin、变量、接口、绑定、Handler 和宿主实体/组件。绑定资源并入 `referenced_assets`，包导入
重映射其资源与精确版本。普通复制可保留同一资产的多历史 pin；资源包仍沿既有规则拒绝
非 current pin，不能以新复制接口声称包历史格式已经扩展。

子树复制/片段不能携带 Owner 行为：选择包含任一行为绑定目标时明确拒绝；未绑定子树保持
既有复制规则，Owner 行为继续只属于原资源。需要复制完整行为时使用整资源复制命令。

M3 新程序特征使 Scene/Prefab 正文的 required_behavior_epoch 为 9；基本内嵌行为
仍为 8。旧构造器与已有文档普通保存不改格式，显式迁移同步备份与历史屏障。

## 可复用行为（Scene / Prefab 7）

`reuse_authoring()` 显式注册项目 epoch 11 的迁移能力；旧 schema 6 普通保存仍写 6。
迁移把原内嵌行为移入 `attachment`，以稳定 `BehaviorSlotId` 区分宿主槽，保留定义与作者对象
身份。`Inline` 拥有定义正文，`Shared` 只保存真实蓝图库引用、DefinitionId 和宿主槽值；二者
使用严格有标签格式，旧版本不能夹带 `attachment`，新版本不能夹带旧 `behavior`。

`query_source_requirements` / `query_snapshot_with_sources` 和 `apply_action_with_sources`
通过 Project 的授权描述符读取 Library。固定版本不回退为当前版本，浮动引用读取同一候选的
已确认作者正文。共享代码的声明来源属于 Library，公开接口的运行端点仍属于 Scene/Prefab。
局部 Entity / Component / Animator 需求校验原作者对象及实际组件类型，不接受投影对象代替。

`behavior.extract_shared` 仅由 Project 的 `ExtractDomainArtifact` 原子准备/应用入口执行。
它建立真实 `cell.blueprint_library` 资源并替换当前作者的来源，保留槽、定义及绑定身份，完整
Diff 和反向 Diff 进入同一历史。原已保存的 owner 正文保持不变，当前 Shared 作者修改保持
未保存，下一次明确 SaveAll 才发布 owner 正文。没有绑定的宿主参数无法推导实际类型时明确
拒绝提取。复制使用全批次资产/版本身份图；缺少精确版本映射或无法证明外部名义类型来源时
明确拒绝，禁止拼接新资产 ID 和旧 revision。

来源选择 `behavior.source_set` 可同时接收完整 Library BindingRef / VariableRef 行与真实
宿主目标/资源/初值，一次候选满足所有必需参数后才提交。不同代码来源要求显式 `rebind`，
分配新 SlotId 并使用显式参数和 Library 默认值；相同代码来源保留槽身份。局部类别通过
`SceneBehaviorHost::local_object_kind` 核验实际文档，不能信任客户端声称的 Entity/Animator。
复制与包导入的 source-aware 端口消费原图授权描述符，Shared 内的导入类型字面量按真实
声明资源的目标 namespace 重映射；普通无来源证据接口保持明确拒绝。
