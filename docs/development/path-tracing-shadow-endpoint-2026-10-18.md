# 宽角发光面的阴影端点修复

基线 `538650fa`，分支 `codex/pathtrace-audit-fixes`。接续
[尺度修复中发现的宽角候选](path-tracing-scale-fix-2026-10-18.md#g2-发光采样与pdf)。
本轮修复有限光源的可见性连接，保留原BRDF、光强、PDF/MIS、采样地址与作者格式。
所有本机日志、GPU图像、QA项目及应用位于
`/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18`，使用锁定工具链与依赖。

## 阶段与验收

| 阶段 | 边界 | 状态 |
| --- | --- | --- |
| E1 | 独立积分与有效修前场景，保存无遮挡/近端真实挡板/后端挡板 | 已复现，两ABI一致 |
| E2 | 显式采样端点、有限阴影重连接、精确primitive排除及共享运输入口 | 实现及独立6项通过 |
| E3 | 数值与历史门、其他光源/运输、Native及独立测试 | 首轮完成，追加定位catcher严格端点缺陷 |
| E4 | 严格q有限段、1ULP近端挡板、catcher与复验 | 核心及32个SSS通过，追加发现普通变换表示失配 |
| E5 | 同一world-forward几何、旋转反例及最终源码验收 | 核心四门、246项CPU、最终共享回归/32个SSS与新Native出图重开通过；第1项阶段收尾 |

独立测试由GPT-6.1 Sol轻度代理执行，发现问题转生产/测试负责人处理；主代理负责整合、
原件复核与提交。默认ignored不算GPU通过，实际执行和编译分别报告。

## E1 实际失败基线

纯Lambert接收面、黑环境、半宽2/高度1的平面发光正方形，32²/64SPP/seed137。
独立f64面积积分收敛因子`.8310289904190817`，RGB目标约
`[.3324116011,.4986174141,.6648232022]`。两个ABI的无遮挡depth1实际红通道
`.3042226049`（约低8.48%），depth2`.3066456981`，均未通过原2%窗口。
CPU积分通过；实际GPU回归按预期失败，修后必须复用相同有效fixture与阈值。

双面非发光独立挡板置于光源前1e-5世界距离，两ABI、两个深度精确RGB0；移到光源后
得到与无遮挡相同的结果。该正例用于防止修复端点时忽略真实遮挡。首轮探索的背面剔除
及同instance发光面图像前提无效，原日志留在本机，不据其失败判断生产错误。
[E1有效日志与截图](evidence/pathtrace-shadow-endpoint-2026-10-18/e1/archive-manifest.json)。

## 实现合同

有限LightSample保存实际采样点和精确light身份；内部Ray的阴影元数据默认NONE，
local_ray保留。偏移后的阴影起点重指该采样点并重算有限range，不能用固定distance-2epsilon
近似。只排除所选mesh的packed instance+triangle或所选rectangle light；同实例其它面、
其它灯和普通挡板仍参与遮挡。环境/方向光维持原无限路径。

可见性之外的BRDF/phase、radiance、PDF/MIS和原物理距离吸收继续使用原direct数据。
Thin/Coat/Controlled R1/Solid/catcher及SSS连接共用同一合同；SSS经过边界后有限连接仍指向
同一个采样点。内部shader记录改变不修改CPU/GPU storage或作者schema。

## E2 独立测试与回修

实际LightSample保存endpoint/light index，finite shadow重新连接完整段，严格排除所采样
primitive。Ray默认NONE，local_ray保留；interval排除在Solid零距离恢复之前，两个rectangle
遍历入口均接入。SSS有限每次重建边界后重连，原方向/PDF/MIS与Solid物理距离吸收不改。
内部结构不是storage ABI，CPU布局/schema没有变化。

首版Naga通过但实际Metal因packed_float3到uint3的向量bitcast失败；测试代理转生产负责人，
修为逐标量finite检查后复验。随后Point/Spot近端quad漏光被新连接显著放大，不能凭MT源码
未改归为旧问题。受控回放完整备份5个shader、finally逐哈希恢复：旧538650fa meanR约
.0000582842/29非零像素，首版新连接.0257422/541非零像素，约放大442倍。
回放脚本0仅代表恢复成功，产品门分别exit0/101，失败原件保留。

已修复该放大：仅有限shadow在MT重心接近边界的2^-20模糊带切换现有q求交，异常尺度
finite也进入q wrapper；该带仅选算法，不扩面。allow_zero=true禁用未资格adjacency规则，
遍历仍只收t>0和strict maximum；primary/continuation/infinite保持原算法。真实q探针已替换
早期stub，验证边内/shared命中、边外miss、exclusive maximum与负t miss、零t非positive blocker。

独立GPT-6.1 Sol轻度最终`qa-e2-q-full`为3CPU+3实际GPU全部通过，两ABI、原2%门不改。
原Point/Spot quad正式黑门恢复，两ABI精确RGB0，旧小漏和首版新放大均消除；single triangle
只留显式诊断选项。无遮挡宽角depth1 meanR=.3313286563、depth2=.3326113484，对独立目标
.3324116011通过。单面正反、双面反向mesh、rectangle、point/spot前后遮挡、无限光远遮挡
及同instance gap1e-5/1e-6精确端点探针均过。

Direction radiance的Lambert oracle为BASE/pi；environment远square z10/halfwidth20有有限
角覆盖，独立剩余目标BASE*(1-.83102899)，不能要求无限plane的精确黑。修正这些测试前提
未放宽阈值。SSS旧无scene记录的bounded probe适配新内部签名，保留原Beer门；不冒充真实
sampled finite metadata，正式tagged SSS在E3另验。

[E2原始日志、回放与独立报告](evidence/pathtrace-shadow-endpoint-2026-10-18/e2/archive-manifest.json)。

## E3 Native作品验收

验收应用由E2提交`536a59eb`打包，独立测试代理通过正式GUI新建
`WideEmitterAudit.cell`，导入本轮宽角接收面/发光面GLB，创建Imported Model配方，
通过Draft/Apply/Save保存64²、64SPP、曝光0、无环境。首次光追完成64/64SPP；
正常退出应用后从Recent重开同一项目与配方，模型绑定、参数和Clean状态保持，
再次光追完成64/64SPP，受光面保持可见。

[独立Native报告](evidence/pathtrace-shadow-endpoint-2026-10-18/e3/qa-native-report.md)
包含正式输入、应用、项目路径及两次截图/AX。主代理复核重开截图的64/64SPP状态。
此处证明作品与预览流程；宽角能量及真实遮挡由独立GPU数值门证明。
CUA第一次选择应用超时，经bundle ID重连恢复，未作为渲染耗时或产品失败计入。

验收应用由干净的E2提交构建；最终收据还核对5份生产WGSL与该提交逐字节相同，
每份完整源码literal都存在于签名后的应用二进制中。E3增加的诊断只在test cfg编译，
没有更换已经验收的生产实现。
这是E3当时绑定E2源码的包身份；E4的q线段生产变更需要另行重建并复验Native。

## E3 共享入口与数值门

真实tagged SSS NEE作业为16场景×两ABI、32²/256SPP/seed83991，全部通过。
包括负/零/正HG白炉、等IOR及不等IOR嵌套、RGB Beer和混合权重、独立单碰撞点光、
analytic rectangle与mesh emitter、深度2/3/4边界预算和三种真实不透明挡板。
原`.015`均值门与支持性/精确黑/深度门保持，actual samples256、finite、
invalid/diagnostic0、错误scope空，两个ABI所有图像逐字节相同。
点光单碰撞均值`.0191310374`对独立参考`.0190506883`；面积/mesh均值约
`.0070707843`/`.0070758826`，三种挡板均为RGB0。

本轮SSS总运行`939.48s`；观察到Metal编译服务在首个作业期间持续运行，未单独测量
编译/采样阶段，也没有旧版同冷缓存对照，不将总时间当作渲染速度或性能回归结论。
Thin/Coat CPU准入/资源合同共5项通过；独立队列的Thin/Coat真实positive Job、
SSS fault/finite helper和Solid slab原吸收门均通过。原scaled emission含镜面
64SPP/`3e-7`共5项通过，普通Job调用方17项通过。
原radiometry为2通过/1失败：解析rectangle积分通过，mesh emitter的虚拟接收面
blocked统计应精确0却得到`.0028084957`。原fixture与断言保留；此项另行捕获
catcher事件，不能由历史20事件的归因或其它通过项替代，E3尚未封存。
共享库回归242项通过/17项忽略；最终诊断补强后的CPU/Naga另2项通过/1项GPU忽略。
feature-off和共享wasm32编译通过；本轮没有重建或运行Web应用，编译不替代Web验收。

## E4 严格有限段修复

本节记录E4阶段实现；其中finite q端点的local inverse变换在E5被world-forward一致表示替代。

首次artifact探针只检查seed81，没有复现原循环中稍后的失败，按资格断言退出101；
原件保留。修正探针为原seed81–88顺序，并复用每ABI同一个真实Job/set_view循环后，
两个ABI均在seed88、pixel119、sample134复现`.0028084957`，其它前七seed精确0。
actual、plain replay及logging replay的全部256个完整Pixel96逐字相同。

所选primitive为instance1/triangle2，误挡者是同instance的triangle3。
实际sample endpoint的y为1；`origin+normalizedDirection*maximum`的f64重构y为
`1.0000000287502147`，越过平面约`2.875e-8`。
独立f64实际endpoint线段没有其它几何候选，重构参数线段命中sibling，
t约`.9999999712497287`。因此此处是归一化方向/range重构不保持严格终点，
不是采样点常量坐标漂移；不能靠clamp采样点、排除整个emitter或扩大epsilon解决。
已补有限段的严格端点判据，并以1f32 ULP前的真实挡板保护近端遮挡。

追加实现采用内部q端点表示：保存偏移起点与实际采样终点，local_ray经packed inverse
做保留low part的q仿射变换。有限primitive、rectangle及AABB都以两端点之差定义方向；
AABB为inclusive broadphase，primitive执行严格`0<τ<1`。返回距离仍映射为世界
`t=τ*worldDistance`，以供Thin/SSS
原有的距离吸收、nearest和边界重连使用。closed路径保留其零距离/邻接合同。
单位方向继续用于原BRDF/phase等评估，不再用它乘range重新定义有限几何终点。
NONE、primary、continuation及无限光保持原路；采样点表达式和原direct数据不改。

此方案让有限可见性使用q线段求交，成本高于E2的局部近边回退。没有对primitive的
maximum或endpoint引入更短range、nextdown或epsilon排除带；AABB向下包络仅用于
遍历排序，也没有扩大primitive身份排除。本轮优先封闭真实近端挡板与
严格端点合同；尚未做同冷缓存或固定吞吐性能对照，不宣称性能改善。

首次实际Metal编译发现匿名array与named `ShadowQPoint`被生成为不同MSL包装类型，
即使Naga已通过，仍未进入物理门。统一Ray、factory、q仿射参数的同名alias后复验。
最终CPU/Naga为245通过/19忽略，feature-off与wasm编译通过；忽略项不算GPU通过。

独立同一组21条数值query在冻结`536a59eb`实际GPU回放时，Point/Spot/Mesh的前1ULP
真实挡板在两个ABI都错误miss；没有替换生产文件。最终完整shadow target为4CPU+3实际
GPU全部通过，包括这9个前/端点/后新query、原共享边strict门及宽角真实Job。
前plane为f32 `0x3f7fffff`、端点为1、后plane为`0x3f800001`，独立f64严格开线段定资格。

原radiometry原样实际3项通过，mesh receiver blocked精确0；原8seed均值
`.5538626422`对独立`.5541264240`，SEM约`.00055494`，仍满足原预算及6SEM门。
新增两个ABI×原8seed共16个catcher Job也通过：全部256像素blocked严格0、counts256、
epoch正确、invalid/fault0、全黑beauty、完整receiver coverage；每seed的actual与plain
完整Pixel96逐字相同，两个ABI均满足原积分/SEM门。其CPU自证对6个fixture/oracle函数
逐字比原radiometry来源，防止副本漂移；artifact-only旧缺陷诊断的原复现断言另行保留。

这批核心门通过后固定阶段提交，再重建Native并复验历史与共享输运；最终证据封存另记，
E4当时尚未标为全部完成；追加E5与最终封存见后文。

[E3首轮验收与缺陷诊断](evidence/pathtrace-shadow-endpoint-2026-10-18/e3/archive-manifest.json)、
[E4核心修复收据与本机原件摘要](evidence/pathtrace-shadow-endpoint-2026-10-18/e4/archive-manifest.json)。

### 最终包与复验进度

严格有限段生产阶段已提交`7e7d795c`。最终Native包从该干净提交构建成功（28.93s），
位置为任务根`native-final/Cell Wide Emitter Final.app`，bundle ID为
`dev.cell.pathtrace.shadow.endpoint.final`。签名后binary SHA和5份完整生产WGSL literal
已对提交逐字核对，均一致；旧阶段包保留在`native/`。
[源码/应用身份收据](evidence/pathtrace-shadow-endpoint-2026-10-18/e4/e4-native-production-identity.json)、
[最终独立CPU报告](evidence/pathtrace-shadow-endpoint-2026-10-18/e4/independent-cpu-audit.md)。

该版本32个SSS真实作业最终通过，运行903.18s，原门保持、两ABI图像逐字一致。
此包通过Native同一项目重开与Clean/64²64SPP参数确认，尚未执行两次Trace时发现E5反例，
因此暂停此包Trace，待E5源码另行重建。为避免Native工具按未注册bundle
查找路径长等待，先通过`open -a`启动实际包，再按bundle ID连接CUA。

## E5 普通旋转与缩放的表示一致性

并行审查在普通`Rz30°*Ry20°*Rx15°`、scale`(2,3,.5)`找到反例；真实PreparedScene
和实际GPU确认两个ABI均误挡同实例sibling。原点在世界开放线段内没有其它交点，
sample endpoint恰为packed world第二列的`.5`倍，位于共享边；packed inverse并不与
packed world完全互逆，把该点的local z映为约`-4.259867e-9`。
原q查询精确执行该不一致矩阵，得到`τ=[1,-4.2598676e-9]`，因此错挡triangle1，
selected为triangle0。资格使用实际packed矩阵、light/triangle身份，独立f64与Fraction
数据核对；不是把离线预测当GPU结论，也没有据scene origin重定位的空场景下结论。

实现只改内部有限查询：q起点/终点保持world，进入BLAS时携带实例packed forward，
source local triangles与BLAS bounds用同一forward进入world。bounds按系数正负选端点，
逐乘加有向外包；TLAS和rectangle使用identity。world叉积的mirror符号通过原header
对N/D及邻接crossing一起修正，保持原local culling/entering及inverse-transpose法线约定。
float local ray仍服务原footprint/普通路径；NONE、原direct、采样点表达式、PDF/MIS、
world t与SSS重连合同不变，无storage ABI或作者格式迁移。

冻结源码已通过独立246项CPU/Naga（20忽略不计GPU）、feature-off、wasm编译；
实际旋转反例两ABI正确clear，fault0。完整shadow target为4CPU+3实际GPU全过，
原radiometry3项和corrected catcher双ABI8seed16Job全过，1ULP前真实挡板仍命中。
此为E5核心门时点，随后绑定的新提交、新Native包及最终历史/共享运输收据见后文。

本例修后实际q参数为`[1,+4.736952e-15]`，严格在端点外而miss；不能称q算得数学精确τ1。
本轮证明这组反例及物理门通过，paired-f32仍有有限精度。rounded proposal endpoint与
精确采样几何重建、任意plane的零符号完备证明均未在本轮建立；未追加shadow采样坐标
接口，也未使用更小epsilon掩盖不确定性。后续若有新反例，需独立几何资格及实际GPU门。

[E5核心验收、独立CPU报告和实际变换原件摘要](evidence/pathtrace-shadow-endpoint-2026-10-18/e5/archive-manifest.json)。

## E3 可见性更正与历史零ULP合同的设计冲突

本节的原门失败与20事件诊断实测绑定E3生产提交`536a59eb`。E4生产`7e7d795c`
上的原门和事件复验结果另行记录，不将下面的E3收据外推为E4已通过。

原四场景×两ABI、2SPP历史完整Pixel80零ULP门实际执行失败，原fixture、冻结producer、
reference和断言均保留。case0/1/2每个ABI分别有5/3/2个像素的RGB增加；case3完全相同。
所有count、catcher、albedo、normal与sum alpha仍逐位相同，两ABI相同。
最大累计RGB差约`.334884882`，不能解释为编译舍入。

独立代理实际执行test-only source clone诊断通过；主代理复核原事件及收据：

- 8组old-visibility clone全部逐位恢复冻结的完整Pixel80。该clone只在当前fixture实际
  走到的Opaque NEE入口恢复旧shadow方向/range和NONE元数据，其余当前实现保持。
- 每ABI变化像素为5/3/2/0，共20个；每个捕获1个可见性分歧事件。每个事件旧blocked=true、
  新blocked=false，旧nearest Hit的完整instance+triangle恰好等于所选mesh emitter primitive。
- 独立f64从实际PackedScene的所有BLAS叶构造世界三角形，不复用GPU求交或遍历判据。
  所有事件的旧线段均真实穿过所选emitter；从当前偏移起点到实际采样endpoint的严格
  `(0,1)`线段，仅排除精确selected primitive后，其它mesh/rectangle几何候选均为0。
  因没有其它几何候选，无需假设Alpha或背面行为即可证明该段无其它遮挡。
- 实际Job与当前plain replay的全部256个完整Pixel96逐字相同；20份logging replay的
  完整Pixel96又与plain逐字相同，包括compensation。容量溢出、缺失事件、非RGB字段
  变化或几何候选非空都会明确失败，不能截断或由插桩改变结果后冒充证据。

因此原参考的这些RGB记录包含被选中发光面自身误挡的贡献缺失。本次按用户要求修复
可见性后，**不再声称这些RGB与旧错误结果零ULP兼容**。原历史门仍按原参考失败，
没有更换reference、改fixture、放宽阈值或把诊断通过改写为历史门通过。
停止将该旧RGB恒等依赖作为本次可见性更正的通过条件；本版采用宽角独立积分、精确端点、
近端真实挡板、共享边严格miss和上述完整因果记录验收当前行为，未受影响的Pixel80字段
继续要求逐位不变。作者格式、Pixel96布局、补偿语义与资源上限均未改变。

补充old-direction-tagged clone在8组中与当前输出相同，但它同时激活tagged有限阴影q路径，
不是“仅改identity”的单变量实验。主结论由old-visibility完整恢复及逐事件独立几何共同支持。
原历史零ULP结论仍保留在其[累计精度版本范围](../../render/docs/pathtrace-accumulation-precision.md)。

## E5 最终源码复验与第1项收尾

最终生产源码为`5e417e81`。用户将本轮范围限定为完成总计划第1项后阶段性收尾，
第2–6项不在本轮实施；正式入口的后续缺口仍见[当前状态](path-tracing-current-status.md)。
本节追加最终源码的实际结果，不将E3/E4的旧包、旧门改写为新源码证据。

原历史门在该提交实际exit101：case0–2各双ABI，共6/8对失败；case3双ABI逐位相同。
独立事件诊断随后exit0，仍是每ABI的5/3/2/0个变化像素、总20事件，完整Pixel96桥接、
old-visibility恢复和独立f64几何资格全部通过，没有新增差异。原历史门不改reference与阈值，
其失败作为上述可见性修正的已知兼容变化保留，不能汇总为“全部旧测试通过”。

最终尺度发光完整target 5项、RenderJob 17项、Thin实际GPU门1项、Coat实际GPU门1项、
Solid slab实际GPU门1项和SSS连接helper实际GPU门1项已通过。
最终完整SSS为16场景×两ABI共32个真实Job，原32²/256SPP/seed83991与`.015`等门保持，
exit0，收据实际1030.16s。两ABI图像逐位相同、所有像素samples256、invalid/fault0，
三类真实不透明挡板精确黑、深度2/3/4与原支持门通过。主代理另核对32条summary、
32份采样诊断和双ABI空error scopes；这是正确性验收，含并行时段，不作性能比较。
最终明细由
[独立验收报告](evidence/pathtrace-shadow-endpoint-2026-10-18/e5/qa-final-report.md)登记。

新Native包由干净的`5e417e81`构建，构建exit0；五份完整生产WGSL literal均与提交相同并
存在于签名后二进制，SHA256为`4bf01be8b4d8f75ac2e946dc9b85ca4259d07590fcdf3323e5fe83a7d8a3bae4`。
包位于本机任务目录`native-world-final/Cell Wide Emitter Final.app`；项目为
`WideEmitterAudit.cell`，保留原GUI创建的64²/64SPP、Imported Model、无环境、EV0配方。
独立代理在该新包执行首次Trace至64/64SPP、Clean后正常退出，再以同一实际应用路径
启动并从Recent重开同项目/配方，参数与模型绑定保持、第二次Trace也完成64/64SPP且Clean。
主代理直接复核[重开后的完成画面](evidence/pathtrace-shadow-endpoint-2026-10-18/e5/qa-native-final-reopen.png)
与对应AX：蓝灰受光面可见，采样完成、降噪Off。应用留在第二次完成状态供用户查看。
首次Trace后的CUA读状态10秒超时并重置工具；仅重连读取即确认完成，没有重复点击或
把工具等待当作产品渲染失败。两份旧包原件保留，未以其画面替代本次结果。
本轮最终没有重建或运行Web应用；共享wasm编译通过，不能替代Web运行验收。

至此，总计划第1项按本轮授权阶段性完成：原五项、极小几何与追加阴影端点均已实现、
按阶段测试/运行并同步文档。危险高级材质动态API仍明确要求重新prepare，并非新增任意
高级材质热更新。最终封存提交仅含文档与证据，不改变`5e417e81`的生产shader。
保留原历史RGB兼容变化与paired-f32精度边界；第2–6项继续留待下一阶段。

## 复验入口

每个GPU测试进程内部以单线程执行；以下带OUTPUT的目录必须不存在，保留失败原件后换新目录。
E1–E4核心数值队列串行；E5最终SSS与独立短门/Native允许不同进程、设备和输出目录并行，
仅用于正确性验收。并行收据记录实际时长，但不用于吞吐、性能或独占GPU时长比较。
构建缓存与TMPDIR置于本任务目录或`/Volumes/App/codex/cell/build-cache`。

```sh
CELL_PATHTRACE_SHADOW_ENDPOINT_CAPTURE_DIR=/Volumes/App/codex/Cell-shadow-endpoint-fresh-core cargo test --locked --offline -p render --features pathtrace --test pathtrace_shadow_endpoint -- --include-ignored --test-threads=1 --nocapture
cargo test --locked --offline -p render --features pathtrace --lib shadow_endpoint_diagnostic -- --test-threads=1 --nocapture
CELL_SHADOW_ENDPOINT_DIAGNOSTIC_OUTPUT=/Volumes/App/codex/Cell-shadow-endpoint-fresh-events cargo test --locked --offline -p render --features pathtrace --lib actual_legacy_visibility_clones_and_bounded_endpoint_events -- --ignored --test-threads=1 --nocapture
CELL_SUBSURFACE_NEE_OUTPUT=/Volumes/App/codex/Cell-shadow-endpoint-fresh-sss cargo test --locked --offline -p render --features pathtrace --test pathtrace_subsurface_nee subsurface_nee_physical_render_jobs_two_abis -- --ignored --test-threads=1 --nocapture
```

原历史对照入口仍为`old_v4_and_current_integrated_trace_main_full_raw_pixels_are_bitwise_equal`，
需设置新的`CELL_INTERVAL_LEGACY_RAW_RUN`并显式`--ignored`执行；诊断克隆的通过不能替代
此入口的原零ULP结果。
