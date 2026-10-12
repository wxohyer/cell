# 可选光追升级实施记录

> 当前逐条状态与剩余任务以[总进度清单](path-tracing-current-status.md)为准；下方日期记录与原计划保留原事实。

日期：2026-10-05。起点：`raytrace` 分支 `e8107a92799405347841bb7e232327ca6aa804fb`。
任务已授权先形成交互设计，再按[RT0–RT9 计划](path-tracing-implementation-plan-2026-10-05.md)编码。
本页记录实际证据；后续阶段未因已有原型控件而完成。

## 2026-10-11 厚玻璃与并行材质接续

当前玻璃实现以 `7883292c` 为基线，加入有限闭合 Solid、粗糙介质界面与世界光程 Beer 吸收，
以及正式光栅的屏幕折射、粗糙过滤、厚度吸收、IOR/specular 与清漆预览。
参数仍沿一个 Material Definition、Project Command、Draft/Apply、历史和保存入口。
详细范围与验证收据见[厚玻璃证据](evidence/solid-glass-2026-10-11/README.md)。

- 629 行独立数学 GPU 对照、24 个斜视双 ABI Job、10 个凹体/变换/嵌套 Job 已通过。
  Cycles 主要参考为同场景 GGX 单次散射，roughness 0/0.3/0.6 的全图线性 RMSE 分别
  为0.00115/0.00398/0.00954；有限误差不代表完整 Cycles 模型等价。
- 正式保存配方完成两 ABI 的128²/64 SPP EXR 与 PNG，共4 Job，invalid=0、输出各自
  逐字节一致，原作者来源保持。Native15 实窗发现新增缓冲超出原预览单目标额度；
  完整视图预算及三个宿主已修复，192/512/2048实际 GPU 复验通过。Native16 实际材质
  Draft/Cancel/一次 Apply/保存重开、有限远裁面配方 Raster 与128²/64 SPP窗口Trace已通过。
  早期首次 Metal 同步编译长等待仍无确定归因，不作为稳定性能已验收。
- 各向异性金属、布料/Sheen、次表面散射已按用户要求在独立工作区并行开发，均包含
  Pathtrace 与 Raster 路径；尚未合并或完成实际应用验收，不计入本次玻璃完成范围。

最终 Native、提交与最新收据由上述证据页记录。完整性能、全生命周期 CPU 内存、
其它 GPU/浏览器、专用焦散算法与 RT7–RT9 仍为后续工作。

## 2026-10-10 历史接续摘要

下方早期阶段表及各 dated 检查点保留原始时间状态；当前工作不能从旧表推断未开展或已完成。

- **已提交的独立边界：** Frame NoWake、Core metadata、PNG encoder 三片（最新 HEAD `e2ca4386`）；未 push，CoreIR/Thin/Coat32/桥接/正式 CLI 与 GUI 依赖链仍在工作树。
- **已有正式运行证据：** 原共用 GLB / black HDR / 512²260 SPP Raw 两 ABI；CLI OIDN 两模式；smooth coat 实际 Job 及独立 QA 配方；Native Draft/Cancel/一次确认/保存重开与 16 SPP。各项只授对应有限场景，GUI OIDN、其它平台与高级材质仍未据此验收。
- **本次对照：** Cell 一跳原相机两像素 / 8 fixed seed 的 raw linear 与有限独立参考通过；DropMesh GLB 导出 33 几何流 / 8 材质语义核对。复杂共用球的大明暗差仍未完全归因，不把参考图当物理真值。
- **粗糙 coat：** 普通 Source 已接方向反照率归一 Lambert 层，IOR1.5、r[0.25,1]、无贴图不透明底层 RGB≤1；共享 E/B 表、两 ABI Job、正式 CLI 及 Native12 保存项目重开有实际证据。新 exact-normal / r1 条件采样已通过 438 点值与 1024 固定 UInt 分布检查；有限证据不授所有 frame / 后端。普通塑料、金属底层的分层、独立 coat normal、玻璃及性能仍继续。
- **开放门：** 当前 Material32 单次完整性能尝试因外部 compiler 活动判 environment-unqualified；没有采用完整矩阵或自动重跑。CPU 全部生命周期预算仍 Incomplete，已知子集不得冒称整进程 512MiB。RT6 后续光学/各向异性、RT7–RT9 仍未完成，不能按当前候选片收尾。

最新原件、数值与限制在本文末尾的 2026-10-10 检查点，本机生成物统一位于 `/Volumes/App/codex/Cell-raytrace-qa`。

## 阶段状态

| 阶段 | 当前结果 | 仍需验收 |
| --- | --- | --- |
| 交互设计 | Computer Use 现场参考、Next.js 可交互设计与源码审阅完成 | 管理员浏览器策略拒绝访问本机原型地址；原型视觉、GLB/HDR 及键盘流程未验收 |
| RT0 对照 | 三组 256²／16 SPP 线性 NPY 与 PNG 固定；实际 Metal 运行、内容摘要已保存 | 完整重复性能矩阵、EXR 和复杂材质场景随后续阶段补齐 |
| RT1 正式核心 | 输入／准备／tracer／shader 提升、OIDN 可选边界、Job 编码与宿主拆分、设备档案与公平准入已实现 | 真实最小化的新作业已在 RT2b 补验；物理 device loss、浏览器 GPU 运行仍未验收 |
| RT2 工作台与配方 | RT2a–f已实现；M24/M26/M31补Native启动、三模式、控件和严格GUI→CLI像素回放 | 复杂室内、物理device loss及独立平台验收；接收层反射／间接光未覆盖 |
| RT3 质量 | 实际guides、OIDN/aux、质量档、primary mip、BSDF/PMF、固定/Sobol采样、共享显示及数值校准；M31已有Native/轨迹证据 | secondary/shadow/emitter footprint、有贴图真实模型运动与细节、输入到完整图时延、Cell Web实际运行 |
| RT4 性能 | M36有界SAH、M37有界来源工作项；M38拒绝退化冷热候选；M39显式8槽同输入收益、M40原生切换、M41设备流水线复用、M42缓存版Native严格回放；默认Compact4/BVH2 | 属性压缩、refit、大室内、纯BVH/遍历、GUI p95及峰值内存 |
| RT5–RT9 | 保留已批准范围与验收 | 作者扩展、玻璃、高级材质、正式预览/批量与烘焙仍待实施 |

## RT0／RT1 已完成的实现

- 正式入口 `render::pathtrace` 默认关闭。Arena re-export 单一实现，已删除其算法与 shader 副本。
- `PreparedScene` 的 GPU 内部表示不公开可写字段；调用方使用只读几何统计、默认相机与诊断。
- `pathtrace-denoise-oidn` 仅在 Native 引入可选 libloading；正式模块接受宿主选定的 OIDN 2 库，
  不发现 Blender、环境变量或 Arena 缓存。线程内 worker 复用滤波与缓冲，取消、coverage 及 epoch 保留。
- Core Job 提供 `retire_completed` 和 `encode_next`。Host 提供 encoder、FramePins、资源额度、
  tracked submission、poll 和完成回执。未提交批次的 guard Drop 标记 abandoned，任务报错并停止。
- 启动前合并 `GpuRequirements`，优先预留 8 个 storage binding；不可用时明确报告实际 4 槽档案。
  当前默认 Compact4；M39已接入共享算法的显式Extended8，M40增加原生选择。普通应用可在 WebGL 回退光栅。
- CellEditor／Scene frontend／SceneView／AssetPreview 转发 feature；开关不隐式请求新 GPU 设备。
- 每个 DeviceResources 的合作式 GPU 准入按交互／缩略图／后台 4:1:1 轮转；有限批次直到真实回执
  才释放 permit。它不抢占已提交 GPU 工作，也不是 GPU 耗时上限。
- 缩略图只要求可用 tracked slot，持续 UI 提交不再要求整设备空闲。HostWaker、取消、作者操作门禁、
  窗口遮挡／挂起、零尺寸和 surface 获取失败会撤回等待准入；已提交回读继续退休。

## 验证证据

### 原始输出等价

Apple M4／Metal。Cornell（seed 7、透明背景）、材质球（seed 11、白背景）、Rover（seed 13、
Aristea 1K 环境、柔光箱、无舞台、白背景），各 256×256、16 SPP、不降噪。

- 核心提升前后：3 场景 × 4 文件，**12/12 逐字节一致**。
- 宿主拆分后：同样 **12/12 逐字节一致**，包括 beauty RGBA、albedo RGB、normal RGB NPY 及 PNG。
- 配方和 SHA-256 见 [metadata](evidence/pathtrace-rt1-2026-10-05/capture-metadata.json)、
  [核心对照](evidence/pathtrace-rt1-2026-10-05/baseline-equivalence.json)、
  [宿主对照](evidence/pathtrace-rt1-2026-10-05/host-equivalence.json)。
- 原始 NPY/PNG 保留本机 ignored captures；未将来源模型或环境复制进版本库。
- 各次 min/mean SPP 16/16，invalid samples 0。观察耗时不构成重复性能基准。

### 测试与编译

下列命令均使用锁定依赖；构建设置 `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`。

| 验证 | 结果 |
| --- | --- |
| `cargo test --locked -p render --features pathtrace --test pathtrace_preparation --test shader_validation` | 3 准备回归与实际 Metal shader 验证通过 |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --lib core::` | 49 通过，7 个原有真实 GPU ignored 测试未在该命令执行 |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_job` | 4 通过：无 Surface 完成／pause／cancel／resize／旧回读，双 Job，共享域失效，丢弃 encoder |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_oidn` | 缺库错误通过；实际库项另行显式执行 |
| `CELL_TEST_OIDN_LIBRARY=… cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_oidn -- --ignored` | Blender 本机 OIDN 2 实际 CPU 过滤通过，guide 有／无／有、coverage、取消、非法输入 |
| `cargo test --locked -p asset_preview --lib asset_thumbnail -- --include-ignored` | 8 通过，包括 2 个真实 Metal 缩略图回归及挂起撤回准入 |
| `cargo check --locked --manifest-path arena/raytrace/Cargo.toml --all-targets` | Native GUI／CLI 与测试目标编译通过 |
| `cargo test --locked -p eui_winit --lib` | 33 Host 回归通过 |
| `cargo check --locked -p cell_editor --features pathtrace-denoise-oidn --lib` | 正式组合入口编译通过 |
| `cargo check --locked -p cell_editor --no-default-features --lib` | 默认关闭路径编译通过 |
| `cargo check --locked -p eui_winit -p cell_editor --features cell_editor/pathtrace-denoise-oidn --target wasm32-unknown-unknown --lib` | Wasm 编译通过，OIDN Native 代码不进入 Web；浏览器运行未验证 |

共享设备失效用例调用已存在的预算 invalidate，不等于实际 GPU 被拔除或驱动发生 device loss。
Job 测试无 Window／Surface，证明新批次可离屏完成；不代替实际窗口最小化验收。

### Native 运行与视觉

本机 QA bundle 启动实际 Arena：Rover 完成 768²／16 SPP／OIDN，Computer Use 截图可见实际
模型、光追输出与状态；后续窗口已被用户切换为 Sony 录音机的 512²／256 SPP 深度预览。
这证明正式核心已接入原有 Native 演示。新布局仍在 RT2，不能以旧界面截图宣布交互改版完成。

## RT2a 展示配方与 Native 页签

基线：`126f0c571a0becc89ddfecca278fc27e2f833746`。这是 RT2 的第一个可回退边界，
尚未完成整个出图工作台。

- `cell_3d::render_recipe` 共享纯 `StageRecipe`／`StudioRecipe`，嵌套参数不含 GPU、路径、
  Project、独立 envelope 或另一份作者文档。8 灯组、8 展示组合、7 构件及预算见
  [展示配方](../../three_d/docs/render-recipes.md)。
- Arena 每次从冻结 base 组合；源灯、工作室启用和环境独立。既有 floor／pedestal、studio／
  light-box CLI 参数仍服务 RT0 对照；新菜单使用完整八组预设。场景资源和原材质不修改。
- Native 为对象／场景／输出三页，场景含环境／工作室／展示页。选项、滚动与控件实例保留。
  单灯方向／位置／边长／辐亮度，单构件 TRS／表面／可见／锁定可编辑；编辑后显示自定义。
  无效几何字段禁用；小数格式明确，radius 0.04 不再显示为 0.0。
- 锁定无需 GPU 重建，单独复制进上次成功加载的回滚元数据；不会把待应用几何写成已应用。
- 实际 Native 发现 Select 辅助操作只能聚焦。补全通用 Activate／Expand／Collapse、稳定选项
  虚拟节点与按 key 的 SetValue，共用原 SelectionChanged。重复 key 列表变更分配新身份，
  旧请求不能选中另一个重复项；SetValue 拒绝重复 key。

### 本阶段证据

| 证据 | 结果 |
| --- | --- |
| 纯配方／几何回归 | `cell_3d` 3 项通过；全部预设有界生成，有限值、索引、法线与 winding，Halo 深度与最小半径、取消检查 |
| Arena 回归 | 7 项通过；包含 16 种组合可 prepare、重复组合不累加、不修改 base、自定义保留、锁定回滚、真实 XML 三页构建 |
| EUI Select | 11 项通过；包含 3 项新辅助操作／身份／UiRuntime 回归 |
| EUI Host | 33 项通过；Native 辅助操作与 Host 调度原回归 |
| Native 编译 | Arena 两个 bin 构建通过；未升级依赖／工具链 |
| wasm 编译 | `eui`、`cell_3d` 通过；不等同浏览器运行 |
| Metal 出图 | 8 灯组 + 8 展示方案分别运行 128²／4 SPP、seed 17、不降噪；16/16 成功，invalid samples 0；[配方／原始日志／摘要](evidence/pathtrace-rt2a-2026-10-05/preset-runs.json) |
| Native 交互／画面 | 真实 Rover 768²／16 SPP／OIDN；展开菜单并选择圆台，编辑整体比例 0.8 后自定义，锁定后字段禁用；打开 HDR 选择并取消后比例／锁定保留；日光灯组强度 0.6、方向 X=-0.3 的自定义渲染完成，环境选择保持；[画面及操作记录](evidence/pathtrace-rt2a-2026-10-05/README.md) |

原始 CLI PNG/NPY 仍在 ignored captures，没有将来源模型／环境复制进版本库。
128²／4 SPP 是逐项 smoke，不是画质或重复性能结论。展示构件当前是临时预览，尚未接入项目
保存或完整快照；本阶段不宣称已完成 source camera、EXR、接地天空盒、catcher 或光栅分屏。

### 环境与限制

- 环境检查确认 LFS 实体化。Rust 1.99.0、wgpu/naga 30.0.1 未升级。
- 根 Cargo.lock 只新增 render 对已锁定 libloading 0.8.9 的使用；没有引入新版本。
- Arena 独立 lock 修剪原已不使用的包，没有升级余下依赖。
- 缩略图第一次测试编译遇到 `No space left on device (os error 28)`。保留全部缓存，迁移生成的
  `arena/raytrace/target/debug` 至 `/private/tmp/cell-raytrace-ca75-debug-20261005`，以 symlink 恢复
  原路径；源码、模型、asset-cache 和 OIDN 目录未移动。重新编译与 8 项测试通过。
- 当前已有 Project 恢复代码的 6 项 dead_code 警告，本次不改其范围。
- 格式、依赖和文档门禁随每个提交边界执行；浏览器策略限制与 Native GPU 能力分开记录。

## RT2b 源相机与 EXR

基线 `692a9f05`。正式 ImportOptions 决定 scene；同一导入草稿的源映射和 canonical
祖先变换产生只读相机元数据。保留透视／正交、aspect 与 clip，激活后只对 primary 可见性
裁剪；辅助 guide/debug 使用相同射线。源文件选择的候选冻结 prepared bytes，可在无默认
场景时重试；快速交叉输入和取消统一恢复已应用来源，不能把旧几何记为新文件。

Native 正交 FOV 禁用、缩放改视域、平移采用相机 up；GUI/CLI 输出按源 aspect 取实际
宽高，CLI PNG 尺寸断言已修。Host EXR 输入有头部和压缩块预算；DWA/HTJ2K 等不在
本轮 profile 内。取得官方同源 1K HDR/EXR，带摘要缓存菜单与可复现下载脚本。

20 项 Arena CPU、2 项相机数学、5 项实际 Metal Job、1 项 shader，以及 Native 构建、
wasm check 通过；最终状态断言另复跑 3 项。实际 EXR、源透视／正交 CLI 和 Native 出图
已完成。真实最小化后同一新作业完成 1–64 SPP，期间没有 present，恢复显示完整结果。

[证据、命令、失败修正与数值边界](evidence/pathtrace-rt2b-2026-10-05/README.md)。
与 RT0 的三组 coverage 一致；仅 Cornell 全部逐位一致，材质球／Rover 的浮点或 PNG
差值如实记录，不沿用 RT1 提升阶段的“12/12 byte identical”作为新版 shader 结论。
RT3 的多 seed 能量、收敛和细节仍未验收。

## RT2c 第一段：正式光栅外部 HDR IBL

基线 `ff083ca1`。新增 worker 端 `PreparedEnvironment`：冻结线性 RGB 的有界卷积、取消、
完整内容摘要及固定 profile；GPU 沿用正式工作室绑定、共享池、consumer 与 FramePins。
自定义环境替换、退回内置／ambient、预算 defer／拒绝均保留明确语义。独立审查发现旧
half 转换会归零外部低亮度输入，已单独修正外部路径并加入子正规数回归。

[本段证据](evidence/pathtrace-rt2c-2026-10-05/README.md)：6 项 CPU、10 项实际 Metal
材质回归通过，其中 1 项覆盖外部 HDR、共享／预算／原子替换；render wasm check 通过。
没有新增依赖或修改作者格式。本段是正式渲染能力入口；尚未完成 Arena 光栅／分屏、
共享规范导入资源保留、接地背景、shadow catcher 或完整 RenderRecipe 作业快照。

### 同一规范导入快照的保留

基线 `6230ce09`。Host 冻结 Model／Material／Texture／blocks，Model borrow 与 Arc owner
指针一致。唯一 primitive 和材质全部贴图（包括 Trace 不使用的 AO）在 CPU worker 中以
正式 decoder 产生 proof；单次 projection 同时提供 Trace 适配和后续 Raster 消费。
Existing 重组复用 canonical Arc，新的文件／scene 和过期结果仍遵守原 generation 边界。

22 项 Arena CPU 与 1 项显式 Metal 冷 streamed 光栅上传／像素读回通过；纹理 fixture
中心像素为128/64/32/255，外部透明区为0。两个 Native bin、Arena wasm check 通过。
Cornell／材质球／Rover 的 PNG 和三份 NPY 共12个文件与 RT2b 当前输出逐字节相同，
见[同版对照](evidence/pathtrace-rt2c-2026-10-05/canonical-equivalence.json)。没有据此
撤销 RT2b 到 RT0 的差值或替代 RT3 画质验收。

canonical payload只计唯一 blocks 与 verified allocations；Trace 深拷贝、来源 bytes、
规范元数据、PreparedScene及旧／新快照仍分别受阶段上限约束，整体峰值准入尚待补齐。
本段没有把内置样例或舞台从 PreparedScene 反推成作者资源，也尚未接入 Native 分屏。

### 共享灯光与相机入口

基线 `032ad927`，验证完成于2026-10-06。正式 `PreparedPreviewLights` 不创建作者身份，
复用96槽灯光uniform；矩形发光面采用4×4采样，五面旧light-box可表示，超过额度明确
拒绝。主方向阴影复用原入口。独立审阅发现有限但退化的方向矩阵可替换旧灯组，已在
prepare前拒绝，保留有效候选；作者灯光既有ID tie顺序不变。

`render::pathtrace::CameraSnapshot` 使用现有Trace射线基生成正式StaticCamera，保留同一
f64 origin、source aspect、输出尺寸及近远裁剪。零透视near以scene extent×1e-5（下限
1e-20）派生；无far正交相机以冻结bounds加margin派生有限far；调整信息显式返回，
同一值同时进入trace/raster，不静默改作者正值。无限远透视保留None。此策略尚未接入
Arena UI，因此不改变当前CLI对照或默认观察相机。

7项CPU回归、12项实际Metal材质回归与6项实际Metal灯光／阴影回归通过；相机GPU
测试比较大世界原点下透视／正交和两条裁剪，AA边界允许少量coverage差异，不宣称
两种渲染的RGB等价。render wasm及Arena all-targets编译通过，见[本段原始结果](evidence/pathtrace-rt2c-2026-10-05/lights-camera-results.json)。
最初透明coverage回读触发旧thumbnail helper的不透明断言，改为只对不透明clear检查；
既有全部缩略图用例仍保留该断言。Native模式／分屏、舞台共同派生与整体CPU峰值准入
仍在实施；本段没有新增依赖、修改shader或作者格式。

### 舞台生成前的分配估算

基线 `4bb3cabf`。`cell_3d::render_recipe::estimate_stage_geometry` 与生成共用primitive
参数和分段常量，输出精确counts及逻辑geometry retained/scratch字节。专用Builder
提前可失败预留完整输出，section／ring容量有界；标准构件移出当前独占Arc，保守估算
仍包含未来共享Arc的复制。生成顺序和数值公式保持。

4项纯配方／几何回归与2项Arena composition回归通过；覆盖全部预设、counts、实际
retained capacity、取消、非法参数、Halo深度和小radius，cell_3d wasm检查通过。
命令和原始结果见[估算证据](evidence/pathtrace-rt2c-2026-10-05/stage-estimate-results.json)。
这只是Host总账的一项geometry输入；未宣称整个作业/RSS受限，未新增GPU或Native视觉
证据。正式Pathtrace准备forecast和旧／新候选统一CPU准入继续实施。

## RT2c 第五段：正式准备布局估算

基线`2e9e3d6c`。新增正式`PreparationEstimate`和实际retained capacity查询，
准备输出一次精确预留；typed/packed records双份、纹理用途、发光面实例、BVH与HDR
临时数组、诊断元数据均计入。保持filtered/raw混合准入和原三角排序，取消检查进入
诊断统计／clone以及输出分配前。512MiB输出限制纳入capacity与元数据。

7项CPU准备、5项实际Metal Job、1项Metal shader回归通过，render wasm与Arena
Native构建通过。固定seed三例12/12文件和上一RT2c输出逐字节相同；命令与原始
结果见[准备估算证据](evidence/pathtrace-rt2c-2026-10-05/memory-results.json)与
[输出对照](evidence/pathtrace-rt2c-2026-10-05/memory-equivalence.json)。

独立只读审查确认锁定Rust1.99 BTree节点大小、scan临时Vec释放和TLAS输出分配；
取消响应建议已修正。本段估算managed layout，不是allocator/RSS测量，仍不包含
Host旧／新场景、来源和解码工作集。整作业准入、舞台共同派生和Native模式继续实施。

## RT2c 第六段：Host账本与可取消复制基础

基线`aae153f2`。Arena新增CPU预算原语及精确输入复制布局。共享Arc由keeper继续
拥有，原子try_unwrap领取最后所有权；数据在锁外析构完才退款，父子分件固定点回收。
同一账本的别名不额外收费。非共享临时与常驻额度通过reservation／lease原子转账。

10项CPU回归与Arena Native all-targets、wasm lib检查通过；wasm保留11项既有样例
dead-code警告。回归包含未消费消息、旧job别名、超限／取消、并发、阻塞析构、析构重入、
两次受控析构panic，以及输入复制容量／保真／取消。见[原始证据](evidence/pathtrace-rt2c-2026-10-05/budget-foundation-results.json)。

只读审查确认Weak强计数0可早于析构完成，撤掉该方案；keeper实现的panic批次提前
return风险已修正为逐个catch后统一失败。生产加载、解码、图像与输出路径尚未接线，
未宣称整作业峰值，未重复GPU或GUI验收。接下来连接真实所有者和阶段预留。

## RT2c 第七段：生产派生场景与准备准入

基线`0742cd35`。GUI和headless的同一loader现接入进程内2GiB账本。
CompositionPlan消费解析后的临时配方，预测复制／生成／bounds的逻辑峰值；
初始复制直接预留全部mesh／instance／material／light／diagnostic追加槽，
灯组clear不会按最终len退款。更换／关闭HDR时省略原环境复制。

派生输入以CpuOwned保持实际capacity收费；准备阶段先预留有界counting pass，
再按正式forecast准入，PreparedScene Arc的所有consumer均释放后才退款。
HDR读取固定metadata声明容量，增长即失败；224MiB阶段额度覆盖Host直接持有的
压缩／RGBA／RGB／输出数组，解码库内部工作集仍不属于此计数。

18项stage／CPU回归、3项loader CPU与1项显式Metal冷资源光栅回归通过；
132种stage／lighting组合的实际容量均落在forecast内。Native两bin构建、
wasm lib、格式与文档检查通过；wasm保留11项既有样例dead-code警告。
固定seed三例PNG／NPY共12文件与上一版逐字节相同。见[原始结果](evidence/pathtrace-rt2c-2026-10-05/loading-results.json)
和[输出对照](evidence/pathtrace-rt2c-2026-10-05/loading-equivalence.json)。

本段不包含新的GUI／视觉验收。原始模型、规范资源与来源元数据、图像回读／降噪／
导出／上传副本尚未记入，不能据此声明整个Host或RSS在2GiB以内。
Native三模式／分屏、舞台规范共同派生及上述所有者记账继续实施。

## RT2c 第八段：冻结GLB来源阶段

基线`e17df706`。File/Dialog来源预处理在新数组分配前预留144MiB：源文件与
输出各≤64MiB，诊断文本总payload≤1MiB，复制期间两份文本并存；路径／key／
临时文件metadata先限制到1MiB。cache key精确预留，固定metadata文件读取拒绝增长。

冻结GLB改为Host的Arc<Vec<u8>>，移动buffer，避免Vec→Arc<[u8]>整份复制。
bytes Arc与FrozenModel容器分件登记；容器、Choices／Finished别名或单独bytes
consumer的释放均遵循真实所有权。原文件仍只读，没有作者格式变化。

12项Native CPU／调用方回归通过，包括2项新冻结所有权／拒绝前IO、3项源读取／
诊断／错误tail回归、原场景选择／相机／规范证明回归。Native all-targets与两bin
构建通过；真实Rover Metal四个PNG／NPY文件与上一段逐字节相同。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/frozen-results.json)和
[输出对照](evidence/pathtrace-rt2c-2026-10-05/frozen-equivalence.json)。Native专用
代码没有新增wasm范围，本段未重复GUI／浏览器／RSS验收。

规范导入、原始TraceScene、来源元数据及图像所有者仍继续接线。
Node／解码器内部工作集不计入Host managed layout；没有宣称整体作业峰值已完成。


## RT2c 第九段：规范资源输出准入与子件所有权

基线`980aebb4`。生产loader调用预算入口，在规范块复制、resolve正式描述深副本、
ModelProjection输出、VerifiedPrimitive／DecodedPrimitive及完整mip输出分配之前预留。
块由Arc<Vec<u8>>移动buffer；proof父对象与geometry／各mip子Arc分别登记，独立consumer
继续计费。五张FrozenResources BTree的内联K/V采用锁定Rust B=6的保守节点上界，
并计入所有descriptor／LocalId／String／Vec实际capacity；Model共享别名只登记一次。

新增cell_3d纯布局getter不改变作者格式或decoder证明。模型复制预测包括灯光、stream
chunks及UV槽；投影按实例展开draw数，预留中间draw／light数组。mip转换允许原Vec槽复用，
UV与材质的fallible collect按保守容量计数。登记失败／取消保留已登记数据费用，随后由
账本按真实最后owner回收；不以reservation退款冒充释放已逃逸的Arc。

Native loader八项CPU回归通过，覆盖三个新增canonical预算／容量回归；cell_3d全量
87项CPU测试通过，另两项原有ignored。Metal冷规范光栅上传另行实际通过。
Native all-targets／两bin及wasm lib编译通过；wasm保留11条既有dead-code warning。
固定seed Rover实际Metal PNG／三份NPY与冻结阶段相同，非性能基准。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/owners-results.json)与
[输出对照](evidence/pathtrace-rt2c-2026-10-05/owners-equivalence.json)。

本段只覆盖上述managed输出。导入JSON／ImportDraft、验证／遍历map、proof指纹JSON
scratch、SourceViewMetadata、原始TraceScene副本、图像回读／降噪／导出／上传继续实施；
allocator、stack、Node／解码库工作集、GPU及RSS未计数。没有新增GUI／浏览器视觉验收，
也没有宣称整个Host峰值完成。


## RT2c 第十段：原始TraceScene与来源元数据

基线`49d7ab27`。ImportedPreview直接返回不可变Scene／SourceViewMetadata Arc；
生产loader复用它们，notes在Scene冻结前复制，不再额外clone整份诊断Vec。
TraceAllocation按实际proof capacity、材料Alpha／AO诊断、warnings／losses／notes、
实例数与所有Vec槽预测输出，在几何／纹理深复制之前预留。描述／指纹核对仍走正式入口。
Source metadata标签按最多256字符／1024字节精确分配，场景Vec与64相机槽提前预留；
实际layout包含每个名字、key、LocalId与不可用原因。独立consumer继续保有费用。

内置工厂固定球体1225顶点／6624索引、容器和环境容量；公式双倍上界覆盖当前工厂
替换默认字段及短临时文本，loader在生成前准入，最终Arc按实际容量登记。
几何数值／顺序不变；没有新作者文档或作品写入路径。

10项loader CPU回归、8项来源相机回归、5项舞台回归通过，实际Metal冷规范光栅上传
另行通过。Native all-targets／两bin与wasm lib编译通过；Native样例入口仅保留在
Native Host或纯测试，wasm库检查没有warning。固定seed Cornell／材质球／Rover的
PNG与三份NPY共12个文件和原loading基线逐字节相同，非性能基准。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/base-results.json)与
[输出对照](evidence/pathtrace-rt2c-2026-10-05/base-equivalence.json)。

仍未覆盖JSON／ImportDraft、validation／traversal／fingerprint scratch、choices消息、
外部调用方已创建输入的准入、图像等；allocator／Node／解码库工作集／GPU／RSS也未统计。
没有新增GUI／浏览器视觉验收。整体Host峰值与后续Native模式继续实施。

## RT2c 第十一段：读回、降噪与输出数组

基线`639557be`。正式TraceImage提供读回／clone／capacity布局，Host在readback数组
分配前预留并登记不可变Arc，再替换旧图像。作业、消息、降噪上传和导出持有同一owner；
旧epoch读回只退役映射。预算拒绝／登记失败均保留旧图像和snapshot serial。

OIDN四个Rust buffer单独常驻计费，增长期间保留旧lease并预留新存储全量；输出clone
另行收费。部分扩容将绑定标为dirty，成功执行后才清除，错误销毁worker后退款。
CpuOwned先析构值再释放lease；析构panic保留收费并停止准入。降噪上传packed Vec
在分配前预留最多4MiB chunk；PNG RGBA转换与编码消费保持同一租约。

54项Arena CPU回归、2项正式图像CPU回归、2项实际OIDN回归及1项Host OIDN回归通过。
7项实际Metal Job通过，包括读回准入／登记失败保留旧图，以及上传拒绝保留pending并重试。
Native all-targets／两bin、正式render feature-off、render与Arena wasm编译通过。
固定seed三例PNG／NPY共12文件与第十段逐字节相同；另三例实际OIDN＋PNG导出通过，
9份降噪前NPY保持一致。没有比较旧版降噪PNG，也不把单次运行作为性能基准。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/images-results.json)、
[固定seed对照](evidence/pathtrace-rt2c-2026-10-05/images-equivalence.json)及
[实际OIDN运行](evidence/pathtrace-rt2c-2026-10-05/images-oidn.json)。

独立只读审查未发现P1/P2；未进行新GUI／浏览器视觉验收。JSON／ImportDraft、验证／
指纹／遍历scratch、choices队列与外部输入准入继续推进；allocator、stack、ledger、
PNG内部、NPY小IO缓冲、OIDN SDK／Node／解码器内部、GPU／驱动及RSS未包含。

## RT2c 第十二段：来源选择消息与raw JSON树

基线`c6d0649d`。choices输出提前预留4096个label槽及各1024字节UTF-8，冻结为独立
已登记Arc后发消息。Pending持有消息owner，Applied与回滚直接引用已登记来源元数据，
不再深clone标签Vec；channel／独立consumer仍保有收费，最后owner释放后退款。

新增无分配JSON词法扫描，按对象／成员数量计保守BTree节点，按所有value／key计
四倍Value槽覆盖Vec最小capacity与增长共存，按原字符串字节覆盖String和解析scratch。
完整语法／递归深度仍由serde_json检查；扫描按4096字节检查取消。来源元数据／choices
解析以CpuOwned保持raw树租约；importer raw树预留持续至其future完成。没有用既有
formal Meter的256MiB冒充实际峰值，typed glTF／Draft／validation等仍未完整覆盖。

独立审查发现当前gltf-json启用serde_json/raw_value，特殊内部键可二次展开字符串，
绕过普通布局扫描。已在分配前拒绝RawValue／Number保留键，支持混合Unicode转义，
普通字符串值不受影响；复核确认关闭该P1。新增隐藏树与入口回归验证零预算peak、零sink输出。

59项Arena CPU回归通过，含5项新增JSON／choices／入口回归；10项loader CPU与1项
实际Metal冷规范上传另行通过。Native all-targets／两bin和wasm lib编译通过。
Rover固定seed实际Metal四份PNG／NPY与上一段逐字节相同；没有新GUI／浏览器视觉验收。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/choices-results.json)与
[输出对照](evidence/pathtrace-rt2c-2026-10-05/choices-equivalence.json)。

上述布局依赖Rust1.99与serde_json1.0.151的当前features，升级须复核；UI Widget
自身展示字符串、allocator／stack／ledger、第三方库内部与RSS排除。ImportDraft、
typed JSON、序列化／验证／遍历／指纹scratch及外部输入准入继续实施。

## RT2c 第十三段：临时几何规范包装入口

基线`9871f6c4`。cell_3d_tools新增estimate／encode入口，将Host临时DecodedPrimitive
包装为单Model／单Blob，再由正式decode_verified生成证明。原样保留全部静态属性与
四UV，不创造Catalog／Scene身份；版本、projection及所有权仍由Host负责。

默认65536顶点／196608索引，提前遵守正式4MiB单块上限。布局包括encoded、decoded、
Model／UV／chunk元数据和固定64KiB校验／fingerprint scratch；Source／Host容器、
allocator／stack排除。正式同步decode前后检查取消，尚无内部逐元素取消API。

4项新增CPU回归通过，包括8种共享舞台方案的全部构件；cell_3d_tools全量61项通过，
1项原有压力测试ignored。wasm与Arena Native all-targets编译通过。
初次测试Arc双Deref写错导致编译失败，已修；独立审查发现默认8MiB与正式4MiB冲突，
改为estimate提前拒绝并增加超限回归，复核P2关闭。
见[原始结果](evidence/pathtrace-rt2c-2026-10-05/preview-geometry-results.json)。

没有GPU／GUI新结论，也没有宣称Native模式已经接线；后续Host将组合原CanonicalPreview
与临时舞台Model，复用正式renderer及相机／灯组／IBL。


## RT2c 第十四段：Native 光栅与同镜头分屏

基线 `3fed7291`，提交 `89b037cb`。实际 StaticSceneRenderer 与 Trace 共享宿主设备。
Split 使用已发布 Trace 的源Arc、材料generation、相机和显示参数；新targets先完整
encode，再一次register_pair，不在第二项失败时破坏旧画面。单独Raster可继续当前相机。
66项Arena CPU、8项external image、13项材质预览、7项Job及1项shader通过；无窗口
RasterHost实际运行8个舞台与8个灯组，灯组同镜头输出各不同。Native／wasm编译通过，
固定seed的12份PNG／NPY保持一致。详见
[证据与视觉限制](evidence/pathtrace-rt2c-2026-10-05/README.md#native光栅与同镜头分屏)。
桌面锁屏阻止GUI交互；舞台fixture使用完整bounds镜头，不是用户默认近景验收。

## RT2d 第十五段：冻结作业快照与严格回放

基线 `89b037cb`。共享纯参数DTO与Arena envelope分离，保存完整请求而非导航预览。
实际读取时保留GLB／HDR原字节凭据、转换结果及工具摘要，重放在加载前后分别核对，
随后按原pose重定位，不重新fit。格式登记baseline-1/v1，拒绝未知／缺失／重复字段及
算法／输入变化。编码、读取与元数据先预算；PNG／快照以同目录新文件原子发布。

6项共享参数、8项Prepared摘要和71项Arena CPU通过；实际Metal controller捕获、重开
与两作业像素一致。3组固定seed的12份PNG／NPY与RT2c相同且重放一致，3份JSON重导出
相同。自生成GLB的scene 1／正交camera node 2／HDR回放128×64，来源或shader变化
拒绝且不创建输出。Native／feature-off／wasm及格式、文档、依赖边界通过。
[原始证据与失败记录](evidence/pathtrace-rt2d-2026-10-06/README.md)区分无Window GPU与GUI。
RT2d QA应用已构建，桌面锁屏仍阻止本轮按钮验收；接地天空盒／shadow catcher继续，
typed glTF／renderer scratch等仍未完整计入Host预算，不能声明RSS或整作业峰值上限。


## RT2e 第十六段：接地环境投影

基线 `1aaa6c11`。纯GroundedBackground以dome-plane-v1定义有限穹顶＋水平地面，
正式Raster与Trace共用一份WGSL。只改变相机可见环境，secondary／选光／反射不变。
Native环境页5项参数＋开关，CLI及快照完整保留，回放按f64原点差重定位；新模型拟合初值，
同来源重载保留自定义。旧发布帧的settings仍冻结，不套用当前UI值。

7项共享参数、72项Arena CPU通过，4项硬件用例ignored；正式material preview13项、
Job8项、shader1项以及两种投影／光栅追加用例通过。禁用的三例12份PNG／NPY仍与RT2d
相同且回放相同；启用Rover/HDR四文件与JSON重导出相同。Native构建、default all-targets、
两项wasm与文档／格式／依赖通过。NoSpace原始失败保留；仅迁移自生成exe，之后新检查
使用/private/tmp target并复用本任务debug。没有移动用户源码或既有缓存。
[原始证据与16SPP示例](evidence/pathtrace-rt2e-2026-10-06/README.md)说明折面算法、数值和
视觉限制；无窗口证据不能代替Native点击。RT2e QA已准备但未在锁屏下启动。
下一段为独立透明shadow catcher；接地背景不是阴影，也不表示RT2整体完成。


## RT2f 第十七段：独立透明阴影接收层

基线 `f5e6db6a`。共享纯 `ShadowCatcher`＋独立receiver统计，临时+Y平面只从beauty primary miss
采样直接光，MIS=1、独立随机域；U/D/C均值不写入物体HDR或coverage。显示先tonemap物体，再
合成中性黑阴影alpha；GPU插值统计后取比值，PNG straight合同与GPU预乘一致。黑照明没有
虚假阴影，非法估计计入invalid。Pixel48与可选CPU12字节/pixel均在分配前准入。

Native语义控件／CLI／快照参数共享，无作品命令；已应用舞台与加载状态共同gate，回滚保持
互斥。Raster不支持；Split同时检查当前请求与旧已发布帧，暂停旧帧不能被不兼容对照使用。
OIDN保留receiver统计与coverage；当前仅降beauty RGB，接收层噪声仍在。

9项共享配方、3项图像、10项真实GPU Job与shader1通过；2项实际OIDN通过；Arena79项含5项
无Window Native用例通过。Opaque／Mask／Blend、两种投影、黑照明／非法权重、统计插值、CPU/GPU
合成、控制器快照重开与旧Split帧均有回归。禁用12份PNG／NPY与RT2e逐字节相同；Rover/HDR
64SPP开启时物体beauty／guides与禁用相同，新增UDC与PNG重放相同，JSON重导出相同。
Native／default／wasm、格式／文档／依赖与磁盘失败记录见
[原始证据](evidence/pathtrace-rt2f-2026-10-06/README.md)。

范围为direct-neutral-plane-v1，有限SPP比值有偏但一致；不含反射／间接照明，暂不支持环境
相机背景，不删除来源已有地面。没有提高128MiB binding或512MiB consumer以掩盖新增成本。
本任务增量缓存导致临时盘NoSpace，原始错误保留；仅删除本任务/private/tmp增量缓存，随后
改回无debuginfo／无incremental配置。Native桌面点击仍待解锁，不能标RT2完整GUI验收。


## RT3a 第十八段：实际样本guides与降噪量化

基线 `aa32e9ec`。积分器同一primary hit输出float albedo／normal，valid样本同时累积，
背景与invalid清零；不再使用额外中心射线、RGB8或oct。保留平均法线长度。Pixel80的实际
分配、上传、展示和读回一起迁移，CPU两RGB数组布局未扩大；原限制未提高。
透明／纯色OIDN沿用RGB/Ao兼容处理并使guides相同条件化，0 coverage同置0，cleanAux=false。
原始导出是box平均，不把条件化输入当作完整像素重建。OIDN保留alpha／guides／UDC。

实际GPU Job12、图像3、shader1、条件化CPU1和实际OIDN2通过；Arena80包含5项无Window
Native通过。多层Blend8seed概率、常量表面边缘、混合短法线、环境miss、invalid原子更新和
resize均有回归。三例原始6份PNG／beauty与RT2f相同，12份当前输出重放相同。非零origin
的实际CLI重导出／再次回放验证补齐遗漏的shadow height更新，旧renderer profile无输出拒绝。

固定Rover256²、16／64／256SPP各8seed：24/24原始HDR逐字节相同。相对自身1024SPP原始
参照，降噪display PSNR均值+1.04／1.39／1.49dB；透明边缘也改善。官方OIDN CPU CLI按同输入
重现全部48张PNG到1byte内、99%以上字节相同，再取得线性HDR降噪误差，不用PNG反推HDR。
所有命令、算法／输入摘要、分析程序、原始失败和统计见
[RT3a记录](evidence/pathtrace-rt3a-2026-10-06/README.md)。

这是该数据集与自身高SPP的误差对照，不能分离真实系统偏差；固定镜头seed方差增加约
16%／13%／4%，raw variance不变。它不代替独立白炉／能量检查，也不证明闪烁或通用细节改善。
临时对照构建仅stash8个本任务文件，恢复逐字节校验后移除任务stash；现有用户数据未改变。
Native／default／wasm及格式／文档／依赖分别记录；RT3a QA未在受限桌面下启动。
后续进入用途正确mip、footprint和质量档，保持每项前后对照，不合并宣称RT3完成。


## RT3b 第十九段：可选OIDN辅助预过滤

基线`f475d3e2`，提交`bc12cffe`。保持默认关闭；同一worker依次预滤波albedo／normal，再beauty。
每次从原始guides重拷贝，全部成功才cleanAux=true；失败／取消销毁所有filters并清回调。
不增加Rust图像数组，SDK／driver／allocator内存不算Rust预算。选项revision和derived/raw发布竞态
补齐回归。[48次原图／降噪与成本记录](evidence/pathtrace-rt3b-2026-10-06/README.md)仅证明
当前Rover固定镜头数据的误差改善；高SPP seed方差增加，不能宣称运动闪烁已修复。

## RT3c 第二十段：完整mip链与primary footprint

基线`bc12cffe`。TraceTexture复用正式DecodedTextureMip并保留全部源链；Host复制／驻留账本
覆盖每一级和容器。显式多级链不补尾，只对base-only、mip-enabled按用途派生NPOT面积box。
Color线性RGB、linear alpha；Normal向量均值消费时归一化；MR线性；后两者不共用去重key。
同一作者Color链的sampler模式仍独立，共享GPU链，不能重复记入预算导致误拒绝。
完整用途链加HDR保持8,388,608 texels，生成直接追加已准入array，不新增整链scratch。

primary邻接射线共用jitter／seed／projection／near-plane，用cross-product平面bary求导，
nonuniform实例的细长局部三角仍可用；失败显式选保守LOD。opacity、surface、guides同入口，
min／mag独立，mip=None限0，Nearest／Linear mip遵从作者sampler。保持Compact4 binding。
prepared与renderer profiles变更后严格拒绝旧配方，不并存旧算法。

[实际CPU／Metal／Rover与回放记录](evidence/pathtrace-rt3c-2026-10-06/README.md)
分别报告解析fixture、同尺寸多seed、Native／wasm编译与GUI限制。secondary／shadow／emitter
仍LOD0；Mask coverage／normal方差补偿、质量档与其它RT3工作继续，不能宣称整个RT3验收完成。

## RT3d 第二十一段：用途正确缩放与质量档

基线`fb64b2a8`。512／1K／2K／原图从Native语义Select／CLI、LoadRequest、转换receipt到严格回放
贯通。质量变化重新准备原始GLB，取消／失败恢复已应用档位；保持pose时重限定源相机key，
无法验证同一来源／node／pose／projection则标记Custom。转换profile更新，旧GLB配方明确拒绝。

Color在linear RGB空间面积box再编码sRGB，normal／data／alpha线性box；同源不同用途逐槽绑定，
保留TextureInfo及材质因子。缺省minFilter不启mip，与正式源合同一致；完整用途链沿用6Mi转换
预算，正式HDR共用8Mi上限未提高。未知extension用途需缩小时拒绝，原尺寸保留交给正式importer。

[实际分层证据](evidence/pathtrace-rt3d-2026-10-06/README.md)：Node3项、Arena79项、5项无窗口Native
硬件用例通过，Native／wasm编译分别记录。四档带源相机fixture的PNG／raw/guides／配方逐字节重放；
真实Rover512出图，1K／2K／原图明确超预算拒绝。GUI锁屏未验收，Mask coverage／normal方差、
secondary footprint与其它RT3／RT4–RT9继续，不能宣称全部计划完成。

## RT3e 第二十二段：BSDF 能量合同与实际 DropMesh 对照

基线`3ae90913`。普通f、连续PDF与离散mirror事件分开；single GGX/VNDF、互易MS补偿和
coupled diffuse使用同一出射状态／能量PMF。两类连续光源及环境命中保留MIS，delta后权重1；
receiver保持直接白Lambert。129²系数追加在HDR后，266,256字节进入原有预算与摘要，不提高上限。
有色多散射、查表与分瓣反弹上限属于明确近似／截断边界。

[RT3e证据](evidence/pathtrace-rt3e-2026-10-06/README.md)记录生产WGSL194组白炉与互易／proposal
对照、真实非零offset上传、镜面三类命中、独立NDF quadrature及其收敛限制。
通过用户Chrome实际导出DropMesh与Cell共用GLB／相机／发光几何的512²260SPP原始和降噪图。
覆盖面积接近，存在约半像素偏移及明显亮度差；显示变换和降噪模式仍不同，不能用PNG解释成
BSDF能量偏差、画质评分或性能倍率。电动车保持clearcoat／transmission，实际预算拒绝未出图。
RT3其它子项和RT4–RT9继续，不能把外部DropMesh运行等同Cell Web或正式Scene验收。

## RT3f 第二十三段：功率估计与光源选择

基线`781b4dca`。按解析灯单位、发光纹理的有界16点估计、包围球HDR proxy准备proposal；
每灯5%均匀混合、有效HDR与声明灯各2%类别支持，GPU sample／命中使用同一实际CDF PDF。
f64共同归一化后上传比例，Parameters240字节、仍Compact4；预算上限未提高。
HDR乘积与旋转和溢出第一次上传前拒绝；旧算法配方明确拒绝。

[分层证据](evidence/pathtrace-rt3f-2026-10-06/README.md)：4项CPU、25组真实Metal采样PDF、Job16、
Arena79和显式Native5通过；Native／feature-off／wasm与文档／格式／依赖分别记录。
100次128²前后出图：Rover16／64／256SPP跨seed方差-60%／-40%／-15%，guides逐字节一致；
256SPP相对自身有限参照MSE+1.8%，不宣称所有误差改善。Cornell与共用DropMesh材质球完全保持。
当前共用配方PNG／HDR／guides重放逐字节相同，旧配方无输出拒绝。

独立QA应用已启动但实际GUI读取超时；调用栈定位主线程资源目录扫描等待，未进入GPU初始化。
Native点击验收仍未关闭，后续修复启动扫描；RT3固定维度／低差异／输出与RT4–RT9继续。

## Native 第二十四段：后台发现与真实视口补验收

基线`10d7d0ca`。真实QA启动定位主线程目录扫描、OIDN dlopen，以及后台SDK持有dyld锁造成的
AppKit辅助功能初始化等待；目录与缓存检查独立后台，SDK在首个已发布预览后再探测。
取消／失败保持原目录，迟到结果尊重来源／用户操作，关闭不join；读取预算未提高。
Raw默认64SPP，SDK可用只启用派生处理，保持Raw与目标SPP。

完成状态但视口空白被实际截图证实：slot交叉轴Start导致ImageViewport零高，max(1)掩盖为
假目标。pane显式stretch，实际非正bounds拒绝；两行状态／导航padding修正。
88项普通、5项无窗口Native、实际布局三模式×两窗口尺寸、构建／wasm与真实窗口证据见
[Native记录](evidence/pathtrace-native-startup-2026-10-06/README.md)。
真实Rover光追与同镜头分屏均显示；关闭／重开后最终窗口在目录发现期间已响应。
GUI实际导出Cornell768²64SPP raw和冻结配方，CLI回放PNG与重导出JSON逐字节相同。
单次启动／UI操作耗时不代表p95；2.5GiB物理footprint未完整归属，512MiB布局不是RSS上限。
本段关闭上述Mac故障，不能替代完整Native/Web门禁；RT3采样／输出及RT4–RT9继续。

## RT3g 第二十五段：固定地址与渐进低差异档案

基线`8c563cdf`。pixel XY／sample index／seed、固定每bounce16维；相机、选光、BSDF与
roulette地址不随分支改变。六个独立用途域，alpha始终counter并追加候选身份。
counter与四维shuffled／scrambled Sobol共用GUI／CLI／严格必填版本，目标SPP增加保留前缀。
512字节shader方向数、Parameters256字节；仍Compact4，无每像素样本表，原预算未提高。

[数值与真实Native证据](evidence/pathtrace-rt3g-2026-10-06/README.md)：262084地址GPU整数对照、
幂次prefix网格、Job暂停／tile／receiver／16→64逐bit一致，以及320个解析白炉／Blend运行通过。
150次三算法Raw对照：Sobol相对counter的Rover16／64／256方差-24%／-35%／-48%，
Cornell64／256约-22%／-32%，16SPP+14.5%退化保留，默认counter不变。
Cornell256均值差约2.8SEM，有限样本不作无偏结论；解析正入射测量另报告边界。
Native实际切换、导出Rover256²64SPP Sobol，CLI PNG／配方重导出逐字节相同，旧快照无输出拒绝。
参数／CPU／Metal／Native／feature-off／wasm与原始错误分列，输出与RT4–RT9继续。

## RT3h 第二十六段：共享显示曲线与数值捕获

基线`4b05a380`。CPU PNG／光追resolve／光栅HDR共用显示函数，两种必填版本进入GUI、CLI与
严格配方。普通拟合保持，极大HDR避免inf/inf；EV统一[-20,20]，不重置Raw或重新过滤。
Host NPY增加实际uint样本图、有内容限定的完整配方与流式SHA manifest，最后发布；预算受限。

[分层证据](evidence/pathtrace-rt3h-2026-10-06/README.md)：参数6、feature-off库144、共享显示2、
图像4、Job17、实际光栅1、shader1、Arena97及Native GPU5通过。曲线切换的HDR／guides／计数
逐字节相同，实际GUI导出Rover256²64SPP线性图，CLI PNG／配方逐字节回放；旧配方无输出拒绝。
核心／Arena wasm编译分列；广域wasm tests受既有两处Native pollster用例阻断，未伪称通过。

DropMesh重选源相机后的512²270SPP Linear Off／On实际PNG已对照，面积接近且仍约半像素偏移。
Cell更亮、颗粒更多；外部transfer／HDR与OIDN模式尚不同，不归因成能量比或通用画质评分。
排除相机label保留但pose已变、以及一次与历史已过滤PNG完全相同的“Off”导出，保留排除证据。
Native导出后一次AX／屏幕不一致未闭合，用户正在操作窗口后保留其设置；未猜测修改Host。
UI计时含空闲，不能充当GPU基准。RT3剩余细节／闪烁、RT4–RT9继续。

## RT3i 第二十七段：可选生成 normal mip 高光过滤

基线`00cf9606`。在一次用途链解码内缓存近单位／正Z资格，复用binding／uniform reserved字段，
无新贴图／storage；64位缓存节点布局上界568字节，scratch明确收费，不提高预算。
仅primary非零mip、normalScale1的合格生成链使用作者代码1/kappa约定及量化死区；其余回退。
有效roughness共享BSDF eval／sample／PDF／LUT，作者参数与guides不改。GUI／CLI／严格配方同档案。

[实际证据](evidence/pathtrace-rt3i-2026-10-06/README.md)：参数7、资格／预算5、helper168组、Job3
及对齐白炉18组均值通过；核心Job17／prepare9、feature-off144、Arena98、Native GPU5通过。
153次多seed对照在大／中起伏减少假高光，但残余误差仍大；小起伏MSE约3.10倍、seed方差+39.7%
退化，因此默认保持原有。M26执行文件与当前默认HDR／guides／计数／PNG逐字节一致，严格重放通过。
新档控件实际Native视觉、运动、真实模型及一般normal-map能量并未验收；未操作用户窗口。
Mask coverage、secondary／shadow／emitter过滤合同及RT4–RT9继续。

## RT3j 第二十八段：Mask 基底超采样与透明度端点

基线 `e317ebdd`。修复恒定顶点 alpha=1 在 cutoff=1 时因重心浮点舍入产生孔洞的问题，CPU
发光面功率估计同步。新增可选 primary Mask 全材质 base 级超采样，保留贴图／孔洞关联；
原 min/mag/UV/wrap 保留，无新增采样维度与存储。默认仍 mip-threshold，GUI/CLI/严格配方
记录明确版本；不能恢复缩图信息，噪声与带宽可能增加。

[证据](evidence/pathtrace-rt3j-2026-10-06/README.md)：19,194 组实际 WGSL 顶点插值通过，
Mask 基础3／关联4、Job17、选光5、参数8、Arena99通过；Native构建及核心/Arena wasm编译通过。
实际128²64SPP GLB不透明中心平均alpha由 .958903 修至1；半覆盖棋盘由消失恢复至 .499556。
四个最终夹具及严格配方回放逐字节复现，旧配方／未知档案拒绝。未操作用户窗口，新增GUI
视觉、Cell Web、真实模型运动／时间稳定性及RT4–RT9未关闭。

## RT3k 第二十九段：独立辐射校准与输出单位

基线 `4d56aa80`。以已知自发光、sRGB独立oracle、矩形直接光闭式积分和精确像素覆盖校准Cell，
不将DropMesh画面亮度作为标准答案。[实际GPU三项通过](evidence/pathtrace-rt3k-2026-10-06/README.md)：
矩形／两发光三角形8seed均值 .554259/.553863，解析值 .554126，均在足迹／浮点／有限SEM容差内。
两采样档自发光HDR逐位一致，暗部至高光显示转换正确，64²方片面积与质心精确。

纠正receiver U/D的单位为白Lambert出射辐亮度的加权标量Y(E)/π；全部primary样本均值未除C。
QA metadata升v2，NPY数值/布局/预算保持；捕获CPU10项通过。重新输出当前共用材质球供视觉对照，
Raw/OIDN与外部曲线差异分别记录。不能据有限解析用例宣称所有shading normals、MIS或多反弹无偏；
新Native控件、Web、运动与其余RT3/RT4–RT9继续。

## RT3l 第三十段：固定法线合同与光滑极限数值

基线 `fd5d2483`。修复光滑极限中微小 `1-reflectance` 的消减；稳定Horner Schlick补量直接求
解析能量耦合diffuse，选择权重同步。smooth两正类别的CDF阈值按实际u24网格量化，互补质量
一致，避免 `p_mirror=1` 且diffuse PDF仍正的不可访问区间；原粗糙GGX与法线策略保持。

[实际证据](evidence/pathtrace-rt3l-2026-10-06/README.md)：312固定法线配置、194白炉配置、
解析3项、shader1、Job17、选光GPU1、Arena99通过；Native/核心wasm/Arena wasm编译通过。
共用GLB128²64SPP结果与M29逐字节一致，严格回放通过。本镜头没有可见画质提升。
34次面积采样实验仅约1%收益且未完成新增分布harness验收，候选撤出默认并保留证据。
运行生成物集中至 `/Volumes/App/codex`，历史路径保留软链接。真实模型运动／新Native控件、
一般shading-normal输运及剩余RT3／RT4–RT9未关闭。

## RT3m 第三十一段：Native补验收、采样计时与轨迹

基线 `2b875a58`。Native直接复现完成后导出将3.3秒变为873.4秒的错误：snapshot与derived
发布同样返回changed，旧Host按started.elapsed重算。改为单一活动段累计Clock，complete／pause／
cancel／fatal／加载冻结；继续目标和正式尺寸恢复累计，reset清零并立即同步暂停状态。

[实际验收](evidence/pathtrace-rt3m-2026-10-07/README.md)：108 CPU回归、Native构建及Arena wasm
编译通过；独立窗口完成后闲置导出仍4.2秒，活动暂停895/1024的39.8秒不增长，暂停reset为0。
两个实验控件、线性曲线与同镜头分屏实际呈现，GUI PNG/配方与CLI逐字节一致。
36次9姿态Raw/OIDN/aux对照保留：OIDN单帧误差下降约9.8%，固定网格时间残差代理增加约29.8%；
aux约-15.0%／+17.8%，不能宣称运动改善。Host UI preparation重试缺口仅源码审计、本轮未改；
运动补偿、交互时延、真实模型与其余RT3／RT4–RT9继续。

## 第三十二段：UI preparation失败后的空闲恢复

基线`7de19409`。真实GPU最小交错证明：最新CPU红色界面上传暂时拒绝，producer在encode阶段
退休后旧蓝色UI成功提交，共享完成代数不变，Dirty可以进入Wait。新增Host独立恢复需求，
不由旧帧成功清除；既有帧退休后活动窗口一次wake重新上传，成功／失效清除，遮挡保留。
没有在途释放来源的固定错误不自动循环，不改变作者状态与输入语义。

[证据](evidence/pathtrace-ui-preparation-retry-2026-10-07/README.md)：Host37 CPU、显式真实GPU1、
wasm编译通过，同一输入的修复后GPU像素从blue恢复red并返回idle。当前Native故障频率、
浏览器运行与物理device loss未验；不能将该交错作为M26截图停滞已确认根因。RT4分段基线开始。

## RT4a 第三十三段：有界 Host 性能报告与三场景基线

基线`ec5fc02b`。CLI可选性能报告在原流程计时，报告额外16 MiB阶段、384 KiB输出、argv／路径
有界且拒绝覆盖；冻结身份／实际结果，不改变采样／读回。加载含导入／BVH／纹理等，采样含
Host pump／GPU／读回，未拆纯BVH、上传完成或GPU timestamp。

[证据](evidence/pathtrace-rt4a-2026-10-07/README.md)：CPU4、Native构建、wasm通过；真实Metal
33次，Cornell旧／新关闭／新开启报告的PNG／NPY／配方逐字节一致，三个场景各10次输出稳定。
Cornell／Rover／100共享实例的严格回放采样墙钟p50约1.629／0.955／0.342秒（256²16SPP）。
来源首次转换与cache-hit分列，未宣称OS／GPU冷启动；没有性能优化或GUI p95验收。
RT4继续GPU遍历正确性与有界SAH，RT3其余及RT5–RT9尚未完成。

## RT4b 第三十四段：GPU遍历对照与SAH实施前审计

基线`7ad5cb22`。[真实Metal2项](evidence/pathtrace-rt4b-2026-10-07/README.md)通过，
2598射线比较生产closest／BLAS／shadow与同Prepared布局全扫描，含共享实例、负scale、薄面、
Mask／Blend与距离平局；另4个f64简单参考用例。仍共用primitive solver，不能外推全watertight。
独立审计确认median精确预算不能沿用SAH、empty union需中性、重排会改变Alpha噪声与emitter CDF；
生产算法未改。后续先处理来源随机身份，再测有界SAH；RT3及RT5–RT9继续。

## RT4c 第三十五段：Alpha来源随机地址与收尾停止

基线`cae347c2`。Blend hash由prepared数组索引改用source instance／mesh-local过滤前raw
triangle ordinal；复用normal.w和既有meta[3]，288B／160B ABI与容量不增，Prepared／Renderer
档案更新。不是跨作者拓扑变化的持久ID，也未统一平局或emitter CDF。

[证据](evidence/pathtrace-rt4c-2026-10-07/README.md)：同node合法重排的3072ray旧hash
1205签名差异，新hash0；真实GPU3、source CPU1、preparation9／Job17／sampling5／shader1、
Arena108回归通过，Native bins及Core／Arena wasm通过。Cornell新严格回放与M33 PNG／4NPY
逐字节一致，旧profile实际exit1无PNG。尚未新增Native视觉或Cell Web验收。
按用户本轮指令，本段提交后停止；SAH草稿保留生成目录、未接线，RT3剩余／RT4及RT5–RT9未完成。

## RT4d 第三十六段：有界SAH与同kernel性能

开始基线`d37c991a`，已有清理合并到`064dc18b`期间shader变化，初轮对照已排除单项归因。
重建同kernel/source median后30次交替对照：Rover采样／读回p50下降29.3%、run至PNG下降18.0%，
加载／准备增加14.1%；小场景无可靠收益。SAH三轴16bins、leaf≤4／depth≤47、可取消heap median，
checked2n-1预算与先compact nodes后packed的峰值证明保留原512／128MiB限额。

[证据](evidence/pathtrace-rt4d-2026-10-07/README.md)：prepare24（23CPU＋1GPU）、遍历GPU3、
Job17／preparation9／shader1、Arena109通过；Native、feature-off及wasm编译通过。Native Rover
768²64SPP完成，图像与状态实际可见。四seed24次coverage／samples一致，Rover有限平均亮度差
3.71e-7／SEM1.72e-7，不作无偏／一般bit等价声明。历史引用生命周期约束已登记，未实现ReSTIR；
RT3剩余及RT4冷热／索引／8槽／refit、RT5–RT9继续。

## RT4e 第三十七段：28B BVH来源引用工作项

基线`9f4beb0a`。BLAS只排列边界＋过滤前raw ordinal（28B），替代312B完整payload；
之后读取借用geometry填同288B数组，normal缺失时仍走同f64face/f32unit，fill1024项可取消。
GPU布局／profiles不变。Rover mesh scratch13,478,400→1,209,600B，含HDR权重的phase上界
降为4,194,304B；限额未升，不当RSS或GPU内存收益。

[证据](evidence/pathtrace-rt4e-2026-10-07/README.md)：CPU6、prepare9、实际GPU3、Arena109
通过，Native／Core与Arena wasm通过；三场景30次PNG／recipe／4NPY逐bit一致。
Host加载range重叠，不作可靠提速声明。Rover原索引不复用，冷热／属性打包另段验证，
RT3剩余、RT4后续及RT5–RT9继续。

## RT4f 第三十八段：冷热布局候选拒绝采用

基线`fed3f34f`。完成单Vec热48T／冷240T＋16B header候选，不保留AoS双份；
prepared35、GPU3、Job17／prepare9／vertexcolor1／shader1、Arena109、wasm验证通过。
[三场景30次](evidence/pathtrace-rt4f-2026-10-07/README.md)PNG／4NPY逐bit一致，
但Cornell／实例采样与读回p50退化14.3%／15.1%，Rover无可靠收益，未通过性能采用门槛。
候选源码与patch保留生成目录／必要证据，生产已恢复fed3f34f，不添加无收益默认或双算法。
SAH／28B引用工作项继续；紧凑属性／8槽／refit及其余阶段未完成。

## RT4g 第三十九段：显式8槽与共同canonical输入

基线`428c2484`。新增Core／CLI显式Extended8，actualDevice不足8拒绝；默认4与旧构造入口保留。
同AoS／typed records／texture+HDR和固定LUT分成7scene+Pixel，payload不加、CPU无永久copy、
budget不升、patch／pins／resize保持。严格renderer profile锁ABI与shader；回放flag不得覆盖。

[实际证据](evidence/pathtrace-rt4g-2026-10-07/README.md)：CPU1、EXACT4/8 GPU3、Job17／shader1、
Arena112／headless5及Native／wasm／feature-off通过。三场景30次PNG／4NPY逐bit一致，
采样／读回p50本机约-44.5%／-26.5%／-15.4%；资源多4，不称纯GPU或内存压缩。
初shader Visibility packed访问错误已修，并加强初始化scope，不将harness超时误判为生产上传bug。
Rover8严格回放与实际空light80B验证通过。Native选项与GUI回放另段，RT3／RT4其余／RT5–RT9继续。

## RT4h 第四十段：原生ABI事务切换与实际GUI回放

基线`c4a09af2`。输出页增加实际设备资格限定的Compact4／Extended8选择；默认4。
同DeviceResources与PreparedScene创建候选，全部Result配置成功后才替换旧作业；预算或材质
错误保留原作业、图像、计时和选择。成功后重置采样；旧外部图像继续保活，真正注册新完整图
才更新显示ABI，Split也等待同镜头的光栅／光追对。异步GPU验证／device loss不属于Result回滚。
导出在UI线程冻结实际作业ABI，worker不读取后续选择；不改变Project作者状态。

[实际证据](evidence/pathtrace-rt4h-2026-10-07/README.md)：CPU工作台114通过／7忽略，新增
实际设备controller2通过；原生构建、wasm编译和格式／文档检查分列。Apple M4／Metal实际
四→八→四→八，Trace与同镜头Split完成；768²64SPP原生八槽PNG与配方严格CLI回放逐字节一致。
首帧等待标签由controller覆盖，未捕获真实窗口瞬态；GUI计时不能替代性能基准或输入p95。
导出曾短暂等待macOS SavePanel／动态库／文件系统，恢复后保存成功，未据此修改可疑源码。
生成物统一`/Volumes/App/codex/Cell-raytrace-qa/rt4h/`。RT3剩余／RT4属性压缩、refit、调度
与RT5–RT9继续；未接时域历史或ReSTIR。

## RT4i 第四十一段：三种有界流水线key与正式租约

基线`e8edbda7`。正式DeviceResources typed service与SharedGpuPool缓存两ABI各一份trace
布局／compute pipeline，加一份显示shader／绑定／pipeline布局；总三种编译时key。
key包含实际shader SHA-256、用途和固定descriptor版本，服务只持预算，不反向持Domain。
每tracer保留resource＋consumer lease；trace/readback与resolve提交分别pin。未知driver字节
按现有PipelineAuxiliary bytes0规则登记资源数；不把0当作真实内存成本。来源、Pixel和动态
bind group仍独立，不省略上传；resolve格式pipeline仍每tracer最后format，不扩格式缓存。

[证据](evidence/pathtrace-rt4i-2026-10-07/README.md)分列CPU key1、实际ABI3、Job17/shader1、
Arena114与原生controller2、Native／feature-off／core wasm／Arena wasm。真实缓存GPU3验证
覆盖两ABI重复作业、两个显示格式、创建／命中计数、实际compute在途退休、场景／图像／Domain释放、
新设备隔离及exact7显示准入失败的退款／有界warm留存；初测试消息断言错误与修正日志保留。
768²64SPP旧实际GUI配方在新headless严格回放，PNG／配方逐字节相同，未改shader或档案。
单三角32²同设备热constructor每ABI n5，p50约182／139ms降到0.371／0.329ms；只证明
此作业初始化观测，不是纯driver时间、采样速度、cold收益或输入p95。

新应用包生成在`/Volumes/App/codex/Cell-raytrace-qa/rt4i/`，Computer Use被Mac锁屏挡住，
已请求解锁；M40窗口证据不冒充M41验收。新材质候选失败允许已创建immutable warm entry留存，
候选consumer／私有payload返还；异步GPU错误与实物device loss仍单列。RT3剩余／RT4压缩、
refit、调度与RT5–RT9继续，未接时域复用。

## RT4i 第四十二段：缓存版实际Rover窗口补验收

基线`b74271cb`，未改生产源码。Computer Use已恢复访问实际Cache.app，自动加载Rover与
Aristea；Raw／768²64SPP，完成4→8 Trace和8→4→8 Split，实际等待首帧时标明旧ABI画面，
新完整图后标签更新。原生SavePanel导出当前八槽PNG／配方，新缓存CLI严格回放逐字节相同。
[同目录新增真实图片与AX／回放证明](evidence/pathtrace-rt4i-2026-10-07/README.md#m42缓存版实际native补验收)
补齐M41锁屏缺口；窗口计时和工具操作耗时不充当GPU时间或输入p95。
RT4驱动批次计量开始：CLI请求tile仍受Background quantum131072限制，当前报告需区分实际值。
RT3剩余、RT4其余与RT5–RT9继续。

## RT4j 第四十三段：实际tile元数据与有界Host批次诊断

基线`1e733e54`。Core guard仅加sampling_tile只读元数据，真实dispatch才Some；其它Some不冒充
采样。Arena沿原advance／完成回调记录五项Host墙钟，默认不开；先stamp再ready，锁内观察，
最终drain与valid／像素总量检查阻止发布不完整成功报告。两类五直方图与单mailbox固定CPU owner
本机21520B，预算先准入，callback clone保活；pXX为inclusive桶上界，不是GPUtimestamp／GUIp95。
报告明确请求tile、后台131072 quantum、有效上限与实际max tile；初始化scope纠正为不含上传。

[CPU／GPU／运行与矩阵证据](evidence/pathtrace-rt4j-2026-10-07/README.md)：Arena121、headless5、
Core Job17/shader1、actualMetal GPU3通过；新7项CPU合成clock测试与Metadata尾tile33、budget0、
abandoned、生产Host开关逐bit等价分别记录。Core／Arena wasm编译通过，浏览器未运行。
48新进程，Cornell／Rover、4/8 ABI、512²16SPP、seed81，4请求tile×3重复，PNG／四NPY全bit相同。
小tile缩短单批callback等待但Rover总墙钟代价明显；请求262144仍cap131072，计时差不能当
更大批次收益。默认调度保持；矩阵不是纯GPU或Native输入延迟基准。
最终报告scope补齐后严格重放M42 GUI八槽Rover768²64SPP，PNG／配方仍逐字节一致。
RT3剩余、RT4几何压缩／refit／交互计量与RT5–RT9继续。

## RT4k 第四十四段：有界Native语义导航三端点

基线`53228bf0`。可选环境变量启用，默认关闭。有效Orbit／Pan／Zoom后以新epoch fence与
完整实际配置绑定请求，Weak区分已应用scene／job／device，材质／ABI／SPP／tile／模式变化
失效旧记录。连续输入supersede、同相机回返拒旧front；只观察真实GPU完整发布和Registry Arc
更换，回调挂对应UI encoder，未提交则abandoned。三端点都不是屏幕时间；原250ms／质量／
调度／shader／配方与作者状态不改。固定256记录／CPU owner保活，报告阶段缺失、全部分母和
条件成功pXX，不把成功样本推成整体GUI p95。

[证据](evidence/pathtrace-rt4k-2026-10-07/README.md)：最终CPU133通过／10忽略，新collector10＋
controller2；actualMetal controller3通过，包括开关Raw/guides逐位、相机回返／身份／SPP与tile
失效、实际注册/encoder callback及abandon，Native构建／Arena wasm分列。预算测试PathBuf
clone容量预期及新时钟测试多份快照默认栈溢出日志保留，精确门槛和默认测试栈下修复后通过。

实际Rover窗口Raw512²16SPP／8槽，Orbit、Zoom及Split轨迹生成5请求，4完成／1superseded；
preview5/5发布与注册、4/5 timely回调，full4/5。报告valid/complete、无截断或矛盾，late1单列。
条件达到端点小样本preview注册p95约147ms，full UI-command callback p95约583ms，不是显示器／
全输入保证。真实导航后PNG／配方CLI严格回放逐字节一致。Pan未做窗口轨迹、自然负载跨窗
原因仍未证实；默认策略不变。RT3剩余／RT4压缩、refit与完整交互矩阵／RT5–RT9继续。

## RT4l 第四十五段：重复语义轨迹与跨窗退役回归

基线`27a6249f`，仅新增Native controller测试；生产代码保持。Cornell256²16SPP／seed81／
六反弹固定六意图，四／八槽各三重复，共36请求三端点全部到达，16SPP检查点Raw／guides／
samples及camera／settings哈希逐位相同。无窗口、暖设备与阻塞poll驱动，只说明本轨迹；
条件p95不代表屏幕或全部GUI输入。跨窗用显式251ms Host age验证真实旧batch退役跳过低清，
以及已完成低清copy先发布再恢复正式配置两分支；不是自然负载耗时或已证实卡顿根因。

[证据](evidence/pathtrace-rt4l-2026-10-07/README.md)：CPU133通过／12默认忽略，新增实际Metal
两项通过。解锁后真实Rover512²16SPP四／八槽各6导航均完成且preview无缺失，对应相机与
渲染配置一致；preview UI回调条件p95约250／176ms，full约761／583ms。n6仅局部观测，
窗口Pan未覆盖，未新增PNG严格回放；M44旧证据分列。自然预览没有缺失，保留250ms与默认4槽。
当前边界完成；其余RT3／RT4压缩、refit与RT5–RT9未因此完成。

## RT4m 第四十六段：独占CPU快照实例TLAS refit

基线`b9411cb1`。Core新增完整source-order world矩阵refit及精确peak估计，首次准备额外保留
local bounds／HDR积分并纳入CPU forecast。复用几何、BLAS、TLAS拓扑与索引；固定origin/camera，
更新实例inverse/normal、顶层边界、emitter面积与全proposal，先候选验证／cancel再无失败提交。
失败保留旧typed/packed/digest；no-op零工作，CPU上限不增，GPU ABI/shader/profile不改。

[证据](evidence/pathtrace-rt4m-2026-10-07/README.md)：Core189通过／19忽略（含既有GPU light），
新增8项CPU覆盖矩阵、身份、emitter/CDF、padding、peak边界及逐检查点取消；新Metal1通过，
refit后3110射线对照生产closest/shadow/BLAS与全扫描。准备9／Job17／shader1和Arena133通过，
Core wasm及feature-off编译分列。初CPU三项夹具／oracle误判日志保留，修正后不放宽生产条件。
新headless严格回放M44 Rover八槽PNG／配方逐字节相同，新增metadata驻留6008B；不称refit性能。

这是CPU基础边界，Host共享Arc／lease、Project TRS、GPU原地增量上传与退役保活、refit/rebuild
质量门禁未接通；本轮没有新GUI或浏览器运行。RT4完整refit与剩余RT3／RT5–RT9继续。

## RT4n 第四十七段：共享候选与GPU三段增量refit

基线`def69b99`。M46算法提取共同worker，候选只存TLAS／实例／灯与base强Arc；增量header／
数组／scratch全部准入，Host先以零额bind确认base同账本，再收费候选并按最后owner退款。
Core Job接GPU三段copy，4/8定位正确，MR／几何／BLAS／纹理不覆盖或重传。每span即挂serial
receipt，确认才推进；较新请求完整重传，partial无自动rollback。裸scene/accum uses也有encoded／
submitted／Drop fence，全部确认才安装bounds/power、新epoch、新完整帧；旧front继续可用。

[证据](evidence/pathtrace-rt4n-2026-10-07/README.md)：Core195／19忽略、候选CPU14、Arena136／
13忽略，Host新3项；实际Metal增量4项，两ABI×32/64²4SPP逐bit对照完整refit／base恢复。
补MR／empty lights、128B限额Drop／A→B→A、旧front、裸未提交、initial后span拒绝、旧Job回执、
Weak请求票据与pause/cancel snapshot；另1实际GPU验证encoder独自保活CPU费用直到丢弃。
Job17／准备9／shader1、Core/Arena wasm与feature-off分列。初始upload漏receipt及快照误读回
审查缺口修正并留回归；初可见性/Atomic旧名编译记录保留。Rover静态PNG／配方严格重放仍bit同。

GPU/Core与Host预算桥已完成；没有GUI TRS／async worker／Project Command、候选配方资格、
refit/rebuild质量策略或性能采用门禁。callback有新增Host成本，未称输入p95／屏幕时间／总体
加速；250ms、默认ABI与shader不改。RT4余项、RT3剩余及RT5–RT9继续。

## RT4o 第四十八段：有效输入摘要与静态配方资格

基线`1411c161`。静态/candidate共用canonical streamer，不复制全量records/几何；候选替三动态
段和bounds/power，与同base exclusive完全同域，owner检查拒绝相同内容的不同Arc。显式tracer
getter只在初始upload／refit完成后给有效摘要，不放入frame/prepare热路径。Native导出cheap
guard拒绝尚不能被当前静态格式回放的pose，完成base恢复后通过；new_for_tracer冻结actualABI。
不修改既有schema/profile或旧静态文件解释，材料patch与Camera/settings仍由Host分别资格。

[证据](evidence/pathtrace-rt4o-2026-10-07/README.md)：新CPU7含独立旧hash oracle、静态14／动态8
字段敏感性、owner/metadata排除及存储只读；Core202／19忽略、准备9、Arena136／14忽略通过。
实际Metal：两ABI first回归、Host pending/applied拒绝/base恢复及ABI冻结、旧controller capture
回放各1通过；无Window。Core/Arena wasm、feature-off与新headless构建分列。测试夹具默认构造
API误用及Host constructor误用编译日志保留并修正，不放宽生产预算／断言。
GUI TRS、pose格式/配方、完整rebuild质量策略及性能采用仍未完成；不把本段当作整体RT4完成。

## RT4p 第四十九段：稀疏f64姿态配方与CLI回放

基线`7f6a2b78`。Native新增独立pose snapshot身份，static v1原格式／字节不改。256稀疏source-order
absolute world矩阵以16位lowerhex保留原f64；post-stage源序、基础SHA和effective SHA严格验证，
不由GPU f32反推。worlds128N、描述／candidate、shared Arc额外24B独立准入，无keeper budget环。
CLI desired capture与实际image出版资格分开，完成前核actual applied digest，fixedorigin/camera。

[证据](evidence/pathtrace-rt4p-pose/README.md)：Arena144／14忽略、integration CPU2、实际Metal1
通过；两ABI×两Builtin64²4SPP，Raw/guides/samples/内存PNG逐bit对照。真实CLI Materials256²16SPP
姿态图、配方及4NPY最终回放逐字节相同，旧Rover静态PNG／配方也同。shared24B漏计及hash后
cancel审查缺口修正，初TMPDIR未就绪的旧测试失败原日志保留，同额度重跑通过。
Native/wasm编译与无新Window分列；无GUI TRS/作者Command/性能采用声明，后续阶段继续。

## RT4q 第五十段：有界实例姿态 GUI 与异步预览

基线`578e9c7e`。worker一次冻结原f64矩阵，Geometry/Texture保持共享；控件只存256项稀疏TRS增量。
Draft不写来源或GPU，确认一次准备；单worker/latest queue保留来源/Job/device/request票据。
失败保留已确认姿态，ABI/质量Job替换重新应用；非base仅trace，restore完整帧后开放对照。
配方guard拒绝Draft/work/refit pending，使用M49sealed shared pair严格冻结。

[证据](evidence/pathtrace-rt4q-pose-controls/README.md)：新source5/commonpose8、controller CPU3与实际
Metal controller1通过；Native字段输入/Apply/Cancel/zero-scale拒绝/restore分屏实际验收。
GUI256²64SPP raw PNG及pose配方CLI回放逐字节一致，Native/wasm编译分列。
没有正式Project TRS、删除创建、自动refit质量策略或性能采用声明；RT4余项继续。

## RT5 基础参数作者后端

`578e9c7e`落实唯一resource3d Adapter的PBR六参数命令、共享Project prepare、完整Diff与预算。
无变化零计划、完整身份/版本/权限、整数到f64精度拒绝、精确纹理pin/像素保存重开见
[后端证据](evidence/material-pbr-author-actions/README.md)。Inspector与高级扩展继续实施。

## RT5 基础 PBR Inspector 与项目会话

基线`8ee27443`。frontend 11个f64值保留Draft和完整身份租约；App只读授权作者投影，
确认经既有prepare/apply，迟到Applied先消费。保存版预览明示来源，未保存/Draft覆盖仍待下一段。
[证据](evidence/material-pbr-inspector/README.md)：Inspector7、App material24/1忽略、真实Workbench
连续frame/live-author两次UndoRedo回归通过，Native/defaultwasm编译分列。
实际键盘Draft/Cancel/Apply/UndoRedo/Save、文件0.35/0.45、重开0.35与scalar可见已验；
最新cache epoch/旧bundle阻挡修复已补验：实窗草稿取消、确认0.55、保存后球体持续显示，
退出并重开同项目，Inspector、预览与Content同为0.55；原锁屏／失败日志保留。
全任务继续，RT5 HDR/纹理GUI/作者派生预览、RT6–RT9仍不由本段关闭。

## RT5 纹理绑定作者操作与可信局部身份

基线`8ee27443`。统一resource3d新增Add/Set/Remove，Project prepare分配nonce并注入真实
Project/Asset/kind/下一提交版本。raw Add禁止客户端id，LocalId由完整scope构成；Undo恢复
旧对象与新Add分开，不用会回退的作者revision追踪出生。Material-only关系根读取实际Texture
描述及精确pin，完整binding/顺序/引用Diff、no-op和保存重开沿同一Project。
[证据](evidence/material-texture-author-actions/README.md)：scene_editor累计194独立项、
Project lib154、专项unit9/集成3及两包wasm通过，旧schema断言失败修复原日志保留。
只读审查未见确定阻断；纹理GUI、HDR像素、浏览器/作者实时预览另继续，不称RT5完成。

## RT5 半浮点 Texture、HDR来源与通用上传

基线`3eb24e1d`。显式Rgba16Float/LE8Bpixel、typed单payload、finite role/proof、预算与
共享pool/scheduler贯通，RGBA8字节/指纹/双view保持。HDR RGBE/EXR转换保留source SHA，
显式RGB-radiance/alpha discard及RNE量化，沿原Sink/候选图，无新存储。
[证据](evidence/material-hdr-texture/README.md)：格式10、cache23、snapshot19、MetalHDR3+
旧RGBA8两项，Root旧pose/static四文件bit相同/Arena152通过；tools78独立/1忽略、
最终codec14、真实ProjectTexture导入读取复制保存重开2通过。
审查修复scheduler4B尾数、consumer早拒、RLE膨胀预检/PIZfixed reserve，不升总额度。
原失败保留；wasm/featureoff编译分列，实际browser session失败零测试，Native仍等待解锁。
正式HDR环境/Recipe引用、SourceRecord与HDR图像显示尚未接入，不称RT5完成。

## RT5 作者与 Draft 派生预览

基线`40e6446e`。基础PBR候选11f64只读投影，同PR完整保存闭包+授权作者绑定，
完整base Arc owner/session/view/作者版本资格O(1)检查。私有Studio材质slot不伪saved，
几何/投影/model owner/proof与scalar更新分离；取消回Author、确认后dirtyAuthor保持、
Save/项目重开同值，错误清图保完整作者。
[证据](evidence/material-author-preview/README.md)：qual3/cache5/Inspector8/Document2、
App material26/1忽略与realframe2通过；Root修后Metal1 .19s、192px，Draft视觉改变、
Cancel和dirtyAuthor分别PNGbit同，geometry build1/mipsArc共享/Validation none。
审查完整owner缺口修复并留clone闭包拒绝回归，原compile过渡日志保留。Native已补验：
0.55→Draft0.12实际viewport改变142648像素，Cancel与原viewport逐像素相同；确认0.18保持
dirtyAuthor画面并保存。发现Draft底部说明不刷新，修复中；不由画面正常掩盖该缺陷。
Web交互未验；作者纹理变更闭包/HDR材质环境/RT5其它与RT6–9继续。

## RT5 HDR 正式来源导入与图像显示（整合中）

基线`8efd8f10`。新增严格`hdr.texture.v1`来源档案、真实来源SHA/块和Texture精确pin，
共享Project staging、同一候选图、公开导入桥、App菜单以及半浮点派生显示。
[证据](evidence/material-hdr-import/README.md)：Record21、codec16、ProjectRecord2、
桥4、AppHDR8、Image11、helperCPU46通过；旧glTF20及八份canonical SHA保持。
Native菜单生成Texture+Record、RGBA16F显示、Save/退出/重开与三个正文SHA相同通过。
浏览器格式10/codec16/helper7共33实际通过；ChromeDriver原启动失败零测试保留，
不宣称WebGPU/App GUI验收。
审查发现的retained解除、部分发布分类和低分块核实额度均已第三轮修复，见c3df0b05。
Core原writer恢复与完整Head未发布证明0ac12faa，Project lib156／定向3／wasm通过；
App最终17、权限/dirty强化定向复跑，第三轮新普通菜单实窗显示通过。
App注入fault回调与Core真实Applying故障证据分列，未冒充完整App故障窗口验收。
本阶段不关闭正式环境/RenderRecipe/纹理GUI、PBR扩展或RT6–RT9。

## RT5 正式配方与作者来源（接线中）

e8917205建立严格Recipe作者envelope、五组共享参数、真实Model/HDR引用与精确包重绑；
17纯Recipe、6 reducer、3真实Project（含Copy/Portable/readonly）通过，Root格式59/69。
32ed9c18正式App注册／导入／公开prepare／保存重开回归1通过。
f859eb02补完整Definition单一Apply，7 unit/3 Project/wasm通过；三组同时修改仍一次事务。
7c055592完成完整前端表单、候选generation及显式retry，13 Recipe与独立facade回归通过。
00da8bb4/4c874b00固定相机与极值系数准入，4数学CPU与wasm通过。
Host检查点实际创建、曝光Draft/Cancel/Apply、保存退出重开与Model来源精确pin通过；
[分层证据](evidence/render-recipe-author/README.md)。侧栏与下拉提示修复待最终包复验，
HDR来源、未知发布核实与Model/HDR实际预览继续接线，不称最终作业已完成。

96100ac6加入中性IOR/specular三字段作者格式，68项通过／2既有GPU项忽略，旧4 SHA保持；
09f74bb9正式扩展命令与glTF映射，120通过／1既有外部Gaussian fixture忽略。
非中性GPU渲染仍明确Unsupported，GPU30/Fresnel/后续RT6–9继续，存储或导入不当作着色验收。

b4c1d0d0/dcaf3f83建立真正Project核实的封闭作者材质来源，private view不进Project IO，
正确root＋伪Texture/暖cache仍拒绝；2 Core/1 compilefail/4 App/26 memory-runtime及wasm通过。
4d769355完整Author前端来源、whole proof/key/lease、Draft Begin基线检查已实现；
24唯一CPU／1唯一Metal、wasm与Native App兼容检查通过，真正Author纹理改变画面，Cancel逐字节恢复。
[完整来源分层证据](evidence/material-author-preview/README.md)。Host实际读lane／完整来源汇合、
Texture Inspector和未确认纹理Draft闭包继续；旧标量窗口验收不替代本来源的App验收。

a3a60c1d/5cc13f09为HDR Trace输入及Texture独立根，fafd5bb5
将解码共享给feature-off Raster；[环境证据](evidence/material-hdr-environment/README.md)。
Trace8/Metal1与RootTexture2，新增Raster6/实际Browser6/Metal sky1分别通过；
sky字节等价及scalar零重上传不能替代PBR IBL或正式Recipe环境视觉验收。

## RT5 完整作者、写入结果与配方预览的后续边界

以下为2026-10-08已提交边界；实验Host、正式App、CPU与实际GPU证据分开记录。

| 提交 | 已完成边界 | 验证与范围 |
| --- | --- | --- |
| `4d769355` | 完整Material Author来源与原whole owner/key/lease资格 | 24项CPU、1项Apple M4／Metal；不把来源结构当当前UI授权 |
| `b8a38e00` | 同Session/cache的FrozenRecipeInput及小参数派生 | 8项CPU、wasm编译；快速派生复用Model/HDR，不读正文或重解码 |
| `7a5955c4` | 原prepared对象的不透明结果ticket及原writer恢复 | Native281通过／1项既有性能忽略、memory-first179通过、Chrome实际2项；重复运行不累计为新用例 |
| `468c8985`、`4cf74e45` | Recipe光栅消费者与typed Busy资格 | 24项CPU、1项Metal；SPP／降噪仍仅保存，光栅不执行 |
| `fccf688c` | 完整MaterialDefinition单Command/Transaction与可信新绑定身份 | 8项真实Project操作、13项归约；完整Diff、Undo/Redo与feature-off往返 |
| `0a5f730a`、`37740eee` | 完整Inspector与晚到像素保留原Draft | 14项CPU及补充回归、wasm；像素缺失不阻作者编辑，Begin缺来源不能晚补资格 |
| `cf0dd5ec`、`71d64695` | 真作者根Anchor及候选Texture封闭依赖 | 根2项、依赖4项真实Core用例；8MiB累计描述、64MiB聚合资源，provider目录克隆不作为RSS硬上限承诺 |
| `27495552` | 原子材质槽更新与在途资源保活 | CPU8、wasm、独立Metal材质更新1项及旧GPU回归；本提交单独不代表App热路径已接通 |

完整App Host和GUI接线仍在整合。只读审查发现旧Recipe跨Session迟到Applied会无条件
清新Session投影，修复与真实双Session回归在后续App提交记录，不将原提交结果冒充该回归。
Material完整Draft前端已实际走材质槽更新：100次标量变更不增加完整准备、draw检查、
Model验证、几何或纹理fingerprint计数；这项离屏GPU证据待对应前端提交及App实际窗口复验。

配方实窗同字节重开／曝光Draft／用户取消已见真实HDR材质球，取消与重开预览像素一致；
此前整窗白屏没有在带日志重试中复现，根因未确定。详见
[逐次实窗记录](evidence/render-recipe-author/README.md)，不把一次成功归因于新读取守卫。

## RT6 IOR／specular与正式输入的当前状态

`e961bc4c`提供独立f64代数参考，5项CPU通过；它不替代生产GGX／WGSL验收。
GPU30材质记录、六个采样角色、两种ABI、稳定方向损失与数值／统计／性能验收仍在工作树。
已定位近光滑掠射角时先将能量舍入为f32再相减造成相对精度损失；以LUT节点损失插值修复，
保持同一物理档案和读取次数。普通项严格数值门槛与完整炉统计验收继续，统计超标不当作通过。
共享CPU输入布局及可取消深复制开始从实验Host提取，新增3项和原实验2项CPU通过；
正式Recipe光追生产器、批量缩略图与烘焙仍未据此完成。RT6其它子阶段及RT7–RT9继续。

## RT5 完整 Draft 的正式窗口接线与收尾

`b83c3f05`提交完整消费者，`f8879ff2`提交完整作者Host，`beae369e`提交真实Draft输入包装，
`98c41a69`把新完整候选接到原Session单任务与实际文档。独立Host8项、UI9项与feature-off wasm通过；
完成尾Busy与queued Apply互等的死锁由纯排空已完成回执修复，实际一次Apply回归通过。

Apple M4 Native日志包已通过正常菜单/Inspector完成roughness Draft、非中性IOR明确拒绝、
取消恢复、新RGBA8纹理精确pin、Mask／UV／双面、确认保存退出重开。
参数草稿变化96,621像素、取消恢复差0、UV改变裁剪35,704像素。
字段和真实图像重开保留，视口尺寸不同未称逐字节等价。
生成物、统计方法与已知边界见[完整Draft证据](evidence/material-draft-preview/README.md)。

Native中Recipe初次及重读遇到Busy后恢复；`0cc0938a`使自己worker运行期间前景baseline返回PendingBusy，
实际worker32次查询零调用，完成后真实Ready和权限检查恢复；原两项Workbench及wasm通过。
该修不增加重试、不以CPU声称白屏或全部竞争已解决。`79a58917`按真实Project栏位置打开Material，
修正空Hierarchy和旧草稿提示，真实移位／Scene恢复回归通过；这两项新包实窗复验继续。

RT6独立数值矩阵统一更高采样后通过，近镜实际Job及法线矩阵补验持续。
单一活动lobe的f32归一化漏一个u24选择区间已由实际GPU发现并修复，原硬门保留。
极掠射旧炉在新8-seed误差估计下仍有失败；原pooled误差可容纳，诊断采样有重尾，
尚不能裁定生产bias或将其关闭。性能部分样本因shader变化作废，不混入最终性能统计。

## RT6 多次散射采样与 RT8 纯输入前置

新的MS proposal保持物理SS／MS／diffuse及原能量LUT不变，使用95% horizon与5% cosine的完整
混合密度；u24实际质量、稳定逆CDF、ng裁剪null、镜面／连续PDF及MIS统一验证。
最终Apple M4串行独立数值67案例、两种预算、法线420案例和96个实际Job通过；
原194炉在原种子／4096／epsilon下通过，之前失败和原producer对照全部保留。
数值与PDF精度资格边界、最终性能与实际序列化重放仍分开记录，尚未因此完成RT6。
性能旧两次steady样本已superseded，最终门仍要求完整配对采样与不确定性区间。

`3094d7e1`提供借用Model描述的同一投影算法，以及显式一次几何／灯光投影；
原Model/node/light身份和f64世界变换保留，没有新增作者格式、合成Scene身份或来源读取。
Model投影9项（原7＋新2）、物理灯10项、Scene投影23项通过，wasm6.88秒。
新共享输入布局／mip与字符串可取消复制／树预算已完成CPU与wasm门，仍依赖当前RT6输入API，
提交与正式ModelTrace桥、Arena委托及Host消费继续；基础API和CPU通过不代表正式窗口光追模式已接通。

## 2026-10-08 当前批次验收检查点

来源转换修复已提交为 `e95d2070`：NodeIO 前验证原始 IOR／Specular 与 TextureInfo，
保留合法 f64 因子及派生纹理索引，非 8 位图片缩图明确拒绝。Node 六项回归通过，
三项来源保真问题的独立审阅已关闭。未缩图 16 位 PNG 仍交正式导入器按精度政策拒绝，
本提交不增加 16 位材质图支持。

Core GPU30／IOR／Specular／MS、共享输入布局和 ModelTrace 桥仍保留在工作树，**未提交**。
最终 MS 数值、真实作业、六槽加载、ABI、refit 及严格重放已有通过证据；
重放限定为 builtin Cornell／材质球、MR patch 和实例 pose，四目录共 52 文件的来源
关联已核对；Raw／samples／guides／PNG 在原始／重放及同 fixture 跨 ABI 逐字节一致，
不扩称全部 glTF 或所有扩展材质重放。共享布局五项 CPU、实验调用方
27 项 CPU（另一个 GPU 用例忽略）、wasm 通过。ModelTrace 桥七项 CPU、Native
生产编译和 wasm 通过，预算临时分配漏计与灯定义数误作放置数的问题已修复并审阅。
这些结果不代替正式 App／Arena consumer、窗口、浏览器或整体内存总账验收。

### 性能门未关闭

原固定矩阵已完整采集：八配置，每实现 30 次 warm 和 100 次 steady，50 个配对
ABBA 块；另八配置各十对新进程 AB／BA，共 160 个进程。稳态结果为两组通过、
三组环境未满足条件、三组不确定，整体不确定。部分没有观测到活跃编译的 Extended8
配置，中位数点值或 95% CI 上界仍超出既定 5% 门，不能将问题只归为编译干扰。
中位数 5%／p95 10% 的点值与区间上界门均未放宽。Cold 只有描述性统计，
驱动缓存未清空，也没有逐对环境记录，不称冷启动性能通过。

两个隔离候选均没有取得可采纳的性能改善证据，已经回退：Extended8 显式材质读取，
以及纯金属度端点省略零贡献计算。其正确性和失格／无收益诊断原件保留；
BSDF 与数值测试已恢复到原最终 MS 源码，没有保留候选改动。

四次 20 秒 Metal System Trace 成功采集。按本任务 PID、Compute／raytrace tile
及命令缓冲 ID 合并分段后，短跟踪没有观察到新版 Extended8 的 GPU tile 或提交
间隙退步；未启用 occupancy／shader timeline，精确基准计时没有 trace 标记，
不能由此裁定正式墙钟问题的根因或替代性能门。

随后预先冻结的一次独立完整复验保持源码、二进制、四份脚本、采样预算和门不变。
首配置收齐双方 100 次 steady，但记录到 40 个活跃编译观测点；按事前规则完成
该配置后整轮标记 `environment_unqualified` 并退出，未开始第二配置、未重试，
GPU 已释放。**当前环境阻碍性能验收；Core 及其依赖切片不据此获得提交许可。**

本机生成物统一位于 `/Volumes/App/codex/Cell-raytrace-qa`。恢复入口为
`current-continuation-2026-10-08.json`；原矩阵、候选、Metal 跟踪及独立复验分别位于
`rt6/ior-specular-core/performance` 和 `performance-clean-v2`，布局与桥证据在 `rt8`。
后续恢复应先检查 Git 状态、冻结源码与持续运行环境，再决定性能验收方案。
正式 Host 接入和 RT6 其余能力、RT7–RT9 仍未完成；本检查点不宣称完整计划完成。

## 2026-10-08 恢复推进：冻结配方与正式文档光追

`45ab5103` 统一固定 Recipe 相机／追踪参数映射，按来源和 prepared 原点在 f64 中计算后
一次窄化；CPU 十三项及 wasm 通过。`8dd83390` 复用冻结的完整授权资源集合，保持安装／
取图的当前权限核对；相关七项 CPU 和默认 wasm 通过。

工作树中的 ModelTrace 配置包装、App CPU 工厂、Controller 有界派生任务、Frontend
Trace producer 和原 Recipe Document 已接到同一共享 Host 帧。光栅为默认，光追／暂停／
继续／取消只改变临时视图状态；安装和取图核对原 Session、完整候选、作者基线与来源权限。
所有保留配方页的 CPU 上界和 GPU 退休工作统一汇总。隐藏页只清理对应资产；新 cold
回执等待 Busy 核实时先释放旧私有 phase，当前外部 O 变化重新准入而不重建 ready DTO。
完成回执推进下一有限批次仅通知一次，完成／暂停／取消不持续制造空闲反馈。

本轮独立证据分别为：Controller 最终十五项 CPU，10.90 秒；Document 九项 CPU，5.75 秒；
Producer 七项 CPU，0.01 秒；Workbench 最终四项，10.59 秒；原 Host 准备五项，8.34 秒；
默认 Recipe Workbench 最终三项，9.56 秒；同最终 Actor 的 App pathtrace wasm，22.86 秒。
实际 M4 Metal Document 用例验证 513×512、2 SPP、262144 交互量子及批次回执驱动续跑，
6.45 秒；该机制夹具不作为 DropMesh 画质对比或最终收敛图。

最终 Native 二进制构建通过，13.65 秒；独立签名应用包、复制 QA 项目和来源清单在
`/Volumes/App/codex/Cell-raytrace-qa/rt8/trace-recipe-native/native-03`。
解锁后已运行该包窗口，真实出图、暂停／继续与取消通过，但暂停中的曝光草稿触发
资格重试后停在等待状态。中间修复包验证曝光自动恢复、同 epoch／SPP 的显示变化、
取消与确认保存。最终修复补齐健康／来源消失／终端错误／deferred 的期限消费，
两项新增回归确认无新输入时自动派发新候选、同键零重建及恢复后 idle。
最终包实际验证暂停 11 SPP 的曝光草稿自动显示、同 epoch／SPP、取消、确认保存；退出后
重开同一项目保留曝光、默认光栅，光追重新出图后可返回光栅。截图由 CUA 在对话中显示，
未声称导出截图文件、完成 64 SPP、驱动错误日志或性能验收。浏览器光追仍未验收。
文档 530 项、依赖边界、空白和本切片格式检查通过；全库格式检查仍有未修改的
`editor/scene/src/lib.rs` 排版差异，原始失败记录保留。

### 当前 Core 候选与性能边界

恢复后的完整 clean-v3 稳态矩阵为七组通过、一组不确定，原点值和区间上界门保持。
随后仅将 BSDF 恒等 F90 缓存由 RGB 改为标量；独立正确性、实际作业和 473 对产物
（含 Raw、样本、数值与重放）逐字节等价检查通过。短 Metal 跟踪观察到部分改善，
不替代正式性能门。
该标量候选的正式复验仅完成三配置，第三组记录到活跃编译后按规则整轮退出；其中已
环境合格的 Compact4／CounterHash／m1 仍为不确定，不能只归为环境干扰。没有自动重试或
放宽中位数 5%／p95 10% 的门；当前候选尚无整体性能通过结论。

Core 及其依赖接入仍未提交。RT6 透射／介质／清漆／各向异性、RT7、完整 RT8 和 RT9
继续分阶段实施；上述局部验收不代表完整计划完成。

### RT6 薄壁透射的独立数学前置

新增 `render/tests/pathtrace_thin_transmission_reference.rs`，只使用 std f64，不读取生产
BSDF、LUT 或 shader。它固定未偏振标量薄片的两界面约定：先平均单界面 s／p Fresnel，
再汇总内部反射；IOR 1.5 法向反射为 1/13、透过为 12/13。不同于单界面 4%／96%，
也不将 glTF transmission 的基底混合自动解释为此薄片。

九项 CPU 测试通过，覆盖双偏振稳定互补、IOR 0／1 和掠射极限、内部级数解析尾界、
选定中性光滑 opaque 数学基线的凸组合守能／互易、tiny 正因子与非法数值；独立只读
审查通过。这里的零因子逐位验证只针对数学 oracle，不证明当前生产 shader 等价；
tiny f64 支持也不证明 GPU FTZ。作者字段、Command、玻璃着色、GPU、导入和实际画面
尚未由该前置实现。生成物在 `rt6/transmission-reference`，不据九项通过宣称玻璃完成。
该独立测试已提交为 `cc18a1f0`，不依赖当前未通过的 Core 性能候选。

## 2026-10-09 薄片作者合同与正式无窗口前置

T1 工作树新增 `PbrTransmissionProfile::ThinSheet` 与 f64 混合量，默认0，沿现完整
Material Definition、Snapshot、正反 Diff、Undo／Redo 和保存重开。旧三字段高光命令
只修改原字段并保留薄片块；不增加持久身份、纹理用途或格式代际，中性旧字节保持。
严格负例修复 Serde 接受的枚举对象别名和参数位置数组，profile 只接字符串、参数块
只接对象，重复／未知／null／错型拒绝。

领域七项、Reducer 十五项、实际 Project 八项、Importer 十七项 CPU 通过；完整表单
八项通过，10.58 秒，frontend wasm 1.85 秒。GLTF transmission／volume 仍保既有
required 拒绝、optional loss，未自动解释为 Cell 薄片。两个 renderer 对正混合量明确
Unsupported；零值维持 opaque 路径，新增 sampled 绑定对照验证能力拒绝先于资源回调。

实际 Native 表单完成 Draft、取消、确认保存与同项目重开。初次窗口干扰期间出现其他
Alpha 作者变化，该次保存没有作为“只改薄片”证据；在随后明确重开的基线上修改
0.5→0.6，完整文件递归比较只混合量变化，纹理和其他当前字段保留，重开显示0.6。
本阶段尚未实现薄片散射、阴影透过或玻璃图像。

RT8 正式无窗口入口正在实现只读 CPU inspection，复用原 Session、Frozen Recipe 和
Trace 工厂，输出新派生报告而不创建窗口或图像。完整 Job／PNG 组合随后接入。
缓存的 settled 管理上界查询补计树节点、proof／Arc 控制及实际 mip 层；运行中 flight
返回 Busy，不放宽缓存 payload 限额、不脱离计费 owner，也不将它声称为 RSS 或未来峰值。
这些工作尚未完成完整 CLI／生产批量出图验收；Core 性能门仍保持未关闭。

### 本轮独立提交与无窗口 PNG 功能验收

`a1aec889` 提交 settled ResourceCache 的管理上界查询，包含两个可能留存的空树根和
每层 mip 控制头；完整资源缓存二十七项、wasm 检查通过。`5f89206d` 提交薄片作者合同、
表单及严格格式修复，包含渲染器明确拒绝，仍不代表 T2 透射渲染。

正式 `cell_render_recipe --mode render` 已接共享 RenderJob、真实 tracked submit 与回执
退休；保持原保存配方参数，不建窗口或依赖 Arena。固定存储块 PNG 输出先准入后分配，
逐行／块取消，CRC／Adler／SHA 流式处理，无整张编码 PNG 副本。报告与检查模式使用
不同格式，原 Session fresh 核实后先发布 PNG、最后发布完成标记，拒绝覆盖。

十五项 CPU、默认编译和 wasm 窄门通过；Metal 功能用例实际运行两 ABI、16×16／2 SPP，
完整目标一次通过，4.59 秒，包含真实待完成采样／回读取消与回读预算拒绝。独立冻结
二进制又分别执行两 ABI，各 exit 0，重复输出目录 exit 1；PNG 为1132字节且两 ABI
SHA一致，min／mean／max SPP 均为2、invalid为0、validation核实、pending frames为0。

GPU01 的无灯黑环境夹具与 GPU02 的 f32 JSON 表示比较失败均保留原日志，未计通过。
修正只在测试夹具／typed预期，不替换生产环境、不放宽渲染参数；最终测试源码使用
独立版本目录冻结。上述小图只作机制验收，尚不构成 DropMesh 画质、性能或完整批量门。

完整 CPU 管理元数据预算仍开放：公开 payload／直接布局／有限帧预算已经准入，
DeviceBudget、FramePins、pool 注册与其他可数内部堆尚需正式 forecast。报告明确保留
该限制，不用 sizeof 头或猜定额冒充整体512MiB验收；CLI与其 Core 依赖暂保持工作树。

随后尾审补齐 GPU OOM／Internal 与 uncaptured 错误处理：固定512字节 UTF-8首条记录与
原子标记，三类 scope 均核实，异常进入原作业取消／退休；未排空的原Job由 typed failure
保活，重试只排空。注入分类回归和实际待完成作业退役通过，不冒充真实驱动OOM或设备丢失。

最终再把已知 image／RGBA／PNG 共存量提前至 Instance 创建前准入，SPP>1计 first／final
旧、新图像同时保留。实际 Command 保存的4096×4096合法配方在 GPU 启动数为0时拒绝，
尺寸和历史保持；动态 capacity 复核仍保留。当前最终十七项CPU通过，6.10秒，Metal小目标
一次通过，5.41秒；新冻结二进制 `c95302b2…` 两ABI实际出图／拒覆盖均成功，仍为16×16、
2 SPP机制夹具。前述十五项／旧GPU与二进制记录保留为历史，不累计到当前通过数。

`1b4fb1c1` 仅提交独立 WGSL 系数／四类采样概率 helper 和诊断测试，未被当前 opaque
shader 包含，正透射能力仍拒绝。Naga 与六项独立 CPU 数学检查通过；实际 M4 诊断先
发现近 IOR=1 的振幅消减精度问题，等价改写后又发现有效性／极大权重归一化异常。
第一、二轮失败日志及第二轮原始回读保留；第三轮保持相同113行输入与固定误差门，
一次 Metal 检查通过，0.55秒。独立 raw 复核确认105行有效光学系数、109行有效概率，
最大绝对误差约1.74e-7、小系数最大相对误差约5.20e-7，低于原5e-5门。
这只资格化冻结的 helper 样本，不证明全 f32／FTZ 域、实际薄片图像、MIS、跨设备或性能。
RR、薄片 MIS 连接 anchor、几何资格与透明合成仍需逐项冻结，不据 helper 宣称玻璃完成。

`9ccf5882` 提交 DeviceBudget／FramePins 的 CPU 管理布局查询与有条件预测，补计
可能留存的空树根、Arc 对齐和实际退休 owner。真实 pin 树及强 lease 在锁外释放后才
扣除退休量；缺少任一生命周期界限即返回 MissingBounds，不以当前值冒充未来许可。
资源账本26项、SharedGpuPool调用方12项、FrameResource调用方8项以及默认 render wasm
通过。链接该 Core 的既有正式 CLI 小 GPU 目标另一次通过，5.02秒；四个 Core 文件、
八个 CLI 文件及二进制身份在运行前后复核一致。macOS 冷锁分配和平台运行时仍明确排除；
普通 owner 析构尾是当前查询缺口，预测仅在调用方声明并遵守链界限时保守计入。
Pool／注册表／PathTracer 的管理布局尚待接入。
因此完整512 MiB CPU管理上界仍未关闭，CLI／Core 性能采用边界保持。

### 正式配方质量控件与管理布局查询的后续独立提交

`29980052` 为正式配方追加最大／漫反射／光泽反弹数、轮盘起始深度与每批像素数，
保留原23数字行的索引与完整 Definition Draft。轮盘合法0保真；新五项不由 Widget
先钳制非法值，数值意图明确拒绝小数、非有限与越界。非法确认结束对应编辑租约并恢复
最后合法显示，之前合法草稿保留。确认仍是一次正式 definition_set，不自动联动参数。
十七项 CPU 通过，5.47秒；最终范围标签另以真实28控件布局／数字字形一项复验，5.73秒；
默认 frontend wasm 2.88秒。新原生包构建18.34秒、隔离项目与前后源码清单已准备，
当前锁屏阻止窗口输入与保存重开；编译与 CPU 控件检查不代替该验收。

`5e483b3d` 查询 SharedGpuPool 的直接／不可变嵌套管理布局，旧入口保留 Unknown，
命中不执行未用工厂来升级知识。真实 removed Vec 及资源在锁外析构完成后才扣退休量；
外部强／历史 Weak、普通析构尾、工厂峰和逐出 scratch 由显式条件包络负责。
Pool二十项、相邻账本二十六项、默认 render wasm 2.23秒通过。

`690db4cb` 为 DeviceResources 原 typed registry 增加当前直接布局查询，保持同一
SharedRegistry、锁外初始化与原作用域算法；查询仅读类型布局／OnceLock 已发布状态与
String 实际 capacity，不升级 Weak 或执行用户回调。两个表分别取样，嵌套堆、初始化峰、
外部 owner 等六项缺口恒保留，不给完整总额或未来许可。注册表九项、Pool调用方二十项、
默认 render wasm 1.73秒通过；最终文档534项通过。两片独立审阅均未发现范围内剩余P1/P2。
这些查询尚未组合成正式 CLI 的完整管理内存预测，也未改变 Core 性能采用结论。

`c2d1fad6` 提供一服务的静态 typed 直接布局分项与原 device-lost factory 的实际闭包
布局，保留其他生命周期缺口。submitted frame 门禁改为同一账本锁内计数，避免仅检查
帧数时构建完整统计临时树；真实 submit 限制不变。注册表12项、账本28项、Pool20项及
默认 render wasm 1.96秒通过，四条尚未接入的静态 API 警告按原日志保留。

后续工作树中的固定 Pipeline 分项与 descriptor 数组通过显式 pathtrace 的三项CPU、
Pool23项和 wasm 2.75秒。17项受保护源码摘要及文档原正文保持；真正工厂调用另由
正式 render_recipe→Job 的16×16／2 SPP双ABI机制目标通过，5.08秒，PNG摘要一致、
invalid为0、pending为0，实际linked binary前后身份核对一致。该切片仍随 Core 采用
边界留在工作树，不据局部GPU验收宣称完整预算或性能通过。

薄片几何前置仅新增测试与内部能力 helper。真实 canonical sealed decoder→既有复制→
prepare／refit的五项CPU及相关14项refit通过；旧整体digest相等假设因完整SAH重排与
refit保原拓扑不同而失败，按原始实例身份和静态内容／拓扑不变性核对后通过，失败原件保留。
调用原 surface 的54行诊断在两ABI实际Metal运行通过，0.71秒；独立解析108个Pixel80，
50个非风险行每ABI的固定2^-20门通过，法线raw bits跨ABI一致。极小面两风险行实际出现
几何法线为0，不能纳入支持域；首次缺运行标签在设备初始化前失败，未计GPU数值失败。

内部 CPU helper 的七项与 pathtrace wasm 2.61秒通过，检查有限单位轴平面、原始f64世界
矩阵与packed字段，保持作者normal和合法作者值；正factor正式prepare仍明确Unsupported。
helper尚未消费到生产散射、阴影／MIS、诊断或公开profile；本轮17条阶段性未使用警告保留。
实际薄片光路、运行期数值失效反馈、正式图像与保存重开仍需后续原子接线和验收。

后续工作树接入PreparedThinState私有摘要、预算与refit检查：新8项、memory5项、refit14项、
preparation9项通过，pathtrace wasm 2.44秒；t0只新增内联头费用、摘要heap为0。
private qualification draft不安装成假positive PreparedScene，正式positive guard仍拒绝。
新StaticJob callback工厂及固定dispatch数组的真实组合由正式CLI机制目标另验，4.67秒；
两ABI16×16／2 SPP、22项源码身份前后相同。后续Core修改不据此获得该运行资格。

`e57bbfdc` 限定Fixed帧读回容量并查询Signal／真实FrameSubmission callback／单次stats临时树
分项，12／31／14项CPU与默认、pathtrace wasm通过。StaticRecipe runtime和App接线随后
冻结实际配置、原domain及Tracer身份，漂移后只退休、不新增decode；6／4／2项runtime CPU、
App7项及shared wasm通过。真正Fixed(cap1)与profile小目标通过，4.88秒；最终readback
在途时tile漂移实际阻止新增decode和输出，使用原domain排空。公开domain／Tracer置换
尚未由该目标实测，完整生命周期预算未闭合。

独立薄片BSDF helper仅追加函数诊断、不include正式kernel。四项CPU／Naga及313×两ABI
实际Metal通过，0.91秒；保留原312行并追加incoming tiny／below／back诊断。
每ABI实际R179／D7／T47／合法empty7，60项t0 sample/eval逐bit相同；独立raw复算通过，
小正系数误差门未放宽。尚无Material ABI正材质load、直穿链MIS、透明阴影或薄片Job声明。

RendererManagedPlan组合已知registered／one-encoder／one-stats费用，始终Incomplete，
6／3／10项CPU及wasm通过。本机当前CLI limits下两ABI已知heap约12.89MB，其他actor、
历史callback、wrapper、Host与更早loader缺口仍明确保留。prepare前Host reserve接线中，
工厂8项及inspection边界1项、App9项CPU和shared编译通过；该新qualified-plan入口
与已知费用前置组合尚待另一次实际GPU验证，不借此前4.88秒目标冒称已执行。

该前置组合随后用最终归档二进制实际通过双ABI16×16／2 SPP目标，5.61秒；真实调用
QualifiedActiveJob入口，剩余12项Missing仍保留。工厂／准备／App／Plan12项源摘要前后
一致；纯测试计数探针追加后的最终App9项CPU为3.53秒、wasm0.51秒，首轮归档保留历史。
完整CPU峰仍Incomplete，Source loader早期与外部actor／wrapper／历史回调未由这次关闭。

唯一Core的RayInterval查询另在工作树实施：保持原rayline，inclusive minimum与exact
previous instance/triangle/t排除在更新nearest前执行，旧min0 wrapper和原triangle/Alpha/
shadow数学文本保留。新compiled renderer身份切到ray-interval v5，严格拒前一v4；
snapshot负例CPU通过。14场景CPU／Naga通过；首次GPU仅one-ULP距离逐bit预期失败，
两ABI都找到相邻两实例，其他26场景ABI行通过。原始上传独立复算定位为世界理想距离
oracle未计rebased ray的ties-to-even窄化；生产查询不据此修改，不放宽门，原FAIL保留。
后续按实际上传的unit-plane affine输入重建独立精确预期，仍需新冻结窗口验收；同源
wrapper等价不替代旧compiled raw或性能门。共边／顶点同T属保守不可用策略，未发布thin。

按独立packed unit-plane输入求精确预期后，终版还检查真实GPU首距离、source ordinal0→1
与相邻float bits；fresh GPU02的14×两ABI全部通过，0.28秒。独立核对336份执行输入
（含padding upload／pixels input）和28份输出，均与原GPU01逐字节相同；证明修正只在
oracle域与增强断言，未改生产查询、场景或误差门。原GPU01仍记录FAIL，旧compiled raw
守等与新shader性能资格仍需后续门禁。

旧compiled raw守等随后补齐：保留test-only v4两份冻结WGSL，用当前真实PathTracer
编码捕获的两份Uniform和相同Scene GPU buffers重放旧trace_main。四场景、两ABI、
16×16／2 SPP实际Metal目标通过，2.50秒；每组完整20,480字节Pixel80逐字节一致，
采样数2、invalid0、finite、非零guide以及亮场景非黑／黑控制全黑均通过。两ABI的
同场景输出也相同；Root另行解析2,048个Pixel，源与归档binary身份前后一致。

该测试审查发现默认上传预算遗漏COPY_SRC staging峰，GPU前改为测试调用方每帧
32 KiB upload／CPU prepare，并在每次真实submit后wait；上传峰与比较峰分别估算后
取max，最高393,568字节，维持512 KiB测试buffer上限。三GPU error scope和bounded
首条错误均清；失败先保存stage／scope，二进制后摘要由RAII保留。两项CPU／Naga
终版通过，0.14秒、编译7.82秒，先前fixture字段编译失败保留。

这关闭固定旧／新内核像素门，尚未关闭新shader性能、一般全场景或玻璃功能资格。
Optical shadow／continuous-anchor MIS进入下一段实现，positive material guard仍关闭；
原生质量控件保存重开仍受锁屏限制。

StaticRecipe公开owner置换另用独立实际Metal目标补验，2.69秒：首个真实readback提交且
任务／原frame仍pending时，分别替换公开domain和公开Tracer。两例原域各poll一次完成
排空，错域poll、新encoder尝试、提交、图像准入、decode均0，retiring frames／batches
均0；无输出目录，作者bytes／history／revision相同。被换出的完整Tracer持有至原回执
真正排空后释放，未用invalidate／destroy或手清状态制造完成。两源及归档binary前后一致，
独立33项身份尾核通过。CPU组10项通过；终版只新增测试观测后单项RAII回归与完整testbin
编译通过，中间日志format实参遗漏的编译失败保留。此片只新增测试路径和语义等价闭包
包装，不减少ManagedPlan的12项Missing，不据两例声称全部Native生命周期已资格化。

受控薄片 Optical helper 的16场景、两ABI诊断已实际通过，0.57秒。首次GPU失败是旧
opaque锚点参考误用max RGB代理；实际旧proposal使用Rec.709亮度。只修独立参考后，
418份执行输入、shader及raw输出与原失败运行逐字节相同，原FAIL保留，误差门未放宽。
通过覆盖物理Tr、log策略链、有限深度、32/33保护、零贡献、三种delta灯和锚点关系；
rough BSDF部分是完整PDF身份／端点关系门，不作为独立物理精度证明。

随后统一接入正式材质cap/几何owner、同一mixed积分器、诊断位、实际settings借读门、
Ticket私有同快照证明、Job发布屏障与正式预览/CLI反馈。Root整组落源，未单独翻开材质
guard；中性材料记录/digest域保留，薄片域与新renderer身份显式登记，旧v5快照拒绝。
CPU首次两个新增类型/路径错误已修；Render149项、Image/BSDF/Scalar14项、Frontend7项、
CLI10项、shared wasm及快照负例通过。新Image字段所需Arena六处中性测试literal已补，
首次遗漏导致的编译失败保留。文档与格式登记门通过。

新shader严格旧compiled raw对照仍有开放项：四场景中case0两颜色分量各差1 ULP，
其余完整记录相同、两ABI结果相同、counts/invalid/scopes均正常。恢复旧PathSample返回
ABI和完整旧integrate正文后再次运行仍同差异；两次FAIL及原始输入/输出保留，不能据此
断言FMA根因或记严格门通过。实际薄片Job/同快照发布/输出图与Native作品验收继续，
性能、完整CPU生命周期预算和后续材质阶段未因此完成。

正式薄片Job随后用新独立目标实际通过，0.98秒、四场景×两ABI。输入经过真实正材质
prepare，未patch GPU材质：匹配IOR的完全透射精确得到HDR白色1；带色混合有限非黑；
相同t不同primitive返回coincident诊断且无front；RR不足在上传前拒绝、0提交。已验证
SPP1同快照发布、暂停不采样、恢复SPP2、reset新epoch，再丢弃已提交但Job回执未消费的
任务并排空。该drop阶段已wait GPU，不声明GPU尚在运行的取消专项通过。
Root独立解析12份CPU图像捕获／3,072像素，计数及有限值正确、匹配IOR每像素RGBA全1，
两ABI对应捕获逐字节相同。GPU scope清空、26项源／binary身份不变。正式Project/CLI
薄片来源、保存重开及输出PNG/report还需接入验收；旧场景严格1 ULP差异仍开放。

正式Project→CLI薄片目标随后通过，3.74秒，两ABI PNG逐字相同。材质与配方由统一
Command确认并SaveAll，只读Session重开核作者字节；报告来源对应generation11／RR2的
真实保存版本。测试再由Command保存RR1负例，generation13仅该值变化；创建GPU前拒绝、
无输出、值与历史保持，未拿当前负例误判先前成功报告。PNG16×16／2 SPP、invalid0、
pending0，40项源／历史对象／产物身份核对通过；cursor为null，未覆盖非空cursor。

Mac恢复可控后，质量控件历史归档包补Native验收：合法值进入Draft，越界33保留最后
合法7，Cancel回原6；五项质量草稿不改保存，Apply确认未保存，CmdS只发布五项修改，
重开UI为8／8／8／8及batch2048。该包质量三源与当前相同，旧shader背景不当新Thin证据。
当前源码另构建隔离Thin包，14.49秒、签名binary `ca9cdf8b…`，实际GUI从RR1不可用修成
RR2；再编辑Material的IOR1.5／factor0.5及输出256²／16SPP／2048batch。每次Draft文件
不变，Apply/Save只改期望字段；菜单退出后重新打开空文档启动状态，UI与文件均保留。
重开的当前源码光追再次完成16/16 SPP，可见受控薄片画面。native进程退出未另以OS验证，
几次CUA调用长延迟不当GPU耗时；前台图未raw导出，不宣称GUI/CLI逐像素等价或复杂玻璃画质。

正式运输特化随后接入：同一canonical WGSL的mandatory常量从实际PreparedScene派生，
缓存四个trace key（两ABI×Opaque/Thin）与一个display key，费用按实际类型和登记上界
同步，Missing不减少。四种精确v7快照身份核capture/replay实际变体与input profile，旧v6
拒绝。153项CPU通过；正式四场景×两ABI的全Pixel80旧/new守等通过，1.43秒，原两处1 ULP
恢复相同且旧失败原件保留。311项独立检查确认输入未改、所有旧/new记录相同。
特化Thin四场景×两ABI目标通过，2.48秒；12份图像与上一版逐字节相同，309项独立检查
通过。新CLI再实际完成双ABI PNG/report，2.72秒，输出仍为原d2711793摘要且作者负例保真；
shared wasm及默认关闭编译通过，快照十项CPU通过，实际缓存变体资格不借原型结论。

清漆scalar作者首片也已落源：typed weight/roughness/IOR/tint，全默认省略；weight0非
默认其它值继续保存但不启用渲染。旧IOR/spec操作保留Thin与Coat，完整Definition/Diff、
Draft、取消、单事务、Undo/Redo、保存及只读重开沿现有路径。Domain9／Importer17／
Command17／Project9／Form2／Inspector8共62项CPU通过，active两renderer明确Unsupported；
另两项renderer guard回归与feature-off清漆用例通过。没有新纹理角色或KHR clearcoat部分
映射声明；清漆BRDF与Native清漆控件验收仍待后片，不能据参数保存称清漆画面已实现。

### 清漆作者独立提交与独立 CLI 进程（2026-10-09）

清漆作者首片 `3fe84a68` 提交 11 个源码/回归文件与 5 个文档：weight/roughness/IOR/tint、
严格 wire、完整 Project Definition/Diff、Draft/Cancel、保存重开及 ImportLoss 边界。
仅 HEAD `3de63f62` + 11 文件 overlay 的独立副本 Cargo check 通过（42.52s）；
当前工作树相关 CPU 62 项通过，另 2 renderer guard 回归通过。没有开启 active coat 渲染。

当前工作树正式 CLI binary 的两次独立进程出图均 exit0，实际 Compact4/Extended8、256²
每像素16SPP、invalid0/pending0、三类 scope 核实；PNG 与独立解码 RGBA 全字节相等。
同一只读项目109个文件 SHA 前后不变，证据见 `native-current-01/cli-standalone-proof.json`。
此前 library 函数调用的证据继续保留，本记录补齐真实 standalone process 入口；不扩展为
质量或性能资格，完整 CPU budget Missing 仍保持。

新版 Native 包 binary `98814832…`、前置快照134项无漂移，当前 Startup worker 实际卡在
`ProjectWorkspace::open_current→fs::read→open`。TCC 日志明确 RemovableVolumes prompt；
CUA 对 UserNotificationCenter 安全禁止，已请求用户系统授权。没有改 TaskHost，也未将
空项目窗口记作 Native 作者/光追验收通过。清漆 BSDF scalar layer 后片继续实现。

### 定长读回资格与正式共用场景（2026-10-09，继续实施）

静态 CLI 已使用原 Job 私有资格创建容量1的无订阅 frame，校验 owner/限额/序号与封闭
状态，重复 signal 和 wake 订阅在分配前拒绝。Renderer CPU362项通过（28项GPU忽略），
App相关CPU23项通过（4项忽略），shared wasm通过。新的实际独立CLI两ABI输出均exit0，
256²/16SPP、invalid0/pending0；PNG与此前及两ABI之间逐字节相同，项目111文件SHA不变。
prospective/普通/严格资格分别仍有13/12/11项Missing，完整CPU预算保持Incomplete。
ordinary/foreign/sealed frame随后在真实Metal两ABI、三公开入口共6例通过（0.74s）：
拒绝前保留原Job真实提交回执，资源/帧/pins零增量，图像准入及decode均0；原队列排空后
pending/retiring均0。foreign两Job实际peak最高576,032字节，未以Drop清除原回执。
Arc解包重包装身份CPU回归另通过；首次筛选模块名错误的0tests日志保留，不计通过。

共用GLB与黑色HDR通过正式Importer、Recipe Command、SaveAll和只读重开创建新Raw260
项目，配方保存重开字节相同。源为67,838三角、8材质，保留三个真实发光面；512²/260SPP
与源相机参数显式保存，Off降噪为独立Raw配方。导入记录保留matrix→TRS近似及camera
仅来源保留的损失，未声称完全Exact。首次CPU inspect实际拒绝resource snapshot bytes：
配方作者256KiB context被误传到模型loader，已定位窄修，原8MiB描述/64MiB资源与512MiB
总预算不增加；完整260SPP出图尚未开始。

随后按该窄修拆开作者读取context，真实575,976字节连通网格回归通过，显式256KiB调用方
限额仍拒绝；首次新增测试三处类型/导入编译错误修正，原日志保留。原共用项目CPU inspect
通过，已知准备布局约48.1MB。完整512²/260SPP实际两ABI出图分别8.85/7.63秒，
invalid0/pending0、三类scope核实，PNG全字节相同，项目142文件不变。渲染阶段已知峰值
约117.6MB；完整CPU生命周期预算仍Incomplete，不用这两个时长授性能资格。
原始画面相对已存DropMesh参考更亮且噪声明显，显示映射/积分/降噪需分别对照，参考不作为
物理真值。当前正式CLI仍只Off，本轮没有将原OIDN参数改成已验证降噪能力。

清漆smooth候选调用实际canonical base，两ABI Naga及固定矩阵结构2项CPU通过；695行
GPU矩阵与独立数值门仍在审查/实现。active coat生产拒绝保持，不能据结构校验称清漆渲染
完成。上述证据均在本机统一Codex生成物目录，RT0–RT9完整任务仍未完成。

### 正式OIDN与smooth清漆接入（2026-10-09，持续验收）

正式CLI已复用共享OIDN Worker，显式库路径、单线程Prepare/Grant/实际join、typed未退
失败保活和optional报告沿原保存Recipe接入。Off与此前Raw260 PNG全字节相同；Oidn及
Prefiltered同模型/相机/512²/260SPP实际成功，alpha262,144字节全相同，项目168文件不变。
两滤波模式worker预测/实际均12,583,104B，返回布局11,534,504B；辅助pass为0/2。
集成CPU28项、Host最终5项（含无progress超时与Finished不等join）、非法selector4例、
Native feature-off及wasm通过。SDK/线程私有heap和完整512MiB生命周期许可继续未知。

清漆helper固定695行/99个重复CDF边界请求在两ABI实际通过（3.36s），2,537项离线身份
检查成立。SS每ABI39个非零固定点资格、259个零密度、185个传播窗资格，最宽窗约183%；
QMC12只验证同4096有限样本f64/f32关系，非半球能量证明。执行前checker第二阶段CDF
自证问题已修复；一次旧参考版本误报已按当前SHA撤销，没有据此改生产或放宽阈值。

随后Material30→32原子接入：独立coat records、f64窄化前cap、同场景Thin/Coat组合拒绝、
六固定trace变体、完整eval/sample/PDF/MIS、同快照验证后发布、v8快照与旧v7拒绝。
Root审计补修跨bounce/endpoint/NEE的正物理乘积下溢，复用原受检运算，不改opaque正文。
Render369项CPU及App30项通过，wasm通过；快照10项及清漆派生身份/旧版本拒绝单项通过。
私有has_coat在checked构造时缓存，避免热路径扫描材料，五项pipeline CPU通过。

旧Material30 v7原文经仅测试的布局重打包与新Material32作业对照，四场景×两ABI完整
Pixel80逐字节相同（3.32s），194项尾核成立。旧新原始payload编码不同，只对齐其合法
表示；实际upload≤32KiB、已知载荷≤396,672B，原512KiB专项限额不提高。新布局ThinJob
两ABI八例通过（2.19s），12份图像数组与迁移前相同。

独立CoatQA正式导入/完整材质一次Command/Save/只读重开完成，256²16SPP、5-5-5-5两ABI
实际PNG相同、invalid0/pending0，新项目148文件不变。原Common的8个材质为floating，
因此没有修改其材质；其168文件仍保持。小图功能证据不替代260SPP质量、Native或性能。
控制Job首次两轮失败来自测试把w0原opaque前台/重置规则当作受控Coat规则，原失败保留；
第二轮active五例和真实封闭盒第四次物理乘积下溢numeric16已通过，测试范围修正后继续。

最终控制Job七场景×两ABI通过（0.58s），原输入/预算/tint误差门未改。w0明确沿用旧opaque
前台与重置规则；active coat保持验证读回后的同epoch发布。12个正场景的暂停/恢复/重置/
drop回执排空与tint²/镜面/黑色关系成立；两个封闭盒场景真实第四次乘积到2^-128返回
numeric16/invalid256，CPU image和front均拒绝并排空。36份RGBA均值/样本数组保留，
并非完整Pixel80；完整旧新Pixel80门为上一独立目标。执行过的候选原字节已提升为永久
`render/tests/pathtrace_clearcoat_jobs.rs`，版本化原两次测试失败保持，不以最终PASS覆盖。

GPU04补充失败Job的原域退役三计数硬检查，实际submitted/retiring frames/retiring batches
均0（0.60s），36数组与GPU03原件相同，127项独立尾核通过。生产审阅当前范围未见未关闭
P2；这一结果不授性能、Native或完整内存资格。

底层Frame与两份Core登记元数据布局已分别提交为`9ee02b47`、`dec9eb32`。真正独立验证
使用HEAD78d加指定文件的完整副本：仅Frame17项CPU通过，三个Core文件组合102项CPU
通过（10项GPU忽略）。没有借工作树CoreIR/Model bridge/CLI通过冒称独立构建。
其它依赖链仍待整合提交；原性能clean-v3为7通过/1不确定，当前Material32源变化，既有小图
时耗不替代新版本性能门。Native清漆窗口的磁盘授权与实际验收已在下述后续记录关闭。

### Native 收尾、独立 PNG 提交与性能窗口结果（2026-10-10）

用户明确授权磁盘后，Native02 实际完成清漆 Draft 不改保存字节、取消恢复、一次 Apply、
CmdS、正常关闭与重开；重开值为 weight0.55、roughness0、IOR1.6、tint[0.9,0.8,0.7]。
正式配方切换光追后真实显示16/16SPP，工作与前台epoch一致；正常菜单退出且自有进程
结束。新Session的Undo未执行，不宣称完整Undo验收或本地PNG导出。Native二进制SHA
为f379d051…，完整2119源文件在构建/包装边界冻结；证据见本机
`rt6/clearcoat-author/native-current-02/gui-author-runtime-proof-01.json`。

纯PNG writer在dec9独立HEAD overlay实际3项CPU通过（0.02s），随后仅5文件、299行新增
提交为`e2ca4386`。未把CLI、CoreIR或其它WIP带入该提交。当前Material32 internal ABI
124行两布局实际通过（0.80s），refit两布局实际通过（5.42s）；这些功能证据不授性能采用。

Material32固定opaque性能资格封存两端新N2000二进制、9891源文件、四脚本、控制器与证据。
连续60秒前置观察合格后，按事前全8配置/每方2000steady/1000paired ABBA方案启动一次。
前三个Compact4配置环境合格并完成；第四个Sobol4/metallic1于steady838之后检测到外部
cargo/rustc活动，共8次失格观测。依冻结规则收齐第四组后collector退出3，状态
`environment_unqualified`，Extended8四组未启动。四组均为每方2031CSV行、2000steady、
4000顺序条目，离线准入核对与冻结身份复核通过；未执行部分统计采用、未自动重采，
原Core性能门仍未关闭。原始数据及closure在本机
`rt6/ior-specular-core/performance-current32-2000-v1/`。

粗糙清漆继续数学前置：由atanh(z)/z的积分界得到尾质量
`T_D <= 2alpha/sqrt(1+alpha) <= 2alpha`，避免GPU log/atanh且保留固定mu下r趋0的连接。
64项f64见证仅辅助推导；WGSL重结合、运算误差与FTZ、实际eval/PDF/PMF及两布局GPU门
尚未关闭。生产roughness=0 guard保留，未把数值见证当作连续或f32实现证明。

后续实现精确有理数binary32端点原型（80项）、32角度闭区间表（3456项见证）与整数
跨区间选取（481项边界检查）。独立审计确认理想模型公式，但明确实际normal/dot、
coat eval上偏与VNDF/PDF未获资格。每材质256B表、共享132B边界仅候选逻辑载荷，
未接生产Material32或授予全内存预算。33项边界搜索需要最多6次，不沿用初稿5次估计。
整数WGSL原语Naga首次因pass保留字失败，仅改名后1CPU通过；实际Apple M4/Metal
102例、1896B完整输出与CPU预期逐字节相同（0.31s），三类scope为空、uncaptured0。
构建前后源码/二进制封存一致，临时Cargo目标准确恢复。该诊断没有正式渲染ABI、BRDF、
Job或Native资格含义；工件位于本机`rt6/rough-coat-plan/f32-certificate-01/`。

### 粗糙清漆数值候选与新现场对照（2026-10-10，继续实施）

Q20方向原语已逐段实现整数位解码、64位norm/dot、84位乘积/平方根及Q24商，227例
完整原件与CPU精确预期相同；方向包络到非均匀32项衰减表的串联原语也实际通过。
这些仅覆盖观测input bits对应的unit参照与理想层表，不授上游几何或完整BRDF资格。

独立rough lobe候选按同frame GGX/Schlick模型、无alpha floor实现eval/sample/PDF。
两canonical header实际各2000行，旧采样图0硬错误，但220行方向窗口精度未资格。
初分析器tuple/list误报输入差异，保留原件并仅用CLI容器适配修复，旧窗口、夹具和
1/1024精度目标未改。新采样图使用u24整数phase、degree13/14多项式及等价正项投影，
显式记录派生unit坐标回投；GPU前修正FTZ下tiny u可能被当零的准入，整数decoder319
位案例通过。v2两header实际0.62秒，各2000行/640000B完整输出相同，独立冻结分析各
1500 point、496 exact semantic、4 horizon precision-unqualified、0硬错误。原220行及
全部先前失败保持；生产roughness=0 guard未开放。证据位于本机
`rt6/rough-coat-plan/rough-lobe-numeric-01/`、`rough-lobe-numeric-02/`。

用户重新打开DropMesh并手动导入共用GLB及同一49B black.hdr。现场已核对来源相机45°、
512²/260SPP、5次反弹、ACES/gain1、OIDN关闭、额外stage关闭；新Raw PNG真实导出。
Chrome扩展的file URL权限仍拒绝自动setFiles，与已关闭的Native磁盘授权是不同边界；
没有扩大扩展权限。下载已移入Codex目录并保留旧路径软链接。新图和Cell构图/alpha近似
一致，但共同全不透明区域显示亮度约0.624530/0.218908；这是显示编码统计，非线性辐射
度或噪声估计。源审计33条几何流、8材质因子/当前来源SHA一致，灯板方向与面积保留；
换同black HDR后差异仍在，不能把参考图当物理标准或调曝光硬匹配。

当前源定向实际辐射校准：虚拟catcher矩形/发光三角形8seed通过（9.77s），其beauty为0，
不等于真实材质验收；真实材质Lambert/rough NEE/MIS/近镜面/delta HDR两ABI8seed通过
（62.35s），原确定性预算/SEM门未改；直接可见emission raw bitexact及LinearClamp单次
sRGB/EV检查通过（1.23s）。这些有限解析案例不覆盖复杂球体所有路径，也不确认DropMesh
ACES和单位口径相同。真实材质复验未启用raw额外归档，保留原始log，不伪称有新raw包。
现场图及校准证据在本机`dropmesh/live-2026-10-10/`。原Core性能采用门仍未关闭。

### 2026-10-10：共用场景单位与显示口径继续排查

- 新增真实材质 Lambert / mesh emitter 的全局单位回归：所有几何、正交相机及裁剪距离统一乘 0.01、1、100，光源辐亮度保持原值。两种正式 ABI、8 固定 seed 实际 Apple M4 Metal 通过（1 test，26.46 秒）；独立面积积分目标与原有 `2e-4 + 2 oracle convergence + 6 SEM` / `SEM < .002` 门不变。证据位于本机 `dropmesh/live-2026-10-10/current-radiometry/uniform-scale-proof-01.json`。这只验证有限平面场景，未授予复杂球所有变换/遮挡路径资格。
- CUA 只读已加载公开 WebGPU 输出源码，确认 DropMesh 的 ACES 含输入/输出矩阵和 `/0.6`，末端采用 gamma `1/2.2`；Cell 使用 Narkowicz 单通道拟合及 IEC sRGB。合成线性灰阶的独立 CPU 比较显示两种显示映射确有差别，但尚不能解释现有共同不透明像素的巨大明暗差；没有修改曝光或重调参考图。公开代码版本为 `I18nProvider-3b240a01.js`，合成比较证据在同目录 `display-curve-comparison-01.json`。实际线性像素值仍需额外证据。
- rough coat 的 v2 原四个 horizon 案例保留 precision-unqualified 分类；独立 review14 推导的 exact-axis / alpha1 / u24-center 同模型等价式正在作为新 v3 工件验证。生产 roughness 准入尚未放行，旧输出与检查窗不回写。

### 2026-10-10：共用球直接光与路径深度诊断

- 只读独立 GLB world/保存变换审计未发现非均匀缩放、负行列式或前脸法线翻转；独立几何算出的 prepare origin 与旧正式报告逐值相等。48×48 CPU 面板积分在前脸给出弱直接光候选，尚未计算像素 jitter 范围、多次反射或严格 quadrature 误差；Python rough reference 尚未与 Rust 参考交叉资格化，不拿候选数值临时定 GPU 容差。
- 通过正式 Project Command 新增独立 `CommonDepth1Raw260` 与 `CommonDepth2Raw260` 配方，仅改三个路径深度字段，每份完整定义确认各一次事务；保存、只读重开精确一致，原 Raw260 与既有资源内容不变。原 168 个文件仅 HEAD 元数据更新，新增 26 个文件。当前源正式 CLI 的 Compact4 实际出图分别 5.50 / 6.60 秒、260 SPP、invalid 0、pending 0，三个 GPU scope 通过。
- 一／二／旧五跳 PNG 诊断显示部分区域随反射加深变亮，中心与所查前脸像素显示字节基本不变；这是显示编码观察，未输出 raw linear ROI，不能当独立辐亮度资格。明暗差异保持未解决。本机证据：`dropmesh/live-2026-10-10/common-depth-diagnostic-01/formal-depth-proof-01.json` 与 `audit-scale-display-02/README.md`。

### 2026-10-10：rough coat 精确 horizon 新 v3 数值工件

- 新版仅 exact raw-axis / r1 / u24-count-center 使用同理想 VNDF 的等价方向 `(polycos, polysin, 0)`；signed-zero 接受、任何非零 near-axis bits 不匹配，没有 snap、epsilon、重采样或生产准入变更。独立 review14 的整数/实数证明、review15 检查器与输入在 GPU 前冻结。原 2000 输入前缀逐字节保留，追加 152 行边界反例。
- Apple M4 Metal 两种 canonical header 的纯 helper 实际捕获 0.53 秒、每变体 2152 行 / 688640 字节 / 34 batches，完整 raw 逐字节一致，三 scope None / uncaptured 0。它不是 formal PreparedScene/ABI 资格。两份独立数值分析同结果：原 2000 行 1500 point-qualified / 500 exact-semantic / 0 hard error，四个原 horizon 已精确 null。
- 新增 152 行中 72 exact-semantic，56 保留半球符号 precision-unqualified，24 保留极小方向 frame-reference numeric-unqualified；不放宽原 `1/1024` 门，也不据此宣称连续全域、采样分布或完整层合格。
- v2→v3 的原 2000 输出并非整体 byte-equal：1126 行的 sample f/PDF/方向槽有变化，flag 槽仅原四特例改变；eval 槽与原 h/map-debug 槽保持原值。Root 最初假设只有四行变化的断言失败已留档。独立数值窗仍通过；编译重排可能是原因，但尚未独立证明，不能把推测当成字节等价。证据：本机 `rt6/rough-coat-plan/rough-lobe-numeric-03/root-numeric-proof-v3-01.json` 与 `original2000-byte-regression-01.json`。生产 rough coat 仍未放行，完整层/owner/Job/CLI/Native/性能门继续。

### 2026-10-10：共用球两像素的一跳线性有限资格

- 独立 Python SS/MS/D 与既有 Rust f64 参考在 384 组方向对、3456 分量检查通过，最大绝对差 `2.6020852e-18`；限定白 Sphere 材质及共用 LUT 输入，未称独立物理连续真值。对两处原相机像素完整 jitter 范围预作主射线/灯板双分辨率积分，有限样本保持同三角形、有效灯板无遮挡；粗细差不等于严格积分剩余界。
- Root 冻结既有有限场景门：固定 8 seed（81–88）、每 seed 260 SPP、仅 `(255,255)` / `(255,282)` 两像素；`SEM < .002`，`abs(mean-target) <= 2e-4 + 2*预存粗细积分差 + 6*SEM`。新 seed 配方通过正式 Command 各一次定义事务、保存和只读重开；原配方不改。
- Artifact 只读正式 source/input、普通 RenderJob 取得 raw linear RGBA，Compact4/M4/Metal 全 8 次完成，invalid 0，GPU 三 error scopes 与 uncaptured 检查通过。6 个通道均在预定门内：中心 mean `[.018006,.018737,.019833]`（SEM 约 `.00070`），偏下 mean `[.006758,.007025,.007424]`（SEM 约 `.00028`）。没有调门或重采样。证据在本机 `dropmesh/live-2026-10-10/common-depth-diagnostic-01/root-direct8-statistical-result-01.json`。
- 这只授有限两像素、一跳、shared-LUT / finite-quadrature 的一致性；普通诊断 raw 不等于严格 CLI 完整预算/权限发布验收，不能据此称全图间接输运正确或 DropMesh 错误。原大明暗差仍待参考端实际场景/灯/材质关系证据。

### 2026-10-10：参考端实际 GLB 导出与整层候选

- CUA 经原生导出功能取得 DropMesh 当前未压缩 GLB（9 meshes / 67838 triangles / 8 materials）；33/33 原始流逐值相等、primitive 材质关联及解析默认值后的 8/8 PBR/IOR/specular/emission 语义一致。模型、相机和灯板一起额外缩放 .01，灯板面积相应乘 1e-4；Cushion 新增局部平移折回原尺度约 .000809m，故不称严格全体统一缩放。camera near/far 导出值未缩放，内部解释未验证。导出不等于 GPU/隐藏舞台/有效环境证据，小平移也未据此归因大明暗差。导出压缩选项已恢复原值。
- 原两像素直接光有限门的独立原 raw 尾审 150 项通过；完整图/间接输运/其它 ABI 与严格 CLI 预算发布范围保持未验。
- 独立 review16 提供有限整层数学 oracle；Root 的 artifact-only WGSL 已接 canonical base prepare、连续 full f/PDF 与独立 base mirror PMF，并以方向请求 → incoming witness → full evaluation 分步消费。wo 和全部 Surface 位模式绑定准备态，失配明确失败；Q24 整数预算验证避免 U+A 精确超 1 却浮点舍入为 1。当前 caller witness 不等正式 source/table owner，仍需要实装与资格。
- 两 canonical header 的整层候选语法/验证已通过（当前继续前置错误状态修复与独立审计）；CPU Q24 向上取整与 Fraction 参考的 8202 个标量及 14336 对预算检查通过，尚未实际 GPU 整数验证。本片未改生产 include 或 rough guard，未获 numeric/distribution/Job/CLI/Native/performance 资格。

### 2026-10-10：完整层 canonical adapter 的有限 GPU 比较

- 536 行真实 canonical base 参考已先经 Python/Rust 交叉核对（max absolute `5.68434e-14`，max relative `3.99987e-16`），点值比较的输入、owner/hash/mu-span 与有限 ceilings 在 GPU 前冻结。镜面 atom/PMF、连续 full f/PDF、真实 MS 及 weight0 delegate 分别输出；没有使用 GPU 自身 f/PDF 构造参考目标。
- 首次 Metal 真实编译失败于 Surface 的 `packed_float3`（12B）→`uint3`（16B）位转换，原错误日志保留。仅改为 scalar-component bit conversion，没有修改字段布局、物理公式、准入或阈值。新捕获两 canonical headers 各 536 行 / 9 batches / 171520B，1.21 秒，raw 逐字节相等；三 scope None / uncaptured 0。
- 两份独立有限比较全部通过：0 行错误；189 行数学 bin 差异、52 行超过 1-bin、最大 4-bin，已单列不伪称 exact theoretical PMF。最大 finite metric relative error `2.70061e-6`。独立尾审读取 raw/pins/源码确认修复范围与身份。标签严格为 `finite-f64-comparison`，非完整 f32 图证明、方向分布或生产资格。
- 下一独立整数门已执行：实际 `thin_four_select` 的 90 行固定分区首尾及邻边界、empty/invalid selector，两 headers 对独立预期逐项 exact，通过；raw 相等。它只验证实际选择器分支，不验证 mapped-direction pushforward。护栏与 sampler 配对下一片仍未执行，production rough guard 继续。证据：本机 `rt6/rough-coat-plan/whole-layer-candidate-01/root-point-numeric-proof-02.json`、`root-selector-proof-01.json` 与 `f32-review-20/tail-result.json`。

### 2026-10-10：完整层护栏与采样请求下一门

- 独立 review21 在 GPU 前核对 41 项预期，修正 mode36 的测试期望：probe 故意清 request failure，所以正确 masks 为 `[1,1,0,1]`，finish 必须继承 Prepared failure。修正保留初始记录，未根据 GPU 改门。三份全 32-cell bound / owner SHA 与原表重新计算一致。
- 实际两 headers 各 41 行，1.51 秒，三 scope None / uncaptured0，raw 相等；固定 masks、positive controls、exact horizon / strict-negative null、合法另一 Prepared 的拒绝及坏输入前置状态全部通过。base 输出未填与源码前置顺序提供结构证据，没有伪称 GPU 内存读取计数。证据：`root-guard-proof-01.json`。
- 下一固定 28 行 carrier / bins 的 request-only 片先独立封存，实际两 headers 1.31 秒、raw 相等，家族/delta/整数分区/概率/finite direction/cached mirror raw identity 通过。只有两项 canonical MS 的 u0=0 给 true null；两项正向 mu≈.2302 低于原点矩阵 .25 floor，保持数值未资格。未授 pushforward 分布。证据：`root-sampler-A-proof-01.json`。
- incoming witness 已按固定 owner / ±512Q24 策略从实际 request raw direction 独立 derive；mirror/null 不查 incoming，正向低于原点域的两项只有 semantic/support，未新设数值窗。B 阶段要求重现 A direction raw bits 完全一致，后续 finish/full evaluation 与独立目标比较尚未执行；不得用 A 的旧 carrier incoming 占位冒充新证据。

### 2026-10-10：request / witness / finish 有限配对闭合

- B 输入从 A 原 direction 按固定策略派生并 GPU 前封存；shader 先检查 A/B raw direction 完全一致，不同则 CAP 且不 finish。mirror/null 不消费 incoming，占位不当 lookup；低于原点域的两行不加数值窗。独立 checker 自测拒绝八种反例，并把所有新点的 numerical metrics 留空。
- 两 headers 实际 B 各 28 行，1.28 秒、三 scope None / uncaptured0，raw 相等；全部 A direction 位模式重现（0 replay blocked）。独立比较 20 continuous 与 4 mirror atom/PMF/weight 通过；2 true null exact、2 新角度仅 semantic/finite-positive-PDF。完整 eval / finish 的 PDF 与独立 component laws / fixed q 配对，不将镜面 PMF 与连续 density 混合。证据：`rt6/rough-coat-plan/whole-layer-candidate-01/root-sampler-B-proof-01.json`。
- 此结果仍是有限请求与 finite-f64-comparison，未证明完整 f32 图、方向 pushforward、world frame、grazing 持续支持、正式 Source/owner/ABI/Job/CLI/Native 或性能。独立 projected-NDF CPU 三分辨率参考已生成供下一分布门预审；Root 副本仅修复原候选 Rust 的 `.25` 字面量编译错误，原错误与原文件保留。不能将有限分辨率差称严格剩余误差上界。

### 2026-10-10：可用 grazing 支持的稳定式前置

- 全层 request/finish 已经有限配对通过，但目前正向 mu<1/256 仍明确 Unsupported；不能把候选直接启用成全散射域功能。Root 新 artifact 保留旧域/旧2152输入，仅改 `F D G_oG_i/(4mu_o mu_i)` 与 `D G_o/(4mu_o)` 为同 Smith 模型约消后的 `F D/(R_oR_i)` / `D/(2R_o)`，其中 `R=mu+sqrt(alpha²+(1-alpha²)mu²)`。
- Naga 两 headers 通过 .16 秒；75 个有限 f64 等价见证最大 relative `1.73472e-16`，R≥alpha≥1/16 的实数分母下界有助于低mu，但没有据此称实际 f32 图、halfvector、FTZ 或采样支持已资格化。独立 review28 正在新图窗与低域策略预审，旧 division 图窗原件不改。
- 低域 U1/A0 的保守吸收策略仍是明确待决定的档案；即使采纳也只解决 attenuation 表范围，不能替代 coat/base 求值和完整方向分布。正式 Source table owner/packed ABI/预算/Job/CLI/Native/performance 未因此通过。

### 2026-10-10：稳定 R 比值原域实际图检查

- 新 checker 以 R 比值 operation graph 重新派生区间，旧域/2152 fixture/1/1024 目标不变，GPU 前封存源/完整binary输入/依赖。两 headers 实际 .71 秒、raw 相等、三 scope None。独立分析均 0errors；原 2000 行 1500point/500semantic，全 2152 行 1500point/572semantic/56precision-unqualified/24frame-numeric-unqualified。
- 新式未改变 true null、已知 near-axis reference 缺口或生产准入，没有把旧 division 图窗当新图证明。证据：本机 `rt6/rough-coat-plan/grazing-lobe-candidate-01/root-ratio-numeric-proof-01.json`。低mu支持仍未因此通过，继续 halfvector/符号/FTZ/采样独立门。

### 2026-10-10：法向固定 UInt 事件 / CDF 门

- 独立 normal closed-form / exact-u24 与 v3-map 图预审，固定 4096 midpoint strata ×2 roughness，另216边界，共8408输入；不是iid采样，不使用统计置信区间。所有 sign/cut/CDF 范围在GPU前封存。核心 r.25 有4080accepted/16null；r1有2040accepted/8positive-grazingCAP/2048null。核心一行 direction interval 宽度超1/1024、87panel classification deferred 保留。
- 实际 M4 Metal 两 canonical headers .93 秒、各132batches/2690560B，三scope None；冻结eventchecker两份JSON一致，0errors，各预设eventcounts和三个mu-tailCDF全部符合原窗。完整raw byteEqual。批次第一次用lexicalsort排序100位于11前，触输入身份断言后改numericindex排序，原失败说明保留，没有重采GPU或调整数值门。
- 只授有限normal deterministic-grid event/CDF的一致性，不授完整方向point、全域pushforward、physicalf/PDF/Sourceowner/生产。证据：本机 `rt6/rough-coat-plan/normal-distribution-candidate-01/root-normal-event-proof-01.json`。
- 下一法向低mu求值候选仅 wo exactaxis、wiunit-shell / mu>=2^-16，halfvector远离零；其他pair保留旧域。独立新fixture/graph正在形成，未扩大正式准入，未据normal计数通过掩盖正grazingCAP。

### 2026-10-10：有限 normal 门独立尾审

review30只读重新核132批次连续编号、数值顺序重组、两raw及报告同值、全部preseal未漂移、3scope None；core频数/CDF和87panel deferred IDs精确一致，4074direction限制保留。初次lexical聚合错误、尚无all-original导致checker FileNotFound准备错误原件均留；未把它们算GPU数值失败，也未重采。后续normal MS/diffuse及oblique方向分布仍是独立新门，不能外推当前finite normal一致性。

### 2026-10-10：法向低mu有限求值预审

Root新候选 only-eval 增加 exactrawwo Z轴、incoming unit-shell / mu>=2^-16；otherpair仍旧域。独立231输入（210点+21guard）预审为169point/62exactsemantic，原1/1024目标不变。两headers Naga .16s通过，尚未actualGPU；不会以这份单向数值片称交换方向、完整base/Worldframe、真实采样或生产已可用。

### 2026-10-10：exact-normal 低mu实际求值通过

独立新slice/新R图的231输入在两headers实际 .58 秒、raw相等、3scope None，双checker结果一致169point/62exactsemantic/0errors；原1/1024目标和反向/非法条件CAP保留，所有pins前后相同。仅此normal-outgoing finiteeval授资格，不授base/fullsampling/world/Job。证据：`rt6/rough-coat-plan/grazing-normal-candidate-01/root-normal-lowmu-proof-01.json`。Root下一paired-normal候选添加交换方向的同等normal条件，必须新fixture/checker/实际验，未改生产。

### 2026-10-10：后续 paired-normal 与 base proposal 前置

review31低mu normal231只读尾审确认原raw/scopes/4batches/169point62semantic与所有源/binary/输入身份，无重测。Root paired-normal候选仅加normalincoming对称条件，必须用新fixture/graph验，原反向CAP记录不改。Root另编写真实canonical MS/D conditional direction捕获，8364候选输入/Naga两headers .15 秒；独立CDF/scalar图窗口仍在预审，未GPU，不以返回PDF自证采样分布。

### 2026-10-10：paired-normal 低mu实际图检查

新449输入的双向normal条件/R图前置封存后，两headers实际 .37秒、3scope None、raw相等；独立checker两份一致338point/111exact/0errors。210对 f 中204对raw相等，剩差异maxrelative约1.10429e-6，以各自预存point窗口接受，不事后增互易阈值；PDF按forward/reverse各自独立法则，不要求互易。证据：`rt6/rough-coat-plan/grazing-paired-candidate-01/root-paired-normal-proof-01.json`。一般nonanti/nearanti、canonicalbase低mu、worldframe、Sourceowner/Job均不授资格，production仍off。

下一base MS/D normal scalar图预审以W3C 2026-09-21 WGSL的误差条目为主来源，完成8364候选的μ/CDF窗口，核心两组件各4096的CDF计数确定；actualGPU与finalchecker尚未执行。explicit-source graph结果不授所有重关联/fusion或全backend通用证明，旧checker源不改。

### 2026-10-10：canonical 基底 normal 标量采样有限验证

- 独立 review33 在实际运行前封存 17 个 source/LUT/input/binary/checker 文件，8364 行固定 UInt 输入：两组 4096 核心样本与 172 边界行。PDF 仅作有限非负诊断，不用于定义分布目标。
- 首次启动因 Root 预先创建输出目录而在 Instance 创建前报 AlreadyExists，原日志保留；新路径是唯一实际 GPU 捕获，0.94 秒。两 canonical header 各 131 批、2676480B，完整 raw 逐字节一致，三 error scopes None / uncaptured 0。
- 两份冻结比较均 0 行错误。mu 尾分布在 .25/.5/.75：Diffuse 为 3840/3072/1792，canonical MS 为 3131/1835/819；MS integer 分支为 3891 horizon / 205 cosine。核心分类与各检查点均满足预定门，4 个 series branch-union 与 8 个 scalar-point-width-unqualified 样本保留。
- 范围仅为明确 local source graph 下的有限 normal 标量事件和 CDF；angular、所有编译重排、完整 pushforward、physical f/PDF、正式 Source owner 与生产功能未获资格。生成物：本机 `rt6/rough-coat-plan/base-proposal-candidate-01/root-base-proposal-proof-01.json`，独立 raw 尾审继续。生产 rough guard 未改。

### 2026-10-10：低角度非近反向有限子域

- 新 candidate 仅增加 unit-shell / raw-dot margin / mu>=2^-16 的明确子域，保留旧域和 paired-normal 路径，不改变 R、采样算法或生产 guard。独立 exact rational margin 对应 normalized dot 下界约 -.499987185，半向量和远离零。
- GPU 前 25 个身份与参考文件封存后，Apple M4/Metal 两 headers 各190行捕获 0.79 秒，完整 raw 逐字节一致。冻结比较均98 point-qualified / 92 exact-semantic / 0 errors，三 scope None / uncaptured0。旧 .01/.01 近反向行仍按旧域执行，新 low near-antipodal 或低于新 margin 的行明确 CAP，不当 null。
- 该片只授有限 evaluation 子域，未授全方向 support、真实基底低角度、完整 layer、Source owner、正式 ABI/Job 或生产功能。生成物：本机 `rt6/rough-coat-plan/grazing-nonantipodal-candidate-01/root-nonantipodal-proof-01.json`。

### 2026-10-10：真实基底 normal-out / low-in 有限点值

- 新84点矩阵由独立 review37 预先构建：base roughness 0/.25/.5/1、metallic 0/.5/1、incoming mu 从2^-16至1/256相邻浮点，共用白色scalar材质与真实canonical LUT。独立f64目标及原总相对宽1/1024固定；没有coat域或owner占位。
- 两 canonical headers 的实际捕获 0.71 秒，各84行/2批/26880B、完整raw逐字节相等，GPU三 scopes None/uncaptured0。封存16项身份全匹配，两个有限比较均84行0错误。fullf、真实SS/MS/D conditionalPDF、glossy/diffuse物理组合、prepared数据与镜面conditionalweight/PMF逐项核对；q整数分区/正支持先验证，再以独立componentPDF重组fullPDF。
- 黑色连续输出与零生产概率的latent conditionalPDF分别按算法解释，deltaSS不加进连续密度。范围仍为finite-f64-comparison，不授完整f32图、全方向分布、全域能量、正式Source owner或生产rough能力。原件：本机 `rt6/rough-coat-plan/base-lowmu-candidate-01/root-base-lowmu-proof-01.json`。近反向补偿半向量方案继续。

独立 review39 raw 尾审核对 16 pins、64+20 batch、q格点/分区/支持与各行独立PDF重组通过；最大 finite relative metric `7.07089e-7`。14行数学概率相差1 bin单列。物理SS/MS只核对合计glossy，未直接capture分开的物理项，不冒称各项独立GPU验收。

### 2026-10-10：近反向半向量的 Q46 补偿候选

- canonical safe_normalize 已按最大分量缩放；独立反例表明主要风险为 raw方向微小长度差经近反向相加放大，不能仅改参考定义绕过互易性。新artifact采用 `normalize((a+b)+k*(a-b))`，`k=(qb-qa)/(sqrt(qa)+sqrt(qb))²`，Q46两u32平方长度差先做精确整数减法再转f32，同向于独立归一化方向的理想bisector。
- Root 4104个rawcomponent精确Fraction floor检查通过；独立120行前置110 point-qualified / 10 guard-semantic，整体方向绝对门1/1024，未改BRDF相对门。固定scalar graph解析预算约5.30626e-6，逐点interval最大方向误差1.34764e-6；CPU RN仅为见证，非通用编译证明。
- GPU前35源/输入/参考/binary pins与buildpin核对，Apple M4/Metal唯一实际捕获0.37秒，两headers各120行/2批/38400B raw逐字节一致，冻结checker110point/10semantic/0errors，三scopeNone/uncaptured0。
- 该结果只授声明mu>=2^-16及norm enclosure的固定图半向量；任意WGSL重结合、BRDF f/PDF、采样、world frame、base、formalowner与production仍未授。更小正mu明确Unsupported，未冒称null。下一步把补偿方向接入有限反射计算并核对物理组合。原件：本机 `rt6/rough-coat-plan/nearanti-compensated-candidate-01/root-nearanti-halfvector-proof-01.json`。

### 2026-10-10：近反向补偿清漆反射有限验证

- 独立review41固定608行：592几何/参数组合与16方向/参数护栏，分别归一化输入、Q46补偿halfvector、对称Fcos，稳定D/R；理想normalized输入的Schlick/GGX模型不变，不把rawsum算法换成参考真值。诊断F/D/Ro/Ri/cos逐槽记录。
- GPU前37源/参考/输入/实际binary身份加buildpin核对，唯一实际Apple M4/Metal捕获0.66秒，两headers各608行/10批/194560B完整raw逐字节相等。冻结比较均444point-qualified /164exact-semantic /0errors，三scopesNone/uncaptured0。原f/PDF相对宽1/1024未改；CPU最大窗3.12911e-5/1.24706e-5，216非零理想f正反对互易，PDF仍方向相关。
- 范围限定eval-only固定图，未授sample/fullPDF/完整层/base/world/owner/Source/Job/生产准入。下一步统一真实基底与coat的nearanti方向模型及worldframe/positive-support，避免仅通过孤立小域却在真实Job因未知正方向失败。原件：本机 `rt6/rough-coat-plan/nearanti-coat-candidate-01/root-nearanti-coat-proof-01.json`。

### 2026-10-10：DropMesh 黑 HDR 重渲染与 OIDN 参考

- 用户将既有标签页置前后，来源相机重选恢复真实累积；重新核对512×512/260SPP/WebGPU/black.hdr亮度1旋转0、source相机45度、Stage/Catcher关。UI曾切页和分辨率回退，已恢复并在完成260/260后导出，保留此前Raw。
- 新Raw PNG 116308B、SHA `955261aa04b6d1a910f845826aad47e70d96bcb4a4928d2a823a1b8f4395c709`；同尺寸260SPP OIDN完成后导出103917B、SHA `ed1dcfd3e2466d3425298d7bcde8fef6d0aba3d7edfd6dcd11dce2c55af3527f`。随后OIDN恢复Off并保留已完成Raw页面。实际文件迁入codex，原Downloads保留软链接。
- Raw/OIDN两图alpha相等261905/262144像素，显示编码RGB平均绝对差约.002311；不是linear/noise/性能资格。UI降噪时间含累积显示计数，未测内部SDK/权重身份或独立降噪耗时。复杂球大明暗差仍未归因，不增加曝光补偿。证据本机 `dropmesh/live-2026-10-10/live-common-blackHDR-rerender-proof-02.json`、`live-common-blackHDR-oidn-proof-01.json`及页面截图。

### 2026-10-10：nearanti 基底实际失败与 normal-r1 采样通过

- 新基底normalized eval候选168行（126core/24control/18guard）实际GPU0.96秒、两headerraw相等、19pins/三scopeNone，但冻结比较各1行失败：row129光滑低角度控制点的D概率1842/N，对独立数学1843/N相差1bin，relative error .000542594超过固定半窗1/2048。fullf与按已验证实际q×独立componentPDF重组的fullPDF仍在窗内；原失败保留，不放宽门或把该片标通过。后续诊断大族取整补集对小概率的影响并形成独立新candidate。
- normal-view alpha1 VNDF 等价映射4307行独立封存后，唯一实际GPU0.53秒，两headers各68批/1378240B raw相等、34pins/三scopeNone。冻结比较均4291point/16guard/0errors；4096core真实2048positive/2048negative，mu尾.25/.5/.75为1536/1024/512。全u24解析分类独立于返回PDF，null质量不重归一或重采样。
- 两片不合并资格：采样special case只授有限normalr1方向与exactu24z/event/CDF，不授全方位density、world、formalSourceowner/Job/production；基底概率片当前失败保持开放。原件本机 `nearanti-base-candidate-01/root-nearanti-base-proof-01.json` 与 `normal-r1-proposal-candidate-01/root-normal-r1-proposal-proof-01.json`（均在rt6/rough-coat-plan）。

### 2026-10-10：受控 normal-view r1 私有完整路径诊断

- 在codex隔离当前5004个源码文件副本：mod追加私有shader、私有pipeline digest/tag与entry、prepare只读buffer证据导出，原正式coat_cap仍r0。原rough作者输入prepare明确Unsupported，另份geometry-only projection仅weight0，原作者字符串不变；单平面+Z/正交-Z/无normalmap/Thin/emission/Blend，w1/tint0/r1私有描述符，不授正式Source权限。
- 复用真实RenderJob有限批次、FramePins、tracked submit、poll/readback/发布与retirement，canonical求交/Surface/选光/遮挡/环境/MIS，base贡献结构跳过，noresample。独立参考冻结64²/1SPP/seeds0..7/depth1、2/1×1白环境与实际CounterHash维度。包络是coarse transport，不替代旧BRDF1/1024或IID门。
- 首次gpu01完成16个Compact4作业后因新test的错误域pop顺序退出；原binary前后hash相同，16图和错误保留，E8未开始。只修pop为reverseorder，源/几何/阈值不变，经独立review48封存再gpu02完整运行。
- gpu02实际1.52秒，32作业全部完成、独立imagechecker0errors，16组C4/E8 RGBA+SPP完整byteeq，42pins/两组三scopeNone/uncaptured0。每jobdrop后submittedframes、retiringframes/batches均0，原失败不回写。此层仅授PrivateDiagnostic真实生命周期与有限输运包络，不冒称正式roughowner/任意scene/GUI能力。证据本机 `rt6/rough-coat-plan/private-normalview-r1-transport-01/root-private-r1-transport-proof-02.json`；独立raw尾审继续。

### 2026-10-10：小族优先 proposal 分区候选

- 原nearanti168的row129失败保留。新策略按positive rawweight/index稳定升序，小族先round/min1、最大族取剩余；empty/solo exact，positive-subnormal、非有限/负数与multi最大除数>2^126明确NUMERIC。旧productionquantizer不变。
- 新68rawweight输入与ExactFraction策略及显式f32图在GPU前封存；两次Naga命名reservedkeyword失败仅更名active/pass后通过，原shader/log留存，算法/门未改。图允许多个整数结果由division/FTZ/sum/round预定义，6个极小scale行保留numeric-hold可能，不从GPU套±1bin。
- 唯一实际GPU0.60秒，两headers68row/2batch/21760B raw相等、16pins/三scopeNone。checker0error，两边raworacle差异5行单列、actualnumeric-hold0；独立derived-row129的输入新图唯一1843小族bin得到验证。这不是原actualproxy资格，原168报告继续fail。真实基底wrapper已新编译并追加actualproxies输出，下一片独立比较仍保持physicalf/PDF原门。原件本机 `rt6/rough-coat-plan/small-family-pmf-candidate-01/root-smallfirst-pmf-proof-01.json`。

独立review49原始尾审32图/16crossABI/typedpackedGPUpayload一致，最大实际CPUideal绝对差观察`1.63907e-8`，没有据此事后授紧门。退役证据为capture完成marker及源afterdrop/wait三zero断言；pump末行只是中间状态，不伪称它为最终counterpacket。

### 2026-10-10：真实基底 small-first 新候选有限修复

- 新168输入与旧失败矩阵完全一致；physicalf路径不改，canonicalstate实际rawproxies单列，经独立f64原窗验证后，固定review47显式图生成允许分区，支持/partition验证后以独立componentPDF重组fullPDF。没有用returnedPDF造truth；原44failure不重分类。
- GPU前20pins封存、唯一实际GPU0.78秒，两headers各168row/3batch/53760B raw相等，freezechecker全部0errors，三scopeNone/uncaptured0。原row129 bins由[16775374,0,1842]变[16775373,0,1843]，该行fullf原字节保持。总41行概率变化单列，不伪称新策略与旧分配byteequal。
- 新physicalf/PDF仍原1/1024有限f64门；preparedproxy/概率只是显式纯重算诊断，未授formal usedstateidentity、全源图、sample/world/legacybyte/Sourceowner/prod。正式整合应把使用state/proxies直接返回避免第二次prepare成为事实源。生成物本机 `rt6/rough-coat-plan/nearanti-base-smallfirst-candidate-01/root-nearanti-base-smallfirst-proof-01.json`与`old-new-probability-observation-01.json`。

### 2026-10-10：首个正式受控 R1 Source / Recipe 入口

- 新private借源资格验证整Scene和实际相机/settings/size/SPP/ABI，token同ptr跨estimate/extension验证/记录打包/最终prepared关键域核对。普通prepare及普通低层Tracer仍拒controlled准备态；受控RenderJob工厂真实材质w1/r1/IOR1.5/tint0，不再weight0projection，StaticRecipeProfile同Arc/config/latch约束新work。严格framepolicy首次Some固定，使用原new_static_recipe_frame；None分支不授NoWake。
- PreparedR1State内联，actualsizeof纳入estimate/retained；pipeline登记由6→8tracekeys，同固定layout/knownmetadata预算；独立sourceaudit53未发现外部伪造/错源/普通低层绕过，GPU资源创建早于静态profile绑定不冒称整体preallocationmanagedpermit。
- 新CPU3/Naga双source通过；pipelineCPU5通过；renderlib372通过29ignored、sharedwasm和CellEditorcallercheck通过。初编译重复签名、旧metadata六key、旧ordinaryshadercommenthash pin失败均留原日志后修正，不改旧物理公式/门。
- 当前binary/source/reference GPU前43pins核对，唯一正式32实际作业1.62秒，两ABI/depth1、2/seed0..7/64²SPP1真实作者输入，独立coarse imagechecker0errors，16crossABIraw完全一致，三scopeNone/uncaptured0。depth3factory拒绝、returnedjobseed8改动拒绝且0提交；每Jobdrop+wait三个退役zero断言通过。
- 仅授固定normalview单平面/白环境的正式runtimeprofile，Host来源读取权限保留；未授tightBRDF1/1024、IID统计、全rough任意Scene、CLI/Native作者接入或完整CPU/RSS预算。原件本机 `rt6/rough-coat-plan/formal-controlled-r1-stage-01/root-formal-r1-proof-01.json`；旧路径GPU回归与独立raw尾审继续。

正式受控R1之后的旧GPU回归已运行：smooth7场景测试1.37秒，当前36 raw文件与既有gpu03全byteeq；Thin实际1.57秒、12 raw文件与coat32gpu01全byteeq；Material30v7→neutral32原opaque/w0四场景两ABI完整Pixel80实际1.71秒通过。日志与两份byte对照在本机formal-controlled-r1-stage01，未把这些旧路径结果授为通用rough能力。

正式R1上传材质另补sameJob只读GPU echo：先7关键记录0.71秒通过，再独立预冻结完整512B整数golden的35记录范围0.65秒通过。使用原已完成正式Job的scene_buffers与原trace layout，load_instance→load_material，没有重造几何/新增publicRW或productionCOPY_SRC。两ABI各32材质记录整数零容差匹配，3metadata按samepreparedowner核对；env BSDFoffset C4=1/E8=0区别保留，完整raw不可称byteeq。此证据不授独立BVH全量证明或Host资源权限。生成物formal-controlled-r1-stage01/root-formal-r1-full-material-echo-proof-02.json；独立57尾审继续。


### 2026-10-10：受控 R1 的 shared Recipe plan、CLI 与静态共享帧显示

- 实现 `RecipeRenderPlan` 共用来源估算/prepare/config；Recipe staging 保留真实原始 coat r1，普通材质映射仍拒绝该粗糙范围。接受原 quad 的精确 +Z 法线及未使用中性默认材质，不通过 weight0 投影假造作者输入。普通派生配置更新计划，controlled采样变化走来源冷重建，曝光-only共享准备结果。
- 通过正式 Import/Command/Save/readonly reopen 新建隔离 ControlledR1 项目；真实两ABI CLI 64²/1SPP完成、invalid0、scope verified、PNG字节一致（SHA c9581b2e…）。渲染前后53项目文件全集相同。该第一轮CLI只有before binary摘要，后续Cargo已改写同路径binary，完整capture身份需另封存；不把当前binary冒称当时after匹配。
- 静态GUI producer实际Metal验证0.45秒：原savedProject→publicinspection→opaqueplan→Host共享UiGpuFrame→完成CPUraw→detached目标上传，13frames后显示。目标RGBA与CLI PNG像素相同；readback ticket实际出现并排空。展示上传被放弃时旧front不被提前替换，error/retire收尾，Host共13次wake。此为无窗口共享帧GPU证据，真实Native窗口尚待验收。
- 修复Host需求汇总丢失文档readback：共享checked全局票据分配，document/app/thumbnail合并保留实际pending；hidden Recipe只请求原map排空。NoWake signal仍不订阅、受控Job不装waker；static upload outcome先存后Hostwake。Host已pump时暂缓，rgba实际capacity不超预准入布局。
- 新配置负例与来源冷重建/普通共享计划回归加入源码；render lib 377通过/30ignored（0.95秒），frontend producer 8通过/1ignored（0.02秒），App trace input/controller23通过（17.77秒），App pathtrace wasm check通过（9.55秒，原有2条unused警告保留）。中间错误日志保留：preview-tests04误filter为0 tests，render-lib03错误地把estimate结构与整数比较；修正后对应05/04实际执行通过，不覆盖旧日志。
- 原件在统一目录 rt6/rough-coat-plan/controlled-r1-recipe-qa-01。仍限定normalview/r1/固定配置，完整rough支持、managedtotal、性能采用、Native/Web、RT7–RT9未由该片关闭。


### 2026-10-10：晚到 NoWake 回读与受控 App 负例收尾

- 独立review59发现并关闭两处Host顺序缺口：新ticket先完成后旧pending仍可poll（current非零且<=已成功提交上界），以及map晚于batch通知返回时不依赖第二ApplicationWork通知。新增default `retire_gpu_receipts`经TitleBar转发，collect先消费再判断pending；App只退役所有Recipe回执，暂停/遮挡时保留单次恢复重绘，不启动作者操作、automation或隐藏采样。源码审计无剩余确定阻塞。
- Host完整lib39通过/1ignored（6.00秒），包含older-ticket比较与CPU晚到/暂停退役hook合同；这不是故意延迟真实GPU回调的物理驱动试验。新真实Import/Command/Save/readonly reopen App回归4通过（4.33秒）：r1作者保留、曝光共享且零copy/prepare、seed变更冷建、scope参数与DTO无plan/异owner/错误batch拒绝。原Arc重复包装E0308日志01保留，修复后02实际运行。
- 当前Source的共享帧GPU再验0.46秒通过，13frames，CLI像素一致，14次Hostwake；EV2完成上传并同epoch/SPP1、无新sampling，后续EV3上传被放弃保持EV2旧front，再terminal drain。第二次实际当前App wasm check5.73秒通过，原有2警告保留。
- CLI新一轮用归档binary，before/after/current hash闭合；两ABI图相同且同首轮，53项目文件不变。旧首轮binary身份缺口仍保留，不用新证据改写旧运行。Native02当前源码包已build14.07秒并签名；编译/包身份不能代替窗口。中间Native01 CUA已启动但截图不可取得、系统窗口读取超时，用户解锁/前台确认请求仍待回覆；实际Native窗口未通过。
- 本机原件 rt6/rough-coat-plan/controlled-r1-recipe-qa-01，review59/60保留发现与修复前后边界。完整rough、CPU总预算、性能采用与RT7–RT9仍继续；不按本片提交收尾。


### 2026-10-10：正式无窗口 EXR 首片

- 新增Host `--format png|exr`，默认PNG、EXR仅render；不改保存配方/采样/OIDN选择。App叶子writer实现single-part scanline FLOAT RGBA、无压缩、Rec.709/D65，397B固定header，解析offset逐项写，借原TraceImage且只有16W row缓冲。EXR无曝光/显示曲线/sRGB；透明associated RGB与原coverage、环境A1、固定背景线性合成。首范围Beauty无catcher，unsupported在GPU/nativeworker前拒。
- 分配前准入row及声明控制/哈希/小scalar范围，实际capacity核对，guard贯穿写入；没有全图copy/offsetVec/Seek。128B仅96B声明logical arrays/scalars+32余量，compiler/iterator/allocator/IO/RSS不授完整预算；总体Incomplete继续。Coverage严格[0,1]，不容忍clip；FLOAT保留HDR及A0非零RGB。原Source fresh guards、create-new partial、无覆盖image发布和最后report完成标记保留，部分发布错误按实际image_name报告。
- 独立image OpenExrDecoder CPU5通过（0.01秒，最终cpu-tests04）：HDR/associated/全部背景/通道和FLOAT bits、397header/offset/size/SHA、14类拒绝（含1上邻bit）、cancel/admission/IO/guard。CLI12通过/1ignored（5.66秒）、JobCLI17通过/3ignored（5.26秒），包含真实Session的所选容器预算/Normals拒/作者历史不变。中间新增A0RGB fixture仍有旧hardzero断言导致cpu-tests03 4通过1失败；原件保留，期望更新后04全部通过，不改encoder。job-cli01错误derive签名日志也保留；02改用正式freeze入口。
- 以2127源身份seal03与归档binary完成真实Apple M4/Metal两ABI64²/1SPP EXR，各66957B、SHA4d703c55…，文件及4096RGBA像素完全相同；invalid0/SPP1/scopes verified，完整savedDefinition及53项目文件不变。同binary default PNG逐字节同旧PNG。源码/归档binary before-after核对均相同，原件 rt8/exr-output-01/root-exr-proof-01.json。
- EXR实际linear还落在冻结review46 seed0/depth2 coarse transport包络，4096点无错误，maxabs8.516959e-9仅观察；不授tight BRDF/genericrough。独立源审发现4处标签/coverage/budget说明/OIDN文档问题，均修复，保留发现/修复snapshot。shared App wasm check、docs、format checker与diff检查通过。
- 此片未替代OIDN EXR实际运行、真实Native窗口、WebGPU、完整性能/CPU总预算、通用rough或RT7–RT9。Native02包已有，但CUA窗口截图与系统状态超时的用户准备确认仍待答复；完整任务未完成，未新增提交。


EXR format checker补充：01/02原日志实际失败，原因是中段新增test-only helper使用精确
`#[cfg(test)]`触发检查器“截断后续测试模块”规则，遗漏后方真实encode_render_report两处Serde。
helper改为本文件既有的`#[cfg(all(test))]`写法，门禁03通过；不改encoder或登记已审调用数。
此前当前接续JSON的passed布尔已纠正并保留这条失败说明。归档CLI/source seal与实际运行
仍完整闭合；当前源码仅此test属性有差异，不外推为归档之后新生产行为验证。


### 2026-10-10：受控配方 Native 与固定输出显示比例

- 用户解锁后CUA恢复，Native02实际64²/1SPP完成并显示。EV2草稿变亮，取消恢复EV0，同epoch1/SPP1；作者/持久53文件未改，活动writer的session.lock/lease heartbeat另列，不冒称活动租约不写。正式应用/保存只改变保存配方exposure0→2；用户随后手动改SPP64，明确Unsupported且保留其作者值，Root不改其原窗口状态。
- 实际发现固定64²静态图被宽视口拉伸。ImageViewport增加可选有限正aspect ratio，居中fit只Paint失效，不改layout/输入坐标；默认None保持旧fill。Recipe只给controlled静态目标设置，普通Core/Raster不变，无新增viewport大小CPU/GPU图像。组件14通过6.35秒、文档9通过/1ignored6.01秒、shared App wasm7.12秒通过。
- Native04真实新编译16.55秒，独立ID的Native05使用同编译代码；重新adhoc签名导致whole Mach-O摘要不同，14个实际section摘要一致单列，未假称签名前后全binary同。保存QA副本保留原身份/恢复状态，因此副本曾读到accepted未保存64；Root仅在隔离副本经UI确认1并保存，保留原用户64。真实Native05等比正方形、1/1完成截图已保存。
- 正常关闭窗口后确认进程不存在，实际重启/重开显示保存EV2/SPP1/来源。再次渲染的CUA截图变白、耗时异常，进程采样主线程正常AppKit等待。用户直接确认“窗口正常，有预览画面”；此为用户现场确认，不冒CUA独立完成状态，也不以工具白图修改renderer。此前启动源码审10文件匹配包、worker闲置及后续Session浏览器状态证据，未证明startup读盘根因；早期漏追boot_automation waker的判断已撤回。
- 原件 native02/runtime 与 native05/gui-runtime-proof-01.json；native03/04包/中间错误保留。仍限定受控R1、1SPP与实际M4，不授一般rough、Web、CPU总预算、完整性能或RT7–RT9；未新增提交。

### 2026-10-10：受控 R1 的有限多采样扩展

- 保留原64²/1SPP/seed0–7/depth1或2，仅新增SPP2、16、64/seed0或1/depth2的明确并集；其它组合仍在准备前拒绝。改变target必须从来源冷建新计划，不用已准备owner或修改公开Job字段扩资格。全source/camera/材质/环境/4096固定批次条件未放宽，原WGSL着色/采样/读回累加图未改。
- 独立CPU先生成真实CounterHash sample index0–63的输入和逐像素均值包络；index0与冻结review46完全相同，NEE phi实际25–16777046，原argument域0hold。原coarse primitive预算未改，只增加非负f32逐轮累积gamma和power2倒数缩放、FP64/FTZ项；不是GPU拟合，也不授tight BRDF、iid或通用方向分布证明。
- render范围/Naga/plan回归11通过、3ignored（0.15秒）；App正式Import/Command/Save/readonly reopen回归5通过（4.15秒），包括多SPP cold配置、作者/history/来源不变与范围负例。app-cpu01误用文件名filter实际0tests，保留原件；app-cpu02使用实际模块名执行5项，不把01称验收。
- Apple M4/Metal两ABI12图实际完成；每图4096像素，共49152像素全部在预冻结coarse均值包络，ABI全RGBA字节一致，invalid0、全部像素actualSPP匹配。maxabs7.77974285e-9仅观察值。自动流程每目标S次dispatch、S次verified readback、S次snapshot；未主动snapshot，不把该serial等式写作所有Job合同。
- 第二轮读回挂起时取消，旧首轮验证图保持同Arc，迟到map不触发CPU解码准入/冻结、不增加serial、pending和submitted排空；active/complete为false，工厂与export拒。独立源码审13项无确定多sweep状态阻塞，完整CPU/driver预算仍Incomplete。
- GPU01实际1.02秒通过，69源及预GPU五参考文件摘要前后相同，缺test binary before摘要明确保留。补export/no-admission断言后GPU02实际1.36秒通过，归档test executable摘要before/after相同，12图同GPU01；生产shader未改。原件multispp-plan-01、multispp-source-audit-01、multispp-qa-01/root-gpu-proof-02.json。
- 最终render lib378通过/31ignored（1.04秒），App shared wasm8.28秒通过。正式Import/Command/Save/readonly reopen新建独立64SPP项目；归档当前CLI实际两ABI64SPP EXR，各66957B/SHA59a1d03f…，完整文件byteeq，解码RGBA逐字节等于已通过冻结窗口的GPU02 seed0/S64。2127源及归档binary before/after相同，53项目文件未改；不把已知CPU51.6MB子集当整体预算证明。
- Native06当前源码build15.66秒、独立ID/source seal已归档。仅在隔离QA项目Apply/Saved改SPP1→64，首次CmdS早于已确认回执未保存，第二次完成后保存且完整Recipe只SPP改变。正常关闭并确认实际进程退出，重新打开显示saved64/EV2。用户置前确认“正常完成”；随后CUA完整AX与实际截图一致：64/64采样完成、front candidate1/epoch1、等比正方形。原件native-06/gui-runtime-proof-01.json。
- 早期Draft64曾读63/64与64/64未front，后来fresh字段1且1/1/frontcandidate7；来源连续性不成立，不判旧64任务故障。完整AX saved64与旧截图1冲突也保留；独立11源完成链审未找到确定通知缺口，未据此修改renderer。置前/重开saved64的实际验收闭合，不以工具异常要求作者覆盖原用户项目。
- 此片不关闭一般rough、其它材质、Web、性能、完整RT8/RT9或完整任务，未新增提交。下一片继续world-frame与正式rough table来源资格。

### 2026-10-10：受控 R1 的六个精确世界轴

- 新增6个精确signed-permutation来源矩阵，来自规范dyadic quaternion TRS；四个侧面代表为120°，不称90°旋转，不snap普通作者值。固定原local+Z quad，实际world normal为±X/±Y/±Z，相机position=2C2/up=C1。+Z原采样范围保留，其余5轴只seed0/1SPP/depth2。
- Shader使用精确signed swizzle转换NEE方向与scatter方向，+Z委派原local图；canonical scatter frame与来源tangent roll可不同，限定isotropic/无贴图切线/恒白环境/单plane，不冒同随机输入world方向逐位相同。没有新table/作者格式/资源heap或额外public资格标志。
- CPU source/camera/packed normal/Naga/plan共12通过、3ignored（0.14秒），包括实际f64作者TRS产生exact矩阵、camera基与prepared inverse-transpose normal，以及其它SPP/seed/depth/translation和常规90°非exact quaternion拒绝。独立ModelBridge源审核对proper det+1、CCW、父子组合和权限路径，不靠matrix导入分解宣称bits等价。
- 新独立六轴参考在GPU前冻结；真实NEE标量分别是±sinTheta*sinPhi、±sinTheta*cosPhi、±(1-q)，theta/phi argument无domain hold。+Z期望与旧46完全相同。接近NEE零的3/4行每轴保留sign-deferred值包络，不误标trueNull；原coarse预算传播，不授tight BRDF或一般Frame。
- 实际Apple M4/Metal两ABI12图（1.52秒）、49152像素全部落在预冻结窗口，6对RGBA byteeq、invalid0/SPP1。实际normal AOV所有像素等于对应来源world轴，albedo为本模型zero-base。68源、预GPU五参考与归档test binary before/after相同；maxabs9.63207791e-9仅观察。原件world-axis-qa-01/root-gpu-proof-01.json。
- Shader改变后原多采样实际再验0.80秒通过，12图与上一片GPU02全字节一致，取消/迟到map/无decode/export拒绝仍通过。正式作者项目/CLI/Native、旧1SPP全seed与最终shared wasm整合继续；普通rough和任意world frame、完整预算、RT7–RT9仍未完成，未新增提交。

六轴正式接入后续：真实Import/Command/Save/readonly reopen建立6个来源项目，App6项回归
通过；归档CLI两ABI共12份1SPP EXR与各轴GPU图一致，318项目文件不变。旧R1全部32图与
此前记录相同，shared App wasm通过。独立Native07包打开保存的+X配方，CUA实际AX与截图
一致显示1/1完成、front candidate1/epoch1及正方形fit；相机X2来自保存配方。Native07为
六轴源码包，不冒称随后普通Lambert优化的窗口验证。原件world-axis-qa-01/root-cli-proof-01.json
及native-07/gui-runtime-proof-01.json。

### 2026-10-10：首个真实 Cycles 参照与普通 Lambert 方差优化

- 固定本机Blender5.2.0 LTS/build fbe6228777e7及实际binary/script身份，headless CPU4线程
  渲染64²/64SPP/seed0、显式Diffuse BSDF rho0.5、恒白环境、正交相机；关闭adaptive/denoise/
  clamp，max2/D1/G0，FLOAT RGBA EXR保持scene-linear Rec.709。所有像素RGB0.5/alpha1；
  不是Principled导入、Metal参照或完整材质套件验收。EXR reader首轮拒LONG_NAMES版本位的
  原错误保留，按官方布局接受2或0x402，不冒支持deep/multipart。
- Cell通过正式Import/Command/Save/readonly reopen建立同语义项目。第一夹具只设置IOR1、
  specular weight仍1，实际F90非零，不能称Lambert；保存为负例不改物理模型。修正夹具显式
  specular weight0。旧Cell两ABI64SPP输出一致，但与Cycles线性RMSE0.0160089536，平均值
  0.5000428801，发现此场景不必要的NEE/MIS方差。
- 普通积分器仅对1×1环境/零灯光/纯Diffuse PMF/F0-F90-MS零/有限合法系数/有后继深度/
  当前RR未启用省略环境NEE，下一miss按上一顶点策略参与关闭相应竞争权重。末bounce及
  其它条件维持原策略；不改作者SPP、曝光、随机地址、BSDF或null/几何裁剪，不新增重采样。
  独立审计确认窄策略权重条件，仍以既有sampler/fullPDF正确为前提，不授IID或全域证明。
- 实际M4/Metal两ABI共10作业：uniform、last-bounce、black、1×2非均匀、RR；64SPP/
  finite/coverage/invalid0及scope/回执全部通过，两ABIraw相同。uniform RMSE预门1e-6，
  实际1.86264515e-9。正式保存项目两ABIEXR同SHA fa643004…，对Cycles同一误差；非零F90
  负例的old/new及两ABI四图逐字节一致。1026源码及归档CLI/两项目前后身份不变。
- render lib初轮376通过3失败32ignored，三失败均为当前shader历史比较的source摘要pin；
  新源码身份明确更新后379通过32ignored（0.87秒）。涂层初轮逐像素tint²失败是普通基准
  已切采样策略，而coat未切；新增同coat策略unit-tint/IOR1基准，保留原误差门，8场景每ABI
  实际通过（0.79秒）。原coated30份raw与旧gpu03完全相同；Thin12份raw与coat32-gpu01相同，
  multispp24份RGBA/count与上一片GPU02相同；历史Material30与当前neutral32 Pixel80四场景
  两ABI相同。取消/排空、全部scope及shared App wasm通过，失败原件均保留。
- 生成物在cycles-reference-01，关键证据variance-opt-01/root-cli-proof-01.json与
  root-regression-proof-01.json。此片不作耗时收益承诺，不外推遮挡场景无噪，不关闭generic
  rough/glass/medium/anisotropy、RT7–RT9、完整CPU预算或完整任务；未新增提交。

### 2026-10-10：Cycles 彩色镜面端点与匹配 IOR 涂层

- 第二独立参照使用显式Glossy GGX roughness0 Color RGB0.3/0.6/0.9、法线正视、恒白环境，
  Blender5.2 CPU64²/64SPP。Cell正式保存的metallic1/roughness0场景两ABI实际EXR与Cycles
  全4096线性RGBA像素相同。53项目文件不变、scope验证及64SPP/invalid0成立；不是粗糙金属
  或Principled模型等价。原件cycles-reference-02-mirror/root-mirror-proof-01.json。
- 预冻结解析abs门3e-7在两引擎蓝通道均失败（相对精确decimal0.9约5.126e-7），未调门或
  重标通过。独立Fraction/RN-even64步f32模型逐位匹配输出；先算输入舍入+gamma63后才读
  观察，RGB保守上界约1.138e-6/2.277e-6/3.403e-6。属于条件算术兼容与端点renderer parity，
  不证明Cycles内部累加实现或全部误差原因。原3e-7失败与decimal/binary64末位区别保留。
- 新生产能力：coat IOR精确1时，F0=F90=0、透过恒1，层为base乘
  `(1-w)+w*tint²`，粗糙度不产生新反射。CPU允许有限[0,1]rough、非零值按原f32范围准入，
  f64近1邻值仍拒。作者及实际打包rough值保留；Recipe staging与plan判定同步避免误走
  私有R1 factory。沿原Coat四族PMF/完整PDF/诊断与回读，不新增格式、heap或public能力旗标。
- 材质/Recipe plan新保真、打包、近1与极小值负例通过；render lib381通过32ignored（1.08秒）。
  初轮3个current-source摘要pin失败原件保留，新身份明确固定后重跑；历史fixture未改。
  独立源审确认退化关系与两个误路由入口，保留原mu_o>=2^-20及D/G/RR/Beauty限制，
  不放开一般grazing。新rough0.5与smooth0同IOR/tint在两ABI的SPP1/SPP2/reset全部exact raw
  相同；此前42份涂层raw不变。9场景/ABI的原暂停、取消、数值故障、排空及scope检查通过。
- 两个真实Import/Command/Save/readonly reopen项目，只coat rough0/0.5不同；归档当前CLI
  四份64SPP EXR全文件相同，SHA3456d1f4…，平均RGB0.0750064/0.1500129/0.2250193，
  预冻结均值abs0.005门通过。1614个源码身份build前/出图后相同，两项目各53文件不变。
  当前普通Lambert10作业GPU回归与shared App wasm通过。Native08已构建/封存，实际窗口
  验收另列，不将CLI证明代替窗口。原件rt6/matched-ior-rough-coat-01。
- 下一实用主片为Lambert base上的一般各向同性粗糙GGX层：彩色base、实际模型/相机、HDR/
  矩形光、多反弹及两continuous提案族，正式table owner/全正域/world-frame/数值与MIS验证。
  这仍是待实现范围；matched-IOR退化片不授其它IOR rough、完整PBRbase或RT7–RT9完成。

### 一般方向的半反照率 Lambert 粗糙清漆首档（2026-10-10）

- 新首档不需要方向反照率表：同frame、各向同性、单次散射GGX层，IOR精确1.5、
  coat roughness[0.25,1]，底层为scalar不透明Lambert且逐RGB不超过0.5。理想实数能量界
  与固定f32实现门分别记录；亮Lambert和完整PBR仍待后续表/层方案，不自动压暗来源。
  作者f64预检、TraceMaterial复核及实例vertex RGB[0,1]准入已接入普通Source/Recipe，
  无新的作者格式、材质ABI或Host能力旗标。原weight0、smooth、matched-IOR、受控R1保持。
- 固定1302行与432实际方向的独立数值审计通过原门。旧GPU04 row1270因点积消减超窗
  失败留档；整数精确raw-f32点积/RN-even修复后GPU05同输入误差降至1.686e-7，未放宽门。
  raw法向身份改逐分量整数比较（±0等价）。生产include后的GPU06再次1302行通过，
  输出与GPU05逐字节相同；这里只授有限leaf关系，不声明全域采样分布/所有后端。
- 实际Source sphere、彩色HDR与rectangle六作业覆盖r0.25/0.5/1、两ABI：96²、16SPP，
  finite/invalid0/三scope/排空通过且两ABI各raw相同。max_bounces4是配置；单凸球未证明
  实际连续多次清漆命中，多表面反弹仍需独立回归。工件rough-lambert-core-01/sphere-gpu-01。
- 正式Import/Command/Save/readonly reopen的256²/64SPP HDR来源配方，两ABI CLI EXR
  exact（SHA95497608…）、invalid0/pending0，53作者文件和1619源码文件在该次运行前后
  不变。第一Studio配方在准备前报Stage/lighting composition Unsupported，原项目/日志
  保留；另建HDR来源配方验证，未修改失败作者配方。Studio组合是继续实施项。
- 本机Blender5.2 CPU实际渲染同mesh/source normals、相机、2×2HDR及64SPP；Cell使用
  GGX+Lambert近似，Cycles使用Principled，模型差异明确。统一linear EXR和Narkowicz+
  sRGB/EV0显示后，中央7232像素RMSE0.0104155、MAE0.0084348仅作为观察，不用曝光
  修复差异。四个方向的环境校准exact，只覆盖两个texel，未授完整HDR映射证明。
  本机Blender窗口也实际F12渲染既有mirror参照；GUI截图与headless EXR分开保存。
- 当前render lib385通过32ignored；新shader结构验证通过，48旧清漆、12薄片、24受控
  multispp raw与各既有版本全byte-equal，Material30v7→neutral32完整Pixel80通过。
  shared App wasm check通过。工件rough-lambert-core-01/regression-01；旧数值失败留档。
  Native09当前包验收、实际多表面反弹和Studio组合继续，不关闭全RT6/RT7–RT9；未新增提交。

### 两表面运输、Cycles 实窗及显式配方灯光（2026-10-10）

- Native09以只读方式打开上述正式HDR来源项目，实际64/64完成、候选1/epoch1、方形fit。
  Inspector核coat0.25/r0.5/IOR1.5/tint0.8/0.6/0.9；正常CmdQ后重开同项目并再次64/64完成，
  53作者文件全不变。独立Material Raster球仍明确Unsupported，此窗口验收不包含GUI写事务。
- 新two-panel场景：黑环境、方向delta光、A背光/B受光。GPU前独立CounterHash固定94样本/
  83像素见证，真实两ABI、三粗糙度、max1/2/3共18Job通过：max1严格黑、83见证max2正值、
  max2/max3完整raw exact、两ABI exact、16SPP/finite/invalid0/scopes/排空通过。
  此门证明continuation到第二个coated surface，不授所有路径第三次命中或绝对辐射积分。
  原件indirect-gpu-01/root-indirect-gpu-proof-01.json及独立multi-bounce-design-01。
- 本机Blender窗口已打开共同rough-sphere HDR工程并F12实际完成；GUI显示Time0.87，
  不作为性能比较。新四条远离边界射线覆盖全部四个HDR texel，线性RGB全部exact。
  新CPU64SPP主图封存运行时OCIO配置（Linear Rec.709，SHA47a7d83e…），与旧Cycles主图
  像素完全相同；旧四方向/色彩证据未回写。原件formal-source-01/color-hdr-calibration-04、
  color-main-reference-05与blender-gui-common-proof-01.json。
- 正式显式Lights接入共享Renderer组合器：总analytic≤256、作者≤32，作者参数临时copy
  先计预算；旧Model、输出灯Vec与bounds scratch同时准入。来源相对frame的保守AABB八角点/
  maxextent归一化，不重复origin；矩形长宽/corner用f64构造后单次checked窄化。
  disabled/include/intensity遵循原作者值，来源灯不乘rig强度，HDR和mesh emission保留。
  Arena改消费同一矩形/灯转换与bounds，移除原f32长宽比二次缩放；未修改作者格式。
- 390 renderer、5 Arena stage、15 App input测试及shared wasm通过。原先失败的显式灯光
  作者项目直接复验，两ABI256²/64SPP EXR exact（SHA198a17b1…）、invalid0/pending0，
  1620源码及53作者文件build/运行前后不变。旧Unsupported项目/日志仍保留，新成功属新版本。
  同矩形/HDR的Cycles Principled中央区域RMSE0.0346626仅观察，不同模型不设像素等价门。
- 原件lighting-formal-01/root-proof-01.json。此片仅显式Lights；legacy Studio/LightBox与
  Stage仍拒绝，Native09早于灯光接入，Native10另验。完整材质、CPU总预算、性能及RT7–RT9
  继续，整体未完成、未新增提交。

- 实窗Native10实际发现前端DTO仍限定Source/None，拒绝已在CLI通过的显式Lights。
  原包/AX/截图留档，修复`TraceRecipePreviewData`接纳和复制前上界检查，并让正式App回归
  实际调用factory.preview_data，不再只验CPU输入。App这一项通过；frontend9通过1GPUignored，
  wasm再验通过，所改Rustfmt/diff通过。
- 新Native11封存当前包（SHAe20b0ff7…），原保存自定义矩形灯配方实窗64/64完成、候选1/
  epoch1、方形画面可见，自定义灯组标签与53作者文件不变。原件native-11/gui-runtime-proof-01.json。
  Raster灯组仍明确Unsupported，未将Trace成功授予Raster；本次只读，不称GUI作者写事务验收。

### 方向反照率归一 Lambert 清漆与低采样噪声（持续验证）

- A1以共享E/B node-loss构造SS coat的Tc/Tc_bar，底层系数改为双程Tc除平均透过。
  同frame/IOR1.5/r[0.25,1]/scalar无贴图Lambert的作者RGB可达1，原值保留；不借用base MS，
  不将平均除数用于整PBR。独立input profile与Arena snapshot记录模型身份，旧v4/已捕获
  half公式仅作历史原件。归一化查表是近似模型，不授严格f32或全域物理误差。
- 新438行矩阵/原1/2048中心半径/1/1024全宽预封存后，两ABI实际全部0errors/rawexact。
  table accessor与非零offset被观测；上传payload身份与完整GPU buffer/Material ABI分开。
  18个独立SS积分面板预写门后通过，maxR残差0.000147673、末两级分辨率差0.000027035、
  white能量误差0.000147674；分辨率差非严格积分剩余界。原件bright-lambert-core-01/oracle-01。
- 当前实际Source噪声语料18Job：96²，4seed×Counter64/Sobol64与独立Sobol512参照，两ABI
  rawexact/finite/actualSPP/scopes/invalid0。中央1020像素MSE：Counter0.00192535，
  Sobol0.000225490，比例0.117116，预写0.9采用门通过。只授此固定场景，不宣称所有场景收益；
  原作者采样选择不改，新QA配方经正式Command明确选择Sobol4。
- 亮RGB0.8/0.6/1、white tint、新正式Import/Command/Save/reopen项目已出两ABI256²/64SPP
  EXR exact（SHA84617816…），53作者文件与1621源码run前后不变，renderer391/wasm通过。
  对应本机Blender5.2 CPU实际Cycles参照有相同mesh/camera/dyadicHDR/rectangle与64SPP。
  相同Narkowicz/sRGB/EV0对照更平滑，中央RMSE0.0673596仅不同模型观察，不设像素等价门。
- 新候选仅改proposal：exact-normal/r[0.25,1]条件GGX反射，以及r1任意正view的uniform
  shading hemisphere；其它view/r仍原Heitz+原PDF。物理f/E/B/Tc不改，geom null不重采样。
  v2 profile区分，此候选数值/CDF/Job继续；不将v1证据授予v2。旧48清漆/12薄片/24多采样
  实际回归raw全与既有版本相同，neutral30/32通过。原件regression-02/raw-comparison-01.json。
- 上游研究查阅原始资料：Bounded VNDF 2023代码/2024补充、2026 ReSTIR PT Enhanced与
  2025 ReSTIR PG。后两者的历史/reservoir预算、重连接、身份和GPU退役单独设计，未接入。
  Blender参照按本机fbe6228777e7代码固定；exact Fresnel/correlated Smith/补偿与当前Cell
  Schlick/uncorrelated SS不同，未宣称同模型。完整PBR、玻璃/介质、RT7–RT9仍继续；未新增提交。

### 条件采样 v2 与 Cycles 源码参照收尾（2026-10-11）

- exact-normal / r1 条件提案保持 A1 物理 f、E/B、Tc 与能量代理；新独立438矩阵使用原门，
  实际两ABI0errors/raw exact。另封1024固定UInt方向核心：normal r0.25/0.5/1与general123
  r1，各256行，构造图区间、正事件、三项CDF计数、四象限、实际方向独立density/weight均通过。
  两ABI输出SHAd258a871…；CPU synthetic各7反例拒绝。没有授予endpoint/general cap/
  所有frame/all-f32连续pushforward。原件bounded-oracle-01、bounded-cdf-oracle-01及各Root proof。
- v2真实18噪声Job、18两表面Job通过；two-panel的max1严格黑、83预注册max2正见证、
  max2/max3与两ABIraw exact保留。噪声语料和正式256²/64SPP图与v1逐字节相同：此场景
  未触发新提案分支，不以它宣称条件提案带来额外降噪；既有Sobol/Counter四seed比较仍有效。
  正式两ABIEXR SHA84617816…，53作者文件及编译源码运行前后不变。renderer391/32ignored
  与shared wasm再次通过。原件noise-gpu-02、indirect-gpu-02、formal-cli-02。
- Native12当前包实际64/64完成；Inspector核RGB0.8/0.6/1与coat0.25/r0.5/IOR1.5/white。
  正常退出重开同保存项目再次64/64，53作者文件不变。独立Raster材质球仍明确Unsupported；
  此只读窗口不授GUI写事务。原件native-12/gui-runtime-proof-01.json及完成截图/AX。
- Cycles官方源码固定到本机fbe6228777e7，保存完整bsdf_microfacet.h、svm/closure.h、
  bsdf_util.h及SHA。该版本coat调用dielectric setup并执行microfacet_ggx_preserve_energy，
  下层由bsdf_albedo/closure_layering_weight衰减，tint另按折射光程近似处理。当前Cell的SS-only
  coat与之不同；参考用于解释与改进，不宣称同模型或调曝光补偿。原件blender-source-01。
- 下一片面向塑料/金属PBR底层，先复用已有SS/MS/diffuse/delta与四族fullPDF，使用外层
  Tc_o*Tc_i的保守衰减。错误套用Lambert分母的white mirror反例总能量1.00469769，
  Tc产品版本0.98784506；不得照搬平均归一化。设计与反例位于pbr-layer-design-01；尚未接入。
  完整PBR、玻璃/介质、性能/CPU全生命周期预算与RT7–RT9继续，整体未完成，未新增提交。

### 完整反射 PBR 底层粗糙清漆（2026-10-11，实窗待验）

- 新保守层保留scalar opaque base的metal/dielectric SS、独立MS、D和mirror事件；
  外层beta采用Tc_o*Tc_i，不用Lambert外平均除数。镜面与连续量度分别处理，完整四族
  PDF与NEE/continuation共用。prepare_bsdf_at_cosine只提取原body；旧opaque入口保留原dot。
  A1独立分类保留，不修复或缩暗作者。普通Source/Recipe映射、实例vertex、派生input profile、
  GPU enabled3、Arena snapshot/ABI配对已接；无作者格式、Host旗标或新表。原R1 owner精确
  fixture继续，batch非4096的旧匹配子集仍拒绝。Scalar normal-or-zero域与runtime识别后的
  Numeric明确，不授所有合法作者的派生浮点图。只读接入审计18pin通过，原件source-integration-audit-01。
- 独立234矩阵在实际GPU04两ABI0errors/rawexact（SHAa8cab639…），包括塑料/金属/半金属、
  base r0/.032/.1/.25/.5/1、coat.25/.5/1、法向与斜视、D/G关闭、all0、mirror atom。
  使用原1/2048中心半径；raw代理→独立四族partition→核q后组合PDF，actual方向独立weight。
  原GPU02因Metal packed_float3→uint3转换编译失败保留；改逐组件scalar bits后GPU04通过。
  Naga通过不代替实际Metal编译。Source编译之前捕获的helper资格与随后全Job分开。
- 防止多余coatsample weight图/关闭G仍执行SS图、正f零PDF静默null，以及tiny代理/原子mass
  在进入PMF前丢正支持；采用direction-only、独立support/Tc、checked products与raw顺序门。
  四行预注册tiny回归GPU05两ABI错误掩码[2,1,1,2] exact，不授被拒包物理资格。
- 独立12白炉面板两级SS积分诊断通过，maxquad变化4.691e-5、max模型能量0.9855403；
  变化不是严格剩余界。实际全部96Job：32²/64SPP、4seed Sobol4、两ABI、depth2/RR3，
  finite/opaque/invalid0/count64/scopes/排空/rawexact。预注册单seed1/64、四seed1/128
  均值门通过；max单seed差0.00101090，四seed差0.000419835。仅有限回归启发式，非IID/
  无偏或全域能量证明。Root将原RGBA块+count尾逐字节重排为checker20B，未改数值或旧seal。
- 正式Import/Command/Save/reopen的RGB0.8/0.6/1、metal0.5、spec1、base r0.4、coat.25/.5/1.5
  共同球与HDR/矩形灯，两ABI256²/64SPP EXR exact（SHA4383b754…），作者53文件和源码
  build/运行前后不变。renderer391/32ignored、15组合用例的1条Source测试及shared wasm通过。
  本机固定Blender5.2 CPU同场景实际64SPP图完成；同Narkowicz/sRGB/EV0中央RMSE0.100649
  仅不同模型观察，Cell仍较暗/略多噪声，不用曝光隐藏，不把它称为Cycles等价。
- 48旧coat、12Thin、24受控multispp原始文件均与既有版本全byte-equal，neutral30/32完整
  Pixel80通过。首次Root文件筛选错误选0份，不作证据；修正报告显式断言48/12/24后比较。
  原件regression-01/raw-comparison-02.json。Native13已构建封存，computeruse检测Mac锁屏，
  实窗尚未验收；正式CLI/CPU部分继续有效。整体RT0–RT9仍未完成，未新增提交。

### PBR 清漆实窗重开与噪声语料（2026-10-11）

- 解锁后Native13实际首次64/64完成；材质Inspector核RGB0.8/0.6/1、metal0.5、spec1、
  base r0.4、coat weight0.25/r0.5/IOR1.5/tintWhite。正常菜单退出、进程消失，重开同保存项目
  再次64/64完成；53作者文件与1704编译源码在该次验收前后不变，包SHA946562cf…未变。
  独立Raster Material预览仍明确Unsupported；本次只读，不授GUI写事务。
  原件native-13/gui-runtime-proof-01.json及AX/实际截图。锁屏障碍解除。
- 新PBR固定语料只增加ignored实际Job入口，没有改变生产算法或原作者采样选择。
  同球/rectangle/non-dyadic2×2HDR/96²，metal0.5/spec1/base r0.4/coatr0.5，
  两ABI共18Job，4seed Counter64/Sobol64与独立Sobol512参照，rawexact/actualSPP/finite/
  invalid0/scopes/排空通过。中央1020像素MSE为Counter0.002630716、Sobol0.000469559，
  比例0.178490958，预写0.9门通过。只授此固定场景；512SPP非精确真值，不宣称全场景收益。
- 同一96²场景本机固定Cycles CPU分别64/512实际渲染。noise-comparison-01.png显示
  Counter64/Sobol64/Cell512/Cycles64，同Narkowicz+sRGB/EV0；归一空间和不同物理模型
  分别记录。Cell64仍有噪声，不能以这项观察宣布Cycles画质等价或全部清漆完成。
  工件rough-pbr-core-01/noise-gpu-01、root-noise-proof-01.json与noise-cycles-01。
  贴图/独立法线、其它IOR/小coat roughness、厚玻璃/介质/anisotropy与RT7–RT9仍继续；未新增提交。


### 粗糙 PBR 清漆亮度、联合漫反射与最终验收（2026-10-11）

- 本轮范围为 scalar 反射 PBR 粗糙清漆的亮度/噪声及其配方执行链路收尾。
  Cycles 作为主要画质参照；旧 opaque/Thin/A1/R1 模型与原始系数表保留，不关闭 RT7–RT9。
- 新 PBR v5：height-correlated Smith GGX base SS 与匹配 E/B/MS；固定 IOR1.5 外层精确
  dielectric Fresnel/uncorrelated SS 与对应 R/Tc；spec/mirror 采用 min(Tc_o,Tc_i)，
  covered diffuse 采用联合 J=2∫TbTc mu dmu 归一化。只对 diffuse 使用 J，不作用于整个 PBR。
  理想兼容积分的互易与单位能量预算独立审查通过；有限 LUT/f32 并非全域精确证明。
- 三张新增表与原表共同借用同一 prepare owner。旧场景266256B，PBR1065024B，
  对应 C4/E8 偏移0/16641/33282/49923，forecast与实际字节/借用切片的新回归通过。
  joint 生成器读取短 Rust 字面量时先还原真实 f32，再 f64 积分；原14304项差异保留，
  修正后与独立表0 u32差，SHA86cb8b8f…；廉价回归防止重新按文字的 f64 值积分。
- 活动 J 正项采用 checked product；无 covered diffuse 支持时跳过 J，scale0跳闲置 base
  proxy，eval按channel惰性计算 uncovered/covered。独立 minnormal/zero rho、D on/off
  masked四行实际 GPU07两 ABI failure0，pure-coat f/pdf/q/bin/sample逐位相同。
  旧四项非法/tiny拒绝GPU07保持[2,1,1,2]，不把真实 tiny-positive 下溢改为静默零。
- 最终独立234矩阵实际 GPU07：两 ABI各0errors/rawexact（SHA70f9e1a…）。输入与原
  1/2048相对半径未放宽。12独立炉目标的96实际 Job/64SPP/4seed/Sobol4/32²亦0errors，
  完整Source/真实采样数/finite/invalid0/scopes/排空通过。CPU最大能量1.00000306225的
  quadrature/LUT残差披露；均值门是有限回归启发式，非严格积分剩余界或全域证明。
- 最终同保存作者53文件、相机/球/HDR/矩形灯、256²/64SPP/Off/EV0 的正式CLI05两 ABI
  EXR全字节相同（SHA599dca44…）。以本机固定 Cycles64线性图为参照，中央平均RGB差
  从0.0507733降至0.0451937，改善10.9893%，预写10%门通过；RMSE从0.100649降至0.095284。
  早期min、correlated-base、exact-SS候选未达到亮度门，全部原件保留，未改曝光或旧门。
- 最终18噪声Job：同模型独立512SPP参照，4seed Sobol64 MSE0.000483381，
  Counter64 MSE0.002670213，比例0.181027（原≤0.9门通过）。相对product Sobol MSE
  增加2.9437%，在预写≤10%退化限内；不能写成相对product改善噪声或Cycles同画质。
- 48旧coat、12Thin、24受控multispp与原件全部byte-equal，neutral30/32完整Pixel80通过。
  Root第一次比较文件名筛选选0项并断言失败，未授证据；最终严格数量报告为
  regression-01/raw-comparison-final-02.json。
- renderer392/32ignored、asset_preview172/11ignored、eui_components278、eui_winit39/1ignored、
  Arena源保真2、PBRSource组合测试、shared wasm、两项Python回归、scope fmt/docs/diff检查通过。
  App初次全lib895passed/6failed/30ignored；2项旧Domain登记期望、1项旧普通准备拒绝期望
  已更新并复测，声明XML补齐既有9项HDR/Recipe命令且两项菜单测试复测通过。
  材质工作台测试改用当前author来源闭包；built-in shape切换保留同一source，custom Model
  切换重新获取闭包，实际工作台回归通过。没有将旧保存态reader伪作当前作者来源。
- 最终Native14包已封存（SHA288a3bbe…），尚待实际窗口首次64/64、正常退出与重开验收；
  computeruse当前明确检测Mac锁屏，已请求手动解锁。当前无窗口部分有效，未新增提交。
  工件统一位于 /Volumes/App/codex/Cell-raytrace-qa/rt6/coat-brightness-01。


### 本轮实窗验收与提交收尾（2026-10-11）

- 用户解锁后 Native14 正式保存配方首次实际64/64采样完成，球体预览正常；通过原生菜单
  正常退出并核进程不存在，重新启动同包/同保存项目，再次实际64/64完成且图像正常。
  本次再次正常退出；1711项编译源码、包SHA288a3bbe…与53个作者文件验收前后保持不变。
  首次窗口读取超时/空白原件与项目open堆栈保留，不作验收；后续完整AX和实际截图才授资格。
  原件native-14/gui-runtime-proof-01.json、first-render-02与reopen-render-01。锁屏阻碍已解除。
- 本轮粗糙反射PBR清漆亮度/噪声及必要配方执行依赖已完成验证，按授权提交后停止本轮。
  有限画质门与数值回归通过；未关闭整个RT0–RT9、所有Cycles材质或完整CPU生命周期预算。
  运行生成物留在 /Volumes/App/codex，源码/回归/当前模型与进度文档组成同一可回退提交边界。
