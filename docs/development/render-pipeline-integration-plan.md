# 渲染框架整合与场景运行 · 分阶段实施计划

日期：2026-09-15。状态：**用户已于2026-09-15批准实施；按下列步骤推进。实际完成与验证见[施工记录](render-pipeline-integration-progress.md)。**
源码基线：`efae72c`，`worktrees/1c59/Cell`。问题详情见[源码审计](render-pipeline-audit-2026-09-15.md)。
本计划把[现有三维渲染提案](../architecture/three-d-rendering-system.md)收敛成可逐步提交的工作，
不重启已退役的 Playground，也不另建一套预览渲染体系。

## 1. 交付目标与先后顺序

先修可确认的问题，再统一资源与显示框架，随后交付 Scene 顶栏运行/暂停/终止与独占运行工作区。
每个编号步骤完成一个可验证目标、更新对应记录、形成一个可回退提交；未通过检查不进入下一依赖步骤。

首个完整产品验收包括：

1. Edit Fast 不请求无用的 PBR/环境/后处理资源；编辑中可切 Edit Preview 开启已支持的 PBR、灯光、环境、曝光和阴影。
2. 同设备多个场景/预览共享兼容的模型和纹理分配；设备总预算与每场景工作集预算同时生效。
3. 一个慢资源不再挡住所有已就绪物体；占位、可见几何、材质与高质量资源逐步到位。
4. 场景活动时顶部菜单后方出现运行/暂停/终止。运行覆盖顶栏以下整个工作区，底层编辑 UI/预览停止绘制。
5. 运行优先画质、自动播放动画和效果；暂停冻结逻辑与时变效果，相机仍可操作；终止恢复完整编辑上下文。
6. 整个 Run/Stop 过程不改变作者正文、dirty、Revision 或 Undo；已确认未保存的编辑会被本次运行使用。

首期采用已有 Forward 路径，不以 Forward+、Deferred、任意 Shader 插件、粒子编辑器或体积烟火作为前置。
Bloom 是紧接首个运行闭环的独立扩展；AO、TAA、SSR、GI 等按同一 Feature 合同后续接入。
“高画质”表示在能力和预算内启用明确支持的特性，不等于打开尚未实现的所有效果。

## 2. 先拆清楚的概念

以下是拟定合同名，尚不是已存在 API。不能由一个 `is_playing` 决定所有资源和画质。

| 概念 | 回答的问题 | 值/职责 |
| --- | --- | --- |
| ExecutionState | 逻辑是否推进 | Stopped / Running / Paused。属于运行会话，不属于 renderer |
| Runtime lifecycle | 运行实例是否准备好/退出 | Idle / Preparing / Active / Stopping / Failed。与资源加载进度、ExecutionState 分开 |
| ViewPurpose | 这个画面用来做什么 | SceneEdit / RunPreview / Player / ModelPreview / MaterialPreview / EffectPreview / Thumbnail |
| ShadingMode | 物体如何呈现 | 首期 FlatColor / UnlitTextured / SceneLit；Solid、全局 MatCap 覆盖与 Debug 是后续模式，不因定义枚举就开放 UI |
| LightingSource | 光来自哪里 | None / Scene / StudioLights；Studio 双灯、Studio IBL、环境背景分别配置，Studio 不是执行状态 |
| QualityProfile | 允许多少视觉成本 | Low / Balanced / High / Custom，约束分辨率、阴影、AA、贴图 mip、效果粒子/高斯成本等 |
| PerformancePolicy | 何时做多少工作 | 交互优先/画质优先、帧需求、上传与解码限额、可见优先、空闲任务和动态降档规则 |
| ViewPresentationState | 当前是否应参与工作 | Visible / Covered / Suspended / Closed；与焦点/活动标签分开 |
| ResourceReadiness | 每份派生资源是否可显示 | DescriptorReady / Queued / Decoding / Uploading / Ready / Failed / Evicted |

工作术语：`SceneLit` 对应场景光照呈现；语音中的 “Mannequin” 暂将 MatCap 列为候选工作名，最终以功能为准。
“IO” 不静默认定为某个效果：I/O 流式资源在本次框架内处理，AO 作为后续后处理 Feature 独立列出。

### 2.1 显示预设是组合，不是状态机

| 预设 | 组合与默认行为 |
| --- | --- |
| Edit Fast | 首期固定 FlatColor（材质因子与顶点色，必要 alpha 例外）；关闭场景光照、阴影、IBL、后处理；保留选择/网格/Gizmo；交互优先。不会因为此预设而启动或停止逻辑 |
| Edit Preview | SceneLit；选 Scene 或 StudioLights 光源；PBR/环境/曝光，支持后启用阴影；编辑工具仍可用。不会自动运行场景 |
| Runtime Quality | SceneLit + High + 画质优先；使用场景灯光/相机，缺失时按可见的预览回退策略处理；默认关闭编辑器网格/选择叠层 |
| Asset Studio | 资源预览用途 + SceneLit + StudioLights（IBL 独立开关）；材质替换时模型只需几何，加载当前待预览材质 |

运行后仍可临时选择低成本显示；暂停也可选高质量显示。动画自动播放由 Start 的执行选项决定，
不是 Runtime Quality 这个显示预设的副作用。

FlatColor 使用明确的颜色因子；Solid 使用中性形体着色；MatCap 是视空间捕获材质，不再重复叠场景灯光。
R01 仅修已有 Material MatCap，不代表新增全局 MatCap 覆盖；Solid/全局 MatCap/Debug 单独后续实现。
AlphaMask 的必要透明信息不能因 Fast 而丢失：可需要 base/alpha payload 来保持轮廓与拾取；
不能简单承诺所有快速模式对所有材质都读取零纹理。

### 2.2 一次解析得到实际请求

```text
ViewPurpose + DisplayPreset + 用户覆盖 + DeviceCaps + 当前预算
    -> ResolvedRenderPlan
       {实际着色/光源/特性、资源需求、画质限额、降级原因、图签名}

ExecutionSession -> 帧时间/姿态/效果快照
ResolvedRenderPlan + 可用资源 + 相机 -> RenderGraph -> 显示图像
```

同一 `ResolvedRenderPlan` 驱动 I/O、decode、upload 和 pass。禁止 shader 关了某功能，读取器仍用另一份默认全量需求。
初期用固定管线适配器产出清单；Graph 接入后由已启用 Feature 的声明合并出清单，避免两份规则长期漂移。
调试界面显示请求值、实际值、禁用/降档原因。

## 3. 所有权与资源预算

### 3.1 在现有模块内收敛

| 所有者 | 负责 | 不得承担 |
| --- | --- | --- |
| cell_3d | GPU 无关的显示需求 DTO、版本化场景/资源语义、运行时钟/Animator/Effect 运行数据与冻结投影 | wgpu、UI、文件读取、项目发布 |
| scene_editor | 经 ProjectSession 授权读取完整作者/资源描述，构造需求与渐进就绪投影 | 直接读项目 objects、持有 GPU、另建作者事实 |
| Project / TaskHost | 授权、版本、任务编排、读优先级与正式 Command | 依赖具体渲染器或按编辑器分叉作品规则 |
| Storage | 虚拟路径、字节读取与底层协作取消 | 资源/渲染策略、授权语义、作品 Command/事务 |
| render | DeviceRenderResources、所有可计量 GPU 分配的准入入口、管线/资源池、RenderGraph、Feature 实现、设备能力与统计 | 作品编辑、逻辑自走时钟、项目 I/O |
| EUI / eui_components | 通用独占工作区展示、顶栏插槽、隐藏子树输入/布局/绘制规则 | Scene 运行语义、PBR 或项目状态 |
| app / Host | 组合会话、语义 Run 意图、任务/帧调度、可见视图集合、surface 提交 | 复制第三套资源缓存或模拟内核 |

先不新增 Cell crate。CPU 缓存放在当前授权读取/资源服务边界，GPU 服务由共享 RenderContext/设备域持有；
跨 crate 新边必须更新依赖理由与检查。现有 `SceneRenderSource`、ResourceVersion、PrimitiveKey、
TimeSample、ProjectTaskHost、OperationContext 和外部图像合成入口继续复用。

### 3.2 三层资源，双层消费预算

- **Host CPU 共享层**：已验证原始块、解码几何/mip；single-flight 合并相同不可变请求，CPU 原始、decoded、scratch 分账。
- **设备共享层**：不可变 geometry/texture、sampler、pipeline、studio；实际分配准入、设备 generation、LRU、提交完成后回收。
- **Scene/Asset 消费租约**：每个场景、资源预览或缩略图拥有需求集合与工作集限额；没有 Scene 的预览使用自己的消费方 ID。
- **View 私有层**：HDR/depth/显示 target、历史、相机常量、实例状态、透明/Gaussian 排序；同时登记到所属 Scene/Asset 工作集和设备总账。

同一兼容资源被两个场景使用，在设备物理分配账中只计一次；两个场景各自的逻辑工作集都计入该资源的完整成本，
不按引用者数量分摊。
场景工作集 = 场景内去重的共享静态表示 + 所属全部 view targets/history + 私有 skin/instance/FX/Gaussian 等动态工作集
+ 该场景准备中的 reservation。场景开多个视图不能绕过总限额；旧新替换和共享准备也分别登记逻辑责任与实际物理峰值。
关闭一个场景只退它的租约，不能释放另一个场景或在途帧仍在使用的数据。

设备总账至少覆盖 geometry、texture、skin/instance、pipeline 辅助分配、view targets、FX/Gaussian、
临时 render target、上传 staging、在途退休资源与待提交 reservation。CPU 与 GPU 字节不能混成一个数。
引擎可计量分配执行硬准入；驱动内部缓存/隐藏分配只能留安全余量与注明估计，不能假称测得显卡全部物理驻留。Pipeline/Sampler 驱动对象另记数量、签名和估算成本，其可见辅助 buffer/texture 才按精确字节计。

```text
授权资源键：项目/授权域 + 精确资产版本 + sub-id/role + 已验证内容摘要
物理表示键：device generation + 内容/派生摘要 + cook/layout/format/用途
视图状态键：view/instance generation + 相机/尺寸 + 时间/历史代次
```

颜色贴图与数据贴图、不同 vertex layout/采样表示不强行共用不兼容的 GPU 对象。
跨项目内容去重只有在各自完成授权和摘要校验后才允许；cache hit 不授予权限。

准入流程为 reserve → 准备/上传 → publish lease，失败 rollback。超限先淘汰未引用缓存，再降低可选 mip/效果成本，
仍不足则延迟任务或保留旧帧并显示原因；不得无提示逐帧重试形成抖动。GPU 提交完成前不能释放或重用被引用内存。
设备丢失使旧 generation 全部失效，由 CPU 资源重新准备。

### 3.3 分配接入清单

R09 先证明账本/租约组件正确，不等于整应用已受预算控制。实际接入按以下步骤完成：

| 分配类别 | 接入步骤 | 消费责任 |
| --- | --- | --- |
| 静态 Mesh/Texture 与材质数据 | R10a | Scene/Asset 租约 + 设备去重物理账 |
| FX 代理/贴图、Gaussian 不可变源数据 | R10b | 同上；保留各自格式/颜色含义 |
| Pipeline/Sampler/Studio 及辅助资源 | R11 | 设备共享服务；可归属工作集、对象数与可计量字节分开 |
| EUI GPU atlas/vertex/index/vector/raster、ExternalImage | R11b | 工作台/UI 或消费视图；同一 target 不在 registry 与 view 重复物理收费 |
| skin/instance、FX/Gaussian 动态数据、upload/staging/readback | R13 | 来源场景/视图与在途帧；R02 的局部skin限额迁入总账 |
| view HDR/depth/显示/选择目标、Graph临时目标/历史 | R16a/R16b | 所属场景/视图 + 设备瞬时峰值 |
| 新阴影/Bloom分配 | R18/R23 | Feature声明，经同一准入与帧生命周期 |

R22 审计所有正式 GPU 分配入口：已计量纳管，或明确列出驱动内部不可计量项与余量；
不允许以“稍后再接”宣称设备总预算完成。新 Feature 不得直接绕过 allocator。

## 4. 渐进加载与帧调度

完整结构/身份和部分视觉可用性分开：

1. 经授权冻结完整作者正文与 descriptor/reference 基线；先显示层级、Transform、Bounds 和明确占位。
2. 可见几何优先，按 primitive 准备最小绘制单元；未就绪几何保持可识别 bounds 占位。
3. 可见基础颜色/透明轮廓、低 mip 到位后绘制；PBR 贴图、环境、高 mip 继续升级，不阻塞已 Ready 的物体。
4. 远处/不可见资源与缩略图低优先；镜头/显示策略变化重新排序需求，并撤销无引用的只读任务。
5. 一项 payload 坏或超预算仅标记该项 Failed；非法根结构、失效权限等结构性错误仍拒绝该快照。

未解码 payload 只能标为待验证，使用前仍核对完整版本、摘要、stream、UV 与尺寸预算。
缺 alpha-mask 数据时显示占位/明确降级，不以不透明实体制造错误遮挡；缺蒙皮数据不把错误姿态当最终结果。
每批就绪事件带 session/project/scene、作者基线、request generation、policy generation；迟到批次不得落到新文档。

CPU 解码移出 UI/GPU callback；GPU 上传受每帧字节和 CPU 时间两种限额控制。
单个 buffer/texture 大于单帧额度时，先按预算准入完整目标，再分字节区段/行块跨帧传输；最小绘制单元全部到位前保持 NotReady。
这不要求细切 mesh 拓扑。不可拆的 GPU 操作设最大准入尺寸及明确拒绝/降级，不能无限排队或偷偷突破硬限额。首帧指标区分首次占位、首个真实物体、
完整请求质量到位。先做按 primitive/mip 的渐进，不承诺未加工的巨型单 primitive 可以任意细切；更细分块属于工具链后续。

运行时需要的结构与逻辑初始化是一个小而明确的前置集，视觉 payload 可继续流入。
晚到的确定性动画/效果按当前运行时间采样，不从零重新播放；不在本阶段为未来有状态物理/脚本承诺任意跳时初始化。
暂停时可继续资源准备；就绪、相机移动、resize、显式显示设置可以触发重绘，但不推进模拟时间。

## 5. 最小可执行 Render Graph

首版 Graph 表达已有 pass，先保证画面等价，再添加功能；不是仅把固定调用列表换一个名称。

必须具备：有类型/代次的资源句柄；producer/consumer 与读写版本；格式、sample count、usage、尺寸与初始化校验；
环和冲突写入诊断；拓扑执行；从显示/readback/显式副作用反向剔除无用 pass；临时资源生命周期和兼容纹理池复用。
外部 surface、持久资源与 history 显式导入，不归临时池随意销毁。

```mermaid
flowchart LR
    S[冻结运行或编辑快照] --> P[可见性与准备]
    R[需求和已就绪资源] --> P
    P --> H[可选阴影]
    P --> O[HDR Opaque / Mask]
    H --> O
    O --> T[透明 Mesh 与已支持 FX/Gaussian]
    T --> F[可选后处理]
    F --> D[曝光与显示变换]
    D --> E[按用途选择编辑叠层]
    E --> U[EUI 顶栏 / 工作区合成]
```

图为功能关系，不强制每个节点分配一个 attachment。环境/网格、选择遮罩等由相应用途模板声明。
Gaussian 保留专用 Feature 和既有颜色域；共享不可变数据、独立相机/排序/动态缓冲。
当前透明 Mesh 与 FX/Gaussian 的跨类别排序限制继续显式报告，首批整合不宣称已解决 OIT。

wgpu 管底层同步，Cell 管逻辑依赖；首版不实现跨平台 heap alias、手工 barrier 或多硬件队列。
图按结构、能力、尺寸/格式、质量变更缓存；普通时间/相机参数不反复编译图和 shader。
Feature 先采用编译期注册的可信实现、有类型参数、需求声明和明确插入点；暂不开放任意项目 WGSL/Rust。

## 6. 场景运行工具栏与覆盖层

### 6.1 可见行为

- 活动编辑文档为 Scene 时，顶栏菜单后出现“运行 / 暂停 / 终止”，使用现有 TitleBar 插槽。
- 运行后保留顶部这一行，顶栏下至窗口底部由独立运行 viewport 覆盖，包括 Activity Bar、两侧栏、分屏、Project 和状态区。
  此处是应用内工作区覆盖层，不是新增操作系统窗口，也不是当前会隐藏标题栏的 panel_maximized。
- Stopped：运行可用；暂停/终止禁用。Preparing：显示准备状态，终止始终可用。
- Running：运行禁用，暂停/终止可用。Paused：运行表示继续；终止可用。终止退出覆盖层。
- 运行目标固定为启动时的 Scene；被盖住的标签/编辑控件不接收鼠标、快捷键、拖放或辅助技术焦点。

### 6.2 运行会话与作品隔离

`SceneExecutionSession` 持有 run_id、完整来源身份、已确认作者基线、独立运行实例、逻辑时钟与观察相机。
Start 先处理当前交互边界：未确认 Draft 取消；已发出的 Project Command 等确定回执后再冻结快照。
已确认未保存作者状态进入本次运行，不强迫保存，也不新建写 Session、Undo 或每帧作品 Command。

GUI、快捷键、Control/CLI 共用 `Start / Pause / Resume / Stop` 语义入口；服务接受设备无关参数，不能要求模拟点击。
它们是会话控制，不产生作者 Transaction；若未来提供“把运行结果应用回作品”，必须另做显式 Project Command。

首批 Runtime 支持激活实体的 Animator + Effect 和现有相位映射，不冒充脚本/物理/音频内核。
用户要求的自动播放作为 RunPreview 的 `PreviewAutoPlay` 默认选项：启动有效 Animator 各自的片段/速度与对应 Effect。片段选择按显式 Run 选择优先，否则按 `Animator.clips` 作者顺序取首个有效片段，
不用 Catalog/HashMap 遍历顺序，多个 Animator 独立选择，不把一个模型的全部片段同时播放；
不写回作者 autoplay。对只有模型关联动画、未挂 Animator 的来源，RunPreview 可按已验证的唯一模型/片段关联生成临时播放器；
歧义时提示选择，不新增作者组件或猜测同名动画。Player 不自动补组件。Player 策略默认遵守作者 autoplay；两种行为有明确差别。
非空 controller 或要求执行的未知组件没有实现时必须给出诊断/拒绝必需运行项，不能静默声称已执行。

RunPreview 优先使用唯一有效 Scene Camera；无相机时复制当前编辑视角，再失败才 Fit 场景。
多个相机时使用明确选择/稳定默认并显示来源；运行观察相机完全独立，暂停时也可 Orbit/Pan/Zoom。
暂停冻结模拟、动画、FX、程序 UV 和时变曝光；相机变化仍更新渲染、透明/高斯排序及必要的阴影。
将来时域效果在 camera cut/resize/策略变化时重置，不以模拟 tick 代替每 view 历史。

Stop 销毁派生运行状态、取消运行专属只读请求并释放租约，恢复原编辑相机、选择、分屏、面板、滚动和焦点。
共享资源留在有预算缓存中复用。切项目/关闭来源、权限撤销、准备时基线变化或不可恢复设备错误均走同一清理路径。
首批不做运行中作品热更新；来源 Scene 作者版本或冻结的确切依赖改变时明确停止/重新准备，避免混合新旧运行基线。
无关资产导致全局 ProjectRevision 增长不应终止 Run：重新授权并比较来源/依赖身份，只有确认未变才能续用原快照及更新查询租约，
不能以此放宽本次资源批次的身份检查或偷偷换入新作品数据。

### 6.3 隐藏底层意味着停止工作

Workbench/EUI 提供通用独占 body：保留原子树实例，但不 layout/paint/input，也不暴露其辅助技术节点。
App 的 VisibleViewSet/FrameDemand 同步挂起底层预览采样、相机惯性、GPU encode、无用 upload 及新缩略图任务。
顶栏、运行视图、必要窗口事件与 Project/异步命令回执继续处理；不能为了省渲染而吞掉已成功的作品写回执。

Run 覆盖时的验收计数是“底层工作区 UI paint = 0、预览 encode = 0、新缩略图 GPU 任务 = 0”，
不是仅截一张看不见底层的截图。暂停且无输入/加载变化时按需重绘，移动相机不重新采样冻结的 pose/FX。

## 7. 实施步骤与提交边界

下表是评审后的执行顺序；每行对应一个目标提交。名称为拟定提交主题，验收记录随同提交。
变更超出一行目标时先拆步骤，不把多阶段塞进一个不可回退提交。

### M1：先修问题，保留现有画面与入口

| 步骤 / 提交主题 | 小目标与主要落点 | 完成门槛 |
| --- | --- | --- |
| R00 `test(render): establish loading and multi-view baselines` | 固定内燃机、共享模型、多 pose、慢资源场景；补 read/decode/upload/prepare 与 allocation 计数入口 | 保存机器/像素/版本与冷热基线，CPU/GPU 口径分开；不声称此步已优化 |
| R01 `fix(render): correct matcap view-space sampling` | 修 A07，WGSL 与非均匀 MatCap 回归 | 无 UV 几何可正常使用 MatCap，相机绕转符合视空间，贴图不被二次相乘 |
| R02 `fix(render): account and reuse skin palettes` | 修 A03，独立 pose 缓冲准入、统计、复用 | 重绘不新增相同 pose 分配；不同实例 pose 独立；超限不丢旧帧 |
| R03 `fix(picking): bound and prune geometry cache` | 修 A04，当前资源集淘汰和总预算 | 模型换版本/Undo/Redo 后拾取正确，旧版本缓存不无界增加 |
| R04 `fix(preview): skip unchanged scene evaluation` | 修 A05，时间/资源/clip/Draft 评价 key | 暂停 Orbit 10秒 pose/FX 求值计数不增长；相机显示与排序仍正确 |
| R05 `fix(preview): cancel obsolete resource reads` | 修 A09，现有 token/priority 接线 | 快速切页/项目后旧只读工作退出，新活动请求优先；写 Command 回执不丢 |

### M2：统一显示需求和资源管理

| 步骤 / 提交主题 | 小目标与主要落点 | 完成门槛 |
| --- | --- | --- |
| R06 `refactor(render): resolve orthogonal view policies` | GPU 无关 DTO + render 解析器；兼容现有 BaseColor/Scene/MaterialPreview，定义两个编辑预设 | 编辑 Lit 不运行、运行 Fast 不停止、暂停 High 不推进时钟的矩阵通过；实际/降级设置可查询 |
| R06b `feat(render): implement flat-color display override` | 实现首期 Edit Fast 对应 shader/材质显示覆盖，不改作者 Material；保留 alpha 轮廓规则 | 纯色模式真正不采无关贴图；模式未实现不能只在enum/UI中出现；原基础色显示仍可选 |
| R07 `perf(resources): load only demanded visual payloads` | Scene/Asset 读取需求贯穿 I/O→decode→GPU，修 A01/A11 | Edit Fast 的无用 MR/normal/AO/emissive/IBL read 与 upload 为0；切 Preview 能补齐；alpha-mask/权限/固定版本回归通过 |
| R08 `perf(resources): share immutable cpu payloads` | 原始块/解码几何/mip single-flight 与 CPU 总预算 | 同版本多视图一次解码，授权仍逐消费方校验；最后引用释放与坏块重试正确 |
| R09 `feat(render): add device resource ledger and leases` | 设备总账、消费方工作集、reserve/rollback、在途退休与 device generation | 账本单测覆盖同时准备/旧新替换/失败/超限；关闭租约不伤其他消费者。此步不宣称全部分配已纳管 |
| R10a `perf(render): share device geometry and textures` | 将 Scene/Model/Material 静态 GPU 数据迁入 R09 | 两 Scene + 资源预览同兼容表示只上传一次；版本/格式不同不串用；遵守每场景预算 |
| R10b `perf(render): share effect and gaussian source resources` | FX/Gaussian 不可变数据接同设备服务，保留view动态状态 | FX与Mesh兼容贴图共享；双Gaussian视图不串相机/排序；源数据入总账 |
| R11 `perf(render): share lazy pipelines and studio resources` | 按签名缓存 pipeline/sampler/studio，视图动态数据独立 | 首次只建实际变体；重复视图不重建相同管线；相机/透明/Gaussian 状态仍按view隔离 |
| R11b `refactor(render): account ui and external allocations` | 将EUI GPU图集/几何/vector/raster与ExternalImage纳入同设备分配账，保持原绘制顺序 | UI+3D并存总账不漏/重计；预算失败不清空旧UI；不改变painter order |
| R12 `perf(thumbnails): use host device scheduling` | 将桌面/Web UI 缩略图 GPU 阶段接同设备低优先队列 | 不再偷偷创建第二设备；活动视图压力下延后缩略图，空闲后恢复 |
| R13 `feat(render): budget decode and frame uploads` | CPU后台准备、分段上传额度、可见优先和背压；动态/传输buffer接总账 | 大资源载入时输入仍可处理；上传计数不超设定额度，无前台饥饿与无限重试 |
| R14 `feat(preview): present progressively ready resources` | 完整 descriptor 与 readiness 分离，逐 primitive/mip 显示 | 注入一个慢/坏资源，其余物体先显示；旧批次不落新项目；加载不改变作者 Revision |

R06 是最低显示合同；R07 不等待大型 Graph。R09 先建立账和生命周期，R10a/R10b 等再逐类迁移实际分配，避免用“共池”掩盖预算缺口。

### M3：让现有管线成为可配置的 Graph

| 步骤 / 提交主题 | 小目标与主要落点 | 完成门槛 |
| --- | --- | --- |
| R15 `feat(render): compile validated render graphs` | typed资源、版本读写、拓扑、不可达剔除与生命周期计划 | 环/未初始化/格式冲突等稳定拒绝；图签名稳定；无GPU也可验证编译计划 |
| R16a `refactor(render): route mesh and display through graph` | 接已有Mesh/环境/显示链，view与临时targets接总账 | 旧入口像素/深度/色彩等价；无用pass剔除，目标生命周期受控 |
| R16b `refactor(render): route effects and overlays through graph` | 接FX/Gaussian/选择/Gizmo；迁完后移除固定执行旁路 | 多视图与混合颜色回归；关闭Feature无对应pass/分配；保留透明限制诊断 |
| R17 `feat(preview): expose fast and lit display presets` | Scene/资源预览共用显示设置 UI，复用PBR、Scene/Studio、曝光与环境 | 编辑中可切 Fast/Preview；显示设置不进入Undo；没有阴影实现前明确不可用，不画空开关 |
| R18 `feat(render): add budgeted directional shadows` | 首个真实阴影 Feature：单主方向光、有预算 shadow map/过滤、cast/receive；逐步升级cascade | 内燃机地面/物体间投影阴影可见、偏置可控；Fast无shadow pass；受限设备明确降级；其他灯种阴影不虚报支持 |

R18 为用户要求的首个运行高画质验收前置。Forward+、多灯种阴影不与这一提交捆绑。

### M4：场景运行闭环

| 步骤 / 提交主题 | 小目标与主要落点 | 完成门槛 |
| --- | --- | --- |
| R19 `feat(runtime): isolate scene execution sessions` | Run来源快照、独立run_id/时钟/Animator/Effect状态和设备无关控制入口 | 无窗口Start/Pause/Resume/Stop可验证；已确认未保存状态生效；未确认Draft排除；作者/history完全不变 |
| R20 `feat(workbench): suspend covered workspace content` | EUI通用独占body + app VisibleViewSet/FrameDemand 接线，修 A08 | 顶栏保留；底树layout/paint/input、预览encode、新thumbnail任务为0；必要回执照常消费；退出原布局恢复 |
| R21 `feat(editor): add scene run toolbar and overlay` | 活动Scene顶栏三个按钮、运行层、准备/错误/终止、独立相机；自动播放直接复用R19 | 运行占满顶栏以下区域，暂停仍可换视角，终止恢复编辑上下文；无动画场景也可运行 |
| R22 `test(editor): verify run modes and resource lifecycle` | 真实.cell + Native/Web完整交互与资源故障矩阵，清理残余重复路径 | 下节验收矩阵通过；正式GPU分配清单全部接总账；20次Run/Stop和多视图共享无累积增长，用户可通过工程播放验收 |

### 完成闭环后按同一框架扩展

| 步骤 | 独立目标 | 边界 |
| --- | --- | --- |
| R23 `feat(render): add configurable bloom feature` | HDR高亮提取、模糊、合成与成本配置 | 只作用场景HDR，不让EUI发光；用火花塞/燃烧参考验证强度与过曝，单独提交 |
| R24 管线配置资产 | 可共享、版本化 `cell.render_pipeline` 配置与正式Adapter | 先评审下节格式/迁移，再实现；不在R06偷偷写项目旁路文件 |
| 后续 Feature | AO、分块LOD、Forward+、TAA/SSR、复杂透明、体积/更高质量粒子、Prefab聚合预览 | 每项独立规格、预算、平台能力与场景验收；不是本次首期全部实施承诺 |

A12 的批次重建、完整实例上传与可见性优化以R00计数确定优先级；R11只承诺消除重复管线。
若主瓶颈仍在批次/实例准备，另立 R13b（脏区实例上传）和 R13c（可见性批次）各一个提交并补相同场景指标，
不把未定义的全面性能重构塞进R22收尾。

## 8. 配置持久化与迁移边界

R01–R22 保持当前 Scene/Prefab/Model/Effect 作者格式；显示预设先使用 Session 与现有用户视图偏好端口。
运行观察、设备自动降档、资源就绪和运行时状态不写进作品。
现有 BaseColor 兼容映射为 UnlitTextured 的基础色/透明语义；Scene 映射 SceneLit+Scene。
MaterialPreview 映射 SceneLit+原固定双方向灯，保留各视图原灯强、独立 IBL/background/exposure 值。
StudioLights 不默认开启 Studio IBL：当前 Model 显式启用工作室 IBL，Material/Thumbnail 并非如此，迁移不能改变它们的画面或额外加载环境。
只有显式选择新 Edit Fast 才改变该视图的显示策略，既有 MaterialAsset 不被自动重写。

R24 若获准，另冻结纯 DTO 的 pipeline profile v1，GPU 实现继续归 render。候选资产走正式 Adapter、资源引用、
Diff/Undo/保存/重开，优先采用独立 Custom 资产，不强迫所有 Scene 升级。
若需要新增 Scene→Pipeline 持久引用，必须先给出字段映射、schema/epoch迁移、缺省等价规则、旧项目只读策略和恢复测试，
再实施；不能让 scene_editor 依赖 render 的 wgpu 类型。当前提案中 render拥有配置序列化的表述也需在该步收敛为明确边界。

## 9. 验收矩阵与停止条件

| 验收项 | 必须观察的结果 |
| --- | --- |
| 请求→资源一致 | Fast不读取/解码/上传不需要的PBR/IBL；必要alpha不丢。Preview补齐后和原正确PBR画面对照 |
| 共享与双预算 | 同设备同兼容表示只分配/上传一次；每场景工作集、设备总账、CPU scratch各有明确数值；超限保留旧帧 |
| 多视图正确性 | 相同模型不同pose、相机、曝光、透明排序、Gaussian排序互不覆盖；关闭一个视图不破坏另一个 |
| 渐进首帧 | 慢纹理/坏模型不挡住其他Ready对象；首个真实物体早于最后一个资源；等待/失败/升级状态可辨 |
| 暂停 | 固定点火时刻，Orbit 10秒：逻辑时间、活塞/FX相位不变，相机能动，不变pose不重复求值 |
| 覆盖与恢复 | 两个分屏、材质页、Project面板被盖时底层工作计数为0；Stop后原编辑相机、选择、布局、滚动与焦点恢复 |
| 作者边界 | GUI与无窗口控制等价；已确认未保存值进入Run；Draft取消；20次Run/Stop的Revision/Undo/dirty不变 |
| 故障 | 启动时停止、切项目、迟到资源、权限撤销、超预算、设备丢失与resize均不残留不可退出覆盖层 |
| 画质 | PBR/环境/曝光/方向光阴影真实可见；没有实现的效果明确标注；UI不受场景tone map影响 |
| 性能 | 同机同像素同资源测冷/热加载、CPU P50/P95、GPU可用计时、resident/peak/upload；不能只给draw call减少或缓存命中 |

每个涉及Rust的提交运行fmt、受影响包测试；共享改动加wasm检查，跨crate加边界检查及调用方测试。
GPU改动必须实际执行对应像素回归，确认测试数量不为0；界面阶段必须运行真实应用。
构建前使用锁定工具链/依赖并检查LFS；验证入口沿用[验证矩阵](validation-matrix.md)。
不在纯计划阶段跑全仓构建制造“已实现”印象。

功能计数门槛为硬验收；毫秒/内存默认值在R00建立基线后冻结。交互目标可设60fps/16.7ms，
但它是明确测试场景下的目标，不是对任意硬件和模型的承诺。若收益未达到基线目标或预算/视觉回归失败，停止该步合入，
报告具体阻塞，不带着失败继续堆高级效果。

## 10. 参考与当前计划的取舍

借鉴 URP 的声明资源与执行分开、按依赖裁剪及复用临时资源，以及配置档与 Renderer Feature 的职责拆分。
依据为 [Unity Render Graph 说明](https://docs.unity3d.com/6000.0/Documentation/Manual/urp/render-graph-introduction.html)、
[URP Asset 配置参考](https://docs.unity3d.com/6000.0/Documentation/Manual/urp/universalrp-asset.html) 和
[Scriptable Render Pass 说明](https://docs.unity3d.com/6000.0/Documentation/Manual/urp/renderer-features/intro-to-scriptable-render-passes.html)。
这里是对 Cell 当前源码的适配设计，不是承诺实现完整 URP 或把 Unity API 原样搬进 wgpu。

评审首先确定：以上M1→M4顺序、首批Runtime只运行已支持的Animator/Effect及确定关联动画的临时播放器、独占工作区而非OS窗口、
显示预设与执行独立、R24格式资产后置。通过后从R00开始，一步一验证、一目标一提交。
