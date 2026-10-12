# V04b 最终矩阵独立只读审阅

基线8f68da12；只读最终source/definitions/certificate/analysis及少量原样本CPU重算，未运行renderer/GPU/Cargo，未修改任何既有脚本、plan或产物。SHA与详细复核在final-matrix-review.json。

## 结论

最终分析没有发现阻断计算或范围问题。344supported terminal/certificate passed，errors[]；256 metrics、32八seed groups、80 performance runs（16组）、40全部cold/warm pairs、96quality两ABI字节对照、4self-reference两ABI与ROI成立。overall_original_scope_complete仍false，三个室内Unsupported原件没有变绿。

metric source SHA与最终certificate、plan/time/qualification/validator/definitions全部相符。此前all_passed误guard改为实际passed并加sourceSHAguard，旧certificate保留；此次修复只重校验证书/分析，没有重新渲染或改raw。

## 独立计算

- Cornell C4 quality16/seed81与Rover E8 timed/seed88分别重算linearRGBA/RGB/coverage MSE、RMSE、displayRGBA PSNR、edgeROI及bright-tail。全部一致，最大scalar差约1.42e-14（浮点归约）。
- SSIM用独立完整二维11×11 Gaussian核逐shift累加，不调用metrics.py的separable helper；最大绝对差5.72e-15／8.88e-16。
- 两组八seed均值/方差用逐帧Welford方法重算，对stack.var(ddof=1)一致；均值图MSE差最多5.42e-20。
- 80个performance原records所有五字段的min/max/mean/median/stdev/relative range均重算exact。256metric实际SPP逐项与terminal report吻合。另独立重算全部4个fixture的C4/E8参考PNG ROI，mask全部相同且像素数/哈希与证书逐项吻合。

## 解释与原门

1024SPP seed999只是同实现有限噪声selfreference，MSE和samplevariance不授bias／无偏或物理真值。当前PNG RGBA peak1 PSNR、Gaussian11 sigma1.5 valid-interior SSIM不是旧7×7/线性灰合成指标，定义/source/output一致且没有新增数值pass门。RGBA含alpha，不能改名RGB score；源给四通道SSIM数组，平均可由数组算出，但没有独立序列化meanSSIM字段。

16→64→256的八seed逐图meanRGBA误差在四fixture当前数据中下降，两ABI固定SPP/seed五payload全相同；这是同算法采样噪声观察，不是算法提升、必然单调或独立bias证据。

64 timed图原target256不变，实际17–38SPP逐项记录；same-time variance混合实际counts，不能当256SPP图。whole-sweep/排空会overshoot，不是精确相同GPU时间门。E8在本窗口完成更多samples是当前布局/Host测量现象，不授默认采用、稳定或跨机器性能倍率。

Derivedcache五对冷暖用于GLB；builtin明确notapplicable，未清OS/drivercache。managed高水位不等VRAM/RSS。四supportedfixture原矩阵完成，室内材质/独立整场参照/UIp95/缩略图batch100/bake/完整RT0等仍开放；本页不扩大门或授全计划完成。
