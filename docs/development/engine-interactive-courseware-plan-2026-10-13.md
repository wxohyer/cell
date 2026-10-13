# 内燃机交互课件：制作与体积效果接入方案

状态：用户已于 2026-10-13 批准全部阶段，按阶段实施与验收。

实施记录见[阶段交付与验收](engine-interactive-courseware-acceptance-2026-10-13.md)。
本文下列能力清单与接口表保留批准时的规划；实际工程的公开接口为 Reset、Play、Pause、
Locate、SetSpeed、GetPhase，Play 包含继续播放，Locate 包含暂停与定位。单步采用
1/60 秒增量，保留当前分数时刻；后续用户要求的 AudioSource、默认透视相机、Orbit 和
工作室面光源均已进入正式项目。实际窗口验收及尚未关闭的门禁以交付记录为准。

基线：`d4e861fc`，2026-10-13。本文区分当前事实、制作目标与待实现能力。

## 1. 交付目标

交付一个能在 Cell 中打开、运行、点击演示、修改和保存重开的 `.cell` 项目。
模型、场景、界面、蓝图和效果均为正式项目资源；课件的播放控制、教学阶段和 UI 响应保存在
可编辑蓝图中。每版分别记录编译、自动验证、真实运行、视觉观察与保存重开结果。

用户已明确补充边界：单课件的数据与逻辑属于项目文件。四冲程状态、阶段文案、
控件流程、模型名字、Unity 坐标校准、颜色与光学参数均不进入 Cell 生产代码。
独立制作工具位于 `/Volumes/App/Cell Projects/EngineLesson.source/`，仅依赖公开 Cell SDK，
负责通过正式 Command 制作课件；运行时只执行保存的项目资源，不加载制作工具。
Cell 中只新增通用剖切、有限体积 Effect、作者 Inspector 和运行/绘制接入。

本次用户指定模型为 `Petrol_Engine_512_Repeat_Animated.glb`，并明确选择 Unity 工程中的
`EngineGasVisual.unity` 连续体积气体版作为效果参照。正式项目按用户指定位置保存为
`/Volumes/App/Cell Projects/EngineLesson.cell`，存在同名项目时拒绝覆盖。
源目录只读，转换输出、日志、构建缓存和 QA 放在
`/Volumes/App/codex/Cell-engine-courseware-20261013/`。

完成标准：

- 一次“运行项目”得到发动机和中文教学界面。
- 播放、暂停、复位、倍速、前后单帧和四阶段定位实际控制同一个 Animator。
- 拖动或定位后，机械、气体、点火和阶段文字来自同一时刻。
- 打开 UI Layout/Logic、Scene Logic 和 Effect Inspector 可继续修改。
- 运行不修改作者历史；作者修改经统一 Command，保存并退出后重开仍可运行。
- 正面及斜视都可观察体积；暂停与反向定位不会遗留旧烟火。

## 2. 已核实的来源

### 模型与动画

用户模型：`/Volumes/App/Models/petrol engine/Petrol_Engine_512_Repeat_Animated.glb`。
它与 Unity `Assets/Source/` 中的模型逐字节一致：13,916,152 字节，SHA-256
`93cc35a7f485e5de20283e5635bc3da0c1cff05ea2b2806f4f445d4fcd90544e`。

模型包含 202 个节点、193 个 mesh、199 个 primitive、14 个 PBR 材质和 31 张 512² 内嵌图片。
没有 skin。机械运动采用 9 个目标的 TRS 动画，保留原活塞、曲轴、连杆、凸轮、气门和弹簧。

| 阶段 | 完整循环时间 | 曲轴角 | 独立片段 |
| --- | --- | --- | --- |
| 进气 | 0–2 秒 | 0–180° | Intake |
| 压缩 | 2–4 秒 | 180–360° | Compression |
| 做功 | 4–6 秒 | 360–540° | Power |
| 排气 | 6–8 秒 | 540–720° | Exhaust |

`Cycle_720` 时长 8 秒；四个独立片段各 2 秒。实际通道比较最大误差约 5.96e-8。
主课件始终使用完整循环，阶段按钮定位到 0/2/4/6 秒并暂停，避免独立片段相位与整周期混淆。
独立片段仍保留为可编辑资源。

### Unity 效果

来源根目录：`/Volumes/App/Unity Projects/EngineGasLabVisual1/`。
实际依据为 `Assets/Scripts/VolumeGas.cs`、`Volume.shader`、`Section.shader`、
`EngineGasController.cs`、`ExhaustDebris.cs` 和 `Assets/Resources/` 参数。
`CellMigration/` 已提供遮罩原始字节、尺寸和迁入说明；导入时复核其与实际资源一致性。

体积版的核心是：静态腔体遮罩、实际机械姿态、解析密度、沿弯曲气路的平流坐标、
视线积分和不透明深度截止。固定 seed 与相位可直接重建，不需要回放此前全部帧。
气体色彩及相对压力用于教学示意，界面不把它们标成实测温度、绝对缸压或 CFD 结果。

源模型坐标与 Unity 世界坐标有 X 镜像差异。导入保留 Cell 的正式 glTF 约定；效果通过一个
显式、可验证的局部坐标变换对齐，不能在模型、遮罩、管道和相机中重复乘 0.03 或重复镜像。
持久锚点使用导入后稳定 LocalId，源节点名字只用于首次校准。

## 3. 当前 Cell 能力与缺口

| 能力 | 当前事实 | 本次处理 |
| --- | --- | --- |
| GLB、PBR、节点动画、Prefab | 已有正式导入和保存重开路径 | 复用 Extended 导入 |
| Animator 播放/暂停/Seek/速度/相位 | 已有实际 Runtime Host | 由 Scene 内嵌蓝图包装公开接口 |
| UI 事件、公开调用、Scene Load | 已有实际 Runtime Host | UI 为 main，加载 Scene 并调用公开接口 |
| 场景背景与透明 UI HUD | 已有运行区域组合 | 真实窗口核对布局、命中和相机输入 |
| 粒子、路径、UV/flipbook 表面 | 已有 Effect 系统 | 用于后续灰烬/火星，不代替连续体积 |
| 连续体积层、采样深度接口 | 当前缺失 | 需扩展 Effect 与 Render |
| 机械剖切平面 | 当前缺失 | 需通用、可保存的 Scene 能力 |
| 点火附加光 | 有 transient lights 基础 | 同一 Effect 样本生成，不每帧写作者灯光 |
| Unity Bloom 与点光源软阴影 | 当前不具备相同支持 | 单列视觉差异；不作为已支持能力 |

普通模型生成器可以复用；旧 `effects` 生成器限定另一份 267 节点来源，不能对当前 202 节点
GLB 使用其固定索引清理流程。新制作入口须复用正式导入与绑定，不放宽旧校验假装通用支持。

## 4. 课件界面与蓝图组织

界面采用透明 HUD：中央为模型，右侧为当前阶段、活塞方向、进排气阀状态和简短说明，
底部为播放、暂停、复位、单帧、倍速、四阶段按钮及周期进度。最上方显示课件名称。
窄窗口时允许控制区换行或滚动，不把教学信息覆盖到燃烧室。

首版采用已有图标的播放、暂停、前后步进和重置；阶段按钮以中文名称和序号识别，
颜色只作辅助提示。可点击控件具备键盘焦点和语义标签。

| 交互 | 蓝图行为 | 状态约束 |
| --- | --- | --- |
| 播放/继续 | 选择 Cycle_720 或恢复当前播放 | 不另设机械计时器 |
| 暂停 | 调用 Animator pause | 保持当前分数时刻 |
| 复位 | 暂停并 Seek 0 | 阶段/文字/效果随时刻更新 |
| 阶段按钮 | 暂停并 Seek 0/2/4/6 秒 | 所有消费者同周期 |
| 前/后一帧 | 按 60fps 栅格定位邻帧 | 边界行为明确，不绕回旧帧 |
| 0.5×/1×/2× | 设置 Animator speed | 速度是运行实例状态 |
| 周期进度 | Seek 到 0–8 秒 | 720°终点与循环归零明确区分 |

资源规划：

- `Main.eui`：界面、UI 事件和 Scene Owner 运行变量。
- `Main.scene`：模型实例、相机、灯光、Animator、本地绑定及公开控制接口。
- `Assets/Models/`：正式导入的 Model、Prefab、Animation、Material 和 Texture。
- `Effects/EngineGas.celleffect`：后续体积作者资源，时钟绑定原 Animator。
- `Effects/ExhaustDebris.celleffect`：后续可选解析灰烬/火星，明确教学增强用途。

公开 Scene 接口规划为 Play、Pause、Resume、Reset、Seek、SetSpeed 和 GetPhase。
UI 只保留 Scene Owner handle；Animator 的私有对象 handle 留在 Scene 内。
图按“初始化”“播放控制”“阶段定位”“状态刷新”组织，节点标题和关键常量使用中文说明。

没有现成 `ui.tick` 事件；持续刷新使用独立私有 RefreshTick 事件，每次查询、更新、等待后
发下一次事件并结束当前 invocation，保持运行预算有界。停止/卸载随 Owner 取消，不另建轮询线程。

## 5. 核心扩展的评审范围

### 5.1 有限体积 Effect

在现有 Effect 资源中增加严格校验的体积层和冻结 VolumeDraw，复用 Scene EffectComponent 的
锚点、Animator clock 和 clip phase map。体积层描述局部边界、遮罩、有限路径/轮廓、
噪声/光学参数和相位曲线；名称、四冲程说明与控制流程属于课件资源和蓝图。

通用层不得新增“内燃机”业务枚举，不执行 Unity C#、任意外部 shader 或开放式源码。
详细字段在阶段 V2 首个实现边界中固定为有预算的形状/通道组合；若无法用有限通用字段表达
原密度公式，应先补充设计差异，不将它塞进 app 私有正文或隐藏硬编码。

静态遮罩优先复用 Texture 资源：256×160×64 R8 切片转成 8×8 布局的 2048×1280
线性 RGBA atlas，约 10 MiB。采样只使用单级 mip，各片 XY 坐标半 texel 钳制，
相邻 Z 切片手动插值，避免跨片污染。它保存三维遮罩；密度仍实时解析求值。

### 5.2 参数与 Inspector

| 参数组 | Unity 当前值/来源 | 作者界面 |
| --- | --- | --- |
| 采样质量 | 72 ray steps | 默认 72，有界质量选项 |
| 光学密度 | extinction 180 | 数字/滑条 Draft，确认一次 Command |
| 噪声 | scale 260、seed 512 | 常用密度尺度，seed 放高级项 |
| 流动 | rate 6、advection 0.42 | 常用强度/速率与高级路径参数 |
| 边界 | 静态 mask、活塞、两阀锚点 | 正式资源/局部身份选择器 |
| 管道 | 四段三次 Bezier、25 个采样点 | 路径资源与可编辑控制点 |
| 阀门 | 43 个轮廓样本 | 有界导入与高级查看 |
| 点火 | 4 秒、强度 0.012、衰减 2 | 同周期时间、颜色和强度 |
| 排气增强 | density 1.35、soot 0.7、billow 0.28 | 独立开关与参数 |

这些数值是迁入起点。引擎间光照单位与色调映射有差异，不能把复制数字当作视觉等价证明。
相位窗口调整必须和机械动画映射一起校验，界面避免暗示修改一个时间数字即可重定时整个机构。

Inspector 修改、资源绑定、复制和删除都经 Effect/Scene Adapter 与 Project Command；
连续预览只更新 Draft。原生和无窗口入口共享校验，不增加 GUI 独占写入口。

### 5.3 剖切

增加通用 Scene 剖切配置，目标限定模型实例/子树，平面采用目标局部坐标。
Inspector 提供启用、法线、偏移和保留侧，默认配置来自 Unity Z=0 的校准变换。
统一影响 color/depth/shadow pass；不能只切颜色留下错误遮挡。
本版不承诺实体截面自动封盖。作者可修改并重新运行；如加入运行开关，须通过类型化
通用 Host 操作控制临时覆盖，不能以修改 Material 正文代替。

### 5.4 GPU 与模块归属

| 模块 | 职责 |
| --- | --- |
| `three_d` | 纯作者结构、预算校验、同时间样本的 CPU 派生 |
| `three_d_tools` | 来源转换、遮罩 atlas 和来源证据 |
| `editor/scene` | Domain Action、完整 Diff、绑定与保存重开 |
| `frontend/effect_runtime`、`frontend/scene_view` | 授权资源冻结、缓存和同帧安装 |
| `render` | WGSL 密度积分、可采样深度、HDR 组合、剖切和设备预算 |
| `app/cell_editor` | 通用作者 Inspector、运行 Host 与能力组合，不含课件流程 |
| 独立课件作者工具 | 模型/Unity 来源转换与校准、UI 与 Blueprint 制作、复建证据 |

深度接口必须显式声明用途、读依赖、在途生命周期和预算；不得在同一 pass 对同一深度
subresource 既附着又采样。若采用深度快照，则沿共享 Host 编码与提交，不另开 queue submit。
体积结果采用线性 HDR 预乘颜色，在色调映射前合成。光照由同帧样本提供。

## 6. 来源映射与格式处理

| 来源 | Cell 目标 |
| --- | --- |
| 原 GLB | 正式 Model/Prefab/Animation/Material/Texture 导入 |
| Unity Texture3D mask | Cell 线性 Texture atlas + 有界切片描述 |
| volume/gas/profile 参数 | Effect 体积层、曲线、路径及稳定锚点 |
| VolumeGas UpdateField | 纯参数派生，输入为冻结 TimeSample 与姿态 |
| Volume.shader | render 内受控 WGSL 实现 |
| Section.shader | 通用 Scene 剖切配置及统一 render pass 实现 |
| Unity OnGUI 控件和 C#播放逻辑 | Cell `.eui` + 可编辑 Blueprint |

本次是新课件资源转换，不修改 Unity 来源，也不恢复旧 Cell 文件兼容。保持当前格式基线，
新字段、schema、预算、格式登记与 serializer 审计同步更新；不再次增加 format_generation。
格式扩展的默认/必填语义必须逐字段说明，不以宽松 Serde 默认吞掉损坏或未知数据。

## 7. 实施阶段与验收

| 阶段 | 可审查交付 | 完成门槛 |
| --- | --- | --- |
| V1 机械与交互 | 当前格式工程、Main.eui、Scene 公开控制蓝图 | 导入、真实点击、相位更新、保存重开、运行不写作者历史 |
| V2 剖切与体积基础 | 通用字段/命令/Inspector、mask、单时刻体积 | 纯校验、atlas 与深度 GPU 验证、正面/斜视、剖切一致 |
| V3 四冲程同步 | 活塞/阀门裁切、弯管流动、点火/排气、教学文案 | 0/2/4/6/8 秒与边界邻域、暂停/逆向Seek、双实例无串扰 |
| V4 编辑与交付 | 参数编辑、蓝图整理、最终 `.cell` 与操作说明 | 取消/冲突、保存退出重开、Native实际演示、Web单独验收 |

每个源码阶段测试、运行、记录限制并形成可解释提交。阶段完成不等于后续阶段已交付。
V1 允许在体积架构评审期间制作，界面明确标为机械与交互预备版。

重点风险与处理：

- 坐标镜像或缩放错误会使 gas 与阀门错位：使用原模型锚点和多相位数值/画面双重核对。
- 剖切只改一个 pass 会产生假遮挡：颜色、深度、阴影使用同一冻结参数。
- raymarch 成本较高：固定步数上限与投影区域预算，Native/Web分别测实际帧时；不预先宣称帧率。
- 复制 Unity 点光/后处理参数不保证画面一致：单独记录 Bloom 与软阴影差异。
- 只展示无法证明可修改：必须实际修改 UI 文案、蓝图参数、Effect 参数，保存重开后运行。
- 不透明、已切掉和半透明区域的组合有顺序风险：以真实深度与多个视角的 GPU 样本验收。

## 8. 证据入口

本次来源清单与 SHA-256 位于任务生成目录的 `evidence/source-manifest.json`。
当前事实依据：[应用能力](../../app/cell_editor/README.md)、
[三维资源](../../three_d/README.md)、[渲染模块](../../render/README.md)、
[特效架构](../architecture/courseware-effects-system.md)、
[输入与作品权威契约](../architecture/editor-interaction-command-contract.md)。
历史内燃机或双实例验收仅用于定位复用路径，不能作为本次项目的运行证据。
