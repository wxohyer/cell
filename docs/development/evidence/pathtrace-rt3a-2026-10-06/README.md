# RT3a 实际样本浮点guides

基线 `aa32e9ec`，只改变派生guide与OIDN输入处理；颜色RNG、来源模型／HDR和Project作品未改变。

## 数据合同

积分器返回实际beauty primary hit的albedo与world shading normal；每个valid样本同时累积，
不额外求交或消耗RNG。背景及invalid无guide，Mask／Blend使用同一接受判定。读回为
`sum/N` box均值：linear albedo在[0,1]，signed normal在[-1,1]并保留平均后缩短的长度。
工作albedo.w保存真实guide hit count；非环境时须与beauty alpha相同，环境miss的guide为0。

移除RGB8／oct／中心样本，count.z改为低位饱和invalid，count.w保留。GPU Pixel80；所有分配、
发布、resize、读回、分块上传按同一stride。CPU仍两RGB数组，beauty读回44B/pixel＋结构，
启用receiver再12B；没有虚构额外CPU coverage数组。128MiB binding／512MiB consumer不变。

透明／纯色worker保留现有前景条件颜色兼容策略，并以同一Ao条件化guides。Ao=0全部清0，
正值不以epsilon替代，保留短法线；条件化输入不冒充原始完整像素重建。环境背景不除。
`cleanAux=false`，未做aux预滤波；原始NPY、metadata、alpha、guides和receiver均保留。
[OIDN官方说明](https://www.openimagedenoise.org/documentation.html#albedos)支持每样本累积guides及
不normalize最终法线；本轮同时读取实际缓存OIDN2.5.1文档，透明兼容策略需单独量化。

## 功能回归与源码审计

[检查记录](guide-results.json)分别记录：

- CPU图像3、条件化1；实际GPU Job12与shader1通过。
- 已知常量面验证 `albedo=a*Ao, normal=n*Ao`；两层Blend8seed命中概率约.5/.25，guides由实际首个接受面拥有。
- 同像素相反切向法线保留短均值；环境miss、invalid原子更新与16² resize无旧guide残留。
- 实际OIDN2通过，RGB-only、0/tiny/1 coverage、取消、容量和UDC保留覆盖。
- Arena80全部通过，包括5项无Window Native；Native/default/两侧wasm编译分别记录。

独立只读审计未发现P1/P2；它没有替代实际运行。
[三例输出](disabled-equivalence.json)的PNG与beauty与RT2f相同；当前12份PNG/NPY重放相同，
guides按预期变化。[旧profile](old-profile-refusal.json)明确无输出拒绝。

发现并修复CLI重导出遗漏shadow-catcher实际高度：
[非零重基测试](rebase-reexport.json)将捕获frame y移32，height2解析为实际height34，重导出与
再次回放PNG及四个NPY相同；grounded高度同步。这里只编辑派生QA JSON，没有改来源。

## 多seed实际质量对照

同一Rover GLB／HDR摘要、默认镜头、256²、柔光箱、透明、exposure0，16/64/256SPP各8seed。
[49次实际运行](quality-runs.json)含1024SPP seed701原始参照与48个guided输出。
24/24前后raw HDR逐字节一致，证明本段未改变其采样结果。

[显示指标](quality-metrics.json)使用真实PNG alpha在linear18%grey上合成，再sRGB编码。
PSNR与7×7 uniform SSIM均相对此实现自身1024SPP原始图；edge mask来自参照alpha变化。
这不是独立物理参照，不证明能量无偏或普遍画质提升。

| SPP | PSNR前→后 | 边缘PSNR前→后 | 平均总耗时前→后 |
| --- | --- | --- | --- |
| 16 | 32.34→33.38dB | 25.21→25.93dB | 1.122→1.061s |
| 64 | 35.10→36.49dB | 27.91→29.06dB | 1.915→1.942s |
| 256 | 37.52→39.01dB | 29.77→31.21dB | 5.498→5.656s |

耗时包括CPU、GPU、读回和OIDN，不是GPU timestamp或驻留热作业对照。driver/cache与并发
会影响它。固定镜头8seed输出方差增加约16%／13%／4%；raw variance保持相同。
误差更低与方差更高同时存在：新guides真实含采样噪声，旧中心guides有固定混叠。
不能把误差改善说成闪烁改善，也不能以一个Rover数据集关闭完整RT3。

[线性降噪误差](hdr-quality.json)通过官方OIDN2.5.1 CPU CLI重现相同输入与worker策略：
全部48张PNG最大差≤1byte且>99%字节相同，随后直接取得PFM HDR输出并乘原Ao。
没有从tonemapped PNG反推HDR。相对自身参照，HDR RGB MSE前→后：
16SPP .002168→.001468；64SPP .001350→.000724；256SPP .000963→.000432。
`measure-hdr.py`记录完整命令与校验；辅助图像仍未预滤波，透明细线／移动相机需继续验证。

## 可复核生成物

以下是同一seed81的原始CLI导出PNG，没有修图／AI生成。黑色查看器背景与输出alpha不同，
不要仅据缩略图判断所有细节。

| SPP | 之前 | 之后 |
| --- | --- | --- |
| 16 | ![16之前](before-16-81.png) | ![16之后](after-16-81.png) |
| 64 | ![64之前](before-64-81.png) | ![64之后](after-64-81.png) |

[运行程序](run-quality.py)、[显示分析](measure-quality.py)、[HDR分析](measure-hdr.py)保留
本次机器上的确切输入／输出路径；重跑需选择新的输出目录，不覆盖已登记结果。
[对照构建恢复](wip-recovery.json)记录仅stash8个本任务文件、逐字节恢复后删除任务stash；
两个独立headless binary及输入摘要在运行清单中，未保留第二套生产renderer。

[QA bundle](qa-bundle.json)仅准备文件，未启动。此前桌面锁屏／浏览器本机地址策略阻止GUI验收；
本轮没有尝试绕过，也没有把语义控件测试或无Window Metal当作实际Native点击。
下一阶段为用途正确mip／footprint与质量档，之后单独推进BSDF、选光和采样稳定性。
