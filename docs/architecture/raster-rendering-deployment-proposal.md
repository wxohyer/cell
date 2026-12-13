# Cell 2D / 3D 光栅渲染与发布架构提案

状态：**待评审，仅设计**。审查基线：`wxohyer/cell@37bd97a77398a089ae5b0e98dfecfe768713f40e`。不改变现有代码、依赖、工程格式、功能默认值或发布兼容性。

## 1. 结论：统一一帧怎样成立，不统一所有画法

目前不是没有基础架构：已有 [Render 层与帧调度](../../render/README.md)、[设备资源域](../../render/docs/device-resources.md)、[显示计划](../../render/docs/view-policies.md)、[UI 离屏表面](ui-render-surfaces.md)，Native 和 Web Player 也已有共用壳。现在缺的是一份跨 2D、3D 和宿主的**帧交付契约**：谁提出呈现、哪些输入必须是同一代、哪些资源可复用、什么时候能发布可交互画面、遇到预算/设备错误时保留什么。建议在已有机制上补这个接缝，不再造第二套 renderer、平台 Host 或发行编译器。

| 层 | 保留所有权 | 本提案统一的东西 |
| --- | --- | --- |
| 作者与运行 | ProjectSession 管作者真相；RunSession / Player 管业务时钟、会话和事件 | Renderer 只读投影，不从设备回执写作品、创建历史或改变运行状态 |
| 二维与三维 | EUI 管布局/焦点；graphics 管 UI 网格；cell_3d 管场景资源及投影；各 raster renderer 管自己的绘制 | 冻结每个可见生产者的输入、输出和消费顺序；不共用一个场景图或一个脏标记 |
| 设备与提交 | render 管目标、GPU 对象、帧 pin 和真实完成；Host 管窗口、页面和可见性 | 同设备共享资源域和帧预算；不同设备不共享 GPU 对象；统一呈现回执，而非强制整帧唯一 encoder |
| 发布 | Publish 从 Saved 冻结；Player 验证并播放；平台壳管传输和窗口 | 发布要求、启动实际能力、每帧实际效果三份事实，各有报告，不用一项代替另一项 |

```text
项目 Accepted / 测试草稿       已保存入口 → Publish → .cellapp → Player 只读运行
           │                                            │
           └────── 宿主选定来源、时钟和视图用途 ────────┘
                               │
                      冻结此帧候选的输入
                   ┌───────────┴───────────┐
             EUI / 2D 光栅           Scene / 3D 光栅
             网格与离屏 UI      ←── 需要时先消费 UI 纹理
                   └───── 目标、深度、色彩契约 ─────┘
                              合成 → 提交 → 呈现
                                         │
                   命中只认已呈现快照；GPU pin 只认真实完成
```

## 2. 现状与证据

两个 GPT‑6.3 Astra Ultra 审查分别追 2D/EUI 与 3D/发布。下面的证据是固定提交的静态代码，不是运行故障报告。

| 事实与证据 | 风险或设计收口 |
| --- | --- |
| **2D 缓存已成层。** [RetainerPanel](../../eui/src/widgets/retainer.rs) 是 CPU 网格保留，不是 GPU 离屏；[Scene composition](../../eui/src/widgets/scene/composition.rs) 分离 base/final mesh、overlay、surface 与命中；[GPU surface cache](../../render/src/ui/surface_cache.rs) 已有 staged/ready、同 encoder 依赖顺序及弃帧恢复（约 161–212、282–345、613–628 行）。[Render 文档](../../render/README.md) 还区分整层静态片段、动态图像和空间 UI。 | 缓存多不等于重复，应统一失效原因和结果回执，而不是把 CPU 网格、离屏纹理和命中数据合成同一个 key。只有计数证明同一工作重复，才删具体路径。 |
| **世界 UI 的必需性未贯穿准入。** [Surface graph](../../eui_winit/src/surface_graph.rs) 25–64 行先按到达顺序截取 128 个 plan，再在截取结果内优先级排序；[Surface cache](../../render/src/ui/surface_cache.rs) 默认只有 16 个 resident 槽、单表面 8 Mi 像素、单帧 10 Mi 像素（37–43、505–526 行）。[世界 UI 消费](../../player/src/scene/execution_view.rs) 828–869 行无精确纹理时不建立该绘制和命中。 | 在既有上限内，把正式导出及其生产者作为整体准入；区分必要、可选、永久过限与暂时延期。回收可选旧目标也要遵守在途 pin。128 是计划上限，不是 128 个同时可用的纹理承诺。 |
| **普通帧和截图录制并非同一路径。** [Host render loop](../../eui_winit/src/host_state/render_loop.rs) 常规帧在 433–554 行组织 UI 表面与 after-surfaces pass，Native 自动截图的离屏帧在 979–1082 行另行编码。Editor 的 [Host Application](../../app/cell_editor/src/ui/host_application.rs) 将 Run 场景接在 after-surfaces（约 577–590 行）。 | 离屏截图不能单独证明真实窗口中的空间 UI 或 3D。建议截图明确「读取最后呈现」与「新鲜离屏帧」；后者复用同一冻结计划，只替换输出端，不能发布窗口命中。 |
| **Scene 成功编码不等于成功呈现。** [execution_view](../../player/src/scene/execution_view.rs) 735–753 行复用同键目标，958–977 行在 encode 成功后写 rendered，world-key 路径另有 awaiting present；[Host](../../eui_winit/src/host_state/render_loop.rs) 725–738 行 tracked submit 仍会拒绝，Web 还可能晚取交换纹理失败。 | 对无世界 UI 的同键重试，静态上存在复用未提交画面的风险；对 Web 则可能出现只有离屏提交、未呈现的合法结果。不能压为一个 bool；候选缓存可以随有效提交推进，窗口命中只能随实际呈现提交。先注入一次 submit/acquire 拒绝，验证不误报 Ready。 |
| **Editor Run 首帧闸门回执早于窗口。** [runtime_advance](../../app/cell_editor/src/ui/application_run/runtime_advance.rs) 779–824 行在 encode 返回成功时即调用 `effects_presented` 并清等待；[Host Application](../../app/cell_editor/src/ui/host_application.rs) 577–588 行另外已有真正的窗口呈现回调。[RuntimeSceneHost](../../player/src/runtime_scene_host/scene_lifecycle.rs) 默认 gate=false，回执已有 owner/run/epoch 检查。 | 只迁启用闸门的路径，让闸门再比对帧回执和有效候选来源。离屏截图、提交拒绝或已停 Run 的迟到回执不能放行；这不是所有 Player 都有的故障。 |
| **3DGS 的分帧就绪边界未被同样消费。** [streamed Gaussian](../../render/src/gaussian/streamed.rs) 779–786、816–852 行允许返回无结果或旧相机候选，要求伴随几何使用返回的相机；[execution_view](../../player/src/scene/execution_view.rs) 413–440、735–808、892–977 行缺少同等的 Gaussian 完整性/相机配对门槛。 | 静态风险是缺一层但标成完整，或 3DGS 与深度遮挡画面使用不同相机。不据此归因所有画质问题。先保留前一完整帧、显式 partial/deferred，之后再讨论是否允许内容逐层晚到。 |
| **3D 已有局部 ViewGraph。** [view_graph](../../render/src/three_d/view_graph.rs) 142–221、248–367 行维护线性 HDR、深度快照、透射、透明、Linear/DepthOverlay 和显示阶段；[场景运行视图](../../player/src/scene/execution_view.rs) 837–936 行还组合模型 UI 纹理、空间 UI、高斯和特效。 | 保留已有 graph；在 Host 帧层暴露 graph 外部输入与输出，再让排序和目标复用基于真实依赖。未登记为局部图里的边，不等于底层资源读写非法；不能凭阶段名字合并真实 pass。 |
| **有些 UI 的 draw 计数还不是实际整帧。** [frame_and_passes](../../render/src/ui/mesh_renderer/frame_and_passes.rs) 16–42 行按 mesh range 估算，但 retained 命中会按静态片段 blit 加 live external draw（482–532 行）。每个全屏 RGBA8 段在 3840×2160 约 31.6 MiB，仅基础像素。 | 不把逻辑 draw 数、静态纹理复用或记账字节当成 GPU 时延/驻留。对本机测试分开收集 direct、bake、blit、live、post 的实际 pass 和 CPU capture，才决定默认开否。 |
| **能力解析和发布参数不能代替实际设备。** [运行视图](../../player/src/scene/execution_view.rs) 983–999 行用 RuntimeQuality / RunPreview 和默认 caps/budget 解析；[Publish](../../publish/src/build.rs) 812–837 行 v1 startup 为全部资源记录，target profile 的两组字段为空，但 runtime contract 仍另行声明 required capabilities。 | 不称为「没有兼容性检查」。真正缺少的是清晰对应 `Saved 内容要求 ↔ 运行 Host 语义能力 ↔ 真实 GPU/目标能力 ↔ 本帧实际模式` 的回执。显式动态集合也不意味着 Web 已按需流式加载。 |


## 3. 目标帧协议

建议先定义为**文档约束和 trace 事件**，以下名字不是现有 API，也不是要求立即引入的 Rust 类型。

1. **请求**：宿主声明 `view`、用途、目标尺寸/DPI、可见性、请求效果、脏原因、业务来源与时间。现有 scheduler 定节奏；不会因为已发重绘请求就假定动画已推进。资源完成、焦点、用户输入和可见变化分别触发；遮挡时不逃避在途队列回收。
2. **解析**：用现有 `ResolvedRenderPlan`，输入当前设备实际探测及帧目标预算，产出 actual/demand/reasons。区分作品必需能力（不满足则明确拒绝或保持旧会话）与可降级画质（实际效果与理由可观测）。不以换 RenderPlan 写回材质或推进 VM。
3. **准备**：以 `DeviceEpoch + View/TargetGeneration + SourceRevision/RunId + SampleId` 标记候选；按生产者记录 dirty 和资源身份。UI layout、paint、atlas、target 分开失效；3D 几何/材质、camera、动画/FX 与目标充分独立。静态纹理可以跨帧复用，前提是其边界、版本和设备代次仍兼容。预算拒绝不改上一份可交互画面；新设备代次不能复用旧 GPU 纹理。
4. **编码**：短期用声明式顺序表和类型化目标，不上任意 Render Graph。至少声明生产者、目标读写、分辨率/样本数/色彩域、是否需要可采样深度、生命周期及依赖。保留屏幕 painter order；场景一般满足『世界 UI 离屏生产 → 不透明/深度 → 依赖不透明颜色的采样、透明及 FX → Resolve/线性到显示转换 → 屏幕 UI』。这只是依赖约束，不是全路径固定的一份 pass 列表；例如某种 FX 应插入在哪一段，由已存在的遮挡与混合语义和实际 pass 决定。
5. **交付**：同一目标代的显示纹理/快照和映射随呈现成功原子对外可见，失败不把新相机/UV 同旧图混用。已安装的资源、已接受的逻辑状态、已编码、已提交、已呈现和 GPU 完成都是不同阶段。按现有 `FramePins` 按 encoder 登记保活，靠真实回执退休。Surface lost/resize 只重建受影响目标；终端 DeviceLost 令设备代次失效并清理跨代缓存，重建从可重放 CPU 资源开始。没有候选可以安全显示时要显式缺帧，不捏造 Ready。
6. **观测**：在同一 trace 报 `frame/requested→prepared→submitted→presented`、接受的运行时间/动画采样 ID、CPU capture、实际离屏重画、实际 upload bytes、各 pass 编码时间、设备预算推迟/降级原因；GPU timestamp 仅在适配器支持时选报。分开 Ready、第一可交互帧、第一完整画质帧。CPU 耗时、GPU 时间、present 间隔和显存账不是同一指标。

**回执最小形状。** host 为一次窗口呈现生成单调 `frame_id`，离屏捕获拥有不同目标类别。每个参与者输出 `Pending(reason)`、`Reuse(last_compatible_stamp)` 或 `Encoded(stamp)`；stamp 带 view、设备代、目标代、来源、逻辑样本和命中代。编码过程允许同 encoder 内子结果被父 pass 读取，但不能抢先替换已发布回执。Submit 成功提交产物；Present 成功才把本次真正使用的 stamp、对应命中和必要的 Editor 首帧解锁交给运行宿主；没有 window present 的帧可以产出纹理或截图，但不会抢窗口命中。GPU work done 只负责在途退租。停止掉的 Run、已失效设备代和旧目标代的迟到回执只丢弃，不更新新状态。必要的回执去重以对应 run/view/sample/ticket 为键。

### 失效不是全局广播

| 变化 | 必须失效 | 默认不必失效 |
| --- | --- | --- |
| 仅相机移动 | 场景投影、可见性、拾取与 3D 合成 | 不依赖相机的 EUI 布局、世界 UI 内容、纹理上传 |
| 仅 Opaque 材质参数改变 | 受影响的场景材质/视图 | 无关 UI、几何、持久作品外的修订 |
| UI 文本/局部状态变化 | 对应 layout/paint 及消费其结果的目标；图集依赖变更时按消费版本更新 | 无关视图、无关 UI 子树；输入/事件不能由缓存代替 |
| DPI/尺寸/视口改变 | 对应目标和坐标映射；必要时重新布局 | 兼容的不可变 GPU 资源；其余窗口 |
| 预算暂不可用 | 候补及重试理由；按既有宿主策略退让 | 仍兼容的已呈现帧、作者和 VM 权威 |
| DeviceLost 或 Run 停止 | 分别废弃设备代或运行代；隔离迟到回执 | 不因设备变化改作品版本；不重播已消费事件 |


## 4. 部署：一份玩法与帧语义，三种入口

| 入口 | 内容来源与装载 | GPU / 画面 | 宿主负责 |
| --- | --- | --- | --- |
| Desktop Editor / 预览 | 作者读取与 Run 冻结走现有 ProjectSession/命令、对应预览策略；不靠伪造 Saved 来验功能 | 编辑器 UI/工具层 + 视口；预览机以同份光栅帧协议观察，不把编辑专用覆盖写入发布 | 工作台、Draft、Editor 选择与窗口；可保留更重的工具和预览功能 |
| Native Player | 用明确目标从 Saved 发布 `.cellapp`；验证 manifest/内容、实际运行 capabilities | 同一 PlayerShell 和共享 Player；同图形能力时执行相同必需路径，不等于驱动像素位相同 | 文件/应用打包、窗口、设备生命周期和 Native 音频；运行器不读作者目录 |
| Web Player | Web 目标包 + 版本明确的 Web shell/WASM；文件或 HTTPS；有界读取、明确用户手势 | 同一 PlayerShell 和共享 Player；profile/caps 不支持核心能力则明确报错，画质可降级的才回退 | Canvas/CSS/DPR、传输/CORS、WASM MIME、页面 suspend/dispose、浏览器音频，不另写逻辑或绘制流程 |

- **发布报告**：固定 Saved 来源/资产闭包、运行 ABI/Host 能力、目标 profile、原始内容身份、包体与 chunks。v1 不改 startup 的全量语义。下一阶段可先产出诊断『首个可交互帧真正需要的资源』，在发布和 Player 都能验证依赖切分、失败处理与播放一致后，再另申延迟加载/格式变更。
- **启动报告**：实际 Host 注册集、Adapter/后端、设备代次、格式/尺寸限制和 resolved profile。区分 `.cellapp` 可核验、Host 可安装、GPU 目标可创建、场景第一帧已呈现。可选 Widget 仍按 feature 编译并在 Validator 报缺失，别给空壳。Native 与 Web 的测试用同一确切 Saved 内容发布各自目标；记录包的 content ID，不应断言两个不同 profile 的包字节或 ID 相同。
- **部署报告**：产物分开记录播放器二进制/网页静态资源、课件包、实际网络传输体积与冷启动行为。Web 支持表按实际浏览器/Adapter验证，Native 按实际设备、OS 与后端；不要把光追加速、单一台设备成功、HTTP 206 或 GPU 特性枚举当多平台已验。

### 4.1 光栅画质是一条单独验收线

用户现场判断是**光栅较弱，PathTrace 已表现不错**。这是优先级和参照，不是已经定位的质量故障。先校准可共享的视觉输入，再改光栅消耗。不要靠增加曝光、套滤镜、升级所有项目默认画质，去掩盖材质、灯光状态不一致。

| 优先级 | 先看什么 | 怎么判断 |
| --- | --- | --- |
| Q0：预设/输出 | [DisplayRequest](../../three_d/src/display.rs) 79–112 行：Edit Fast 是 FlatColor/无直射光，Asset Studio 与 Runtime Quality 的直射光、环境、阴影不同；[Model Preview](../../frontend/asset_preview/src/model_preview.rs) 502–562 行还区分配方、视口与 studio raster gain；[PathTrace 输出](../../render/docs/path-tracing.md) 约 25–36 行包含模型预览专用 Filmic、后置降噪/锐化。 | 先抓实际 preset、曝光、背景、环境、主光、色调映射及输出色域。用同一版本模型、静态姿态、HDRI 方向、相机、分辨率和可比较的线性参考；同一颜色管理做旁观对比。不能把 Edit Fast 同已收敛、降噪+锐化的 Beauty 对照就断言 shader 有错。 |
| Q1：不透明 PBR / 接触阴影 | 用一组钢/铸铁/粗糙度球和金属内燃机剖视，依次只改一项：材质及 normal/roughness 贴图语义、直接主光、IBL、阴影。保留现有灯光/材质格式，核对 sRGB 与线性数据贴图语义，再决定要不要改实时阴影和局部高光。 | 看金属反射是否发灰、粗糙度层次是否稳定、接地/嵌合关系是否清楚，移动时不闪不糊。用同一资产、灯光和 View 的 raster before/after 隔离收益；亮暗不合先查输入，不因截图观感直接添加 SSAO/TAA。 |
| Q2：透明、FX 与抗锯齿 | 用光学仪器透明件、烟气遮挡和细边缘，验证有界 [透射近似](../../render/docs/raster-transmission.md)、遮挡和合成。当前透射只看冻结不透明层，不能期望复现多层折射、焦散或多次反射。 | 空间 UI 文字、透明叠放、剖切边缘和运动时的稳定性独立验收；性能成本计入相同设备/尺寸下的预算，允许在低能力设备显式降级。 |

**优先排除两个已有源码依据的分叉：** [正式 Scene 文档入口](../../frontend/scene/src/scene_document_view.rs) 89–99 行显式设置 EditPreview + StudioLights：PBR、中档、IBL 关；不要误用 [ScenePreview](../../frontend/scene_view/src/scene_preview.rs) 285–295 行的 UnlitTextured 缺省兜底判断正式入口。用户改过设置时仍要记录真实请求与解析结果。其次，RuntimeQuality 自带的 IBL 默认关，[运行视图](../../player/src/scene/execution_view.rs) 只在普通灯和面光都为空时加 studio + IBL；只有 Point 的场景按现有 [方向光阴影](../../render/docs/directional-shadows.md) 不产生方向光阴影。先对一份确切场景只切换 PBR/保持其余设置，再用等强度可控 HDR IBL 对比，不替作者加灯。它们是待验证假设，不断言就是用户看到那张画面的原因。

静帧优先用固定 RenderRecipe 相机和环境（[Model Preview](../../frontend/asset_preview/src/model_preview.rs) 502–528 行），两端选同一显示曲线，如 NarkowiczFit 或 LinearClamp，关闭额外锐化/降噪并记录采样数。用两端真正共享的光源/背景/Beauty 子集，先设环境旋转为零，有旋转再用方向参照核对。默认同名的 [Model 工作室](../../frontend/asset_preview/src/model_lighting.rs) 在光栅走方向环境立方体、Trace 走中性常量，不是公平照明基线。光栅正式目标为 sRGB，不假设已经有双路 EXR 或一键公平 Compare。若某个正式 Scene 无对应 PathTrace 路径，构造可匹配的固定视图参考，不宣称 Scene/Player 已能走 PathTrace。保留一张当前 PathTrace 成片作为美术参考，一组关闭额外后处理/注明输出变换的受控诊断图，以及运动中的光栅画面。先把画面差距定位到输入、输出或算法，再选最划算的光栅改进；不把 PathTrace 挪到 Web 或要求实时结果逐像素追平。

### 4.2 三档光栅质量：低 / 中 / 高

沿用 [现有枚举](../../three_d/src/display.rs) Low / Balanced / High，不加第四档。三档是**同一渲染框架的成本档位**，不是三套 shader，更不是 High 自动切 PathTrace。EditFast 是编辑用途预设，Unlit 是着色方式，都不等于低画质。建议把 **中档作为首次交互的候选默认**，是否改默认以本机验收决定；本次不改默认。

| 档位 | 目标与取舍 | 不可牺牲 |
| --- | --- | --- |
| 低 | 优先降低 **3D 内部渲染**成本和阴影分辨率；可减低非必需 IBL、抗锯齿或装饰 FX 的采样与更新频率。不能把所有 PBR 静默改成纯色。 | 保留正确遮挡/深度、透明或 Mask 的必要轮廓、课程必需的材质与特效；不减 2D UI 的逻辑精度和文字清晰度。 |
| 中 | 主要交互档：正常 PBR、法线与粗糙度；按资产/灯光与预算启用环境光及方向阴影。平衡分辨率、运动稳定和内存。 | 同样的动画、输入、布局与运行结果；只降低非必要的视觉成本。 |
| 高 | 相同 PBR 输入下提高视口细节、阴影和支持效果的精度上限；仍受实际 Adapter/帧资源预算约束。不开未实现特性。 | 同样的交互与呈现回执；GPU 不够时显示实际方案和降级项，不黑屏、不改变课程逻辑。 |

已有 [分辨率与需求策略](../../render/src/three_d/policy.rs) 对 3D 目标边长给 2048 / 4096 / 8192 的**上限**，现有方向阴影文档给 512 / 1024 / 2048（仅方向光且满足启用条件）。这些不是每帧强制分配或验收成绩。首个实现先保留已有上限，补齐逐项解析、降级和诊断，再按目标设备 A/B 订实测预算。场景目标可按 caps 和预算缩小，HUD、字体、坐标映射及命中仍按逻辑尺寸和物理显示尺寸处理。

选择与回退：显式用户档位（或发行者推荐档）→ 按实际设备、视口与预算解析 → 可选效果有界降级。区分「请求高档」「实际分辨率被限」「方向光缺失」「效果未实现」「资源仍在准备」；条件混合就列 actual 配置，不硬称某档完整生效。作品必需效果不支持时明确报不支持，或按原合同等待，不拿视觉近似冒充课程现象。切档不改 Scene 正文、材质、灯光、动画速度、运行 ABI 或音频，不增加 Undo。至少实测三档与一个限额降级，报实际尺寸、阴影/效果，不只截图预设按钮。

### 4.3 成熟引擎对照：借机制，不复制规模

| 参考 | 原有机制 | Cell 采用 / 不采用 |
| --- | --- | --- |
| **Unreal Engine**：[Scalability](https://dev.epicgames.com/documentation/unreal-engine/scalability-reference-for-unreal-engine)、[Device Profiles](https://dev.epicgames.com/documentation/unreal-engine/setting-up-device-profiles-in-unreal-engine)、[RDG](https://dev.epicgames.com/documentation/en-us/unreal-engine/render-dependency-graph-in-unreal-engine) | 分辨率、阴影、纹理、效果按组调；设备 profile 处理不同硬件约束；RDG 区分图内临时资源与跨图外部资源。 | 借「三档 → 成本维度 → 实际设备解析」和明确的目标寿命；可见地报告实际降级。不引入 UE 式控制台变量系统、Lumen 或完整 RDG 的调度复杂度。 |
| **Unity 6 / URP**：[质量层与 Pipeline Asset](https://docs.unity3d.com/6000.1/Documentation/Manual/srp-setting-render-pipeline-asset.html)、[Render Graph Pass](https://docs.unity3d.com/cn/6000.0/Manual/urp/render-graph-write-render-pass.html)、[Pass 间传纹理](https://docs.unity3d.com/cn/current/Manual/urp/render-graph-pass-textures-between-passes.html) | 质量层可绑定同一管线的不同配置；pass 声明实际读写与帧内传递。 | 用同一个 Cell 光栅管线的三套配置；先让跨模块 pass 声明 HDR、深度与 UI 纹理依赖，并比较有/无复制的带宽。不做三套管线，不把每个挂件改成任意脚本 pass。 |
| **Godot**：[Renderer 对照](https://docs.godotengine.org/en/stable/tutorials/rendering/renderers.html) | Forward+、Mobile、Compatibility 是不同执行档案，功能表和回退不同；换渲染法可能改变视觉。 | 将 Native/Web **支持情况**与高/中/低 **画质偏好**分开，对照核心功能、可选近似、明确不支持。不是把 Godot 三个 renderer 等同 Cell 三档，也不为低档另建后端。 |
| **Bevy**：[RenderSystems](https://docs.rs/bevy_render/latest/bevy_render/enum.RenderSystems.html)、[Render phases](https://docs.rs/bevy_render/latest/bevy_render/render_phase/index.html) | 将渲染输入提取、准备、入队排序和执行拆开，并按视图区分 opaque、transparent、shadow 等阶段。 | 冻结帧输入、分离 CPU 准备/上传准入与画面编码，按视图对齐相机与排序。复用 Cell 的作者权威、EUI 与局部 ViewGraph；不移植 Bevy ECS 或把作品转成第二个真相。 |

这些是采用建议，而非引用引擎已替 Cell 验证的性能结论。首选组合：**UE 的可伸缩配置 + URP/RDG 的目标生命周期 + Bevy 的阶段边界 + Godot 的能力表**，在 Cell 用已有类型和入口落地。

## 5. 实施顺序（需另行批准）

| 阶段 | 最小变更与验收门 | 粗估工程时间 |
| --- | --- | --- |
| P0 基线 | 固定同一 Saved 样本和参考动作，补每帧结果关联 trace。先得到 CPU capture、GPU pass、上传、可交互首帧及共同画质输入的分项基线，不改变调度或画面。 | 0.5–1 天 |
| P1 首个竖切片 | 选共享 Player 一个『空间 EUI 面板 + 3D 光栅 + 屏幕 HUD』场景。复用现有 epoch、资源预算和 cache，只统一候选/呈现回执。能证明 resize、丢弃和预算拒绝下没有拾取错代或释放忙资源。单独提交可回退。 | 1–3 天 |
| P2 共用计划与能力 | 给运行视图接真实设备/目标能力，统一低/中/高档解析、actual RenderPlan 与降级理由；验收同配方画质后再逐条迁 Editor 预览。列清同一个动作在 Editor Preview、Native 和 Web 哪些一致、哪些有原因。做到一条才删重复分支。 | 2–4 天 |
| P3 发布报告/按需模型 | 首先仅把已有封包、启动、交互观察汇成可对比诊断，不变更 manifest。基线证明 startup 是瓶颈后才评估可选资源切分、格式兼容和回滚；另行评审，不绑定本轮。 | 报告 1–2 天；格式另估 |

估计不含等待用户决策、依赖下载与设备/浏览器真机时间。若 P0 无法复现重复工作或 P1 在帧成本、视觉与交互上出现回归，先停在证据阶段，不借机大改架构。


## 6. 本机验收：先保留基线，再逐阶段比较

本设计提交本身不改变画面。以下验收在后续实现提交上执行；基线用本提案固定的 main SHA，候选用待验提交。保留同一项目副本、构建配置、后端、窗口 DPI/视口和录制动作，不触碰未保存的原件。

**主验收资产由作者指定**：使用最后上传的《四冲程内燃机_R21(1).blend》作为原件（不是之后的 R22 参考版或 Perf 性能版）。准备一次原件的剖视导出，在基线与候选、低/中/高档以及可匹配的 PathTrace 对照中复用同一几何、材质和动画；正式 Scene 无相同的 PathTrace 入口时，按 4.1 进行固定模型/视角对照。记录源和导出文件哈希，不把模型上传到源码仓库。性能版只在另做资产成本对照时使用，不能代替主验收资产。

| 场景 | 操作 | 必须记录／判定 |
| --- | --- | --- |
| 纯 2D 抛物线课件 | 加载后静置，拖系数 a；缩放窗口，跨面板边缘松手，再点击 | 同一输入得到同一公式/图形；一次松手后捕获释放；没有重复动作/事件，未受影响面板的 CPU capture 与 GPU pass 分开记录 |
| 纯 3D 四冲程 | 用作者指定原件的同一份剖视导出；无 FX 跑完整 8 秒，再加同一个代表性特效；暂停/拖放时间、切四个冲程/整段、旋转相机、退出 | 五段同名、关键姿态与时序一致；记录 accepted samples 而非只数 presents；比较同质量下 CPU/p95 帧间隔与带 FX 开销。不更换资产来制造管线提速 |
| 2D 缓存 A/B | Native 在相同轨迹、DPI 和分辨率下，以 CELL_UI_SURFACE_CACHE / CELL_UI_RETAINED_LAYER 做 00、10、01、11 四组测试 | 分开统计 CPU 构网、真正的 bake/blit/live、上传和峰值目标字节；正常模式不要仅因为有缓存命中就全局打开。 |
| 混合空间 UI | 一个受场景遮挡的平面/曲面和屏幕 HUD，共享同一逻辑内容；改文字、仅移动相机、跨边界捕获、改变 DPR | 相机变化不得触发与相机无关的离屏 UI 重画；首次命中和已呈现状态一致；有遮挡/Resize 时不消费旧坐标；色彩、clip、透明顺序与基线相同 |
| 画质对照 | 在同一姿态先对齐实际 PBR、材质、灯光、曝光和输出；固定一张 PathTrace 参考，再分别切环境光、阴影或透明功能 | 标明像素来自线性还是显示域；静帧和动画各留证据，清楚评估高光、材质和接触阴影，而不是只写『更亮』。 |
| 预算与设备代次 | 人工缩小预算或注入一帧提交拒绝，下一帧提交同键；单独重建 Surface，再模拟终端设备丢失 | 未提交的结果不得标已呈现；若有旧图则它的交互必须与它匹配；同键能重试；已提交资源真实完成前不可回收；无 GPU 测试不能代替本项 |
| 高斯与深度（仅支持档位） | 有不透明参照和 FX 的 Scene，连续移动相机，人工延后 3DGS 候选 | 旧画面整体保留，或各同帧依赖共用实际相机；不得把缺失分支标完整 Ready；无高斯的普通课件不受影响 |
| 低 / 中 / 高 | 固定同一设备、场景与视口依次切档，在一个限额条件下再测高档 | 记录 requested/actual、目标尺寸、阴影分辨率、可选效果与原因；暂停和点击行为等价，必需课件特效不消失，切档不写作者 Revision。 |
| Native / Web 发布 | 同一 Saved 发布两个正式目标；Native verify/headless 后打开真实窗口；Web 经正式播放器启动，resize、暂停、关闭再打开 | 包核验/启动/真实可用画面分开记；Web 网络传输含播放器/包分项。不支持的必要能力明确报错；不宣称设备/色差未验的目标通过 |

基线与候选每个稳定场景至少三轮，报告中位和 p95、阻塞/缺帧次数、实际 pass/上传变化，记录环境负载、冷暖状态。先用基线确定噪声区间，再设性能门槛；交互、动作、资产/ABI 与作者契约是硬门槛。切换视图、运行、停机或降级不得增加作者 Revision 或 Undo；有作者改动时按已有 [Draft/Accepted/Saved 契约](project-memory-persistence-contract.md)分别测试。CPU 数、GPU 毫秒和显存不可互相推算。

现有入口（见 [构建与测试](../development/build-and-test.md)、[Native / Web 操作](../../app/cell/README.md)）：

```bash
python3 scripts/check_docs.py
git diff --check
python3 scripts/check_environment.py
cargo run --locked -p cell_editor
cargo run --locked -p cell -- --verify /path/to/native.cellapp
cargo run --locked -p cell -- /path/to/native.cellapp
(cd app/cell && trunk serve)
```

以上是验收步骤，不是本设计提交已执行的测试日志。Web 在浏览器选择通过 Editor 发布的 Web 目标包，用户手势启动；含 MathFormula 的运行器按正式文档启用相应控件 feature。回放测试只在本机副本进行；报告记录 actual adapter/profile，而不是推测 WebGPU 支持。

## 结论与实施边界

首轮不改任何运行行为。本提案也不做泛用图节点 DSL、Forward+/Deferred 重写、跨平台像素逐位等价、所有窗口承诺一帧一次 submit、全局资源锁、重做输入或事件体系、格式升级、自动云发布、光追/Metal OIDN 迁移。确需新的约束时在相邻已有模块增加窄结构，证明共用点，再决定是不是要抽出 crate。没有可测收益时，回退候选而不是保留两份长期路径。

提交、包内容、运行 READY、首个可交互帧、首个完整画质帧和性能数字分别记录。此次为读源码与设计，未编译、未在 Native 或 Web 跑图形验收；旧验收、旧包体和 GPU 计数只作历史对照。
