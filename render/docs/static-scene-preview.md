# 场景预览与线性颜色合成

D2 正式入口为 `render::three_d::StaticSceneRenderer`；CPU 规范资源由 `cell_3d` 拥有，
应用经 `SceneRenderSource` 提供一次调用内不变的授权资源快照。接口没有文件路径、URL、
ProjectSession 或来源 SDK；`update` 不查询实时 Head。调用方必须保证同一 ResourceVersion
始终对应同一文档与字节。任意引用同时检查 AssetId 和可选 Revision pin。

## 绘制档案

默认 `ShadingMode::BaseColor` 将线性基础色因子、顶点 RGBA 与 sRGB 基础纹理解码后的颜色相乘。
支持 UV0–3、offset + rotation × (scale × UV)、每绑定采样器、规范 mip 链，
无 mip 采样器将 LOD 限制为 0。材质要求但几何未提供的 UV set 会明确拒绝。

`ShadingSettings` 还提供 `Scene` 与 `MaterialPreview`：前者消费快照中的光源，后者使用
预览光源；当前 shader 包含金属度/粗糙度、法线、AO、emissive 与视图空间 MatCap 路径。
Unlit 使用自身颜色；默认 BaseColor 模式下 PBR 仍只显示基础颜色。
`PbrBaseColorOnly` 是资源准备阶段保留的诊断，不能据此判断当前 view 的实际着色模式。
这些入口不代表已有完整 IBL、阴影或全部 PBR 功能；具体实现以
[`lighting.rs`](../src/three_d/lighting.rs) 和 [`static_preview.wgsl`](../src/three_d/static_preview.wgsl) 为准。

Opaque 忽略最终 alpha；Mask 在基础色计算后按 cutoff 丢弃，存活片元 alpha 为 1；
Blend 输出线性预乘颜色、开启深度测试而不写深度，按每视图实例中心深度从远到近绘制。
透明实例不再次按材质重排；相交三角面与穿插透明体不保证正确，尚无 OIT。
完整世界矩阵的负行列式切换正面绕序；double-sided 禁用背面剔除。

离屏目标须为同一共享 Device Arc 所有权域的 `ExternalImageTarget`，格式固定
`Rgba8UnormSrgb`。场景先输出到每视图单采样 `Rgba16Float` 线性预乘 HDR 目标，
再统一执行显示变换。BaseColor 不执行曝光或色调映射；其它模式应用曝光，并可启用
ACES fitted 色调映射。sRGB 目标负责存储编码，其采样结果是经过显示变换的线性预乘颜色，
符合 EUI 外部图像合成合同；UI 不额外执行场景曝光。

## 共享与视图

几何按 Model AssetId/Revision + Primitive LocalId 缓存，所有实例和视图共享顶点/索引。
基础纹理按 Texture AssetId/Revision 缓存。材质版本不变时仍重新解析本次快照的浮动
纹理引用；解析后的贴图版本改变就重建材质绑定，不能继续显示旧贴图。
命中 GPU 缓存仍要求当前快照提供该模型/纹理描述；缓存驻留不能代替当前快照中的资源身份。

`update` 先完成 CPU 校验和准入，再创建 GPU 资源，最后整体替换内部快照。
输入、缺失引用、UV、pin 和预算错误保留旧资源集；设备丢失、GPU 分配或验证错误
沿用 wgpu 错误作用域，不宣称能从 GPU OOM 自动恢复。变换更新复用几何与纹理，
不会重新读取 Blob 或重传这些资源。

`StaticSceneView` 分别拥有相机 uniform、实例 buffer 与深度目标。每次 `encode` 使用
调用方 encoder，按编码顺序复制相机和实例，再编码场景 pass；两个视图以及同一视图
在一次提交中的多次编码不会通过晚到的 queue write 覆盖先前相机。
每次编码仍传输相机/光照 uniform 与实例变换、法线等数据，并不宣称空闲实例零上传；
当前实际字节数由 `camera_upload_bytes` / `instance_upload_bytes` 记录。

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
固定内置白纹理 4 字节、材质每项 64 字节和管线开销不计入 geometry/texture byte 字段；
材质由数量上限约束。CPU 解码输出预算不等于全部临时内存预算。

每视图默认最多 16 MiB 实例 buffer、128 MiB 深度和最长边 8192；外部颜色目标另由
注册表计量。实例 buffer 保留曾需容量，隐藏视图可调用 `release_targets` 释放实例/深度。
计量是当前逻辑驻留量：不含事务替换时旧/新快照重叠、解码之外的 CPU 临时结构、
编码上传 buffer、驱动 staging 与在途释放。它不是峰值 GPU/CPU 工作集上限。

Scene stats 的上传字段属于最近一次成功 update；View stats 属于最近一次成功 encode。
提交 draw/实例/三角形计数不是可见数、GPU 完成耗时或帧率保证。
平台真实结果及当前编辑器接入状态见[实施记录](../../docs/development/three-d-implementation-progress.md)。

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
所有模型（含 Blend）之后，始终通过深度测试、不写深度，不产生场景实体或几何缓存条目。

每 view 复用 Gizmo 顶点容量，每次编码按 encoder 顺序复制本帧数据；同 view 在一次提交中
编码不同手柄不会相互覆盖。`release_targets` 同时释放这份容量。独立统计为
`gizmo_draw_calls`、`gizmo_triangles`、`gizmo_bytes`（驻留容量）与 `gizmo_upload_bytes`；
它们不混入模型 draw/实例统计。模型实例数据仍在每次 encode 上传，
不能把 CPU 只修改子树外推为 GPU 只上传该子树。旧 `encode` 和 `encode_with_environment`
不绘制手柄，既有调用方保持原行为。

真实像素回归 `editor_overlay_pixels_restore_resources_and_keep_encoder_order` 与
`editor_transform_overrides_update_mirror_and_transparent_order` 位于
[`static_scene_gpu.rs`](../tests/static_scene_gpu.rs)，覆盖失败原子性、恢复、资源复用、末尾覆盖、
同视图顺序，以及镜像变换后的透明排序；测试源码同时提供 Native 和浏览器入口。

## 悬停轮廓与选中外发光

`StaticEditorOverlay.highlights` 借用 `DrawIdentity → SceneHighlight` 映射；`Hovered` 为浅蓝细边，
`Selected` 为暖金色轮廓与柔和外发光。映射只能指向本次接受快照中的 draw，未知身份在更改 view
及 encoder 前拒绝。应用负责按 Author/Prefab 实例子树收集 draw，选中优先于悬停。

轮廓使用真实模型轮廓遮罩，不绘制包围盒或 Gizmo 角框。遮罩复用原场景顶点/索引、骨骼变形、
临时变换、UV 与 Alpha Mask cutoff，读取场景深度且不写入深度。仅可见片元进入遮罩；Blend
透明度小于 0.05 的片元跳过，其余保留当前透明排序档案的限制。后处理在曝光/色调映射之后、
Gizmo 之前合成，只修改遮罩外侧，不改物体内部材质或作者数据。

每视图两张 RGBA8 遮罩/滤波纹理，共 `width × height × 8` 字节，计入 view 的 HDR/后处理
总预算；无高亮时跳过全部额外 pass，保留同尺寸缓存以免扫过物体时反复分配，隐藏视图可经
`release_targets` 释放。尺寸不变时复用纹理。两遍分离滤波分别沿横纵轴
处理约 2 logical px 选中边、1 logical px 悬停边及 6 logical px 渐淡范围，避免逐像素二维
搜索。DPR 按实际目标/逻辑视口换算，支持 0.25–4，范围外钳制。uniform 通过 encoder 顺序
复制，同一个 view 在一次提交中多次编码不会相互覆盖。`highlight_draw_calls` 单独计量遮罩
模型 draw 与两次滤波/合成，`highlight_bytes` 记录两张纹理，不混入作者模型资源计数。

验证入口：`cargo test --locked -p render --test static_scene_gpu silhouette_hover_and_selection_follow_geometry_and_restore_native`。
覆盖真实斜边、空角、内部颜色、悬停/选中区别、遮挡、清除以及同 encoder 顺序；输出小型
GPU 像素样本 `/tmp/cell-outline-selected.png` 与 `/tmp/cell-outline-hover.png`。

## 宿主线性渲染扩展

`encode_with_linear_overlay` 接收与 `encode` 相同的 view、encoder、target、camera、clear，
随后是可选 `StaticEnvironment` 和一次 `FnOnce(&mut wgpu::RenderPass<'_>)` 回调。
Mesh/环境完成后、曝光与色调映射前，render 开启一个读取已有 HDR 颜色的 pass：
颜色格式 `Rgba16Float`，深度格式 `Depth32Float`，采样数 1，深度 attachment 只读。
旧入口不执行这个回调，也不额外开启空 pass。

调用方提前完成所有可失败的资源准备与校验，使用同一 Device Arc、`StaticCamera` 与目标尺寸。
回调只编码已准备资源，没有中途失败回滚合同；render 的输入校验失败时不调用回调。
管线必须关闭深度写入；典型透明生产者使用 `LessEqual` 和线性预乘 alpha 混合，
按自己的透明顺序绘制。数据、GPU 资源、上传预算和额外 draw 计数由宿主负责，
不计入 `StaticViewStats` 的 Mesh draw/资源字段。不能在回调里重读项目或来源文件。

这条通用接口让宿主生产者与 opaque/mask Mesh 共用深度，最后共同接受显示变换；
不引入领域资源格式、来源 SDK 或 Arena 依赖。现有 Blend Mesh 此时已经绘完，
因此接口不保证外部透明几何与 Blend Mesh 的相交排序，也不提供 OIT。
只读深度 attachment 不等于可采样深度纹理，当前深度目标仍仅用于 render attachment。

真实 GPU 回归见 [`linear_overlay_gpu.rs`](../tests/linear_overlay_gpu.rs)：共用相机的前后
遮挡、线性透明混合、同 view/target 在一个 encoder 内多次编码与像素快照、失败前置校验，
以及恢复旧入口后的资源复用。原生运行入口：
`cargo test --locked -p render --test linear_overlay_gpu -- --nocapture`；同一异步测试体也提供
浏览器 WebGPU 入口，实际运行结果须按后端单独记录。
