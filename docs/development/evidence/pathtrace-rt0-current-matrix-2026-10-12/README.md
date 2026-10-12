# RT0 V04b：当前固定来源双轨重复矩阵

日期：2026-10-12。渲染源码基线`09934337a8f996169d7c435129559b24869f24b1`，运行时文档提交`8f68da12`。
冻结V03c二进制，完整344实际Metal作业正常终结。当前四qualified来源的计量／数值矩阵通过；
原未qualified室内与独立bias reference等仍开放，**整份原质量范围和RT0–RT9未完成**。

## 原输入与执行图

当前重新解析原RT4a来源，冻结真实现profile，不编辑旧recipe seal或shader身份。
Cornell、Rover、100实例均256²、seed81基础、counter-hash、6反弹／RR3、原camera／HDR／lightbox、
Raw／透明背景／EV0／normal renormalize／mask threshold／tile262144；Materials同固定资格。
100实例使用原sourcecamera100，不能替代RT8的100icons。
原GLB/HDR内容SHA已核对，无材质中性替换或曝光补偿。

| 轨道 | 当前实际作业 |
| --- | --- |
| 性能 | 4来源×2ABI×5组专用空cache及随后warm=80 |
| 质量 | 4来源×2ABI×8seed81–88×16/64/256SPP=192 |
| 自方差参考 | 4来源×2ABI×1024SPP/seed999=8 |
| 同耗时 | 4来源×2ABI×8seed，冻结target256且原whole-sweep排空=64 |

80次性能重复先完成，再用每fixture两ABI warm5中位数的较大值冻结同耗时窗口，
见 [time-budgets.json](time-budgets.json)。无预设加速倍数／最低PSNR门，不根据质量结果更改窗口。
Rover／实例的每cold cache确实empty→Node执行，warm确NotRun；builtin没有derivedcache，不能叫GPUcold。
OS／driver cache及外部系统负载未受控，全部freshprocess不能单独授driver cold。
正常target严格完成、uniform实际SPP、invalid0；timed不强求跨ABI／seed同SPP，只记录实际count且samplePixels=sumCounts。

## 完整产物校验

[postvalidation.json](postvalidation.json)独立纯读检查全部344项目，无错误：
plan→started/result.job→command→report.argv、实际ABI/storage4/8、qualification原模型／HDR／camera／所有固定参数，
只允许已登记seed/SPP变化及先冻结预算；recipe／capture快照／metadata／report的完整SHA链，
NPY dtype／shape／finite／uniformcount与Host work总量。当前binary及脚本SHA对应原plan。
40个全部cold/warm配对身份和五payload一致；96个quality C4/E8五payload逐byte相等；
4组1024 selfreference C4/E8五payload及实际两ABI edgeROI masks相等。
`Unsupported`三camera原stderr／无successreport仍保留，不计通过。

runner成功resume只复核已terminal产物；started-only／失败／半写JSON不自动重跑。
后验校验器提升了原runner较弱的metadata断言，不重新渲染、改产物或放宽门。
初metrics guard字段误写all_passed（validator实际passed），改字段并加入metric源码SHA对应，
原证书保留，最终纯读证书重新生成；未重新执行任何GPU作业。

## 指标与有限范围

256组逐图指标、32个8seed组、16个n5性能组已计算，见 [analysis.json](analysis.json)。
线性beauty为premultiplied HDR RGBA，报告RGBA/RGB/coverage MSE/RMSE，不用任意HDRpeak伪造PSNR。
显示为固定PNG RGBA peak1 PSNR，Gaussian11×11 sigma1.5 SSIM保存R/G/B/A四通道数组；未另存均值字段，alpha通道明确。
EdgeROI由reference Rec709 luma或alpha邻差>.10、8邻域膨胀两像素冻结。
Bright-tail为实际线性luma>10×max(reference q99,1e−6)，只是亮尾诊断，不当全域firefly证明。
定义预登记于 [metric-definitions.json](metric-definitions.json)，identity／offset／edge helper自检通过。
新11×11/RGBA与历史7×7/灰背景合成指标分开，不比较为同一个旧指标或替换旧门。
1024seed999是自身方差诊断，存在reference噪声，不授独立／无噪／无偏或跨引擎模型等价。

### Compact4性能基线

秒：p50 [min,max]，每组n=5；完整两ABI及stdev/相对range在analysis。

| fixture | 来源cache | 来源加载／准备 | 采样到16目标＋最终读回 |
| --- | --- | --- | --- |
| cornell | cold | 0.0580 [0.0470, 0.0654] | 1.9478 [1.9052, 2.2707] |
| cornell | warm | 0.0596 [0.0574, 0.0658] | 2.0034 [1.7712, 2.1647] |
| rover | cold | 4.3516 [4.1087, 4.7069] | 0.5669 [0.5480, 0.6450] |
| rover | warm | 1.7014 [1.6663, 1.7298] | 0.5784 [0.5589, 0.5839] |
| instances | cold | 0.4591 [0.4396, 0.5378] | 0.2256 [0.2091, 0.2383] |
| instances | warm | 0.1400 [0.1224, 0.1546] | 0.2328 [0.2195, 0.2646] |
| materials | cold | 0.0713 [0.0679, 0.0750] | 0.4210 [0.3856, 0.5394] |
| materials | warm | 0.0708 [0.0663, 0.1089] | 0.4598 [0.3880, 0.5752] |

这是当前dev Host墙钟基线，不是GPU纯执行时间。观察到的采样相对range约4%–41%，
小于此波动的单次变化不能直接称加速；后续同输入候选按原重复／质量门对照，不能先承诺倍数。
父子source/CPU阶段、mixed工作和读回跨度不相加为互斥成本。driver／third-party／完整512MiB预算覆盖仍未知。

### Compact4跨seed平均像素RGBA样本方差

| fixture | 16SPP | 64SPP | 256SPP |
| --- | --- | --- | --- |
| cornell | 0.00877089 | 0.00206736 | 0.00052183 |
| rover | 0.00259882 | 0.00068594 | 0.00017667 |
| instances | 0.00649596 | 0.00163363 | 0.00040341 |
| materials | 0.00142480 | 0.00036813 | 0.00008845 |

四来源方差随SPP下降；该事实不证明无偏，不宣称本版算法改进（本版未改shader/BSDF/采样）。
可选科学plot因现运行环境无Matplotlib未生成；表和原数值齐全，未为此改依赖。

## 实际视觉与生成物

当前256SPP四图随本页封存并已逐图查看：四个场景均有有效出图；透明背景在查看器中呈黑色，不能据此认定丢图。GPU运行、raw／guide／counts、metadata、recipe、来源cache、日志与进程终态
全部在 `/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v04/matrix`。
[artifact-index.json](artifact-index.json)给出344条payload/recipe/report/metadata SHA；
[plan.json](plan.json)给出输入与完整执行图；[matrix.py](matrix.py)、[postvalidate.py](postvalidate.py)、[metrics.py](metrics.py)为本次冻结源码副本。
脚本只在原Q根执行；文档副本与原scriptSHA一致，不指示在repo里创建运行数据。

## 独立复核与本版门禁

[独立复核](final-matrix-review.md)与[机器复核](final-matrix-review.json)确认344项终态及完整证书，
独立二维Gaussian核和Welford重算结果一致，SSIM最大浮点差约5.72e−15。
纯读复核未改变产物或重新运行GPU；与原Pixel80渲染字节门分别记录。
本版仅更新QA脚本与文档；Python语法、check_docs、依赖检查、diff检查通过，见[gates.json](gates.json)。

## 继续开放的原门

原浴室两camera与Veach一camera当前因KHR transmission/volume等材质来源和通用Thin能力拒绝，
未替换简单场景／材质；其原配方transparent/RR3也不得改成受控profile以制造通过。
独立full-source Cycles参照与bias、原图／降噪两轨、GUI输入到图/取消/撕裂/保存重开、Web及全预算生命周期继续。
高SPP selfreference不顶替独立小数学验证，driver未知与opaque0不伪峰值VRAM。
本页只授已qualified四来源当前baseline矩阵，不授原全范围完成。
[总清单](../../path-tracing-current-status.md)保留128个原编号及原门。
