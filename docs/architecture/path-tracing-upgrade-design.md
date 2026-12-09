# Cell 可选光追与渲染工作台升级设计

日期：2026-10-05。状态：**已授权按阶段实施；交互原型已形成，实施状态另记**。
源码基线：`raytrace` 分支 `e8107a92799405347841bb7e232327ca6aa804fb`；开始审计时工作树干净。
逐阶段文件范围、依赖、提交边界和验收见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-plan-2026-10-05.md)。

## 1 目标与建议

将 Arena 中已能运行的路径追踪提升为整个 Cell 可选的渲染能力：同一套核心服务于交互预览、
材质预览、模型和场景缩略图、批量图标、无窗口出图以及纹理烘焙。继续使用 wgpu Compute 与
软件 BVH，先完善正确性、资源布局和调度；硬件 ray query、完整 wavefront 管线另行评估。

建议采用以下边界：

1. 在正式 `render` 中增加默认关闭的 `pathtrace` feature；Arena 变为它的演示调用方。
2. 光栅与光追读取同一份三维作者资源、材质和冻结场景；保留现有光栅、UI、Gaussian、Effect 的正式入口。
3. 扩展现有 `MaterialModel::Pbr`，覆盖 DropMesh 参考中的材质层；材质数据和编辑能力始终可用。
4. 重组演示界面为“资源与层级／视口／对象、场景、输出”，提供完整的 8 灯组和 8 展示方案。
5. 用可保存的渲染配方连接 GUI 与无窗口作业；烘焙共享追踪核心，另设 UV 表面采样与作品发布流程。

这里的“追平”指明确列出的材质、预设和出图能力及其验收，不以控件数量、shader 分支存在或
单张好看的结果图作为完成标准。高级材质列入本计划，分阶段交付；未完成的项目明确显示状态。

## 2 当前事实与需要修正的假设

| 范围 | 当前源码事实 | 方案影响 |
| --- | --- | --- |
| 依赖 | Rust 1.99.0，锁定 wgpu/naga 30.0.1 | 本次不顺带升级工具链或依赖 |
| 光追 | 独立 Arena workspace；BLAS/TLAS、近先遍历、阴影 any-hit、GGX VNDF、NEE/MIS、HDR 重要性采样已存在 | 提升和改进已有实现，保留回退与对照 |
| 生命周期 | 完整帧发布、GPU 完成再交换、epoch、取消、CPU OIDN、headless 已存在 | 这些合同带入正式模块 |
| GPU 限制 | GUI bootstrap 和 Arena headless 均请求 downlevel limits，storage buffer 为 4 | 4 是当前请求档案；新增 8 槽必须改设备协商，不能只改 shader |
| 画质 | LOD0、预览贴图默认最大边 512；guide 是首样本中心射线 RGB8／oct16 | 首先解决采样与滤波一致性，单纯增加 SPP 无法恢复丢失的细节 |
| 几何 | 三角形展开为 288 bytes；BVH2 使用最长轴中位数划分 | 索引化／冷热数据分离与 SAH 有明确优化对象 |
| 材质 | PBR 基础因子与五贴图；另有 Unlit、MatCap；正式 Texture 为 RGBA8 | 新材质、HDR 环境和 HDR 烘焙须扩展正式资源能力 |
| 作者操作 | `ThreeDResourceAdapter` 暂无材质参数语义操作；Scene 的材质操作只修改引用 | 新增同一套 GUI、Agent、CLI 可调用的材质 Command |
| 正式渲染 | 已有 `DisplayRequest`、`ResolvedRenderPlan`、DeviceResources、分帧上传和 ExternalImage | 接入现有合同，不把早期完整 Render Graph 提案当作已实现 API |
| 本地素材 | 78 GLB、21 glTF、68 HDR、0 EXR；按当前规则仅 21 GLB 通过元数据预检 | “发现资源”与“可以渲染”分开；场景支持需要导入、材质及预算共同升级 |

事实入口：Arena README（`../../arena/raytrace/README.md`）、[几何准备](../../render/src/pathtrace/prepare.rs)、
追踪 shader（`../../render/src/pathtrace/shaders/trace.wgsl`）、[设备初始化](../../render/src/core/bootstrap.rs)、
headless（`../../arena/raytrace/src/bin/headless.rs`）、[材质格式](../../three_d/src/asset/material.rs)、
[资源 Adapter](../../editor/scene/src/resource_adapter.rs)、[显示策略](../../render/docs/view-policies.md)。

DropMesh shader 参考来自用户指定的本机研究归档，采集于 2026-09-23。设计提案轮核对了完整展开
的 shader 与宿主；后续于 2026-10-05 用 Computer Use 操作用户已打开的 Chrome，核对了当前
灯组、展示、材质和输出界面，见[交互原型与现场记录](../../design/products/raytrace-workbench/README.md)。
其 shader 中普通贴图同样使用 LOD0；BVH 构建器 WASM 内部启发式尚未证实。
不把这些部分写成已确认的优势，也不由静态源码推断 FPS。

## 3 正式模块与可选特性

### 3.1 所有权

| 层 | 计划职责 | 不进入这一层的内容 |
| --- | --- | --- |
| `cell_3d` | 材质与贴图语义、HDR 格式、渲染配方和烘焙描述、纯校验 | GPU 对象、Widget、项目 I/O |
| `cell_3d_tools` | 有预算的来源解析、材质扩展映射、mip、环境解码、UV 与烘焙几何准备 | 擅自发布项目或修改来源 |
| `render::pathtrace` | 冻结输入、加速结构、GPU 场景、BSDF／积分器、累积、guide、作业状态 | 文件选择、目录扫描、ProjectSession、窗口状态 |
| `render::core` | 设备能力协商、资源预算、提交保活、完成通知与计算工作准入 | 材质作者状态、作品历史 |
| `render` 的显示输出层 | 场景 HDR 的降噪、曝光、色调映射、Bloom、readback 合同 | 对 EUI 文字和控件执行场景后处理 |
| `editor/scene`、`editor/resources` | 材质与配方 Adapter、授权资源读取、烘焙候选与正式发布 | 自建第二个 Project 权威 |
| `frontend/scene_view`、`frontend/asset_preview` | 渲染请求、进度、预览和缩略图策略 | GPU device 创建、项目提交业务规则 |
| app／Arena／CLI Host | 组合、输入适配、任务调度、输出目的地、事件／poll 驱动 | 复制一份光追算法 |

核心先落为 `render::pathtrace`，不为这次接入拆出新的 GPU 底座 crate。`render` 当前仍依赖 EUI；
“无窗口”表示无需创建 Window／Surface／Widget 来执行作业，不宣称依赖树已经完全没有 EUI。
正式模块不得反向依赖 `arena/raytrace`。

### 3.2 Feature 与能力分离

拟增加以下 feature，名字在 RT1 冻结：

| 位置 | feature | 用途 |
| --- | --- | --- |
| `render` | `pathtrace` | 编译光追核心，默认关闭 |
| `render` | `pathtrace-denoise-oidn` | 依赖 `pathtrace`，Native OIDN 窄适配；动态库缺失有明确结果 |
| `render` | `pathtrace-bake` | 依赖 `pathtrace`，UV 采样和烘焙输出 |
| 使用方 frontend／`cell_editor` | 同名转发 | 只向实际使用该能力的依赖转发 |
| Arena | 显式启用 `pathtrace` | 引用正式实现；短期可保留独立 workspace，但不再持有算法副本 |

三个问题分别解析：**是否编译能力 → 设备是否支持 → 本次作业是否选用**。
编译开启不自动把所有视口和缩略图切到光追；默认仍沿用原有光栅策略。
材质 schema、命令、资源引用及保存重开不受上述 feature 限制。

设备请求引入 required／preferred 档案：基础应用保持当前要求；增强光追优先请求 8 storage，
不足时使用 4 槽打包布局，或报告该作业明确不受支持。两种布局共用算法与材质语义，测试同一场景。
同时核对 binding size、总 buffer size、workgroup、纹理尺寸与格式；8 槽本身不是速度保证。
WebGL 路径不承诺 compute 光追；WebGPU 与 Native 分别验收。后台 GPU 作业仍需要可用 GPU。

光栅降级保留参数并展示原因；最终导出默认要求满足所选能力，不能悄悄用近似材质生成“最终质量”。
不支持的 Gaussian／Effect／动态变形继续由现有光栅入口运行；光追按冻结场景能力报告拒绝或
接受用户明确选择的近似。播放和暂停的原有行为不能因切换渲染模式而改变。
设备启动时收集已编译、启动策略允许的后端所需 required／preferred，得到固定的
`ResolvedDeviceProfile`；不请求设备所有最大能力。开启光追构建时可预协商 8 槽，视口仍默认光栅。
运行时只在已获能力内切换；未请求到 8 槽则明确使用 4 槽，改变设备档案需要重启宿主，不能偷偷
新建另一设备绕过预算。`eui_winit` 接受通用 GPU 请求和作业接口，不依赖名为光追的业务类型。

### 3.3 同设备与后台调度

延续 [DeviceResources](../../render/docs/device-resources.md) 的唯一设备域、consumer lease、
预算、FramePins 与 `submit_tracked`。UI、缩略图和烘焙共用该设备，不为每张缩略图创建设备。
独立 CLI 自己创建一个设备域。

将现有有界 `RenderJob` 纳入共享的计算工作准入，区分交互预览、可见缩略图、后台批量与烘焙。
CPU 准备、上传额度、GPU 执行批次、读回和内存额度分别记账；现有上传预算不冒充 GPU 毫秒预算。
优先级加公平轮转，后台避免饿死；一次 dispatch 已提交后不能抢占，用有限批次界定取消延迟。
当前缩略图等待整台设备无在途任务的准入条件须一起调整，否则持续光追会使缩略图长期无法执行。
核心只准备并编码有限工作、消费指定完成结果；poll、encoder 提交和全设备准入由 Host 统一持有。

Host 在无 surface、窗口最小化和停止绘制时仍消费完成回执。CLI 复用作业状态机并驱动 poll；
不依赖成功 acquire surface 后才执行的 UI 编码回调。销毁／device loss 按现有域合同退休资源。
过期预览可保留显示，但旧 epoch 的降噪、读回或 GPU 完成不得覆盖新作业。
正式视图额外携带 Project／Asset／Revision、Pose、相机、view generation 与拾取映射身份。
旧完整图显示期间，不能把新相机的 Gizmo／拾取当作该图的事实；确认编辑以当前授权 Snapshot
和 Draft 为准，画面就绪状态应可见。

## 4 画质与核心算法升级

| 顺序 | 具体工作 | 完成判据 |
| --- | --- | --- |
| 1 | 分开测 CPU 准备、BVH、上传、GPU、首张完整图、OIDN、回读与编码；支持时使用 GPU timestamp | 同一输入有可复现分段数据；没有 timestamp 时明确统计口径 |
| 2 | beauty 实际采样同时产出 albedo／normal，使用相同 jitter、coverage、滤波、计数和 epoch；浮点累积 guide | 薄边、Mask、Blend、法线边缘与透明导出对照通过；保留 `cleanAux=false`，直到独立证明预滤条件 |
| 3 | 纹理用途正确的 mip、可选原图／预览分辨率；primary ray footprint 起步，再覆盖粗糙反射 | 细纹理缩小不闪烁、法线 mip 与 alpha coverage 正确；不再把 512 缩图当最终材质输入 |
| 4 | 统一 BSDF `eval/sample/pdf`；用视角 Fresnel 和能量估计分配采样概率；校正漫反射与镜面能量 | 白炉、粗糙度／金属度网格、掠射角与多 seed 统计通过 |
| 5 | 在现有 NEE/MIS 上改进环境／灯光 PMF、发光纹理权重、HDR 分布；保留 delta 与面积到立体角转换 | sample 与命中 PDF 来自同一分布；黑 HDR、小亮灯、发光 Mask 无系统偏差 |
| 6 | 先改 binned SAH，再比较索引几何与求交位置／属性分离；每项独立开关对照 | 测构建、遍历、驻留、上传；保留 UV seam、切线、emitter 和三角形身份 |
| 7 | 有数据支持时增加 BVH4、有限 pipeline 特化、TLAS refit；拓扑变化 rebuild | 4／8 槽和 BVH2／4 结果一致；refit 同步灯面积／PMF，质量退化可 rebuild |

BSDF 首版保留当前 **返回 f、积分器乘 abs(cos)** 的合同。DropMesh 的相关函数返回 fcos；
借鉴时必须转换接口，不能重复乘余弦。当前源码没有已证实的漏乘余弦缺陷。
采样概率与物理层权重是不同量；增加 lobe 时保持完整混合 PDF、delta 标记、介质状态和 RR 一致。

继续采用有限批次的 megakernel。按实测时长调整批大小，保留完整新图发布与交互低分辨率预览；
停止交互后逐步恢复正式分辨率。pipeline 结构变体有上限并异步预热，普通滑块只更新数据。
更换相机、曝光、材质因子、纹理、实例与拓扑各有失效表；曝光／色调映射不重置线性采样。

OIDN 先保留已工作的 CPU worker。再评估官方 Native GPU 后端的端到端收益，包含传输与同步；
任何 wgpu／Metal 互操作放入窄适配器并计入资源生命周期。WebGPU 降噪单列适配阶段，未通过前
提供原始累计图和明确状态；DropMesh 的 33 个生成模板不是可直接接入的完整 SDK。
guide 法线使用明确坐标系，背景为零；多样本平均保留边缘信息，不以归一化平均法线掩盖覆盖差异。

## 5 一份材质数据服务两种渲染

### 5.1 作者模型与参数

保留 `Pbr`、`Unlit`、`MatCap` 及现有字段；在 Pbr 增加有类型、可省略且缺省中性的扩展块。
渲染端生成统一语义的 `ResolvedSurfaceMaterial`；F0、吸收系数、采样概率和 GPU 布局是派生值。
以下是本次应实现的能力清单，控件范围与硬校验由参数规格冻结，不直接复制 Three.js 的数值单位。

| 组 | 参数与贴图 | 缺省／实现要求 | 阶段 |
| --- | --- | --- | --- |
| 基础 PBR | base color、metallic、roughness、normal、AO、emission、alpha；新增 diffuse roughness | 保留已有含义；AO 不重复乘真实间接光；roughness=0 明确 delta 策略 | RT3／RT5 |
| 镜面与 Fresnel | IOR、specular weight／color、相应图 | 缺省 IOR 1.5、weight 1、白色；F0 从 IOR 派生 | RT5／RT6 |
| 玻璃与透射 | transmission weight／color／map、thin-walled、折射／反射 | weight=0；Alpha coverage 与透射分开；TIR、出入界面、eta 与法线一致 | RT6 |
| 吸收与介质 | attenuation color、参考距离／厚度（米）、介质标识；后续散射和相函数 | 无吸收显式关闭，不写 Infinity；嵌套介质有栈预算与错误策略 | RT6／RT7 |
| 清漆 | weight、roughness、IOR、tint、独立 normal／map | weight=0；对下层正确衰减，保持能量分配 | RT6 |
| 各向异性 | strength、rotation、方向／强度图 | strength=0；切线基、镜像 UV 和负缩放一致 | RT6 |
| Fuzz／Sheen | weight、color、roughness、贴图 | weight=0；明确 glTF sheen 到所选模型的映射误差 | RT7 |
| 薄膜与色散 | film weight／IOR／厚度（nm）／map；dispersion 参数 | weight=0；RGB 薄膜与波长色散分开命名和验收 | RT7 |
| SSS 与漫透射 | weight、albedo、RGB radius／平均自由程（米）、计算档案 | weight=0；薄片漫透射、表面近似和体内随机游走分别报告 | RT7 |
| 几何着色 | bevel 半径／采样数、displacement height／scale／subdivision 预算 | 倒角仅改变着色法线；置换生成派生几何后更新 BVH 与 bounds | RT7 |
| 贴图与程序输入 | 各槽启用／替换／移除、UV0–3、transform、sampler；分批接入程序纹理和投影 | 稳定 slot ID、明确色彩／数据通道；不静默吞掉未知程序网络 | RT5／RT7 |

镜面、透射、清漆先满足日常产品材质；完整参考能力在 RT7 验收后才标注完成。
SSS／介质、色散、置换是独立子阶段，不用一项“高级材质”笼统宣称全部支持。
物理语义参考 [OpenPBR Surface](https://academysoftwarefoundation.github.io/OpenPBR/)，实现逐项固定档案；
不在本计划中宣称完整 OpenPBR 认证或所有 DCC 材质的无损互换。

### 5.2 格式与现有作品

本节的当前格式合同以 2026-10-13 更新的[格式基线](format-baseline.md)为准：
移除格式代际标记，保留明确格式身份、版本 1 与完整正文校验。
本提案对当前 v1 PBR 做增量扩展，不改变现有字段意义：缺少新块表示扩展关闭，中性块省略编码。
`serde(default)` 只用于扩展 DTO；格式身份与版本不补默认，继续拒绝未知字段，旧文件不受支持。
新文件使用非中性扩展时，旧二进制会明确拒绝；关闭光追的新二进制仍能完整读写全部字段。

不恢复旧 decoder、迁移菜单或 LegacyPbr。若实现发现必须改变既有字段单位、Alpha 含义或原有
纹理编码语义，须将该变更单列评审；不能藏在默认值中。新增 HDR texel 格式保留现有 RGBA8
语义，建议增加线性 `Rgba16Float`，并同步修改字节数／对齐／有限值校验、解码、预览和 GPU 上传，
不能让旧的每像素 4 字节路径误读浮点数据。渲染配方、烘焙资源等新 envelope 纳入格式登记、
严格解析与预算；默认中性往返和 feature-off 往返均为门禁。

### 5.3 导入与作者操作

glTF 分批接入 `emissive_strength`、`ior`、`specular`、`transmission`、`volume`、`clearcoat`、
`anisotropy`、`iridescence`、`sheen`、`diffuse_transmission`。按官方扩展的通道、缺省与单位转换，
包括 IOR=0 的特殊语义；不得简单夹成 1。保留 required 拒绝／optional 损失报告，补充
Exact／Approximate／Unsupported 结果。来源转换脚本不删除扩展以制造“导入成功”。

扩展纹理角色与预算、ResourceDemand、依赖遍历、授权读取、语义 Diff、复制重绑及保存重开。
RGBE／EXR 解码为有预算的线性浮点输入；正式 HDR 环境与烘焙输出使用有类型的浮点格式，
不先转换到 RGBA8 丢掉动态范围。图像解码复用已有能力，原始来源保持只读。

新增材质参数、纹理绑定、渲染配方和烘焙应用的稳定语义操作。连续编辑走 Input 意图 → Draft →
一次 Project Command／Transaction，取消不改作者状态；保留完整身份、读取基线、权限与迟到回执。
具体合同见[输入与作品权威](editor-interaction-command-contract.md)。

光栅保持中性材质原路径，逐项加入已验证的镜面／清漆等近似。每项不支持的 lobe 都关联材质
AssetId／Revision 给出原因；不能静默丢参数。光追算法改进的画面变化与原有光栅回归分开验收。

## 6 演示工作台与出图配方

### 6.1 界面组织

```text
顶栏  资源选择／打开  配方  光栅｜光追｜分屏  开始／暂停／取消  导出
左栏  模型｜场景｜环境资源库     场景层级与选择
中间  同一相机的视口             聚焦／视角／投影／网格
右栏  对象：材质／几何
      场景：环境／工作室灯组／展示构件
      输出：相机／质量／降噪／色彩／后处理／图像或烘焙
底栏  当前阶段、SPP、尺寸、已完成耗时、能力提示；展开查看详细诊断
```

沿用 EUI／eui_components、现有图标系统和属性控件，优先复用搜索选择、树、折叠组与数值输入。
常用参数置顶，高级参数折叠；参数有名称、单位、恢复默认和键盘操作，颜色不单独承担状态含义。
保持搜索／滚动／选择状态，异步加载可取消，失败恢复原选择与上一张有效完整图。
视口导航经统一 Input 意图；作品字段用 Draft，预览参数与个人面板偏好不进入作者历史。

模型模式默认拟合相机并允许产品舞台；场景模式默认保留源相机和原布光，不自动套展示台。
资源卡显示类型、来源、预算与不可用原因；通过显式清单分类，不能只凭 `scene.glb` 文件名猜类型。
补充外部 glTF、多个源相机及配套环境的选择；大场景通过准备、预算和分块接入，不只抬高三角形上限。
分屏共享相机、作者材质、布光与显示变换；专属采样配置分开，差异与降级可见。

### 6.2 环境与灯光

| 控件 | 确切作用 |
| --- | --- |
| 环境照明启用 | HDR／EXR 参与间接照明和环境反射 |
| 显示环境背景 | 相机能否看见环境图；关闭后仍可保留照明与反射 |
| 接地天空盒 | 对可见环境做地面投影，另有捕获高度、半径、地面高度和中心；不改变照明分布 |
| 环境旋转／强度／色调 | 明确作用于照明；背景可选择跟随，特殊独立曝光显示为艺术控制 |
| 背景模式 | 环境、纯色、透明；透明导出有明确 coverage 与光学透射合同 |
| 工作室灯组启用 | 单独启用解析灯；可与环境组合，显示实际组合状态 |

“环境”和“工作室”分成两个页签，各自保存参数与启用状态。选灯组替换该预设生成的灯，
不隐式清空环境资源或场景原灯；原灯、预设灯的参与范围可选择。
这是对参考行为的明确调整：本地 DropMesh 源码在应用 rig 时会同时关闭环境与背景。

灯组按模型中心和尺寸生成，灯的色值转线性并校准 Cell 单位；先匹配布光结构和相对比例，
不把 Three.js intensity 数字直接当 Cell 光通量。每盏灯可编辑，编辑后显示“自定义”。

| 灯组 | 参考 ID | 构成 |
| --- | --- | --- |
| 经典三点柔光 | `softbox` | 主光、补光、轮廓光，3 矩形灯 |
| 蝶形美妆光 | `clamshell` | 3 矩形灯 |
| 双条产品高光 | `product` | 4 矩形灯 |
| 高调商业光 | `highKey` | 4 矩形灯 |
| 低调轮廓光 | `dramatic` | 3 矩形灯 |
| 伦勃朗侧光 | `rembrandt` | 3 矩形灯 |
| 分割侧光 | `split` | 3 矩形灯 |
| 柔和日光 | `daylight` | 1 方向灯、2 矩形灯 |

内置环境清单共 10 项：比萨庭院、中性棚拍、产品柔光棚、暖色客厅、工业仓库、自然保护区森林、
雪地晴空、河谷日出、威尼斯日落、无月夜景。后八项对应 Poly Haven 资产 ID：
`studio_small_09`、`lebombo`、`empty_warehouse_01`、`nature_reserve_forest`、`snowy_field`、
`spruit_sunrise`、`venice_sunset`、`moonless_golf`。

素材取得列入 RT2：从官方来源获取 1K HDR 预览和按需高分辨率文件，另取同源 EXR 验证；记录来源页、
下载 URL、许可、校验摘要、尺寸和颜色语义。Poly Haven 资产使用 [CC0](https://polyhaven.com/license)，
面板缩略图由本机生成。本机已有 `studio_small_09_2k.hdr` 可复用；`pisa`、`studio` 两项原始来源
尚未确认，追溯后再纳入分发，或明确标注替代素材。本轮未下载环境文件。

### 6.3 展示构件

| 方案 | 参考 ID | 组合 |
| --- | --- | --- |
| 无缝影棚 | `cyclorama` | 连续地面与弧形背景 |
| 拱形壁龛 | `arch-niche` | 地面、背板、拱门 |
| 转角影棚 | `corner-studio` | 地面、背墙、侧墙 |
| 光环展台 | `halo-stage` | 地面、圆台、光环 |
| 圆形展台 | `round-pedestal` | 圆台 |
| 方形展台 | `square-pedestal` | 圆角方台 |
| 双层圆台 | `tiered-pedestal` | 两层圆台 |
| 阶梯展台 | `stepped-pedestal` | 三层方台 |

使用 7 类可组合构件：floor、wall、round-pedestal、square-pedestal、arch、halo、cyclorama。
复用 Cell 已有网格生成能力；无正式入口的生成器放进正式几何准备层，Arena 只组合。
公共参数包括可见／锁定、尺寸／圆角、TRS、颜色／粗糙度／金属度，整体支持模型适配或世界尺寸、
旋转与偏移。修改预设生成物后保留用户参数，不因重新拟合相机再次覆盖。

透明地面投影是独立 shadow catcher 输出，普通地板不能替代它。真实展示构件与 catcher 默认互斥，
UI 明示并可撤销；背景透明、接触阴影、反射和 PNG 边缘分别验收。

### 6.4 配方与后处理

拟定 `RenderRecipe` 包括 source／scene／camera、灯光、环境、背景、stage、材质覆盖、质量、
输出尺寸／透明度／色彩，以及算法档案版本。Builtin 预设是初值；项目内保存配方走正式 Adapter。
项目依赖使用 AssetRef 与版本，界面标签或本机路径不能充当持久资源身份。
RT2 先导出供 CLI 使用的作业快照：外部文件路径仅为 locator，必须附内容摘要、导入 profile 与
依赖校验规则；读取时摘要不符则拒绝或显式重新冻结。其 envelope 建议为
`cell.render_job_snapshot`／baseline-1／v1，在 RT2 登记并严格验证。
RT5 的项目配方资源复用同一参数 DTO，另由项目身份和 Command 管理；导出快照不反写项目。

显示链路：线性 HDR 累积 → 可选降噪 → HDR Bloom → 曝光／显示变换 → 场景输出 → EUI 合成。
AgX、曝光、对比度、饱和度有固定顺序与默认值；保留原显示档作回归。
景深在相机射线采样中实现，焦距／焦点／光圈有单位；不能只加后处理模糊。
白模是临时材质覆盖。GTAO 属于光栅近似，不重复叠加到已计算间接光的光追结果。
屏幕输出遵守 [ExternalImage 颜色合同](../../render/README.md#外部-gpu-图像)；PNG 为约定的 straight alpha，
EXR／烘焙输出保留线性 HDR，不经过 tone map。透明玻璃单层 RGBA 无法对任意新背景重现折射，
导出需区分普通合成图与已经对固定背景渲染的结果。

## 7 缩略图 无窗口与烘焙

### 7.1 同一作业描述

GUI、缩略图和 CLI 都提交冻结的输入、配方、质量／内存／时间预算、种子、输出与取消令牌。
核心提供 prepare／advance／poll／collect 状态机，名称在 RT1 冻结；Host 决定事件循环和目的地。
这里的 poll 表示作业状态查询；实际 device poll 与 queue submit 归 Host，不从积分核心发起。
批量图标复用几何与贴图驻留，改变舞台、相机和灯组不重复加载整份来源。

复用现有 [Asset Preview 缩略图协议](../../frontend/asset_preview/README.md)。缓存键加入配方、
算法、材质／环境依赖、分辨率、色彩与降噪档案，保留授权、来源完整身份、版本和哈希验证。
失败或不支持按明确策略保留光栅缩略图；缓存不变成作品，不为后台创建第二个 ProjectSession。

### 7.2 烘焙定义

首批输出为 AO、直接／间接／组合漫反射辐照度；后续再加方向性 lightmap。明确辐照度 E 的
消费公式与单位，Lambert 漫反射按 baseColor × E／π 合成；不把 base color、相机曝光或镜面反射
烘进可重打光的 irradiance。选择组合光时须关闭对应实时重复贡献。

流程为：授权冻结依赖 → UV 图表与重叠校验 → 每 texel 的位置、几何／着色法线和覆盖率 →
共享追踪核心 → 合适的降噪 → chart 内扩边与 mip → 规范候选输出。使用现有合格 UV；
自动展开作为显式选项，评估有许可的库并固定版本。实例 lightmap 绑定包含 UV 集、atlas 区域与
来源几何／变换摘要，避免把某个实例的照明错误复用于所有共享材质实例。

没有 UV、重叠、非法变换、非有限值、显存或时长超限都返回具体诊断。AO 不因材质透明处理而
变成任意穿透；玻璃／薄片是否参与遮挡有明确档案。导出图片与正式项目资源是两种明确目的地。

正式发布必须完成 Texture／Bake 资源、必要依赖与 Scene 绑定的候选验证，再经 Project Command
提交。现有 `ImportCandidateGraph` 主要描述新资源，尚不能直接承诺“创建贴图＋修改已有 Scene”
一次 Undo；RT9 单列准备协议扩展，保证一个原子事务。输出准备失败、取消或版本冲突不写作品。
迟到 Applied 必须消费，未知写入结果先恢复，不能盲目重试。

## 8 参考依据与证据边界

Bevy Solari 作为补充学习对象。已核实 #25996 的 Alpha Mask、实例槽位／几何范围延后回收
与实际 CPU 回归执行；Cell 当前没有 ReSTIR／几何索引 history 的同等生产入口。
未来时域算法必须满足逻辑历史引用与 GPU 使用均结束后才复用的约束，预算及同帧删除创建
验收见[光追历史引用与 GPU 资源退休](path-tracing-temporal-resource-lifetime.md)。
本条补充未来设计边界，不将实验性硬件光追直接视为 Cell Metal／WebGPU 已支持能力。

- Cell 当前源码和相关 README 为事实；早期[现代三维渲染提案](three-d-rendering-system.md)只提供长期方向。
- 本机 DropMesh 归档：`/Volumes/App/AppAnatomy/extracted/compiled/webgpu-raytrace.shader.wgsl`，
  SHA256 `443dc21edf99637da8c628e24bec72e94d882095c2e2aae43f54023cb1a0b62b`；
  `host/webgpu-raytracer.js` 的 SHA256 为 `ed3574a3260e6c91d32cc4ced416c411186f38eba577c668744567a202fe71b3`。
- 预设与界面清单：同仓外归档的 `evidence/assets/I18nProvider.pretty.js`，环境约 76322 行、
  灯组 76412 行、展示方案 78910 行、应用灯组行为 88575 行。
- 本机素材目录：`/Volumes/App/Github/3d-demo-data`，本轮读取基线 `9149f69`；仅引用本机来源，
  产品分发按每份素材的来源与许可处理。
- 算法参考继续采用既有源码分析（`../../arena/raytrace/source-analysis.md`）中的 three-gpu-pathtracer／Cycles，
  以及 [OpenPBR](https://academysoftwarefoundation.github.io/OpenPBR/) 和 [OIDN RT 合同](https://www.openimagedenoise.org/documentation.html#rt)。
  DropMesh 的整体开源许可未确认，用于行为和算法结构研究；直接复用实现时追溯到明确许可的来源。

本文记录设计取舍；实施与验证结果按阶段追加，不由提案推断完成度。具体风险、回退与门禁见实施计划。
