# 可选路径追踪核心

`render/pathtrace` 默认关闭。开启后提供冻结的 CPU 输入、资源校验与 BLAS/TLAS 准备、
软件路径积分、累积、完整图像发布和异步读回。核心不读取 Project、来源文件或 Widget，
由宿主持有 encoder、FramePins、提交和 poll。

```toml
render = { path = "../render", features = ["pathtrace"] }
```

入口为 `render::pathtrace::{input, prepare, tracer, job}`。材质、几何与着色器来自 Arena 的
等价提升；默认四个 storage binding，可显式请求同算法八槽布局。当前 BSDF 为 GGX、互易多散射补偿与能量耦合漫反射，
包含独立镜面 delta 和既有 NEE/MIS。guides来自实际primary样本，
纹理接入完整来源mip及primary footprint；secondary／shadow／emitter仍LOD0。
玻璃、生产烘焙与浏览器宿主尚未接入。

规范 HDR Texture 可通过[有界 CPU 环境桥](environment-texture.md)投影到现有线性
TraceEnvironment；正式环境资源引用、授权 Loader 与 GUI 绑定另行接入。

`PathTracer` 使用现有 DeviceResources、consumer lease、FramePins 和预算。
GUI/CLI 的任务 pump、库位置发现、CPU 来源转换和样例仍属于上层调用方。
Core Job 接受宿主 encoder、FramePins 与预算；编码返回的 EncodedJobBatch guard 必须在实际
tracked submission 成功后交给 Queue completion，丢弃时报告 abandoned，不能默默卡在 pending。Arena 的模块名
暂时 re-export 正式实现，没有另一份算法。无窗口运行不表示 render 依赖树已脱离 EUI。

`EncodedJobBatch::sampling_tile()`冻结实际编码的TraceTile。只有真实sample dispatch返回Some；
None仍可能包含上传、读回、发布、patch、降噪或无采样工作。采样批次也可能同时发布画面。
它是只读工作元数据，不是完成SPP或硬件timestamp；时钟与诊断收集由Host持有。

`shader_sources()` 返回实际生产 shader 文本供后端验证。基础数据、共享实例、取消、非法
几何与变换回归位于 [pathtrace_preparation](../tests/pathtrace_preparation.rs)，GPU shader
验证位于 [shader_validation](../tests/shader_validation.rs)。

```bash
cargo test --locked -p render --features pathtrace --test pathtrace_preparation --test shader_validation
cargo check --locked -p render --no-default-features
cargo check --locked -p render --features pathtrace --target wasm32-unknown-unknown --lib
```

新增显式 GPU 遍历门禁：`cargo test --locked -p render --features pathtrace --lib`
`pathtrace::prepare::bvh_gpu_tests -- --ignored --nocapture --test-threads=1`。它对照生产
closest／BLAS／shadow与同Prepared布局全primitive扫描；平局验证合法集合，另有4个简单f64用例。
范围、2598射线与实际Metal结果见[RT4b](../../docs/development/evidence/pathtrace-rt4b-2026-10-07/README.md)。

真实 GPU、GUI、浏览器、性能和场景接入分别验收。后续任务与所有权见
[实施计划](../../docs/development/path-tracing-implementation-plan-2026-10-05.md)。

## 几何准备与 BVH

BLAS／TLAS使用同一有界16-bin object SAH，退化／不优cost回到可取消median；leaf≤4、depth≤47，
生产64-entry stack保留。估算按checked 2n-1节点上界，512 MiB CPU／128 MiB binding不提高。
未发布阶段先压缩typed nodes再分配packed records；实际容量、上界准入和短暂双typed复制均计账。
`bvh_statistics()`只读报告全部forest的实际nodes／leaves／depth和fallback工作量，
与只计已引用BLAS的`blas_count()`范围不同；不进入render digest。
同kernel30次性能、四seed24次图像、实际Native与限制见
[RT4d](../../docs/development/evidence/pathtrace-rt4d-2026-10-07/README.md)。

建BLAS的临时工作项为28B边界＋raw ordinal，排序后从借用来源填完整288B数组；
CPU/GPU输出等价、取消与scratch上界见
[RT4e](../../docs/development/evidence/pathtrace-rt4e-2026-10-07/README.md)。

### 实例变换的 CPU refit

`PreparedScene::estimate_instance_refit()`给出现有驻留、候选scratch及总峰值；
`refit_instances_with_cancel()`接受完整原始source ordinal顺序的世界矩阵和已准入的峰值上限。
它只更新独占CPU派生快照：保留三角形、BLAS、TLAS拓扑／leaf范围、实例顺序和source身份，
重新计算世界／逆／normal矩阵、TLAS边界、emitter位置／面积、全光源CDF及HDR联合proposal。
origin与默认相机固定；超出固定origin精度范围要求rebuild。形变、拓扑、membership、材质或
解析灯改变使用完整prepare；不是时域历史、ReSTIR或持久ID回收实现。

所有候选、验证和取消均在发布之前完成，失败保留原typed／packed输入和digest；
成功写入现有分配，无变化保持digest。scratch含TLAS node72B（GPU候选48＋未扩张边界24）、
实例184B、light88B（候选80＋权重8），上限仍512MiB。首次prepare额外保留每实例24B局部
未扩张边界及HDR积分；均由原CPU forecast／retained计账，不增加GPU字节或ABI字段。

exclusive API不更新已上传的PathTracer buffers。共享`Arc<PreparedScene>`及CpuBudget keeper
不能直接取得可变引用；共享快照和GPU增量入口见下节。正式Project TRS输入及refit/rebuild
质量策略仍是后续接入边界，不能把Core基础视作编辑器已自动启用refit。
CPU／Metal／静态回放及未接范围见
[RT4m证据](../../docs/development/evidence/pathtrace-rt4m-2026-10-07/README.md)。

### 共享候选与 GPU 增量 refit

`estimate_instance_refit_candidate()`估计共享base之外的直接增量：候选结构体＋48T／160N／80L
动态数组；scratch为24T／24N／8L。本机候选header192B，T是TLAS节点数，N是实例数，L是全部
光源数。base原费用单独保留；构造仍检查base＋候选peak≤512MiB，不复制几何、BLAS、材质、
texels或完整packed records。`prepare_instance_refit()`与exclusive接口共用同一算法。
`InstanceRefitCandidate`持强base Arc并暴露增量retained计量；dynamic digest只描述三段／
bounds／power，须与base Arc身份一起使用，不能替代整个持久场景digest。

`RenderJob::set_instance_refit()`同步接受临时候选；tagged变体为Host冻结派生view tag。
`begin_instance_refit_request()`给异步Host准备工作一个Weak exact-Job／单调generation票据，
`apply_instance_refit_request()`拒绝旧票据、另一个Job及重复apply；reset、cancel、较新请求和
成功同步set都会失效旧票据。没有在本段接入GUI worker或作品Command。
Arena `cpu_prepare::prepare_instance_refit_with_budget()`先以独立零额bind确认base在同CPU账本
已登记，再准入增量peak＋Arc header；候选、旧候选及共享base随最后实际owner释放，拒绝未
登记／其它账本base。Core不依赖该Host模块。

GPU只copy TLAS suffix、instances和lights三段。Compact4定位对应packed子段，Extended8定位
各typed buffer；MR预览、三角、BLAS、纹理和BSDF系数不重传。每次≤4MiB且受Frame upload／
CPU prepare／device lease／pins额度限制。每个已编码span立即挂serial receipt，实际确认才推进
cursor；放弃不推进。较新候选从三段开头重传，等待旧receipt，旧serial不能推进新cursor。
跨提交原地copy没有自动回滚；部分成功后停止则仍pending，须完成冻结／最新候选或重建Job。

采样、初始上传、MR copy、publication、readback及denoise copy的编码器均登记scene-use guard，
未提交也阻止refit修改GPU数据；真实完成或encoder丢弃才退役。只保存固定counter，不存回执
队列。refit期间禁用新采样、发布及读回；旧front可继续resolve。全部三段确认才安装bounds／
power并reset，安装批次不采样；新完整帧才替换旧front。暂停／cancel保留pending，不推进copy；
快照延后至恢复后的第一张新完整sweep。旧Job batch/readback仍先正常退役，不借reset清ready。

guard新增Host原子计数／completion callback开销，未测其通用性能收益或输入p95；不改变shader、
采样质量、原250ms策略或默认ABI。实际两ABI、MR／空lights、丢弃／替换／快照／票据、CPU/GPU
保活及静态回放见[RT4n证据](../../docs/development/evidence/pathtrace-rt4n-2026-10-07/README.md)。
GUI TRS、正式Project Command、refit质量退化后的rebuild策略、候选渲染的完整配方资格以及
真实交互／冷热性能仍未完成；静态配方不得用旧base digest冒充候选图像资格。

### refit 输入摘要与导出资格

`InstanceRefitCandidate::render_input_digest()`显式流式读取base静态数据，替换canonical records
中的TLAS、实例和灯三段及bounds／power；与同base exclusive refit使用完全相同的摘要域和
词序。`PreparedScene::render_input_digest_with_refit()`另校验exact base owner。
既有静态digest也复用此实现，算法档案与旧静态摘要不变；dynamic_digest仍只供同base合并请求，
不能代替完整输入摘要。Camera／settings／SPP及后续MR patch由Host参数另行资格。

`PathTracer::applied_prepared_input_digest()`拒绝未退役的初始upload和pending refit；完成后报告
实际接受的canonical输入。该getter扫描全部静态字节，应在显式导出worker调用，未接入采样、
导航或候选准备热路径。slice分块与固定stack处理不复制全量records／几何；没有分配器实测。
摘要描述输入字节，不表示GPU已成功出图或物理正确。

现有静态配方无实例pose字段。`qualify_static_recipe_base()`只做cheap owner／状态检查，拒绝
pending／已应用非base pose；完成base恢复后可通过。它不替代Host来源、参数、shader及ABI校验。
Native当前作业导出先执行该检查；`SnapshotCapture::new_for_tracer()`提供相同守卫，并冻结
实际ABI，默认freeze使用该ABI，显式错ABI拒绝。纯静态request capture原语义保留。
本段没有schema/profile迁移、pose配方或GUI TRS入口；验证见
[RT4o证据](../../docs/development/evidence/pathtrace-rt4o-2026-10-07/README.md)。

## BSDF、概率与能量

[生产 BSDF](../src/pathtrace/shaders/bsdf.wgsl) 返回普通 `f` 和完整立体角混合 PDF；
NEE 与连续续射分别乘一次 cosine。Single GGX 使用 Heitz VNDF，PDF 为
`D(h) G1(wo)/(4 N·wo)`；MS 与 diffuse 用 cosine proposal。概率来自各分量的出射方向能量，
不会乘进物理 `f`。同一次命中只准备一次状态，供 NEE／续射共享。

`alpha=roughness² < .001` 使用离散镜面事件：采样权重为 `F/PMF`，连续 evaluator 不含该镜面；
后续环境、矩形灯和发光网格命中都令 MIS=1。该阈值不是透射或介质支持。

GGX 仍用未相关的 Smith `G1(wo)G1(wi)`。以单位 Fresnel 的方向反照率 `E` 和 Schlick basis `B`
建立表；single 反射率为 `F0 E+(1-F0)B`。互易补偿是可分离的 diffuse-like lobe，
有色权重使用 `Favg² Eavg / (1-Favg(1-Eavg))`，`Favg=F0+(1-F0)/21`。
这是多散射近似，不是 microsurface random walk。漫反射用镜面总反射率的双向剩余量
`base(1-metallic)(1-Ro)(1-Ri)/(π(1-Ravg))`，避免旧的 `1-F(wo·h)` 与镜面相加造成掠射增能。

[离线生成器](../scripts/generate-bsdf-energy.py) 使用确定性 65,536 VNDF samples/node，
129² log-alpha／log-cosine 节点。消费时对 cosine 线性插值，平均值也按同一分段函数积分。
每个 roughness 行的半球平均值仅沿 roughness 插值，不再沿 cosine 混合常量，避免近光滑处
`1-Eavg` 放大方向相关的舍入差并破坏互易性。UV 的重心插值保留顶点坐标的凸范围，
使常量 UV 在不同后端保持精确值，不改变空间过滤器、mip 选择或覆盖率规则。
16,641 个 vec4 共 266,256 字节，追加在 HDR 后，计入原有 8 Mi texels、128 MiB binding 和
512 MiB CPU 布局预算；上限未提高。静态代码数据、allocator、驱动和 SDK 工作集仍不在布局估算内。
输入摘要包括实际系数，Renderer／Prepared profiles 变更后旧快照严格拒绝。

[独立 NDF 积分器](../scripts/check-bsdf-energy.py) 与[实际 WGSL 白炉](../tests/pathtrace_bsdf.rs)
分开验证；最难掠射 quadrature 尚有收敛误差，因此观测差值不是严格 LUT 误差上界。
数值、实际非零上传 offset 和镜面三类命中证据见[RT3e](../../docs/development/evidence/pathtrace-rt3e-2026-10-06/README.md)。
白炉法线等于几何法线；不据此宣称所有 normal-map 情形能量精确。
smooth/delta的漫反射余量使用稳定Schlick补量多项式，直接求原能量耦合模型的解析极限，
避免掠射处 `1-reflectance` 消减。两正类别的选择阈值量化到u24网格，互补质量来自实际阈值，
保证微小正diffuse仍可被选择；单一类别保持质量1。固定倾斜法线、独立f64、null概率与
数值边界证据见[RT3l](../../docs/development/evidence/pathtrace-rt3l-2026-10-06/README.md)。
分瓣反弹上限仍随采样分支计数，proposal 均值一致测试不触发这些上限。
中性 shadow receiver 保持原白色 Lambert、单次选光 MIS=1。

数学参考：[Turquin 的多散射讨论](https://blog.selfshadow.com/publications/turquin/ms_comp_final.pdf)、
[PBRT 微表面与光滑极限](https://www.pbr-book.org/4ed/Reflection_Models/Roughness_Using_Microfacet_Theory)。

## 光源选择估计

CPU 只准备 proposal，不改变 GPU 辐射评估：point 为 `4πI`，spot 按当前平方 cone 衰减
积分，矩形／发光面为 `π × area × mean radiance`（双面再乘 2）。环境与方向灯分别使用
HDR 立体角积分／irradiance 乘场景包围球的投影面积；这是一种旋转无关的选择启发式。
带 range 的灯仍用未截断功率估计，不将该估计解释成场景中实际收到的光。

每个发光三角形使用固定 4×4 面积分层估计，读取已解码 linear RGB、UV0–3、变换、wrap
和 LOD0 min-filter；Mask／Blend 仅将 base／纹理／顶点 alpha 纳入功率估计。
完整几何面积的 GPU PDF 不乘 coverage。有限估计可能漏掉小亮点，因此每灯保留 5% 均匀混合，
全零估计则全均匀；CDF 以实际存储的 f32 差值作为 selection PDF。解析灯前缀和发光面顺序不变。

HDR 与灯的功率在 f64 中共同归一化，只上传两个比例；运行时环境倍率调整两类选择概率，
同时在有效环境和已声明灯之间保留各 2% 支持。黑 HDR／关闭环境的概率为 0，无灯时为 1。
NEE、续射的环境和发光命中使用同一个类别概率。有效 HDR 乘积和旋转和溢出在上传前拒绝。
Parameters 当前为16个vec4（256字节，包含固定采样档案），仍使用四个storage binding；没有增加纹理或整图数组。
功率临时数组复用既有 `lights × f64` 布局预算；Prepared／Renderer 档案随算法更新。

## 固定采样地址

采样键为 pixel XY、该像素当前 sample index、用户 seed；不包含目标 SPP、epoch、tile、
窗口宽度或墙钟。相机维度0–1，第b次反弹从8+16b开始：0–3选光、4–6 BSDF、8 roulette，
其它维度保留。解析点光、面光和环境的不同分支不再改变之后的随机量。

`counter-hash-v1` 是固定地址的独立随机对照；`sobol4-shuffled-scrambled-v1` 使用四维组，
同组先对 index 做 nested shuffle，再分别 scramble四个值。组seed不含sample index，
不使用依赖最终SPP的排列，因此提高目标继续原前缀；任意SPP仍可停止，不强制凑幂次。
32×vec4方向数共512字节shader常量，不增加每像素／每样本表；Parameters16×vec4=256字节，
上传按实际size收费，仍为Compact4。明确profile进入TraceSettings、GUI、CLI与严格快照。

primary／NEE shadow／continuation alpha、receiver及其shadow使用独立地址域；alpha保持
counter hash并追加冻结来源instance ordinal／mesh-local过滤前raw triangle ordinal，
不依赖prepared数组索引或可变消费数。triangle序号复用normal.w，ABI与预算不增；
同候选的3072ray重排不变量与旧档案拒绝见
[RT4c](../../docs/development/evidence/pathtrace-rt4c-2026-10-07/README.md)。
来源拓扑重排可改变ordinal，此处不是持久作者ID。域分离不证明统计独立；
32位hash可能相关或碰撞。输出用整数高24位，严格在[0,1)。

数学构造见[Burley 2020](https://jcgt.org/published/0009/04/01/paper.pdf)；实现自行用WGSL编写，
方向数核对作者补充资料。hash-based scramble的伪随机性、四维组间相关和有限SPP误差仍需实测；
不直接套用理想随机Owen的无偏／收敛保证。默认保持counter对照，不以数学名称宣称通用画质收益。

## OIDN、档案与工作准入

Native 可选 `pathtrace-denoise-oidn` 开启 OidnBackend／线程内 OidnWorker。Host 显式给出库路径，
负责线程、取消与发布 epoch；缺失 OIDN 不妨碍不降噪路径。Wasm 不编译 FFI。

`gpu_requirements(required)` 在启动前请求 4 槽最低能力／8 槽偏好。能力来自实际 Device limits，
Compact4为默认实现，Extended8可显式请求并按实际Device8槽资格验证。App 可选注册使用 required=false，WebGL2 保持光栅。
共享有限工作使用 [设备工作准入](device-resources.md#合作式离屏工作准入)，不在核心 Job 内提交。
实际阶段与平台证据见[实施记录](../../docs/development/path-tracing-implementation-progress-2026-10-05.md)。

## 显式八槽 ABI

`PathTracer::new_with_abi`／`RenderJob::new_with_abi`接受TraceAbi，旧new默认Compact4。
Extended8将相同canonical AoS／typedrecords／texels尾部BSDF表借片分为7scene buffer＋Pixel，
有效payload与4槽相同，不复制CPU全量、不扩CPU／binding预算。
不足8槽明确拒绝；shader只替换ABI bindings／取数，共享物理算法。
资格、逐bit测试和本机性能见[RT4g](../../docs/development/evidence/pathtrace-rt4g-2026-10-07/README.md)。

## 设备域内流水线共享

`PathTracer`通过既有`DeviceResources::shared`与`SharedGpuPool`复用不可变计算流水线：
Compact4／Extended8分别一份完整trace绑定布局与pipeline，显示shader／绑定布局／pipeline
布局共用一份。三种编译时key以实际shader SHA-256、用途及布局版本限定；场景、镜头、种子、
尺寸与运行时设置不进入key。新DeviceResources使用新pool；服务只持DeviceBudget，不反向持设备域。

每tracer保留acquire返回的资源owner与consumer租约，trace及resolve提交分别pin对应租约。
三个条目计入`PipelineAuxiliary`资源数量；driver字节不可查询，bytes0表示未知成本。
`shared_pipeline_stats()`返回正式pool的已提交创建／命中计数；不是driver编译时间或RSS。
成功创建后即使上层材质候选失败，空闲流水线可保留作warm cache；私有来源／图像资源与候选
consumer仍返还，不能要求device物理资源条目总数完全回到候选前。
正式pool按资源压力回收可释放未引用条目；active／inflight租约防止过早释放，失效设备拒绝acquire。

不共享来源buffer、Pixel、动态bind group或可变材质；来源上传仍逐作业完成。
resolve render pipeline继续按每tracer最后输出格式缓存，不新增无界格式条目或跨进程driver缓存。

## 相机投影与裁剪

TraceCamera 保留旧的默认透视，并支持 Orthographic half_height、可选 authored aspect、
near>=0、可选 far>near。有限 f32 范围及视轴在编码前验证；near/far 只裁剪 primary，
secondary 继续访问完整场景。guide/debug 复用同一 primary 射线。
`output_extent(longest_edge)` 供 Host 按源 aspect 选择图像尺寸，PNG/读回必须用实际 width/height。
来源 camera 选择和 canonical TRS 元数据由 Host adapter 负责，不由 render 读取 glTF 文件。

Host可冻结 `CameraSnapshot`，以同一TraceCamera、rebased bounds、f64 origin及输出尺寸
获得trace/raster两种相机。矩阵直接使用正式Trace射线基，保留source aspect和WebGPU
深度0..1；不经OrbitCamera重设clip。零透视near派生为max(scene extent×1e-5,1e-20)，
无far正交相机取冻结bounds前向深度加4倍extent margin；两项调整由
`CameraClipAdjustment`显式返回，同时应用两条路径。正值作者clip和无限远透视保持。
不可表示或不可逆矩阵先拒绝。`PreparedScene::bounds()`仅提供只读重基边界。
此快照不是作者格式，当前Arena UI/CLI尚未采用该共享policy。

实际Metal [同相机回归](../tests/material_preview_gpu.rs) 对照大世界原点、source aspect、
透视／正交与near/far的主可见性。coverage边界允许AA差异，不宣称RGB等价或浏览器运行。

实际正交覆盖率及近／远裁剪由 [GPU Job 回归](../tests/pathtrace_job.rs) 检查。

## CPU准备布局预算

`TraceImage`提供读回、clone和实际capacity布局查询。`RenderJob.image`为不可变Arc；
Host可调用`retire_completed_with_image_admission`在数组分配前预留，完成登记后才替换旧图像。
注册失败保留旧owner；旧epoch读回直接retire，不创建CPU数组。OIDN worker提供四个Rust
buffer的当前／增长forecast，库内部存储不包含在计数中。降噪上传与RGBA转换也提供
分配前admission callback；Host须保持图像owner及返回guard直至消费结束。

`prepare::estimate_preparation[_with_cancel]`在大型输出分配前扫描冻结输入，返回
`PreparationEstimate`。它复用严格零面积判定，保持“已有filtered面＋本mesh raw面”
上限；共享mesh只建一份BLAS，发光面按每个emissive实例计数。纹理按(image、sRGB用途)
去重，黑色／关闭环境仍计入其texel和CDF数组。

输出Vec一次可失败精确预留，不依赖push扩容或TLAS collect的原分配复用。
`retained_bytes`包含typed/packed records双份和字符串余量；`scratch_bytes`包含
mesh ranges、锁定Rust BTree节点保守上界、light weights，以及最大BLAS/TLAS/HDR临时数组。
`managed_peak_bytes`还覆盖先完成的有界计数扫描，扫描临时Vec不会留在准备阶段。
`PreparedScene::retained_cpu_bytes()`按实际capacity报告保留布局字节。

512MiB准入现在包含输出capacity及元数据，不再只比较数组len。128MiB单storage
binding限制保留。估算不是所有camera/PBR/transform的完整验证，也不包含借用源输入、
旧候选、canonical proof、编码／解码工作集、递归栈、allocator bookkeeping、GPU或RSS。
Host必须先为扫描预留至多384KiB（当前64位对象上限），再把准备peak和已有来源／
快照统一准入；当前Arena尚未完成此整作业账本。升级Rust需复核BTree节点512字节上界。


## 完整帧与同镜头比较

`PathTracer::presented_view()`只报告已经成功提交并完成发布的 front：camera、settings、
source尺寸、epoch 和可选 Host snapshot tag。工作视图改变时该元数据保持原样，下一整帧
发布后再更新。tag由上层随临时材质／来源更新设置，不是 Project Revision。

上层光栅比较器用该快照构造 `CameraSnapshot`，保持 rebased origin、原始裁剪与投影；
`StaticSceneView::set_preview_display`可指定内容画幅和透明／单色背景，display margin
与光追 resolve 一致，默认配置保持现有调用方行为。调用方先绘制未注册的 external image
候选，再用 `ExternalImageRegistry::register_pair`原子替换双视图。候选受真实设备预算约束；
注册容量仅描述已注册图，失败时两项注册及其像素保持旧值。


## 接地环境背景

TraceSettings的grounded_background仅参与相机primary miss，不参与NEE和secondary环境求值。
参数由cell_3d的纯GroundedBackground验证，render的trace与raster背景共享一份WGSL。
这是dome-plane-v1投影；不生成地板或阴影。TraceUniform尾加两vec4，shader摘要包含实际
拼接源码，已发布view保留该settings。无Window透视／正交与隐藏背景等价回归见
[RT2e证据](../../docs/development/evidence/pathtrace-rt2e-2026-10-06/README.md)。


## 独立直接光阴影接收层

`TraceSettings.shadow_catcher` 为可选 `ShadowCatcher`，共享参数属于 `cell_3d::render_recipe`。
`direct-neutral-plane-v1` 只计算相机射线可见的水平 +Y 中性接收面；仅 beauty primary miss
贡献接收统计，使用同一 jitter／Blend coverage 判定，但独立 RNG 域不推进 beauty RNG。
平面不进入场景 BVH，不提供反射、间接照明、碰撞或作品几何。纯色与透明背景支持；环境
相机背景在编码前明确拒绝，secondary HDR 照明仍保持。Host 负责实体舞台互斥；来源已有
地面不会被删除。真实几何与物理矩形光面仍按现有 shadow traversal 阻挡照明。

对每个接收样本，以现有完整灯光分布取一条直接光射线，权重
`W = luminance(L) * max(direction.y, 0) / (PI * pdf)`，MIS=1（没有 BSDF 配对）。
累积无遮挡 `U`、被阻挡 `D` 和接收覆盖率 `C`，输出 means `U/N,D/N,C/N`。
U/D 是单位反照率 Lambert 出射辐亮度的 Rec.709 加权标量 `Y(E)/π`，不是照度或lux；
按全部 primary 样本平均，未除接收覆盖率。旧 QA metadata 的 irradiance 名称已在 schema v2
更正，NPY数值与布局不变。绝对响应、显示和像素中心校准见
[RT3k](../../docs/development/evidence/pathtrace-rt3k-2026-10-06/README.md)。
`A_s=(C/N)*clamp(D/U,0,1)`；U=0时阴影alpha=0。有限样本的比值有偏，但随样本数一致收敛；
这不是无偏反射／间接光 AOV。非法位置／PDF／权重计入既有 invalid counter，禁止静默
当成无光导出。CPU 读回、OIDN、上传与NPY均验证统计及 `C/N <= 1-A_object`。

先对物体条件颜色 `F/A_object` 做显示变换 T，再得 `O=A_object*T(F/A_object)`。
纯色背景输出 `O+(1-A_object-A_s)*B`；透明预乘RGB为O，alpha为`A_object+A_s`。
PNG用联合alpha将O转straight后sRGB编码；不以联合alpha重新tonemap物体。
GPU缩放先插值U/D/C及beauty means，再取比值。OIDN只修改beauty RGB，保留原覆盖率与
接收统计；当前阴影统计本身不降噪。

GPU Pixel现在80字节：beauty／count／receiver各16字节，float albedo／normal各16字节。
guide albedo.w在工作累积中记录对象命中次数；count.z为饱和8位invalid，count.w保留。
实际分配、完整帧发布、resize、上传及staging读回均按此stride。CPU beauty读回每像素44字节，
启用receiver额外12字节；debug仍20字节，此外加TraceImage直接结构。
默认128MiB storage binding与512MiB consumer保持；2048² accumulation需320MiB，因设备
档案明确拒绝，CLI上限不是实际GPU承诺。Host可见能力与真实Metal证据见
[RT2f记录](../../docs/development/evidence/pathtrace-rt2f-2026-10-06/README.md)。


## 实际样本浮点guides

积分器返回beauty与实际首次表面guides，同一抖动射线、同一Mask／Blend选择，不再次求交或
消耗随机数。每个valid beauty样本同时累积clamped linear base albedo与单位world shading normal，
miss为0；无效beauty不留guide。按总SPP读回原始box均值，保留混合法线缩短的长度，
不再次normalize。非环境背景的guide coverage须等于beauty coverage；环境miss的beauty可为1，
guide仍0。GPU float字段取代旧RGB8／oct center样本，但CPU仍为两个RGB数组，布局44B/pixel不变。

OIDN保留既有前景条件颜色兼容策略：纯色／透明时beauty RGB和原始guides都除相同对象coverage，
0时都置0；环境背景不除。Raw NPY依旧是box平均值，worker条件均值不冒充完整像素重建。
没有运行aux prefilter，`cleanAux=false`；元数据、alpha、原始guides与receiver统计保留。
这与[OIDN官方guides说明](https://www.openimagedenoise.org/documentation.html#albedos)中每样本累积、
法线不需最终单位化的约定一致；透明条件化仍需单独量化，不能承诺所有细线／轮廓都无伪影。

[RT3a证据](../../docs/development/evidence/pathtrace-rt3a-2026-10-06/README.md)记录解析层覆盖、
混合短法线、背景／invalid／resize、OIDN和Rover多个seed对照。原始beauty不变；这个数据集上
降噪误差改善，但固定镜头seed方差增加；不证明普遍画质、闪烁改善或能量无偏。RT3c接入mip／primary footprint，BSDF与其余路径footprint继续实施。


## RT3c 来源mip与primary footprint

`TraceTexture.mips`复用规范`DecodedTextureMip`，验证1–15个连续RGBA8级别；没有另一份作者纹理格式。
Arena核对完整proof指纹并复制全部级别，Host按各Vec实际capacity收费，派生场景深复制也覆盖全部链。
单来源base仍最多16MiB，完整RGBA8链最多32MiB，累计解码128MiB；核心按各用途链加HDR计数，
保持8,388,608 float texels／128MiB单storage／512MiB准备输出上限。

显式多级作者链保留并在最后级clamp，不重建或补尾。仅base且sampler请求mip时生成至1×1：
NPOT面积box包含奇数边；Color先解sRGB后线性平均，alpha线性平均；Normal保留signed向量均值，
消费时归一化；MR在线性通道平均。Normal与MR分开去重，BaseColor／Emissive共享Color表示。
生成直接追加已准入的float texel数组，不另建整链scratch。采样模式不改变同一显式作者链的共享。

每个binding保持min／mag／mip、wrap、四UV与transform。mip=None限制level0；primary footprint
仍决定min或mag。Nearest mip取最近级，Linear mip跨级插值。紧凑binding保存连续级数，GPU由
尺寸推导逐级offset，仍是四个storage。prepared／renderer profile随实际表示更新，旧配方严格拒绝。

相邻primary rays共用当前jitter与seed，不增加RNG维度；透视／正交和near-plane使用同一camera函数。
射线经实例inverse转换后在命中三角平面求barycentric导数，cross-product求解避免细长三角Gram抵消；
异常求解有独立保守LOD标志。UV导数经过scale／rotation后计算texel footprint，wrap只作用于采样点。
Mask／Blend可见性、surface和实际primary guides共用此入口。

这是isotropic primary过滤。secondary／shadow／NEE emitter仍LOD0；没有anisotropic、
Mask覆盖率补偿、normal方差驱动roughness补偿，预处理缩图仍可能丢失细节。
质量档与其余路径footprint继续实施。[实际CPU／Metal／Rover证据](../../docs/development/evidence/pathtrace-rt3c-2026-10-06/README.md)
分别说明解析fixture、同尺寸参考、成本与尚未完成的GUI验收。

## 线性结果与显示曲线

`TraceImage` 保留曝光／显示之前的HDR、实际样本计数、coverage及原始guide均值。
显示策略不属于`TraceSettings`，不重置Raw或重新执行OIDN。CPU PNG、光追resolve与光栅HDR pass
共用[显示模块](../src/display.rs)及其实际WGSL；`RecipeOutput.display_profile`为必填的版本化字段：

- `narkowicz-fit-srgb-v1`：保留当前拟合曲线的普通值运算顺序；极大HDR用等价倒数形式避免`inf/inf`。
- `linear-clamp-srgb-v1`：曝光之后直接夹到[0,1]，供显示检查；PNG仍执行一次sRGB编码。

EV只乘输出，支持[-20,20]；非有限EV及原始非有限像素在CPU导出准入前拒绝。
有限HDR在coverage条件化或EV后溢出时饱和为白色，不把溢出后的NaN当有效黑色。
GPU生产者输出显示线性预乘RGB，sRGB目标执行一次编码；CPU PNG是直alpha。
透明阴影receiver仍独立合成，diagnostic绕过辐射曲线与曝光。
默认光栅显示策略保留原曲线，不将临时比较选项写入Scene或Material。

当前working RGB按linear sRGB解释，未执行ICC／OCIO适配。该拟合档案不等同DropMesh的
ACES Filmic；外部UI的Linear选项也不能单凭名字证明相同transfer。
Host NPY导出另附实际`<u4`样本图、完整有内容限定的配方和逐文件SHA manifest；所有NPY保持
线性结果，metadata最后发布，未完成目录不表示有效整套捕获。
数值／实际显示／严格回放与DropMesh观测见[RT3h](../../docs/development/evidence/pathtrace-rt3h-2026-10-06/README.md)。

## 可选 Mask 基底超采样

`TraceSettings.mask_filter` 默认 `mip-threshold-v1`；`primary-base-material-v1` 将所有
primary Mask 的四类材质贴图统一限制在提供的 base 级，沿用相机抖动采样。footprint 仍选择
原 min/mag 空间过滤，UV/wrap/变换不变，normal 实际 LOD0 不叠加 mip 高光过滤。
secondary/shadow/emitter 沿用既有 LOD0；无新增随机地址或存储。该策略保留孔洞和材质关联，
但可能增加噪声／带宽，无法恢复缩图信息或修复 bilinear 透明 RGB 污染，默认不开启。
顶点颜色加权插值约束在顶点分量凸范围内，恒定 alpha=1 在 cutoff=1 保持完全不透明；CPU
发光面 proposal 使用同样的范围约束。参数／关联／实际 GLB 证据见
[RT3j](../../docs/development/evidence/pathtrace-rt3j-2026-10-06/README.md)。

## 可选法线 mip 高光过滤

`RecipeTrace.normal_filter`必填；缺省运行选择`renormalize-v1`，实验档为
`unit-mean-vmf-ggx-code-v1`。后者只用于primary非零mip、Core生成且base解码向量近单位／正Z、
normalScale==1的normal binding。CPU资格缓存不改源字节或mip；GPU复用reserved证书与uniform位。
长度来自归一化之前的纹理均值，像素guide仍保留自己的coverage／AA混合语义。

vMF到GGX使用作者代码的1/kappa约定，带RGB8保守死区、近零／不适用回退，有效roughness统一
进入BSDF所有路径。它是isotropic近似，不能恢复作者已归一化mip或源缩图丢失的统计。
资格缓存的实际inline value计入CPU布局，64位节点上界568字节，预算上限不变。

[RT3i证据](../../docs/development/evidence/pathtrace-rt3i-2026-10-06/README.md)包含168组f64／CPU／GPU、
真实Job回退／对齐白炉、153次三种策略多seed对照。小起伏案例MSE约3.1倍退化，默认继续关闭；
高光展宽不是通用画质／无偏证明。作者字段不变，实际GUI／运动及其它footprint验收继续。

## IOR／Specular 扩展的先行数值合同

[独立 f64 参考](../tests/pathtrace_ior_specular_reference.rs) 验证下一算法档案的端点、
互易性与能量耦合；当前生产 WGSL 尚未消费这三个作者参数或新增两张贴图。
依据 [IOR](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_ior)
与 [Specular](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_specular)
规范，以稳定比值计算介质 F0；Specular 颜色调制后夹取端点，再乘 weight，F90 为 weight。
IOR=0 明确代表基础无限 IOR 模式，不能夹取成1。

候选统一模型分别求介质／导体 SS 与 MS，再以 metallic 线性混合；漫反射乘
`base*(1-metallic)*To*Ti/(PI*Ta)`，T 是介质方向反射率最大分量的补量，Ta 为其半球均值。
相同介质 F90 时反射能量对 F0 单调，固定最大 F0 分量同时决定方向与平均预算。
`Ta=0` 返回零漫反射。参考包含独立中点积分及有界解析方向函数的归一化验证；
它不替代实际 GGX LUT、生产 WGSL、PDF/PMF、GPU 白炉或两 ABI 验收。

此连续模型在默认纯介质／纯导体端点保持原表达，有色半金属会改变原先先混合 F0、
再逐色耦合的结果。后续实现使用明确的新单一算法档案并记录这种差异，
不按参数是否中性切换隐藏公式，也不承诺旧半金属的逐值图像等价。
