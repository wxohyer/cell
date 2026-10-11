# Web三材质首次Trace与Preparing生命周期验收

2026-10-12，`raytrace`／ca75，基线 `d93a9f02`。本轮只补实际Web首用、准备期取消／切换和
普通GUI生命周期证据，没有生产源码、lock、shader或参数变更；
[原运行包复用](dist-reuse-proof.json)与[fixture](fixture-proof.json)分别核对。
完整raw、profiles、shader／dispatch／buffer明细在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/web-material-lifecycle-closure-01`，版本控只收小摘要和必要图。

[上一轮resize／首次管线验收](../web-resize-cold-closure-2026-10-12/README.md)与更早质量／
Native数值事实保持其原冻结范围。本轮没有假造完整Native／901重跑，没有新增图片阈值。

## 输入、编译key与三fresh profile首用

原canonical PR27的171文件、三配方128×128／64SPP／seed0／Sobol4／D-G-RR32、曝光0、
DenoiseOff、原正交相机／32×16HDR／模型／4096请求保持。
[完整输入／预期key schema](canonical-input-key-schema.json)是源码审计，
[实际首用摘要](first-three64-summary.json)另存实际descriptor／时间与raw解码。

| 原配方 | Compact4实际常量／key | 原作者活动值 |
| --- | --- | --- |
| AnisotropicMetal | Thin0／Coat0／Adv1，Solid默认false；index10／family0 | metal1、roughness.4、strength.75、rotation.6 |
| ClothSheen | 同一key、同一source | base[.2,.35,.6]、weight.6、fiber roughness.65、tint[.3,.5,.8] |
| Subsurface | Thin0／Coat0／Solid1／Adv0；index8／family9 | IOR1、base[.8,.6,.3]、weight1、radius[1,2,3]、scale1.25、g.3 |

source SHA均`2588986c6b68d26d3eff8abb80697f40e3c3daa441442f3f84c8f81691d43b93`。
Aniso／Cloth同一设备域的编译key相同，材质名／参数／几何不另造key；SSS同source但常量
不同，key不同。source与编译key不代替正式输入／作者权限。公开前端此轮只用Compact4，
不冒充Web Extended8验收。

各独立新profile启动前不存在；OS／driver缓存未清。每个材质均独立首次正式Trace完成：

| 配方 | 实际Native Promise start→resolve ms | first Trace dispatch ms | 完成 |
| --- | --- | --- | --- |
| Aniso |119028.3→120404.0|120483.3|16,384pixels min=max64，invalid／fault0、finite／nonnegative、无mixed epoch|
| Cloth |91921.2→92008.8|92077.3|同上|
| SSS |138382.9→138475.8|138541.3|同上|

每profile一个真实async pipeline、256次有限dispatch。Aniso／Cloth observer记录2次readback，
SSS64次；**readback次数不是SPP**，对应decode均检查1,310,720字节的完整Pixel80及每像素64。
[Aniso解码](first-aniso-decode-proof.json)、[Cloth解码](first-cloth-decode-proof.json)、
[SSS解码](first-sss-decode-proof.json)保留实际SHA。error／loss空、观测3个null scopes；
这些observer结果不新增完整正式Web导出接口，也不外推到所有devices／ABI。

| Aniso独立首用 | Cloth独立首用 | SSS独立首用 |
| --- | --- | --- |
| ![Aniso首64](first-aniso-64spp.png) | ![Cloth首64](first-cloth-64spp.png) | ![SSS首64](first-sss-64spp.png) |

## 质量与数值门保持各自fixture

[SSS原checker](first-sss-quality.json)仍固定7,676像素ROI、原64图和Cycles4096独立参考：
display MSE ratio **0.03413342895093129≤0.25**，linear ROI最大均值差
**0.00016594648170964454≤0.015**，通过。原input/reference／ROI／linearSHA保持。
诊断PNG由生产raw按原NarkowiczFit／sRGB／曝光0导出，不是新formal app export。

**canonical PR27 Aniso／Cloth cube没有独立图片误差阈值。** 本轮只授予正确首用key、
GUI与实际64／invalid0／finite，不把SSS .25／.015套给它们，也不拿受控plane mean检查cube。
[既有原门清单](original-gates.json)记录旧受控数值fixture与旧阶段通过来源：

- Aniso：Job SEM<.003，mean error<.003+6SEM，furnace<.025、对应两ABIraw exact；
  独立方向E／B／SS+MS .003与原WGSL PDF／reciprocity／rotation／NDF门。
- Cloth：controlled plane逐RGB error<.0005+.008×reference、原100case coefficient／PDF／
  sample／BRDF／sample-eval门；初次失败与最后实际通过的03保留。
- Native历史Pixel80零ULP、194case／234joint及完整901都列在原验收阶段。本轮源码未改，
  不重复执行或称其是本轮新Web图像误差／数学证明。

## Preparing取消、旧Promise排空与显式再启动

[真实取消时间](cancel-pending-settle.json)：Native Promise97677.5ms开始，97701.6ms时仍只有
start、采样0；正常GUI取消点击返回97707.3ms，旧Promise直到97776.4ms才resolve。
**点击在真实后端未settle窗口内**，不是事后取消，也没延迟／替换native Promise。
这里记录UI click返回时间，不伪装前端interest撤销内部精确时刻。

settle后Trace buffer／dispatch／readback均0，error／loss空；
[回原文档](cancel-return.json)仍0并保持取消，不自动采样。只有明确重新点击光追，
[显式再启动](cancel-explicit-restart64.json)才出现第二Native compile185172.1→185187.9ms，
随后256dispatch／64readback、全部pixel64／invalidfault0。
第一次无人wanted的结果没有自动装入文档；第二次合法creation不是cache失效缺陷。

0Trace资源／采样只证明此观察期没有Trace Job，**不证明所有UI／atlas buffers为零、Promise
被中止、creation charge即时退回或physical pipeline／compiler／driver存储释放**。
取消撤interest，worker仍保持creation到真实settle；queued无兴趣任务可到队首才跳过。
Cell wrapper丢弃与账本顺序可审计，backend WebComputePipeline Drop是no-op、无显式destroy，
不能把bytes=0的opaque统计或zero buffers当物理退款证明。

## 两种Preparing切换：实测新构造在旧settle之后

[紧凑切换摘要](preparing-switch-summary.json)只把dispatch／buffer数组化为count／first时间，
Q原事件与raw完整保留。

| 事件 | Same key：Aniso→Cloth ms | Distinct key：Opaque→SSS ms |
| --- | --- | --- |
| 旧Native start |78431.5|68496.2|
| UI已切换返回 |78448.3|68514.5|
| 旧Native resolve |78498.7|68560.1|
| 目的新Native start |78745.2|68806.9|
| 目的新Native resolve |78754.7|68843.0|
| first Trace buffer |78772.6|68873.8|
| first Trace dispatch |78806.7|68908.6|

两个GUI切换都在旧Promise未settle时发生，但目的新构造晚于旧settle。
Same key是合法第二compile，**不称same-Promise join已测得**；distinct常量Adv1→Solid1／Adv0，
**actual Native顺序串行，不称live FIFO入队时刻已观测**。UI click不自动等于frontend join。
没有fake Promise／人工延迟／source变化去制造窗口。

Cloth最后raw exact等于独立firstCloth；SSS raw exact等于独立firstSSS，各全部64／
invalidfault0／无mixed epoch，首sampling都在目的正确resolve后，old结果不冒当前新来源。
返回原未手工取消A按其文档Trace模式自动重请求，第三Native217374.2→217384.3，Aniso64
通过、readback64→66；这与手动取消后返回仍0／必须显式点击的场景分开。

live同Promise join／live FIFO入队仍只由源码／已有CPU合同覆盖，没有直接真实浏览器
场景证明；不是本次实测结论，也不为制造它们新增未定义门。

## 无observer普通GUI复演

[无observer生命周期记录](unobserved-lifecycle.json)与[新profile](unobserved-before-launch.json)
独立保存；普通GUI观察到Preparing0/64→Cancelled→返回仍Cancelled，同keyCloth64、
distinct SSS64及原未取消Aniso返回64。observer undefined、ready=true、DOMerror空。
纯GUI的来源资格核对画面不是Native Promise证据；精确后端时间只用上面的观察轮。

`unobserved-restart-sss64-01.png`文件名虽叫64，实际中途60/64，Q保留且不授通过。
真正SSS final64和后来Aniso64图如下；没有让文件名替代画面。

| 取消后返回仍取消 | 最终Cloth64 | 最终SSS64 | 返回未取消Aniso64 |
| --- | --- | --- | --- |
| ![保持取消](unobserved-cancel-return.png) | ![Cloth64](unobserved-cloth64.png) | ![SSS64](unobserved-sss-final64.png) | ![返回Aniso64](unobserved-return-aniso64.png) |

[Console](unobserved-console.log)0error、2条原warning（preload／WGSL unreachable），无RO；
不宣称warning-free。此处普通GUI不是private app state注入，不新建渲染器，不提供内部
reservation或driver物理释放证明。

## 交付范围

本轮请求的实际运行范围完成：3fresh首用、真实pending取消／排空／返回／显式重启、
两类Preparing切换与未取消返回、无observerGUI。所有作者值、原图片／历史／数值门和
dist保持。只提交新证据与导航，生产源码／lock与d93完全一致，
见[源未改证明](production-source-unchanged.json)。不重跑full901或制造新图片门。

约束：Chrome155／macOSM4与原配方，OSdriver缓存未清、只用Compact4，不外推全部浏览器、
WebExtended8、绝对硬件cold、性能时限、physical退款或未直接观测join／入队。
提交身份以包含本证据的Git记录为准；旧d93／先前验收不重写。
