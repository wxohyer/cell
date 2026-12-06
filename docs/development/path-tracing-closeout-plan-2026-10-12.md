# 光栅、可选光追与材质支持整体审查及收尾计划

日期：2026-10-12。审查基线：`raytrace`／`f33f4c28d2a8f1585bfebedb2e0f493684998861`，
另核对当前未提交的 V06a2.1 Project read-admission 改动。
本轮为源码、依赖、文档与既有运行证据审查，没有新增一轮 GPU 或界面验收。

本文件回应“尽快把这个长期分支收尾”的新要求，提出有限发布范围与实施顺序。
[原 RT0–RT9 计划](path-tracing-implementation-plan-2026-10-05.md)和原数值门继续保留；
本分支基础版交付不等于整个渲染器路线完成，后移需求不标成已实现或已验收。

用户已批准依次执行C0–C5，进度与实际证据见[收尾执行记录](path-tracing-closeout-status-2026-10-12.md)。

## 1 结论与建议的交付名称

现有正式光追核心、双 ABI、材质作者链和实际质量验证已有相当多成果。
主要问题已经转为产品范围与能力合同不清、普通视口接入不完整，以及验证计划存在循环依赖。
继续按“所有 RT0 缺口清零后才能向后推进”会持续产生预算、平台和完整材质证明的前置工作。

建议本分支交付为 **“可选光追核心与 RenderRecipe 出图基础版”**：

- 默认应用使用光栅；`pathtrace` 默认关闭，开启编译后也由用户显式选择渲染方式。
- 材质、贴图、配方、Command、Draft、保存和重开独立于光追 feature。
- 正式 RenderRecipe GUI 与单 Recipe CLI 使用同一光追核心与原作者参数。
- 当前材质子集必须有准确的支持域、实时近似说明和 Unsupported 原因。
- Mac／Metal 和 WebGPU 的已有入口按各自实际证据发布；其他平台保留待验状态。

普通 Model／Material／Scene 视口直接切换光追属于另一项产品承诺。
若本分支采用“整个 Cell 三维视口支持光追”的名称，必须将 `RT8-02` 纳入本版实现和验收，
不能用 Recipe 页面或 Arena 工作台代替。最快收尾方案先冻结 Recipe 基础版，再接统一视口。

## 2 为什么迟迟没有结束点

| 发现 | 已核对依据 | 对收尾的影响与处理 |
| --- | --- | --- |
| 原四版被压成一个总出口 | 原计划第1节分别交付 RT0–2、RT3–4、RT5–7、RT8–9 | 恢复发布批次；烘焙、批量图标和新高级模型保留为后续里程碑 |
| RT0 出现循环依赖 | 原计划允许并行，复杂室内等 RT5/6 后补；当前状态曾要求 RT0 全关后才做后续，RT0-04/A 又等待这些材料能力 | 按真实依赖调度；RT0 固定当前能力域的来源与门，不等待未来全部材质 |
| 主清单无法区分缺实现与缺证据 | 128条中121条为open、6条accepted_bounded、1条conditional | 保留原状态，新增本版归属、具体缺口类型与可检验退出条件；不计算完成百分比 |
| 验证按分支移动反复失效 | V05P 已完成原硬门、344候选矩阵、Native重开；V06a.1 又对原门复验 | 按生产组件、shader、输入、参考与平台摘要判断失效；文档或无关代码变更不重跑整套图像矩阵 |
| 预算证明持续扩散 | RT4-20～30 包括 callback、Weak、registry、loader、wrapper 等11项未证明边界 | 实际泄漏、超限、提前释放必须修；完整证明保留明确量词与Missing，不整包倒置成 RT0 所有功能的前置 |
| 当前说明混入历史首片结论 | 例如 path-tracing 文档早段仍写 Raster active clearcoat Unsupported，而当前 Raster shader 有清漆直接光和 IBL | 当前支持表成为唯一导航；历史结果保留日期，不能继续充当当前能力结论 |

与本机 `main` 的共同祖先为 `d37c991a`，本分支领先该本地引用139个提交，diff涉及1984个文件。
其中765个证据文件约25万新增文本行，另含测试／fixture与vendor；这不是1984个产品缺陷，
但说明应做一次集中的集成审查与收尾，继续延长分支会增加审阅和合并成本。
此数字只针对当前本地引用，未查询远端新状态。

## 3 框架边界与可选特性

推荐保持现有分层，不在收尾阶段再重写一套 renderer 或完整 Render Graph：

```mermaid
flowchart LR
    A[Project / Material / Recipe 作者权威] --> B[授权读取与冻结输入]
    B --> R[光栅 StaticSceneRenderer]
    B --> T[可选 pathtrace / RenderJob]
    H[App / frontend / CLI Host] --> D[共享 DeviceResources 与提交调度]
    D --> R
    D --> T
    R --> O[显示 / 外部图像合成]
    T --> O
    T --> E[Raw / PNG / EXR / 可选 Native OIDN]
```

两个后端可有不同派生布局和不同物理近似，统一的是作者来源、资源身份、设备与生命周期合同。
UI文字和控件不进入场景色调映射；关闭光追编译不删除作者数据或光栅能力。

| 层 | 当前／应保持的职责 | 收尾要求 |
| --- | --- | --- |
| `cell_3d`、Project、Domain Adapter | 唯一作者材质／配方、引用、命令、历史与保存 | feature-off 完整编辑与往返；不得为后端限制清零作者字段 |
| `cell_3d_tools`、授权 loader、`editor_resources` | 来源解析、保真报告、冻结资源和共享 CPU 准备 | 严格 required 扩展拒绝；optional 损失可见；Source identity 与预算失败保留 |
| `render::core` | 一个设备域、资源租约、在途保活、上传／计算调度、设备能力 | 模式切换不暗建第二设备；4/8槽选择、取消、迟到回执和关闭有界 |
| `render::three_d` | 正式光栅，直接光／IBL／阴影及明确实时近似 | 普通视口、缩略图、Gaussian、Effect、拾取和Gizmo不退化 |
| `render::pathtrace` | 冻结输入、BVH、积分器、累计、guide、有限作业 | 不读文件／Project／Widget；不在Arena保留第二算法权威 |
| frontend／App／CLI | 能力解析、用户请求、Host pump、进度、展示和导出 | 编译能力、设备能力、材料能力、此次选择四者分开 |

当前代码已确认 `render/Cargo.toml` 的 `default=[]` 与 `pathtrace=[]`，
`render/src/lib.rs` 用 `#[cfg(feature="pathtrace")]` 包住核心；App与实际frontend转发feature。
`pathtrace-denoise-oidn` 单独依赖pathtrace和Native动态库；`pathtrace-bake` 尚无真实实现，
不应通过添加空feature制造完成状态。`render` 仍依赖EUI类型，这是现有允许边界；无窗口CLI
不等于依赖图完全没有EUI。

必须补成可重复的发布检查：默认Desktop真实运行、feature-on仍默认Raster、同项目feature-off
重开全部已有扩展字段、feature-on可显式Trace、无compute/缺OIDN库给明确原因、资产不会被改写。

## 3.1 按交付风险排序的审查结果

| 优先级 | 当前问题 | 处理边界 |
| --- | --- | --- |
| P0 交付状态 | V06a2.1跨App/Project/db/cache仍是WIP，已提交HEAD不能代表工作树行为 | C0固定source/构建/测试收据并独立提交，暂不继续解析器/catalog预算扩展 |
| P0 发布描述 | 正式Trace入口仅Recipe；材质和完整512MiB合同均有限 | 发布名称和支持表必须匹配实际能力；不得宣传全视口、全材质、完整CPU/RSS保障 |
| P1 feature实际运行 | feature-off编译有最新记录，仍需冻结版本的实际运行与扩展材质往返清单 | 只补缺失证据，确认按钮/设备要求/默认Raster与持久化合同 |
| P1 现有用户链 | 完整多字段＋贴图引用的Native/Web作者链没有一份统一最终收据 | 一个固定QA项目覆盖Cancel/Apply/Undo/Redo/Save/正常退出/重开与画面，避免只改配方相机就代表全部材质编辑 |
| P1 当前能力提示 | 作者能保存Stage/denoise/高级组合，GUI不一定能执行；有陈旧支持文字 | 当前能力表与具体原因在入口可见，保留合法作者值，不静默Off或中性化 |
| P1 当前Web候选 | renderer FIFO证据不代表全部GUI行为，最新共享改动仍需按影响判定 | 补一次真实冷启动原配方首光追/取消/resize/切换/恢复；已未变的9项队列原件可复用 |
| P2 新产品能力 | 正式Compare、通用视口Trace、Trace thumbnail、批量、Bake及多项RT7尚未实现 | 按明确的后续版本实施；要纳入本版则增加产品批次和退出条件，不能只补测试勾选 |

源码审查未发现必须推翻当前架构的P0缺陷，也未发现第二套正式积分器。
App/Frontend/Arena的重复主要在Host编排；当前共享Core/Job、同设备域和原作者权威应保持。
Pixel96增加16B/像素及每合法样本32次整数atomic；公平pixel quantum也不是硬件抢占。
精度通过与归档性能结果不构成固定p95或提速承诺，性能宣传须有相应实际测量。

## 4 材质支持的判定口径

当前作者 `PbrExtensions` 有 IOR、specular weight/color、transmission、clearcoat、volume、
anisotropy、sheen、subsurface 九个成员。字段可以保存，不自动代表 glTF 能导入或后端可以渲染。
以下矩阵按当前实现域记录；“有限”必须连同限制发布，“实时近似”不承诺和光追逐像素相同。

| 类型 | 作者／glTF导入 | 光栅 | 光追 | 当前发布限制与证据 |
| --- | --- | --- | --- | --- |
| 基础metallic-roughness PBR | 自有与基础glTF可用 | Direct/IBL、基础贴图可用 | GGX/漫反射、能量补偿、NEE/MIS | 已有白炉、解析、Job与来源矩阵；默认BaseColor视图不是完整灯光PBR |
| Opaque/Mask/Blend | 作者与导入保留 | cutoff与预乘Blend；中心排序 | Mask与随机coverage/空事件 | Blend不等于玻璃；光栅无OIT，交叉透明面有局限；高级closure另有alpha约束 |
| Unlit/MatCap | Unlit含KHR导入；MatCap自有 | 已实现 | 明确Unsupported | 不自动改成PBR或发光材质；保留作者模型 |
| IOR/Specular | 标量、weight/color图；KHR映射 | Direct/IBL | 对应Fresnel/能量模型 | 有限f32数值域；已验双ABI/参考/Raster反射，不授任意极小量级或完整Principled |
| Emission/strength | HDR emissive与KHR strength Exact | 发光显示 | emitter命中与光源采样 | 因子光追上限1e8；活动Coat/Solid/SSS有禁发光限制；5来源×2ABI/2560端点零ULP |
| ThinSheet | 自有；KHR transmission未转换 | 屏幕折射与环境回退近似 | 受控光滑薄片 | Opaque双面、零roughness/metallic/emission、中性specular；单位轴平面/无来源法线/有限变换；拒normal/MR/specular图，允许已支持基础色染色；正式受控Job/CLI/Native已验 |
| Solid/rough glass/volume | 自有；KHR transmission/volume未转换 | 不透明快照、背面厚度、rough mip近似 | 闭界面GGX反射/折射、介质栈、Beer | factor1、白base/vertex、无图/发光、非金属、Opaque双面、IOR[1,4]；8实体、每壳16384面、相机在AABB外；slab/嵌套/粗糙/有限Cycles和运行已验 |
| Clearcoat | 自有scalar；KHR clearcoat未映射 | 已有scalar direct/IBL | smooth/匹配IOR；rough Lambert/PBR限定档 | rough档IOR1.5、roughness[0.25,1]；独立normal/coat图缺失，rough档无图/发光/Blend；已有数值与Job/反射证据，不是通用汽车漆 |
| Anisotropy | 自有strength/rotation；KHR未导入 | 双轴direct、五方向IBL近似 | 双轴GGX VNDF与E/B表 | metallic1、Opaque、roughness[0.1,1]、无图；最多16表键，无tangent后备可能接缝；数值/Job/furnace/有限参照/Native/Web canonical已验 |
| Sheen | 自有scalar；KHR无图optional为Approximate | LTC direct、16样本环境近似 | LTC微纤维层与混合PDF | KHR required/Sheen图不支持；同材质层互斥；不是Charlie精确导入或真实纱线；有限独立参照、Native/Web已验 |
| SSS | 自有weight/radius/scale/g；无精确glTF对应转换 | 包裹余弦与双半球IBL近似 | 均匀RGB随机游走、HG、Beer、匹配IOR体内NEE | 闭合壳、Opaque双面、无图/发光、非金属、alpha1、中性specular/volume；mfp[1e−6,1e6]、IOR[1,4]与有限深度；原质量门及Native/Web canonical已验 |
| 薄膜/iridescence、dispersion | 无正式作者成员/精确映射 | 未实现 | 未实现 | 无对应验收；未知扩展损失报告不等于支持 |
| diffuse translucency、displacement | 无专用正式closure/位移入口 | 未实现对应能力 | 未实现对应能力 | Thin/SSS/normal map不能代替漫透射或位移几何合同 |

光栅玻璃只读取冻结的不透明层，不能真实透过另一件玻璃或后绘制Blend；SSS光栅没有跨像素
扩散或真实体内路径，Aniso/Sheen的环境过滤也是实时近似。这些是模型边界，界面应明示。

关键代码入口：[作者schema](../../three_d/src/asset/material.rs)、
[导入扩展](../../three_d_tools/src/material_extensions.rs)、
[Trace材质准入](../../render/src/pathtrace/material_input.rs)、
Thin几何/材质准入（`../../render/src/pathtrace/prepare/thin_capability.rs`）、
[Raster材质打包](../../render/src/three_d/scene.rs)、
[Raster清漆/Sheen等着色](../../render/src/three_d/static_preview.wgsl)。

同一材质中 Aniso／Sheen／SSS 当前互斥，也不能与活动 transmission／clearcoat 叠加。
不同物体的组合另有场景级限制：Thin+Coat、Solid/SSS+独立Thin/Coat仍被拒绝。
因此“每种单独能出图”不能解释成“任意复杂模型的混合材质都可出图”。
来源转换也不能通过删掉透射、volume或贴图把浴室／Veach变成成功样本。

最新原来源资格仍拒绝Bathroom的`KHR_materials_transmission`，以及Veach的transmission/volume。
独立核对原件发现Bathroom含染色base的透射材质，Veach GlassBSDF是`doubleSided=false`；
这些都会与当前Solid限定域冲突，不能直接把KHR字段改名就算完成导入。

## 4.1 正式产品入口缺口

| 入口 | 当前事实 | 收尾动作 |
| --- | --- | --- |
| Model/Material/Scene | 正式Raster与作者编辑存在；尚无正式Trace/Compare | 基础版支持表明确范围；完整视口版本实现RT8-02，复用同Job/设备/身份，不复制算法 |
| RenderRecipe GUI | Raster/Trace、暂停/取消、Draft/Apply/Save与来源冻结存在 | 做一次完整字段＋贴图引用作者闭环；Stage/denoise等可保存但当前不能执行的项显示具体原因 |
| Compare | Arena工作台能力不能代表正式Editor已接入；Recipe工具条没有Compare | 若本版承诺比较，单列最小同镜头Compare任务；否则基础版明确仅Raster/Trace |
| 文件输出与降噪 | 正式CLI有PNG/线性EXR及显式CPU OIDN；GUI preview不提供完整文件输出/OIDN | 以CLI为基础版交付；GUI Render/Export与降噪选择是单独产品接线，不当成已有 |
| 缩略图 | 正式generator仍用StaticSceneRenderer | 原Raster回归保留；Trace generator＋完整recipe cache key完成后再做100图标门 |
| Bake | UV表面、AO/irradiance、结果资源/绑定/光栅消费未实现 | RT9独立里程碑，普通相机PNG/EXR不能替代 |

入口依据：[Recipe toolbar](../../frontend/asset_preview/src/render_recipe_document.rs)、
[Recipe能力](../../frontend/asset_preview/src/trace_recipe_data.rs)、
[Scene preview](../../frontend/scene_view/src/scene_preview.rs)、
[缩略图generator](../../frontend/asset_preview/src/asset_thumbnail.rs)。

## 5 本分支收尾批次与退出条件

每批以一个稳定候选为边界；修复后执行受影响检查，通过后独立提交。
下面是新的实施建议，执行结果须写回证据，不能仅因计划列出就标完成。

| 批次 | 工作与依赖 | 退出条件 |
| --- | --- | --- |
| C0 收束基线与在途改动 | 整理本轮审查；结束当前 V06a2.1 WIP，保存其真实通过与限制；不自动扩入V06a2.2 | 源码／构建／日志对应、独立复核、文档与格式通过、可独立提交；没有悬空接线或未跟踪源码 |
| C1 可选feature与Host | 依赖C0；核对关闭／开启／OIDN组合、设备能力、默认Raster、生命周期错误路径 | 真实feature-off打开编辑保存重开；feature-on按需Trace；minimize无surface仍推进；cancel/resize/late/close正确；设备失效模拟与物理丢失分别记证据 |
| C2 当前材质与能力提示 | 与C1独立部分并行；冻结下表当前域；统一当前能力和来源损失的用户提示，修复现有域内真实错误 | 各已有类型完成作者→应用→保存重开→Raster→Trace或明确Unsupported；关闭恢复和必要组合负例通过；无静默参数替换 |
| C3 正式出图闭环 | 依赖C1/C2；以Recipe GUI与单Recipe CLI为本版入口；修实际进度、错误、取消、输出及来源一致性 | 相同已保存配方/seed与来源可复现；PNG/EXR色彩/alpha正确；无伪成功、半图、跨epoch覆盖或取消后旧结果复活；缺库/设备/材质原因可理解 |
| C4 一次冻结候选验收 | 依赖C0–C3；复用有效组件证据，只重跑受影响矩阵；最后集中跑格式／文档／依赖／调用方 | 原镜面3e−7、历史零ULP、原SSS门同时保持；Native与Web按承诺入口实际运行；原光栅和编辑回归；所有结果绑定同一候选 |
| C5 分支交付 | 依赖C4；当前README、支持表、限制与发布说明一致，剩余需求有独立里程碑 | 本版阻断清单为零、工作树清洁、提交可解释可回退、未验平台明确；不把后续路线标成完成 |

## 6 原门与最短验收矩阵

- 原镜面：64×64、64SPP，两ABI，`maxAbs≤3e−7`；当前V05P及V06a.1实测约`2.384e−8`。
- 原历史：四case×两ABI、16×16、2SPP、seed137，完整历史80字段零ULP；新增96字节存储的补偿尾另记。
- 原SSS：保留原独立reference、ROI、显示MSE比≤0.25、线性RGB均值最大差≤0.015及其限定场景。
- 原质量／性能：改变shader、采样、材质数学或来源表示时，在受影响域使用16/64/256SPP、原同耗时窗口、至少8seed、5冷暖重复；参考不替换、窗口不重算。
- 作者安全：当前字段及贴图引用复用GUI／无窗口同一Command；Draft不改revision／dirty／history，Apply一次事务；Cancel、Undo／Redo、冲突／撤权／迟到未知结果、完整Diff与依赖授权通过；feature-off完整往返不丢字段。此门属于本版安全要求，已有有效证据可按摘要复用。
- UI与运行：按当前材质域覆盖首次Trace、Preparing取消、切配方、恢复、保存重开；共享Promise/FIFO已有证据只有在相关调度或生命周期改动时失效。
- 回归：默认Raster的Scene/UI/Blueprint、Gaussian/Effect、网格/拾取/Gizmo、普通缩略图；feature-off与wasm编译分别登记。

V05P的344作业、512共同参考评分和Native保存重开，以及V06a.1的真实解析端点已经形成证据。
再次运行的理由必须是组件／输入／参考／平台发生相关变化或发现新失败。
自有1024SPP不是独立bias证明；归档非同时性能比较不是稳定提速证明；CPU测试不是GUI或GPU验收。

## 7 保留在后续版本的原需求

| 后续里程碑 | 原范围 | 完成条件 |
| --- | --- | --- |
| 通用材质与真实模型 | RT5导入缺口、RT6通用Thin/贴图/独立coat normal/组合、原浴室与Veach | 原来源保真、支持域扩展、完整混合场景与独立质量验收；不删除材质通过 |
| 全部正式视口 | RT8-02 | Model/Material/Scene使用同Job与设备域，渲染图、编辑/拾取/旧图身份一致；不能只增加切换按钮 |
| 新高级效果 | RT7未实现的薄膜、色散、漫透射、bevel/displacement/procedural、DOF/Bloom/AgX/白模 | 各项数据、运行、算法与输出闭环，独立门逐项验收 |
| 降噪与批量生产 | Native GPU OIDN评估、RT8缩略图/批量/100图标；WebGPU降噪仍条件项 | 正式调度/模型/精度/预算/取消与原图回退，实际工作流证据 |
| 烘焙 | RT9 | UV表面、AO/辐照度、Bake资源、原子绑定、保存重开与光栅消费完整链 |
| 完整资源证明 | RT4-20～30及V06后续 | 为每个owner明确量词、限额、创建/逃逸/退休证据；仍未证明的边界保持Incomplete，driver/SDK/RSS不填0 |

## 8 执行约束

1. 每个收尾任务先给“触发场景、用户影响、修改文件、退出条件”，只修本版阻断问题。
2. 一次只维护一个验收候选，GPU作业串行；CPU审计与不相交文件实现可并行。
3. 同一问题的实现和适用门通过后立即收束，不因发现相邻未来能力继续扩大该提交。
4. 当前支持、历史证据、后续路线分别导航；清单保留原ID和原门，不以一次通过关闭整个父阶段。
5. 本轮审查只更新计划／导航；未提交V06a2.1源码保留待C0收束，未在审查期间扩大实现。

## 9 主要证据入口

- [原架构与feature合同](../architecture/path-tracing-upgrade-design.md)
- [当前总清单](path-tracing-current-status.md)／[机器条款](path-tracing-completion-items.json)
- [材质组合](../../render/docs/material-composition.md)／[实时透射](../../render/docs/raster-transmission.md)
- [Solid](../../render/docs/solid-glass.md)／[Aniso](../../render/docs/anisotropic-metal.md)／[Sheen](../../render/docs/cloth-sheen.md)／[SSS](../../render/docs/subsurface-scattering.md)
- [V05P原门与矩阵](evidence/pathtrace-accumulation-precision-2026-10-12/README.md)
- [V06a.1已知布局准入](evidence/pathtrace-source-admission-2026-10-12/README.md)
- V06a2.1本机实际构建／GPU收据：`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v06a21`，本轮未据此提前标提交。
