# Cell 光追升级编码实施计划

日期：2026-10-05。状态：**已授权：先形成交互界面，再按阶段编码；实施中**。
基线：`e8107a92799405347841bb7e232327ca6aa804fb`，`raytrace` 分支。
范围、数据合同、材质清单和完整预设见[架构设计](../architecture/path-tracing-upgrade-design.md)。

## 1 交付顺序

建议分成四版交付，每版可以运行、观察、复核后提交；每个阶段内再按可回退边界拆提交。
阶段通过后进入下一阶段，不把整套升级挤入一个提交。

| 版本 | 阶段 | 用户可见结果 |
| --- | --- | --- |
| 第一版 正式接入与出图工作台 | RT0–RT2 | 正式可选 feature、同核心 GUI／CLI、资源／场景选择、8 灯组、8 展示方案、环境与背景控制 |
| 第二版 画质与性能 | RT3–RT4 | 更一致的降噪细节、纹理过滤、采样与能量；可量化的构建／遍历／内存优化 |
| 第三版 材质与输出 | RT5–RT7 | 正式材质编辑与来源保真，玻璃／清漆／各向异性，再到高级参考能力和后处理 |
| 第四版 生产使用 | RT8–RT9 | 正式缩略图、后台批量图标、完整无窗口配方与纹理烘焙发布 |

RT0 固定对照，RT1 建公共边界；RT2 的预设和界面可与 RT3 的纯算法工作并行，但不能同时修改
同一文件。RT5 的作者合同可在 RT3／RT4 稳定后并行准备；RT6 必须等待 RT3 与 RT5。
RT8 可先接入 RT6 已验收的材质子集，最终随 RT7 扩展；RT9 依赖 RT5、RT8 的资源与作业合同。

## 2 文件迁移与新增落点

以下新增路径是拟定落点，实施时先确认已有正式入口；不是当前已存在 API。

| 现有位置 | 计划落点／动作 | 保留与删除规则 |
| --- | --- | --- |
| `arena/raytrace/src/input.rs, prepare.rs, tracer.rs, job.rs` 与 `shaders/` | `render/src/pathtrace/`，按 input／scene／accel／integrator／job／output 分模块 | 提升时先保持算法等价；调用方切换后删除 Arena 算法副本 |
| `arena/raytrace/src/adapters.rs` | 纯规范资源转换进入 `render::pathtrace`；来源读取留 `cell_3d_tools`／Host | 不让 render 读取文件或 Project |
| `arena/raytrace/src/denoise.rs` | render 下 feature 控制的 Native 降噪适配与通用请求合同 | GUI／CLI 复用；动态库加载、线程与可选 GPU 互操作在窄适配层 |
| `arena/raytrace/src/catalog.rs, asset_prep.rs, loader.rs` | 目录／下载／文件选择仍属 Arena Host；通用 glTF/HDR 解析提升至 `three_d_tools` | 不复制正式导入器；原始素材只读，转换缓存带来源摘要与 profile |
| `arena/raytrace/src/stage.rs` | 纯配方／预设描述进入 `three_d`；生成能力复用 `three_d_tools`，Arena 保留组合调用 | 8 个方案由 7 类构件组合，不新建 8 个平行几何系统 |
| `arena/raytrace/src/app.rs` | 拆成 `arena/raytrace/src/app/` 下资源库、层级、Inspector、输出和协调模块 | 共享 frontend／EUI 能力优先；正式应用视口接入单列 RT8 |
| `render/src/core/bootstrap.rs`、`eui_winit/src/lib.rs` 与宿主 | required／preferred GPU profile、无 surface 作业驱动、统一有限计算批次准入 | 原无光追调用路径保持有效；不直接全局强制 8 storage |
| `three_d/src/asset/material.rs, texture.rs`、`three_d_tools/src/material.rs, source.rs` | 有类型 PBR 扩展、HDR 表示、引用／需求与 glTF 映射 | 保留现有语义与严格 envelope，不恢复历史格式兼容层 |
| `editor/scene/src/resource_adapter.rs`、`frontend/scene/`、资产属性接入 | 材质／配方正式命令、Draft、能力展示 | GUI、Agent、CLI 调同一语义操作 |
| `frontend/asset_preview/`、`app/cell_editor/` 的缩略图 Host | 复用现有授权、兴趣、job、缓存协议，新增光追 generator/profile | 不另建缓存权威或 ProjectSession |
| `three_d_tools`／`render::pathtrace::bake`／Project 准备协议 | UV 表面生成、烘焙输出、创建结果并绑定的原子候选 | 派生缓存与正式作品发布分开 |

## 3 分阶段任务与验收

### RT0 固定事实和可比较基线

**改动范围：** Arena 诊断、渲染 fixture 清单、实施证据目录；不改材质算法。

- 固定模型、环境摘要、相机、光照、曝光、贴图准备 profile、种子和设备信息。
- 区分转换／解码、BVH、上传、首张完整图、采样、降噪、readback／编码耗时与峰值内存。
- 记录原有光栅、Scene／UI 编辑、缩略图与 headless 的对照结果；补足必需的小型数学场景。
- 写入成功／不支持／失败的真实结果，不把所有本机模型都标为可用。

**验收：** 可重复执行一份固定配方；同 SPP 与同耗时图都有原始线性结果和元数据。
**提交边界：** 诊断计时；fixture 与基线记录。后续性能门槛由这次重复测量的波动确定。

### RT1 提升正式核心并打开可选接入

**范围：** render、调用方 Cargo feature、GPU bootstrap、EUI Host、Arena GUI／CLI。

- 提升核心而不同时改 BSDF／BVH；Arena 改为正式模块调用者，去掉重复实现。
- 默认关闭 `pathtrace`；App／frontend 转发；OIDN 与 bake 另设按需 feature。
- 冻结作业状态机、设备 profile 和能力原因；建立 4／8 槽 ABI 选择接口，先保留当前 4 槽算法。
- 启动时汇总已登记后端的能力需求，固定实际设备 profile；未预留 8 槽时运行中明确回退 4 槽或
  提示需重启改变档案，渲染模式切换不隐式创建设备。
- 加入无 surface 也能继续的作业 pump；复用 DeviceResources 和在途保活。
- 拆开现有 Job 中的 poll／submit／自建额度，交由 Host；统一交互／缩略图／后台计算准入和有限批次，
  调整缩略图等待“设备完全空闲”的条件，不抢占已提交 dispatch。

**验收：** feature 关／开分别构建运行；核心提升前后固定场景结果一致；最小化、取消、resize、
device loss、迟到结果和关闭清理有证据；CLI 无 Window／Surface 完成同一配方。
窗口最小化期间须继续完成新 GPU 批次并产出结果，不能只验证已有回执退休。
**提交边界：** 核心提升；feature 与能力协商；Host 驱动与旧入口替换。
**回退：** 正式应用默认光栅路径可独立运行；提升前参考只留证据，不留生产双份核心。

### RT2 完整工作台与展示配方

**范围：** Arena 界面、现有几何生成入口、纯预设／配方、环境解码与资源清单。

- 增加模型／场景／环境资源库，源相机选择、场景原灯和配套环境；明确不支持原因。
- 按对象／场景／输出重组右侧；中央支持光栅、光追和同镜头分屏。
- 实现 8 灯组和 8 展示组合，组件可编辑；预设生成后修改转为自定义。
- 环境照明、背景可见、接地天空盒独立；灯组可与环境组合；保留原场景灯的选择。
- 获取有明确来源的环境文件，记录 manifest，并补一个 EXR 实际解码／渲染样本。
- 增加 shadow catcher，规定其与实体地面的互斥；实现透明 PNG 的颜色与覆盖率合同。
- 冻结 `RenderRecipe` 的共享参数；先支持临时配方与只读导出，项目保存入口在 RT5 接入。
  HDR／EXR 在此阶段是 Host 提供的有界浮点输入；正式 HDR 资源与项目内引用在 RT5 完成。
- RT2 导出文件是作业快照：登记独立的 baseline-1/v1 envelope，外部 locator 附内容摘要、来源
  依赖与导入 profile；CLI 严格核对。RT5 复用参数 DTO，接入 Project 配方资产与 Command。

**验收：** 至少逐项运行 8 灯组、8 展示方案；模型与室内场景各一例；环境背景关掉仍有照明／
反射；接地参数仅改变背景；预设修改不会意外丢失；GUI 与 CLI 同配方同 seed 结果一致。
RT2 不能以复杂场景仍被材质拦截为成功导入；这些资源在 RT5／RT6 后补验收。
**提交边界：** 资源与相机；环境与灯组；构件与 catcher；界面与配方。

### RT3 修正采样与输出质量

**范围：** trace shader、材质运行表示、纹理准备、guide、OIDN 和输出；作者格式暂不扩复杂 lobe。

- guide 从 beauty 的实际样本产生，浮点累积并保持滤波／coverage 一致，预算覆盖新增存储。
- 实现用途正确的 mip 与 footprint；按质量档选择 512／1K／2K／原图并受总预算约束。
- 统一 `f`、cos、PDF 与 delta 合同；引入视角／能量相关 lobe 概率和能量补偿。
- 改进环境／灯光选择 PMF、发光贴图权重，保留所有已有 MIS 语义。
- 固定采样维度与种子，增加有据可查的低差异／分层采样档案。
- 明确线性 HDR、显示色彩、预乘 alpha 与导出；曝光等显示变化复用累积。

**验收：** 白炉与解析场景、掠射角、roughness 网格、黑 HDR、强光、Mask／Blend 边缘；
原图／降噪图分别量化。多 seed 平均不能出现新的能量偏差，细节与闪烁有同尺寸对照。
**提交边界：** guide；纹理；BSDF；选光；输出。每项独立前后对照，避免一次混改。

### RT4 几何布局与调度性能

**范围：** CPU BVH builder、GPU 几何布局、traversal、pipeline 缓存和 job 调度。

- BVH2 布局先不变，加入有界 binned SAH、退化回退、取消与深度限制。
- 对照共享索引几何与紧凑求交数据，拆分非求交属性；重新计算全量驻留和上传峰值。
- 在同算法下实现增强 8 槽布局，对照 4 槽，不让不同布局隐含不同材质能力。
- 测量驱动批次大小；只在遍历瓶颈证实后引入 BVH4 与有限特化。
- 编辑实例 TRS 时做 TLAS refit，并更新 emitter 面积；形变／拓扑变化分别定义 refit／rebuild。

**验收：** Cornell、Rover、重复实例、大室内的冷／热加载和 trace 分开比较；结果、命中、
法线与索引稳定；取消响应、交互 p95 和峰值内存不退化。任何无收益的可选优化不默认开启。
**提交边界：** SAH；几何表示；8 槽；按测量选择的 BVH4／refit／特化。
**风险：** 索引化节省内存却可能增加间接访存；BVH4 可能增加寄存器压力，不能预先承诺倍数提升。

### RT5 正式材质 作者命令与来源保真

**范围：** cell_3d、cell_3d_tools、editor/scene、editor/resources、材质 Inspector 与资源需求。

- 按架构清单扩展唯一 Pbr 模型、纹理角色和预算；当前 baseline-1/v1 中性缺省与严格拒绝并存。
- 增加 Material 参数／纹理和 RenderRecipe 的稳定语义操作、schema、Diff、引用和一次事务语义。
- 完成 HDR 资源表示、glTF 分批映射、未知 required／optional 报告、引用复制重绑与需求读取。
- 同步浮点纹理的字节／对齐／非有限值验证、解码、资产预览、缩略图和 GPU 上传，保留 RGBA8 解释。
- feature 关闭仍能完整保存、重开与再次编辑；旧二进制拒绝非中性新字段的行为明确。
- 光栅能力与近似原因逐材质可见；新参数不以当前后端“不支持”为由从作者资源删除。

**验收：** GUI／无窗口 Command 等价，Draft 不改 dirty／revision／历史，确认一次事务，
取消／冲突／Undo／Redo／保存重开、完整 Diff 和依赖授权；当前 v1 普通材质语义不变，
历史文件仍拒绝。额外验证 feature-off 的扩展材质往返与不丢字段。
**提交边界：** 数据与引用；作者操作；来源映射；Inspector 与能力显示。

### RT6 玻璃 清漆与常用高质量 PBR

**范围：** BSDF、介质跟踪、阴影／透射策略、光栅近似与相应 Inspector。

- 先完成 IOR／Fresnel、specular、粗糙／光滑透射、thin-wall、TIR 与 Beer 吸收。
- 介质栈处理封闭壳体与嵌套介质，有预算和非法几何诊断；透明阴影声明所用近似。
- 完成分层 clearcoat、独立 normal、anisotropy 和正确能量／PDF 配对。
- 补完前述 glTF 常用扩展导入，开放目前被 transmission／clearcoat 拦截的样本。
- 原有 Alpha Mask／Blend 仍服务覆盖率；玻璃透明度由光学参数控制。

**验收：** 玻璃球／杯、薄片、不同厚度吸收、嵌套介质、粗糙玻璃、清漆车漆、拉丝金属；
匹配功能子集与解析／Cycles 等独立参照比对。浴室场景保留原材质和相机后运行。
**提交边界：** dielectric；transmission／medium；coat；anisotropy；导入与案例。
**限制必须披露：** 普通单向 NEE 路径追踪对某些焦散收敛慢；不会因“玻璃支持”就承诺快速无噪焦散。

### RT7 高级材质 后处理与参考能力收尾

**范围：** 作为独立子阶段逐项交付，可见进度不合并成一个模糊开关。

| 子阶段 | 交付与验收 |
| --- | --- |
| RT7a | Fuzz／Sheen、薄膜干涉与色散；布料边缘、膜厚网格、棱镜对照，准确标记近似档案 |
| RT7b | 漫透射、SSS、均匀介质散射；区分薄片／有厚度模型，检查尺度、路径长度、能量和预算 |
| RT7c | 着色器倒角、置换与必要的细分／程序纹理输入；倒角轮廓不变，置换更新 bounds／BVH，预览与导出几何一致 |
| RT7d | 相机景深、HDR Bloom、AgX 与色彩控件、白模；后处理不影响 EUI、不污染线性导出，改曝光不清累计 |
| RT7e | Native GPU 降噪评估与适配；如需 WebGPU 降噪，单独完成模型、权重、调度、精度和预算门禁，CPU／原始结果回退明确 |

**总验收：** 架构文档中的材质／贴图／展示／输出矩阵逐项有实际结果；不能以仅有参数或 shader
分支关闭条目。官方 OIDN 的 guide 约定、设备支持与当前选定版本分别核对。
**风险：** 介质与 SSS 的成本／准确性、色散噪声、置换爆面和降噪互操作；每个子阶段可独立回退。
完整几何建模器、任意材质节点网络、异质体积及专门毛发求解器不由“追平参考材质”自动扩入。

### RT8 正式缩略图和后台批量图标

**范围：** asset_preview、Cell Editor Host、正式无窗口组合入口、作业缓存与调度。

- 沿用现有缩略图 coordinator／授权缓存，增加可选光追 generator 与固定配方。
- 将正式 Model／Material 预览与 Scene 视口接到同一服务，提供实际渲染模式与能力原因；冻结完整
  来源／Pose／相机／拾取身份，保证网格、Gizmo、Draft、运行会话及旧图等待状态正确。
- 图标批量作业支持 source × recipe，复用驻留，输出 PNG／线性 EXR 和结果清单。
- 增加正式 CLI 组合入口，复用核心与同一配方；不得长期依赖 Arena 二进制作为生产服务。
- 支持暂停、恢复同进程作业、取消、超时、失败隔离、有限并发和交互优先。
- 缓存含完整来源／环境／材质／算法／色彩身份；点击导出与缓存命中仍验证权限。

**验收：** 一批 100 张图标、任务中途取消／切项目、冷／热缓存、依赖变化、重开与有界内存；
后台运行时主界面响应有统计；无窗口输出与 GUI 配方一致，未创建任何隐藏窗口。
正式 Scene／资产视口需实际运行、编辑和保存重开；不支持内容不能在光追模式下静默消失。
**提交边界：** 正式 CLI；资产／Scene 视口；缩略图接入；批量服务与诊断。

### RT9 纹理烘焙与项目原子发布

**范围：** UV 工具、pathtrace bake、正式 HDR／Bake 资源、Project 准备协议、Scene 绑定和 UI。

- 先完成已有 UV 的 AO／漫反射辐照度，明确覆盖率、chart、重叠、padding、mip 与坐标。
- 抽象采样起点复用积分器，避免复制一套相机追踪逻辑；方向性输出作为后续子步骤。
- 支持只导出文件，以及发布到项目并应用两个明确目的地。
- 为“创建结果资源＋绑定已有 Scene”扩展正式候选准备，一次原子事务与一次 Undo；
  不能先发布贴图再单独改绑定却宣称原子。
- 保存来源依赖、UV、几何／变换摘要、光照范围与算法档案；失效可检测，运行时避免重复加光。
- 自动 UV 展开在显式选择下工作；新增依赖集中 workspace 并记录许可、版本和资源预算。

**验收：** AO 与已知遮挡、UV 接缝／重叠、共享模型不同实例、直接／间接分离、无双重照明；
GUI 与 CLI／Agent 的正式应用命令等价；冲突、取消、失败、未知结果恢复、Undo、保存重开；
光栅实际消费烘焙结果后与参考图比对。烘焙成功输出 PNG 不代表本阶段完成。
**提交边界：** UV 与表面；积分／输出；规范资源；原子应用协议；界面与全链路。

## 4 验证矩阵与证据要求

编码后执行对应阶段验证，不提前扩大成全库重复测试。构建前读锁定工具链与 Cargo.lock，
运行 `python3 scripts/check_environment.py` 确认 LFS 字体等已实体化；命令使用 `--locked`。

| 维度 | 必须覆盖 |
| --- | --- |
| 编译与依赖 | feature off／pathtrace／OIDN／bake 组合；受影响调用方；共享变更的 wasm32；依赖边界检查 |
| 现有功能 | 光栅默认画面、Scene／UI／Blueprint 编辑与运行、Gaussian／Effect、网格／拾取／Gizmo、普通缩略图 |
| 数学与数值 | BSDF／PDF／MIS、白炉、介质、UV、有限值、退化几何、镜像与非均匀变换、纹理通道 |
| GPU 生命周期 | 4／8 槽、资源预算、旧新重叠峰值、上传／读回、in-flight、resize、取消、device loss |
| 作者权威 | GUI／无窗口命令、Draft、一次事务、权限／revision、完整 Diff、未知结果、Undo、保存重开 |
| 真实运行 | Mac／Metal 先验收；WebGPU 浏览器单独验收；Windows／Linux 无设备时明确待验证 |
| 视觉与导出 | 原始／降噪分别比较，透明边缘，统一色彩、PNG／EXR，材质球／模型／室内／图标／烘焙 |

拟使用 `cargo test --locked -p render --features pathtrace` 等受影响包命令；feature 名称在 RT1
冻结后补齐精确命令。workspace／all-targets 按跨 crate 风险执行。构建、测试、GPU 运行、
视觉、保存重开和生成物分别报告，不相互替代。

质量与性能对照约定：

- 2026-10-10 按用户新方向，将 Blender Cycles 作为主要外观和光学质量参照；DropMesh继续
  作为编辑流程、交互反馈与浏览器实现的参考。解析场景和独立数学验证保留，Cycles图像
  本身不授能量、PDF或模型等价证明。已完成DropMesh对照和原始失败记录继续保留。
- 共用场景冻结模型/纹理/HDR内容摘要、相机、材质语义、灯光单位、反弹与输出配置；
  明确Cell与Cycles的模型差异，未支持能力单列，不靠中性材质替换或曝光补偿通过。
  已固定实际Blender5.2.0 LTS/build fbe6228777e7，并运行CPU首片参照：64²/64SPP、
  显式Lambert节点、恒白环境、无降噪、线性FLOAT EXR。该基础片不授全部材质模型等价，
  Cycles Metal参照仍未验证。生产Cell不依赖Blender，参照转换器留在QA Host。
- 借鉴`bhouston/three-gpu-pathtracer-fidelity`的场景registry、多renderer adapter、结果封存
  与差分组织；其当前README已retired并指向`three-fidelity`。历史图片与新adapter不混用。
  `fidelity-kit`可用于展示图比较，Cell另外保留lossless线性EXR、coverage与实际SPP证据。
  8位sRGB评分或共享prefix显示图的噪声估计仅作对应诊断，不当无偏或完整收敛证明。
- Cell质量门分别登记Cycles参照身份、baseline/candidate运行目录及逐场景/局部区域结果；
  缺场景、来源失配或能力不支持不能跳过后仍记通过。保留原图/降噪图、线性/显示两轨，
  质量比较与同耗时性能比较分别记录，不按同SPP推断不同引擎的效率。

- 固定同一资产摘要、纹理分辨率、相机、灯光、环境、曝光、输出尺寸、反弹／RR 与 seed。
- 16／64／256 SPP 及同耗时两条对照；性能至少 5 次冷／热重复，质量至少 8 个 seed。
- 记录线性 HDR 误差、固定显示变换后的 PSNR／SSIM、边缘局部误差、firefly／invalid 计数。
- 自身高 SPP 用于方差对照；解析场景和独立实现用于检查系统偏差，不能只与自己比较。
- 交互测输入到完整新图的 p50／p95、最长停顿、停止到正式图、混 epoch／撕裂；后台测取消延迟、
  峰值 CPU／GPU 工作集及对前台的影响。先建立波动范围，再冻结门槛，不先承诺加速倍数。

建议固定案例：Cornell／材质球、Rover／Ingenuity、重复实例、带 Alpha 细边模型、玻璃／清漆网格、
`modernbathroom`／`veach-bidir-room`、纯 HDR／全黑 HDR、小面积强灯、带合格 UV 的烘焙小场景。
复杂样本在对应导入能力完成后纳入，不删除不支持材质来降低题目难度。

## 5 审阅重点与本轮状态

建议审阅时确认四项取舍：

1. 正式核心放 `render::pathtrace`，默认关闭；共享现有设备与生命周期。
2. 当前 Pbr 增量扩展、保留 baseline-1；光栅可近似但作者参数完整保存。
3. 第一版先交付可选接入、工作台、8＋8 预设；高级材质与生产烘焙逐版完成。
4. 先用可测的采样／guide／纹理／SAH 改进，再决定 BVH4、GPU 降噪等高成本优化。

2026-10-05 用户授权先形成一版交互界面，再按本计划实施。当前交互设计、现场参考与原型范围见
[工作台设计](../../design/products/raytrace-workbench/README.md)。阶段实现、原始结果和仍未关闭的
验收按实际工作记录，不因计划状态变为实施中就认为全部能力已完成。
