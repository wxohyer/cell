# 次表面散射首版

## 作者参数与物理定义

`PbrExtensions.subsurface` 保存 `weight`、RGB `radius`、`scale` 和 `anisotropy`，
均为 f64。默认块为权重 0、半径 `[1,1,1]`、倍率 1、方向性 0；默认块省略，
关闭时保留其它已设置参数。作者格式不增加版本或自动迁移。它与 Aniso、Sheen 共用同一九成员作者 schema，
组合准入、固定 ABI 与当前集成状态见[材质组合合同](material-composition.md)。

- `weight ∈ [0,1]`：完整普通 PBR 与完整随机游走材质的凸混合权重。
- `radius[c] > 0`、`scale > 0`：每通道平均自由程 `mfp[c] = radius[c] * scale`，
  单位为世界单位。它不随实例缩放自动改变，因此放大模型会增加光学厚度。
- PBR `base_color.rgb`：单次散射反照率 `a[c]`。它不是已经积分的皮肤表面反射色。
- `sigma_t[c] = 1 / mfp[c]`，`sigma_s[c] = a[c] * sigma_t[c]`，
  `sigma_a[c] = (1-a[c]) * sigma_t[c]`。
- `anisotropy ∈ [-0.9,0.9]`：归一化 Henyey–Greenstein 相函数的平均散射余弦。
  正值沿入射光的传播方向偏前向，零为各向同性。
- 已有 `ior` 与 PBR `roughness` 决定外壳的介电界面。

完整材质定义、Input 语义、草稿与 Project Command 路由见
[作者合同](../../editor/scene/docs/material-subsurface-authoring.md)。

## 光追能力和边界

正式准备和 RenderJob 采用已有实体介质 transport：`flags.z=2` 唯一标记 SSS，
不创建另一个网格、包围盒或可写材质来源。
宿主 Snapshot 的 `Solid` renderer specialization 名称代表共用闭介质通路，
接受实体玻璃、单一 `SUBSURFACE_PREPARED_INPUT_PROFILE` 与多材质
`COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE`；实际准备档案和完整输入摘要区分这些输入。
闭合、流形、连通、正体积、无自交、
凹壳、反射／非均匀变换和不相交／严格嵌套关系继续由
[实体几何资格](solid-glass.md)统一验证。相机必须从所有介质包围盒外开始。
保留 8 个实体、每体 16,384 面、64 MiB 几何准备暂存以及现有工作／射线偏移预算。

SSS与Solid共用闭介质几何资格。含SSS场景的实例refit只接受精确packed no-op；
任何实例变换变化都要求重新准备，包含仅移动场景内普通物体。CPU exclusive、共享candidate
和Job动态入口沿同一准入，不保留已失效的壳/相机bounds或吸收偏移证明。
SSS 分量的介电边界使用实际面法线，插值着色法线不能改变体积界面；普通 PBR 混合分量仍用
原着色法线。因此曲面品质取决于实际细分程度，法线贴图不在首版活动支持范围。

活动首版仅接受：不透明、双面、无贴图、无自发光、非金属、Alpha=1、normal scale=1、
中性 specular/volume，无活动清漆或透射。平均自由程限 `[1e-6,1e6]` 世界单位，
IOR 限 `[1,4]`；非端点权重限 `[1/65536,1-1/65536]`，避免 f32 遗失一个活动分量。
合法作者值超出该范围仍可保存，渲染明确返回 Unsupported。关闭状态先退出资格判断，
不窄化或拒绝无效于本次渲染的极端半径。同一材质也不能同时启用 Aniso 或 Sheen。
不同物体可共享已验证资格的闭介质通路；含 Solid／SSS 的光追场景与独立 Thin／Coat
物体组合明确 Unsupported，因为当前闭介质积分器没有这些表面层的独立分支。

每段体内路径均匀选择 RGB 通道采样指数自由程，再用三个通道的完整混合密度除权重：
碰撞权重为 `Tr * sigma_s / mean(Tr * sigma_t)`，到达表面为 `Tr / mean(Tr)`。
因此选择某通道不会把其它通道的吸收丢掉。每次体散射按 HG 采样，phase/pdf=1；
它只消耗已有漫反射／总深度，不改变介质 owner。极短自由程若舍入回边界，
保留 owner-side 以处理精确零距离离开，不排除任何面，不扩大正距离切线命中。
边界透射成功才改变已有栈；嵌套体使用最内层材质，退出后恢复外层介质。

`weight` 仅在进入 SSS 外壳时选择完整 closure；离开已进入的 SSS 必须使用同一 owner
的介电边界，不能再次抽权重或乘权重。离散 u24 选择概率与真实作者权重之间使用比值校正。
普通分支不会推入散射介质；反射分支也不会改变当前介质。

SSS 体事件现在在碰撞权重更新后、HG 延续和 RR 前采样一次现有联合光源提案。贡献为
`throughput * phase * Li * RGB_Tr / light_pdf`，没有表面余弦，也不重复乘 sigma_s 或 albedo。
连接复制当前 owner／IOR／extinction 栈，沿真实闭几何逐段计算 RGB Beer；只跨越当前和目标
IOR 完全相等的边界，不近似折射或 Fresnel shadow。进入其它 SSS 时乘一次完整 closure 的
物理 weight，退出不再乘。opaque 表面及不匹配 IOR 阻挡该提案；后者继续已有随机游走。
环境／方向端点必须成功退出全部 owner，有限光源可以合法位于介质内部。owner 损坏返回
原故障诊断；有限深度截断是零贡献，不以放行几何掩盖错误。

条件方向 MIS 在 NEE 与延续 endpoint 使用相同体事件 anchor 的 HG／light PDF，权重互补。
跨匹配 IOR 透射仍保留 anchor、方向与 HG PDF，面积／mesh emitter 的距离 Jacobian 从
anchor 起算；新体散射或真实界面／表面散射结束原 anchor。RGB no-collision、closure 与 RR
概率继续在延续 throughput 中校正，不仅在一侧加入这些概率。该方法保持期望值，不声称
是完整路径概率的最优 MIS。匹配边界仍消耗总／光泽深度；连接最多跨
`min(max_bounces - current_depth - 2, remaining_glossy_bounces)` 个边界，与实际延续保持
相同有限支持。没有免费透壳或无限深度连接。

自由程、相函数、边界选择和 RR 使用互相独立的原样本组；体事件 NEE 使用此前空置的
light 样本组，既有随机游走维度不移动。普通表面仍使用已有 NEE。
正式 `max_bounces` 上限为 32。此前独立工作树验收矩阵设 D/G/总深度/RR 起点均为 32。
有限 `max_bounces` 会损失尚未退出的路径能量，尤其高反照率、短自由程或强前向散射；
白炉验收必须记录深度并检查收敛，不能把深度截断造成的变暗归因于材质吸收。

GPU Material 仍为 512 字节：tag=2 时 `coat_tint.xyz` 为 sigma_t，
`coat_factors.x/y` 为 g/weight，`specular_color.w` 为原始 IOR。
这些是只读派生数据；作者参数仍只来自完整 Material 文档。`coat_factors.x` 在 tag=2
时是相位 g，不能按非零值误判成清漆。清漆分类先确认普通材质类型和非 Sheen tag，
再解释清漆权重；g 为零或非零不引入额外 Clearcoat 设置约束。

## 光栅实时近似

光栅仍为 432 字节 Material，`specular_map_flags.z=2` 为唯一判据。
`volume.xyz/w` 保存 mfp/weight；`volume_log.w` 保存 g。无活动 SSS 时不读取这些语义。

漫反射替换为归一化包裹余弦 `max(n·l+w,0)/(1+w)^2`，其中
`w=mfp*(1-g)/(mfp*(1-g)+1 world-unit)`。完整球面积分仍等于普通余弦积分；
按 weight 凸混合，保留原介电高光能量分配，避免直接添加第二个漫反射分量。
IBL 用同一核的背半球能量占比 `w²/(1+w)²` 混合正／反向漫反射环境。

这是本地照明近似。没有跨像素扩散、实际厚度测量、真实边缘透光路径、隐藏表面散射或
体内多次反射。方向阴影继续沿用普通表面可见性，因此薄部位背光与阴影不能当作物理解。
同一组参数可在光栅预览，但效果不等同于光追或 Cycles。

## 独立参考与验收

自由程采样依据 [PBRT 3e 的体散射采样](https://www.pbr-book.org/3ed-2018/Light_Transport_II_Volume_Rendering/Sampling_Volume_Scattering)。
Cycles 的 Random Walk 会按颜色、IOR 等调整半径，见
[Blender 次表面散射说明](https://docs.blender.org/manual/en/latest/render/shader_nodes/shader/sss.html)。
同一 RGB 输入不意味着同一 sigma；与 Cycles 对照应使用匹配系数的 Volume Scatter +
Volume Absorption 和介电表面，并记录版本、单位、相机、环境、深度、SPP、曝光与降噪。
Cycles 是品质参照，本实现不声称与 Principled SSS 等价。

- `three_d/tests/material_extensions.rs`：严格 wire、默认字节、关闭保留、原生导入。
- `editor/scene/tests/support/material_definition_actions.rs`：一次 Command、取消、Undo/Redo、
  旧三参数命令保留 SSS、保存和关闭重开。
- `frontend/asset_preview/src/material_definition_inspector_tests.rs`：100 次语义 Update 只改 Draft，
  取消与完整 Apply 请求。
- `render/tests/pathtrace_subsurface.rs`：正式几何准备／拒绝组合、两个 ABI 与光栅 Naga 校验。
- `render/tests/fixtures/subsurface-v1/independent_reference.py`：1,944 组固定 f64 数学参考；
  `pathtrace_subsurface_shader` 的 GPU 捕获读同一输入，用固定容差比对。
- `render/tests/pathtrace_subsurface_jobs.rs`：显式 GPU 两 ABI 的白炉、Beer 吸收、散射与权重矩阵，
  实际 Job 读回和诊断；16×16、256 SPP、6 个场景 × 两 ABI，`--ignored` 才执行。
- `render/tests/pathtrace_subsurface_nee.rs`：16 场景 × 两 ABI 的 32×32／256 SPP 物理矩阵，
  覆盖 HG、点／面积／mesh 光源、Beer、部分权重、遮挡、嵌套与有限深度边沿。
  它是独立数学回归，不替代 Native 原 128×128／64 SPP 验收。

CPU 编译、数学参考、GPU Job、GUI 和 Cycles 图像分别报告。尚未执行的项目不由本文授予通过。

## 2026-10-11 此前独立工作树实际验证

以下结果来自 `codex/subsurface-scattering` 独立工作树。该批独立结果不自动授予集成 GPU、
混合场景或 Native/Web 项目通过；后续各批次见
[当前集成验证状态](material-composition.md#当前集成验证状态)。

Apple M4 Metal已执行两ABI各1,944组数值probe、12个16×16/256SPP/32深度正式Job，
均通过固定门；实际光栅回读1,352像素变化并恢复原字节。
Blender5.2.0 LTS CPU2线程、4096SPP的系数匹配均匀HG体积参考已执行，
12组均值最大绝对差0.000539595，包含纯吸收、散射与完整closure混合。
具体节点映射、保守closure数量警告、初次Metal编译延迟、失败配方和未验范围见
[实际验收证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/subsurface-scattering-2026-10-11/README.md)。
此结果不授予完整Principled SSS等价或Native/Web窗口验收。

## 2026-10-11 小亮窗质量门后续

以下数字已在 `3df964ac` 后最终高级表面能力裁剪构建的正式 CLI 重新渲染并复核。
保留原 PR27 作者材质、相机、32×16 HDR 小亮窗、128×128、64 SPP、seed 0、
深度 32 与关闭降噪。固定 7,676 像素 ROI 的 display RGB MSE 从 0.010081987064 降为
0.000344128078，新／原比 0.03413296166，通过原图×0.25 门，误差降低约 96.59%。
独立 linear ROI 均值最大差 0.000165949214，通过既有 0.015 门。

独立参考为 Blender 5.2.0 LTS Cycles CPU 2 线程／4096 SPP，使用匹配 sigma_t／sigma_s 的
Volume Scatter + Volume Absorption 与 IOR 1 的白色 Transparent 空接口，原 HDR 与
Y-up 相机校准通过。最初 Glass IOR 1 参考对原、新 Cell 都有约 0.028 红通道偏差；仅改变
参考的界面表示后，null 参考与独立 f64 完整 HG 随机游走、解析 Beer 及原 phase-only Cell
能量均值一致。原失败完整保留，未放宽门或增加原验收 SPP；不声称已定位 Cycles 内核缺陷。

准确来源、门限、校准、收敛、对比图及 32 次新物理 Job／12 次既有 Job 结果见
[质量门关闭证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/material-quality-closure-2026-10-11/README.md)。
最终正式 CLI 的 PNG／linear 原始摘要与此前 NEE 批次完全一致，64/64、invalid=0、
GPU 错误检查通过。最终 Native 应用请求保存既有配方后完成 64/64，正常退出并由同一
签名二进制重开，再运行原配方完成 64/64；作者文件未变，仅 session／lease 文件变化。
这是保存既有配方与重开检查，没有新增作者参数写入。实际 pipeline 为 Compact4／Solid，
advanced_surface=false，日志、窗口与 AX 均保留。受影响配方相关 97、asset_preview 182
回归通过；初次全应用 931 项套件被 SIGINT 中止，未授予全应用通过。全库格式检查的
既有基线失败与受影响文件格式通过分别记录在证据中。本次实现与范围验收已完成；提交身份以包含本证据的 Git 记录为准。
