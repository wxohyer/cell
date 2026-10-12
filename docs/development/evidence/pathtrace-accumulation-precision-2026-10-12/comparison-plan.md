# V05P 候选与V04固定矩阵对照计划

只规划、不运行GPU/构建、不修改原计划、脚本或旧产物。完整344个候选job及所有
原argv/参数/物理源SHA/Node工具SHA/旧snapshot身份在comparison-plan.json。

## 基线与范围

原V04基线09934337、原headless SHA095776b2…，certificate认证344个supported作业。
四源为Cornell、Rover、shared-icosphere100单场景、materials；256²、原相机/环境/光照/
曝光/反弹RR/贴图512/filter/透明背景/denoiseoff保持。质量seed81..88和16/64/256SPP不变。
原三个室内Unsupported仍单列：不能以四源矩阵关闭原完整RT0或删除玻璃材料出图。

## 时间窗口原样复制

| fixture | 原秒数，两ABI/all8seed共用 |
|---|---:|
|Cornell|2.003403708|
|Rover|0.578396333|
|Instances|0.232807042|
|Materials|0.459837792|

它们来自原两ABI各5个warm16SPP的sampling+finalreadback中位数的最大值。
复制原time-budgets.json SHA3ede1f50…；不能用新速度重冻或扩大window。
同耗时target仍256，记录实际whole-sweepSPP、overshoot及排空；不能称图已256SPP或纯GPUtime。

## 必须先区分源身份变化

先固定候选headless及依赖/源SHA，做4source×2ABI的16SPP seed81真实资格小批。
比较物理GLB/HDR SHA、源scene/camera、完整参数、canonical import、准备输入与mip/材质内容。

本轮convert.mjs从b0988af7…变为a10b624a…；package/lock未变，MODEL_PREPARATION_PROFILE
文字仍gltf-prep-v4。shader/resolve/binary/snapshot/hash/cachekey变化是有记录的角色变化，
不能仅因Node SHA变了就断言渲染输入变，也不能因原物理GLB未变就断言准备输入没变。

- actual prepared input一致：可比较同输入累计精度；转换性能变化单独归因。
- converted GLB/receipt改变而真实渲染字段逐byte相同：记录工具输出变化，仍需证实字段。
- geometry/material/texture输入实际变：保留新来源修复，单列source-fidelity效果，
  不把其视觉/速度变化全归Kahan；不手改旧receipt/profile或拼接旧输出。

旧严格recipe不能冒充新renderer replay：用同source与同参数重新冻结合法current snapshot，
原snapshot与seal不改。对无法证实输入等价的case停止“precision-only”解释。

## 候选完整344作业

| 分组 | 作业数 | 原要求 |
|---|---:|---|
|cold/warm性能|80|4source×2ABI×5独立cache pair×2温度，seed81/16SPP|
|固定SPP质量|192|4source×2ABI×8seed×16/64/256|
|自身reference|8|4source×2ABI×1024SPP/seed999，仍仅self variance|
|固定同耗时|64|4source×2ABI×8seed，原window/target256|

新输出全部v05p/comparison/candidate，fresh create-new路径；cold只清专用derivedcache，
同pair cold→warm，真实NodeChild success→NotRun。Builtin的GLBcache N/A；不声称OS/driver冷。
所有render串行独占GPU，先terminal/metadata/source/ABI证书后算metrics；失败保留并停，
不自动重试覆盖，不降SPP/尺寸/更换配方制造成功。

## 前后性能公平性

原344可以作为immutable before数据；性能比较报告n5 min/max/mean/p50/stdev/relativeRange
及paired delta，保持所有loading/sampling/firstcomplete/readback阶段和真实managedpeak口径，
不把nested wall相加冒GPUtime，不凭结果新增速度pass阈值。

若声称同会话因果速度/默认采用，应补原baseline80性能+64timed的真实fresh repeat，
夹住候选或交替同fixture/ABI的批次，使用原秒数，额外144作业。重要陷阱：旧v03c
二进制CARGO_MANIFEST_DIR仍指live repo工具，当前convert已改；直接重跑旧bin不能
声称原旧Nodeproducer。正确方式是在Q隔离锁原099源码/Node/依赖并重新build，
明确是reproduction binary（新路径/binarySHA），逐一核原shader/tool/input pins。
不能为此全局替换repo工具、伪receipt或使用共享用户cache。若不能完成这种before，
可保留archived comparison，但同会话causal speed/adoption结论保持open。

## 质量计算的共同基准

保持原Gaussian11 sigma1.5 RGBA PSNR/SSIM、线性HDR RGBA/RGB/coverage MSE/RMSE、
固定edgeROI与bright-tail定义。主要before/after都用原V04C4 1024/seed999作为共同
有噪声reference，冻结其SHA、ROI和q99阈值，不换候选reference让分数变好。
候选自己的8个1024reference另外记录漂移及per-version self variance。
两类selfreference都不能授bias／无偏或独立物理真值。

8seed逐图及均值/Welford方差、paired error delta、actualSPP全部保留；不新增score阈值。
候选内部固定SPP/seed的两ABI5payload、重复和cold/warm必须exact。
高SPP旧新累计数学有意改变，不要求或冒称old/new PNG/beauty逐byte一致；
原2SPP完整前80零ULP和mirror3e-7窄硬门独立继续执行，旧诊断插桩等价历史范围不改。

## 命令与交接

将V04 matrix.py复制为Q新runner并只参数化Q/BINARY/固定window读取，封存新runner SHA；
不得原样运行它的plan/freeze_time_budgets重写旧目录。原sourceargv逐项在JSON，
具体新binary尚待Root构建，因此这里不冒称已有可执行candidate。
每job命令仍是[newheadless,*source_args,--out,newimage,--capture-npy,newraw,
--write-recipe,newrecipe,--performance-report,newreport]；timed额外
--comparison-seconds=<该fixture原秒数>，原source_args target256不改。

这一计划不关闭完整512Mi CPU/RSS或driver全部physical预算；V04 Arena CLI managedlimit
原为2GiB且报告范围不完整，不能拿它代替FormalCLI原512Mi合同。也不覆盖GUI p95/取消、
Raster/缩略图100batch、室内保真/独立整场reference或后续bake。
