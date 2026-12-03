# 可选路径追踪核心

`render/pathtrace` 默认关闭。开启后提供冻结的 CPU 输入、资源校验与 BLAS/TLAS 准备、
软件路径积分、累积、完整图像发布和异步读回。核心不读取 Project、来源文件或 Widget，
由宿主持有 encoder、FramePins、提交和 poll。

```toml
render = { path = "../render", features = ["pathtrace"] }
```

入口为 `render::pathtrace::{input, material_input, prepare, tracer, job}`。材质、几何与着色器来自 Arena 的
等价提升；默认四个 storage binding，可显式请求同算法八槽布局。当前 BSDF 为 GGX、互易多散射补偿与能量耦合漫反射，
包含独立镜面 delta 和既有 NEE/MIS。guides来自实际primary样本，
纹理接入完整来源mip及primary footprint；secondary／shadow／emitter仍LOD0。
Model 视口由单层生成的低分辨率 mip 保留按绑定用途派生的线性 f32 纹素，并直接填充准备后的纹素缓冲。
显式作者层逐字节选取，正式配方按原格式解码。
受控光滑薄片透射已接入同一核心，具体能力及验证边界见下节。厚玻璃／粗糙玻璃
现有独立的[有限 Solid 能力](solid-glass.md)，实际验证状态以本轮原件与实施记录为准。
生产烘焙、浏览器实际运行及完整高级材质范围仍未由这些能力完成。

普通不透明积分器在一个有限条件下省略环境 NEE：实际环境为1×1、没有解析或网格灯光、
当前BSDF只有Diffuse提案且F0/F90/MS均为零、漫反射与耦合系数有限合法、剩余深度允许
continuation且当前未进入RR。下一次miss同步取消该顶点已省略的环境策略竞争权重。
最后反弹、非均匀环境、其它光源和镜面/多散射混合仍使用原NEE/MIS。随机地址、作者SPP
和物理BSDF不变；遮挡、几何支持与null仍按原路径执行，不重采样。

64²/64SPP无遮挡法线对齐Lambert片与固定Blender5.2 CPU线性EXR对照已运行，两ABI一致，
方差显著下降。该结果不代表任意场景无噪、采样分布全域证明或全部Cycles材质等价。
实际GPU正例与末反弹/黑环境/非均匀环境/RR回归见
[pathtrace_uniform_lambert](../tests/pathtrace_uniform_lambert.rs)；该测试需显式运行ignored。

## 材质视口与交互几何驻留

材质视口从当前已授权的完整来源获取核验过的网格和纹理。Mesh 保留解码所有者；
缓存键包括完整几何指纹、派生切线使用的 UV 集与打包版本。后台准备可复用设备级 CPU BLAS 缓存。
每个设备的交互 GPU 池最多 64 MiB、2048 个网格区间，设备存储限制更低时采用该限制。
一个存储绑定放置共享的三角形与 BLAS，其余绑定放置当前视口的 TLAS、实例与材质灯光记录、
纹素和累积像素。区间在编码、提交与回执退休期间保持有效。Compact4 和 Extended8 静态配方仍使用
各自原有的绑定布局，Solid 的相邻面地址继续使用静态布局。

成员固定时提交同一基线的实例 refit，上传 TLAS、实例和发光面更新。增删、换绑定或新的几何版本
会准备新 TLAS 和记录，驻留网格按键复用。空投影可显示环境。曝光仅 Resolve，相机变化使用原任务并
重新累积。普通编辑视口可直接呈现已完成的 GPU 帧，完整 CPU 图像的读取仍由导出路径负责。
Web 的 CPU 准备具有较低的单批限额。Scene 编辑视口使用光栅渲染。

## 实际编码工作摘要

`job::EncodedJobBatch::work_summary()` 以固定Copy值返回实际scene复制字节、sample tile、
publication复制字节和readback ticket身份。不同工作可共存；encoding不授submission／map／image完成。
原 `sampling_tile()` 从同一摘要读取，Core无新增clock／heap／调度／GPU ABI。
Refit／patch／denoise的 `unclassified_work_path` 仅表示路径进入，不能当实际dispatch。
原callback factory布局自动覆盖新CPU字段，Host须维持准入和生命周期合同。
Arena复用原回调和retire观察；[当前双ABI／原payload证据](../../docs/development/evidence/pathtrace-rt0-encoded-work-2026-10-12/README.md)
不授GPU纯执行时间、map-ready、屏幕首图或完整内存证明。

## 可选 CPU 准备观测

`prepare::prepare_with_cancel_and_observer` 接受短借用的 `Option<&dyn Fn(PreparationEvent)>`；
原 `prepare_with_cancel` 和资格入口仍进入同一内部实现，默认 `None`。
事件仅携带阶段及原 mesh 序号；Core 不加时钟、诊断分配、异步持有或 `PreparedScene` 字段。
Host observer 不得 panic、修改输入或取消状态，时间口径由 Host 负责。

`Preparation` 覆盖完整 Core 准备，`GeometryPacking` 包含实际逐 mesh BLAS 与 TLAS builder。
另有材质／纹理、灯光提案、能量表、最终 wire packing 阶段。父子耗时不得作为互斥成本相加。
只有成功结束的阶段发 `End`；取消或错误保留未闭合阶段，不能由 Host 补造成功事件。
Arena 的可选报告使用固定容量计量 owner，并核对完整阶段次数及原 mesh 顺序；
[本轮证据](../../docs/development/evidence/pathtrace-rt0-cpu-stages-2026-10-12/README.md)给出实际运行边界。
这不是来源转换／解码、GPU 上传／执行、屏幕首图或完整生命周期内存证明。

## 受控光滑薄片

作者参数保留在正式 Material；映射先校验材质能力，再读取已授权纹理。首档要求
opaque、double-sided、roughness/metallic/emission 精确为零、中性 specular，混合量为
`[2^-16, 1-2^-16]` 或 1，IOR 为 0、1 或 `[1.01, 4]`。几何只接受无来源法线的
受控单位轴平面与已测有限变换集合；资格属于保留实际 packed 数据的 PreparedScene。
不符合能力的作者数据仍可保存；渲染返回具体 Unsupported，不修改参数。

材质使用32条记录／512字节，原薄片字段仍携带 factor、IOR 和 active 位。薄片场景的
digest 域独立，中性输入继续原域；算法快照按新 shader/profile 严格拒绝旧身份。
原不透明路径保持独立原计算顺序；新场景运输复用同一 BSDF、Surface、BVH 与灯光采样。
直穿保存原射线及全局 t，只排除上一 exact instance/triangle/t；相同距离的另一交点
返回保守不可用。NEE 的物理透过只乘一次，联合策略概率保存为 log 链；真实镜面清除
连续竞争，全部非 delta 事件使用完整混合 PDF。有限深度截断与真正零贡献是合法结果。

仅实际含薄片的输入要求 D/G/RR 不小于 M、普通 HDR 背景、无 debug/catcher/grounded
background；首档不接降噪。`validate_scene_settings` 读取实际 PreparedScene，宿主不猜测
能力或覆盖保存值。原 Pixel80 字段的 reserved count.w 聚合同 epoch 诊断，旧 invalid count
保持唯一计数；`TraceImage::validate_diagnostics` 同时拒绝诊断位、未知位或无效样本。

薄片 Job 每完成 sweep 都读回验证。私有证明绑定真实 ticket 的 owner、epoch、mutation、
尺寸和 SPP；公开 Image 不能生成证明。只发布同一已核累积缓冲，copy 完成前不开始下一
sweep，reset/取消使旧证明失效。它增加每 sweep 读回和独立发布批次的成本，未作性能承诺。
正式预览和 CLI 使用同一检查；失败清除当前显示并退休原工作，不发布成功标记。

普通动态作业取消/验证失败后，已取消的发布 copy 仍保留到真实完成或 encoder abandonment，
随后只消费回执，不交换 front。静态作业继续由原 owner 清理已登记工作，不能因公开
tracer/domain 被替换而对另一所有者执行清理；取消后的回执不会永久占用预览 retiring 槽。

本轮 CPU/Naga 及 shared wasm 已通过。实际薄片 Job 的两ABI受控四场景与同快照发布
已通过，含SPP1/暂停/SPP2/reset、coincident诊断及设置拒绝。正式项目Command保存／只读重开、
双ABI CLI PNG/report及非法设置保真拒绝也已通过；当前源码Native完成参数Draft/Apply/Save、
重开及256²/16SPP受控薄片渲染。这些结果不代表任意几何、复杂玻璃或所有平台可用。
运输能力经实际 PreparedScene 派生为编译时常量，两ABI各缓存 Opaque/Thin/Coat 三变体，
仍使用一份 canonical shader。此前30条布局四场景×两ABI的严格逐字节旧内核对照已通过；
此前动态分派产生的两处1 ULP失败原件保留，不据此推断具体浮点收缩根因。
独立薄片函数诊断通过不代替正式作业、设备覆盖、性能或完整 CPU 预算资格。

清漆 scalar 作者块已接入当前v1：weight、roughness、IOR与linear RGB tint，默认
0／0／1.5／白色。全部默认才省略；weight=0的自定义其它参数仍保存，但不要求清漆
渲染支持。Command、完整Diff与Inspector沿用现有流程。软件光追已接入受限scalar表面层，
新增两条独立coat记录，不占原薄片字段；独立normal/贴图及KHR clearcoat映射仍未实现，
这段是首个scalar光追片的历史范围；当前Raster已支持scalar清漆直接光与IBL，
以[当前材质支持盘点](../../docs/development/path-tracing-closeout-plan-2026-10-12.md#4-材质支持的判定口径)
和后文roughcoat范围为准。独立normal／coat贴图与KHR导入缺口仍保留；具体版本的正式Job与旧内核对照分别登记。

首清漆模型为同点、互易、单次通过的表面层近似：coat反射与经过稳定透过系数和tint²的
完整base BSDF相加；不模拟折射后内部路径或重复界面反射。共用镜面事件合并实际物理值和
离散质量，连续方向使用完整混合PDF；NEE与continuation使用同一评价。weight只接受1或
[2^-16,1-2^-16]，IOR为0、1或[1.01,4]，tint每通道为0或[2^-16,1]。smooth路径要求
coat roughness精确0；IOR精确1允许有限[0,1]粗糙度，非零值仍须通过原f32非零范围准入。
这些边界在f64窄化前检查，拒绝时保留作者值。active Thin与Coat同场景、Coat正发光或Blend
暂拒；受控Coat要求D/G/RR覆盖max bounces、Beauty且不启用catcher/grounded背景。

匹配IOR的层模型精确退化为零界面反射、恒定透过1；base乘以
`(1-weight)+weight*tint²`，原base提案族与完整混合PDF继续配对。粗糙度仍保留在作者块与
实际coat记录，普通Recipe/prepare使用原Coat运输，不借受控R1资格。当前仍继承
`mu_o >= 2^-20`及原数值/质量限制，不由这一退化情况放开一般掠射、其它IOR粗糙层或全域证明。

反射粗糙层支持同frame、各向同性、单次散射GGX清漆：coat IOR精确1.5，roughness
在[0.25,1]，底层为不透明、无贴图、无发光Lambert，metallic/specular weight/transmission
均为零，作者linear RGB逐通道在[0,1]。实际实例引用的vertex RGB须有限且在[0,1]；
来源预检在窄化和GPU分配前拒绝超范围值，不修改或自动压暗作者颜色。受控R1诊断资格
仍走独立路径，不由此成为任意PBR底层的豁免。

当前归一化底层系数为`(1-w)+w*tint²*Tc(mu_o)*Tc(mu_i)/Tc_bar`，清漆与Lambert cosine两个连续提案
共用完整混合PDF和MIS；true null不重采样。`Tc=(1-E)+(1-F0)*(E-B)`与方向无关的
`Tc_bar`沿同一个PreparedScene的共享E/B表读取node-loss，coat不加入base MS补偿。
理想精确积分模型允许Lambert反照率达到1；实际表的QMC、插值和f32误差分别验证，不冒称
严格全域能量上界。此平均除数只适用于Lambert，不能直接用于整个镜面/PBR基底。
清漆提案在两个精确子域使用条件化：raw 出射方向与 raw 法向相同且 r<1 时，
`a2=r⁴`、`delta=1-u`、`mu_i=(1+a2)*delta/(delta+a2*(2-delta))`，配对
`PDF=D(h)*(1+a2)/4`；r 精确为1时，任意正出射方向均采均匀着色半球，PDF为`1/(2π)`。
其它方向与粗糙度保留原Heitz提案及原PDF。选择来自 prepare 的同一缓存，NEE 与续射使用完整混合PDF；
几何半球外仍是空事件，不重采。此改动不改变物理f或Tc，输入与snapshot profile升级为v2。
实际 Metal 两ABI通过438点值和1024固定UInt构造/CDF检查；这是有限资格，不代表所有frame或所有后端。
其它反射IOR、小清漆粗糙度和独立清漆法线仍未支持。raw binary32点积先用整数确定符号并正确舍入，正值下溢明确报
numeric错误，不把它当作零密度；归一化、半向量与采样仍保留运行时数值护栏。
有限函数矩阵、真实sphere/矩形光/HDR Job及正式HDR配方两ABI已出图，不能据此声明
全部连续方向、所有后端或严格f32全域能量证明。Cycles Principled仅作画质参照，模型差异
不通过调曝光消除。

相同清漆范围支持 scalar 不透明反射 PBR 底层，base roughness 保留[0,1]与原镜面阈值。
底层使用 height-correlated Smith GGX，SS 的 VNDF PDF 仍基于单方向 G1；方向反照率、
MS 和内部漫反射耦合使用匹配的 correlated E/B 表。外层固定 IOR=1.5 的 SS 清漆使用
精确介质 Fresnel 与未相关 Smith，方向透射通过匹配反照率 R 的节点残差
`Tc=(1-E)+(E-R)` 插值。它仍是 SS-only 外层，不宣称 Cycles Principled 的完整实现。

覆盖的底层镜面与 MS 使用 `beta_spec=(1-w)+w*tint²*min(Tc_o,Tc_i)`。
漫反射分为 uncovered 原耦合与 covered 联合归一化项：
`f_diffuse=(1-w)*rho*(1-metal)*Tb_o*Tb_i/(π*Tb_avg)
+w*tint²*rho*(1-metal)*Tb_o*Tb_i*Tc_o*Tc_i/(π*J)`，
其中 `J=2∫Tb(mu)*Tc(mu)*mu dmu`。联合表包含 rough E、E-B、1-E 和 smooth Schlick
complement 与 Tc 的积分；两个轴均为 alpha，双线性查询，无逐命中的积分循环。
平均除数仅作用于 covered diffuse，不能乘给整个 PBR 或镜面事件。
理想兼容积分下，base spec 的方向能量≤`1-(1-metal)*Tb_o`，联合归一化 diffuse≤
`(1-metal)*rho*Tb_o*Tc_o`，配合 spec 的 min 透射得到单位预算；有限 LUT 和 f32
仍须回归，不能将理想推导当作严格全域误差证明。

四族 proposal 为 coat/base SS-or-mirror/base MS/base diffuse。连续评价与 MIS 共用完整
混合 PDF；mirror 只有离散 qSS，权重`beta_spec*Fmirror/qSS`，不混入连续 coat 或 cosine。
全关闭/真正零支持为零；识别到的正支持下溢、正 f/零 PDF、正 diffuse 支持而 J=0 报 Numeric。
作者与 TraceMaterial 预检保留原值；贴图、发光、Blend、Thin+Coat 尚不接纳。scalar base RGB、
metal、spec weight/color 的 GPU 表示须为 normal-or-zero，实例 vertex 有效 base RGB 也在准备前
验证。派生浮点图的可完成性不由该预检保证。tint 保留 per-pass tint² 作者语义；与 Cycles
颜色参数的语义差异单独披露。

PBR prepared/snapshot profile 为 joint-diffuse/exact-coat/correlated-base v5。
仅 metallic/spec weight 均精确零的子类继续使用既有 A1 归一 Lambert 模型。
完整旧 R1 fixture 仍选择原 owner；其它合法 PBR 源走普通质量预检。
旧 fixture 除 batch 外全匹配而 batch!=4096 仍拒绝。Opaque、Thin、A1、R1 系数表与模型保留。
PBR 场景追加 correlated base、exact coat、joint diffuse 三张表；每张16641 vec4/266256B，
共1065024B，纳入同一 prepare 预算与 C4/E8 借用的 canonical owner；旧场景仍266256B。
生成器分别为[相关底层](../scripts/generate-correlated-bsdf-energy.py)、
[精确清漆](../scripts/generate-coat-fresnel-energy.py)与
[联合漫反射](../scripts/generate-layer-diffuse-energy.py)。前两表每节点65536确定性 VNDF，
联合表对已量化方向节点的分段函数积分；shared inputs 一致不代表独立物理真值。

固定正式256²/64SPP、Off、EV0、同作者球/相机/矩形灯/HDR，以本机固定 Cycles 原始 EXR
为画质参照。联合候选中心平均 RGB 差相对 product 版本改善10.99%，原预写10%门通过；
线性 RMSE 从0.100649降至0.095284。较早三个候选及未通过亮度门的记录保留。
固定96²四 seed 噪声语料中 Sobol64 对自身独立512参照 MSE 为0.000483381，
Counter64为0.002670213，比例0.181027。新 Sobol MSE 比 product Sobol 增加约2.94%，
在预写≤10%退化限内；不可将此写成相对 product 降噪。512SPP为有限参照，非精确真值。
数值矩阵、白炉、旧 raw 回归和最终应用包结果见[当前进度](../../docs/development/path-tracing-implementation-progress-2026-10-05.md)。
这些有限场景门不授 Cycles 等价、所有视角/后端或整个 RT0–RT9 完成。

695行函数诊断与99个重复边界请求已在两ABI实际通过，验证系数、采样、PDF、互易和真实LUT。
其中SS每ABI只有39个非零固定点精度检查，259个为零密度，185个仅满足预登记传播窗；
最宽窗约为实际值的183%，不作固定点精度声明。QMC12只核独立f64与f32的同4096个有限
样本关系，不作半球积分或全域能量上界证明。该诊断不替代正式PreparedScene/Job/CLI验收。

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

法线贴图优先使用作者切线；缺切线但有顶点法线和绑定 UV 时，prepare 在既有逐三角形
打包过程中以 f64 UV 导数求切线，并对各角的平滑法线正交化，保留镜像 UV 的 handedness。
这不复制或修改源顶点、索引及证明，也不增加几何 scratch；退化 UV 没有唯一导数方向，
使用确定性的法线正交基并增加计数诊断。缺顶点法线，或同一无切线 mesh 被不同法线
UV 集绑定时明确拒绝。作者已有切线的语义保持不变。

Model 的显式交互纹理派生入口以用途区分颜色、法线和线性数据；复用线性 box mip 核，
颜色回编码到 sRGB，其他通道保留线性编码。临时 RGBA8 视图只用于交互预览，完整源证明
和版本保持原样；原 Recipe 入口默认完整分辨率。已有多级链只选已写入的层级，不重建作者链。
中间 RGBA8 量化可能带来差异，派生显式法线链按原规则不认证 normal variance AA。
预估不分配，逐绑定保守计输出和单链 float scratch，准入后才分配单树变体索引与视图；
512 MiB CPU、8 Mi texels 和 128 MiB binding 限额均保持。

当前几何准入上限为 **400,000 个三角形**；逐 mesh 保留原规则：先前已保留的有效三角形，
加上当前 mesh 的原始三角形数，不能超过该上限。预测和实际打包共用同一 checked 入口，
超限明确报告当前 mesh、累计有效数、当前原始数、请求数和上限；不会简化或静默丢弃几何。
原 200,000 raw／filtered 语义回归仍保留，新边界与 293,890 全量几何回归见
[几何准入测试](../src/pathtrace/prepare/mesh_admission_tests.rs)。

这个数量上限不代替内存准入：`GpuTriangle` 当前为 288 bytes，400,000 条为
115,200,000 bytes，低于未变的 **128 MiB 单 storage binding**；CPU 准备仍受
**512 MiB** 预测与分配前门限制，发光项仍独立受 200,000 项上限约束。
材质、贴图、BVH、宿主旧输入共存与实际设备限制可以使更小的场景被明确拒绝。

### 最近命中的射线区间

共享Core最近命中查询新增inclusive的global ray-parameter下界，以及一个精确的
instance／triangle／t排除项。实例局部ray保持未归一化，因此t仍对应原世界ray；原origin
和direction不逐层重新定位。区间过滤在candidate更新nearest之前执行，旧入口传0下界和
空排除项；Alpha判断、原triangle数学与旧shadow查询保持原路径。

该机制已接入薄片直穿链，实际作业验收单独记录。不同primitive在同t时，包括共边或共享
顶点的数值tie，optical调用方采用保守不可用策略。区间前置阶段的checkpoint为v5；
当前renderer为四种精确v7身份（ABI×运输能力），旧v6/v5/v4快照严格拒绝，原件不自动
迁移。快照与replay核实际Prepared派生变体及input profile；t0 prepared record域不变。
同一新kernel内的wrapper等价检查不能替代旧compiled shader的原始图守等或新性能门。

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
`D(h) G1(wo)/(4 N·wo)`；MS 使用95% horizon与5% cosine的归一化混合 proposal；diffuse 使用cosine。概率来自各分量的出射方向能量，
不会乘进物理 `f`。同一次命中只准备一次状态，供 NEE／续射共享。

`alpha=roughness² < .001` 使用离散镜面事件：采样权重为 `F/PMF`，连续 evaluator 不含该镜面；
后续环境、矩形灯和发光网格命中都令 MIS=1。该阈值不是透射或介质支持。

普通 opaque 路径的 GGX 使用未相关的 Smith `G1(wo)G1(wi)`。以单位 Fresnel 的方向反照率 `E` 和 Schlick basis `B`
建立表；single 反射率为 `F0 E+(F90-F0)B`。互易补偿是可分离的 diffuse-like lobe，
有色权重使用 `Favg² Eavg / (1-Favg(1-Eavg))`，`Favg=F0+(F90-F0)/21`。
这是多散射近似，不是 microsurface random walk。介质与导体分别求 MS，再按 metallic 混合；
漫反射使用介质反射率最大分量的标量剩余量 `base(1-metallic)ToTi/(πTa)`。

[离线生成器](../scripts/generate-bsdf-energy.py) 使用确定性 65,536 VNDF samples/node，
129² log-alpha／log-cosine 节点。消费时对 cosine 线性插值，平均值也按同一分段函数积分。
实际查询同时对同一节点的 `1-E`、`E-B`、`1-Eavg`、`Eavg-Bavg` 插值，
共用原四个方向与两个平均值读取。MS、PMF与漫反射耦合消费稳定补量，不先把近1的E舍入
再相减；moment兼容查询只返回既有E/B平均合同，没有另一套物理模型。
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
避免掠射处 `1-reflectance` 消减。所有粗糙／光滑分量的选择阈值量化到u24网格，三类SS／MS／diffuse各正分量至少一个bin，
质量来自实际阈值并严格合计1；单一类别保持质量1。固定倾斜法线、独立f64、null概率与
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

环境像素的选择 CDF 使用实际 `2^24` 个离散 selector：每个正辐射像素至少保留一个，
剩余 selector 按95%辐射乘立体角、5%正像素立体角的混合提案分配。累计整数除以`2^24`
可由 f32 精确存储；生产二分选择与相邻 CDF 差消费同一质量，避免正亮度区域被舍入为零。
RGB、像素顺序、环境强度和物理积分不变。纯黑仍关闭有效强度并保留合法 fallback；
1×1 CDF 仍精确为1。实现复用原 f64 权重数组，不增加按像素分配、PreparedScene 字段或
GPU ABI，所有遍历保持取消检查。

支持保证不等于方差保证：正像素接近800万时，逐像素保底会占接近一半 selector，
可能降低重要性采样效率；很小的正 texel 仍可能只有一个 selector。Prepared input profiles
与 Arena renderer profiles 增加`env-u24-v1`，旧快照须明确拒绝；多像素 HDR 的固定 seed
图像允许因提案变化而改变，不改冻结参考假称逐位兼容。作者资产与 RenderRecipe 格式不变。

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

`PathTracer`通过既有`DeviceResources::shared`与`SharedGpuPool`复用不可变计算流水线。
trace 缓存固定登记20个key：原10个ABI／运输族key各有普通与高级表面能力两个编译版本；
display shader／绑定布局／pipeline布局共用另一个key。普通key索引0..9保留，高级表面版本为
相应索引加10。每个tracer仍只选择一份符合其冻结来源的trace绑定布局和pipeline，登记上限
不表示创建时编译全部20份。

`CELL_ADVANCED_SURFACE`由已校验的`PreparedScene`材质能力缓存派生：Anisotropy或Sheen
存在即启用，纯SSS仍采用闭介质运输且不启用该表面能力。缓存覆盖全部已准备材质，因此合法
但未被实例使用的高级材质也会保守启用；关闭参数保留作者值，但不会设置活动能力。空来源和
非法材质在Prepared发布前拒绝。Host不能设置独立布尔开关，材质同体互斥与闭合几何等准入规则
继续由原准备入口负责。Controlled R1的全来源资格要求这些扩展中性，仍选择原入口与普通能力。

物理key由完整当前shader SHA-256、ABI／运输／入口族与能力常量共同限定，能力在表示键中
有独立字节；同一源与运输族的不同能力不会共用编译结果。两种能力版本使用同一份当前shader，
通过编译常量消除来源不具有的表面分派。场景本体、镜头、种子、尺寸和运行时设置不直接进入
pipeline key；完整来源身份由Prepared摘要另行校验。新DeviceResources使用新pool；服务只持
DeviceBudget，不反向持设备域。

每tracer保留acquire返回的资源owner与consumer租约，trace及resolve提交分别pin对应租约。
实际创建的条目计入`PipelineAuxiliary`资源数量；driver字节不可查询，bytes0表示未知成本。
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

`model_bridge::plan_model_trace_recipe_input_with_admission`复用原规划实现，先把原typed
metadata峰交给调用方：借用mesh查找树、正式projection/plan数组及texture descriptor
scratch分别在实际分配前准入。原入口沿同实现使用空操作callback；原forecast、metadata
上限与来源规则保持。正式CLI可用它将当前来源/cache/caller与规划临时数据接到同一
CPU域，拒绝不读取几何/mip或修改作者内容。callback本身不授Project权限、GPU准入、
Provider/catalog读取或完整private-heap/Owner退休资格。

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
Host必须先调用不分配扫描数组的`prepare::estimate_preparation_preflight_bytes(scene, cancelled)`，
将其返回的counts和六角色texture-key布局与已有来源／配置状态一起准入，再运行完整估算器。
完整估算器复用同一公式与对象数量检查；返回的`preflight_bytes`不计借用输入的多余capacity。
随后再把准备peak和已有来源／快照统一准入；当前Arena尚未完成此整作业账本。
升级Rust需复核BTree节点布局上界。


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

`TraceTexture::Authored`复用规范`DecodedTextureMip`，验证1–15个连续RGBA8级别；没有另一份作者纹理格式。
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
primary Mask 的六类材质贴图统一限制在提供的 base 级，沿用相机抖动采样。footprint 仍选择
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

## IOR／Specular 材质与数值合同

[独立 f64 参考](../tests/pathtrace_ior_specular_reference.rs) 验证统一算法档案的端点、
互易性与能量耦合；生产 WGSL 消费 IOR、specular weight、specular color 和新增两张贴图。
依据 [IOR](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_ior)
与 [Specular](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_specular)
规范，以稳定比值计算介质 F0；Specular 颜色调制后夹取端点，再乘 weight，F90 为 weight。
IOR=0 明确代表基础无限 IOR 模式，不能夹取成1。

统一模型分别求介质／导体 SS 与 MS，再以 metallic 线性混合；漫反射乘
`base*(1-metallic)*To*Ti/(PI*Ta)`，T 是介质方向反射率最大分量的补量，Ta 为其半球均值。
相同介质 F90 时反射能量对 F0 单调，固定最大 F0 分量同时决定方向与平均预算。
`Ta=0` 返回零漫反射。参考包含独立中点积分及有界解析方向函数的归一化验证；
它不替代实际 GGX LUT、生产 WGSL、PDF/PMF、GPU 白炉或两 ABI 验收。

此连续模型在默认纯介质／纯导体端点保持原表达，有色半金属会改变原先先混合 F0、
再逐色耦合的结果。实现使用明确的新单一算法档案并记录这种差异，
不按参数是否中性切换隐藏公式，也不承诺旧半金属的逐值图像等价。


`material_input::map_material` 是无 I/O 的正式 Domain Material 映射入口：宿主提供已授权冻结
纹理的索引回调，core 不依赖 Arena／Project／Editor。宿主先授权完整七槽资源闭包；AO 不乘入
物理积分，映射只回调六个实际采样槽。Unlit／MatCap 明确返回 Unsupported；零因子合法，非零作者因子若不能在CPU转换后
保持有限且非零f32也返回 Unsupported。作者值保留 f64，不截断或回写作者。
该检查允许f32 subnormal，仅是CPU narrowing契约；[WGSL浮点规则](https://www.w3.org/TR/WGSL/#floating-point-evaluation)允许算术flush-to-zero，正常因子乘积也
可能下溢。这些极低量级的GPU正支持和跨后端精度尚未资格化，不据输入通过声称所有物理
正分量都能跨后端保持非零。正常范围的u24选择端点仍须独立GPU验证，不能据此放宽。IOR 先在 f64 计算稳定比值再转 F0，
IOR=1.5 保持旧 0.04f32 的位，IOR=0 独立模式，极大有限 IOR 不先窄化成无穷。

canonical Material 为32个16-byte records（512B）：原20个records保持偏移，record20为
`[reserved0, IOR_F0, weight, IOR_zero_mode]`，record21为`[specularColorRGB, reserved0]`，
record22–25／26–29为weight／color Binding。两ABI共享字节；MR patch仍只写原factor record的
16B，record30为coat weight/roughness/raw IOR，record31为linear tint；weight0两条全零。
refit保持整个material／texture字节。预算按512B和六槽purpose keys核算，原上限保留。
weight读取线性Alpha，color读取sRGB解码RGB；同图不同用途使用不同cache key。新增槽沿用
UV0–3、transform、wrap、min／mag／mip、primary footprint及Mask过滤策略。

Prepared 与 Renderer profile 显式标识 material30／IOR／specular／F90及采样模型；
当前四种Renderer身份还绑定布局与编译时运输变体，
旧算法快照拒绝。CPU逐字节、digest、独立GPU加载与实际Job覆盖分别见
[ABI bytes](../src/pathtrace/prepare/abi_bytes_tests.rs)、
[GPU material probe](../src/pathtrace/prepare/abi_gpu_tests.rs)和[两ABI Job](../tests/pathtrace_abi.rs)。
新增验证代码不等于所有平台已验收；实际运行和性能结果由本次交付证据记录。


### MS 方向 proposal

物理SS／MS／diffuse、energy LUT与外层lobe PMF不随这个采样策略改变。令
`a=max(roughness²,.001)`、`L=ln(1+1/a²)`，horizon密度为
`qH(mu)=mu/[PI*(a²+mu²)*L]`，其CDF为`ln(1+mu²/a²)/L`，反函数为
`a*sqrt(expm1(u*L))`。MS实际密度为`eta*qH+(1-eta)*mu/PI`；
`eta=15938355/16777216`精确对应u24票数，余下838861票由`1-eta`得到，
不用独立舍入的0.05。现有u.x用于选内部proposal并条件重映射，u.y仍为方位角，
不增加SampleKey维度。SS VNDF、diffuse cosine与delta保持原采样形式；几何法线剪裁
仍产生null，不重采、不按生存率归一化。NEE／continuation／反向eval均使用完整混合PDF。

每个非delta prepared BSDF缓存一次L，NEE/eval另有密度算术；选中MS时有条件反CDF与
平方根，选中horizon分支另有expm1。小z采用6阶Horner以保留正常范围first-positive
u24 bin。没有新增持久数组、LUT texel或读取；这些成本不是“只有选中MS才发生”。
新profile含`ms-horizon95`，旧cosine-MS profile与shader SHA均不能静默回放。
该proposal的数值、旧194炉和固定性能门禁需分别报告，源码接通不代表均已通过。

## 固定 Pipeline CPU 布局

`PipelineCache::static_cpu_metadata()` 在 GPU 创建前组合固定登记部分：Core 的一服务
`PipelineCache` typed registry/domain 分项，加 trace 20个有界编译key、display 一个key的
Pool resource/tree heap。Pool header 已在 `PipelineCache` 的 value Arc 中，只追加 heap，
不重复加 Pool/T 内联；GPU physical bytes 和 ledger referent 由原 owner 单独负责。

Core 的 `SharedGpuPool::static_registered_cpu_metadata` 是 registered 子集，不是完整 lifetime
forecast。非空 Unknown nested 返回 None；空集合保留 Unknown 知识，但没有 T，可报告空树
直接上界。transient=0 只表示该字段范围排除了 transient，不能据此推导运行期没有退休、工厂
或外部 owner。原完整 Pool forecast 对缺失 lifetime bounds 返回 MissingBounds 的行为保留。

trace layout descriptor 使用固定9项数组，Compact4取前5项、Extended8取9项；binding编号、
Uniform/Storage访问权限和COMPUTE visibility不变。trace/display两个实际factory通过既有
PoolValue只给其handle-only T登记owned nested Known(0)。cache hit不升级原Unknown记录。
physical auxiliary bytes仍是原0值，driver/compiler/opaque wgpu内存依旧未知，不能解释为0。

静态结果的 factory_owned_heap_upper_bytes=0 仅指这两个固定factory的Cell直接owned临时heap：
数组在执行栈，handle是内联，WGSL来自静态borrowed文本；执行栈、backend和最终resource Arc
不在这个窄字段里。外部强/历史Weak、普通析构尾、退休与eviction仍由固定missing_lifetimes标记，
没有可让调用方关闭缺口的complete分支。后续StaticJob plan须补齐这些条件及其它owner再做准入，
本结果不能独自关闭CLI完整512 MiB预算，也不是新Renderer profile或GPU性能资格。

CPU回归使用实际fixed-array helper、固定keys、typed Core/Pool布局和纯CPU Pool创建，需显式
`--features pathtrace`；shared wasm检查也应带此feature。CPU通过仅证明descriptor属性和布局组合，
两个wgpu factory实际创建、Native运行与GPU视觉效果仍需各自验收。

## 定长无订阅读回的实际资格

`RenderJob::qualify_static_recipe_profile_with_no_wake_frames` 仅接受原静态 Job 的 fresh 状态，
保存原 `FrameResourceLimits` 和私有 qualifier。`new_static_recipe_frame` 由该资格创建容量为1
的 frame；checked 单调序号不会因失败构造而复用。Job 和公开 Tracer 编码入口均校验实际
owner、限额、容量与封闭状态，调用方参数或布尔值不能替代资格。

每帧 signal 许可在 signal/readback/result/callback 分配前消耗，重复申请拒绝；take 即封闭，
即使没有 signal 也不能重新使用。受限 signal 在 Native/Web 创建 wake Box 前拒绝订阅，
同 qualifier 与序号检查在登记时再次执行。self-Weak 防止经唯一 Arc 的可变引用整体替换资格；
历史 Weak、外部别名和 allocation 退役尾仍不属于完整许可。

qualifier referent 以实际 Arc Layout 单计，frame/signal 使用实际类型布局，别名不重复计费。
`RendererManagedPlan` 始终为 `Incomplete`：prospective13、普通 Job 资格12、严格帧资格11项
Missing。严格路径仅闭合 `FixedFrameAndSignalNoWakeNotProven`，不把其它缺口当作0字节。

## 受控法向视角的 R1 配方入口

`RenderJob::new_controlled_normalview_r1` 新增一个范围明确的运行资格入口，不改作者格式。
它先验证真实 Scene、相机和设置，借用的私有 token 同时进入估算、材质因子验证、打包和
prepared 最终核对。普通 `prepare` 与普通 `PathTracer` 构造仍拒绝这类粗糙清漆；调用方不能
提供 valid/profile 布尔值。Host 负责已有来源读取权限，Renderer 不读取 Project。

首范围为单个固定local +Z平面quad、无贴图/透明/Thin/发光/解析灯、1×1白环境，
coat weight=1、roughness=1、IOR=1.5、tint=0，正交法向相机、64²、CounterHash、无RR/接收面。
采样资格为两组的并集：1SPP/种子0–7/depth1或2，以及2、16、64SPP/种子0或1/depth2；
其它SPP、种子或深度组合不在范围。允许实际桥接保留的四个精确 +Z 法线，以及一个未使用且完全中性的
默认材质；命中实例仍引用真实作者材质。源与配置离开范围返回 Unsupported，作者值保留。
该范围尚不授通用粗糙涂层支持。

世界变换只接受六个明确的精确signed-permutation矩阵。identity保留上述原采样域；其余五个
world normal为−Z、±X、±Y，限定seed0/1SPP/depth2，相机position=2C2/up=C1。
这些矩阵可由规范dyadic quaternion TRS精确产生；四个侧面代表是120°旋转，常规90°作者值
不被round或snap进资格。ModelBridge保留实际作者矩阵，shader以精确swizzle将NEE方向转局部、
scatter方向转世界。canonical scatter frame的roll可与来源roll不同，仅在当前isotropic、无切线
贴图、恒白、单plane范围成立，不能称相同随机输入world方向逐位相同。
新六轴12图/49152像素有实际Metal两ABI证据：原始RGBA对齐，normal AOV等于实际世界轴，
数值落在预冻结的各轴coarse窗口。近NEE零的sign-deferred保持完整值区间，不误标trueNull。
这些检查不授任意frame、更多采样域或完整粗糙层支持。

真实材质的32记录保持原布局；新 inline prepared 状态按实际 `size_of` 进入 CPU 估算。
受控管线使用独立 key/model/entry，读取命中实例的原 coat factors/tint，不用 weight0 投影。
法向 r1 的 Heitz 等价采样保留原 u24 输入及下半球 null，base 仅因该资格证明其贡献恒零而
结构性跳过。旧 opaque、smooth 与 Thin 的 shader 源文本保持独立。

工厂设置完整配置、关闭持续 presentation 后复用原 `StaticRecipeProfile`，不新增限制状态机。
frame policy 在首次 attach 时确定：`Some(limits)` 必须使用原 Job 的 `new_static_recipe_frame`，
`None` 允许普通帧，不能授 fixed/no-wake 资格。配置、owner、device 或公开字段改变时拒绝新
work，并继续 drain 原回执。完整 managed 总预算的分配前准入仍未实现，现有 plan 继续
Incomplete，不能把本入口称完整512MiB/RSS许可。

当前该入口的 CPU/source/Naga/shared wasm、调用方编译及真实两ABI的32作业已通过。
GPU结果限定既有coarse transport包络，严格帧和配置前置拒绝有实际证据。

多采样扩展先冻结真实sample index 0–63的CounterHash输入与独立CPU均值包络，原index0参考
未改；新增非负逐轮f32加法误差和2、16、64的精确倒数缩放。实际两ABI共12图、49152像素
落在该coarse包络，ABI像素字节一致。自动流程每轮真实读回验证后才允许下一轮，分别执行
2、16、64次采样和同数读回；只有此无主动snapshot的测试流程满足snapshot_serial等于SPP。
在第二次读回挂起时取消，迟到map仅退役，不进入CPU解码准入/冻结，不替换旧验证图；
取消后的工厂与export拒绝。上述验证不授tight BRDF精度、任意采样域、其它设备或完整内存预算。

`RecipeRenderPlan` 是 GUI/CLI 共用的派生运行计划。真实 Scene 只准备一次，估算和准备复用
同一来源资格；其 private 配置不能被 DTO 的布尔值代替。普通材质改配置可共享 PreparedScene；
受控范围只有完全相同采样配置可以共享，改变种子等配置时 Host 从原来源冷建新计划。
曝光和显示曲线独立于采样配置，保留原 HDR；受控 Job 使用固定4096像素批次，Frame NoWake
资格不安装 Job wake 或 signal subscriber。GUI 在完成 CPU TraceImage 后通过既有共享帧上传
独立静态目标，完成后才注册；这条显示路径不变更受控 Job 的 presentation 配置。

已保存 QA 配方的两 ABI CLI 实际出图字节相同，静态共享帧预览与该 CLI 图像像素相同。
这些证据及配置负例不替代实际窗口/Web GPU、通用 rough 层或完整 managed 总预算验收。

内部累计、展示和读回记录现为 [Pixel96](pathtrace-accumulation-precision.md)，原前 80 字节
字段偏移保留，新增补偿量不属于历史 raw 字段。所有真实复制与资源预算按 96 字节计算。

局部极小几何的求交、法线与发光采样尺度合同及当前验证范围见
[尺度稳健性修复](../../docs/development/path-tracing-scale-fix-2026-10-18.md)。

有限光源的可见性端点、精确primitive排除和有限线段参数判据见
[宽角阴影端点修复](../../docs/development/path-tracing-shadow-endpoint-2026-10-18.md)。

普通解析矩形查询以q三重积解真实ray和平行四边形，边与direction独立2幂归一，
delta独立归一后以有界指数恢复参数；避免Gram相消和远距离灯的统一缩放下溢。
面内边界保持包含，射线仍严格`0<t<maximum`，单面发光与双向遮挡不变；
没有把NONE查询构造成FAR有限终点。q有限精度与实际回归范围以阶段证据为准。

聚光灯每个可表示的正 cosine 宽度均使用平方柔边衰减，CPU 选光功率按同一曲线积分。
显式相等的原始 TraceLight 角度保留硬锥；不同角度若在 f32 cosine 中坍缩，准备阶段
返回 Unsupported，保留原作者值。Model 桥接还检查 f64 作者角度窄化为 f32 时的坍缩，
不会将非零柔边静默转成硬锥。该保证不等同于任意窄角画面的连续平滑。

取消退役、HDR 采样支持、偏斜面积灯和窄聚光灯的修复与当前验收范围见
[四项审查缺陷修复](../../docs/development/path-tracing-four-fixes-2026-10-20.md)。
