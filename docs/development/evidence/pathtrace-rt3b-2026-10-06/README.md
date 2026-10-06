# RT3b 可选OIDN辅助图预滤波

基线 `f475d3e2`。本阶段只增加可选CPU降噪模式及其临时配方／发布合同，不改变追踪shader、
采样、作者资产或原始guides。默认关闭，普通OIDN保持RT3a输入及输出。

## 算法与生命周期

依据实际缓存OIDN2.5.1官方文档的“Denoising with Prefiltering”示例：同一device创建独立
albedo／normal RT filters，分别绑定该guide及同一buffer的output，不绑定color；hdr／srgb均false。
顺序执行已提供的guide，再执行hdr=true／srgb=false的beauty，所有辅助pass成功后才设置cleanAux=true。
保持官方默认High；cleanAux的High模型与普通guided模型不同，成本不仅是两个额外pass。

每次从不可变TraceImage重新拷贝并按既有foreground coverage条件化；辅助滤波只改worker副本。
无albedo保持RGB-only，albedo-only执行一次，双guide执行两次。地址增长／尺寸／guide组合／模式变化
重绑及commit。SDK输出非有限值明确拒绝。RAII在commit／execute任何返回路径清除借用的取消指针。
失败或取消销毁全部filters，device及四个Rust数组容量保留；后续从raw重新建立，不发布部分结果。

Rust预算按实际worker布局和四个capacity收费，不新增图像数组。SDK模型、scratch、线程、allocator
及driver不包含在这个账本；官方maxMemoryMB也只提供尽力请求，不能称为硬RSS限额。本轮直接测进程峰值。

## Host与输出

GUI“预滤波辅助图”默认关闭，CLI为 `--denoise true --denoise-prefilter true`。
共享DTO／严格快照明确保存 `oidn_prefiltered`；旧二进制拒绝未知值，原有off／oidn含义保持。
`--capture-npy`保留降噪前HDR；`--capture-filtered-npy`保存实际worker输出HDR。
filtered目录内albedo／normal仍为原始Monte Carlo均值，alpha及receiver仍原样，不导出内部预滤波数组。

[实际快照重放](recipe-replay.json)从最新Native binary导出并重新读取预滤波配方，PNG及全部raw／filtered
NPY逐字节相同，重导出JSON相同。[拒绝记录](rejections.json)验证旧binary未知模式、未开降噪却请求预滤波
或filtered NPY、配方与当前参数混用，全部明确失败且没有PNG。RT3b QA bundle已生成，未启动或宣称GUI验收。

独立只读审计发现两项时序问题并修复：

- 每次退休递增单调options revision，OFF→ON→OFF不能把旧取消错误记为当前失败。
- fresh derived成功入队后撤销尚待处理的raw恢复；上传准入拒绝仍保留pending并可重试。

修正后的只读复核未发现P1/P2。源码审计、无Window GPU运行与实际桌面交互仍是不同证据。

## 实际质量

[48次运行](quality-runs.json)使用同一冻结binary、Rover GLB／HDR、256²、柔光箱、透明背景、
exposure0，16／64／256SPP各8seed（81–88）。参照复用RT3a自身RAW1024SPP seed701；
没有独立物理ground truth，不以本数据判断系统能量偏差。

[量化](quality-metrics.json)直接读取实际filtered HDR，不从PNG反推：全部48张HDR重新编码PNG
最大差≤1byte、>99%字节相同。24/24 off/on raw beauty与guides逐字节相同，off与RT3a的24张PNG及
raw beauty逐字节相同，过滤前后alpha／原始guides保留。显示指标与RT3a一致：linear18%grey合成后sRGB，
7×7 uniform SSIM。细节ROI在指标计算前从真实图像选定，覆盖mast／左侧悬挂，未测试细字fixture。

| SPP | PSNR off→on | 边缘PSNR off→on | 线性HDR RGB MSE off→on | 显示seed方差变化 |
| --- | --- | --- | --- | --- |
| 16 | 33.38→33.77dB | 25.93→26.68dB | .001468→.001279 | −4.2% |
| 64 | 36.49→37.02dB | 29.06→30.03dB | .000724→.000604 | ＋1.1% |
| 256 | 39.01→39.85dB | 31.21→32.49dB | .000432→.000313 | ＋12.6% |

细节ROI平均PSNR分别提高.46／.71／1.59dB。质量误差降低，但seed方差并非各档降低；固定镜头
多seed不是运动相机或temporal flicker验收。不能宣称所有材质或透明细边普遍改善。

## 成本与验证

[16SPP独立冷进程重测](timing-repeat.json)在编译／测试／质量运行全部结束后进行，各模式8次，
每张PNG摘要必须与质量运行一致；省略NPY文件写入。平均总时间off1.056s／on1.235s，进程峰值
RSS547.3／696.6MiB。64／256SPP完整质量运行平均总时间1.961→2.070s／5.614→5.813s，含两套NPY写入。
最初16SPP质量运行与构建／其他测试存在短暂并发，其时间不能当作独立成本测量。

[复用worker](check-results.json)用真实16SPP raw capture，每模式首次＋5次热调用，输出每次相同。
热调用平均约.0304s／.1378s；辅助两pass约.0802s，beauty约.0405s。计时为CPU同步调用和commit，
不是GPU timestamp。设备／driver／缓存／温度影响性能，数据不构成普遍性能门槛。

检查记录包含实际OIDN模式／尺寸／guide／tiny coverage／错误复用、测试API注入三个阶段commit失败、
取消及非有限输出后的清理、实际Metal上传拒绝／重试、controller开关与DTO往返、Arena Native与wasm构建。
注入API是确定性生命周期回归，不冒充真实SDK OOM或实际桌面操作。

桌面锁屏尚未解决，本轮GUI按钮、视觉／运动交互仍未验收；没有Windows／Linux设备证据。
完整RT3纹理／BSDF／选光／采样及后续RT4–RT9继续按授权计划实施。

## 未修改的真实生成物

以下四张来自实际CLI，未修图或AI生成，透明背景在查看器上可能显示黑色。

| 16SPP off | 16SPP on |
| --- | --- |
| ![off16](off-16-81.png) | ![on16](on-16-81.png) |

| 64SPP off | 64SPP on |
| --- | --- |
| ![off64](off-64-81.png) | ![on64](on-64-81.png) |

复现脚本：[运行](run-quality.py)、[指标](measure-quality.py)、[独立冷成本](repeat-timing.py)。
运行与捕获路径按本机QA目录记录，不改来源文件。
