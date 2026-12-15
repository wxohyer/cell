# 视图显示策略

`cell_3d::display` 定义临时显示请求，`render::three_d::ResolvedRenderPlan` 在能力和预算约束内解析。
执行时钟属于 runtime，解析器没有执行状态输入；切显示策略不得启动、暂停或停止逻辑。
用途、着色、直接光源、IBL、背景与质量分别表示。`LightingSource::None` 表示无直接光，
不改写现有 PBR 的低强度环境项；工作室双灯与 IBL 分别开关。

调用方可查询 requested、actual、demand 与 reasons。缺少的 Feature 必须降级并报告，不能以枚举或请求值
宣称已实现。当前 FlatColor 与[单主方向光阴影](directional-shadows.md)已实现，[HDR 辉光](courseware-effects.md)受设备能力和视图预算限制。
主光阴影状态可查询 `view.shadow_status()`。同一开关还控制[烟火点光阴影](courseware-effects.md#烟火点光阴影)，每帧实际分配的点光阴影数见 `view.last_encoded_stats()`。两者均受投影和接收标志及设备预算约束。
所有调用方直接提供 `DisplayRequest`；原 ShadingSettings/studio 转换入口及其迁移测试已删除。
UnlitTextured、SceneLit 与 FlatColor 的直接光、IBL 和阴影由当前请求独立表达。
`apply_to_view` 只应用已支持的着色/直接光/工作室配置，不修改作者 Material。

资源需求是显示派生合同，不替代完整 descriptor/身份验证。透明轮廓有必要的 alpha 例外。
`RenderPolicyBudget` 只限制视图尺寸；`ResolvedRenderPlan` 不再携带没有执行消费者的上传/解码额度。
实际上传与 CPU 准备由 Host 的 `FrameResourceLimits` / `FrameResourceBudget` 统一准入，
需要首帧 IBL 的计划通过 `apply_to_view_with_budget` 使用调用方的同一预算。
显示请求只表达当前已应用的能力，未接入调度的 `PerformancePolicy` 与未使用的
`ViewPresentationState` 已移除；可见性和运行时钟继续由现行 Host/运行会话拥有。
场景的显示预设 UI 在 R17 接入。独占运行工作区、完整设备账本与 Render Graph 是后续独立阶段。

见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)和[施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-progress.md)。

## 光栅质量与验证

| 质量 | 显示边缘 | 受光 PBR | 方向光阴影请求开启时 |
| --- | --- | --- | --- |
| Low | 单样本原图 | 原反射模型 | 512 |
| Balanced | 方向性边缘抗锯齿 | 原反射模型 | 1024 |
| High | 同 Balanced | 法线足迹过滤；有 IBL 时补偿金属多次散射 | 2048 |

`ResolvedRenderPlan` 在资源获准后统一应用质量策略。切档本身不更换灯光、IBL、曝光或材质。
Scene 按设备与 4096 长边预算等比缩放，Low 另限 2048。Model 的网格材质预览默认 High，
保留原 2048 预算，诊断模式和点云沿用原单样本解析；运行预览默认 High，缺灯时仍走原工作室回退。
直接调用 `StaticSceneView::set_raster_quality` 只选过滤器，灯组、阴影和尺寸仍由调用方负责。

显示滤波在场景与效果线性混合、显示映射后执行，采样不跨固定构图的黑边；不影响 UI 或深度。
High 启用边缘过滤时，优先把显示映射结果写入全尺寸线性预乘 `Rgba16Float` 中间图，
边缘搜索直接读取相邻像素，避免重复计算显示映射。中间图每像素占 8 字节，可能有半精度舍入差异。
每帧按当前选区、透射等目标重新检查预算。空间不足时沿用单遍显示映射和同一边缘算法。
`StaticViewStats.aa_bytes` 记录中间图字节数，`display_draw_calls` 分别为两遍的 2 次或单遍的 1 次。
这不是 MSAA/TAA，不能恢复从未采到的亚像素几何。High 以屏幕法线变化估算 GGX 粗糙度的有界增量，
不改平面材质；金属从漫反射环境近似补回宽反射能量，不模拟物体间反射，也不改变 PathTrace。

`RUST_LOG=cell_scene_quality=debug` 在编码状态变化时记录档位、实际目标尺寸、边缘过滤、
受光着色过滤、IBL 绑定与阴影结果；也可查 `last_encoded_stats()`。IBL 已绑定不代表强度非零，
过滤器启用不代表每个像素使用了 PBR。编码成功不表示已提交或呈现，也不是性能数据。
`render/tests/static_scene_gpu.rs` 对斜边与纯色区域做回读，另用白环境、白粗糙金属和关闭显示曲线验证反射能量。

### 烟火相机采样预算

全局高、中、低分别映射为 High、Balanced、Low，作为新建 Scene/Prefab 与运行预演视图的默认值，
全局切档同步已打开视图。Scene 局部显示控件仍可显式切换请求。独立 Player 默认 High。
画质请求由 `ResolvedRenderPlan` 带入烟火体积合成。High 沿用作者的射线步数和分辨率；
Balanced 和 Low 将相机射线采样预算分别向上取整为一半和四分之一，最少 8 步。
全分辨率积分与半分辨率切片共用预算。不调节模拟时钟、场数据、灯光、阴影或作品定义。
中档采用至少半分辨率光照网格、1/3 宽高的六层切片和二阶散射。低档采用四分之一光照网格、1/4 宽高的四层切片和一阶散射，跳过间接光计算。单域切片超过设备上限时回退至像素积分。
光线较短时，GPU 的体素步长下限仍可能主导实际采样数，不应把预算当作帧时收益。

`RUST_LOG=cell_fire_quality=debug` 记录变化后的请求档、有效档、步数预算及原因。
日志代表体积编码，不代表已呈现或完成了 GPU 计时。

## 按需数据准备

`SceneRenderSource::resource_demand` 声明宿主已准备的视觉数据，缺省 FULL 保持旧调用兼容。
GPU准备使用同一 `ResourceDemand::needs_texture` 规则选择驻留纹理；所有声明UV和精确引用仍验证。
材质缓存区分需求变体；视图要求超出准备集时，编码在修改目标前拒绝，不能用白图冒充已就绪PBR。
场景与资产读取器先授权完整descriptor图，再合并使用方需求，读取所需payload；有色透明度保留base alpha，
MatCap为RGB用途。GeometryOnly用于被替换材质的自定义工作室模型。

现有Scene默认保留BaseColor，只裁掉MR/normal/AO/emissive的无用数据；显式Edit Fast才采用FlatColor。
需求变化使用独立的读请求generation取消旧任务，在相同作者revision下也安装新显示快照；不会增加作品revision。
显示数据升级可以重新准备GPU资源，但不会重新采样同一时刻的动画/FX。渐进就绪、共享CPU解码与每帧上传分块仍在后续阶段。

正式资源快照可提供经过验证并带指纹的共享CPU几何/mip；renderer核对指纹后直接上传。
`geometry_cpu_cache_hits` / `texture_cpu_cache_hits` 与GPU缓存命中分开统计；CPU命中不代表GPU上传为零。

## 烟火视图 LOD 与时间重投影

上面的画质档确定相机采样上限。Scene 和 Prefab 的 `ScenePreview`、运行预演和独立 Player 的
`SceneExecutionView` 都提供 `set_fire_view_options(FireViewOptions)` 与 `presented_fire_stats()`。
这些控制量只属于视图，不写进作品。默认开启 LOD 和重投影，单视图历史目标上限 128 MiB。
可以分别关闭 `lod`、`temporal` 做对照。两个都关闭时按档位直接合成。

- 用当前活动砖块盒的保守屏幕投影面积估算覆盖。透视投影按最近轴向距离衰减，正交保持恒定。
  用覆盖面积的平方根除以同时存在的域数的平方根，再除以距离因子 `sqrt(max(1, w / 24))`。
  评分穿过 40/56、136/184 两对阈值后切换目标级别。对应档位预算的四分之一、二分之一、全额，
  最少 8 步。连续帧每次最多变化档位上限的八分之一，取整向上。完全静止时冻结上次步数。
  画外域仍求解、参与光照、投影与粒子采样，LOD 只控制相机射线。
- 单域与联合积分在同一私有预乘图上绘制。使用半宽半高的稀疏场运动估计，每条射线每域最多
  24 个密度/火焰样本，以近处域的代表点、交错速度、前后已接受的域变换与相机矩阵回推。
  逐像素检查当前及上一帧遮挡深度、体积深度与透明度，拒绝越界、超过 24 像素的位移及大幅变化，
  以当前 3×3 邻域夹紧历史，最大权重 0.62。未命中代表点时用当前颜色。此近似可能错过细丝，
  也不能分解重叠域中每层各自的运动。只将体积 RGB 合入 HDR，保留目标 alpha 和场景深度。
- 编码只写备用槽，成功呈现回执才交换读写槽并提升统计和 LOD。隐藏、中止和延期无回执，
  重复回执不会追加步数。相机身份或投影突变、改尺寸、切档、显隐、域重建、光学参数、
  seek 代次、跨周期及求解追赶均会阻止复用。更换设备、视图消费者或控制选项会释放历史。
  独立宿主在预热或恢复快照时也可调用 `SceneFireRenderer::reset_history()`。时间滤波不申请重绘。
- 当前层和两个历史槽使用全分辨率 RGBA16F，两个不透明深度用 Depth32F。
  两个运动图和一个代表点深度用半宽半高。总纹理字节为
  `32*w*h + 20*ceil(w/2)*ceil(h/2)`，以视图目标登记到设备和消费者账本，提交前由宿主固定。
  Low、不可见、禁用或预算不足时不建历史目标，直接合成。
- `RUST_LOG=cell_fire_quality=debug` 中的 `presented` 行来自回执。`history_reset=None`
  只说明允许重投影，不代表每个像素都复用了历史。`estimated_bytes` 汇总求解网格、体积资源、
  散射图、联合积分、混合粒子上界和时间目标的估算，不含几何、阴影图、视图光学效果和驱动开销。

在仓库根目录运行以下原生验证。需要支持烟火求解功能的图形适配器和可写的回读目录。

```sh
mkdir -p /tmp/cell-fire-07b
CELL_LIGHT_QA=/tmp/cell-fire-07b CELL_FIRE_PROFILE_FRAMES=8 CELL_FIRE_PROFILE_EDGE=64 \
  cargo test --locked -p render --lib fire_scene::runtime::temporal -- \
  --include-ignored --nocapture --test-threads=1
```

该测试使用固定种子 3、每域 65,536 体素上限，独立跑一、二、四域的 60 Hz 求解与相机合成。
使用无场景受光的视图隔离测量。预热 4 帧后统计 High 档连续帧，边长向上取 32 的倍数。
`host_with_solver_p50_p95_ms` 包含编码、提交、呈现回执、求解及设备同步等待。
`camera_gpu_p50_p95_ms` 使用编码器时间戳，止于体积合成，排除回执后的求解。
不支持编码器时间戳时给出 None。软件适配器的时间不代表物理显卡性能。
`estimate_peak_bytes` 是各帧上述估算的峰值。帧数上限 600，边长上限 2048。
随后冻结同一模拟步，回读 `07b-域数-序号-边长.rgba16f`，逐行紧排线性小端半精度 RGBA。
序号 0 至 5 依次是 High、Balanced、Low、High 零历史预算、近处全遮挡、相机横移到画外。
后两组应全黑，所有组目标 alpha 均保持 1。独立像素测试另验证历史参与、遮挡、快速平移与邻域剔除。

`CELL_FIRE_PROFILE_DOMAINS=2` 只运行双域，`1` 和 `4` 分别选择单域、四域。
可用逗号组合，默认 `1,2,4`。验证不改画质的优化时，先用未改版本输出基准，
再设置 `CELL_FIRE_PROFILE_REFERENCE` 为该目录，在同一适配器、驱动、种子、帧数和边长下重跑。
测试按字节比较所选组每组六张 RGBA16F（默认共 18 张），差异会指出首个不一致的像素和字节。
若需保存新结果，`CELL_LIGHT_QA` 指向另一个目录。这是冻结样本回归，不证明跨后端一致或所有动态帧无差异。

### 多烟域相机的可选采样目标

编辑器 Scene、Prefab 和运行预演使用 `FireViewOptions::interactive()`，每视图每帧以 9600 万次投影域采样为目标。
`FireViewOptions::default()` 的 `joint_sample_target` 为 `None`，独立 Player 和固定采集沿用原有分辨率。
可给当前视图传入 `FireViewOptions { joint_sample_target: Some(16_000_000), ..Default::default() }`
自行指定目标；`lod=false` 也会关闭自适应。只对至少两个有屏幕覆盖的已准备烟域生效，单域、
画外模拟、灯光、场景 HDR、深度、UI 和时间目标尺寸均不改变。

先将每域屏幕覆盖比例乘以实际向上取整的积分图像素数，按域取整，再乘以该域
`lod_ray_limit` 求和。估计量超过目标两倍、或 8 步下限仍超目标时，逐级增大宽高除数，最大为 4；
只有细一级成本降至目标 1.5 倍以内且满足步数下限时才恢复。历史仅取上次成功呈现且连续的视图。
中间图仍遵守 32 MiB 上限，超额回退全分辨率。若仍超目标，按各域超过 8 步的
投影工作量等比例收缩，保留每域 8 步下限。低预算不反写距离 LOD，完全静止的
重复绘制不继续降档。改变实际积分分辨率时拒绝该帧历史混合。

`FireViewStats.joint` 记录原始、请求、实际除数、实际尺寸、目标、调整前后估计及
`over_target`，逐域 `ray_limit` 为最终传入着色器的步数参数。估计不代表硬上限或 GPU 时间：
不透明深度处按原分辨率重新积分，重叠域采取最细步长，稀疏盒端点、近零透射率提前终止
和空页都会影响实际工作量。场景其他通道、模拟和运动估算不计入该目标。

在上面的原生回归加 `CELL_FIRE_PROFILE_TARGET=1` 可强制最低预算。原始基准与计时不变，
另加每组编号 6、7、8：同一模拟步无历史的低预算、重复绘制、关闭目标。
检查单域不变，多域实际积分尺寸及步数下降、HDR 确实改变、重复结果相同、恢复后
与编号 3 逐字节一致。此对照不代表低预算的性能实测。
