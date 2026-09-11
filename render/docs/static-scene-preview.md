# 场景预览渲染：当前路径与基础颜色档案

> 源码核对基线：`main@946fbd1466c585ee43ef2fb513af465298eb2b1c`（2026-09-11 审查）。
> 本文区分渲染内核已有代码、正式编辑器接入与像素验收，不将三者视为同一完成状态。
> 当前缺陷、CI 证据与下一步见[主分支审查](../../docs/development/main-audit-2026-09-11.md)。

## 当前接入与帧流程

`ShadingSettings::default()` 使用 `BaseColor`。正式 Cell Editor 的 `ScenePreview` 创建
`StaticSceneView` 后未调用 `set_shading`，因此默认没有启用 Scene/MaterialPreview 光照。
渲染内核已有两种非默认光照模式、最多 32 个方向/点光源、GGX 风格直接光照、
法线/金属粗糙度/AO/emissive 采样、MatCap 分支和骨骼调色板代码；这些并非已完成的完整 PBR 验收。
多贴图 UV 打包、线性数据纹理色彩空间、normal/AO 参数、MatCap 坐标及皮肤实例隔离仍有已知问题。

实际编码是固定前向流程，不是可配置 Render Graph：

```text
授权 SceneResourceSnapshot / 临时动画投影
  -> StaticSceneRenderer::update（校验、资源版本缓存）
  -> StaticSceneView（相机重基、批次、透明排序）
  -> Rgba16Float + Depth32Float：天空 -> opaque/mask -> 参考网格 -> Blend
  -> Rgba8UnormSrgb：显示转换 -> Gizmo
  -> ExternalImageTarget -> EUI 合成 -> 宿主提交
```

BaseColor 也经过 HDR 中间目标，但不启用曝光乘法和 tone mapping。
非 BaseColor 模式可启用曝光与 ACES 风格拟合曲线；Gizmo 在显示转换后绘制，不参与场景曝光。
HDR 和深度目标当前为单采样；这不等于 EUI 矢量 MSAA，也不等于场景已具备 TAA。

基础入口仍为 `render::three_d::StaticSceneRenderer`；CPU 规范资源由 `cell_3d` 拥有，
应用经 `SceneRenderSource` 提供一次调用内不变的授权资源快照。接口没有文件路径、URL、
ProjectSession 或来源 SDK；`update` 不查询实时 Head。调用方必须保证同一 ResourceVersion
始终对应同一文档与字节。任意引用同时检查 AssetId 和可选 Revision pin。

## 绘制档案

本档案将线性基础色因子、顶点 RGBA 与 sRGB 基础纹理解码后的颜色相乘。
支持 UV0–3、offset + rotation × (scale × UV)、每绑定采样器、规范 mip 链，
无 mip 采样器将 LOD 限制为 0。现有准入检查只跟踪一个主贴图 UV set；
不能据此宣称所有 PBR 贴图的 UV 和独立变换都已正确校验或应用。

Unlit 使用自身颜色；BaseColor 模式下 PBR 仅预览基础色。现有 `PbrBaseColorOnly`
诊断在资源更新阶段无条件产生，并不感知视图的 shading 模式，不能作为完整能力判断。
MatCap 已被代码接受，但仍存在世界法线坐标与重复纹理调制问题；旧版“明确拒绝”的描述已失效。
程序化天空不是 IBL；本路径尚未实现阴影、环境反射或全局光照。

Opaque 忽略最终 alpha；Mask 在基础色计算后按 cutoff 丢弃，存活片元 alpha 为 1；
Blend 输出线性预乘颜色、开启深度测试而不写深度，按每视图实例中心深度从远到近绘制。
透明实例不再次按材质重排；相交三角面与穿插透明体不保证正确，尚无 OIT。
完整世界矩阵的负行列式切换正面绕序；double-sided 禁用背面剔除。

离屏目标须为同一共享 Device Arc 所有权域的 `ExternalImageTarget`，格式固定
`Rgba8UnormSrgb`。场景先在线性 HDR 中混合，再转换到显示范围；sRGB 目标负责存储编码。
目标采样结果为线性预乘颜色，符合 EUI 外部图像合成合同。UI 不额外执行场景曝光。

## 共享与视图

几何按 Model AssetId/Revision + Primitive LocalId 缓存，所有实例和视图共享顶点/索引。
基础纹理按 Texture AssetId/Revision 缓存。材质版本不变时仍重新解析本次快照的浮动
纹理引用；解析后的贴图版本改变就重建材质绑定，不能继续显示旧贴图。
命中 GPU 缓存仍要求当前快照提供该模型/纹理描述；缓存驻留不能代替当前快照中的资源身份。

`update` 先完成 CPU 校验和准入，再创建 GPU 资源，最后整体替换内部快照。
输入、缺失引用、UV、pin 和预算错误保留旧资源集；设备丢失、GPU 分配或验证错误
沿用 wgpu 错误作用域，不宣称能从 GPU OOM 自动恢复。变换更新复用几何与纹理，
不会重新读取 Blob 或重传这些资源。

`StaticSceneView` 分别拥有相机 uniform、实例 buffer、HDR 与深度目标。每次 `encode` 使用
调用方 encoder，按编码顺序复制相机和实例，再编码场景 pass；两个视图以及同一视图
在一次提交中的多次编码不会通过晚到的 queue write 覆盖先前相机。
当前 `CameraUniform` 包含 VP、eye、forward、settings 和 32 个灯光槽，共 1648 字节；
`Instance` 包含世界矩阵与法线矩阵，共 112 字节。每次编码仍上传相机和全部提交实例，
并不宣称空闲实例零上传；每帧临时上传 buffer 也不能与复用的目标 buffer 容量混为一谈。

`StaticCamera` 使用列主序矩阵、右手坐标、WebGPU 深度 0–1。f64 世界平移先减 f64
camera origin 再转 f32，保留大世界下的局部精度；不可表示的结果在编码前拒绝。
`forward` 是用于透明中心排序的单位世界向量，由相机宿主与 view/projection 保持一致。
相机输入、尺寸与变换失败不会改变已有 view 资源或 encoder 内容。

`OrbitCamera` 提供无持久状态的编辑器观察相机：以 f64 观察中心重基，支持旋转、平移、
滚轮缩放和双轴视野取景。取景保留实际场景包围球中心，因此平移后再旋转不会将仍在
视野内的原场景错误地裁到远平面外。它不读取 Widget 或修改 Scene；逻辑像素输入由应用提供。
当前取景半径和距离受 1e9 米上限约束，越界/非有限输入明确失败。
`CameraProjection` 支持透视与正交，`StandardView` 提供六个精确 Y-up 基向量，顶/底视图不会
出现 look-at 的极点退化。投影切换在焦点平面保持相同可见高度；平移使用当前 right/up，
适应边界保留方向和模式，自由旋转返回透视，非法或零旋转输入不改变模式。
`basis()` 是导航展示和后续编辑投影的共同观察依据。

## 限制与统计

### 编辑环境

`encode_with_environment` 可选绘制程序化天空与参考网格；旧 `encode` 保持无环境行为。
`StaticEnvironment` 不读作者文档，网格支持 XZ/XY/YZ 参考平面；`editor` 按观察距离和逻辑视口
选择连续层级参考，三档固定世界格距平滑交接。解析像素覆盖、逐方向屏幕密度淡出与独立坐标轴
的合同见[编辑器网格过滤](editor-grid-filtering.md)。天空不是 IBL，参考网格不是不透明地板。绘制顺序为天空、opaque/mask、深度测试但不写
深度的网格、原有排序 Blend；相交透明模型仍采用已有近似排序合同。

环境 uniform 独立于模型相机，使用 encoder 顺序上传；`StaticViewStats` 的
`environment_draw_calls` / `environment_upload_bytes` 单独计账，模型实例、三角形与资源上传计数
不包含 fullscreen 环境三角形。有限 far 内完成网格渐隐；无限远投影不直接逆投影 z=1。
相位在 CPU f64 中约减，shader 不把巨大世界原点加回局部坐标。实现与验证见
[Scene 视口实施记录](../../docs/development/scene-viewport-implementation.md)。

### 资源预算

默认 Scene 上限：20 万 draw、16,384 几何、16,384 材质、4096 纹理、256 MiB 几何、
128 MiB 纹理和一次更新累积 128 MiB 解码输出。设备实际 buffer/纹理上限同样检查。
固定内置白纹理 4 字节、材质 uniform 每项 112 字节和管线开销不计入 geometry/texture byte 字段；
材质由数量上限约束。CPU 解码输出预算不等于全部临时内存预算。

每视图默认最多 16 MiB 实例 buffer、128 MiB 深度、256 MiB HDR 和最长边 8192；
外部颜色目标另由注册表计量。实例 buffer 保留曾需容量，隐藏视图可调用 `release_targets`
释放实例/HDR/深度。按当前 112 字节实例计算，16 MiB 最多容纳 149,796 个实例，
因此 Scene 的 20 万 draw 上限不是默认视图能一次编码的承诺。
计量是当前逻辑驻留量：不含事务替换时旧/新快照重叠、解码之外的 CPU 临时结构、
编码上传 buffer、驱动 staging 与在途释放。它不是峰值 GPU/CPU 工作集上限。

Scene stats 的上传字段属于最近一次成功 update；View stats 属于最近一次成功 encode。
提交 draw/实例/三角形计数不是可见数、GPU 完成耗时或帧率保证。
历史平台验收见[实施记录](../../docs/development/three-d-implementation-progress.md)；
历史分支/提交的通过记录不自动证明当前主分支或新增 shading 模式已通过。

## 临时编辑覆盖与 Gizmo

`encode_with_editor_overlay` 在环境参数后接收 `StaticEditorOverlay`。其 `transforms`
借用 `DrawIdentity → Affine3d` 映射，只覆盖这一次编码中的既有 draw；同一有效矩阵同时用于
相机重基、镜像绕序与透明深度排序。映射不能引入新的 draw、资源或作者状态，未知身份和
无效/溢出矩阵在更改 view 或 encoder 前拒绝。下一次不带覆盖的编码直接恢复接受的资源快照，
不需要重新调用 `update`，不读取来源块，也不重传几何或纹理。调用方负责用绑定完整
Project/Scene/Revision/实体的手势草稿生成覆盖，并在取消、目标变化或失败时清除它。

`GizmoMesh` 是非索引三角形列表，`GizmoVertex.position` 使用视口左上为原点的逻辑像素，
逻辑尺寸与本次 `StaticEnvironment.logical_size` 相同；目标实际尺寸自然处理 DPR 和尺寸钳制。
`color` 是线性预乘 RGBA，要求 `0 ≤ RGB ≤ alpha ≤ 1`。每份最多 49,152 顶点
（16,384 三角形、1,179,648 字节），不完整三角形和非有限值明确拒绝。GPU 将手柄绘制在
所有模型（含 Blend）和显示转换之后，所在 pass 不附带深度目标，因而始终覆盖在前；
不产生场景实体或几何缓存条目。

每 view 复用 Gizmo 顶点容量，每次编码按 encoder 顺序复制本帧数据；同 view 在一次提交中
编码不同手柄不会相互覆盖。`release_targets` 同时释放这份容量。独立统计为
`gizmo_draw_calls`、`gizmo_triangles`、`gizmo_bytes`（驻留容量）与 `gizmo_upload_bytes`；
它们不混入模型 draw/实例统计。现有实例数据仍按每实例 112 字节在每次 encode 上传，
不能把 CPU 只修改子树外推为 GPU 只上传该子树。旧 `encode` 和 `encode_with_environment`
不绘制手柄，既有调用方保持原行为。

真实像素回归 `editor_overlay_pixels_restore_resources_and_keep_encoder_order` 与
`editor_transform_overrides_update_mirror_and_transparent_order` 位于
[`static_scene_gpu.rs`](../tests/static_scene_gpu.rs)，覆盖失败原子性、恢复、资源复用、末尾覆盖、
同视图顺序，以及镜像变换后的透明排序；测试源码同时提供 Native 和浏览器入口。
