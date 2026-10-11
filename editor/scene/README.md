# scene_editor

`scene_editor` 拥有 Scene/Prefab 的项目 Adapter、语义发现、Command 和资源读取。
`SceneProjectAdapter::new()` 与 `PrefabProjectAdapter::new()` 使用当前完整格式：
必填 `format_generation = cell-baseline-1`、独立 `schema_id`、`schema_version = 1`。
不存在旧格式读取、能力版本门禁、文档转换或项目领域迁移入口。
作者 JSON 使用两空格缩进；紧凑与格式化编码在相同当前合同下具有相同语义和身份。

权威文档、稳定 ID、层级、组件、Transform 和纯校验由
[`cell_3d::document`](../../three_d/README.md) 提供。本包不依赖 UI、渲染或运行 ECS。
投影、空间索引、选择、Gizmo 和 GPU Handle 都不进入持久文档或 Undo。
所有作品修改经 ProjectSession 统一 Command；连续交互先建立临时 Draft，确认后提交一次完整候选。

## 作者能力

- 完整 Material Definition 支持薄片/实体透射与体积吸收参数；基础、高光三字段与纹理操作保留完整参数块，见[作者合同](docs/material-transmission-authoring.md)。
  参数保存、严格类型与事务边界见[薄片作者合同](docs/material-transmission-authoring.md)。
  清漆标量同样通过完整定义保存，权重 0 保留其它参数；活动组合由渲染消费者验证，
  见[清漆作者合同](docs/material-clearcoat-authoring.md)。
  各向异性提供强度与弧度旋转的独立操作及完整定义入口，关闭时保留方向，
  见[各向异性作者合同](docs/material-anisotropy-authoring.md)。
  布料微纤维光泽与次表面散射通过同一完整定义入口保存，关闭时保留参数，
  见[布料光泽作者合同](docs/material-sheen-authoring.md)与[次表面作者合同](docs/material-subsurface-authoring.md)。
  可保存参数不代表渲染器支持对应散射模型。
- Entity、层级、完整局部 TRS、实体启用、组件添加/删除、Prefab 实例化、片段复制/粘贴、批量删除。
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
[纹理后端证据](../../docs/development/evidence/material-texture-author-actions/README.md)不代表纹理 GUI。
[作者合同](../../docs/architecture/material-authoring-actions.md)记录已实现操作与后续 Inspector／HDR 范围；
[无窗口项目证据](../../docs/development/evidence/material-pbr-author-actions/README.md)不代表 GUI 或画面验收。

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
`SceneSnapshotReadPort` 统一正式 Project Reader 与冻结运行 Reader；Busy 有界退避不改变冻结身份。
来源含确切领域、作者来源与授权资源来源；没有来源证明的纯 fixture 不能用作运行输入。
缓存命中仍需当前描述符授权，复用快照必须核对依赖、物理 Head 和 ProjectRevision。

`AssetResourceSnapshot` 可独立读取 Model、Material、Effect 及纹理依赖，供资源预览和缩略图使用。
`StaticGltfImport` 与正式 glTF/GLB 导入接入同一准备/暂存/发布端口；有动画时生成真实 TRS/Skin 资源，
同时建立 Prefab 和来源记录。未知发布结果保留暂存清理句柄并查询回执，不能盲目重试。
普通导入、资源包导入与复制均沿 Native/Web Storage Port 的同一作品规则执行。

`ProjectHdrTextureImport::begin` 冻结来源身份、ProjectRevision、实际目录及两个相对输出路径；
`prepare` 通过共享 ProjectBlobSink 调用规范 HDR 转换器，准备一个 Texture 与真实来源 Record。
Record 固定绑定该 Texture 的事务分配版本，原来源 SHA、顺序块与报告留存；不制造 Model、
Prefab 或 scene/0。调用方对原 ProjectPreparedCommand apply 一次，准备与取消不增加作者历史。
准备失败用新 OperationContext 清理，清理失败保留原因；未知 apply 结果保留原 job/receipt，
不得隐式取消或重放。`HdrImportTarget` 由调用方审阅，路径冲突由 Project 原规则拒绝，不静默改名。
Native/Web 与无窗口调用共享此入口；GUI、GPU 和浏览器完成状态需要各自实际验收。

## 导航与验证

- [场景编辑与自包含 GLB 接入](docs/scene-editing.md)
- [静态场景快照](docs/static-scene-snapshot.md)
- [渐进场景读取](docs/progressive-scene-loading.md)
- [共享 CPU 资源](docs/shared-cpu-resources.md)
- [轻量 Scene、Prefab 与 3D 资源架构](../../docs/architecture/scene-document-system.md)
- [输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)

```bash
cargo test --locked -p scene_editor
cargo check --locked -p scene_editor --target wasm32-unknown-unknown
```

## 声音作者入口

`SceneEditRequest` 的 Source 创建/添加/替换、Listener 添加/替换/主引用设置，
统一映射 `scene.audio_*` 语义 Command。数字交互先 Draft，确认一次事务；
未绑定 clip 的 Source 可保存，绑定后依原始 Audio 资源路径授权读取，固定版本不回退。
声音仍是 WAV/MP3/OGG 原始内容，无额外声音描述文件或 Audio Adapter。
完整配置进入语义 Diff，Undo/Redo/保存沿用 ProjectSession；解码与设备在 App/音频模块。


[布料光泽作者合同](docs/material-sheen-authoring.md)说明 Sheen 的完整 Definition、Diff、
Draft/Apply、来源转换与历史保存边界。
