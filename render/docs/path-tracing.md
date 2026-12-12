# 可选路径追踪核心

`render/pathtrace` 默认关闭。开启后提供冻结的 CPU 输入、资源校验、SAH BVH / Skyline 纹理图集 / 空间功率 LightTree / 2D HDR 环境 CDF 准备、统一物理 PBR 渐进式 Megakernel 路径积分、GPU 实时曝光与色调映射 Resolve、完整图像发布及异步读回。核心不读取 Project、来源文件或 Widget，由宿主持有 encoder、`FramePins`、提交与 poll。

```toml
render = { path = "../render", features = ["pathtrace"] }
```

## 架构与模块布局

入口为 `render::pathtrace::{input, material_input, prepare, bvh, atlas, light_tree, lut, pipelines, tracer, job, model_bridge, model_stage, recipe_input, recipe_lighting, environment_texture}`，Native 可选 `pathtrace-denoise-oidn` 提供 CPU 及 macOS Metal OIDN 降噪适配（`denoise_oidn`）。

- **加速结构（`bvh.rs`）**：逐 Mesh SAH BLAS（32B 紧凑节点、16-bin SAH、2-tri 叶子、1-based 深度优先索引，无父指针）与场景级 SAH TLAS；支持每帧 <1 ms 的 `prepare_instance_refit` 动态实例变换重建。
- **统一纹理图集（`atlas.rs`）** 使用 Skyline 将材质贴图装入 `Rgba8Unorm` 二维纹理数组，单层最大 4096 × 4096，最多 256 层。每张贴图选用尺寸限制内分辨率最高的 mip。只有能完整容纳贴图的位置才参与排序。当前层放不下时继续尝试其他层，必要时新增一层，达到层数上限仍放不下则返回错误。着色器按贴图矩形处理 UV 变换、边界采样和颜色空间转换。
- **统一光源采样（`light_tree.rs` + `prepare.rs`）**：空间功率加权 Emissive LightTree（含包围盒、法线锥与总功率）、解析灯（Directional / Point / Spot / Area Rectangle）与 2D HDR 环境贴图重要性采样 CDF，三族统一按功率混合并与 BSDF 执行 Power Heuristic MIS。模型浏览器通过临时设置 `TraceSettings::hide_rect_lights_from_camera` 跳过相机射线与矩形灯的相交检测，保留直接照明和次级射线的灯光反射。配方预览和离线渲染默认保持灯板可见。
- **GPU 实时多散射 LUT（`lut.rs` + `shaders/turquin_lut.wgsl`）**：初始化时在 GPU 计算着色器中实时烘焙 32×32×32 3D Turquin GGX 多散射能量补偿查找表（导体 + 介质透射），替代原有静态 Rust 能量表。
- **统一 PBR Megakernel（`shaders/`）**：模块化 WGSL（`structs.wgsl`、`rng.wgsl`、`atlas.wgsl`、`bvh.wgsl`、`bsdf.wgsl`、`medium.wgsl`、`lights.wgsl`、`megakernel.wgsl`、`tally.wgsl`、`resolve.wgsl`、`turquin_lut.wgsl`），通过编译期 `override FEAT_*` 常量（Clearcoat / Sheen / Transmission / Volume / Subsurface / Anisotropy / Alpha）按场景实际特征零开销特化。
  - 单一材质支持同时叠加所有物理层：各向异性 GGX 金属/介质 + Turquin 多散射补偿、Clearcoat 清漆层（含独立法线/粗糙度/权重贴图）、Charlie 布料微纤维 Sheen 层、Thin/Solid 介质透射、Beer-Lambert 体积吸收与随机游走次表面散射（Nested Dielectric 介质栈与深度 4 层跟踪）、FilterGlossy 次级反弹过滤抑制稀疏亮点、双采样模式（Sobol / Counter）与 Russian Roulette。
  - 当前材质没有独立的漫反射粗糙度输入。预览和离线光追都取零，此时 EON 漫反射退化为 Lambert 模型，按余弦分布采样。材质粗糙度、金属粗糙度贴图的绿色通道及次级反弹的 FilterGlossy 调整仍影响 GGX，均不用于推算漫反射粗糙度。
  - **二次反射过滤** 从相机出发时粗糙度下限为零。设有效过滤强度为 `f`，本次镜面散射方向的混合概率密度为 `p`。仅在 `p < f` 时将后续表面的粗糙度下限提高到 `0.5 × sqrt(1 − p / f)`。余弦采样的漫反射和次表面入口保留较强的过滤，下限取 `min(f, 0.5)`。路径保留历次下限的最大值，应用于贴图解码后的 GGX、清漆和布料光泽，采样与求值共用同一材质。MIS 权重仍使用上一次散射的实际概率密度。常规法线模式下强度为零可关闭过滤，`UnitMeanVmfGgx` 仍要求至少 0.35。
  - **路径终止** `TraceSettings::roulette_start` 从零计数。常规配方仍按路径吞吐量最大通道计算存活率，限制在 5%～95%。模型视口可开启 `conservative_roulette`。在当前顶点发光、直接光和引导图处理完毕后，用更新后的吞吐量最大通道开平方，将存活率限制在 40%～100%，存活时只对后续路径除以存活率。单次补偿至多 2.5 倍。纯金属镜面、透射、介质内散射和没有后续反弹的路径跳过这次抽样。原有间接光限幅仍然生效。参见[毅力号采样对照](pathtrace-rover-comparison.md#第-19-阶段模型预览采样)。
  - **高光限幅** 相机直接看到的光源以及仅经一次散射的贡献由 `clamp_direct` 控制，默认不限幅。经两次及以上散射才使用 `clamp_indirect`，默认值为 10。主动采样光源时计入到光源的最后一段，与沿 BSDF 方向命中光源的路径按相同深度处理。每次限幅按 RGB 绝对值之和等比例缩放，保留色比。
  - 移除一切旧版人为材质互斥限制与 `RecipeRenderPlan` / `RendererManagedPlan` 分叉路径；`Compact4` 与 `Extended8` ABI 共用同一 3 个只读 storage buffer + 2 张 storage texture 的紧凑绑定布局，原生兼容 WebGPU `downlevel_defaults()`。
- **低差异采样（`shaders/rng.wgsl`）** Sobol 按种子和画面像素索引确定扰动，同一像素跨采样、跨分批保持一致。首维采用位反转，第二维使用第一张方向数表。每次反弹使用同一个四维 Sobol 点联合采样光源位置（xy）、首次半透明覆盖（z）和光源选择（w）。这四维不再叠加屏幕空间偏移，避免打散分层。四个连续对齐样本能覆盖 50% 透明度与两盏等权灯的全部四种组合。后续半透明判定使用独立的 PCG 抽样。相机使用单独的逐像素扰动 Sobol 点，直接以 xy 作为像素内偏移，避免额外平移打散子像素分层。Box 滤波下，每组对齐的 16 个样本在 4 × 4 个子格中各取一次。BSDF 等其余维度保留 64 × 64 抖动纹理的空间偏移。Mask 仍按阈值判断。
- **渐进累积与零延迟 Resolve（`tracer.rs` + `shaders/resolve.wgsl`）**：`output_target` 使用 `texture_storage_2d_array<r32float, read_write>`（4 层诊断 / 10 层 Beauty+Coverage+OIDN Guides / 13 层 +ShadowCatcher）；曝光 EV 与显示色调映射曲线（`RecipeDisplayProfile`）仅在全屏 `resolve.wgsl` 片段着色器中实时执行，无需重启采样。
- **GPU 实时降噪（`shaders/denoise_atrous.wgsl`）** 在独立缓冲区进行 À-trous 滤波。首轮抑制局部噪声，后续大步长滤波根据采样数与步长收紧相对亮度差阈值，避免抹平同一材质表面的窄接触阴影。标准档从第 5 个样本开始逐步保护连续窄高光，到 16 SPP 达到完整强度。首轮检查水平、垂直与两条对角线上的相对像素对，仅当某一方向两侧亮度均接近中心时才加强对比保护。末轮在反照率还原前取中心和相邻四点的滤波范围，用还原后的范围限制原始信号，再混合 8% 的受限细节。背景、未采样像素不参与范围估计。原始光追累积保持不变。
- **半透明叠层（`shaders/sample_state.wgsl`）** 主射线在可见命中处或之前遇到随机 Blend 时，GPU 采样计数纹理的高 8 位记录反照率的最大观测变化，中间 7 位记录从首次遇到 Blend 起的单次采样亮度峰值估计，低 17 位保留实际 SPP（上限 65,536）。随机序列、累积权重和快照仅读取计数。标准档还原反照率时，在 3 × 3 邻域内只合并同样经过 Blend、覆盖完整且法线一致的样本。允许的色差随观测变化量增大、随 SPP 增加而收窄，避免在渐变地面上重新引入颗粒，同时保护低对比度细纹。其他档位和原始引导图保持不变。
- **稀疏反光** 标准档从第 5 个样本开始，在首轮 À-trous 滤波中比较亮度峰值与均值及总量。仅对覆盖完整、法线一致、反照率接近的 Blend 叠层，按两个像素中较亮一侧的峰值占比放宽亮度差限制，让邻域分摊偶发的高亮贡献。持续高光的峰值接近均值，仍受原有边缘保护。后续大步长滤波保持不变。
- **模型预览输出曲线（`shaders/resolve.wgsl`）** 默认采用 `TraceDisplayProfile::Filmic`。在曝光之后、细节锐化之前，着色器对线性 RGB 做输入矩阵变换、按 0.6 校准曝光、应用 Stephen Hill 的 ACES 拟合曲线，再经输出矩阵转回显示色域。锐化时中心与邻域使用相同曲线。诊断视图跳过色调映射。此选项仅用于 GPU 预览，不扩展序列化的 `RecipeDisplayProfile`。
- **原生完成帧降噪** 桌面模型视口可将独占快照传给 `OidnBackend::denoise_viewport`。工作线程原地处理 RGB，保持覆盖率、样本数与接影层，过滤完成后释放反照率和法线。视口预处理每 131072 像素允许一个工作分块，受可用 CPU 限制，含当前线程最多四块。颜色、反照率和法线按相同区间拆分，所有分块成功后才绑定原生过滤器。接影层校验、分块预处理和输出写回每 16384 像素检查取消。详见[完成帧分段计时](pathtrace-material-hdr-comparison.md#第-30-阶段完成帧降噪)。需要保留原始图像的导出流程继续通过 `OidnWorker` 借用输入。
- **Metal 完成帧** macOS 模型视口在独立工作线程上通过 `OidnBackend::metal_viewport` 绑定 Host 的 Metal 队列。过滤器与固定尺寸的缓冲按视口复用。Host 通过 `PathTracer::reserve_metal_denoise` 为每像素 40 字节的颜色、反照率和法线平面及 128 MiB 的过滤器工作空间申请额度，并检查同尺寸累积目标替换余量。工作空间是给 SDK 的请求值，驱动和 SDK 的实际分配仍可能超出。同步调用期间持有设备调度许可和资源引用。只在所有像素验证成功后写回独占快照，失败时可对原图重试 CPU。详见[视口接入](../../frontend/asset_preview/docs/trace-recipe-preview.md#模型完成帧降噪)与[独立画质对照](pathtrace-material-hdr-comparison.md#第-31-阶段-metal-完成帧实验)。
- **完成帧回传** `RenderJob::present_denoised` 接受线性预乘图像。Host 驱动 `encode_next` 将颜色、覆盖率和可选接影层分批上传，每批最多 4 MiB，遵守共享帧 CPU 准备与动态上传预算。仅在最后一批提交完成并退休后，Resolve 才会改用新纹理。切回实时预览无需重新采样。
- **显示锐化（`shaders/resolve.wgsl`）** 由调用方通过 `TraceResolveFilters` 显式启用。仅在降噪输出与目标同尺寸时生效。诊断视图、未降噪图和含部分覆盖或透明像素的合成邻域跳过锐化。色调映射后用中心和上下左右四点的感知亮度计算统一的 RGB 增益，保留透明度、HDR 累积和降噪缓存。
  - 实时预览将增益限制在局部亮度范围内。亮度跨度从 0.025 到 0.10 时逐渐增强，从 0.10 到 0.22 时平滑减弱，避免把高反差斜边的过渡色锐化成台阶。
  - 对已回传的降噪完成帧，保留[原有水平和垂直细纹增强](pathtrace-rover-comparison.md#第-18-阶段完成帧锐化)，再读取四个对角点。合成时九点中有部分覆盖或透明像素就跳过锐化。沿水平、垂直及两条对角线分别计算两侧同向亮度差的较小值，并减去四个方向中最低的平均绝对亮度差。这样可识别斜向细纹，单向阶跃和对称孤点不获得额外增益。
  - 新增增益在方向差从 0.006 到 0.025 时逐渐启用，在九点亮度跨度从 0.18 到 0.34 时逐渐退出。与原有增强取较大值，细纹增强上限仍为 0.10 或中心感知亮度的 45%，取较小值。实测见[九组材质与 HDR 复测](pathtrace-material-hdr-comparison.md#第-29-阶段完成帧细纹)。
- **任务与宿主生命周期（`job.rs` + `pipelines.rs`）**：`RenderJob` 管理有界分块采样、首轮与终轮回读、静态配方 profile 校验及取消排空；`PathTracer::prepare_pipeline` 复用设备级异步管线缓存（Native 后台线程 / Web 异步编译）。

## 几何与贴图准入

- 单场景几何准入上限为 **400,000 个三角形**。优先使用作者切线，缺失时按 f32 UV 导数结合顶点法线派生局部切线及其手性。没有可用 UV 时使用正交后备方向。
- 光追命中表面后，按实例线性矩阵变换切线，再投影到着色法线的切平面并归一化。平滑法线使用逆转置矩阵，并按实例镜像和命中面调整朝向，与几何法线一致。副切线按切线手性和正背面重建，避免重复翻转镜像符号。法线贴图、清漆法线与各向异性共用该切线空间。
- `shader_sources()` 与 `shader_sources_for_abi(abi)` 返回实际生产 WGSL 供后端验证。

## 验证入口

```bash
cargo test --locked -p render --features pathtrace,pathtrace-denoise-oidn --lib
cargo test --locked -p render --features pathtrace,pathtrace-denoise-oidn --test pathtrace_atlas --test shader_validation --test pathtrace_core_gpu --test material_preview_gpu --test cloth_sheen
cargo check --locked -p render --no-default-features
cargo check --locked -p render --features pathtrace --target wasm32-unknown-unknown --lib
```

真实 Metal GPU 集成测试位于 [pathtrace_core_gpu.rs](../tests/pathtrace_core_gpu.rs) 与 [material_preview_gpu.rs](../tests/material_preview_gpu.rs)，WGSL 编译验证位于 [shader_validation.rs](../tests/shader_validation.rs)。

## 模型表面和环境采样

反射方向落入几何表面时，基础层和清漆层沿法线原有的倾斜方向向几何法线修正，保留扰动方位。
作者切线和生成切线都沿用 glTF 的法线贴图 Y 轴约定。基础法线、各向异性和清漆法线共享一个切线空间。
缺少作者切线时，按上述优先级选择第一个有贴图的 UV 集，默认 UV0。同一网格按所需 UV 集共享或分开构建 BLAS，
避免绘制顺序改变法线。准备预估按实际变体计数，并为共享顶点预留相反手性的副本空间。

镜像 UV 折线两侧即使共用位置、法线和 UV，也不能混合方向相反的偏导。
[场景准备](../src/pathtrace/prepare.rs)按三角形 UV 行列式的符号分开累积，
只在两侧共用同一索引时为另一侧追加一个打包顶点。原始几何、平滑法线与作者提供的切线保持不变。
[GPU 方向回归](../tests/pathtrace_core_gpu.rs)用四象限凸纹校验作者切线、自动切线及 U、V 单轴镜像，
同时交换共用网格的两个实例，检查 UV0 和 UV1 的方向不受顺序影响。

环境重要性表按经纬度单元的球面面积积分双线性亮度。单元内按立体角均匀抽样，
纹理的 RGB 保存线性辐射，A 保存由实际浮点 CDF 区间计算的单位立体角概率密度。
直接光与反射命中共用该密度。常量白色环境的总积分为 4π。
模型浏览器缩小全景图时按源像素重叠面积及纬度加权，保留跨像素边界的亮点能量。

## 射线遍历

TLAS 和 BLAS 都直接进入较近的相交子节点，仅在两个子节点都相交时将另一个延后。
相同距离仍先走右侧以保持透明材质随机数顺序。CPU 构建器在深度 32 停止分裂，
其余图元归入叶节点，确保 GPU 的 32 项栈能保存全部延后的分支。

## 完成帧传输

快照按 RGBA、实际逐像素样本数、可选反照率和法线、可选接影层分平面回读。
基本记录为 20 字节，引导层增加 24 字节，接影层增加 12 字节。每块最多 8 MiB，
最后一块按实际像素数定位各平面。降噪回传直接写入映射的暂存缓冲区，沿用原提交与退休规则。
