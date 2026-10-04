# Raytrace 源码参考与取舍

本页支撑 [总体设计](design.md)，只记录源码分析和拟采用方案，没有实现或性能验收。
分析日期：2026-10-03。Cell 基线：`778e68cb`。

## three-gpu-pathtracer

已获取并直接读取上游代码，固定版本为
[`368f45e512241cd9f0be157a14297224954037f3`](https://github.com/gkjohnson/three-gpu-pathtracer/tree/368f45e512241cd9f0be157a14297224954037f3)。
当前 `src/webgpu` 是实际 compute 实现，已经默认使用 wavefront；不能按旧版 WebGL 路径理解它。

| 已读源码 | 实现事实 | 对 Raytrace 的取舍 |
| --- | --- | --- |
| [WebGPUPathTracer.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/WebGPUPathTracer.js) `setScene / useMegakernel / reset` | 几何构建 MeshBVH，场景构建 TLAS；支持两类后端与输出后处理；场景 BVH 准备是同步调用 | 保留场景准备、追踪与显示三层；Cell 中 CPU 准备放 worker，避免 UI 被大网格阻塞 |
| [MegaKernelPathTracer.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/MegaKernelPathTracer.js) 与 [PathTracerMegaKernel.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/compute/PathTracerMegaKernel.js) | tile 预算、每像素样本数、一线程走完一条路径；浮点累积目标 ping-pong 避免 rgba32float 读写限制 | 首版采用单内核；直接使用独占像素的 storage buffer 累积，显示阶段再转图像，减少整图复制 |
| [WaveFrontPathTracer.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/WaveFrontPathTracer.js) | 持久路径槽、待采样像素队列、材质与求交分阶段、队列长度转间接 dispatch；统计 min/max/avg SPP | 借鉴任务状态和预算思路；队列/压缩/间接 dispatch 留到后续性能阶段，不在首版引入完整调度体系 |
| [GltfCompliantMaterial.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/materials/GltfCompliantMaterial.js) `bsdfSample / bsdfEvalPdf` 与 [ggx.wgsl.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/nodes/ggx.wgsl.js) | 采样方向再调用共同 eval/pdf，混合 PDF 计入各材质分量；GGX 可见法线采样。当前材质还包含 EON、能量补偿与多层扩展 | 首版缩为 Lambert + 各向同性 GGX；保留 sample/eval/pdf 的一致性，不照搬庞大的材质字段和 TSL 生成层 |
| [EquirectHdrInfoNode.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/EquirectHdrInfoNode.js) `getPixelWeight / sampleEnvDir / getEnvDirPdf` | 环境 CDF 权重包含纬度 sin(theta)，采样与查询使用相同方向 PDF | HDR 重要性采样采用这一成对结构；特别验证极区、旋转、零能量环境和亮点，不能只按贴图亮度均匀抽像素 |
| [PathtracerBVHComputeData.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/nodes/PathtracerBVHComputeData.js) `raycastFirstHit / writeMaterialsBuffer` | 属性/材质/实例打包；贴图描述携带 UV 通道、wrap、变换；求交候选阶段执行 alphaTest | 相机、反弹与阴影共享 Mask 判定。材质表只保留 Cell 已支持字段，Rust/WGSL 显式对齐；CPU BVH 算法与布局自行适配 |

### 需要主动改进的地方

1. **发光网格采样。** 所读单内核对材质 emission 直接累加，NEE 选择集合是解析灯光与环境。
   Raytrace 把发光三角形加入光源分布，并让“主动选光”与“BSDF 命中发光面”使用一致的选择概率和立体角 PDF，
   避免小面积发光物只能靠偶然命中。相机直接看到发光面保持全权重；点光/方向光等 delta 光源单独处理。
2. **阴影查询。** 上游 [TraceShadowRayKernel.js](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/src/webgpu/compute/wavefront/TraceShadowRayKernel.js)
   复用 first-hit，底层已处理 Mask；当前注释所说的欠缺是部分透明/透射阴影。首版只需 Opaque/Mask，
   可在通过 Mask 判定后用 any-hit 提前结束，不引入玻璃彩色阴影。
3. **随机流与任务隔离。** 随机数由像素、完成样本号、seed 派生，避免改变 tile 大小就改变采样序列。
   场景 generation、有限在途提交、取消后的资源保留与旧结果丢弃由 Cell 作业层明确管理。
4. **诊断优先。** 上游包含 filter glossy 和 clamp。首版都默认关闭，先暴露原始 HDR、法线、直接/间接光结果；
   减噪参数后来作为明确会引入偏差的选择，不能用它们掩盖错误 PDF 或重复能量。

以上“改进”是针对 Cell 的拟议设计，尚无运行数据证明它比上游更快或误差更低。

## Blender Cycles

固定读取版本为
[`3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5`](https://github.com/blender/blender/tree/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5)。
重点是 `intern/cycles` 的积分实现。

| 已读源码与函数 | 实现事实 | 对 Raytrace 的取舍 |
| --- | --- | --- |
| [path_state.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/integrator/path_state.h) `path_state_next / path_state_continuation_probability` | 总反弹、各类散射、透明穿越分开计数；最小深度后按 throughput 决定继续概率 | 只保留 ray、throughput、radiance、随机状态、已支持散射计数、上一段 PDF/delta 标记；不复制完整旗标体系 |
| [intersect_closest.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/integrator/intersect_closest.h) `integrator_intersect_terminate` 与 [shade_surface.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/integrator/shade_surface.h) `integrate_surface_terminate` | 抽样终止与存活概率补偿相配合，发光命中的贡献需要在终止逻辑中保留 | 硬反弹上限和 Russian roulette 分开；延续路径除以存活概率，不能因提前退出漏掉本次 emission |
| [bsdf_microfacet.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/closure/bsdf_microfacet.h) `microfacet_ggx_sample_vndf` | GGX 包含可见法线抽样、评估与 PDF，以及更多 Fresnel/能量补偿参数 | 对照各向同性 GGX 的数值语义，首版不移植全部光谱、薄膜和查表结构 |
| [shade_surface.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/integrator/shade_surface.h) `integrate_surface_direct_light / integrate_surface_emission` 与 [mis.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/sample/mis.h) `power_heuristic` | 直接选光与 BSDF 续射两条采样策略配合，命中 emission 同样参与 MIS | 将光源选择概率、方向 PDF、delta 情况和 emitter 命中权重作为一个合同；首版不做 Light Tree、MNEE 或 path guiding |
| [bsdf_transparent.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/closure/bsdf_transparent.h) `bsdf_transparent_sample` | 透明事件沿原方向继续，路径状态不把它当普通散射 | 首版 Mask 在求交过滤并有独立安全预算，保留之前的 MIS 上下文；Blend/介质折射后续另做，不能将三者混同 |
| [init_from_bake.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/integrator/init_from_bake.h) `integrator_init_from_bake / bake_jitter_barycentric` | 由 texel 对应图元和重心坐标建立表面采样初态，后续复用积分逻辑 | 未来增加 SurfaceSample，与 CameraSample 共享积分；UV 展开、cage、selected-to-active 和全部 bake pass 不进入首版 |

另外阅读了 [svm/closure.h](https://github.com/blender/blender/blob/3a8dfe8e58d9a6bdbbd2812e8d5aa1169749d5a5/intern/cycles/kernel/svm/closure.h)
中 Principled 的材质分层处理。它适合帮助理解层间能量衰减，但当前 Cell 只映射已有 metallic-roughness
合同，首版不接入 SVM/OSL，不声称支持完整 Principled。

### 收敛成一个简单核心

```text
输入采样（先相机，将来表面）
  → 有界 BVH 求交 / Mask 过滤
  → 累加命中发光或环境，并处理 MIS
  → 选灯、计算 BSDF/PDF、投射阴影，累加直接光
  → BSDF 采样、更新路径权重
  → 更新反弹数 / 概率终止与权重补偿
  → 下一段路径
  → 写入线性 HDR 累积
```

这是拟议的实现分解，不代表照搬 Cycles 的 kernel 调度顺序。无需引入 Blender 应用、全部设备后端、
体积、毛发或材质节点系统，即可保留后续预览和烘焙真正需要的边界。

### 源码许可记录

本次读取的 `integrator/path_state.h`、`shade_surface.h`、`intersect_closest.h`、`init_from_bake.h`
及 `svm/closure.h` 文件头声明 Apache-2.0；`closure/bsdf_microfacet.h`、`bsdf_transparent.h` 和
`sample/mis.h` 声明 BSD-3-Clause，并保留 Open Shading Language 来源署名。
后续若翻译或改写具体实现，逐文件保留来源、版本、许可与修改记录；不能用整个仓库的概括替代文件声明。

## 如何进入实现

- 阅读结果转成小模块和可验证的数值合同，保留来源文件与固定 commit；避免直接搬入上游应用生命周期。
- Rust 管准备、资源与调度；WGSL 管求交、BSDF、光源采样与积分。相同 BSDF/PDF 用于 NEE 和路径延续。
- 先构建暴力求交、简单积分器与标准场景作为对照，再接 BVH/MIS；先验正确性，之后决定是否采用 wavefront。
- three-gpu-pathtracer 的根 [LICENSE](https://github.com/gkjohnson/three-gpu-pathtracer/blob/368f45e512241cd9f0be157a14297224954037f3/LICENSE)
  为 MIT；后续若实际移植代码，保留相应版权与许可文本。本轮未复制上游代码进入 Cell。
