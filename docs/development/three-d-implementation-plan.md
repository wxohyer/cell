# Cell 3D、3D Tools 与课件特效实施步骤

日期：2026-09-08。状态：**用户已批准，开始分批实施**；实际进度见
[实施记录](three-d-implementation-progress.md)。
本版工作区基线 `main@1c6ef68`，工具链 Rust 1.90.0，锁定 wgpu 29.0.4。
用户补充已纳入：**旧可运行三维实验可直接废弃，不保兼容；新增气流/火焰/水等特效与流体路线。**
代码从旧实验退役开始；尚未完成的能力不能由本计划推断为已经支持。
设计入口：[资源/场景/运行](../architecture/three-d-asset-system.md)、
[渲染/材质/高斯](../architecture/three-d-rendering-system.md)、
[特效/气流/火焰/流体](../architecture/three-d-effects-system.md)。
当前能力与缺口见[源码审计](../history/three-d-system-audit-2026-09-08.md)。

## 1. 范围与不可混入的迁移

本计划建立 `three_d` / `cell_3d` 与 `three_d_tools` / `cell_3d_tools`，
把已存在的 Scene/Prefab 内核、CPU 三维数据与来源转换放到明确位置，
直接退役旧三维实验，再按新契约实现资源、流水线和特效。保留项目资产目录、AssetId、事务与历史。
这不是重新实现 DB、EUI、Blueprint 语言，也不替换整个 `.cell` 工程格式。

D0 不修旧实验、不写旧API包装或实验格式迁移器；历史代码可从Git追溯，不在主干维持双路径。
现有正式 Scene/Prefab 的结构不变量与 Project Adapter 可复用，直接修改调用方指向新内核；
正式项目持久数据的版本/恢复边界继续成立，不把删除实验解释成清空用户项目。
新格式建立自己的 fixture 与版本规则；后续重导入失败必须保留此前成功提交的数据。
根 README 只登记实际建成的 crate；实施前不把设计中的目录列为现有模块。
跨 crate 新边在实际加入时同时更新架构理由、依赖检查与生成图。

| 当前所有者 | 拟迁移目标 | 保留/适配 |
| --- | --- | --- |
| scene_editor Scene/Prefab 文档、typed ID、纯校验 | cell_3d::document | 项目 Adapter/语义 Action/历史留 scene_editor；直接改正式调用方，无兼容 re-export |
| math Mesh3d/material/texture 混合结构 | 删除旧容器，新建 cell_3d mesh/material/texture | 保留基础数学；无旧布局转换承诺 |
| math OBJ/glTF IO | 删除旧入口，tools 按新格式实现所需导入 | 不迁手写导出器或为旧样例保行为 |
| animation skeletal/3D clip | 删除旧原型，按正确语义新建 cell_3d rig/animation | Key/Easing/Transition/通用JSON保留；不反向 re-export |
| animation glTF IO / Playground from_gltf | 删除，新建 cell_3d_tools import::gltf | runtime/render 只消费规范资源；Host 提供 bytes/resolver |
| render playground/旧scene/占位graph | 删除旧实现，新建 render::three_d 和资源DAG | 保留正式GPU设备/UI/图集/调度；不保旧相机/材质/加载API |
| db/project bytes 导入和提交 | 原模块增加通用多 Blob/资源图准备能力 | 禁止 db/project 依赖 cell_3d 或具体格式 SDK |
| 新特效/场/模拟 | cell_3d::effects/fields + tools::effects + render::effects | 三维内核定义合同，选定backend唯一拥有动态状态 |

### 旧实验退役清单（代码开工时执行）

| 目标 | 操作与边界 |
| --- | --- |
| `arena/render_playground/`、`app/cell_app/`、`arena/render_demo/` | 删除旧实验/空壳、workspace member及运行文档；前两者README已核实为3D示例，不是正式cell_editor |
| `render/src/playground/`、旧 `render/src/scene/`、旧 `render/src/graph/` | 删除旧导出/消费者；graph目录可之后按正式契约重建，不做顺序容器兼容 |
| 旧3D shader | 删除 `model.wgsl`、`skinned_model.wgsl`、`skybox.wgsl`、`grid.wgsl`、`triangle.wgsl` 的旧实现与孤立测试 |
| 孤立占位UI | 删除 `render/src/ui/{batch,renderer,surface}.rs` 及旧导出；它们不是正式UiMeshRenderer |
| 旧math模型容器/IO | 删除 `math/src/mesh3d.rs`、`math/src/io/mesh3d.rs`，删除空模块与孤立依赖 |
| 旧骨骼/导入 | 删除 `animation/src/skeletal.rs`、`animation/src/io/gltf.rs`、相应re-export/feature；保留通用动画/Bezier JSON |

明确保留：`app/cell_editor`、三个WorkBench、EUI及其共享组件；
`render::core` 的设备/surface/调度等仍被正式应用使用的能力，`render::ui` 正式mesh/grid/vector，
`ui.wgsl`、`ui_wireframe*.wgsl`、`ui_grid.wgsl`、`vector.wgsl`、`gradient.wgsl`、`sdf.wgsl`，
以及共享图集/矢量回归。不得整目录删除 `render/src/shaders` 或整个 animation/math。
render的gltf/half等在确认无消费者后清理；image/flume仍服务图集，不能跟着删除。
tracked实验样例可随代码退役；未跟踪文件及实际用户项目不在删除清单。
实施提交同步更新依赖图/政策、README/运行入口和锁文件，只消除孤立依赖，不顺带升级。

## 2. 里程碑与退出条件

各批次实际状态见实施记录；编号表示依赖和评审边界，不代表已承诺的日期或固定工期。
一批可拆为多个小提交，每个提交必须可解释、可回退，并同步 README/验证证据。

**推荐按三个交付包推进；F编号为特效工作，不需要等全部D阶段完成。**

| 交付包 | 执行顺序 | 用户可验收的结果 |
| --- | --- | --- |
| A：新的三维基础 | D0 → D1 → D2 → D3；F0在D1后并行 | 旧实验退役；新资源导入、场景放置/保存重开、正确PBR/MatCap、多视口 |
| B：内燃机课件 | F0 → F1a → D6a → F2 | 同步的机械/气流/火焰；播放暂停单步seek、阶段跳转、两实例、Mac/Web |
| C：来源与逼真模拟 | F1b、D4、D5、F3；随后D7、F4、D8；F5/D9经spike结论排入 | GPU粒子扩展、完整动画/多来源、烘焙烟火/倒水、高斯、浅水和高级画面 |

首个内燃机使用新tools生成的简化几何和刚性层级运动，不等待完整骨骼、Unity/UE桥或流体solver。
新增UI先在既有Workbench风格内提供可评审参数/时间面板，再实现；不为效果单独再造编辑器外壳。

### D0：退役旧实验，建立新内核

1. 核对退役清单的当前调用方，删除完整实验闭环、孤立shader/API与测试；不先花时间修旧缺陷。
2. 更新workspace/依赖/README并验证剩余正式UI/应用；作为独立删除提交，不夹带新renderer。
3. 建立cell_3d/tools最小入口，从正式Scene/Prefab中提取可用内核和纯错误，项目Adapter留原层；
   所有正式调用方直接切换新路径，不增加临时兼容层。
4. 新Model/Mesh/rig格式依照D1/D4实现；旧math/animation原型不整体平移。
5. 退出：旧实验引用清零；正式UI、图集、SVG和各Workbench构建/运行不回退；
   Scene/Prefab的结构/引用/复制/事务/保存重开仍通过；受影响包与wasm检查通过。

### D1：规范格式与大资源原子发布

- 固定 Model/Material/Texture envelope、typed Blob、坐标/单位、stable local ID、SourceMap
  和 ImportReport；为子资源身份/删除/未知字段建立兼容 fixture。
- 补通用 staging/seal、不可篡改的一次性 prepared graph、多 Blob Revision、
  依赖闭包/来源记录/Head 原子发布；不把百 MB 内容复制进每份 WorkingCopy/Undo。
- 明确 retention 根、取消与恢复、cook key、CPU/GPU 分层状态和预算。实际删除 GC 不夹带上线。
- 做小范围 ufbx 样例评估和坐标/动画对照，以证据决定 D5 的 FBX 后端；不是默认引入 SDK。
- 退出：缺 Blob、摘要不符、过期 Revision、权限拒绝、取消、提交中断均不改变旧成功资源图；
  重开后全部 Blob 可达。测工作集与复制量；报告尚未完成的 native/Web worker 能力。

### D2：静态来源到可编辑 Scene 的最小闭环

- glTF/GLB bytes + resolver → 规范数据 → 原子导入 → Model/Material/Texture → Prefab/Scene。
  首次导入立即记录来源身份和 import baseline；不等 D5 才补。
- 支持 static profile 的节点层级/实例、三角面、材质槽、UV/颜色/采样器等；skin/morph/动画
  此时默认明确拒绝，只有显式固定姿态导入才可烘焙并报告损失。
- 实现当前单根、非嵌套 Prefab resolver 和继承树投影；场景文件只保存引用与覆盖。
- 直接实现 `render::three_d` 的最小正式绘制入口并接 Scene Workbench Viewport，
  再由 cell_editor 组合；验收fixtures消费同一入口。无新旧Playground双路径，PBR增量在D3。
- 退出：导入、拖入场景、多个实例、改 Transform/材质绑定、保存重开、资源删除保护可操作。
  同一 mesh 的 1000 实例共享几何/纹理；变换不重传几何。Mac 运行和 Web 实际首帧分别验收。

### D3：正式图与正确的基础画面

- Render Graph 资源版本、读写依赖、初始化/usage/格式校验、剔除和池复用；
  管线配置解析、能力降级、诊断；保留 basic forward，建立 Forward+ 的数据与插入接口。
- Correct PBR/Unlit/MatCap、Opaque/Mask/Blend 队列、UV/normal/AO/emissive/mip、
  HDR/IBL/方向光阴影/统一显示变换。MatCap 增加材质入口和不改资产的视口预览入口。
- 多 camera/view history 所有权、拾取、Gizmo、EUI encode 合成；设备丢失和 resize 路径。
- 预留effects的每tick一次simulation graph、每view绘制资源接入；F1所需HDR emission、
  透明/软粒子深度输入和可选基础Bloom与F1一起交付，不等待D8全部后处理。
- 退出：图错误 fixture 拒绝、1000 实例共享性成立、固定 PBR/MatCap 参照场景像素和交互验收，
  编辑器图标/文字不受曝光影响；实际 pass、内存/上传量、CPU/GPU 计时口径可检查。

### D4：完整动画语义与实例运行

- 完整非 joint 祖先、多个 skin binding、rest/inverse-bind/pose 分离；
  STEP/LINEAR/CUBICSPLINE、morph 与权重动画、loop/clamp 终点。
- 共享资源 + 每实例时间/Pose/scratch，导入影响数裁减与重采样带误差报告；
  crossfade/root motion/动画事件按可测契约逐项加入。
- 退出：两实例不同 clip/time 互不干扰；父节点动画、负/非均匀缩放、非循环终点、
  缺省 inverse-bind 和合法/非法输入的 fixture 通过；Mac/Web 蒙皮实际像素比较。

### D5：重导入与多来源

- 三方比较上次 import baseline、Cell 覆盖与新候选图；稳定 ID、字段所有权、
  子资源删除/重命名/歧义、原子切换与失败恢复。
- FBX 正式档案 → Blender 固定版本 Bridge → Unity/UE Editor Bridge 逐个交付，
  每个来源都必须经过同一候选图。Unity 动画/Morph 不默认交给 glTFast。
- 固定 host/插件版本、source-project namespace、工具参数、依赖 hash 和损失报告。
- 退出：来源改几何后 Cell 材质覆盖和场景布局保留，已删除 Mesh 不换绑到另一个对象；
  三维语义与源工具样例对照通过才发布该档案支持声明。脚本/引擎行为不计作默认支持。

### D6：Blueprint 驱动 Play/Stop（分a/b交付）

- D6a提前到F1a后：通用 HostCall/typed external ref、节点定义/编译扩展先进入各自所有者，
  场景操作在 bridge 注册；BlueprintBehaviour 作为单独 schema 增量。
- 加入课程时间和Effect Play/Pause/Step/Seek/SetParameter/Emit端口；运行句柄/异步请求有代次。
  不需要骨骼的变换/特效先交付，D6b在D4后补动画节点并复用同一机制。
- 一致资源快照启动 SceneInstance；run/instance/generation 隔离，Stop 取消未完成任务。
- D6a退出：移动/显隐/生成销毁、时间/特效控制、失效句柄与晚到异步结果正确；
  Stop 不污染作者文档；显式 Apply Runtime Changes 经 Diff、Revision、事务与 Undo。
- D6b退出：D4完成后验证动画播放/参数节点、异步完成及实例隔离；不作为B包前置条件。

### D7：高斯泼溅首个可交付档案

- GaussianAsset schema/注册、固定 PLY/glTF 扩展 importer、分块/LOD/预算、独立实例组件。
- 可见性/投影/排序/渲染、捕获颜色域、opaque mesh 遮挡、拾取/代理；
  明确透明交叉、正交相机和负缩放等未验证范围。
- 退出：固定 10 万和 100 万规模样例记录全量显存/工作集、排序、overdraw 与 P95 帧时，
  不要求所有档案在所有设备同帧率。裁切、加载/卸载、旋转视角、保存重开和设备恢复可操作。
  不只创建 GaussianAsset 空结构就宣布支持。

### D8 / D9：按实测增量扩展

先验证 Forward+ 灯光规模，再逐项加入 clearcoat/sheen/transmission、TAA/AO/SSR、
纹理压缩、LOD/场景分块/streaming，效果依赖和降级进入配置编译器。
后续 GI、lightmap/probe、材质图、terrain、physics/audio、USD、光追/路径追踪
各立独立里程碑和样例；不借“现代化”一次性绑定全套第三方中间件。

## 3. 特效与流体的逐步实施

### F0：时间、资源和控制合同

所有权：`three_d/src/{effects,fields,runtime}`、`scene_editor`适配；依赖D1。

1. 定义Effect/Field/Volume/Liquid schema、稳定参数ID、typed Blob、依赖发现与实例组件；
   先实现Effect/VectorField，后两类冻结最小交换合同，F3再加入实际加载。
2. 定义类型化Spawn/Initialize/Update/Output模块，验证属性读写/预算/阶段合法性；
   backend合同区分CPU/GPU动态状态，明确每tick只推进一次。
3. 实现整数tick、启动时冻结的LessonTimeProfile、seed、生命周期和参数事件日志；
   时间由宿主供应，PlaybackGroup以锚点/倍率/暂停门派生局部tick，组内机械/效果一致。
4. 实现带Lesson/Group目标的Play/Pause/Step/Reset及解析效果Seek，约定状态型效果的
   checkpoint/replay/cancel协议。区分requested/committed tick，整组结果原子发布；
   Seek重建事件游标并增加遍历代次，回退后再次正向跨越可触发，代次不改变视觉seed。
5. 为显示/连续输入/结构参数提供不同更新策略，结构改变使相关检查点失效；
   记录质量与backend可重放等级，禁止把GPU浮点一致性当默认保证。
6. 退出：30/60/120显示帧划分到同一tick的相位/事件一致；暂停不变、Step精确、
   两实例独立、两视口不重复推进、旧代次回调无效；保存重开作者参数/seed一致。

建议提交：F0.1数据/验证与CPU时钟；F0.2控制/重放/项目适配。没有GPU也能跑核心回归。

### F1：气流与火焰基础效果

所有权：`three_d::effects`、`three_d_tools::effects`、`render::effects`；依赖F0/D3。

F1a是B包必需闭环：下面步骤1/2、最小billboard或flipbook输出、HDR/遮挡/透明与控制面板。
F1b是后续增量：步骤3的GPU粒子、扩展mesh/ribbon/trail输出和大规模压力档；
D6a/F2只依赖F1a，不等待F1b。首版CPU小规模粒子与解析路径都使用同一正式渲染入口。

1. 建立可按时间直接定位的路径/箭头/流带模板，支持局部/世界空间、入口开关和相位曲线。
2. 实现CPU参考粒子：稳定出生/粒子ID、寿命、路径/速度场采样、简单解析边界与消亡；
   管道和缸体夹具先用平面/球/盒/圆柱及移动边界，不等待全功能物理引擎。
3. 增加GPU粒子backend与预算化buffer，复用同一资源/参数语义；不支持的操作给出档案差异。
   render graph调度simulation一次，再做每view culling/sort/draw，检查间接计数和越界。
4. 实现billboard/mesh/ribbon/flipbook，透明排序、软粒子深度、HDR emission；
   接基础Bloom作为可选视觉增量。火焰参数先是外观，不输出化学燃烧结果。
5. 在既有Workbench中做效果参数、bounds/发射器编辑和时间预览面板；
   先用类型化模块列表，无须通用VFX图编辑器。
6. F1a退出：管道入口/停止/移动边界、火焰点火/衰减、遮挡和重放可验收；
   默认内燃机效果从每实例约2000粒子上限起步。F1b另测1万/10万档并记录Mac/Web实际能力。
   数字是预算与压力样例，不是未测的帧率保证。隐藏视口不改变课程状态。

建议提交：F1a.1路径/CPU参考；F1a.2最小火焰/遮挡；F1a.3参数面板与平台验收；
F1b.1 GPU更新/扩展输出；F1b.2压力档。首个内燃机优先使用解析路径和可定位序列。

### F2：内燃机端到端课件包

所有权：tools的生成fixture、Scene Workbench/cell_editor组合、Blueprint bridge；依赖F1a/D6a/D2/D3。

1. 新生成简化剖面几何：气缸、活塞、连杆、曲轴、进排气阀与火花位置；
   产出正式Model/Material/Prefab资源，不复制旧实验的相机/加载器/渲染器。
2. 在课程样例组合层定义EngineCycleState和阶段曲线，机械、阀门、标签、效果共用累计相位。
   默认演示周期6秒、逻辑1/120秒，即每tick一度；这是教学节奏，不是实际发动机工况。
3. 配置进气流、压缩示意、一次点火/火焰、排气流；同tick更新移动边界和发射状态。
   场景中的物理量标签只能绑定明确模型/数据，不能从视觉粒子密度猜压力或温度。
4. 用D6a端口绑定播放/暂停/单步/Seek/阶段跳转/倍率；资源参数、界面与蓝图共用同一状态。
   变速通过时间/转速轨迹积分保持相位连续，不能使用当前转速乘总时间。
5. 验证两台共享资产的发动机采用不同相位/速度；开关视口、退出Play、重建实例不串状态。
6. 交付固定0/90/180/270/360/450/540/630度截图、两个周期演示、事件序列、资源共享与性能记录，
   并在Mac与浏览器WebGPU实际操作；Windows另列实际状态。
7. 退出：下方八项回归全部有证据，形成“导入/生成→编辑→播放→暂停拖动→保存重开”的完整课程。

| 回归 | 具体判据 |
| --- | --- |
| 相位一致 | 阶段边界前后机械、阀门、文字、气流/火焰一致；阶段曲线位于课程资源/样例而非renderer |
| 暂停/单步 | 多个显示帧不推进；每次Step恰好一个逻辑tick且保持暂停 |
| 帧率/变速 | 同逻辑时间的相位/事件相同，改倍率/转速无瞬移；预算不足不丢tick |
| 循环事件 | 719→721度只进入新周期一次；跨多个周期按时间有序，无重复点火 |
| Seek | 播放与定位状态一致且整组原子切换；拖动不重放外部副作用，回退后再次正常跨越点火能触发；旧结果被拒绝 |
| 视口生命周期 | 两视口不加速；关闭/重开遵循明确宿主策略，无特效积压或隐式重置 |
| 多实例 | 暂停/销毁一台不影响另一台，旧实例句柄不能控制新对象 |
| 重开/参数隔离 | 引用/seed/作者参数保持，调整显示质量不改机械相位/事件；缺效果资源给出诊断 |

建议提交：F2.1几何/周期模型；F2.2气流/火焰资源绑定；F2.3控制与面板；F2.4验收记录。

### F3：逼真烟火和倒水的烘焙回放

所有权：`three_d_tools::effects`原生转换器、`three_d::fields`读取、`render::effects`；依赖D1/D3/F0。

1. 固定一个Blender导出版本/profile和完整bake manifest；校验缺帧、时刻、通道单位/范围、
   bounds、拓扑/坐标和摘要；不直接消费尚在写入的Replay缓存。
2. F3a读取烟火VDB等受控来源，转换Cell稀疏brick/LOD和时间索引；按块读取和时间窗口预取。
3. 实现一个受控烟火体积的ray march、opaque depth遮挡和HDR合成，限制每像素步进/砖块数；
   先验证时间/画面，阴影/多散射按独立质量增量加入。
4. F3b转换倒水/飞溅液面序列，保存每帧topology signature；首版变拓扑逐样本播放，
   只有满足合同才插值；添加液面材质和显式背景颜色/深度依赖。
5. 加入Seek预取、可取消解码、CPU/GPU双预算、旧完整样本保留、烘焙参数变化失效提示。
6. 退出：烟火和倒水各完成一次Blender→Cell→Mac/Web闭环，缺帧/取消不污染项目，
   随机定位和逐帧回放可验收；记录64³/128³体积测试档与液面峰值网格/工作集。
   改入口/障碍物明确要求重烘焙，不称为实时响应。

建议分别提交F3a烟火、F3b液面、F3c流式读取与验收；两条内容可独立交付。

### F4：可交互浅水与小域气体

这是正式实时模拟阶段，不仅给组件留空接口。所有权仍按核心/工具/GPU backend划分。

1. 分别制作浅水槽（128²/256²）与小气体域（32³/64³）固定实验，记录边界/初值/单位。
2. 建CPU参考或可复核的数值基准；验证水深非负、边界/质量变化、散度/压力残差等相应指标。
3. 实现受限GPU求解、步长/子步与迭代预算，显式保存诊断；工作超时/不稳定不能靠无限追帧掩盖。
4. 浅水输出高度/法线、气体输出场；render分别处理液面和体积，显示参数不反写物理状态。
5. 通过参数输入、障碍物/水位改变、暂停/单步、checkpoint/seek、设备恢复的交互回归。
6. 退出：每个solver单独列支持设备、误差、步长和规模；未达到门禁时保留实验状态，
   发布版仍提供F3烘焙档，不能宣称不可压缩小气体域可以求解缸内燃烧。

F4a先交浅水，F4b再交小气体域；若内燃机已有烘焙需求优先，F3可先于二者完成。

### F5：全三维液体算法选型与实现

1. 以“倾斜容器倒水”和“射流撞击障碍物”固定样例比较FLIP/APIC、SPH/PBF等候选；
   只实现足够比较的spike，记录质量、稳定性、碰撞、重建表面、内存、时间和可移植性。
2. 输出一份算法选择记录，确定一个正式backend和适用范围，再进入完整实现；不同时维护所有算法。
3. 复用时间/输入/检查点协议，完善自由面、动态碰撞、网格重建或粒子表面渲染和资源预算。
4. 退出：完整液体场景和平台证据通过后才发布实时3D液体支持；没有结果时保持F3可用回放。
   工程CFD、燃烧化学或流固耦合另列需求，不由本阶段“流体”名称自动涵盖。

## 4. 依赖顺序与并行边界

`D0 → D1 → D2` 是首条主线；D3/D4 可在 D2 后按文件所有权并行。
D5 重导入依赖 D1/D2，来源动画依赖 D4；HostCall机制可在D2后提前，D6a闭环在F1a后完成，D6b依赖D4。
D7 依赖 D1/D3，无须等 Unity/UE 桥全部完成。D8/D9 以实际性能或产品场景触发。

F0依赖D1的资源/时间合同；F1a依赖F0和D3基本绘制；F2依赖F1a、D2/D3与D6a，F1b可随后完成。
F3依赖D1的分块资源和D3渲染，不等待实时solver；F4在F0/F1/F3验证后分别做气体/浅水；
F5使用F3的倒水样例评价全3D算法。D4/D5/F3可以按独立文件所有权与职责并行。

**第一个代码提交就是D0退役清单与依赖清理**，接着新建内核、D1多Blob和D2可见闭环。
不把“维护旧效果一致”设为验收项。独立测试夹具可以在Arena，但正式代码不能依赖它。

## 5. 验证矩阵与证据口径

| 类别 | 必须保留的证据 |
| --- | --- |
| 格式/身份 | golden bytes、版本迁移、stable local ID、完整依赖、非法/极限数据拒绝 |
| 事务/恢复 | 权限、过期 Revision、故障注入、取消、Undo/Redo、保存重开、多 Blob 可达性 |
| 来源语义 | 固定导出器版本和选项、source/canonical 统计、变换/蒙皮采样误差、损失报告 |
| Render Graph | 未初始化读取、环、usage/format/sample冲突、无用 pass、history 与 in-flight 生命周期 |
| 画面 | 固定相机/光照/曝光/viewport 的 PBR/MatCap/透明/动画/高斯参照图；说明容差和差异 |
| 交互 | 导入到放置/编辑/保存/重开、Prefab 继承、拾取、Play/Stop、多视口与资源重新加载 |
| 特效时间 | 固定tick/seed、暂停/单步/Seek、循环事件唯一、多实例、视口生命周期、参数与显示质量隔离 |
| 模拟/缓存 | 体积通道/单位、完整bake、拓扑变化、边界/守恒/残差、substep预算、checkpoint与目标时间一致 |
| 性能 | 硬件/后端/分辨率，冷/热加载，CPU/GPU时长，P50/P95，驻留/峰值/每帧上传和 scratch |
| 平台 | Mac native、浏览器 WebGPU、Windows 各自运行证据；wasm编译不等于Web画面，WebGL2另列 |

基准样例至少包含：材质球网格；多UV/独立AO与MR/Mask与Blend；多实例与负缩放；
带非关节祖先、多skin、多clip、morph、8影响数的角色；缺依赖/损坏来源；
重导入时对象重命名/删除/增加且保留 Cell 覆盖；高斯与不透明几何的混合场景。
不使用单个“好看的示例模型”代替上述边界检查。

执行 Rust 变更前按[验证矩阵](validation-matrix.md)检查 LFS/环境与锁定依赖；
运行 fmt、受影响包测试和调用方检查，共享变更新增 wasm 检查，GUI 变更实际运行。
只有出现新修改、失败或未解决风险才扩大/重复检查。此文不把未来命令结果预填成通过。

本次设计文档的完成门禁仅为源码证据复核、相对链接、`check_docs` 与 `diff --check`。
本次未进行 Rust 构建、GUI/视觉或 3D 性能验收；这些由各 D 批次产生。

## 6. 主要风险与退出策略

| 风险 | 提前控制 |
| --- | --- |
| 重新建立另一套资源/场景权威 | 正式调用方直接接新内核；禁止并行Catalog和第二套历史，旧实验API直接删除 |
| 大文件内存放大或提交后Blob丢失 | staging handle、多Blob归属、故障恢复和峰值内存门禁先于大量导入 |
| 来源重导入换绑/覆盖手工编辑 | 首导SourceMap、三方比较、歧义拒绝、删除ID不复用 |
| “字段有了”却没有正确效果 | 来源/材质/动画逐项fixture和像素证据，支持声明按档案发布 |
| 图配置任意组合导致非法/高开销帧 | 类型化声明、能力解析、预算、last-known-good配置和诊断 |
| Web被原生SDK或同步重型任务拖住 | 纯库/native worker边界、显式Worker或分片、平台实际首帧与输入响应 |
| 高斯与mesh混合出现颜色/透明错误 | 捕获颜色独立分支、受限混合档案和可见限制，后续再提高合成准确性 |
| 特效与机械不同步或拖动后重复事件 | 一份课件时间、采样/事件分离、按tick重建和异步代次验证 |
| 将视觉流体当成定量模型 | 标签/单位/来源与solver合同分开；定量教学使用单独误差验证的模型 |
| 一次改造过大难回退 | 删除实验、新内核、格式/事务/renderer分批提交；保留成功资产和可读Revision |

## 7. 每批固定交付格式

每批提交包含：具体新增/删除/修改范围、可运行入口、源码/自动检查结果、Mac运行与截图，
共享功能的浏览器运行证据、性能/资源统计和未验证平台。完成验收再提交该边界，
失败先保存日志/复现后修复，不将“能编译”写为“画面达到预期”。
无需每批重新询问例行操作；评审通过后按A/B/C依赖持续推进，超出批准范围的算法/格式决策
再给出具体选项和证据。代码开工前的评审重点只有退役范围、A/B交付顺序和三层模拟能力边界。
