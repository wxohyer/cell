# Raytrace 独立路径追踪试炼设计

状态：2026-10-03 已批准实施；当前能力和运行方式见 [README](README.md)。日期：2026-10-03。Cell 源码基线：`778e68cb`。

目标是在 `arena/raytrace` 建立独立的 PBR 路径追踪实验：用 EUI 查看渐进结果，同时让同一个渲染核心
可以无窗口输出模型、材质预览图。烘焙作为后续阶段，成熟后再提取为正式 3D 渲染的可选特性。
本页保留批准时的设计范围；具体已实现和待验项目以 README 为准。
2026-10-04 按用户要求升级 wgpu；下文29系列为批准时基线，当前依赖以 Cargo manifest 和锁文件为准。

## 推荐方案

**Rust + wgpu Compute + WGSL 软件 BVH + 渐进路径追踪，UI 使用 eui / eui_components。**

路径追踪通过多次随机采样模拟直接光与间接光，适合改善软阴影、金属反射、遮挡和颜色互相反射。
它需要积累样本；低样本会有噪声，不承诺比现有实时渲染更快，也不以“光追”名称保证所有材质更好看。

项目锁定 wgpu **29.0.4**、Rust **1.90.0**。该版本 `EXPERIMENTAL_RAY_QUERY` 的支持表是原生 Vulkan，
不能作为 macOS/Metal 或 WebGPU 的通用前提。第一版使用普通 compute 和软件求交；保留未来替换求交后端的边界。
先验收 macOS 原生，代码按 WebGPU 可用的基础能力设计；WebGL2 无 compute，不提供该后端的光追回退。

### 首版范围

| 首版做 | 后续再做 |
| --- | --- |
| 静态三角形、实例变换、透视相机 | 动画/蒙皮姿态烘入、动态 BVH 更新、景深 |
| Metallic-Roughness PBR，漫反射与 GGX 反射 | 玻璃 transmission/IOR、clearcoat、sheen、各向异性、体积 |
| 基础色、MR、法线、发光贴图；Opaque/Mask | Alpha Blend、透明背景、玻璃背景合成 |
| HDR 环境、矩形面积光、点光/方向光/聚光、自发光表面 | 复杂焦散、光谱渲染、双向路径追踪 |
| 渐进采样、暂停/继续/取消、PNG 导出 | 降噪、自动适应采样、HDR/EXR 文件导出 |
| 内置标准场景、材质球、自包含 GLB 导入、无窗口命令行出图 | 正式 Project 资源浏览、批量预览服务、UV 烘焙 |

GLB 导入只读、在实验内转为规范 CPU 资源；不创建或修改用户项目。
遇到不支持的材质/蒙皮/退化实例明确报出原因，不能静默丢掉属性后声称保真。

## 必要技术

| 技术项 | 首版做法与理由 |
| --- | --- |
| 加速结构 | CPU 构建静态 BVH：每份唯一网格一个 BLAS，实例组成 TLAS；复用几何而不复制全部世界顶点。初版采用有界二叉树，GPU 紧凑数组与显式遍历栈 |
| 求交 | AABB + 三角形最近命中/遮挡查询；校验 BVH 深度、索引、有限值；射线偏移考虑场景尺度，防自相交 |
| 材质采样 | Lambert 漫反射与 GGX 可见法线采样，配套 Fresnel、遮蔽项、采样 PDF 和能量分配；`sample` 与 `eval_pdf` 共用混合概率，初版非金属 F0 对齐现有 0.04 |
| 光源采样 | 下一事件估计（主动抽样灯光）+ MIS（组合灯光和材质采样）；HDR 按亮度和立体角建分布，面积光/发光三角形按面积与能量抽样，避免重复计入发光命中 |
| 路径终止 | 总反弹与漫反射/光泽反弹上限，达到最小深度后用 Russian roulette 终止并补偿权重；Alpha Mask 穿越单独计数 |
| 随机数 | 像素、样本序号与 seed 决定随机流；先用简单可复现 PRNG，Sobol 等留到确认方差瓶颈后 |
| 渐进累积 | storage buffer 保存 f32 线性 HDR sum + u32 每像素样本数；每线程独占目标像素，避免浮点原子与浮点纹理读写扩展。分 tile dispatch，进度报告全图 SPP 的最小/平均值 |
| GPU 纹理 | 颜色与线性数据 atlas 分开；保留 UV、变换、wrap 和通道语义。Compute 显式 LOD，首版 LOD0；远景纹理抗闪烁/多级过滤作为明确限制 |
| 显示与导出 | HDR 累积不做曝光或 gamma；显示 pass 才曝光、色调映射并输出，PNG 从显示结果导出，保留线性结果接口供将来烘焙 |
| 调度与读回 | 有限 tile/sample、有限在途提交、generation、取消与异步 readback；编码图片在 CPU worker，GUI 不同步等待 GPU |

现有 CPU 拾取 BVH 是私有拾取实现，可参考算法，不能直接把其节点布局当作 GPU BVH。
后续若采用第三方 BVH 库，应在实际构建时间或求交性能形成瓶颈后再选择，首版不新增此依赖。

第一版选单 compute 内核完成一条路径（megakernel），每次只派发一小批像素。three-gpu-pathtracer
当前默认的 wavefront 把路径拆成队列和多个 kernel，适合作为后续优化参考；先保留材质/求交函数边界，
确认分支发散或批次时长确实成为瓶颈后再拆队列。tile 预算限制工作量，不能保证固定毫秒数。

## PBR 兼容边界

复用 [MaterialAsset](../../three_d/src/asset/material.rs)、[ModelAsset](../../three_d/src/asset/model.rs) 和
[TextureAsset](../../three_d/src/asset/texture.rs) 的数据合同，不复制一套项目资产格式。

- BaseColor/Emissive 为 sRGB，MR/Normal/AO 为线性；粗糙度取 G、金属度取 B，法线贴图为正 Y。
- 路径追踪已经计算真实间接遮挡，默认不额外乘光栅 AO 贴图压暗结果；导入诊断说明这一策略。
- 命中法线、逆转置、负缩放、切线手性和 double-sided 必须一致。缺法线使用面法线；无法正确建立切线基时明确拒绝法线贴图或报告降级。
- Alpha Mask 要在相机、反弹及阴影射线上一致处理。Alpha Blend 不能解释为玻璃折射；Unlit/MatCap 也不能自动当物理 BSDF。
- 当前正式材质没有 transmission、IOR、clearcoat 等字段。以后实验玻璃时先用 arena 私有参数和内置样例，正式资源格式扩展单独审阅。
- 当前规范纹理为 RGBA8，HDR 环境采用实验独立的浮点输入；不能把已有光栅预滤波 IBL 当成原始环境重复积分。
- 世界变换用既有 f64 数据，选定固定场景原点后再上传 f32；不随观察相机移动重复烘写几何。奇异矩阵和极端范围在准备阶段拒绝。

## 最小组织

```text
只读 GLB / 规范资源 / 内置场景
              ↓ 适配与校验
不可变 TraceScene（几何、实例、材质、贴图、灯光、环境）
              ↓ CPU BVH / GPU 打包
PathTracer（追踪、累积、显示映射、线性结果）
        ↙                         ↘
EUI 交互预览                  无窗口 RenderJob
                               ↓ 异步读回与图片输出
```

建议仅一个实验包，内部按职责分模块，不先建立一组新框架：

```text
arena/raytrace/
  README.md
  Cargo.toml / Cargo.lock        审阅后开发时再创建
  src/lib.rs                     核心接口
  src/input.rs                   TraceScene / TraceMaterial / Camera
  src/prepare.rs                 校验、BVH、GPU 数据准备
  src/tracer.rs                  GPU 管线、累积、显示映射
  src/job.rs                     进度、取消、读回、作业状态
  src/adapters.rs                Cell 资源与 GLB → TraceScene
  src/app.rs / main.rs           EUI 组合与入口
  src/bin/headless.rs            同一核心的无窗口入口
  shaders/                      求交、材质、追踪、显示
  ui/                           EUI XML/CSS
```

核心接收冻结输入、相机、采样设置和设备/编码器，不读取 Widget、窗口、ProjectSession 或文件路径。
窗口宿主与无窗口宿主拥有提交和 poll；核心不偷偷建第二个 Device，不在内部自动保存作品。

接口语义保持简单：`prepare(input)`、`reset(camera, settings)`、`encode_batch(budget)`、
`progress()`、`request_readback()`、`cancel()`。这些是设计中的职责名，不是已经存在的 API。
相机/材质/光照/分辨率变化要清空累积；仅曝光变化重做显示，增加目标样本数可继续已有累积。

## EUI 界面

采用现有深色风格，左侧大画面、右侧一个参数面板，上方一排操作，下方一行状态。
不需要完整编辑器的资源树、多文档和复杂停靠。

- 顶部：内置样例、打开 GLB、开始/暂停、重置、导出。
- 参数：采样预设、目标 SPP、光路、环境旋转/强度、曝光；材质球样例增加金属度和粗糙度。
- 状态：加载/BVH/采样/读回阶段、SPP、耗时、资源量和错误。SPP 表示每像素样本数，不是帧率。
- 拖动相机时降低采样分辨率，停止后重置正式分辨率累积；明确区分预览和最终输出。

拟定起点：快速 64 SPP、标准 256、精细 1024；总反弹 6、漫反射 4、光泽 4，3 次后概率终止。
这些是待实测的配置起点，不是完成时间或质量承诺。Clamp 默认关闭；它减少极亮噪点也会引入能量偏差。
首版不以模糊/降噪掩盖错误，后续降噪可插拔并保留原始结果对照。

复用 `eui_winit::EuiApplication`、`eui_components::ImageViewport` 和现有外部图像合成。
现有 [ExternalImageTarget](../../render/src/ui/external_image.rs) 无 STORAGE_BINDING：compute 写自己的
HDR 累积，再通过 render pass 写 EUI 显示目标，输出遵循显示变换后的线性预乘颜色，避免重复 gamma。

## 后台预览和烘焙的预留

`RenderJob` 持有冻结输入、相机/目标、分辨率、采样、seed、generation 和取消状态；按准备、采样、
读回、完成/取消/失败推进。同一核心用于 GUI 和 CLI，从首版就证明不需要隐藏窗口。

GLB 解码、BVH、HDR 分布和 atlas 打包在 Native 有界 CPU worker 上执行，阶段间检查取消与 generation。
Web 的 `spawn_local` 不代表后台线程，实际 Worker 或分片让出需单独验收。GPU 进度区分已编码、已提交、
已完成；不能仅凭 `encode_batch` 返回就增加完成 SPP。旧 generation 的完成只用于资源回收。

后台不是“把 GPU 提交放进线程”即可：长 dispatch 仍会阻塞同 GPU 的其他工作。需要短批次、有限在途任务、
主界面优先、批次间响应取消，已经提交的 GPU 工作保留资源直到完成。现有上传字节预算不能代替 GPU 时间预算。
GUI 的 `encode_gpu_frame` 依赖可绘制 surface，窗口最小化/无窗口续算必须用独立作业驱动。

将来模型/材质缩略图缓存键包含资源及依赖版本、相机、灯光、材质覆盖、采样和渲染器版本；编辑发生后，
旧任务可完成清理但不能覆盖新结果。派生预览缓存不进入作者 Undo；正式资产读取继续由授权快照适配层提供。

烘焙以后复用求交与积分核心，另加 UV texel → 表面位置/法线的入口，输出 AO、辐照度或指定通道，
而不是导出相机截图。必须明确无重叠 UV、UV 集、padding/dilation、背面与自相交、烘焙空间及输出语义。
已有 UV0–3 不代表有合格 lightmap UV；自动展开与 xatlas 等依赖留到烘焙阶段评估。
烘焙保存线性结果，不应用显示 tone mapping；将结果写成项目资产时才通过 Project Command。

## 依赖与隔离

| 依赖 | 用途与建议 |
| --- | --- |
| `wgpu 29.0.4`、WGSL、`bytemuck 1.25.2` | Compute、buffer 布局与 GPU 提交；沿现有锁定版本 |
| `math`、`cell_3d` | 数学、规范模型/材质/纹理与已验证 CPU 解码 |
| `render` | 设备域、资源记账、UI 外部图像与相机基础；实验依赖正式模块，禁止反向依赖 |
| `eui`、`eui_components`、`eui_winit`、`cell_graphics` | 界面、视口、窗口宿主和显示接线 |
| `cell_3d_tools` | 可选 GLB 接入，使用已有有界 SourceResolver/BlobSink；不经 Project 发布 |
| `image 0.25.10` | PNG 与实验 HDR 读入的 feature；EXR 后续再启用 |
| `pollster 0.4.0`、`rfd`、日志/错误工具 | Native 初始化、文件选择、诊断；阻塞等待仅用于初始化或独立 CLI |
| 暂不新增 | three.js、three-mesh-bvh、OptiX、Embree、OIDN、xatlas、另一套数学库 |

本轮只新增本目录文档。开发阶段按“现有项目零改动”的要求，优先采用本目录独立 Cargo workspace 与
局部 lockfile，通过 path 复用正式 crate；直接依赖放实验 workspace.dependencies，版本与根 lock 对齐，
锁文件解析后检查共同包不意外升级。根 Cargo.toml 不自动注册新成员，正式集成时另行审阅。
实验 workspace 显式设置 resolver 3；正式 crate 的 `workspace = true` 仍按原所属 workspace 解析，
根 lockfile 不会自动约束实验解析。开发第一步先确认 manifest/metadata、共同依赖版本和 feature 合并，
之后再编译；不能为通过构建擅改共享模块。

GPU 能力启动时检查：compute、storage buffer/texture、工作组、绑定数量、尺寸与单 buffer 限额。
不依赖 bindless、浮点原子、ray query 或 timestamp 扩展；没有 timestamp 时只报告 CPU 提交/整体耗时。
复用 [DeviceResources 与预算](../../render/docs/device-resources.md)，保留 consumer lease 和在途 pins。
所有预算在分配前校验，先以小场景、512px 输出验收，再逐步提高；不预先承诺大型 CAD 场景吞吐。

## 实施顺序与验收

1. **核心正确性**：内置球体/平面/三角网格；BVH 对照暴力求交，法线/深度诊断，渐进累积与重置。
2. **PBR 效果**：材质球、Cornell Box、金属/粗糙度、面积软阴影、色溢出、HDR；接入 MIS、Mask 和规范材质。
3. **试炼可用**：EUI 参数、相机交互、自包含 GLB、错误与取消、PNG；同输入和 seed 验证 tile 调度一致。
4. **离屏复用**：无窗口模型/材质出图、异步读回、预算与旧结果隔离；之后才评估正式接入、玻璃/降噪和烘焙。

每阶段分别检查算法、性能和实际像素。与 Blender 对照时固定相机、材质、灯光与颜色管理；
比较提高 SPP 后的误差趋势，不要求不同积分器像素逐点一致。验证 HDR/法线/MR 色彩空间、镜像实例、
Mask 阴影、小亮光源、曝光不重采样、取消不复活旧图、资源释放与后台对 UI 的真实影响。
FPS、GPU 时间和收敛时间分别报告；低噪声不自动等于物理正确。

成熟后建议将追踪核心移入 `render::pathtrace`，由可选 Cargo feature 开启；样例、EUI面板、文件选择
和作业产品编排留在上层。正式渲染模块不依赖 arena。此次设计不批准或实施这个后续提取。

## 参考与核查范围

已直接分析两个项目的实现，固定上游源码版本与逐项取舍见 [源码参考分析](source-analysis.md)。
其中尤其吸收统一 BSDF/PDF、环境重要性采样、独立路径状态、统一 Mask 求交和烘焙入口；
发光网格主动采样由实验补充，阴影查询可简化为有界 any-hit。首版仍保持上面的范围。

- [three-gpu-pathtracer](https://github.com/gkjohnson/three-gpu-pathtracer)：参考 BVH、渐进采样与 PBR 的组织思路；检索时 main README 已采用 WebGPU 路径。
- [项目 API](https://raw.githubusercontent.com/gkjohnson/three-gpu-pathtracer/main/src/webgpu/API.md)：参考 reset、采样预算、输出、降噪可插拔边界；不将 npm/three.js 作为 Rust 依赖。
- [交互示例](https://gkjohnson.github.io/three-gpu-pathtracer/index.html)：已读取页面入口，其 GPU 运行效果和性能本轮没有实测。
- [Cycles Light Paths](https://docs.blender.org/manual/en/latest/render/cycles/render_settings/light_paths.html)：参考分项反弹、透明穿越与降噪偏差的控制语义，首版不复刻完整 Cycles。
- [wgpu 29.0.4 feature 源码](https://docs.rs/crate/wgpu-types/29.0.4/source/src/features.rs)：硬件 ray query 范围以锁定版本核对，不按最新 docs.rs 默认版本假定能力。
- 本地复用入口：[规范 CPU 解码](../../three_d/src/asset/verified_decode.rs)、[三维投影](../../three_d/src/projection.rs)、[EUI Host](../../eui_winit/src/lib.rs)、[现有离屏读回](../../frontend/asset_preview/src/asset_thumbnail.rs)。

本轮仅为资料和源码分析。Compute 能力、画质、速度、WebGPU 运行与烘焙质量均留待实现后的实测。
