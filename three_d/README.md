# cell_3d

`cell_3d` 拥有平台无关的三维作者数据与纯校验。当前已从 `scene_editor` 提取
`document`：Scene/Prefab、Entity/Component/Instance 稳定 ID、层级、Transform、组件和资产引用。
层级组织示例、重要组件与源码入口见[3D 场景层级、组件与代码导读](../docs/architecture/scene-hierarchy-and-components.md)。
已有 Scene/Prefab v1 的 JSON、ID 前缀和 Prefab 根派生规则保持不变。
显式采用的[稳定材质绑定 v2](docs/material-bindings-v2.md)提供完整目标身份、纯校验与无损迁移；
默认仍为 v1，持久升级由 Project epoch 5 屏障保护，静态投影解析稳定绑定，正式编辑入口由 scene_editor / Cell Editor 提供。
显式选择 v9 的 Scene/Prefab 作者 Adapter 启用参数化 Mesh/Curve；v8 正文提供：Point、Directional/Sun、Spot、Area
分别为独立组件，Camera 含完整光学参数与可空的 Scene 主相机组件身份。纯校验检查颜色、
强度、角度、范围、相机裁剪、正交高度、面积尺寸、唯一 Transform 和主相机归属。
`SceneDocument::new` 仍供显式旧格式工具与测试使用；普通打开不会替旧正文改格式。
v8 格式由 Project Head epoch 15 保护，v9 由 epoch 16 保护。含 Spot 的 Model 使用 v4，v2/v3 不能声明
这一能力；glTF 导入与 Spot GPU 照明共用同一类型化参数。
`PrefabImportDraft` 只在候选图中以真实 Model binding 生成规范 Prefab，不持久化导入局部 key。

持久修改继续由 [`scene_editor`](../editor/scene/README.md) 的 Project Adapter 经权限、
Revision、事务与恢复边界执行；本 crate 不提供第二个项目写入入口。
`PrefabDocumentError`、`SceneDocumentError` 是纯领域错误，项目错误映射由 Adapter 拥有。

直接 Cell 依赖为 `cell_id`、`db`（复用现有 AssetId）与 `math`（f64 仿射变换）。
本 crate 不依赖 ProjectSession、编辑器、UI、窗口、GPU 或具体来源格式 SDK。

`display` 提供 GPU 无关的临时显示请求与视觉资源需求，不含运行时钟或作品写入。

`gaussian` 提供静态各向异性高斯与球谐颜色的纯数据、有限值/预算校验和包围盒；
来源与渲染合同见[模型预览器](../docs/development/model-previewer.md)。它不读取 PLY 或创建作者 Scene。

`asset` 提供 Model/Material/Texture 的静态 v1 描述、typed Blob 与纯校验，
`ModelAsset::decode_primitive` / `TextureAsset::decode_mip` / `TextureAsset::decode_mips`
在输出预算内检查元数据、Blob 长度/摘要和现有内容不变量，再按小端顺序解码。
`decode_mip` 在读取前验证指定级别及其完整 RGBA8 输出预算，只请求该 mip 引用的块；
`decode_mips` 的预算覆盖所有级别。块仍由调用方提供，本 crate 不读取来源文件或 Project，
也不直接将任意字节转成 GPU 顶点。
`VerifiedPrimitive` / `VerifiedTextureMips` 由规范decoder构造不可变结果并携带内容/布局指纹，供宿主共享和renderer核对；不能从任意数组直接构造。
批量读取可使用 `AssetDocument::validated()` / `ModelAsset::validated()` 返回的不可变借用：
完整元数据在借用建立时验证一次，后续逐块校验与逐 Primitive 解码仍检查预算、长度、摘要和所有
typed 内容约束。借用期间不能修改描述符，不持久化或跨作者修改复用“已验证”标记。
借用同时索引每个 Blob 角色的全部 Primitive 使用方，避免逐块扫描整个模型；共享角色在不同
Primitive、stream 和 chunk 中的所有 typed 用途继续验证。
`provenance` 提供 SourceMap/ImportReport 和有界记录编解码。正式字段、坐标、字节布局
和预算见[静态资源格式 v1](docs/asset-format-v1.md)。

`import_record` 提供 [来源记录 v1](docs/import-record-v1.md) 及候选绑定解析。
`projection` 提供只读静态 Scene/Prefab 展开、稳定实例身份、共享 Primitive 引用与 f64 世界边界；
契约与限制见[静态场景快照](../editor/scene/docs/static-scene-snapshot.md)。
`project_static_model` 从已授权的精确 Model 版本生成独立 `ModelProjection`，复用节点变换、
默认材质槽和 rest-pose skin palette，返回包围盒与具名 Primitive draw。身份只包含 Model 版本与
node/primitive LocalId，不生成 Scene Entity/Component 或持久 ID，也不读取资源或求值动画。
该投影与单 mip 解码供[图片、材质和模型缩略图](../docs/development/image-resource-browser-plan.md)
使用；来源授权属于 scene_editor/Project，显示映射及 GPU 合成属于应用/render，
见[RGBA 图片合同](../render/docs/raster-images.md)。
`picking` 提供屏幕射线、AABB 粗筛、三角形求交和最近命中结果；实现和后续 BVH 路线见[三维场景拾取](docs/picking.md)。
`animation` 提供节点 TRS 片段与播放采样，`skin` 提供蒙皮数据与骨骼 palette；
来源转换由 [cell_3d_tools](../three_d_tools/README.md) 实现，GPU 绘制属于 render。
`effects` 提供严格 Effect v1 资源、稳定随机数、解析路径/弹道粒子及 UV/flipbook 表面；
`runtime::PlaybackGroup` 提供 120Hz 时间采样、暂停、前后逐帧和有界 Seek，GPU 与项目写入仍由上层负责。
机器可读规格见 [Effect JSON Schema](docs/effect-format-v1.schema.json)。
体积/流体、GPU 模拟、碰撞和粒子图编辑器不在此实现范围。设计与实际进度分别见
[三维资源设计](../docs/architecture/three-d-asset-system.md)和
[实施记录](../docs/development/three-d-implementation-progress.md)。

## 验证

```bash
cargo test --locked -p cell_3d -p scene_editor
cargo check --locked -p cell_3d -p scene_editor --target wasm32-unknown-unknown
```

固定 v1 fixture 检查字节、身份、重开及纯错误分类；项目权限、复制、引用、Undo/Redo 与
保存重开继续由 scene_editor 的项目会话集成回归覆盖。编译不代表三维渲染或 GUI 已验收。

## 资源内嵌行为格式 v6

Scene/Prefab v6 提供 `behavior: Option<SceneEmbeddedBehavior>`。它保存纯
`blueprint_definition::EmbeddedBehavior` 和宿主类型化资源、实体/组件绑定，不保存 Editor、
运行实例或第二份资产身份。Prefab 仅在内部 Scene 结构保存这一个字段，由外层 Prefab
作为行为 Owner。无行为时省略字段，旧格式 JSON 不被普通打开或保存自动升级。

`migrate_behavior` 沿既有材质、运行、特效和 Gaussian 升级链显式到 v6，保留原层级与
持久身份；Project epoch 8 保护持久发布和旧 writer。新格式严格拒绝未知顶层字段，
`validate` 检查定义预算、声明关系以及本地实体/组件所属关系。
资源存在性、精确版本、权限与宿主事件能力由 scene_editor / Project 继续验证。

## Runtime overlays

`project_runtime_scene` applies validated local Transform/Active overrides keyed
by complete `ProjectedEntityId`, then runs the same hierarchy/draw/Gaussian/light/
bounds pipeline as `project_static_scene`. Empty overrides preserve the static
projection exactly. Unknown IDs and invalid candidates return an error; neither
the author Scene nor Prefab definitions are rewritten. Parent inactivity wins
for every descendant, while a local override can enable originally inactive
entities. Outer Run/Owner identity qualification belongs to the caller.

`runtime::AnimatorPlayback` integrates one instance's phase from explicit elapsed
seconds. Pause retains phase, finite nonnegative speed changes only future time,
and zero speed is legal. Seek rejects values outside `[0,D]`, samples D exactly,
and the next positive looping advance wraps. Play/Stop reset cycle count; changing
loop mode retains phase. These runtime values are never serialized as author data.

## 参数化 Mesh 与 Curve v9

`parametric` 保存显式生成器版本及八类独立 Mesh 组件：Plane、Cube、Circle 圆面、UV Sphere、
Cylinder、Cone、Torus、Grid。公共 `ParametricMesh` 在命令、Inspector 和生成器之间表达完整候选，
`SceneComponentKind` 保留每类独立组件。一个稳定 `surface` 保存可空的材质引用及阴影设置；
没有隐藏 Model 资产或派生顶点持久 ID。生成器以 Y-up 米制、CCW 三角形和 UV 接缝构造完整
法线/切线，检查分配预算及转换成 f32 后的有限值和退化三角形。

`ParametricCurve` 的 Bézier / NURBS 两个家族分别拥有互斥的 Circle / Free 作者模式。
Free 使用稳定 `CurvePointId`，控制点复制必须重映射身份及 NURBS 首尾引用。Bézier 圆是四段
三次近似；NURBS 圆是四段有理二次精确圆，折线采样仍有误差。显式 `make_editable` 保留
输出、采样和表面；NURBS 闭合首尾引用同一点，解除闭合分配新末端身份。手柄模式、次数及
闭合求解器由领域共享，GUI 历史不决定无窗口命令结果。

曲线输出为正常深度的世界空间 Line，或最小扭转标架生成的 Tube；Line 的像素宽度/线性颜色
属于正式输出，编辑控制笼另属前端。Tube 检查重复采样、反向折返和零切线并返回明确诊断。
派生结果 `GeneratedMesh` / `GeneratedLine` 只能由验证生成器创建，Mesh 与 renderer 验证结果共享不可变 Arc 流；其几何指纹排除 Transform、
材质/阴影与持久点身份，缓存可清除并从作者正文重建。生成器提供每个大循环的协作取消检查；Host 负责异步调度和 Web 分片。

`SceneDocument::new_parametric` / `PrefabDocument::new_parametric` 显式创建 v9。
旧格式不自动迁移；`migrate_parametric` 要求已完成 v8 灯光单位转换。文档完整纯校验执行组件及
场景派生预算，并拒绝跨组件重复点身份；`validate_metadata` 只证明作者字段及分配预算，
投影必须另外取得精确派生几何证明，不能用 metadata 校验冒充渲染或发布校验。Project Command、epoch 屏障、完整 Diff 和保存
仍由 scene_editor / ProjectSession 执行。具体范围见
[参数规格](../design/products/cell-scene-parametric-modeling/parameter-spec.md)。
