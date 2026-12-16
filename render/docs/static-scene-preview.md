# 静态 Scene、Model 预览与线性颜色合成

正式入口为 `render::three_d::StaticSceneRenderer`；`update` 消费作者 Scene 的只读投影，
`update_model` 消费单一 Model 的只读投影，二者使用相同资源校验、预算与 GPU 缓存。
单 Model 路径只保留资源版本与 node/primitive 身份，不创建虚构的 SceneEntity/Component。
CPU 规范资源由 `cell_3d` 拥有，
应用经 `SceneRenderSource` 提供一次调用内不变的授权资源快照。接口没有文件路径、URL、
ProjectSession 或来源 SDK；`update` 不查询实时 Head。调用方必须保证同一 ResourceVersion
始终对应同一文档与字节。任意引用同时检查 AssetId 和可选 Revision pin。

## 绘制档案

`fixed_camera_from_recipe` 从共享 `RecipeCamera` 生成固定 `StaticCamera`：保留精确
f64 rebase origin 和相对 f32 eye/target，不在窗口 resize 时重新适应模型。
显式 aspect 优先于视口比例，有限 perspective／orthographic 与无穷 perspective
使用 WebGPU 0–1 深度。近裁面为 0、无穷 orthographic far 仍是合法作者参数，
但当前光栅深度矩阵返回明确 Unsupported，不夹取或改写配方。
投影系数先以 f64 计算，再校验窄化到 f32 后有限且非零；无法表示时返回 Unsupported。
这避免极端正交边界相乘下溢、宽高差溢出，以及有限透视 far×near 提前下溢。
四个数学回归覆盖 origin 位值、显式 aspect、深度、非法帧和极端合法参数；
编译不是实际相机画面验收。

视图通过 `ShadingSettings` 选择 `BaseColor`、`Scene` 或 `MaterialPreview`。
默认 BaseColor 将线性基础色因子、顶点 RGBA 与 sRGB 基础纹理解码后的颜色相乘，
保留既有无光照行为。Scene 使用投影提供的方向/点光，MaterialPreview 使用固定双灯，
适合资源缩略图；不修改作者灯光或创建作者场景。

PBR 灯光路径计算金属度/粗糙度 BRDF、法线贴图、环境项 AO 与 emissive。七个角色
（基础色、MR、Normal、AO、Emissive、SpecularWeight、SpecularColor）分别保存 UV0–3 选择、offset + rotation × (scale × UV)、
采样器与 mip 配置；无 mip 采样器将 LOD 限制为 0。所有声明的 UV 集在准备时核对，
不因未选择灯光视图或缓存命中而忽略缺失 UV。基础色与 emissive 按 sRGB 解码，
MR/normal/AO 按线性数据采样；SpecularWeight 取线性 alpha，SpecularColor 取 sRGB RGB。
同一底层纹理创建兼容的 sRGB/linear 视图，不重复像素上传。
normal scale 作用于切线空间 XY；AO 按 `mix(1, sample, strength)` 调整环境项，无图为1。

IOR/specular 与标量清漆参与 direct 和 IBL；活动 ThinSheet/Solid 使用冻结不透明颜色、
粗糙 mip 与逐对象背面深度实现[实时透射近似](raster-transmission.md)。BaseColor 保持
颜色检查用途。实体嵌套、玻璃互相透射、透明阴影及焦散不在该实时近似的保证范围内。

Unlit 保留自身颜色。MatCap 按视空间法线生成 top-left UV，再应用绑定变换，只采样一次捕获贴图；
不读取网格 UV、不重复叠加场景灯光。无 UV 几何与相机绕转由非均匀贴图像素回归覆盖。
默认不启用 IBL；可选工作室环境见下文。可选[单主方向光阴影](directional-shadows.md)共享相同骨骼与 alpha 裁剪；尚无完整多层材质。`diagnostics_for_shading(mode)` 只在 BaseColor 模式
对 PBR 材质返回 `PbrBaseColorOnly`；兼容入口 `diagnostics()` 表示默认 BaseColor 视图，
不能用它宣称 MaterialPreview 也没有灯光。具体实现以
[`lighting.rs`](../src/three_d/lighting.rs) 和
[`static_preview.wgsl`](../src/three_d/static_preview.wgsl) 为准。

Opaque 忽略最终 alpha；Mask 在基础色计算后按 cutoff 丢弃，存活片元 alpha 为 1；
Blend 输出线性预乘颜色、开启深度测试而不写深度，按每视图实例中心深度从远到近绘制。
透明实例不再次按材质重排；相交三角面与穿插透明体不保证正确，尚无 OIT。
完整世界矩阵的负行列式切换正面绕序；double-sided 禁用背面剔除。

离屏目标须为同一共享 Device Arc 所有权域的 `ExternalImageTarget`，格式固定
`Rgba8UnormSrgb`。场景先在 `Rgba16Float` 线性预乘 HDR 中混合，再一次曝光/可选色调映射，
sRGB 目标负责最终存储编码。BaseColor 不执行曝光或色调映射；其它模式应用曝光，并可启用
ACES fitted 色调映射。目标采样结果为经过显示变换的线性预乘颜色，符合 EUI 外部图像合成
合同；UI 不额外执行场景曝光。High 的两遍显示路径先写入独立的显示线性中间图，
再做边缘过滤，原始 HDR 保留供调用方读取。单遍与两遍的预算规则见[视图策略](view-policies.md)。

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
此版本每次编码都传输相机/灯光 uniform 和每实例112字节世界/法线矩阵；以
`camera_upload_bytes` / `instance_upload_bytes` 记录，不宣称空闲实例零上传。
蒙皮 palette 仅在相同 Model/node 且矩阵内容一致时共享；同几何不同节点或实例的 pose
保持各自 GPU 绑定，不以 Model 版本或 PrimitiveKey 单独合并。

`StaticCamera` 使用列主序矩阵、右手坐标、WebGPU 深度 0–1。f64 世界平移先减 f64
camera origin 再转 f32，保留大世界下的局部精度；不可表示的结果在编码前拒绝。
`forward` 是用于透明中心排序的单位世界向量，由相机宿主与 view/projection 保持一致。
相机输入、尺寸与变换失败不会改变已有 view 资源或 encoder 内容。

Scene 直接光包含 Directional、Point 和 Spot。Spot 使用局部 -Z 方向、cd、
可选距离限制以及内外半锥角的余弦空间衰减。矩形 Area 以最多 4 个发光面、每面
4×4 个确定性采样点近似单面 Lambert 发光；总光通量固定，采样强度和面积位置
来自完整世界变换，退化世界面积拒绝。该近似无遮挡采样和软阴影，不应用于宣称
真实面积阴影。GPU 实际像素回归比较正反朝向照明。

### 模型预览中的刚体合批

模型浏览器的常规材质视图通过 `encode_batched_model` 复用当前已准入快照。
只处理同一管线、投影开关相同的单实例不透明刚体。已实例化、蒙皮、动态材质、遮罩、
混合、透射和特殊着色继续使用各自的绘制路径。

每页合并顶点和索引，按原实例顺序从本帧上传缓冲复制变换矩阵，主绘制和
[方向光阴影](directional-shadows.md) 共用该页。主绘制只合并完整 GPU 材质绑定相同的零件。
每帧按当前相机和姿势保守投影包围盒，给浮点运算和光栅化留出余量。
只有与中间绘制的屏幕范围完全分离时才能前移，重叠或跨过相机平面的零件保持原相对顺序，
避免等深面因 `LessEqual` 改变遮挡结果。

每次编码最多新建一页，单页几何最多 2 MiB，每视图附加几何最多 32 MiB，
还受现有几何、实例、设备、消费者、帧准备及上传限额约束。先保活基础帧，再为每页一次性保留
几何与变换缓冲。未取得资源或无法验证几何身份时沿用原绘制。变换表复用 16 KiB 蒙皮绑定布局，
用关节范围外的标记区分刚体。视图统计的 `rigid_geometry_bytes` 和 `rigid_upload_bytes`
分别记录合批几何驻留及本次新建上传量，`instance_bytes` 包括变换表。姿势改变不重传已缓存几何。

播放刚体动画时，模型预览先核对正在使用的不可变快照和展示台、节点可见性、线框资源需求。
只有姿势变化时，`try_update_rigid_model_transforms` 先核对整组投影的模型、节点、图元和材质引用，
再一次性替换世界变换。该调用沿用原来已解析的材质绑定，不解析新的浮动引用，也不推进资源更新代次。
替换快照、待完成的上传、蒙皮或零缩放引起的可见性变化仍走完整准备流程。
详见[动画准备缓存](animation-preparation-cache.md)。

每页保留一份主绘制 `RenderBundle`，记录管线、材质绑定、缓冲和索引范围。每帧重新判断遮挡关系。
几何与材质表示、绘制顺序和范围、相机绑定、管线与阴影绑定一致时回放命令。
相机和零件姿势仍按帧写入，不复用之前的画面。替换外部环境或阴影资源时先释放旧命令，
切换视图或扩大实例缓冲时随页一起释放。回放后普通绘制重新绑定实例缓冲。
`rigid_bundle_hits` 与 `rigid_bundle_builds` 分别统计本帧复用和重录的页数，
`draw_calls` 仍计入命令中的每次绘制。

### 不带作者身份的临时灯组

`PreparedPreviewLights::prepare(&[PreviewLight])` 提供 Host 私有的冻结灯组；
`StaticSceneView::set_preview_lights` 只替换该视图，None 恢复 renderer 的已接受灯光。
它与 editor `set_transient_lights` 互斥，不生成作者 Scene／Component 身份，不读文件或
写入项目。所有参数、非零方向、面积和 packed 数量在发布前校验；失败候选保留旧灯组。

Punctual 使用正式 `PunctualLight` 与世界变换；Rectangle 接受 corner、两个边向量及线性
radiance，朝向 cross(u,v)。每面固定4×4个Spot采样，每样本强度为radiance×世界面积/16；
Spot 的余弦衰减实现单面 Lambert 近似。复用96槽camera ABI，最多6面且无其它灯，
因此旧五面 light-box 也可表示；超过packed额度显式拒绝，不静默删灯或加入补光。
没有面积阴影、遮挡采样或间接自发光；主方向光仍使用同一阴影入口。作者灯光的原ID
tie排序保留，临时灯组使用输入顺序。实际Metal回归覆盖朝向、五面灯、方向阴影、失败
候选和恢复，见[RT2c证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/pathtrace-rt2c-2026-10-05/README.md)。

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
`StaticEnvironment` 不读作者文档，网格支持 XZ/XY/YZ 参考平面；`blueprint_editor` 按观察距离和逻辑视口
选择连续层级参考，三档固定世界格距平滑交接。解析像素覆盖、逐方向屏幕密度淡出与独立坐标轴
的合同见[编辑器网格过滤](editor-grid-filtering.md)。`plane_fill` 默认关闭，独立于网格线和坐标轴。
特效编辑器的透视视口在 XZ 平面显式开启 `studio`，使用观察中心附近的柔光、随视角和距离淡出的低对比度网格。
`studio_shadows` 控制参考模型在该平面的投影，独立于填色和网格。优先复用方向阴影图，无主光时使用只供参考平面采样的方向深度图，预算不足时保留无阴影画面。两项默认关闭。特效视口通过 `axes` 单独控制坐标轴，其余视口默认沿用坐标轴跟随网格的行为。
填色和网格在同一次
绘制中合成，位于 opaque/mask 之后、排序 Blend 之前，均不写深度，因此不会裁剪后续的粒子与烟火。
天空只提供背景，IBL 由工作室环境提供。相交透明模型仍采用已有近似排序合同。

环境 uniform 独立于模型相机，使用 encoder 顺序上传；`StaticViewStats` 的
`environment_draw_calls` / `environment_upload_bytes` 单独计账，模型实例、三角形与资源上传计数
不包含 fullscreen 环境三角形。有限 far 内完成网格渐隐；无限远投影不直接逆投影 z=1。
相位在 CPU f64 中约减，shader 不把巨大世界原点加回局部坐标。实现与验证见
[Scene 视口实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/scene-viewport-implementation.md)。

### 资源预算

默认 Scene 上限：20 万 draw、16,384 几何、16,384 材质、4096 纹理、256 MiB 几何、
128 MiB 纹理和一次更新累积 128 MiB 解码输出。设备实际 buffer/纹理上限同样检查。
固定内置白纹理4字节、材质每项432字节（当前固定 MaterialUniform ABI）和管线开销不计入 geometry/texture byte 字段；
材质由数量上限约束。CPU 解码输出预算不等于全部临时内存预算。

每视图默认最多16 MiB实例buffer、128 MiB深度、256 MiB HDR/后处理和最长边8192；外部颜色目标另由
注册表计量。实例 buffer 保留曾需容量，隐藏视图可调用 `release_targets` 释放实例/深度。
计量是当前逻辑驻留量：不含事务替换时旧/新快照重叠、解码之外的 CPU 临时结构、
编码上传 buffer、驱动 staging 与在途释放。它不是峰值 GPU/CPU 工作集上限。

Scene stats 的上传字段属于最近一次成功 update；View stats 属于最近一次成功 encode。
提交 draw/实例/三角形计数不是可见数、GPU 完成耗时或帧率保证。
平台真实结果及当前编辑器接入状态见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。

### HDR 工作室环境光照

`StaticSceneRenderer::set_studio_environment(view, Some(StudioEnvironment { intensity,
rotation_radians, background }))` 显式启用内置工作室。`None` 恢复原来的固定环境项；
既有 Scene、Material 和 BaseColor 调用方不改变外观。强度范围 0–16，旋转绕世界 Y 轴，
背景开关独立于照明。非法设置先拒绝，保留原有视图。`StaticSceneView::set_preview_light_intensity`
同样接受 0–16，只调节 MaterialPreview 的固定双灯，不改变 Scene 的作者灯光。

工作室包含暖主柔光箱、冷侧柔光箱、顶部光板和暗色穹顶。其线性 HDR 辐射度在 CPU
确定性生成六面贴图，保留大于 1 的能量，不依赖外部图片、网络或项目内容。64×64×6
辐射度 cube 的 7 个 mip 按感知粗糙度逐级进行 GGX 重要性采样预滤波；16×16×6 diffuse
cube 保存余弦卷积的 irradiance/π。每 texel 64 个 Hammersley 样本；生成结果的 packed
half-float texels 在进程内只计算和保留一份，各 renderer 在首次启用时上传并在视图间复用。

PBR 片元使用法线/反射方向采样环境，经金属度、Fresnel、粗糙度与 AO 合成漫反射和镜面项；
自发光与直接光仍各自计算。采用 split-sum 与解析 Environment BRDF 近似，参考 Epic 的
[Real Shading in Unreal Engine 4](https://cdn2.unrealengine.com/Resources/files/2013SiggraphPresentationsNotes-26915738.pdf)
和 [Physically Based Shading on Mobile](https://www.unrealengine.com/blog/physically-based-shading-on-mobile?lang=en-US)。
固定分辨率和有限采样用于交互预览，极光滑镜面与掠射角存在近似误差；不是路径追踪或完整多重散射模型。

开启背景时，在不写深度的 fullscreen pass 中采样同一 HDR cube；其旋转与强度和模型反射一致。
背景先于 opaque/mask/Blend 模型和宿主线性 overlay，因此可与不采用 PBR 的 Gaussian 颜色
共用环境。显式工作室背景优先于 `StaticEnvironment.sky`，参考网格继续独立工作。
环境与模型共同经过一次曝光、色调映射和输出编码。地面仍由宿主提供实际几何；IBL 不产生阴影。

每 renderer 的 studio GPU texels 固定为 274,416 字节，可由 `studio_environment_bytes()` 查询，
未启用为 0。默认黑色 cube 共 96 字节；GPU 对齐/对象开销、首次上传 staging 不在此逻辑字节数中。
CPU packed 缓存另为 274,416 字节。关闭某视图的 IBL 保留 renderer 共享缓存，释放 renderer
后释放对应 GPU 资源。它们与作者模型/贴图预算分别计量，不随文档尺寸增加。背景 draw 计入
`environment_draw_calls`，新增相机矩阵与环境参数计入 `camera_upload_bytes`。

回归 `studio_ibl_changes_material_without_background_and_restores_legacy_native` 覆盖不画背景时的
真实材料照明、镜面粗糙度、金属与非金属、旋转/强度、背景遮挡、非法设置原子性、复用、None
和 BaseColor 兼容；Native/WebGPU wrappers 使用同一测试体。测试定义不表示全部平台已执行。

### 外部 HDR 的只读 IBL 入口

规范 sealed RGBA16F Texture 可经[共享有界环境桥](environment-texture.md)直接进入该
PreparedEnvironment；feature-off可用，原RGB32借用入口、预滤波profile和GPU布局不变。

Host 在 CPU worker 上调用 `PreparedEnvironment::prepare`，提供冻结的线性 Rec.709 RGB32
等距柱状图和取消回调。默认最多 8192 单边、4194304 像素、48 MiB 输入；输入借用不复制，
结果仅保留 274416 字节 packed cube。尺寸、有限非负值、长度及输出预算先检查；每 1024
输入像素及每 cube 行检查取消。内容 key 覆盖尺寸、每个 RGB 位及固定卷积 profile，不能由
调用者伪造。使用与内置工作室相同的 64/16 cube、GGX/余弦卷积和 64 样本。

半浮点转换保留可表示的低亮度子正规数，采用 nearest-even；超过 60000 的来源明确返回
Unsupported，避免旧内置转换的高亮 clamp 或 RGBA16F 溢出。固定 cube 和 split-sum 是
实时近似，不宣称与路径追踪同像素或所有 HDR 来源都可用。

`set_environment_image_with_budget` 在上传 pump 前接入正式共享设备／consumer／frame
预算：miss 消耗 packed 字节，hit 不上传；剩余额度不足返回 false，单帧上限不足返回错误。
失败保留旧 view。旧环境的未提交编码租约在 `view.pin_frame` 中保活，已提交的旧图继续
由 FramePins 保活。自定义图按视图持有，关闭或替换后可被 `clear_unused_environment_images`
回收；`environment_image_bytes` 报告整个设备池，内置查询仍只报告内置图。

同一 `StudioEnvironment` 参数控制强度、旋转、背景。`None` 恢复既有 ambient，调用
`set_studio_environment` 会正确从自定义切回内置。此 API 没有路径、格式解码、下载或
Project 写入。Arena 的资源快照、工作台模式／分屏接线仍需后续完成。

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
它们不混入模型 draw/实例统计。现有世界/法线矩阵仍按每实例112字节在每次 encode 上传，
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

## 材质与单 Model 缩略图

应用提供以资源版本为根的授权快照；render 不读取项目存储、不发布临时 Scene、Model
或 Material。单 Model 由 `cell_3d::projection::project_static_model` 展开节点、默认材质与
rest-pose，再交给 `update_model`。材质球可由窄 Host 提供私有临时几何和原材质引用；
这些派生产物不会成为 Catalog 或作者文档。模型绘制没有 Scene 身份，不能被 Scene 的
Transform/Highlight overlay 当作作者实体操作。

缩略图 Host 可复用一个 renderer/view 和192px目标，以不透明深色背景异步回读后输出
straight RGBA8。若改用透明目标，必须在线性色域解除预乘后再编码 sRGB，不能将预乘
回读 bytes 直接交给 `PaintImage::Raster`，也不能对 sRGB byte 直接除 alpha。
GPU readback 行按256字节对齐，宿主负责剥除行 padding。

`update_models(&[ModelProjection], source)` 可在同一资源集组合多个独立 Model，例如
带骨骼的模型和不带骨骼的预览地面。先核对每个 projection 的完整 Model 身份，合计 draw
预算后再统一校验/更新；失败保留先前资源。它不修改源模型，不给普通地面伪造蒙皮数据，
不引入持久 Scene 身份。回归为 `independent_models_share_one_budget_and_reject_wrong_identity_atomically_native`。

新的 Native/WebGPU 共用像素回归位于
[material_preview_gpu.rs](../tests/material_preview_gpu.rs)，覆盖单 Model 可见性/资源复用、
金属度/粗糙度、五贴图各自 UV/变换与颜色空间、normal scale、emissive、BaseColor兼容、
缺失 UV 拒绝和不同节点/pose 的 palette 隔离。执行入口：

```bash
cargo test --locked -p render --test material_preview_gpu -- --nocapture --test-threads=1
```

历史 D2 文档和旧 `PbrBaseColorOnly` 测试描述的是默认 BaseColor，而非当前全部着色能力。
本轮实际 GPU/平台执行结果由应用验收记录单列；新增测试源码不等于已经完成浏览器或 GUI 验收。

## 宿主线性渲染扩展

`encode_with_linear_overlay` 接收 view、encoder，以及将 target、camera、clear 组合在一起的
`StaticSceneFrame`，随后是可选 `StaticEnvironment` 和一次
`FnOnce(&mut wgpu::RenderPass<'_>)` 回调。编辑器 overlay 入口使用同一帧参数结构。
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


### 资源准备计数

`StaticSceneStats` 的 `update_generation` 标识本 renderer 的成功资源更新序号。
`geometry_decode_bytes` / `texture_decode_bytes`、cache hits、upload bytes 和
`skin_palette_allocations` 都属于最近一次成功 `update`，不属于每次 encode；没有资源更新的帧不能重复累计它们。
解码字节不是来源读取量，upload计数不是硬件GPU耗时，palette计数暂不包含初始化的identity palette。
同设备双renderer与热更新的实际像素/计数入口为 `resource_preparation_metrics_native`。


### 动态蒙皮准入

`max_skin_palette_bytes` 限制当前接受的不同 Model/node/矩阵内容对应的动态 palette，每份按实际16KiB uniform计费。
同一姿态跨update复用；哈希只加速查找，仍比较完整矩阵。新成功快照只保留当前需要的pose，不积累所有动画帧。
`skin_palette_bytes` / `skin_palette_upload_bytes` 记录动态驻留与本次上传；固定identity palette另为16KiB。
此局部限额尚不包括旧新快照短暂并存、驱动in-flight退休或其它renderer，设备总账将在后续阶段接入。
预算拒绝发生在新GPU资源分配前，保留之前已接受的画面与统计。

## 参数化 Generated 来源和世界 Line

`StaticDraw.geometry` 使用 `GeometrySourceKey`：真实 Model 保留 `PrimitiveKey`，
Generated 由纯生成器版本和几何参数指纹寻址。两种来源使用不同 GPU representation key；
生成器来源必须在每次冻结快照中提供私有 `VerifiedPrimitive`，缓存命中仍核对来源。
它们共用 Mesh vertex/index、PBR 材质、负缩放、阴影、设备预算及分片上传路径。
参数变化替换派生几何，TRS/材质变化复用它；不会制造 Model AssetId 或 Catalog 条目。

作者 Line 通过 `SceneProjection.lines/generated` 进入同一 Scene update（包括 streamed commit）。
编码在 f64 世界坐标减相机原点后裁剪，再以逻辑像素宽度展开带真实 WebGPU 深度的三角条带，
在 `Rgba16Float` 线性阶段以 LessEqual 读取 Scene 深度且不写深度，随后接受同一次显示变换。
该线条不受灯光、不投影，编辑和运行始终可见；选中/悬停的暖黄仅为临时编辑显示。
近裁剪和闭合端连接与 picker 共用纯投影规则。当前 Line 条带在帧编码时准备，其上传字节
计入现有 FrameResourceBudget 和设备账本，不以 Overlay Gizmo 冒充世界曲线。

无作者材质引用的 Generated Mesh/Tube 使用稳定的内置中性 PBR（线性基础色0.5、
metallic0、roughness0.6）。内部材质来源键区别于既有 Model 无材质白色 fallback，
uniform 身份进入共享物理缓存；不会生成 Material/Model 的 Catalog 记录。
Scene 的 StudioLights 显示档案可显示面间光照差异，EditFast/Unlit 仍遵守用户选择。

## 模型预览的上传复用与 GPU 计时

合批预览对无选区、无顶点线条且不超过 256 KiB 的逐帧数据，每个视图最多保留 6 个上传缓冲。
新缓冲从 4 KiB 起按 2 的幂向上取整，额外容量预算不足时按实际大小申请。
只复用提交后写映射成功的缓冲，选择满足本帧需求的最小容量，淘汰超过当前容量档两倍的缓冲。
设备与消费者按分配容量计账，写入和复制只覆盖有效数据。
资源快照切换前释放可选模型缓存，在途资源仍由帧租约持有。统计中的
`reused_frame_upload` 表示本次使用了已映射的旧缓冲，上传字节数仍按实际写入计。
没有剖切面的普通不透明批次使用无 discard 的入口，保留同一光照函数和深度规则。

桌面诊断运行可设置 `CELL_GPU_TIMING=1`。设备支持时间戳查询时，每 30 次场景编码抽样一次，
每次最多记录 8 个渲染通道。每个视图最多复用两组解析和回读缓冲。两组均在途时跳过采样，
关闭视图后仍保留在途回读的预算租约，回调成功并解除映射后才复用。异步回读输出 `CELL_GPU_MS`、通道名和毫秒数。
shadow 为投影，linear 为线性颜色合成，transmission 为透射，mask 为选择遮罩，
tonemap 为独立显示映射，output 为显示输出。单遍路径的映射耗时包含在 output 中。
一次合并通道内的材质和光照不单独计时。各通道可能重叠，时间不能直接相加；
不支持查询、预算不足、无效时间戳或映射失败时跳过样本。默认关闭，性能对比应另跑关闭计时的轮次。
