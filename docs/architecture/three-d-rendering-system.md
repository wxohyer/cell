# Cell 现代三维渲染、材质与高斯泼溅设计

日期：2026-09-08。状态：**详细设计提案；本文类型、pass 和效果尚未实施**。
主方案见[三维资源与运行体系](three-d-asset-system.md)，事实基线见
[源码审计](../history/three-d-system-audit-2026-09-08.md)，推进顺序见
[实施与验收计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-plan.md)。课件气流/火焰/水见
[特效与流体设计](three-d-effects-system.md)。旧三维实验直接退役，不要求旧API或旧画面兼容。

> 2026-09-15 源码复核：本文是早期目标提案，以下“现有 render::graph / Playground”和 three_d/effects“拟建”的基线描述已过时。
> 当前固定渲染入口、已实现能力与问题见[本次审计](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-audit-2026-09-15.md)，
> 收敛后的逐提交路线见[整合实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)。目标能力不等于已实施能力。

## 1. 设计取舍

目标是在 Mac 本地编辑、Web 交付和后续 Windows 上使用同一份 Cell 资源，
按设备能力配置效果与质量。采用 **Forward+ 主线、基础 Forward 降级、资源依赖图编排**；
先做好正确的 PBR、光照、色彩、透明与资源管理，再增加高级效果。
Deferred、高质量 GI、路径追踪作为后续 renderer/feature，不同时首发三套实现。

“像 Unity 渲染管线”具体指：可保存的管线配置、质量档、可注册渲染特性、受验证的 pass
依赖和可观测资源生命周期。借鉴 Unity 的资源声明与执行分离、无用 pass 剔除和临时资源
复用，但实现以 wgpu 的能力为准，见 [Unity URP Render Graph](https://docs.unity3d.com/6000.0/Documentation/Manual/urp/render-graph-introduction.html)。
Blueprint 负责行为编排；材质图和 Render Graph 有自己的类型/效果约束，不复用行为图执行器
来逐像素解释 shader，也不把 GPU pass 当作任意可调用蓝图节点。

现有 `render::graph` 是顺序 pass 容器，ForwardPass 尚为占位；真正绘制发生在 Playground。
现有 shader 的近似高光、天空盒和灯光字段不构成完整 PBR/IBL/阴影。
本设计删除这些原型后建立正式入口；保留已验证的EUI painter order、纹理版本和SVG/MSAA契约。
不迁旧Playground/UI叠层、旧StandardMaterial或单pass实现作为兼容层。

## 2. 所有权与帧输入

| 位置 | 负责 | 不负责 |
| --- | --- | --- |
| `cell_3d` | 材质/相机/灯光/高斯语义、场景实例、Pose、稳定引用、运行快照 | wgpu 对象、源格式解析、项目保存 |
| `cell_3d_tools` | 贴图 mip/压缩、环境预过滤、网格/动画加工、高斯分块与离线校验 | 帧内绘制或私自修改项目 |
| `render::core/graph` | 设备与 surface、能力协商、图编译、通用 GPU 缓存、帧生命周期 | 三维作者状态和 Widget 状态 |
| `render::three_d`（拟建） | GPU scene、可见性/批次、材质编译、mesh/skin/splat pass、后处理 | glTF/FBX 路径导入、修改 SceneDocument |
| `render::effects`（拟建） | 选定GPU backend的模拟状态、compute和粒子/体积/液面绘制 | 课件墙钟、独立业务状态、作者资源提交 |
| `render::ui` | UI mesh/atlas/图标编码与最终合成 | 让场景曝光和后处理改变编辑器文字颜色 |
| app / viewport host | 项目与运行实例组合、视口尺寸/输入、帧调度、工具任务 | 另造 CPU/GPU 资源权威 |

`SceneRenderSnapshot` 是不可变资源视图和本帧派生数据：snapshot/scene-instance ID、
紧凑实体索引、当前世界矩阵与采样时间、bounds、共享 mesh/material 引用、skin palette、
morph weights、灯光、相机、环境、高斯实例与 pick ID 映射。
稳定作者 ID 只在映射边界解析，不在每个 draw 或 shader 中做字符串/目录查询。
避免每帧 clone 全文档或全 mesh：共享不可变大块数据，提交带 generation/revision 的变化区段。
速度与时域效果所需的“上一帧”由 render 按 view + instance generation 保存，
对应该 view 上一次成功渲染的 Transform/skin/morph 状态，不能直接等同上一次模拟 tick。
新增/重现实体、资源拓扑变化或实例代次变化均使对应历史失效，避免跳帧/多视口产生错误速度。

拟定职责入口如下，不是已存在 API：

```text
SceneRuntime.tick(commands, time) -> SceneRenderSnapshot
Renderer.prepare(snapshot, views, device_profile) -> PreparedFrame
RenderGraph.compile(pipeline_definition, view_signature, feature_registry) -> CompiledGraph
Renderer.encode(compiled_graph, prepared_frame, external_targets, encoder)
Host.submit_and_present()
```

CPU 几何始终为局部坐标；实例只上传 Transform/参数，多个实例共享 GPU mesh/texture。
mesh GPU key 含资源 Revision、sub-id、cook key、vertex layout 和 device generation；
材质 pipeline key 含 shader revision、结构特性、顶点布局、attachment 格式、sample count、
depth/blend/cull 状态。普通颜色/粗糙度参数变化只更新数据，不创建新 pipeline。

## 3. 配置资产、注册特性与能力解析

`RenderPipelineDefinition` 拥有 schema/version、renderer family、quality profiles、feature
列表和有类型参数；序列化所有权在 render 的配置层，项目接入通过上层 Adapter。
Scene 仅引用配置资产/质量选择，cell_3d 不反向依赖 render。建议使用已有
`AssetKind::Custom("cell.render_pipeline")` 和独立 schema/DomainAdapter，
同步依赖发现、复制与迁移，不能放成项目不认识的任意旁路文件。

建议配置层次：Project 默认 → Scene 指定 → Camera 允许字段 → 临时编辑器预览覆盖。
按固定优先级解析为一份不可变 `ResolvedPipelineConfig`；预览覆盖不自动修改资产。
Inspector 展示“请求值、实际值、降级原因”；编译失败保留上一个完整有效配置。

```text
PipelineDefinition {
  schema_version, renderer: forward_plus,
  profiles: { interactive, quality, constrained },
  hdr_working_space, output_transform,
  shadows: { enabled, atlas_budget, cascades, filter },
  lighting: { clustering, ibl, reflection_mode },
  antialiasing: { mode, sample_count }, render_scale,
  features: [{ stable_feature_id, version, enabled, typed_settings }],
  budgets: { transient_gpu_bytes, resident_gpu_bytes, upload_bytes_per_frame }
}
```

`RenderFeature` 注册表由程序构建时注册已知实现：稳定 feature ID、版本、参数 schema、
需要的逻辑资源/设备能力、插入点、输出与代价估计。先开放参数、开关和受约束顺序；
不是第一版就允许项目运行任意 Rust/WGSL 或读写未知纹理。
长期支持材质图/自定义 shader 时需专门编译器、布局验证和失败回退，不绕过此契约。

`DeviceProfile` 按实际 features、limits、格式可渲染/可采样/可过滤能力、MSAA、
storage binding、indirect、时间戳等计算，不能按操作系统名称硬编码支持。
请求特性分为 required（不满足则明确不可运行）和 optional（按规定路径降级）。
编译结果列出启用/禁用 pass、shader 变体、预计内存和所有降级理由。

| 档案 | 目标能力 | 降级原则 |
| --- | --- | --- |
| Portable | WebGPU / native 的已验证交集；PBR/Unlit/MatCap、有限灯光、IBL、基础阴影 | 受限设备用 basic forward、较小纹理/阴影和简单 AA |
| Quality | Forward+、更高阴影质量、TAA/SSR/AO、复杂材质、更多驻留数据 | 根据每项实测能力启用，保留逐项回退 |
| Constrained | 较低分辨率、可见几何/纹理和灯光预算、较低 SH 阶数 | 允许减少效果；必需语义不能用无提示空画面替代 |
| Experimental | Deferred、GPU-driven 高级路径、硬件光追/离线积累 | 独立能力和验收，不能变成 Mac/Web 必需依赖 |

GPU 能力以 Cargo 锁定的 wgpu 及实际 DeviceProfile 为准；ray query、mesh shader 仍须显式能力探测和独立验收。
ray query 的实现平台列表为 Vulkan，不应因为 Mac 硬件有相关能力便承诺当前 Metal 路径可用。
WebGL2 是另一套受限档案，当前不能计为完整三维 fallback。后续 GPU 能力变化重新核实，
不为开启实验效果顺带升级全工作区依赖。

## 4. 真正的资源依赖 Render Graph

pass 声明资源读/写用途、attachment load/store、格式/sample count、尺寸表达式、
subresource 范围和外部副作用。资源句柄有 graph generation 和版本：写入产生新版本，
消费者必须读指定版本，不能靠插入顺序猜测。history 是显式的前帧输入/本帧输出，
不会在单帧图中制造反馈环。

编译器依次进行：

1. 展开已启用 feature，解析 view 尺寸/能力和资源描述。
2. 验证 producer、读前初始化、资源类型、sample/format/usage、非法同 pass 读写、
   互相冲突的写者和环；surface/history 等外部输入也要验证归属与生命周期。
3. 从最终显示、readback 和标记副作用的 pass 反向求可达性，剔除无消费结果。
4. 拓扑排序并分析生命周期；在兼容描述与 GPU in-flight 生命周期允许时复用资源对象。
5. 生成执行计划和诊断；pass 合并只在 attachment/负载规则允许时作为后续优化。

wgpu 负责底层同步与安全验证；Cell 图负责逻辑依赖和资源用途。
“纹理对象池复用”不等于已实现跨平台 heap alias、手工 barrier 或多硬件队列调度。
资源释放必须晚于相关 GPU 提交完成；导入的 surface/持久资源不归临时池回收。

图结构/尺寸/质量/设备变化时重新编译；普通帧只更新 draw data、资源绑定和参数。
pipeline 异步准备期间保持上一份可用画面/明确加载状态，不逐帧同步编译 shader。
设备丢失时使全部 device generation 失效，从 CPU/cooked 缓存恢复，旧 handle 不再可用。

## 5. 渲染顺序、视口与 UI 合成

下图是全功能目标模板；D3 首批只启用其中已验收的子集。Depth/Cluster/Velocity/后处理
按配置和依赖存在，Gaussian 的显示色彩分支见第 8 节。

```mermaid
flowchart TD
    Snapshot[场景快照和共享资源] --> Prepare[可见性 LOD 动画上传]
    Prepare --> Shadow[阴影图]
    Prepare --> Depth[可选深度 速度]
    Prepare --> Cluster[可选灯光分簇]
    Shadow --> Opaque[HDR Opaque 和 Mask]
    Depth --> Opaque
    Cluster --> Opaque
    Opaque --> Sky[天空与环境背景]
    Sky --> Transparent[透明和已支持的折射]
    Transparent --> Temporal[可选时域重建与 HDR 后处理]
    Temporal --> ToneMap[曝光与显示变换]
    ToneMap --> Captured[捕获型高斯颜色合成]
    Captured --> Overlay[选中轮廓与 Gizmo]
    Overlay --> UI[EUI 有序合成与显示]
    Prepare --> Picking[独立 ID 和深度拾取]
```

首版 depth 约定和比较函数全管线一致；若采用 reversed-Z，须同时覆盖阴影以外的
投影、天空、深度采样、拾取和重建，不能各 pass 自行选择。Shadow depth 有独立明确契约。
MSAA 有显式 resolve；TAA 需要 jitter、velocity、history rejection 和 camera cut 检测。
首版 AA 档案互斥选择 Off / MSAA + 可选 FXAA / TAA，未经验证不叠加成任意组合。
天空、透明、morph/skinning 的历史数据不齐时不得假装 TAA 正确。

每个 camera/view 有独立 target、projection、曝光和历史帧；resize、camera cut、
投影/质量变化、依赖大幅变化都会按规则重置历史。多视口共用资产驻留，不共用错误的
TAA/曝光 history。Scene View 与 Game View 可以用不同临时预览配置。
缩略图采用固定相机/光照/种子和独立 view，不改变正在编辑的场景相机。

Viewport 输出已经过场景显示变换的纹理，作为 EUI 图像在原 painter order 中合成。
编辑器 UI 不参与场景 Bloom、TAA、曝光和 tone map。EUI 要提供向调用方 encoder 和
attachment 编码的入口，现有自行 submit 的便利入口可以包装它；不要双 Clear 或双 submit。
3D 按材质批次排序不允许越过 UI 绘制顺序。

拾取采用整数 ID target + 帧映射 + 异步 readback，检查 view/frame/instance generation，
避免镜头或场景变化后选择错误对象。Mask 使用同样裁剪规则，Blend 使用单独可解释阈值；
不可选物体、Gizmo 和高斯代理要有优先级规则。精确三角命中/表面法线可再用 CPU 加速结构细化。

## 6. 材质语义、正确性和逼真路线

`MaterialAsset` 使用有类型的模型描述，公共字段是 alpha mode、cull/double-sided、
纹理绑定、稳定参数 ID、默认值与范围。GPU layout 是派生物。
`TextureBinding` 明确 AssetRef、UV set、UV transform、sampler、颜色/数据用途和通道选择，
不将 AO、MR、normal、emissive 因方便绑定而混成一个没有来源语义的索引。

| 材质/效果 | 设计内容 | 阶段 |
| --- | --- | --- |
| Unlit | 基色/贴图、自发光语义、alpha/cull；走统一显示流程 | D3 |
| MatCap | 独立 MatCap 模型与编辑器全局预览覆盖；视空间映射、颜色空间、tint、normal | D3 |
| Standard PBR | metallic-roughness、GGX microfacet、Fresnel/几何项、能量守恒、normal/AO/emissive | D3 |
| IBL / 阴影 / HDR | 漫反射辐照、预过滤镜面环境、BRDF LUT、方向光阴影、统一曝光/显示变换 | D3 |
| Clearcoat / Sheen | 多层能量分配和相应贴图；不能只加额外高光 | D8 |
| Transmission / Volume / IOR | 厚度/吸收、折射路径与透明排序；薄片和体积明确区分 | D8 |
| AO / SSR / TAA / Bloom / DOF | 按依赖逐项加入；屏幕空间信息缺失与历史伪影有可见诊断 | D8 |
| GI / 路径追踪 | 光照缓存/探针、烘焙数据先行；硬件光追是独立能力实验 | D9 |
| 卡通/描边/科学可视化 | 独立材质或 RenderFeature，复用资源与拾取 | 按产品需求增量 |

首版细节：Opaque/Mask 写深度且不 alpha blend，Blend 深度测试但通常不写深度，
透明对象按视图排序并报告相交物体的近似；双面材质处理面向和法线。
源 glTF 的无材质缺省值、UV/sampler、alpha cutoff、独立 AO/emissive 贴图必须正确。
缺切线时按声明策略生成；normal map 方向转换与负缩放的 tangent handedness 一起验证。
纹理 mip 必须按用途处理，色彩贴图的滤波不能在错误颜色空间直接平均。

以 linear Rec.709/sRGB primaries HDR 工作空间起步，统一在输出做曝光/色调映射；
source 为 sRGB 的 base/emissive 解码到线性，数据纹理不做 gamma 转换。
天空盒亮度和环境光照分开控制，不能因为背景好看就自动产生正确 IBL。
灯光明确 lux/candela 等单位与衰减约定，环境强度/曝光保持可预测；
先支持可复现 SDR 输出，广色域/HDR 显示需要单独端到端验收。

MatCap 贴图包含捕获的材质外观，默认不再叠加动态灯光/IBL。阴影投射可由几何参与独立
Shadow pass，是否接收附加阴影必须显式定义。预览覆盖不改原材质资产；
MatCap 不提供可重新打光的真实 PBR 参数，参见 [Three.js MatCap 定义](https://threejs.org/docs/pages/MeshMatcapMaterial.html)。

真实感的验收同时控制模型尺度、法线/切线、贴图质量、灯光、环境、曝光、阴影与抗锯齿。
以固定测试场景和参照图评估，不能用效果开关数量或材质结构体字段数代替画面质量。
材质图的后续编译产物可以共用这些 shading models，参数变体与结构变体分开，
每个档案设 variant 上限、预热清单和缺失变体回退，避免组合数量失控。

## 7. 性能、缓存与诊断

资源驻留按 CPU/cooked/GPU 分级。GPU Cache 追踪共享 mesh/texture/palette、
bind group/pipeline、临时目标和历史图像；预算包含峰值 scratch 与 in-flight 资源。
可见性/LOD 先做 CPU frustum + 距离/屏幕误差，之后加入 occlusion、GPU culling、
indirect 等可选路径，保持同一可见结果契约。
Forward+ 限制每 cluster 灯光和索引容量；溢出有计数与明确选取/降级，不能越界或静默丢灯。

至少暴露：实际 pass 图、每 pass 分辨率/格式、提交批次、visible instances/triangles、
resident/peak/transient/upload 字节、shader 编译和 cache miss、灯光/阴影预算、
TAA history reset、缺失资源及能力降级。
支持 GPU timestamp 时显示 GPU 时长，否则显示有口径的 CPU 提交时长，二者不混写为 GPU ms。
GPU readback 限定帧/资源和字节预算，capture 本身的耗时与正常帧分别记录。

性能门禁从具体硬件、viewport 像素和 fixture 出发，记录冷加载、热加载、P50/P95 帧时、
输入响应和峰值工作集。60 fps 可以是交互档目标，不能在未测硬件/场景上承诺。
首个共享性门禁：同一模型 1000 个实例只有一套几何/贴图；只改 Transform 不重传几何。

## 8. 高斯泼溅：独立资源与受约束的混合渲染

高斯是一类捕获场景表示；训练算法留在外部离线工具。Cell 首期负责导入、检查、摆放、
裁切、显示、拾取和流式加载，后续再单独评估编辑/训练。
研究背景见 [3D Gaussian Splatting 原始论文](https://repo-sam.inria.fr/fungraph/3d-gaussian-splatting/)。

截至本次核查，Khronos 主分支的 `KHR_gaussian_splatting` 标记为已 ratified；
不能沿用 2026 年 2 月新闻中的 RC 状态。该规范规定位置、旋转、尺度、不透明度、SH，
并显式描述 kernel、颜色域、投影和排序方法。Cell importer 固定规范版本/提交与 fixture，
不让后续外部规范修改直接改变内部语义，见 [Khronos 扩展规范](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_gaussian_splatting)。

`GaussianAsset` 的规范层记录中心、正尺度+单位 quaternion（或经验证的协方差）、
opacity、SH 阶数/系数约定、重建颜色域、kernel/projection/sort policy、坐标与 bounds。
分块、LOD 误差、源统计和 provenance 是可追踪数据；GPU 压缩布局属于 cook profile。
使用 Model 类似的稳定资产/块引用，GaussianRenderer 组件不冒充 MeshRenderer。
同一场景允许 TriangleGeometry 与 GaussianField 两类实例，由各自 feature 消费。

输入优先固定档案的高斯 PLY 与 glTF 扩展；PLY 并非统一高斯规范，必须声明属性名称、
log scale/logit opacity、SH 布局和字节序等方言，不能只靠 `.ply` 扩展名猜解释。
校验有限数、尺度/协方差正定性、quaternion、SH 完整性、opacity 范围与数据规模。
不同训练器约定在 importer 一次转换；不让 shader 为每种源文件写一套分支。

工具链做分块、量化、分层 LOD、误差评估与统计。一个可评估的 cooked 基线是每 splat
32 bytes 的几何/opacity/DC 主块，较高阶 SH 独立存储；这是性能实验候选，非已冻结格式。
100 万 splat 的 32-byte 主块本身约 30.5 MiB，尚不含 SH、排序双缓冲、块索引、上传副本和帧目标；
质量/内存规划必须按全量驻留统计，不能宣传“百万高斯只需 32 MB”。

渲染步骤是 chunk 请求/可见性 → LOD/屏幕足迹筛选 → 投影协方差 → 有预算的排序 →
splat raster/合成。相机改变不必重传全部源数据；可见块/排序数据按需更新。
预算包括 visible splats、SH degree、tile references、最大屏幕椭圆面积、排序 scratch、
每帧上传和累计 pixel overdraw。按 tile 复制 splat 时尤其要限制展开后的条目数。
排序算法和误差策略都进 profile；在声明符合某外部档案时遵守其排序语义，近似路径明确报告。

### 与 PBR、透明和颜色管理的交界

普通捕获高斯不具备可直接重新打光的 BSDF、封闭表面或精确碰撞体。
首版不自动接收/投射真实场景光照和阴影；碰撞/导航/精确拾取使用显式代理网格，
简单选择可用块 bounds 或有阈值的 splat ID，界面标明其精度。
旋转/缩放还影响协方差与视相关 SH 的方向求值，不能只移动中心。

捕获颜色与 PBR 场景 HDR 分开处理。首版按声明的捕获颜色域完成 splat 混合，
再做相应颜色转换；不把 display-referred 捕获值当作物理辐射亮度重复 tone map。
需要背景参与混合时，将已显示变换的背景转换到该捕获域合成后再返回显示工作域，
保持 alpha 的预乘/非预乘操作顺序正确。不同颜色域的高斯场混合需先定义可验证策略，
不任意合批。radiometric/可重照明高斯是未来独立档案。

首版支持 opaque mesh 深度约束高斯遮挡，明确椭圆近似深度的局限；一般透明网格与
高斯交叉遮挡无法靠“最后加一个 pass”保证正确。D7 先限制混合场景档案，
透明物体穿过高斯时给出已知近似或不支持报告，之后再研究统一排序/分层透明。
高斯没有可靠 motion vectors 时，不接入已有 PBR TAA history；使用单独 AA 策略。
首个 D7 混合档案禁用 TAA jitter 与动态分辨率，固定 render scale 和非 jitter 投影，
高斯和 opaque depth 使用相同 viewport/像素坐标；MSAA 深度通过显式采样/保守选择最近深度
等已验证策略处理，不能假设可以直接使用颜色 resolve 的规则。
后续启用 TAA/升采样时再补深度重建/重投影与边缘 disocclusion 检查，不能直接错位读取旧深度。
正交相机、负缩放、shear 与动态高斯要单独档案验证，不因为普通 mesh 支持便自动开放。

## 9. 课件特效与模拟的正式插入点

效果GPU更新由宿主安排的simulation graph执行，每scene-instance每tick一次；
不能放在每view draw循环内推进。CPU backend输出只读数据，GPU backend输出带tick/代次的
资源版本，render graph据此建立compute与graphics依赖。多视口共享该tick的模拟结果。

气流箭头/mesh粒子进入对应几何队列，软粒子/火焰/烟火体积在HDR透明阶段合成；
需读取同投影/分辨率的opaque depth。火焰发光与可选基础Bloom在F1交付，
多散射/体积阴影等质量增量之后单独验收。液面有独立深度/法线/反射/折射路径，
显式读取先前背景颜色版本，不允许attachment反馈。

特效模拟的时间、事件和检查点不由culling决定；只有声明VisualOnly的装饰效果可以离屏暂停。
求解预算与绘制预算分开统计：tick/substep/solver迭代和粒子/砖块状态属于模拟，
排序/overdraw/ray steps/透明合成属于绘制。视口质量变化不能悄悄改变课件测评状态。
完整资源与回放合同见[特效与流体设计](three-d-effects-system.md)。

## 10. 后续扩展插入点

Terrain/vegetation、decal、reflection probe、lightmap、physics/audio
均先有独立资源/组件语义，再实现对应 runtime service/RenderFeature。
physics 和 audio 宿主通过实例命令/事件接入，不直接成为 cell_3d 的全套第三方运行依赖。
场景分区保留跨块稳定引用、加载状态、坐标原点与依赖预取，不将所有资产一次加载进显存。
路径追踪可以复用规范材质/几何与相机，但加速结构、shader 能力和结果误差单独验证。
上述内容是接口边界和路线预留，不创建没有使用方的空 crate，也不承诺本阶段达到 UE5 全功能等效。
