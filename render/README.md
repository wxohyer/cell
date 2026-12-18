# Render 模块说明

`render` 提供共享 GPU 设备、UI 绘制、图集、矩阵转换和帧调度能力。
三维入口见[静态 Scene/Model 预览](docs/static-scene-preview.md)，领域边界见 [ADR-0027](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0027-three-d-domain-and-effects.md)。

`render` 默认不启用 Cargo feature；`pathtrace` 提供光追核心，`pathtrace-denoise-oidn` 在
Native 上提供 CPU OIDN，并为 macOS 模型视口提供[Metal 完成帧降噪](docs/path-tracing.md)。Editor 默认构建包含 `pathtrace`，模型预览光追在系统设置里默认关闭。
RenderRecipe GUI 与单配方 CLI 复用同一核心；GUI 预览只提供 Denoise Off，Native CLI 支持 PNG／线性 EXR 与可选 CPU OIDN。启用模型预览光追后，Model 浏览器在动画未播放时使用临时光追（节点动画按暂停帧取样）。Material/Scene 视口光追、正式 Compare、Trace 批量与 Bake 仍属后续范围。
当前逐材质支持域、实时近似及入口限制见[支持表与收尾计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-closeout-plan-2026-10-12.md)，
CLI 参数见[无窗口配方命令](../app/cell_editor/docs/render-recipe-cli.md)。

- `core`：`RenderContext`、设备能力探测和 GPU 初始化；[设备资源域与预算](docs/device-resources.md)说明显式共享、准入和在途生命周期。
- `ui`：正式 `UiMeshRenderer`、二维网格、可缩放 SVG 与外部 GPU 图像合成；见[UI设备记账](docs/ui-device-resources.md)。
- [动画静态数据复用](docs/animation-preparation-cache.md)：不可变模型身份、验证缓存和逐帧准备计数。
- [分帧高斯预览](docs/streamed-gaussian.md)：扫描、排序、共享上传及冻结相机。
- [静态GPU资源共享](docs/shared-static-resources.md)：内容表示键、Scene工作集、设备共池和上传/绘制保活。
- [累计精度与内部像素布局](docs/pathtrace-accumulation-precision.md)：Pixel96、历史 Pixel80 身份与原数学门。
- [材质组合合同](docs/material-composition.md)：Aniso／Sheen／SSS 共享作者 schema、固定 ABI、同材质互斥、不同物体场景档案与集成验证。
- [布料微纤维光泽](docs/cloth-sheen.md)：LTC Sheen 模型、双后端范围与数值回归。
- [次表面散射](docs/subsurface-scattering.md)：均匀体随机游走、共享闭合壳资格与光栅近似。
- [已提交材质局部更新](docs/material-only-updates.md)：不透明资源身份、封闭纹理继承与原子替换，保留已提交几何。
- [视图显示策略](docs/view-policies.md)：执行状态之外的请求、能力解析、实际需求与降级原因。
- `three_d`：规范资源、实例共享、Scene/Model多视图与固定灯光材质预览；含完整 PBR 因子、高级扩展与 14 种贴图用途，
  可显式启用内置 HDR 工作室 IBL 与[单主方向光阴影](docs/directional-shadows.md)。
- [实时透射预览](docs/raster-transmission.md)：薄片/实体折射、屏幕颜色粗糙过滤与厚度吸收近似。
- [厚玻璃与粗糙玻璃](docs/solid-glass.md)：正式路径追踪的闭合几何、介质边界与有限能力。
- `effects`：课件粒子和 UV 代理表面；见[特效绘制合同](docs/courseware-effects.md)。`fire_preview` 和 `fire_scene` 负责 [Fire](../fire/README.md) 的定义转换、稀疏求解、动态点光、[烟火点光阴影](docs/courseware-effects.md#烟火点光阴影)和场景深度合成。
- `pathtrace`：默认关闭的[统一 PBR 路径追踪核心](docs/path-tracing.md)，由宿主驱动离屏准备、编码与完成（SAH BVH、Skyline 贴图图集、空间功率 LightTree、GPU 实时 3D Turquin 多散射 LUT、模块化特化 Megakernel 与零延迟 HDR Resolve）。
- [毅力号同场景光追对照](docs/pathtrace-rover-comparison.md)记录与 three-gpu-pathtracer 的画质、采样及降噪耗时。
- [九组材质与 HDR 光追对照](docs/pathtrace-material-hdr-comparison.md)分离法线方向、最终锐化与降噪开销。
- [各向异性金属](docs/anisotropic-metal.md)：标量参数、匹配方向能量、切线坐标与光栅近似。
- [固定配方的 Trace 参数转换](docs/recipe-trace-input.md)：共用相机与追踪字段映射，在 f64 中合并来源和准备原点。
- [光追输入布局与复制](docs/pathtrace-input-layout.md)：正式与实验 Host 共用有界布局估算及可取消深复制。
- `altas`：字体/图片图集与素材导出。
- `frame_scheduler`、`surface_error`：重绘策略与 surface 错误处理。

Scene 的地面网格采用三档尺度交接、解析像素覆盖抗锯齿、逐方向密度淡出和独立世界轴；
实现、参考与质量验收见[编辑器网格过滤](docs/editor-grid-filtering.md)。

## UI 使用契约

Renderer 构造只做受预算约束的分配；初始 viewport uniform 通过 buffer 创建映射
写入，不额外提交上传，允许在既有 tracked 帧已满时创建离屏 UI 消费者。后续 viewport、
atlas 与 mesh 更新仍按原帧槽准入，拒绝不会退休 busy 资源。确定性 GPU 回归入口为
`ui::mesh_renderer::admission_tests::construction_at_full_queue_keeps_busy_resources_until_real_completion`；
须显式运行 ignored GPU 测试，不能将默认忽略视作通过。

Normal模式构造不创建Wireframe／Overlay调试shader、pipeline及专用uniform；第一次实际请求
调试模式时，`try_set_debug_mode`沿同一DeviceResources和预算门准备需要的资源，保留当前viewport／
translation，后续切换复用。失败保留原有效模式，由Host原延期／资源错误路径处理；不得当作已成功切换。
初始调试uniform仍用映射创建，不额外提交上传；在途lease／FramePins遵守真实完成回执。
此优化不代表GPU驱动字节、启动时间或运行footprint已达到特定指标，相关成绩须另测。

`UiGridState::with_style(UiGridStyle { .. })` 配置背景、主次网格颜色与透明度、
主网格间隔和坐标轴强度；不覆盖样式时保持默认主题。
`UiMeshRenderer::current_frame_stats` 在一次成功提交后返回当前 Debug 模式真正执行的
UI Draw Call、CPU paint range、GPU batch、Mesh/Atlas 上传字节、Mesh 规模和提交
三角形数；这是提交计数，不是 GPU 时间或可见性结果。

不含矢量插入区段的常规 UI 上传会把 geometry 与 glyph 的 painter order 编译成单一索引流，
一个 UI pass 可提交一个 draw call。包含矢量时要区分离屏准备与原绘制位置的保序合成，
不能把常规路径的“一次 draw”扩展成整帧 GPU 工作量承诺。
vertex/index buffer 复用容量并只写变化区间。低层字体/图片 atlas 更新支持脏矩形；正式
`prepare_frame` 对变更图集创建完整候选纹理，以保留预算失败时的原 atlas/mesh 组合，
不把共享消费者追赶或跨资源回滚误报为始终局部上传。
空 UI mesh 停止提交绘制并释放闲置图片来源，保留可复用的 geometry buffer；恢复同一份几何时
恢复有效顶点、索引和 painter plan，仍不重复上传未变化的 buffer。
每个 GPU Renderer 分别保存字体和图片图集的 identity/revision；共享图集的
落后消费者在局部记录被其它消费者取走后执行全量上传，同步后的空闲帧不重复上传。
UI shader 支持显式 SDF image mode：从 atlas alpha 解码 distance range，并用屏幕导数生成
fill、stroke 和 glow coverage；默认圆角矩形仍走无纹理 analytic quad。

## 依赖边界

- `render` 当前直接依赖的 Cell crate 是 `cell_graphics`、`cell_3d`、`cell_fire`、`math`、`eui` 和 `input`；
  平台及第三方依赖以 [Cargo.toml](Cargo.toml) 为准。
- CPU 二维 UiMesh、SVG 规范化与三角化属于 `cell_graphics`；render 消费这些数据并拥有 GPU 准备/提交。
- CPU 三维格式、校验、解码与实例投影属于 `cell_3d`；render 只消费宿主冻结的资源快照，不读 ProjectSession 或来源文件。
- 图标命名、包注册与来源修订属于 `cell_icons`，Widget/图集绑定属于 EUI，均不由 render 接管。
- GPU 资源、surface 错误和绘制提交属于 render；应用业务和工程持久化不属于 render。
- 当前 `render → eui` 是实际且被允许的依赖，不能声称渲染已完全脱离 EUI 类型。
- 应用和 arena 可以依赖 render，render 不得反向依赖应用或 arena。

## 验证

```bash
cargo test --locked -p render
cargo bench --locked -p render --bench ui_offscreen
# 需要真实可用 GPU/后端；以下为 lib 内显式 ignored 测试，不由上面的普通测试执行
cargo test --locked -p render --lib ui::vector::tests::vector_offscreen_msaa_color_cache_and_limits -- --ignored --exact --nocapture
cargo test --locked -p render --lib ui::vector::tests::gradient_pixels_match_raster_and_reuse_geometry -- --ignored --exact --nocapture
```

两个 GPU 测试位于 [src/ui/vector.rs](src/ui/vector.rs)，不是 `--test vector_composition` 的测试项。
分别确认实际运行了对应的一条测试；筛选后 `0 tests` 不能当作验收通过。
GPU 回归应记录提交、平台、Adapter/后端与实际执行结果；没有执行不能用 CPU 单元测试或 wasm
编译代替。浏览器实际运行与不同后端支持范围还需单列，不能把一个原生后端的结果外推到所有平台。

离屏 benchmark 分别测量复用 UI mesh 和每帧重新上传 UI mesh 的端到端 GPU 完成耗时；
详细口径见[性能基准测试](../docs/development/debugging-and-performance.md#性能基准)。

## 可缩放 SVG 的局部抗锯齿

`ui::vector::VectorRenderer` 消费 graphics 的共享源坐标网格；首次使用才创建管线，普通 UI
保持原路径。紧凑 GPU 顶点12字节，同源几何在不同尺寸复用顶点/索引上传。每个准备尺寸
使用局部4x MSAA，再在原 UI 绘制位置合成；不会改全屏采样数或把矢量批次移到文字后面。

线性/径向 SVG 渐变使用共享参数表和色标表，按原填充/描边顺序绘制索引区段。
每份参数80字节、色标32字节，计入4 MiB GPU几何预算；纯色来源复用空绑定，不新增表上传。
片元以二分查找色标，在 straight sRGB 插值后转线性颜色参与混合。改变输出尺寸复用表和网格，
不按缩放复制颜色，也不把渐变烘焙成固定分辨率贴图。

MSAA resolve 是线性预乘颜色，经 sRGB 纹理存储；UI 合成时还原 straight RGB 后应用 tint，
避免重复乘 alpha。显式光栅对照使用预乘双线性过滤，透明像素 RGB 不污染边缘。

预算分别为：矢量 resolve 8 MiB、通用 RGBA 图片128 MiB、GPU几何4 MiB、单份MSAA暂存最多16 MiB；
矢量目标最长边1024、16项；RGBA 图片最长边4096、256项；几何64项。
两种纹理分别计数和驱逐，图片尺寸同时受设备上限限制。旧帧持有 `Arc<PreparedVector>`，
在用纹理不会被淘汰或漏计；预算满时返回明确错误，原有资源仍可用。驱动 staging 和在途
释放不包含在上述逻辑驻留统计中。`clear_unused` 用于清理，常规活动帧使用 LRU。
这些驻留/输出预算不是硬实时保证；多来源 CPU 准备、算法临时内存和帧尾延迟应独立测量。

`UiMeshRenderer::vector_errors` 提供本次准备诊断，`vector_stats` 和 `UiRenderStats.vector`
提供累计准备/上传、当前驻留及 CPU 来源保活字节。计数不是 GPU 完成耗时；正常 UI draw
calls 不包括准备阶段的离屏 pass。GPU颜色与顺序回归见 `render/tests/vector_composition.rs`；
后端资源/像素回读测试为 `vector_offscreen_msaa_color_cache_and_limits`（显式 ignored GPU测试）。
渐变与光栅像素对照为 `gradient_pixels_match_raster_and_reuse_geometry`（同样显式 ignored）。
图片预览与缩略图走相同 `PaintImage::Raster` 正式入口，源 `Arc` 与尺寸相同时复用上传；
完整预算、颜色、失败和测试合同见[RGBA 图片](docs/raster-images.md)。

## Scene 剖切与可采样深度

Scene 网格接收冻结世界剖切平面，color/Mask depth/shadow/透射出口/选区共享相同半空间。
没有平面时保留完整几何；未提供截面封盖。作者与投影边界见[剖切合同](../three_d/docs/scene-section-plane.md)。

`encode_with_linear_depth_overlay` 与 editor 对应入口在不透明 pass 后保存独立 Depth32Float
快照，先于透射和 Blend。callback 接收同一 encoder、linear Rgba16Float HDR view 与深度
snapshot；没有正在开启的 pass，不执行 queue submit。体积 pass 只附着 HDR 并采样 snapshot；
粒子可在另一个 pass 将 snapshot 作为只读 depth attachment，不能同一 pass 同时采样和附着。
旧 `encode_with_linear_overlay` 保持原 depth attachment 行为。

FrameGraph 声明 DepthSnapshot 的复制依赖和 DepthOverlay 的采样依赖；snapshot 每像素 4 字节
计入 view depth cap 和共享设备总账，resize 在释放旧 target 前预留新 target，成功编码后经
`pin_frame` 保活至 Host 的 tracked submission 完成。无 callback 时不分配该目标。
总深度预览上限覆盖 scene depth、两张透射深度和一张效果 snapshot；未更改 HDR 工作集。
[GPU 像素回归](tests/linear_overlay_gpu.rs)覆盖 Opaque/Mask/Blend 色彩剖切、被剖切位置不残留
不透明深度、未剖切壳体截断后方效果、预算拒绝和在途资源保活。

## 外部 GPU 图像

`ui::external_image::ExternalImageRegistry` 在同一设备上创建并注册纹理，
`UiMeshRenderer::external_images_mut()` 提供生产者入口。CPU `PaintImage::External`
只保存进程内 `ExternalImageId`；纹理和 bind group 由 render 持有，不进入作者文档。
纹理可先出现在 UI mesh 中，再在提交前注册。每次绘制按 ID 查询当前纹理；相同 ID
替换、resize 或注销不依赖 mesh 重建。未注册图像跳过，后续文字/图形仍按原顺序绘制，
不会错误采样 atlas。`current_frame_stats` 的实际提交计数排除这些缺失图像。

生产者向目标输出**经过显示变换的线性预乘颜色**，alpha 保持线性；sRGB 格式负责
存储编码/采样解码。UI 合成只应用 tint 和自身输出编码，不再次执行场景曝光。
普通外部生产者使用 registry 创建单层、单 mip、单采样目标；与下文空间 UI 目标区分。
目标保留 `RenderContext::shared_device()` 的共享所有权身份，跨设备注册在
创建 bind group 前拒绝。注册表之间须传同一设备 `Arc` 的 clone；单独包装相同 wgpu handle
也按不同所有权域处理。不能依赖 wgpu 设备 handle 的 Eq 判断跨 Instance 身份。目标的尺寸、格式和预算错误不会覆盖旧注册。
默认限制 64 个注册图像、256 MiB、最长边 8192（同时受设备上限约束）。
这些注册表计数仍是逻辑驻留量；managed registry 同时将实际分配纳入设备总账，包含调用方
保留的旧 `Arc`、resize 重叠和在途保活。生产者通过目标消费租约接入自身工作集，见
[UI设备记账](docs/ui-device-resources.md)。仅接收 `Arc<Device>` 的旧构造器仍为未记账兼容入口。

`encode_to_view_with_grid` 只编码 UI pass，不提交；宿主可先在同一个 encoder 编码
离屏生产，再编码 UI，最后统一提交。现有 `render_to_view` / `render_to_surface`
包装仍负责各自提交，已有 SVG 准备阶段也保留自身工作；这不是所有路径整帧一次提交的保证。
真实像素回归见 [external_image_composition.rs](tests/external_image_composition.rs)。

sRGB 输出的预乘混色由真实 GPU 回读验收；非 sRGB 输出沿用现有 UI 的显式编码后混色策略，
本批不据 sRGB 结果外推其线性混色正确性，后续统一显示路径需要单独验证。

## 二维容器离屏缓存

`ui::surface_cache::UiSurfaceCache` 接收容器局部网格，复用窗口 UI 管线及已上传的图集。
每个离屏 pass 使用独立的 viewport、顶点、索引与纹理，交给宿主同一个 encoder 和 in-flight
账本。首次生产或代次变化时创建候选纹理。成功进入 tracked queue 后才确认就绪，
放弃 encoder 时恢复原注册。遮住或卸载的容器可以释放注册，在途工作仍保有设备租约。

缓存资格由内容代次、逻辑和物理尺寸、目标格式、mipmap 级数、实际采样的图集身份和内容 epoch，
以及依赖表面的纹理代次决定。同一 encoder 内先编码子表面，随后可由父表面采样。
UI 离屏目标由独立的 `ui::target_pool::UiTargetPool` 管理，不占用外部生产者的 `ExternalImageRegistry` 槽位与统计；
`output` 取得已提交的指定代次，`frame_output` 也可取得本 encoder 前序 pass 的产物。
缓存分别统计编码、提交、GPU 完成、命中、回退及目标峰值字节。
图集添加新项或扩容时保留已烘焙像素。独立 SVG 与光栅图像可在离屏表面内直接绘制，仅计划外实时外部纹理继续直绘。
普通缓存分区使用窗口格式和单 mip；显式空间导出默认用 `UiSurfaceTargetSpec::spatial_default()`，
即独立 `Rgba8UnormSrgb` 和在同一 encoder 生成的完整 mip 链。三维光栅端使用 8× 各向异性采样：
`UiWorldRenderer` 绘制平面／圆弧，`StaticSceneRenderer::set_dynamic_ui_materials` 将同一类纹理绑定
到[模型材质](../three_d/docs/ui-surfaces.md#模型材质贴图)，不修改作品资产。
默认上限为 16 项、单张 8 Mi 像素、每帧 10 Mi 像素与 8 层依赖。
目标和缓冲计入现有设备预算，构网及初始化消耗当帧 CPU 和动态上传预算。

## 整层 UI 保留合成（RetainedUiLayer）

`ui::retained_layer::RetainedUiLayer` 在 3D 场景或光追持续刷新而 UI 未变化时，按实时 `ExternalImage` 视口自动划分静态 UI 段，
在变更首帧直绘、静止后烘焙；复用帧每个静态段只做全屏三角形合成，实时外部视口仍直接绘制。
这不是零 UI pass、零 GPU 工作或固定帧率保证。Host 接入和开关见
[eui_winit](../eui_winit/README.md#声明式容器的离屏绘制)。
真实 GPU 回归 `ui::retained_layer::tests::retained_ui_layer_composites_live_3d_viewport_with_zero_ui_rerasterization`
覆盖 `Bgra8UnormSrgb` 与 `Bgra8Unorm` 下的实时视口切换、半透明 HUD 叠加与弃帧恢复，须通过 `--ignored` 显式执行。

sRGB 窗口的容器目标存储线性预乘混合结果，由纹理格式提供 sRGB 编码和解码。
显式编码的 Unorm 窗口沿用自身显示空间混合，容器目标用 `SrgbEncodedPremultiplied` 标记
经过显示编码后再预乘的 RGB，alpha 保持线性。合成先还原 straight RGB，再处理 tint 和
输出编码。真实 GPU 回归 `ui::surface_cache::tests::independent_surface_passes_match_direct_paint_and_abandon_safely`
覆盖两种窗口格式的透明叠加、裁剪、文字、相邻表面独立更新、嵌套和弃帧，
须通过 `--ignored` 显式执行。

非 sRGB 最终输出下的不透明 UI 中间层可显式使用 `ExternalImageEncoding::SrgbEncodedOpaque`；
其 RGB 由消费者解码后才应用 tint/输出。只允许 RGBA/BGRA Unorm 且每像素 alpha=1，
不得用于透明生产者，也不得根据格式自动猜测。默认 ExternalImage 和 sRGB 纹理仍保持
线性预乘采样契约。实时目标替换无需重新上传 mesh；见 external_image_composition 像素回归。
