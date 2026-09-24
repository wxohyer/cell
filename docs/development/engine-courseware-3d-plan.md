# 内燃机课件准备：3D 实施与 Mac / WebGPU 验收计划

日期：2026-09-10。状态：**用户已批准八步实施，最终统一验收；正在按阶段推进。**
源码核对基线：`codex/scene-viewport-gizmos@23cbed76693c2cf8eafae244925c10d8f2adaaa6`。
用户已授权分阶段实现、下载测试资源、建立工程、运行验收和提交代码；不再逐阶段等待用户确认。
实际进度与证据见[实施记录](engine-courseware-3d-progress.md)，以下清单不代表全部能力已经完成。
**验证安排 macOS + Metal，以及 WebGPU/wasm32。** Windows 与 Linux 不在本轮验收范围。
macOS 与 Web 共用 `render::three_d` 的 wgpu shader、材质绑定和场景代码；差异只留在设备、窗口和存储 Host。

## 1. 目标与交付顺序

为内燃机课件补齐 glTF 2.0 / GLB 导入、标准 metallic-roughness PBR、方向光与点光、
MatCap、节点动画和骨骼动画。最终在正式 Cell Editor 中打开真实工程，查看机械联动、
切换动画、暂停、单步和拖动时间；每项能力有独立测试项目、操作说明和可见结果。

建议分 **8 步**。每步可以拆成多个小提交，但必须先完成对应的自动化、Mac/Web 实际运行和画面检查，
再标记该步完成。阶段编号不表示固定工期；当前未运行新能力，不能预填通过率或性能结果。

| 步骤 | 实施重点 | 可以直接看到的交付 | 依赖 |
| --- | --- | --- | --- |
| S1 | 测试底座、glTF/GLB 来源入口、支持档案 | `01-gltf-import.cell`：两种格式导入一致、层级和材质槽正确 | 现有静态导入与 Project |
| S2 | 几何法线/切线、线性 HDR 流程、方向光/点光 | `02-basic-lights.cell`：转向、移灯、调色、强度与距离衰减 | S1 |
| S3 | 标准 PBR 五类贴图、材质编辑、环境照明 | `03-pbr-materials.cell`：参数球、BoomBox、贴图逐项对照 | S2 |
| S4 | MatCap 材质与视口形体检查 | `04-matcap.cell`：灰泥/象限 MatCap、PBR 来回切换 | S2；与 S3 共用显示规则 |
| S5 | 节点 TRS 动画、统一播放会话、时间控制 | `05-node-animation.cell`：盒子与插值测试、刚性机构 | S1；显示使用 S2–S4 |
| S6 | 骨骼资源、姿态求值、CPU 参考与 GPU 蒙皮 | `06-skeletal-animation.cell`：两骨骼夹具与 Fox 三段动画 | S5 |
| S7 | 内燃机模型整理、动画烘焙和机械预演 | `07-engine-courseware.cell`：活塞/连杆/曲轴/气门，720° 周期 | S3、S5；S6 独立验收 |
| S8 | 七个工程联验、保存重开、多实例、画面与性能复核 | 一套可打开工程、Mac/Web 截图或录屏、验收报告与资源清单 | S1–S7 |

这里的 `.cell` 是原生 **项目目录**，不是单个场景文件。在 Cell Editor 的“打开项目”中选择目录，
再打开其中的 `Main.scene` 或指定案例 Scene。七个项目各自独立，编号与测试报告一致。

与[既有三维实施计划](three-d-implementation-plan.md)的关系：复用已经建立的 D0–D2 底座；
S2–S4 落实本轮需要的 D3 画面能力，S5–S6 落实 D4 的基础播放与蒙皮，S7 是 F2 的机械准备。
本轮不会据此将旧 D3 的完整 Render Graph、全部阴影/后处理，或 F2 的气流/火焰系统标为完成。

## 2. 已有能力与真实缺口

| 当前源码事实 | 实施含义 |
| --- | --- |
| `cell_3d_tools` 已支持静态 glTF/GLB bytes + resolver、节点层级、共享几何、材质/贴图转换 | 扩展现有入口，保留身份、预算和导入报告；不新建旁路导入器 |
| 正式 GUI 只接自包含 GLB，单文件上限 64 MiB | S1 补 `.gltf + .bin + 图片` 的授权来源包；总量、解码量另设预算 |
| PBR 参数和五类贴图语义已保存，但当前 shader 只显示基础颜色 | 材质数据存在不等于 PBR 已渲染；S2/S3 补真实光照 |
| Model 可保存 normal/tangent，但当前 GPU Vertex 未上传；图片只有 base mip | 先补几何与按贴图用途生成 mip，再验收 normal/PBR |
| Light、Animator、SkinnedMeshRenderer 有作者字段；静态投影未接灯光/播放，并拒绝蒙皮 | 补正式投影、运行资源和渲染消费，不能仅增加 Inspector 控件 |
| 静态来源拒绝 skin、animation、morph；render 明确拒绝 MatCap | S4–S6 分步开放，未完成能力继续给出清晰诊断 |
| 材质槽继承/覆盖/固定版本已接入；材质资源自身编辑 Action 尚不支持 | S3 复用绑定体系，新增材质参数/贴图编辑的统一 Command |

核对入口：[来源解析](../../three_d_tools/src/source.rs)、[材质转换](../../three_d_tools/src/material.rs)、
[资源格式](../../three_d/src/asset/mod.rs)、[场景投影](../../three_d/src/projection.rs)、
[材质资源 Adapter](../../editor/scene/src/resource_adapter.rs)、[正式渲染](../../render/src/three_d/scene.rs)、
[GUI 文件入口](../../app/cell_editor/src/scene_file_picker.rs)。

[旧渲染设计](../architecture/three-d-rendering-system.md)的“现有能力”段仍有已退役 Playground/
旧 graph 和“拟建 `render::three_d`”表述；本计划以上述当前源码为基线，实施相应阶段时同步文档时态。

## 3. 本轮支持范围

| 领域 | 本轮必须交付 | 暂不纳入本轮完成条件 |
| --- | --- | --- |
| 来源格式 | glTF 2.0 JSON + 相对外部资源、GLB；三角网格、层级、材质、灯光、TRS/skin 动画 | FBX、OBJ、USD、直接读取 `.blend`；自动处理来源改变的重导入 |
| 材质 | core metallic-roughness PBR：baseColor、metallic/roughness、normal、occlusion、emissive；Unlit；alpha 与双面 | transmission、volume、clearcoat、sheen、anisotropy 等高级扩展；Draco/KTX2 等压缩扩展 |
| 光照 | 方向光、点光、颜色/强度/range、多个光源；`KHR_lights_punctual` 对应两种类型 | 聚光灯、点光阴影、复杂灯光集群 |
| PBR 观感 | 线性光照、HDR 中间结果、一次显示变换；环境漫反射和粗糙度相关镜面反射 | Bloom、SSR、SSAO、体积光、完整后处理平台 |
| MatCap | 正式材质模式，以及不改作者材质的视口覆盖模式 | 第三方 MatCap 在线商店或材质库服务 |
| 动画 | 节点平移/旋转/缩放，STEP/LINEAR/CUBICSPLINE；clip 选择、循环/停末帧、seek、暂停/单步 | 完整时间线创作、动画状态机、混合树、重定向、IK、运行中自动写回姿态 |
| 骨骼 | joints/weights、inverse bind、多个独立实例、GPU 蒙皮和 CPU 对照 | 超出声明关节/影响数预算的自动有损截断 |
| 内燃机 | 独立零件、轴心/层级、刚性机械联动、720° 四冲程时间与阶段提示 | 气流/火焰/烟雾、流体/燃烧模拟、Blueprint 行为桥 |

**范围建议：** IBL 环境照明纳入 S3，保证金属件在中性环境下有可辨认反射。
方向光阴影可以作为 S3 后的独立增强项，以“地面接触与自遮挡”验收；它不是本轮基础灯光的前置门槛。
Morph/Shape Key 单列为后续增量，届时增加 `08-morph-animation.cell`。这会影响旧发动机中的气体形变，
不能声称本轮能够原样还原整段 Blender 成片。

“标准 PBR”指上述 glTF core 材质语义，不表示支持所有 glTF 扩展或全套 glTF 场景能力。
支持档案列出允许的网格/纹理/动画配置、数值和资源预算。未知 required extension 必须拒绝；
optional extension 仅在存在规范允许的 fallback 时导入并报告损失，不能把被省略的功能显示为已支持。

## 4. 各步骤实施与退出清单

### S1：来源导入与可见测试底座

- [ ] 将现有静态导入入口扩展为授权来源包：GLB、自包含 glTF、glTF + 相对 `.bin`/图片。
  Native Host 只取得用户选择的文件/目录句柄与 bytes；tools 通过 resolver 解析。
  规范化相对路径，限制根外访问、网络 URI、循环读取、来源总量、解码像素/顶点/节点数。
- [ ] 保留 node/primitive/material 身份、轴向与单位；验证 GLB/分文件版产生等价规范资源。
  覆盖缺材质默认值、共享 mesh、多个 primitive、UV0–3、顶点色、采样器和纹理变换。
- [ ] 冻结后续 Clip/Skin/Light 来源对象的身份扩展和版本方案，记录本轮明确支持与拒绝的配置。
- [ ] 建立案例生成入口，与正式创建入口共用窄生命周期命令处理器，下接 Provider；资源编辑使用 Project Command。
  下载缓存、证据与作者项目分开放置。
  生成器只创建新路径，重跑生成新版本；不覆盖用户已编辑的测试工程。
- [ ] 建立 `01-gltf-import.cell`，包含 GLB/分文件对照 Scene 和异常来源报告。

退出：两种包装的节点、几何、材质引用一致；失败、取消、缺文件、越预算均不产生半个资源图；
导入后放置、保存、关闭、重开仍可显示。案例说明、manifest 和结果报告可找到实际 Scene/实体。

### S2：方向光、点光与渲染基础

- [ ] normal/tangent 上传；世界法线使用正确逆转置；处理非均匀/负缩放、切线 handedness、双面。
  无 normal 的面法线和缺 tangent 的法线贴图策略明确且可复现，不能直接伪填常量切线。
- [ ] 接线性 HDR 场景缓冲与固定曝光/色调映射/显示编码，UI 在正确阶段合成，不跟随场景曝光变暗。
  沿用正式 `render::three_d`，只增加当前所需的明确 pass/资源依赖。
- [ ] 方向光的方向/颜色/照度，点光的位置/颜色/光强/range；按 `KHR_lights_punctual` 解释方向与单位。
  明确方向光不受平移影响、点光距离衰减与 range 边界、零强度、光源数上限和溢出诊断。
- [ ] Light 作者字段和导入都经领域校验；补颜色/类型等 Action、Inspector 与临时 Draft。
- [ ] `02-basic-lights.cell` 放置灰球、平面、方向光、两个不同色点光；对照单光与多光。

退出：光源编辑可见，CPU 公式与 GPU 线性输出对照成立；点光距离翻倍的衰减在 tone mapping 前测量。
本步可以先用确定性漫反射测试光照，完整 PBR 通过条件留在 S3。

### S3：标准 PBR、材质编辑与环境照明

- [ ] 实现 glTF metallic-roughness BRDF：GGX、Fresnel、几何遮蔽、能量分配和数值稳定边界。
- [ ] 五类贴图完整消费：baseColor/emissive 的 sRGB 与其余数据贴图的 linear 分清；
  metallicRoughness 使用 B/G，AO 使用 R；normal scale、AO strength、UV/采样器/变换正确。
- [ ] 按贴图用途生成和选择 mip，检查远处闪烁与粗糙度变化；保留 Opaque/Mask/Blend、双面、Unlit 行为。
  透明排序继续标明当前近似和限制，不把透明交叠正确性等同于不透明 PBR。
- [ ] 使用新环境资源档案读取 HDR，生成可重建的漫反射/预过滤镜面环境和 BRDF 积分数据。
  天空背景与环境照明各自可控；同一固定 HDR、曝光、相机作为材质对照基线。
- [ ] 材质创建、参数/贴图修改通过正式资源 Action + Project Command，保留现有继承/实例覆盖/固定版本。
  Inspector 滑条、颜色和连续编辑先 Draft，确认一次事务，取消无作者变化。
- [ ] `03-pbr-materials.cell` 建 `Main.scene` 参数球、`TextureChannels.scene` 贴图对照、
  `BoomBox.scene` 真实模型、`AlphaAndNormals.scene` 边界样例。

退出：金属度/粗糙度梯度合理且有数值依据；五类贴图分别有可见与数值证据；
编辑、撤销/重做、保存重开后资源值与画面一致；曝光不会重复作用于场景或污染 Workbench UI。

### S4：MatCap 形体检查

- [ ] 实现由视空间法线驱动的 MatCap；自建象限调试图和柔和灰泥图，记录映射方向与色彩规则。
- [ ] 支持正式 MatCap Material 的创建/引用与参数编辑，使用现有资源与 Command 路径。
- [ ] 视口提供 PBR/MatCap 检查切换；覆盖只属于视图状态，离开后仍保留原材质、绑定和 Revision。
- [ ] `04-matcap.cell` 使用球、硬边零件、凹槽、负/非均匀缩放和双面样例。

退出：旋转相机与物体时高光方向符合映射；场景动态灯开关不改变 MatCap；切回 PBR 恢复原效果。
两个 Scene 或分屏视口的检查模式独立，切换不增加 dirty 或 Undo。

### S5：普通节点动画与播放控制

- [ ] 建立 `cell_3d` 的 Clip/typed track/节点绑定与纯采样；复用 `animation` 的通用曲线能力。
  稳定身份不能使用显示名称或可变数组下标；保留无轨道节点的 rest TRS 与完整祖先变换。
- [ ] 支持平移/旋转/缩放和三种插值；按规范处理旋转插值、CUBICSPLINE 切线/时长与结果归一化。
  校验关键帧单调时间、值长度、有限数、重复目标和资源预算。
- [ ] 一个 clip 统一 duration/循环，短通道在末值等待；不允许每个通道独立循环导致失步。
  明确非循环的终点、循环边界、seek、速度倍率与停止后的 rest pose。
- [ ] 建立按实例隔离的 PlaybackSession/SceneInstance；一次逻辑 tick 求值一次，多个视口只读同一姿态。
- [ ] 在既有 Workbench 内设计并实现紧凑播放控件：clip、播放/暂停、停止、单步、时间、循环与速度。
  播放状态走运行控制；默认 clip/autoplay 等作者配置走 Project Command。
- [ ] `05-node-animation.cell` 包含 BoxAnimated、InterpolationTest 与自建曲柄/连杆/滑块夹具。

退出：固定时间姿态正确；不同 dt 分段到同一时刻得到同一结果；暂停/seek/单步和两实例不同时间正确。
播放任意时长不修改 Scene Transform、不推进作者 Revision、不新增 Undo；停止不自动写回运行姿态。

### S6：骨骼动画与蒙皮

- [ ] 增加规范 Skin/Rig、joint/weight 顶点数据、inverse-bind 矩阵和 typed SkinBinding；迁移见第 5 节。
  声明支持的 JOINTS/WEIGHTS 集数、每顶点影响数与关节预算；超限明确拒绝，不静默裁骨骼。
- [ ] 先实现 CPU 参考姿态与蒙皮；覆盖非 joint 祖先、多 skin、缺省 inverse bind、mesh/joint 不同根路径。
  验证权重合法性、归一策略、完整节点身份、索引边界和零总权重处置。
- [ ] GPU 蒙皮接正式渲染，位置/法线/切线均随姿态；正确维护动态 bounds、选中轮廓及视口拾取所需投影。
  实例共享不可变几何/Clip，各自拥有 pose/scratch，禁止串帧和串实例。
- [ ] `06-skeletal-animation.cell` 先放 RiggedSimple，再放 Fox 的 Survey/Walk/Run 三段切换。
  另放两只 Fox，选择不同 clip/time，观察独立播放。

退出：已知时刻 CPU 蒙皮顶点/边界与 GPU 对照；两骨骼弯曲正确、Fox 无爆点/拉丝，暂停/重置稳定。
静态无 skin 模型保持原效果，负缩放、非法权重和旧格式读取有回归证据。

### S7：内燃机机械预演

- [ ] 先检查用户已有两份 Blender 源工程，保留原文件，导出到独立工作目录：
  `engine-animation/FourStrokeEngine.blend` 为动画候选；
  `engine-model-v2/FourStrokeEngine_Reference.blend` 为较新静态外观候选。
  本次只核对文件与 README，未检查 Blender 内部图或重新运行其历史验证。
- [ ] 先用旧动画工程验证烘焙/导入机械链路，再评估将运动接到较新静态模型所需的轴心、层级和轨道绑定。
  Blender 约束/驱动器烘焙成 glTF 节点 TRS；程序材质烘焙成可支持贴图，保留零件名和来源映射。
  不能假设 Shape Key、材质关键帧、Blender World、字体和约束可直接在 Cell 中运行。
  本轮单独导出“刚性机械零件 + 烘焙 TRS + 静态 core PBR”集合，排除气体 Shape Key 对象与材质动画轨道；
  必须保留的示意物先明确冻结成静态几何/材质，移除未支持轨道。所有省略/冻结项写入转换损失报告，
  不能给导入器放行并静默忽略 Morph，否则它仍应按支持档案拒绝整个不支持来源。
- [ ] `07-engine-courseware.cell` 使用剖面外壳、缸体、活塞、连杆、曲轴和气门，
  设固定总览/近景，利用 S3 的金属/陶瓷材质和基础光照检查形体。
- [ ] 曲轴两圈对应四冲程；先沿用现有动画 README 的 7 秒/720° 教学周期，导出后重新核对。
  当前时间、曲轴角度和进气/压缩/做功/排气提示读取同一运行时钟；不宣称真实发动机 RPM 或物理仿真。
- [ ] 支持 0°、180°、360°、540° 阶段定位及 720° 接缝检查；记录连杆两端、活塞位置和气门相位。
  阶段提示使用现有 UI 组合能力，不为课件另造编辑器外壳或作品存储。

退出：命名零件可选、运动连接不断裂、循环不跳变、拖动时间不会破坏联动；机械基线通过数值与目视复核。
骨骼能力仍由 S6 单独证明，刚性发动机运动不充当蒙皮验收。

### S8：Mac / WebGPU 综合验收与交付

- [ ] 用正式 `cell_editor_desktop` 逐个打开七个项目，执行报告中的操作，而非只运行独立示例 renderer。
- [ ] 交叉覆盖导入、材质/灯光编辑、动画播放、MatCap、多实例、多文档/分屏、切换/关闭/重开。
- [ ] 每种作者编辑验证 GUI 与无窗口 Command 等价、Draft/确认/取消、只读/旧 Revision 拒绝、
  Undo/Redo、保存重开、失败保持旧成功状态、迟到 Applied 仍被消费。
- [ ] 固定窗口/视口尺寸、相机、资源版本、光照/曝光和时间，采集 Mac Metal 与 WebGPU 回读/截图；动画另录短视频。
- [ ] 记录实际 Mac 型号、芯片、系统、分辨率、GPU 后端、构建配置、提交、资源 hash；
  统计导入耗时、首次可见时间、内存和稳定播放帧时间，列出失败与尚未验证项。
- [ ] 同步 README、支持档案和实施记录；每个可解释阶段完成相应提交，最终交付项目目录与一页索引。

退出：用户能按索引打开案例、看到说明和相应效果；报告中的通过项有实际证据，待验项明确显示待验。

## 5. 架构所有权与格式迁移

严格遵守[输入、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)。

| 所有者 | 本轮新增职责 | 禁止变成的职责 |
| --- | --- | --- |
| `cell_3d` | 规范 Model/Material/Light/Clip/Skin、校验、CPU 采样与派生姿态合同 | UI、GPU、文件读取、第二份项目历史 |
| `cell_3d_tools` | glTF/HDR 来源转换、预算、稳定 locator、资源候选和损失报告 | 直接写 Catalog/Head、读取 Widget |
| `scene_editor` | 领域 Action/Adapter、引用/Diff、候选校验、授权作者快照 | 复制 Project 作者正文、自己管理持久 Undo |
| `render::three_d` | 几何/纹理/光源上传、PBR/MatCap、GPU 蒙皮、HDR 合成 | 持有作者时钟、修改作品、直接查询磁盘/Project |
| `animation` / 运行控制 | 可复用曲线与运行控制合同；按实例组织 playback | 重新引入旧骨骼来源 IO，运行时读取 Widget 状态 |
| `app/cell_editor` / 窄 Host | 组合 Provider、输入意图、播放/属性 UI、Mac 来源句柄和验收入口 | 另造 GUI 专属写入、让正式模块反向依赖 app |

作者资源、初始 Transform、默认播放配置由 Project/Document 保存；运行时的 tick、当前 clip/time、
Pose、GPU 缓存是可重建实例状态。材料/灯光拖动只更新 Draft；确认经现有准备/执行端口一次事务。
播放、导航、视口 MatCap 不改作者资源。未来“应用当前姿态”必须是显式作品 Command。

| 迁移点 | 提议的兼容方式与回归 |
| --- | --- |
| Model v1 没有 skin/clip 字段，严格拒绝未知字段 | 为新增字段设计明确的新版本；旧字节继续可读；旧 Model 保持原 ID/几何，新增 Clip/Skin 采用明确资源或版本化子对象 |
| `SkinnedMeshRenderer.skin: Option<String>` 身份不完整 | 迁移到 Model + Revision/绑定策略 + 稳定 Skin local ID；无法解析的旧字符串给出诊断，不按同名对象猜测 |
| 旧 Light 强度没有完整物理单位合同 | 保存旧解释或提供显式迁移映射；禁止把旧 `1.0` 静默解释成新的物理量而改变画面 |
| Texture v1 是 RGBA8 | HDR 原始字节/环境设置使用明确新档案，预过滤 GPU 数据是派生缓存；禁止量化到 RGBA8 后宣称保留 HDR |
| 来源 sidecar 增加 clip/skin/light | 旧 Model/material locator 和身份保持；新增稳定身份；来源变更冲突维持现有规则，不冒充自动重导入支持 |

S1 先固定映射与错误语义，S2/S3/S5/S6 随能力实现各自迁移。任何持久升级经统一项目迁移/版本屏障，
提交前和重开时检查同一不变量；失败保留之前成功的资源图和已确认修改。具体新版本号在核对当前格式后确定，
不在尚未实现的文档中预占版本或引入平行 Project 格式。

## 6. 测试资源与下载计划

本次已核对下列官方说明、模型结构和下载入口，**尚未下载二进制资源**。
实施时按阶段下载并锁定来源 commit/SHA256，运行 validator 和 Cell 导入核验；网页或 `.gltf` 声明不能代替 GLB 验证。

| 阶段 | 资源与官方说明 | 测什么 | 当前许可记录 |
| --- | --- | --- | --- |
| S1/S2 | 项目自建小模型、灰球/地面/方向光/点光 | 包装等价、轴向、法线、强度、距离、异常来源 | 项目自有；保留生成参数 |
| S3 | [MetalRoughSpheresNoTextures](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/MetalRoughSpheresNoTextures/README.md) | metallic/roughness 因子阵列 | CC0；Krill Gavrilov / Open CASCADE 说明 |
| S3 | [BoomBox](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/BoomBox/README.md) | baseColor、MR、normal、AO、emissive 五类贴图 | Microsoft，CC0 |
| S3 | [Studio Small 09](https://polyhaven.com/a/studio_small_09) | 1K HDR 环境漫反射/镜面反射 | Sergej Majboroda / Poly Haven，CC0 |
| S4 | 自建 256–512px 象限/灰泥 MatCap | 法线方向、相机空间、灯光独立性 | 项目自有 |
| S5 | [BoxAnimated](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/BoxAnimated/README.md) | 单 clip 的平移/旋转，长度不同通道同步 | Cesium，CC BY 4.0 |
| S5 | [InterpolationTest](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/InterpolationTest/README.md) | TRS × 三种插值，共 9 clips | Khronos，CC0 |
| S6 | [RiggedSimple](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/RiggedSimple/README.md) | 1 skin、2 joints、1 clip | Cesium，CC BY 4.0 |
| S6 | [Fox](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/Fox/README.md) | 24 joints，Survey/Walk/Run，多实例 | 模型 CC0；rig/animation 与转换部分 CC BY 4.0，逐项保留署名 |
| S7 | 用户现有发动机源工程 + 自建刚性夹具 | 轴心、TRS 烘焙、机械相位、材质导出 | 保留来源记录，原文件不覆盖 |
| 后续 Morph | [AnimatedMorphCube](https://github.com/KhronosGroup/glTF-Sample-Assets/blob/main/Models/AnimatedMorphCube/README.md) | 2 morph targets 与 weights 动画；不用于骨骼证明 | Microsoft，CC0 |

Khronos 模型的 GLB 下载位置是对应目录下的 `glTF-Binary/<模型名>.glb`，例如
[BoomBox.glb](https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/main/Models/BoomBox/glTF-Binary/BoomBox.glb)。
其余目录依次为 `MetalRoughSpheresNoTextures`、`BoxAnimated`、`InterpolationTest`、`RiggedSimple`、`Fox`。
HDR 使用 [studio_small_09_1k.hdr](https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/1k/studio_small_09_1k.hdr)，
许可依据 [Poly Haven 资产许可](https://polyhaven.com/license)。正式 manifest 将 `main` 替换为固定 commit。

每条 manifest 保存：资源名、用途/案例、官方页面、固定下载 URL、作者、逐项许可证与署名、
日期、原始字节数/SHA256、转换工具/版本/参数、派生 hash、实际解析出的 mesh/skin/clip 数、导入报告路径。
CC0 同样留来源；CC BY 保存署名、许可链接和修改说明。损坏/异常夹具由自建小资源生成。

不采用一个复杂模型包办所有验收：例如 LightsPunctualLamp 当前只有点光且带额外材质扩展，
不适合证明方向光；发动机刚性运动不能证明骨骼；官网缩略图也不能作为逐像素基准。

## 7. 用户怎样打开并看到结果

建议交付目录 `exports/engine-courseware-acceptance/`，包含 `README.md`、总报告、`projects/`、`evidence/` 和 `sources/`。
`projects/` 下放七个真实 `.cell` 项目目录。源资源缓存和报告不直接写入项目内部的权威存储布局。
生成方式参考[现有正式 demo](../../app/cell_editor/src/scene_demo.rs)的资源导入、Command 编辑与保存流程。
该 demo 当前只创建双色立方体，不是通用案例生成器；直接调用 Provider 创建项目仍是既有
[EBC-2 生命周期收敛缺口](editor-boundary-adoption.md)。S1 新生成器与正式创建入口共用窄生命周期命令处理器，
不复制另一套创建业务；资源与场景全部经 Command 生成。生成脚本/小夹具可纳入源码，大模型、工程和证据保留在 `exports/`。

每个项目包含：

1. `Main.scene`：打开后即可观察主要案例；使用固定验收相机/视图预设，避免用户自己寻找模型。
2. 需要时追加独立 Scene，例如材质通道、边界法线、骨骼多实例；保留真实资源引用。
3. 可读实体/分组名，例如“PBR｜金属度 1｜粗糙度 0.2”“骨骼｜Fox｜Walk”。
4. 同级说明：测试目的、打开路径、对象位置、操作步骤、预期效果、实际结果、截图/录屏与日志链接。
5. 案例说明可在既有 Workbench 信息区域显示；不假设已有 3D 文字或另建复杂验收面板。

例如 `06-skeletal-animation.cell` 的可操作验收：

| 操作 | 预期可见结果 | 同时记录的证据 |
| --- | --- | --- |
| 打开 `Main.scene` | 左侧两骨骼模型，右侧 Fox，名称清楚 | 实际打开截图、资源/clip 清单 |
| 播放 RiggedSimple | 关节连续弯曲，网格不撕裂 | 固定时间的 CPU/GPU 顶点差 |
| Fox 切换 Survey / Walk / Run | 三种动作可区分，时间回到明确定义位置 | 短录屏与当前 clip/time |
| 暂停、拖到 0.5 秒、单步 | 暂停稳定；seek 可重现；只推进一个规定步长 | pose hash/边界/时间断言 |
| 打开双实例 Scene | 两只 Fox 按各自 clip/time 播放 | 两实例隔离断言与截图 |
| 停止、保存、重开 | 作者配置和资源保留；没有将中间 Pose 写进初始 Transform | Revision/Undo/重开对照 |

报告状态只有“通过 / 失败 / 待验 / 环境阻塞”，按自动化、GPU、原生交互、目视四列分别记录。
截图需连接到案例和实际提交，不能以编译成功代替可见验收。

## 8. 验证层次、数值标准与运行规则

| 层次 | 必要覆盖 | 判据 |
| --- | --- | --- |
| 导入/格式 | 合法与异常 accessor、索引、图片、扩展、节点/skin/clip 预算；旧字节 | 等价资源、完整身份和稳定错误；失败零部分发布 |
| Project | 每项资源/组件编辑、批量导入、冲突、只读、撤销/保存/重开 | 同一 Command 结果和完整 Diff；Draft 期间正文/Revision/Undo 不变 |
| CPU 数值 | BRDF/衰减、TRS/插值、skin 矩阵/顶点、机械连接点 | 独立公式或手算夹具；按量纲固定误差，禁止用被测输出自己生成真值 |
| Metal GPU | 通道/色彩、灯光/PBR/MatCap、蒙皮、HDR/显示 | 小夹具像素回读 + CPU 对照；固定时间/相机/曝光 |
| 原生应用 | 文件选择/导入、参数 Draft、播放/seek、分屏切换、重开 | 实际 Cell Editor 操作证据；无旧对象误写、无运行态污染作品 |
| 画面 | 金属与粗糙变化、法线、MatCap、机械/骨骼运动 | 固定截图及录屏人工检查；记录已知透明排序/无阴影等限制 |

初始数值目标：单位尺度夹具的变换/蒙皮位置误差不高于 `1e-4`，旋转比较角误差而非四元数符号；
未抗锯齿的纯色贴图对照容许每通道 `2/255`；HDR 光照用绝对与相对误差组合，避免暗部相对误差失真。
S1/S2 在独立参考和实际 Metal 精度上冻结各案例阈值、采样区与依据，再建立图像基线；
不得为隐藏失败临时放宽阈值。复杂模型画面不与官网缩略图逐像素比较。

动画采样覆盖 `0`、关键帧、区间中点、`duration`、边界前后、越界 clamp/loop；
同一目标时间比较不同 dt 分段，多视口不能把播放推进两次。运行十个循环后作者状态仍应完全不变。

性能先在 S1 记录实际 Mac 基线，并冻结三角形、贴图、灯光、关节、实例和视口预算。
建议将固定验收场景稳定交互的 p95 帧时间 `≤16.7 ms` 作为目标，区分首次编译/上传和稳定播放；
是否达到由实际场景负载和测量结果决定，不能在未测机型/负载时承诺 60 fps。

构建前读取 `rust-toolchain.toml` / `Cargo.lock`，运行
[环境检查](validation-matrix.md)确认 LFS 字体实体化。受影响 Rust 包用 `--locked`，不升级依赖。
入口按阶段选择，不要求每个小提交重复整套测试：

```bash
python3 scripts/check_environment.py
cargo fmt --all -- --check
cargo test --locked -p cell_3d -p cell_3d_tools -p scene_editor
cargo test --locked -p render --test static_scene_gpu
cargo test --locked -p cell_editor
cargo check --locked -p cell_editor --bin cell_editor_desktop
cargo run --locked -p cell_editor --bin cell_editor_desktop
python3 scripts/check_docs.py
git diff --check
```

S5 若修改通用曲线再测 `animation`；新增跨 crate 边同步依赖理由与检查器，综合阶段按实际影响执行
Mac workspace/all-targets 门禁，并增加 wasm32 编译与 WebGPU 测试入口。CPU 与 GPU 新用例在现有正式测试入口扩展，必要时分成有明确用途的新测试文件。
本轮平台门禁覆盖 Mac Metal 与 WebGPU/wasm32；共享模块仍遵守平台 Adapter 边界，Windows/Linux 状态明确标为未验。

参考语义：[glTF 2.0 规范](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html)、
[KHR_lights_punctual](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_lights_punctual/README.md)、
[Khronos Validator](https://github.com/KhronosGroup/glTF-Validator)。

## 9. 审阅后如何推进

建议采用表中的 S1 → S8 顺序；资源/快照接口固定后，PBR 渲染与节点动画内核可分工并行，
但同一公共格式、`resource_snapshot.rs` 或 shader 布局只由一个负责人修改。
新增材质/灯光/播放控件先给出沿用深色 Workbench 的小范围视觉与交互设计，再进入代码实现。

每阶段交付：变更说明、一个可打开项目增量、资源来源清单、自动化与 Mac/Web 运行证据、
截图/动画录屏、未解决项和对应提交。失败先分类并保留复现；阶段不因“已写代码”自动完成。
已批准 **8 步顺序、IBL 纳入基础 PBR、阴影和 Morph 后置、先交机械预演**，用户在最终交付时统一验收。
