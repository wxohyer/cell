# 渲染整合施工记录

用户于 2026-09-15 批准[实施计划](render-pipeline-integration-plan.md)，最终使用四冲程内燃机工程验收场景运行。
分支 `codex/render-pipeline-integration`；起始源码 `efae72c`；批准计划提交 `b033aef`。
不自动保存或丢弃用户工程的未保存作者状态。

## R00 · 可观测基线（已验证）

新增每次成功资源更新的 CPU decode bytes、几何/纹理 cache hits 与 skin palette allocation 计数。
它们不是 GPU timestamp、驱动显存或来源 I/O。补同设备两个独立 renderer 与同 renderer 再次更新的像素/计数基准。
现有 Scene CPU 基准保留 saved-only 入口，另增 current-author 只读入口并报告 author_dirty。

固定旧二进制 `/private/tmp/cell-1c59-tests6`（SHA256 `ac2d1951208d9586bc3475be70be203b514cc76dffad7bde19f3f64d56aee6e4`）
测得 Apple M4/Metal、800×600、3轮未清OS文件缓存：FX工程机械模型完整PBR首帧中位3079.07ms；
原Petrol_Engine工程3076.37ms。纹理逻辑驻留473,956,352B。该二进制完整构建提交未验证，不能作为精确HEAD构建结果。
读取/校验、CPU准备/编码和submit/wait分开记录；submit/wait不等于硬件GPU计时。
日志位于 `/private/tmp/r00-fx-model-baseline-metal.log` 与 `/private/tmp/r00-original-model-baseline-metal.log`。

目标工程 Main.scene 当前 author_dirty=true，旧 saved-only CPU 基准因此拒绝；未为了基准执行保存。
当前源码复测结果如下；后续阶段分别记录。


当前源码 Metal 基准 `resource_preparation_metrics_native`：1项实际执行通过。
两个实例只产生1份几何/纹理；同renderer再次update解码/上传均0，cache hits各1；
第二个renderer仍重新解码96B几何/16B纹理并上传324B几何/16B纹理，像素与第一个一致。
这是小fixture的可重现计数，不作为真实模型耗时收益。日志 `/private/tmp/cell-render-r00-gpu2.log`。


当前R00源码二进制SHA256 `7a9d708bd1f4134701192e668630867413344e7e3e1e83762b97167fc1fcd2ee`：
current-author Scene CPU与saved Model Metal基准各1项通过，编译期6项关键源码指纹吻合。
Project/Author revision=93/7、dirty=true；Scene snapshot 3013.26ms、读取502,837,700B；
Scene sample P50/P95=6.693/7.156ms，机械only=6.416/6.958ms，FX kernel=0.012/0.023ms。
Model首帧3轮中位4611.84ms；此数与旧二进制的3079ms不能直接作回归结论，系统负载/构建未对齐。
后续以固定R00二进制同条件对照。每轮只有首帧资源update，后3帧未将last-update数字重复计为上传。
持久证据：[Scene CPU](evidence/render-pipeline/r00/scene-cpu.json)、
[Model Metal](evidence/render-pipeline/r00/model-metal.json)、
[源码指纹](evidence/render-pipeline/r00/source-manifest.json)、
[双renderer](evidence/render-pipeline/r00/two-renderers-metal.txt)。

R00共享render接口 wasm32检查通过（`cargo check --locked -p render --target wasm32-unknown-unknown`）；文档检查279篇通过。

## R01 · MatCap正确性（已验证）

非均匀四象限MatCap、无网格UV的新Metal回归已在原shader失败：实际[188,0,0,255]，预期[0,188,0,255]。
测试继续覆盖相机绕光轴旋转后视空间取样，不以旧纯红贴图测试替代。


R01已修复：视空间法线、top-left Y方向、绑定UV变换、只采样一次MatCap。
原综合回归的注释误称纯红素材，但实际浮动引用已是四象限；修正了依赖二次采样错误的旧红色期望。
全部16项Static Scene Metal像素测试通过，render wasm32检查通过。
证据：[R01 Metal](evidence/render-pipeline/r01-metal.txt)。


## R02 · 蒙皮预算与复用（已验证）

新增动态palette准入、驻留/上传计数和只保留当前姿态的跨update缓存。
同姿态两个实例只分配1份；再次update上传0；一个实例换pose只分配新增1份，恢复旧pose时淘汰不再使用的变体。
超限拒绝保留旧统计和像素。固定identity与在途峰值仍明确不属于本阶段动态预算。
全部17项Static Scene Metal像素回归通过；render + cell_editor wasm32调用方检查通过。
已给Model/Material/Thumbnail显式添加16/4/4MiB动态额度，Scene沿用64MiB默认。
证据：[R02 Metal](evidence/render-pipeline/r02-metal.txt)。


## 已有回归期望维护（已验证，独立提交）

R03调用方全量测试运行462项：443通过、16显式忽略、3失败。3失败分别把已存在的7个Adapter/4个全局浮层
错误期望为6/3，已在未含R03的固定R00二进制复现，不是Picker修复引入。
将两项注册测试改为核对完整domain集合与幂等性，浮层测试核对四个具名Widget身份；三项分别复测通过。
证据：[三项复测](evidence/render-pipeline/stale-expectations.txt)。其余未作无关产品修改。


## R03 · 有限Picker缓存与快照退租（已验证）

为primitive、几何/BVH、场景索引与旧+候选retained增加限额；BVH构建前准入。
替换和refit在完整验证后原子生效；host接受新快照即退租，不依赖hover/encode。
按renderer约定跳过零缩放；非零不可逆变换在缓存替换前拒绝。
独立Weak探针：16次revision替换只保留1份，失败候选保留旧primitive，clear后全部释放。
三维lib47项、Scene Adapter lib12项通过；app新增接受快照退租测试通过，其他全量结果见上一节；
cell_3d + scene_editor + cell_editor wasm32检查通过。
证据：[三维回归](evidence/render-pipeline/r03-three-d.txt)、[Scene Adapter](evidence/render-pipeline/r03-scene-editor.txt)。
retained统计不含解码转换scratch、分配器开销与查询临时数组，不把它称为整个进程物理峰值。


## R04 · 暂停/静止场景不重复求值（已验证）

以完整来源身份、clip、TimeSample（含fraction与request generation）、looping和Draft建立成功求值键；
相机/选中状态不进入该键，显式Fit是一轮强制边界求值，失败不提交缓存键，空Scene明确清空FX。
真实Metal小场景回归：初次准备1次，4次暂停相机重绘后仍为1次、时间仍0.5s，像素随相机变化。
同时验证Fit只增加一次、同刻Seek、播放推进、Draft更新/取消、失败后修复、Scene→空→Scene。
GPU1项、时钟CPU3项、SceneEffects CPU8项通过；cell_editor wasm32检查通过。
此处不是内燃机GUI的10秒Orbit验收，也不声称相机重绘GPU上传为0；最终运行覆盖层阶段再做整体验收。
证据：[R04 Metal](evidence/render-pipeline/r04-metal.txt)。


## R05a · 过期只读任务协作取消（已验证）

Scene读取使用独立pending_read，不触碰SceneEdit/Project Command；模型、动画、材质、图片和缩略图使用每job新token。
取消不释放TaskHost/pending槽；完成回执消费后才能启动下一job，Cancelled不进入永久失败或Busy重试计数。
所有payload与ImportRecord/Animation链保留同一Context；同步Gaussian/图片解码只在前后检查点协作取消，不称为可抢占。
首块后取消使用真实授权Port证明：Model主体、动画关联和Material只读取1个blob。图片门闩验证取消可重试，
当前未固定图片即使离开Browser可见范围仍保持读取；显式关闭不再需要的full读会取消。
Scene取消回执保留与已发布编辑跨场景消费回归同时通过。控制器90项通过、2项真实项目/GPU测试按声明忽略；
cell_editor wasm32检查通过。证据：[R05a控制器](evidence/render-pipeline/r05a-controller.txt)。
本提交仅接取消与priority标记；真正只读优先调度/取消回执无条件drain在R05b完成，不能把字段当作已生效调度器。

## R05b · 只读优先调度与回执排空（已验证）

统一顺序为作者刷新/已派发根任务、Model、Material、Image、Thumbnail；需求与实际占槽分开。
高优先需求先取消低优先只读，再无条件消费所有取消回执，避免根读取等待后台退出而后台回执无法消费的循环。
Scene/UI/Blueprint 等待被取消读完成后才查询作者数据；Blueprint 用 key/attempted 判断实际刷新需求。
Material 尚无 key 的 wanted 保持轮询，获得准入后自动重新授权；Image 完成时保留防重复 pending 仍能重新授权。
缩略图的直接 refresh 和 GPU 移交/回执也使用同一门禁；未重授权不发布，匹配回执仍消费，不误释放其他 key。
新增门闩回归覆盖三个作者视图抢占、图片恢复、keyless 材质自动继续、等待期间缩略图不查询 metadata。
控制器92项通过、2项显式忽略；cell_editor wasm32检查通过。
协作取消不抢占正在同步解码的函数，也不等于底层锁已退出；正式写入仍沿用原Command与回执语义，不自动重试未知写入。
证据：[R05b控制器](evidence/render-pipeline/r05b-controller.txt)。

## R06 · 正交显示合同（已验证）

cell_3d::display 提供用途、着色、光源、质量、性能、可见状态与显示预设 DTO；运行时钟不进入解析器。
render 解析 requested/actual/demand/降级原因，兼容旧 BaseColor/Scene/MaterialPreview，双灯与 IBL 分开。
可将解析结果应用到现有 StaticSceneView；LightingSource::None 仅禁用直接光，不改写作者材质或旧环境项。
当前未支持的 FlatColor/Shadow/Bloom 如实回退，未提前开放 UI。上传/解码额度在此只是调度输入，R13才执行。
3项策略/时钟独立性/旧视图兼容回归通过，render + cell_editor wasm32检查通过，文档280篇检查通过。
R06没有改变默认画面或资源读取；下一阶段补真实 FlatColor，再接按需读取。
证据：[R06策略](evidence/render-pipeline/r06-policy.txt)，合同见[显示策略](../../render/docs/view-policies.md)。

## R06b · 真正的 FlatColor 覆盖（已验证）

Shader 的 FlatColor 分支先于作者 MatCap/PBR：Opaque 不采base，Mask/Blend仅保留base alpha，RGB使用因子×顶点色。
MatCap 为RGB纹理，alpha来自tint×顶点色；同时修正选择遮罩错误读取MatCap存储alpha的问题。
FlatColor不受曝光/tonemap影响，旧BaseColor继续可用；显示解析器已支持此模式，尚未提前切换默认编辑预设。
18项真实Metal像素测试通过（含新增Opaque/Mask/Blend/MatCap覆盖），render + cell_editor wasm32检查通过。
此阶段减少shader采样，不声称已减少资源I/O或上传；它们由R07接入。
证据：[R06b Metal](evidence/render-pipeline/r06b-metal.txt)。

## R07 · 同一需求贯穿读取和 GPU 准备（已验证）

先授权完整descriptor/manifest图，再合并实际Material与Effect用途后读取payload；旧load保持FULL兼容。
默认Scene保留BaseColor/UNLIT，仅裁无关PBR maps；显式Edit Fast才使用FLAT。MatCap维持RGB语义，
Mask/Blend只保留base alpha；工作室自定义Model用GeometryOnly，不读随后被替换的原材质贴图。
GPU准备消费source同一需求，裁texture decode/upload而保留完整声明UV校验；材质cache纳入需求变体。
未准备的Lit要求在修改目标前拒绝。策略变更取消旧generation，两处EditorDocuments同步均接受同作者revision的新demand；
资源升级只重做资源准备，不重采样冻结动画/FX。

快照读取17项（Asset11+Scene6）、控制器93项、实际文档双入口同步1项、Metal22项、暂停需求切换Metal1项通过；
策略3项通过，render + cell_editor wasm32检查通过。生成物为正式测试证据，不以编译代替GUI验收。

内燃机FX验收项目只读实测，仍是Project93/author7、dirty=true，未保存/丢弃已有编辑：
完整payload 502,837,700B，Edit Fast 28,881,348B（减少94.26%）；两次descriptor均668,017B，
120个机械/FX相位输出数量完全一致。单次顺序实测快照读取3,933.80ms→1,409.89ms；
OS缓存未清，不能将此作为稳态加速倍数或首个真实画面时间。尚未解决全部快照等待，渐进加载在R14。
固定同一二进制SHA256 e9d86945b5ef6d0b1b9d3afd98ea87b2b5af67c65d349ca6925c59e8094e03ae。
证据：[实测摘要](evidence/render-pipeline/r07-engine-summary.json)、[完整读取](evidence/render-pipeline/r07-engine-full.txt)、
[Fast读取](evidence/render-pipeline/r07-engine-fast.txt)、[Metal](evidence/render-pipeline/r07-metal.txt)、
[文档同步](evidence/render-pipeline/r07-document-sync.txt)、[暂停](evidence/render-pipeline/r07-paused-metal.txt)。

## R08 · 共享且有界的已验证 CPU 资源（已验证）

新增ResourceCache：raw/decoded/scratch/总预算，先reserve后prepare，single-flight、独立取消、失败回滚与未引用LRU。
leader仅token取消时不会中断其他等待者；异常强制drop才唤醒followers重新选举，明确不承诺这种drop仍只读一次。
返回的mip叶/geometry decoded Arc也保活并继续收费。ProjectController统一注入服务，快照/FX保活owner，
缓存命中仍授权descriptor、校验typed用途和污染previous，准备完再核对根与revision。
VerifiedPrimitive/Mips只有规范decoder能构造，renderer核对内容/布局指纹后复用，不从任意数组声称已验证。
Scene、Model、Material、Thumbnail、FX与Picker接规范Mesh/Texture结果；高斯源数据共池仍属R10b。
需求集合显式传入解码：同Blob异布局不等于两份纹理都已被请求。

缓存生命周期13项、Asset快照17项、Scene快照6项通过；Editor全量458通过/19显式忽略。
3个Gizmo测试超过60秒最终均通过，原因是测试辅助逐像素搜索手柄，不是cache死锁；全量耗时243.58s。
Static Scene Metal25项及Material、Mesh/skin/Gaussian、Scene FX三个调用方Metal检查通过；wasm32检查通过。

内燃机同一只读会话、两次FULL快照且previous=None：首轮643次准备，第二轮仍643、643次cache hit，
第二次payload读取0B；两份全部几何/原始块Arc共用。raw502,837,700B + decoded505,805,820B = 1,008,643,520B，
关闭第一份仍保活，全部关闭clear_unused归零。Project93/author7、dirty=true不变。
首份含CPU解码6,528.40ms，第二份授权/校验+cache1,449.30ms；不是GPU首帧，不能与R07仅读取计时直接比较。
原始固定二进制SHA256 5db395b62cd3ef7242270a1fa18377d6e6648e827aa8a6e443a3f4be26d0a98a。
后续R14解决完整就绪等待；R09/R10开始GPU设备账本和实际分配共池，不将CPU共用称为GPU共用。
证据：[CPU缓存](evidence/render-pipeline/r08-cache.txt)、[Editor](evidence/render-pipeline/r08-editor.txt)、
[Metal](evidence/render-pipeline/r08-metal.txt)、[预览调用方](evidence/render-pipeline/r08-preview-metal.txt)、
[内燃机摘要](evidence/render-pipeline/r08-engine-summary.json)。

## R09 · 设备域、双层账本与显式提交寿命（已验证）

DeviceResources拥有同一Instance/Device/Queue与预算域，RenderContext新建设备接owned handles，额外Context克隆域。
已迁全部25处既有构造点（含Editor/测试/benchmark/高斯示例），避免每个Context暗建一份独立预算。
DeviceBudget提供消费者工作集、兼容physical key去重、reservation/commit/rollback、PhysicalLease与逐提交FramePins。
实际Metal探针先reserve再分配128B buffer，两Context共享域、两消费者各自完整计费，队列完成回调后退账。
foreign pins即使generation数值相同也拒绝；device lost仅处理确认终端状态，不拿surface resize当销毁。
普通Context drop不保证lost callback；Host仍须poll至完成或确认destroy后invalidate，该接线在后续正式分配迁移中落实。

账本14项（独立rustc及Cargo两种构建）通过；真实Metal队列/跨域2项通过。
cell_editor/render/gaussian_splatting原生all-targets检查通过；Web共享库及新增device_resource_domain测试编译通过。
一次过宽的wasm all-targets检查包含已有原生专用atlas/vector单测和criterion benchmark，因pollster/criterion在Web不提供而失败；
未为此加无关依赖，改用上述正确目标门禁。记录见[原始限制](evidence/render-pipeline/r09-wasm-all-targets-limit.txt)。
R09是账本/生命周期完成，原有GPU分配尚未逐类纳管，不宣称整应用GPU总预算已生效；从R10开始迁移实际分配。
证据：[账本](evidence/render-pipeline/r09-budget.txt)、[Metal](evidence/render-pipeline/r09-domain-metal.txt)，合同见[设备资源域](../../render/docs/device-resources.md)。

## R10a · 静态 GPU 共池与 Host 提交保活（已验证）

Geometry/Texture使用设备级SharedGpuPool，Material uniform私有但计费；同Scene弱scope复用consumer，跨版本同内容表示复用。
整批候选先reserve再创建；新纹理用upload fence，实际绘制由UiGpuFrame.pins绑定对应encoder提交。
Host的Native poll-only与关闭前有界Wait已接入，pending不制造持续新帧。
交叉审查修复了commit失败提前退账：try_commit失败保留reservation，GPU值先析构再回滚。
目前27项pool/ledger、28项Metal、材质/模型预览Metal、暂停Scene Metal和Host20项测试已通过；
Web生产库与cell_editor/eui_winit/gaussian_splatting Native all-targets调用方检查通过。
初次回归中的旧“换Model版本必重上传”期望已改为按内容表示验证；空Scene恢复采用新scoped renderer，计数从1开始。
纳管范围为Geometry/Texture/Material uniform，动态skin/instance、view targets、FX/Gaussian/UI与pipeline辅助分配按后续阶段迁移。
证据：[设备池](evidence/render-pipeline/r10a-pool.txt)、[Metal](evidence/render-pipeline/r10a-metal.txt)、[Host](evidence/render-pipeline/r10a-host.txt)、[暂停](evidence/render-pipeline/r10a-paused.txt)。

## R10b · FX/Gaussian 不可变源共池（原生验证完成，Web待整合门禁）

FX 与 Mesh 规范完整 mip 表示共池；FX 代理按自己的20B布局共享，原纹理atlas仍显式LOD0。
每帧相机/实例在整批准入后创建、计费并冻结，上传和绘制均有FramePins。共享规范包装和
plain child对应关系验证失败不能触发GPU分配。场景/特效预览复用所属consumer。
Gaussian 源协方差/透明度/SH共享（288 B/splat），各视图相对坐标和排序索引独立（16 B/可见splat）。
先CPU f64减原点后转换，避免GPU高低位浮点重结合导致大坐标精度回退；Metal已实际验证
1e12坐标下0.25位移。storage不支持或单绑定超限采用完整私有实例fallback，不截断。
准备失败保留旧画面；项目/精确来源版本单独保留，不用物理指纹代替授权身份。

实际Metal FX4/4、Gaussian2/2；Gaussian渲染CPU2/2、指纹3/3通过。FX初轮新夹具的bounds
未保守覆盖f32编码值，修正夹具后全绿。图形管线/布局/sampler后续R11迁移，不能据此声明全应用GPU覆盖。
证据：[FX](evidence/render-pipeline/r10b-fx-metal.txt)、[Gaussian](evidence/render-pipeline/r10b-gaussian-metal.txt)、
[CPU](evidence/render-pipeline/r10b-gaussian-cpu.txt)、[指纹](evidence/render-pipeline/r10b-gaussian-fingerprint.txt)。
合同：[FX](../../render/docs/courseware-effects.md)、[Gaussian](../../render/docs/shared-gaussian-resources.md)。

调用方原生测试：模型/蒙皮/Gaussian预览2项、暂停Scene含FX的相机/草稿回归1项通过。

## R11a · Mesh 惰性管线与 Studio 共用（原生已验证）

Renderer构造不再预建约30条管线；实际pass/材质/镜像变体按需创建，同设备复用。
共享布局、默认白图/黑Studio/identity skin、精确wrap/filter/maxLOD sampler与完整Studio图。
默认资源16484B、Studio274416B计入设备与consumer；未知驱动对象字节不虚构，独立报告创建对象数。
Material sampler参与整个候选提前预留；默认图/Studio上传用tracked submission；CPU卷积在设备锁外。
调用方编码后再次pin，覆盖首次惰性创建的辅助租约。动态ViewTarget仍待R16/R13纳管。
实际Apple M4/Metal30项通过，含构造零管线、首draw两条、第二视图零新增、镜像增加一条、Studio共享及拒绝保旧画面。
FX/Gaussian辅助管线仍在R11后续小提交完成；Web待整合检查，不声称浏览器验收。
证据：[Metal](evidence/render-pipeline/r11-static-metal.txt)，合同见[共享辅助资源](../../render/docs/shared-static-auxiliary.md)。

## R20a · 通用独占工作区容器（已验证，应用暂停接线待R20b）

Workbench保留原控件和布局权威，独占层占满标题以下至底边；active tree只含标题与运行内容，
all tree仍供数据绑定和回执寻址。进入时取消分隔条/页签拖动，底树无layout/paint/input traversal。
46项Workbench回归通过，含带计数器的隐藏树验证、原几何恢复、原Panel最大化时标题仍保留。
这不代表应用的GPU预览/逻辑时钟已暂停，后续VisibleViewSet/FrameDemand仍需接线。
证据：[Workbench](evidence/render-pipeline/r20-workbench.txt)。

## R19 · 独立场景执行会话（CPU已验证，界面接入待R21）

SceneExecutionSession接受授权来源快照，不接收Draft或Project写端口；拥有独立run_id、取消token、
观察相机、时钟、逐Animator选择和SceneEffects运行态。Start返回独立高质量读取ticket，
完成后核对来源/闭包身份；Stop隔离迟到回执。默认播放顺序遵守Animator.clips作者配置。
暂停不推进求值且保留相机交互；失败保留上一完整样本；已确认dirty作者状态保持原样。
10项执行会话及既有SceneEffects8项CPU测试通过（另1项GPU默认忽略）；覆盖多Animator、
20次Start/Stop释放、取消、无效dt及dirty不变。运行层UI和真实项目尚待接入/验收。
证据：[Session](evidence/render-pipeline/r19-session.txt)、[FX兼容](evidence/render-pipeline/r19-effects.txt)。

## R15 · 可验证渲染图编译器（CPU已验证）

类型化纹理/缓冲句柄含图身份与版本；校验格式、尺寸、采样、使用方式、初始化、反馈冲突和环。
输出/副作用反向追踪剔除无用pass，保留读后覆盖执行顺序；确定性拓扑和完整描述符生命区间
生成transient复用槽。导入目标不由图销毁；图签名只作缓存候选，不能替代结构比较或授权。
17项CPU回归通过，集成模块已通过原生依赖编译；实际GPU编码迁移在R16继续，尚不把描述图视为执行完成。
证据：[Graph](evidence/render-pipeline/r15-graph.txt)，合同见[渲染图](../../render/docs/render-graph.md)。

## R11b · UI与ExternalImage设备计账（原生已验证）

UI atlas/mesh/uniform、SVG geometry/gradient/resolve/MSAA、RGBA raster及ExternalImage实际分配接总账。
Host用fallible构造与聚合prepare_frame，后续失败恢复旧atlas和painter plan，避免新atlas配旧UV。
Queue上传和当前实际采样的ExternalImage用FramePins；跨registry物理目标只计一次，替换的旧Arc/提交仍计费。
生产者view的目标工作集绑定后续R16接入。驱动内部不可查询的对象开销不伪造为精确显存。
UI CPU14项通过（4项GPU默认忽略），实际Metal ExternalImage6、vector3、共享atlas1、managedvector1通过；
Host20项通过。Web待整合门禁；跨类型池统一回收和动态分段上传仍在后续阶段。
合同见[UI设备资源](../../render/docs/ui-device-resources.md)，证据文件r11b-*。

## R11c · FX/Gaussian 辅助管线按需共享（原生已验证）

两类managed renderer构造均零GPU对象；第一次有效prepare只建立本批实际管线，随后同设备复用。
FX固定支持包与实际Alpha/Additive分开；Gaussian按storage ABI、颜色/可选depth格式精确签名，
布局和shader可跨兼容输出格式复用。所有aux与源/动态view一起预reserve，失败零部分创建；
Prepared持有consumer租约并pin，encode不再分配。fallback不再嵌套额外Gaussian renderer。
FX实际Metal5/5、GaussianMetal3/3及CPU3/3通过，含首次0创建、跨view复用、预算拒绝、
格式差异、inflight保活和驱逐重开像素等价；既有巨大坐标和冻结帧仍通过。Web待整合门禁。
证据：[FX](evidence/render-pipeline/r11-fx-metal.txt)、[Gaussian](evidence/render-pipeline/r11-gaussian-metal.txt)。

## R16 · 实际pass迁图与视图目标计账（原生已验证）

编译图的pass顺序直接驱动Clear、环境、Opaque、Grid、Transparent、线性FX/Gaussian回调、
Selection Mask/Filter、Display、Selection Composite、Gizmo。关闭Feature不注册pass与目标。
HDR/depth/selection目标及16B filter uniform按compiled transient slots统一准入；显示输出通过
bind_consumer共享物理账。resize预算拒绝保留原目标/图/统计；关闭selection立即退役资源，提交pins保活。
调用方编码后调用view.pin_frame与renderer.pin_frame。camera/instance分配及分段上传仍属R13。
实际Metal旧静态30/30、新图目标2/2、图模板CPU3/3通过；3个旧预算夹具改为纳入真实view成本，
保留原先拒绝阈值目的。Web整合检查曾被并行R13 callback的非Send staging捕获阻断，已交其修复，不标作通过。
证据：[原有像素](evidence/render-pipeline/r16-static-metal.txt)、[目标](evidence/render-pipeline/r16-target-metal.txt)。

## R13a · 完整描述图与分批驻留准备（库已验证，应用接线继续）

SceneLoadPlan.describe先完成全部descriptor/引用/权限/作者校验，再发布只读计划；step逐批读取/
准备，保留同一generation取消token。readiness/residency_generation独立于作者版本与动画时间。
失效权限/身份/作者变化终止整个generation；坏/缺payload隔离相应资源，其余ready draw保留。
retain_ready_draws过滤已求值draw而不替换动画变换。完整load_with_cache兼容入口循环消费计划。
每批payload字节/对象数严格有界；QueryPort仍整blob读取，超大blob报告所需预算，由host显式
扩大后台IO批次，不把它冒充GPU每帧预算。单canonical解码尚非子块游标，仍待后续CPU细分。
Scene快照11/11、Asset17/17及scene_editor Web库检查通过；step_with_yield允许Host提供真实
浏览器timer让步，Ready Future不算让步。应用渐进显示后续R14接入。
证据：[Scene](evidence/render-pipeline/r13-plan.txt)、[Asset](evidence/render-pipeline/r13-asset.txt)，
合同见[分批加载](../../editor/scene/docs/progressive-scene-loading.md)。

## R12 · 缩略图使用窗口设备（原生已验证）

AssetThumbnailHost从窗口UiGpuFrame安装DeviceResources，删除私建adapter/device路径；后台worker只借同一域。
主设备尚未就绪、前台仍有在途GPU工作或用户手势活跃时不启动缩略图；完成回执始终消费。
设备替换时不接收旧GpuState缓存；目标在Thumbnail消费者下创建并pin。保留已有来源身份/版本重验。
实际Metal与CPU共5项通过，证实host和生成器同一设备Arc、前台fence退役后恢复背景资格、
不同材质/模型输出及过期来源释放；异步worker故障回执不遗留pending门禁。Web待整合验证。
证据：[缩略图](evidence/render-pipeline/r12-thumbnails.txt)。

## R14 · 编辑场景逐批显现（原生与Web库已验证）

Controller先安装完整descriptor，再以同一generation token逐批推进4项/16MiB，批次之间作者命令优先。
Web通过timer真正让步；ready generation进入两处文档安装条件，不混进动画/FX采样时间键。
新资源只改变渲染/拾取集合；FX保持冻结帧并按实例绑定ready资源。实际GPU发现并修复了
pending模型仍进入selection mask的问题，高亮同样基于可绘制集合。
隐藏运行覆盖层可暂停编辑Scene的新payload批次，已发回执/descriptor权威刷新照常；
运行基线只等待作者/未知任务，明确的可取消payload读取不误阻塞Run。
Controller95项、FX9项、暂停/渐进Metal1项、最终暂停加载/作者优先级1项通过；Web CellEditor库通过，
随后纯bool门控修改Native已验证，最终整合Web仍需覆盖。此时GPU整份上传的正式替换继续R13。
合同见[渐进显示](../../app/cell_editor/docs/progressive-scene-display.md)，证据r14-*。

## R13 · Host 帧配额与 FX 流式资源（已验证，分项整合中）

`5de42e8` 接入设备上传服务、整帧 CPU/上传配额、GPU 完成与 readback 唤醒；
`d3f78f2` 将 FX 不可变源和动态数据接入相同准入。证据与准确验证范围见
[Host 及上传合同](../../render/docs/frame-resource-uploads.md)。
Static/Gaussian、正式 App 调用方与小额初始化仍按后续提交闭合，不能将这两项提交称为全应用整合完成。

## R20b · 全局浮层挂起（已验证）

ApplicationLayerHost 可挂起全局编辑浮层的活动遍历、布局、绘制与脏状态传播，保留完整对象树供必要回执更新。
独立回归验证挂起期间不参加活动树、几何不变、完整树仍可找到同一身份、恢复后对象复用；1项通过。
[原始测试结果](evidence/render-pipeline/r20-global-overlays.txt)。独占工作区主体沿用 R20a；运行状态接线与实际界面验收另行记录。

## R13 / R18 · 三维资源分帧与实际视图 Pass（后端验证完成）

Static 几何/纹理从规范解码结果按帧打包并加入共享上传队列；候选完全就绪后才原子替换。
动态相机、实例、材质与骨骼数据在上传前准入；视图、地面辅助资源及首个工作室环境都纳入设备工作集。
首次内置初始化 16,484 B、Studio 274,416 B 也先预留帧额度，命中共池为 0；小于完整初始化的整帧额度
明确拒绝，不虚构额外额度。Studio 的一次 CPU 卷积仍同步执行，字节额度不等于时间片保证。

实际方向光 shadow pass 使用相同姿态与 alpha 裁剪，支持 cast/receive、3×3 PCF 和质量对应的分辨率。
Point-only、预算不足和没有有效投影对象有明确状态；没有实现多灯种阴影或 Bloom。
资源打包、动态视图与阴影共用候选/帧保活边界，本次在同一后端提交收拢，App 交互接线独立提交。

动画热路径对强保活的不可变模型只验证一次并复用几何身份；新模型 owner、同版本替换及骨骼上下文仍校验。
最终完整 Metal 验证：[Static 38项](evidence/render-pipeline/animation-prepare-static-metal.txt)、
[Streaming 6项](evidence/render-pipeline/animation-prepare-streamed-metal.txt)通过。
包含显式初始化额度、低额度流式、暂停后台 producer、目标预算、阴影像素、透明与骨骼等回归。
当前实际工程 CPU/GUI性能对照及新组合根的 Web运行仍在后续整合中，不以这44项称全链验收完成。

## R17-R22 · 显示设置、独立运行与最终验收（已验证）

Scene 的显示面板复用同一 DisplayRequest，提供 Fast/Preview/Studio、着色、直接光、曝光、IBL、
环境背景/强度/旋转、方向光阴影和质量设置。它们是视图偏好，不改作者正文、播放时钟、Revision、
dirty 或 Undo；只读项目仍可调整显示。运行、暂停、终止位于活动 Scene 的 Workbench 顶栏。

Run 使用当前已确认作者快照及独立 run_id、时钟、Animator/FX 状态和相机，覆盖顶栏以下工作区；
旧编辑读取回执先排空再启动运行读取。Pause 冻结逻辑但保留相机交互；Stop 取消读取、释放运行视图并
恢复原 Scene、Project 面板、编辑相机、焦点和第 0 帧时间轴。20 次真实 GPU Run/Stop 后设备账本
保持 291,497 B、17 个物理资源、2 个消费者，reserved/submitted 为 0，作者状态不变。

内燃机分批读取由每批 4 个对象调整为 64 个对象，仍受 16 MiB、逐 blob yield 与取消检查约束；
同一二进制热缓存对照从 245 步/30.706 s 降到 34 步/4.066 s。不可变模型动画准备 p50 从
250.967 ms 降到 30.836 ms，热帧不再新增 metadata 校验、geometry fingerprint 或 decoded 查询；
该数据是 debug CPU prepare，不是 GPU/GUI 帧率，约 31 ms 残余仍是后续优化项。

最终原生只读工程实际观察到蓝色丝带进气、点火/燃烧、完整 PBR 机械模型和方向光阴影；动画持续播放，
暂停后可换视角，终止恢复编辑态。Web 本地 Trunk 构建成功，Chrome 实际完成 Wasm/WebGPU 启动、
创建并绘制双立方体 Scene 和显示面板；canvas 无可操作语义节点，因此未宣称 Web Run/Pause/Stop 自动化通过。
完整自动化及视觉范围见[应用整合证据](evidence/render-pipeline/r17-r22-app-integration.md)、
[动画准备性能](evidence/render-pipeline/animation-prepare-performance.md)和
[缩略图 Host 帧验证](evidence/render-pipeline/r13-thumbnails-host.txt)。
