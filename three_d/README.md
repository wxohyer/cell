# cell_3d

`cell_3d` 拥有平台无关的三维作者数据、运行发行 DTO、确定性派生与纯校验。作者文档和资源描述
以当前完整结构为唯一基线：必填明确格式身份，资源描述与 Scene/Prefab 作者信封统一使用
`schema_version: 1`，不写入格式代际标记。缺失必填字段、错误身份或非当前版本会被拒绝；正常 codec 不隐式转换旧正文。

`SceneDocument::new` / `PrefabDocument::new` 直接创建完整当前格式。Scene 包含稳定 Entity、
Component 和 Prefab instance ID，唯一 Transform、层级、真实资源引用、稳定材质绑定、
行为 attachment、四种独立灯光、Camera、AudioSource/AudioListener、参数化 Mesh/Curve 和三种独立控制器配置。
Prefab 保留基于所属 AssetId 的原始根派生规则，内嵌 Scene 与外层同属当前作者基线。
具体作者结构见[场景层级与组件](../docs/architecture/scene-hierarchy-and-components.md)。

`camera_controller` 定义 `OrbitCameraController`、`PlanarMoveCameraController`、
`FlyCameraController`。配置严格校验有限值、范围和非零方向；同 Entity 最多一个 Camera、
一个控制器，控制器依赖同实体 Camera。删除 Camera 级联删除控制器并清空对应主引用；
Project Adapter 负责引用、权限、Diff 和原子事务。配置没有第二份 eye/rotation、输入轴、
速度或惯性状态。运行导航由共享 Player 的临时运行状态和宿主输入适配实现；
纯配置编解码不代表 Native/Web 操作已验收。字段与边界见[控制器配置](docs/camera-controllers.md)。

持久修改由 [`scene_editor`](../editor/scene/README.md) 的 Project Adapter 经权限、Revision、
事务与恢复边界执行；本 crate 不提供第二个项目写入入口。领域错误不依赖 ProjectSession、
编辑器、EUI、窗口、GPU 或具体来源 SDK。直接 Cell 依赖为 `cell_id`、`db`（AssetId）、
`blueprint_definition`（纯行为 attachment）、`cell_ui`（稳定 UI 节点身份）与 `math`（f64 几何/仿射）。

## 作者与派生

[稳定材质绑定](docs/material-bindings.md)保留完整 Model/slot 和 Definition target 身份。
没有绑定表示继承；存在且 `material: None` 表示显式无材质。Skinned renderer 使用 Model
默认材质，不拥有已废弃的位置材质列表。Scene 的可空 main_camera 仅保存 Camera Component ID。
Camera 提供完整光学参数，姿态由所属 Transform 提供；后备预演视角不属于作者文档。

行为只存储 `SceneBehaviorAttachment`，支持 Inline/Shared。定义预算、声明关系、本地实体/
组件归属、外部精确版本与权限由纯校验及 Project Adapter 分别验证；运行不读取 Widget。

`parametric` 保存生成器算法版本及八类 Mesh 组件：Plane、Cube、Circle 圆面、UV Sphere、
Cylinder、Cone、Torus、Grid。可空真实材质和阴影设置属于稳定 surface；不创建隐藏 Model。
Bézier / NURBS 分别提供互斥 Circle/Free 作者模式和稳定 `CurvePointId`。复制需重映射点身份
及 NURBS 首尾别名。显式 `make_editable` 保留采样、输出和表面；闭合、次数与手柄模式由共享
纯求解器决定。曲线支持世界 Line 与 Tube；资源预算、退化和取消在生成器中校验。
派生结果共享不可变 Arc；几何指纹排除 TRS、材质和持久点身份，缓存可从作者正文重建。
[参数规格](../design/products/cell-scene-parametric-modeling/parameter-spec.md)描述参数及输出。
`validate_metadata` 只证明作者字段和预算，投影及发布还需精确生成几何证明。

实体可选 `section_plane` 保存局部半空间剖切；缺省继承，显式关闭停止继承。
完整平面包含 enabled、单位 normal、有限 offset 与 keep_side，提供时每字段必填。
作用范围为实体子树与展开的 Prefab 网格；无新身份或迁移格式。
投影保留平面所属实体并逆转置到世界坐标，机械 Model 节点动画不移动外层剖面。
详见[场景剖切合同](docs/scene-section-plane.md)。

`projection` 展开只读 Scene/Prefab、稳定实例身份、共享 Primitive 引用、灯光与 f64 世界边界。
`project_static_model` 独立投影精确 Model 版本，不分配 Scene 持久 ID。`project_runtime_scene`
应用完整 ProjectedEntityId 的临时 Transform/Active overrides，再执行同一投影；空覆盖等于
静态结果，非法候选拒绝，作者 Scene/Prefab 不被重写。Run/Owner 资格属于调用方。
契约见[静态快照](../editor/scene/docs/static-scene-snapshot.md)。
`PreparedRuntimeProjection` 私有持有准确的不可变 Scene 和浅共享资源描述，固定投影预算；
构造时验证作者 metadata、Prefab 与派生几何，每次运行仅重算临时覆盖后的投影。
Model 静态层级在实际遍历时惰性准备，只有整次投影成功且未取消才进入有界缓存；
缓存命中仍检查本次累计 Model、展开、世界矩阵和材质绑定预算。它不按资源 ID 跨来源复用，
不证明权限；来源或资源描述换代须建立新的准备对象。原 `project_runtime_scene` 保留完整即时校验。

`project_static_model_from_asset`借用不可变Model描述，复用同一校验与层级计算，
不为调用投影深复制完整描述；调用方仍保留真实owner和版本资格。
`project_static_model_and_lights_from_asset`在同一次层级准备中返回几何与声明灯光，
灯光保留原Model/node/light身份与f64世界变换，无合成Scene组件或新作者格式。
独立灯光表的分配由调用方计入准备预算；大坐标进入GPU前须先以f64减明确原点。

`display` 提供 GPU 无关的临时显示请求。`picking` 提供射线、AABB 和三角形最近命中，
见[拾取](docs/picking.md)。`gaussian` 保存各向异性高斯与球谐颜色的纯数据和预算，来源
见[模型预览器](../frontend/asset_preview/README.md#模型预览光追)。`gaussian_decode` 拥有唯一有界 PLY/SPLAT/KSplat
来源 decoder 与容量预检，工具与发布运行资源读取共享该实现，不引入文件或 Project IO。
这些模块不拥有作品写入或运行时钟。

`ui_surface` 保存 UI 资源及可选容器的稳定身份、实例模式、逻辑尺寸、世界宽度和分辨率档位。
Scene／Prefab 投影保留活跃组件及其完整实例身份、世界变换和继承剖切。平面和圆弧共用
同一份三角位置及左上起点 UV；射线和 UV 反投影使用这些三角形。模型材质模式改用实体已有的
网格与 UV，运行时将 UI 纹理绑定到底色、自发光或两者，不写入材质资产。见[空间 UI 表面](docs/ui-surfaces.md)。

`render_recipe` 提供当前渲染请求的纯参数DTO、临时工作室灯光与展示构件、8灯组／8展示预设和有界几何生成。
它还提供独立 `RenderRecipeAsset` 作者 envelope 与稳定 Model/环境 AssetRef，settings 复用五组已有参数，
不保存 prepared material index；它不拥有项目写入、资源 locator 或会话。见[展示与作者配方](docs/render-recipes.md)。

## 资源与运行

`asset` 定义 Model/Material/Texture/Animation/Effect 的当前唯一资源描述。Model 包含
lighting、Spot、skinning 和 typed streams 的完整能力；能力不同不再选择不同文件版本。
真实 `PunctualLight` 继续服务 Model/glTF。可选 lighting 可缺省，但显式 null 被拒绝；
其他当前可空字段保持既定语义。原始 Blob 不套 JSON 信封，由描述验证布局、摘要和预算。
正式字段和预算见[资源格式](docs/asset-format-v1.md)。
`PbrClearcoat` 提供清漆权重、粗糙度、IOR 与线性 RGB 染色的 f64 作者参数；
关闭时保留已设置值，默认块省略。活动权重由 Trace 与 Raster 按各自支持范围验证；
字段、完整定义与导入边界见[清漆作者合同](../editor/scene/docs/material-clearcoat-authoring.md)。
`PbrAnisotropy` 保存 [0,1] 强度和 [-π,π] 弧度旋转，均为有限 f64；全默认省略，关闭时
保留非默认方向。首版活动渲染限于无贴图的受控纯金属组合，作者可保存范围与渲染准入
见[各向异性作者合同](../editor/scene/docs/material-anisotropy-authoring.md)。

`PbrTransmission` 保存薄片/实体 profile 与权重，`PbrVolume` 保存世界距离处的透过色。
实体玻璃的粗糙度和 IOR 复用基础材质；有限渲染准入不改变可保存作者值。
见[透射与体积作者合同](../editor/scene/docs/material-transmission-authoring.md)及
[实体玻璃能力](../render/docs/solid-glass.md)。

`PbrSheen` 保存布料微纤维光泽权重、粗糙度和线性染色；完整作者与来源边界见
[布料光泽作者合同](../editor/scene/docs/material-sheen-authoring.md)。
`PbrSubsurface` 提供次表面权重、RGB 平均自由程、尺度和方向性；默认块省略，关闭保留参数。
作者与命令规则见[次表面作者合同](../editor/scene/docs/material-subsurface-authoring.md)。
Texture 同时有显式 RGBA8 与线性 RGBA16F 格式。浮点像素按8字节完整pixel分块，
little-endian half通道拒绝NaN／Infinity；与RGBA8共享同一Blob、typed验证与sealed mip证明。
中性signed存储不自动授权所有渲染角色，具体消费者须明确验证或拒绝；正式环境引用仍在后续接入。

`decode_primitive` / `decode_mip(s)` 在输出预算内校验元数据、Blob 长度/摘要及 typed 内容。
`VerifiedPrimitive` / `VerifiedTextureMips` 只能由规范 decoder 构造不可变证明；不能从数组
伪造。`validated()` 创建只读借用，并索引每个 Blob role 的全部使用方，逐块验证不跳过
重复的 typed 用途。借用不能跨作者修改持久复用。块读取和权限由调用方提供。
`LocalId::heap_capacity_bytes`与`VerifiedTextureMips::direct_layout_bytes`只报告临时布局，
供Host分别统计直接分配与共享mip子件；不改变身份、证明、序列化或作者协议。

`PrefabImportDraft` 用真实绑定生成当前 Prefab；`ResourceImportDraft` 固定输出当前完整描述。
`provenance` 定义 SourceMap/ImportReport；`import_record` 定义留存来源与固定 baseline，
见[来源记录](docs/import-record-v1.md)。第三方解析在 [cell_3d_tools](../three_d_tools/README.md)。

`animation` / `skinning` 保存节点 TRS 片段和骨骼 palette。`effects` 提供严格资源、解析粒子
与路径/弹道、UV/flipbook 表面，见[Effect Schema](docs/effect-format-v1.schema.json)。
有限的[解析气体体积](docs/procedural-gas-volume.md)复用同一 Effect 时钟、锚点、资源与预算；
几何、相位曲线和表现参数属于项目，生产内核不包含具体课件的阶段或模型身份。
[EffectAsset](src/effects/mod.rs) 的 `systems` 可以同时包含多个 [ParticleSystem、FireSimulation 和 FluidSystem](src/effects/systems.rs)。
资源槽、路径、锚点、时钟和种子归特效容器所有。系统和对象的新增使用 `cell_id` 的 `system-generator` 生成身份，复制系统会重新分配粒子发射器 ID。
来源为项目 Model 的资源槽可选填 `preview_animation`，引用工作台预览用的精确 Animation 版本。
未选择时省略该字段。项目适配器维护引用与复制映射，运行描述移除该字段，Scene 动画仍由 Animator 驱动。
每个特效最多有 16 个声音对象。`sounds` 中每项含稳定的 `id`、名称、声音资源 `clip`、音量（0 到 1）和循环初值。顶层可选的 `preview_audio` 与 `audio_volume`、`audio_looping` 仅描述保留 ID `audio` 的初始槽（默认音量 1、不循环），同样计入上限。不同声音对象可共用一个项目声音资源；改名、排序不会改变蓝图绑定。蓝图通过所属特效和本地 ID 引用声音对象，资源绑定不触发播放。作者引用跟随项目声音资源，复制时重映射资源，发布时将每个声音固定到 Saved 闭包中的确切修订。
[烟火定义](src/effects/fire_system.rs) 独立保存模拟、渲染参数和有序对象。每个系统最多 32 个对象和 262,144 个体素。

同一烟火系统中，碰撞体选择相同的发射器共用体素场。模拟器的动态参数由蓝图 Timeline 的事件与曲线驱动，颜色轨可直连火焰颜色与烟雾颜色节点。
[工作台](../frontend/asset_preview/README.md) 负责将定义投影到 `cell_fire`，求解器和 GPU 资源不进入作品文档。
[浅水定义](src/effects/fluid_system.rs) 记录初始水位、注排水、挡板、扰动和预热等参数，示例见[水面波纹](src/effects/fixtures/shallow-water.fx)。
烟火和浅水系统通过 `anchor` 引用共享锚点。EffectProgram 在同一次求值中输出粒子、表面、解析气体层、烟火和浅水的冻结参数。
粒子与烟火共用[物理场采样协议](docs/effect-fields.md)，其中包含坐标、固定步、反馈和 FluidSystem 网格样例。
Scene 和 Prefab 复用 EffectComponent。GPU 稀疏场由视图持有，详见[场景运行与呈现](../player/docs/scene-runtime.md)。
营火的起始参数见[营火 Effect 样本](src/effects/fixtures/campfire.fx)。
`runtime::PlaybackGroup` 提供 120Hz 采样、暂停、逐帧、有界 Seek；`AnimatorPlayback` 根据显式
elapsed 积分，暂停/非负 speed/Seek 的运行状态均不序列化。GPU 和项目写入属于上层。

## 验证

```bash
cargo test --locked -p cell_3d -p cell_3d_tools -p scene_editor
cargo check --locked -p cell_3d -p cell_3d_tools -p scene_editor --target wasm32-unknown-unknown
```

当前 fixture 检查新基线身份、严格拒旧、字节布局、稳定 ID、光学/控制器/几何与引用规则。
项目权限、复制、Undo/Redo、事务恢复和保存重开由 scene_editor / Project 集成验证；编译和
纯字段 roundtrip 不代表三维运行画面或 GUI 输入已验收。

## 声音配置

`audio` 保存纯作者参数：AudioSource 使用真实声音 AssetId 和可选精确 revision；
2D/3D、自动播放、循环、音量、音高、内外半径、距离曲线、四个混音分组、
voices 上限/溢出策略与淡入淡出均有有限值和范围校验。姿态只来自实体 Transform。
同实体最多一个 AudioListener；Scene 的 `main_audio_listener` 只存 Listener Component ID，
Prefab 不可拥有主监听器。删除组件/实体清除主引用，复制与资源包重映射完整身份。
设备、解码 PCM、播放游标和句柄不写入文档。

所有三维格式统一以当前完整结构的 schema 1 为起点，不保留旧版文档迁移或兼容读取入口。
版本登记与当前结构合同见[格式基线](../docs/architecture/format-baseline.md)。

## 发布运行描述

`runtime::scene_data` 提供 `cell.scene_runtime` / `cell.prefab_runtime` v1 的
`SceneRuntimeData` / `PrefabRuntimeData`。这是独立发行描述，显式保留实体、组件、层级、
主相机、监听器与全部领域参数；作者 `attachment.source` 中的蓝图正文不进入 DTO，
`RuntimeBehaviorLink` 仅保存 slot/definition，供发布 envelope 的已编译 Program 与
BindingPlan 交叉核验。`to_scene` / `to_prefab` 重用既有领域校验和投影数据，不构造编辑 Session。

AssetId 型浮动引用通过 DTO 的 `current_versions` 固定；`dependencies` 保留当前与历史 pin
的完整直接引用和领域种类。解码重算直接依赖并比较，拒绝缺失、额外、重复或冲突条目，不回退到
当前作者 Catalog。跨资源的精确传递闭包与 Prefab 版本选择由
`cell_resources::scene_release` 统一组装，复用本 crate 的领域 codec 与投影算法。`document::resource_refs` 是 Project 发现与发布共用的唯一纯引用扫描。
`AssetDocument::freeze_runtime_references` 通过既有 `bind` 操作固定静态资产的浮动引用，
保留已有历史 pin，原作者文档保持不变。

Scene/Prefab 和 Effect JSON 共用有界流式预检：在 DTO 构造前限制字节、深度、值数、总文字、
单字符串、对象与数组条目，并拒绝所有层级的重复（含转义同名）JSON key。CPU/GPU 资源预算、
精确来源授权与发行平台能力仍由上层资源准备及 Player 准入门执行，JSON 校验不授予权限。

发行 DTO、纯投影、Gaussian decoder 与资源引用扫描均已由共享资源准备和 Player 使用；
本 crate 不拥有项目授权、作者历史、运行窗口或 GPU 设备。当前源码接入不等于完整 P4
平台验收：Native/Web 实际运行、独立可执行文件分发和启动/体积/性能结果按
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)分别核验。

## 特效运行时覆写

发射速率改变后，出生记录按实际寿命和时间倍率筛选。清除覆写会立即释放蓝图接管状态，已出生的粒子保留出生历史。烟火发射器的正燃料速率或燃料脉冲会在求值副本中启用所在模拟的燃料求解。脉冲持续 18 tick（0.15 秒），结束后恢复基础供给。所有正燃料覆写结束后，燃料开关回到资产值。运行时控制不改写作者资产。
