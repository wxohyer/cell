# Cell 课件特效、气流、火焰与流体系统

日期：2026-09-08。状态：**详细设计，待开工评审；尚未实现**。
2026-09-13 范围说明：本文保留为早期总体提案与后续能力参考。当前用户要求收拢首版，
以新的[产品设计](../product/courseware-effects-prd.md)、[精简架构](courseware-effects-system.md)和
[文件规格](courseware-effect-format-v1.md)作为精简首版依据；**该精简方案已于 2026-09-13 获用户批准，现正实施，尚未完成运行验收**。
本文中的体积/流体求解、完整特效 Inspector、子发射器和通用 Blueprint 桥不构成新首版的前置；
旧简化发动机及 6 秒周期仅是历史示例，实际课件应绑定当前导入模型和真实动画时长。

本版将特效从远期扩展提升为首个内燃机课件的正式交付内容。
配套：[三维资源](three-d-asset-system.md)、[渲染管线](three-d-rendering-system.md)、
[实施步骤与验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-plan.md)。

## 1. 用户场景与能力分级

第一条闭环是四冲程内燃机剖面：机械运动、进气、压缩、点火/做功和排气共用课件时间，
能够暂停、单步、拖动到指定相位、改变播放速度和重复演示。随后支持逼真烟火、倒水和水面互动。

| 能力 | 适合的课件 | 实现路径 | 能力声明 |
| --- | --- | --- | --- |
| 可控教学特效 | 气流方向、进排气、燃烧位置、热量/运动路径提示 | 流线/箭头、粒子、ribbon、flipbook、解析/采样向量场 | 教学示意；视觉粒子数量不自动代表物理密度/质量流量 |
| 烘焙模拟回放 | 固定条件下的逼真烟火、液体倾倒/飞溅 | 外部离线计算 → Cell 体积/液面/粒子序列 → 流式回放 | 对已烘焙参数可重现；改变障碍物/入口等需重新计算 |
| 实时交互求解 | 改入口/水位/障碍物后实时响应 | 独立 gas / shallow-water / liquid backend | 先声明视觉近似；定量教学需另有模型与误差验证 |

这三层使用同一资源、实例、控制与质量接口。首版用教学特效交付内燃机，
不把通用三维液体求解器设成前置条件。高斯泼溅保持捕获场景表示的独立职责，
不作为动态气体/液体状态容器。

流线表示瞬时向量场的切线曲线；运动粒子的轨迹是随时间积累的路径，非定常流中两者
不能混称。界面将“方向示意”“轨迹”“物理量色标”分开标识；定量色标必须绑定有单位的输入场。

## 2. 模块和权威状态

先在现有规划的 crate 内建立模块，不立即新增一个包揽物理、渲染和编辑器的总库。

| 所有者 | 具体内容 |
| --- | --- |
| `cell_3d::effects` | EffectAsset、类型化模块/参数、实例生命周期、时间/事件契约、CPU 参考求值、backend 接口 |
| `cell_3d::fields` | 方向/速度场、体积和液面 clip 的平台无关语义、采样坐标/单位、边界与验证 |
| `cell_3d_tools::effects` | 发射器模板、路径/场加工、flipbook、SDF/碰撞代理生成、体积/液面烘焙转换与诊断 |
| `render::effects` | GPU 粒子状态、compute、排序/间接绘制、软粒子、体积步进、液面渲染与 GPU backend |
| `scene_editor` | Effect/Field 组件、参数/边界面板、资源引用、动作/Diff/项目适配；复用 Workbench |
| 组合宿主 / Blueprint bridge | 课程时间、机械动作与特效绑定，Play/Pause/Step/Seek/参数控制，任务取消 |

CPU EffectInstance 保存权威控制状态（引用版本、tick、seed、输入事件、backend/profile），
动态粒子/场状态由选定 backend 唯一持有。GPU backend 中的 buffer 不在 CPU 再维护一份
可独立写入的完整模拟；CPU 仅有带 tick 的诊断或显式 readback 结果。
需要参与测评的物理状态来自经验证的 CPU/数值模型或固定数据，GPU 外观不能成为分数判据。

CPU backend 属于 cell_3d，可无窗口运行；GPU backend 实现在 render，由宿主注入。
三维核心不依赖 render/wgpu。离线 GPU 烘焙如确有需要，由上层工具可执行宿主组合二者，
cell_3d_tools 纯转换库不反向依赖渲染核心。工具输出仍通过 ProjectSession 原子发布。

## 3. 规范资源与实例组件

| 资源 | 关键字段 |
| --- | --- |
| `EffectAsset` | schema/version、发射器、Spawn/Initialize/Update/Output 模块、stable parameter ID、默认值/范围/单位、seed/culling/seek policy、预算 |
| `VectorFieldAsset` | grid/spline/解析场、bounds、grid-to-local、方向或速度语义、单位、采样策略、时间域、typed Blob |
| `VolumeClipAsset` | 采样时间、bounds、grid transform、density/temperature/emission 等通道及量纲、稀疏 brick 索引/LOD/摘要 |
| `LiquidSurfaceClipAsset` | 每样本 mesh 引用、时间、topology signature、可选速度、bounds、材质绑定 |
| `ParticleClipAsset` | 带稳定粒子身份的样本/块、出生死亡信息、时间和属性布局；有具体来源需求时提供 |
| `FluidSimulationAsset` | solver/model version、领域/分辨率、初始/边界条件、介质参数与单位、精度/步长/收敛/工作预算 |

新增类别先复用 Catalog 的 `Custom("cell.effect")`、`Custom("cell.vector_field")`、
`Custom("cell.volume_clip")`、`Custom("cell.liquid_clip")`、`Custom("cell.fluid_simulation")`
等命名空间；登记对应 schema/DomainAdapter、发现/复制/删除保护和迁移。
大数据复用 Model 的 typed Blob、staging、多 Blob Revision 和 cook/驻留体系。
描述中写出摘要并不等于 Blob 已被项目保留，必须经过正式发布与恢复验证。

`EffectComponent` 引用 EffectAsset、参数覆盖、局部空间、时间源绑定、seed策略与启用状态。
`FieldComponent` / `FluidComponent` 引用场/求解定义和边界；Prefab 可携带这些组件。
发射器 ID、参数 ID、依赖引用均稳定；实例内粒子 ID 只用于本次 run，不进入项目资产目录。
运行产生的粒子、pressure grid、排序 buffer 和逐帧 Pose 不写入 Undo。

参数按职责分三类：显示参数（颜色、线宽）、连续输入（入口速度/阀门开度）、结构参数
（最大粒子数、求解网格、模块结构）。显示参数可立即更新；连续输入记录时间事件；
结构变化重新分配/初始化并使不兼容检查点失效。烘焙资源的控制参数变化标记需重新烘焙。

## 4. 可组合模块先于节点编辑器

第一版通过类型化配置与 Inspector 组合以下模块，后续 VFX 图编译到同一描述：

- Spawn：rate/burst、相位区间、入口形状、表面/路径采样、最大存活数量。
- Initialize：位置/速度、寿命、大小/朝向、稳定随机序列、局部或世界空间。
- Update：路径跟随、向量场平流、解析力/噪声、阻力/浮力示意、年龄曲线、简单碰撞/消亡。
- Output：箭头/线、billboard、mesh particle、ribbon/trail、flipbook、体积或液面。

模块显式声明读写属性、数据类型、执行阶段和有界输出；编译时检查未初始化属性、
不可组合模块、缺少能力和扩张预算。不允许一个 Update 无限生成新系统。
子发射器/事件链限制深度、每 tick 事件与粒子数量；被裁剪的数量进入诊断。
教学示意的 field-follow 模块与实时 solver 输出是两种来源，不能混用物理语义标签。

借鉴 Unity 将资源定义与实例控制分离的方式，其组件提供 pause、step、reset、seed 与
参数覆盖，见 [VFX Component API](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.0/manual/ComponentAPI.html)。
Blueprint 编排课程步骤和参数；VFX 模块执行有界数值更新，保持一套行为语言。

## 5. 时间、重放与多视口契约

宿主向 Scene、动画与 effects 提供同一个课件时间，效果不读取墙钟自行推进。
基础记录是 `run_id + instance_generation + tick_index + fixed_step + seed + input_revision`。
墙钟只驱动宿主安排多少 tick，显示帧可以插值，不改变权威模拟时间。
首个示意档可取固定 1/60 秒步长，求解器的稳定性要求另由 profile 决定，不硬套该数值。
步长属于宿主传入的 `LessonTimeProfile`：GeneralLesson建议1/60秒，EngineLesson为1/120秒。
档案在run创建时冻结，同一课件中的机械/事件/特效遵循同一公共tick合同；切换档案需重建
并使检查点失效。solver可在公共tick内做有界substep，不自行改变公共时间。

公共课件时间下可有多个 `PlaybackGroup`（如一台发动机的机械、标签与全部特效），
通过时间锚点、倍率与暂停门派生组内目标tick。全课件暂停冻结宿主，单组暂停只冻结该组；
恢复时重设锚点，不追赶暂停期间的时间。倍率通过固定步的组内tick累积实现，
不让各effect按显示帧自己计时。命令显式指定Lesson或Group；暂停中的单组Step推进一个组内tick。
组内LessonSynchronized效果不能独立冻结而让机械继续走，显示开关只控制其可见输出。

| 操作 | 行为 |
| --- | --- |
| Play / Pause | 按目标恢复/冻结整份课件或一个机械与效果绑定组；暂停后无隐藏发射/模拟推进 |
| Step | 目标组推进一个逻辑tick；组内机械/场/效果一起更新；整课件Step按各组暂停门执行 |
| PlaybackSpeed | 改每单位墙钟推进的课件时间；不偷偷修改物理参数或单步长度 |
| Seek | 指定目标时间/tick与新请求代次；只接收最新结果，可取消/显示准备中 |
| Reset / Loop | 按资源声明重建初态/随机策略；循环相位与事件身份明确 |
| SetParameter | 校验类型/范围/权限，连续输入入时间事件日志；结构参数触发重建 |

无状态解析效果直接求目标时间；有状态粒子/solver 从最近兼容检查点重放；烘焙 clip
按采样时间直接定位。检查点键包含资源/参数事件版本、backend、solver版本、质量档、seed
和 tick；长距离 seek 有工作预算，不能在 UI 线程无限追帧。
拖动重放禁止重复发出业务/音频/外部副作用；内部粒子事件可以用于重建，成功定位后
只发布一次状态完成通知。旧 run 或旧 Seek 的异步结果不得覆盖当前实例。
定位状态区分 `requested_tick` 与 `committed_tick`；依赖未就绪时保持上一份整组一致快照，
机械、标签与效果全部到达目标后才原子发布。可选缺失效果只能以明确降级状态省略，
不能显示新活塞配旧火焰。后续Seek取消前次准备，不把未完成目标当作已显示时间。
Seek完成后增加 `event_traversal_generation` 并把事件游标重建到目标时间；
此后正常向前再次跨越点火可重新触发。该代次只用于事件去重，不参与视觉随机seed。

固定 seed + 固定步长仍不能自动保证不同 CPU/GPU 位级一致。支持声明区分“同一后端重放”、
“跨后端在指定容差内一致”和“烘焙样本一致”；每个档案必须有证据。
课件测评依赖的数值不由不确定的 GPU 粒子碰撞事件直接决定。

`LessonSynchronized` 实例离屏仍维持时间或按合同重建；`VisualOnly` 装饰实例才可选择
离屏暂停。两个视口渲染同一实例不能模拟两次；每场景每 tick 的 simulation graph 执行一次，
产生结果后各 view 分别做 culling、排序和绘制。
Unity 官方也区分固定步进与精确固定时间、可见性策略；Cell 课程同步采用更明确的时间约束，
见 [VFX Asset 设置](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.0/manual/VisualEffectGraphAsset.html)。

计算跟不上时限制追赶预算并报告模拟滞后，或在用户选定的档案内降低纯显示质量；
不得任意放大步长、跳过关键 tick 或因开关视口改变课程结果。
正式控制走 `EffectRuntimePort`，句柄绑定 run/instance/generation，不暴露 Widget 或 GPU buffer。

## 6. 第一条课件：四冲程内燃机

提供一个程序生成的简化剖面夹具，尺寸/动作来自明确参数，不依赖旧 Playground 模型或 UI。
对象有气缸、活塞、连杆/曲轴、进排气口、阀门与点火位置；机械运动先用刚性层级和解析函数，
不等待完整角色骨骼系统、FBX桥或实时燃烧 solver。

统一 `EngineCycleState` 在课程样例组合层计算：累计曲轴角、0–720° 相位、循环号、
活塞位置、阀门开度、当前阶段、点火 marker。cell_3d 只看到通用 Transform/参数/事件，
不把“内燃机”业务枚举写进通用库。
首个夹具采用6秒展示周期、1/120秒固定步长，每tick一度；这是该课件profile，
覆盖通用示意档的默认步长。后续改变转速时积分转速轨迹保持累计相位连续，
不能用当前转速乘总时间；显示时才对720度取模。

| 示意相位 | 教学表现 | 关键约束 |
| --- | --- | --- |
| 0–180° 进气 | 进气口箭头/粒子进入缸体，使用独立进气配色 | 发射受进气开度控制，缸壁/活塞边界裁剪 |
| 180–360° 压缩 | 关闭进排气入口，粒子随腔体示意变化 | 不从粒子数量推导真实压力；压力曲线需单独模型/数据 |
| 360–540° 做功 | 在点火 marker 触发火花、局部火焰/发光与做功提示 | 同一次循环只触发一次，暂停/多视口不得重复点火 |
| 540–720° 排气 | 排气口轨迹/烟气沿出口移动 | 与排气开度和周期一致，循环后按声明重置/续接 |

上述是简化教学相位，真实发动机提前点火、配气重叠、泄漏和燃烧过程不在该夹具假设内。
循环事件键含 `(run, instance, event_traversal_generation, cycle_index, marker_id)`，从累计相位检测跨越区间，
避免大显示间隔跨过 marker 或多次回调重复触发。长步进跨多个周期仍按公共 tick 回放。

气流首版使用入口路径/向量场、流向粒子和简单解析碰撞边界；缸体/活塞/阀门移动边界
由同一 tick 的 EngineCycleState 更新。初版机械位置驱动发射/裁剪，不承诺求解压缩气体的
守恒或燃烧方程。火焰先用受控 flipbook/粒子+HDR emission，可选有预算的灯光贡献。

交付操作：播放/暂停、单步、相位滑条、阶段跳转、0.25/1/2 倍播放、进排气/火焰显示开关、
两实例并排、保存重开。界面区分“播放速度”与未来的“发动机转速参数”，后者改变物理模型
条件，不能用相同滑杆隐式替代。
为课件导出固定时间采样图像/视频提供同一离线时间入口，编码由工具宿主负责。

## 7. 烘焙烟火与液体资源

原生 tools worker 接收完成烘焙的 manifest 和依赖，校验帧范围/时间基准、通道/单位、
坐标、bounds、缺帧、摘要及工具版本，再转换为 Cell 的稀疏 brick/mesh sequence。
不直接把正在写入的缓存目录作为完成资产；取消/损坏不能发布半套时间序列。
Blender 的 Replay 是边播边算，本管线选择完整 bake，见
[Blender Fluid Cache](https://docs.blender.org/manual/id/5.0/physics/fluid/type/domain/cache.html)。

OpenVDB 仅作为原生工具读取的稀疏体积来源，不是流体求解器或浏览器运行格式；
参见 [OpenVDB 官方说明](https://www.openvdb.org/)。
归一化字段与物理量分别记录，不能看到 `temperature` 字段名就默认单位为 Kelvin。
裁剪空砖、量化与LOD有误差报告；Web运行使用 Cell 加工产物，默认不携带 OpenVDB 工具链。

体积首版支持密度/颜色或发射强度回放和深度遮挡，逐步加入温度到颜色映射、阴影与更好散射。
时间插值要求兼容网格/坐标/通道；不同布局需重采样或明确逐样本播放。
液面缓存可能每帧改变拓扑，首版逐样本播放；不将任意液体序列套入普通 morph 顶点插值。
只有topology signature一致、跨样本顶点对应关系明确且经过验证才插值，
不能仅凭顶点/索引数量相同判定；可选速度辅助重建有单独误差门禁。

按时间窗口预取相邻块；限制下载、解压 scratch、CPU/GPU驻留和每帧上传。
seek 等待资源时保持最后有效完整样本并显示目标准备状态，不能假称已到目标时间。
更改烘焙物理参数使缓存失效，旧结果标识原参数，不能继续冒充新条件的模拟。

## 8. 未来实时气体和水

### 气体/烟火小域

以有界速度场、平流、边界条件、压力投影及密度/温度等通道为可评估路线；
首个 spike 明确 incompressible visual gas 的假设，不拿它代替缸内可压缩燃烧分析。
火焰渲染与燃烧模型分开；fuel/temperature/reaction 是否具备物理含义取决于求解档案。
CPU参考与GPU版本比较边界、散度/残差、收敛趋势及可重复性，再决定正式实现。
算法背景可参考 [GPU Gems 3 流体求解与渲染](https://developer.nvidia.com/gpugems/gpugems3/part-v-physics-simulation/chapter-30-real-time-simulation-and-rendering-3d-fluids)，
其历史实现不作为当前设备性能保证。

### 水分成表面与全三维两条路线

浅水/高度场优先覆盖水槽、波纹、水位传播，边界/干湿/正水深和稳定性分别验证。
它不能表达自由面翻卷、倒水液滴或封闭管道全三维流动；视觉飞沫是附加粒子。
表面方法与全三维飞溅的差异也见原论文
[Ships, Splashes, and Waves on a Vast Ocean](https://arxiv.org/abs/2108.05481)。

全三维液体先通过烘焙缓存交付倒水/飞溅；实时方案另以小容器测试 FLIP/APIC、SPH/PBF
等候选的质量、碰撞、表面重建和目标设备开销，不现在锁定算法或引入多套依赖。
共享接口包括初始/边界条件、step/checkpoint/restore、场/表面输出与 diagnostics；
接口不能强制所有 backend 使用同一粒子或网格内部布局。

solver 有 substep/CFL 等稳定性策略、最大迭代和 scratch 预算；不稳定时给出失败/降级状态。
分辨率每边翻倍的三维单通道就有 8 倍元素，速度、压力、散度、双缓冲和表面重建都要计入峰值。
初始试验档建议 32³/64³ 气体和 128²/256² 浅水；仅作为可测起点，按Mac/Web实测决定发布档。
定量测评需要单独的误差、质量守恒/边界、收敛测试与模型适用范围说明。

## 9. Render Graph 接入与预算

Simulation graph 先产生已完成 tick 的 GPU 资源版本，然后每 view 的 feature 消费它：
粒子可见性/排序/绘制，体积 ray march，液面深度/法线/着色。
compute读写使用显式版本或ping-pong；不能对同一buffer建立不合法反馈，也不能每视口重复模拟。
模拟的下一tick状态/教学事件是显式持久输出根，不能因没有可见draw消费者被图编译器剔除。

气流箭头可走普通mesh实例；透明/软粒子采样同投影和分辨率约定的opaque depth，
火焰使用线性HDR发光，烟雾/体积在HDR阶段做透射与发射合成，再进入统一显示变换。
多体积重叠和与透明mesh交叉有单独合成策略，首期限制为一个主烟火体积/受控透明层。
液面独立处理深度、法线、反射/折射；读取的背景颜色必须是显式先前版本，不能边写边读。
泛用透明/Gaussian合成的限制仍适用，不因新增特效而默认保证任意交叠正确。

预算至少包括：存活粒子、每tick发射/事件、trail段、网格实例、brick数、每像素步进、
体积/场分辨率、solver迭代/子步、排序scratch、上传字节和in-flight资源。
GPU粒子后端有能力门禁；缺能力时使用已实现的CPU小规模/烘焙档或明确不可用，
不因名字含Web就承诺完整求解。场景关闭/Stop释放实例状态，资产缓存按引用和预算回收。

## 10. 完成标准

首个内燃机包验收机械与特效同步、气流方向/边界、点火唯一、暂停/单步/seek、
两实例/多视口、重放与保存重开。自动测试验证时间/事件/资源，实际运行和画面验证体验。
后续烘焙与solver各有独立完成条件；仅增加 EffectAsset/FluidComponent 类型不算完成。
实施编号为 F0 时间/资源、F1 基础效果、F2 内燃机、F3 烘焙烟火/液体、F4 浅水/气体、
F5 全三维液体研究；插入原D路线的依赖和逐步提交清单以实施计划为准。
其中F1a先交气流与火焰的可定位最小效果，F1b扩展GPU粒子与更大规模；F2只依赖F1a。
