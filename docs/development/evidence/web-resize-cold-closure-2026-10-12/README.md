# Web resize／首次管线准备验收

2026-10-12，`raytrace`／ca75，基线 `49aef37d`。本轮接续
[2026-10-11完整验收](../full-acceptance-closure-2026-10-11/README.md)，原批次结果不改写。
完整原始日志、raw、wasm、独立浏览器profiles和缓存保存在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/web-resize-cold-closure-01`；本目录只收小证据。

本轮明确的验收范围已完成：正式async首次Trace观察原质量门、无observer新profile首次64、
同key真实第二Job复用、三个resize采样方法矩阵、Native原数值门和指定Host整合回归通过。
结果与未授予的缓存／平台／连续硬件帧范围分开记录，准确状态见[摘要](summary.json)。

## 已完成的首次正式Trace观察

[新profile启动前证明](cold-before-launch.json)确认profile目录原先不存在，任务没有应用／
项目／浏览器profile缓存；HTTP／Wasm由正式新构建／origin进入。**OS／driver缓存没有清除**，
这不是绝对hardware-cold，也不保证每个底层shader缓存为空。

正式原SSS配方不改source、相机、HDR、128×128、64 SPP、seed0、深度32、曝光0、关闭降噪。
实际正式PipelineCache产生**一个async trace pipeline**，不是预热后sync再创建、不是第二
renderer。该次Promise约163.1ms解析；此前独立同source compile-only async约91.8096秒。
它们profile和OS／driver缓存状态不同，不能把两个时间当稳定加速比或统一冷启动时限。

[正式观察结果](cold-observed-result.json)和[完整Pixel80解码](cold-observed-readback-proof.json)：

- 16,384像素，min=max=64，invalid=0、fault=0，finite／nonnegative，无mixed epoch。
- readbacks64，实际pipeline count1；未观察到GPU error／lost或ResizeObserver error。
- 两个观察到的null scope不能冒充正式Web的三类Trace scope完整报告。
- 从raw导出的PNG是诊断图，仍不是应用新增正式浏览器图像导出入口。

[原不可变质量checker结果](cold-observed-quality.json)保持固定7,676像素ROI、Cycles4096独立参考
和原门：display MSE新／原比**0.03413342895≤0.25**；linear ROI均值最大差
**0.00016594648≤0.015**。没有增加原验收SPP、换光源、补能量常量或降低门限。

![首次正式async Trace观察轮64/64](cold-observed-64spp.png)

最终defer Host候选明确使用`--features pathtrace`，dist为`web-dist-deferred-pathtrace-fixed-01`，
origin18108。第一份没有启用pathtrace的default build虽编译成功，不作为Trace验收，日志保留。
[最终观察回读](final-observed-result.json)也已自然完成64、one async pipeline、source2588，
无GPU error／lost／ResizeObserver error；[最终原质量门](final-observed-quality.json)数字
相同，linear SHA仍`d90713c9…`。这来自生产f32 Pixel80及独立统计，不声称GPU采用f64。

自动化首次等60秒超时后，实际运行后来自然完成64；另QA窗口／后台及首次compiler可能
影响时序，但原因没有证明，不宣称60秒速度门通过或给出CPU阻塞解释。

![最终defer观察轮自然完成64](final-observed-64spp.png)

无observer的新profile原先不存在、`initScript=[]`，原171文件fixture由正式GUI导入，
未第二次启动Trace才自然完成64。[最终无observer结果](final-unobserved-result.json)与
[启动前证明](final-unobserved-before-launch.json)保留；Root手工核对原SSS64、曝光0、
DenoiseOff，[后来idle检查](final-unobserved-idle-check.log)仍ready=true、observer undefined、
DOMerror空，截图如下。它与带observer的逐像素／质量证据分开，不冒充新的formalWeb导出。

![最终正常无observer窗口64](final-clean-browser-64spp.png)

[首次自然64截图](final-unobserved-first64.png)另存，最后正常窗口未使用观察器。

[后续idle64图](final-unobserved-idle64.png)与[最终console](final-unobserved-console.log)保存。
Console为0error、2warning（原preload与WGSL unreachable），无ResizeObserver warning；
不宣称warning-free，也不新增warning门。

## Sync失效与compile-only对照

[基线失败摘要](cold-baseline-failure-summary.json)使用实际正式WGSL：
`2588986c6b68d26d3eff8abb80697f40e3c3daa441442f3f84c8f81691d43b93`，
`trace_main`、Compact4、Thin=0／Coat=0／Solid=1／AdvancedSurface=0。
首次sync调用仅0.2ms返回，29.3787秒后GPU进程退出／device lost，readback0；字符串
`A valid external Instance reference no longer exists.` 不证明Rust Instance Arc提前释放。

[同source独立async compile-only](compile-only-async.json)Promise91.8096秒完成、无error／
lost、三scope均null；[独立sync compile-only](compile-only-sync.json)0.3ms返回后约48.1秒
lost／`Instance dropped in popErrorScope`，scope未完成。
**同步快速返回不表示GPU pipeline可靠准备；这些数据不证明CPU同步阻塞，也未定因driver
崩溃。compile-only成功不能授予正式采样成功。** 失效domain不当普通resize无条件重试。

## 同版本正式异步接入与来源

wgpu仍**30.0.1**，只为原API／Web backend补真正的
`create_compute_pipeline_async -> Result<ComputePipeline, Error>`，Promise解析得到实际
native handle，再进入原SharedGpuPool／PipelineCache／Job。原descriptor的WGSL、entry、
constants、explicit layout／ABI不改。真实未解析状态是PipelinePending，期间不创建Job或
编码样本；Ready以后Job必须命中cache，缺失不回退sync构造。

原有界reservation、source／key／domain身份、两slot前端所有者、取消后实际settlement、
HostWaker、安全点与资源退休路径保留。等待不持mutex／allocation transaction，取消不
伪装Promise结束或提前退款。确切合同见[共享设备资源](../../../../render/docs/ui-device-resources.md)
和[Trace producer](../../../../frontend/asset_preview/docs/trace-recipe-preview.md)。

[真实Validation结果](async-api-real-validation.json)在live BrowserWebGpu设备请求不存在的
entry，实际compiler Promise拒绝为`Error::Validation`且不panic；专用已destroy设备的有效
entry却解析成功，这只是观察，不证明该device有效或internal拒绝。
[受控decoder结果](async-api-controlled-decoder.json)在专用probe设备的own property临时
制造4类Promise拒绝，再逐例恢复，经真实Rust decoder返回Internal且不panic。它是错误
分类／getter安全的受控测试，不是实际GPU compiler internal故障、OOM／hang注入或正式
应用质量门；本轮没有强制真实GPU internal错误。完整边界见
[API probe receipt](async-api-error-probe-receipt.json)。

[wgpu源维护范围](wgpu-vendor-change-proof.json)、[API源摘要](wgpu-async-source-receipt.json)、
[版本与依赖边证明](dependency-versions-preservation.json)记录：wgpu与所有包version不变。相比packaged upstream，唯2个Rust source修改，
另有README的3个官方fixed-commit链接目标修正及新增CELL-PATCH；之前只写2source的证明
已由最终证明替代。lock／manifest确有render／wgpu source及必要边变化，其他依赖边不改，
不是“lock全字节不变”；
也不是升级依赖。Native原数值门已在正式async冻结版本复验通过，最新deferHost及最后
无observer层也各有本轮独立结果，仍不由Native数学或结构说明外推未测平台行为。

`app/cell_editor/Trunk.toml`原本已显式watch共享源码，本轮仅补`../../vendor/wgpu`，
保证本地依赖编辑后serve重建。[watch证明](trunk-vendor-watch.json)确认TOML／目录有效，
build选项和已验收Wasm runtime不变，没有因此追加运行门。

## Resize分层结果与截图工具干扰

已修三个确定源码缺口：相同物理extent普通resize避免重复canvas configure，同时继续
逻辑／DPR／viewport同步；viewport失败独立保留最新目标和重试；真实同尺寸surface
Lost／Outdated强制configure后沿原Fixed10／WaitUntil请求下一帧，成功回Dirty idle。
这些源码缺口**没有直接映射到上一轮未同步保存的黑画面根因**。

[阶段矩阵摘要](resize-stage-summary.json)区分：

- 旧fractional resize有ResizeObserver warning与相同尺寸setter。
- 首个三gap修复后fractional仍有一条warning，虽消除了重复same-size setter，不把它叫全部修好。
- 后续匹配的无项目矩阵0warning／0GPUerror／0lost，只适用于该矩阵；正式完成图的settled
  resize日志同样不能替代瞬态检查。

默认`page.screenshot`路径的标称delay0截图确实uniform黑，17ms恢复64，1500ms成功不能
反证这张黑图。但该工具在首截图还会恢复／重置viewport尺寸，引入第二configure，
不能把默认截图里的黑认定为无工具干扰的普通生产resize黑帧或历史黑画面根因。
首configure→first screenshot只描述这一capture路径观察，不把标称delay当硬件帧精确时刻。

| 默认工具首张黑图 | 默认工具下一张恢复图 |
| --- | --- |
| ![默认capture路径uniform黑](resize-direct-first-black.png) | ![标称17ms恢复64](resize-next-presented64.png) |

随后[CDP pre-defer矩阵](cdp-pre-defer-resize-matrix.json)使用不重置viewport的截图：4组
viewport／DPR，每组6个标称delay，共**24帧全部nonuniform、每case仅1次configure**，
无error／lost，最后原64图仍完成，摘要见[CDP汇总](cdp-pre-defer-resize-summary.json)。
它与默认截图行为有实测区别，不能隐去这个阴性对照，也不将24帧抽样宣称为连续每帧无瞬态。

最终Web已把configure延后至完整帧准备／准入成功后、surface acquire之前。
[最终CDP矩阵](resize-final-cdp-matrix.json)的4case×6帧共24帧全部uniform=false，每case
1次configure且`configure_within_raf=[true]`，RO／GPU error／lost均0。
[原默认工具路径重放](resize-final-default-capture-matrix.json)24帧也全部uniform=false、RO0；
它仍会恢复viewport，因此保持工具行为说明，不混入CDP的无尺寸重置时序。
准确[汇总](resize-final-summary.json)和[CDP首帧](resize-final-cdp-first.png)保留。
最后[无observer CDP矩阵](resize-final-unobserved-cdp-matrix.json)同4case×6帧全部
uniform=false，observer undefined、all ready=true、errors为空、DOMerror空。三个最终方法
矩阵合计**72个抽样帧未见纯黑**；configure在RAF内的4次只由带observer的CDP轮记录，
不把它说成无observer直接测量。这是受控抽样范围通过，不声称连续每个硬件帧绝无瞬态，
也不反推历史根因。

## 历史截图用途澄清

上一轮`full-acceptance-closure-01/web-unobserved-black-01.png`保存时**已经恢复SSS64**，
不是黑帧同步快照。工具之前显示过black，但没有同步保存该帧；旧文件与SHA保留，不能
把它用作原黑画面直接像素证据。更早invalid-device-generation记录属于GPU loss阶段，
不与短暂resize现象混淆。本轮默认工具标称0ms截图提供了该capture路径的黑图，但有尺寸恢复干扰；CDP不重置
viewport的24帧没有捕获黑，不能由此反推历史原因。

## 验证阶段、同key复用与范围

[Host三gap阶段完整应用结果](host-three-gap-stage-app-summary.json)：Host45pass／3ignored、
显式GPU3pass、完整app901pass／30ignored／0failed（502.8秒），启用的3个bin harness
exit0且各0测试。它们是异步Pool／最后defer configure整合前结果，不自动授予后续源码通过。

正式async整合阶段完整app另有[901／0／30／931汇总](app-formal-async-stage-summary.json)，
471.78秒，两个原16／16矩阵通过，3个启用bin harness exit0。255份代码前后完全相同，
仅2份vendor文档在期间更新，[源码差异](app-formal-async-source-deltas.json)保留；不把这轮
授予后来WebHostdefer源码通过。
[后续Native路径delta](native-host-final-delta-proof.json)核实6个相关函数在Native cfg中token
相同，render仅规范化无语义借用作用域；其余新增为Web／test范围。完整app901结果可对应
不变Native路径，latest Web／GPU则使用本轮实际回放，不用静态比较替代。

[Native数值receipt](native-numerical-receipt.json)实际Metal验证原门：8对完整Pixel80
0差word／0ULP；原194case每row4096样本；234rows×两ABI原joint checker各0error；5个
有限fault case×两ABI通过；raw／params／table与原历史GPU07完全相等。原37份authority、
371份冻结源码及3个执行二进制前后相等，没有换输入、checker或window。此gate不涉及
浏览器无observer运行、GPU cold或最新Hostdefer行为。

[最后Host lib](host-final-lib.log)47passed、0failed、4ignored，7.21秒；
[显式GPU](host-final-four-gpu.log)4passed、0failed，7.62秒，
[两个deferred CPU](host-final-deferred-cpu.log)2passed、0failed（属于47个lib通过项的子集）。
显式GPU与lib ignored分别报告，不将未执行ignored当作通过。

[同key真实复用](same-key-reuse-result.json)由正式Raster→Trace启动第二Job，新增64个
readback（64→128），last全部64／invalid0／fault0，实际tracepipeline仍1，无error／lost。
初次观测错误地等epoch>first而超时，见[原超时](same-key-first-criterion-timeout.log)；
新PathTracer构造epoch本就重置1，正确判据是第二Job实际新64个readback。未改生产、作者值
或原门；没有要求跨Job epoch单调，也没有把图像仍显示旧64当第二Job完成证明。

当前Root指定的运行／原数值／质量范围已经完成，未追加真实internal故障或连续全硬件帧等
新门。自动化60秒超时、错误epoch等待、sync device-loss失败、旧截图误用途及工具尺寸干扰
均保留。Root最终[全库格式、文档、依赖边界、差异与vendor格式五门](final-static-checks.json)通过。
提交身份以包含本证据的Git记录为准，不写自引用SHA。

缓存／平台边界保持：新browser profile和应用／项目缓存空，不代表OS／driver缓存已清；
只授予当前Chrome155／macOSM4、原SSS配方和这组viewport／DPR矩阵，不外推全部浏览器、
每个transport首次编译、driver恢复根因或无界内存／冷启动时限。未新增作者参数写入／Apply。
