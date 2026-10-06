# RT3c 完整mip链与primary footprint

基线`bc12cffe`，2026-10-06，macOS Apple M4／Metal。此段只改变只读Trace输入、
纹理准备与primary采样；不提供作者写入或项目保存。RT3、RT4–RT9仍未全部完成。

## 实现与预算

- Arena复用正式`DecodedTextureMip`并复制完整verified source链；各Vec和每级RGBA8同时进入
  TraceAllocation／cpu_scene预算，不把渲染生成结果当作作者纹理或verified proof。
- 显式多级链保留且不补尾；base-only且sampler请求mip才生成到1×1。NPOT面积box包含奇数边。
  Color在解sRGB后平均，alpha线性；Normal保留signed向量均值，消费时归一化；MR线性。
  Normal／MR分开key，Color角色共享；作者多级链不会因sampler不同重复打包。
- float级别连续存储，binding保存级数；GPU推导逐级offset，保持Compact4四storage。
  min／mag独立，mip=None限0；mip Nearest取最近级，Linear跨级插值，wrap／UV0–3／transform保留。
- primary邻接rays共用jitter／seed，不加RNG；透视／正交／near-plane同一camera函数。
  inverse变换后在三角平面求bary导数；cross-product避免合法细长局部三角的Gram抵消。
  失败使用独立conservative标志，不能被相反UV抵消。opacity／surface／primary guides共用footprint。
- 源base16MiB／整链32MiB、总解码128MiB；各用途完整float链加HDR共同受8,388,608 texels、
  128MiB单storage、512MiBPrepared输出限制。生成直接追加预留array，无整链scratch。
  allocator、decoder工作集、driver、SDK与进程RSS仍不在这些逻辑布局统计中。

## 验证分层

完整命令、原始错误与输出保存在[检查记录](check-results.json)，没有以0 tests计通过。

| 层次 | 实际结果 |
| --- | --- |
| 纯CPU texture helpers | 2项：NPOT奇数／细长链、linear color／alpha／vector／data、显式作者链不补尾、取消及容量拒绝 |
| preparation | 9项：完整链＋HDR、用途去重、不同sampler作者链共享、旧base可装而整链超额的拒绝、retained≤forecast等 |
| Metal Job | 13项通过；新增texture fixture最后再单独运行1项，包含透视／正交／near-plane |
| 实际texture pixels | coarse checker线性RGB=0.5；min／mag独立；mip=None；lambda=0.25 trilinear；显式partial链；Mask／Blend与guides；Y放大10000的细长三角＋相反UV |
| Arena | 普通76项与显式ignored Native5项分别运行；没有窗口，含RasterHost及controller配方回放 |
| 编译 | Native bins、Root／Arena wasm分别通过；wasm编译不表示浏览器运行 |
| CLI实际保存重开 | 当前Rover新配方→回放→重导出相等；PNG／全部原始NPY逐字节相同；实际RT3b旧profile退出1且无PNG |
| GUI／视觉 | 独立RT3c QA包已创建但未启动，桌面锁屏仍阻止GUI；仅查看实际无窗口PNG，不算GUI交互验收 |

首轮shader因WGSL保留字`filter`失败，已修正；新CPU fixture首次缺normals，被现有normal-map合同
正确拒绝，补齐输入后9项通过。不存在`pathtrace_shader` target的首次调用未执行测试；正确入口是
`shader_validation`。只读复核发现作者链重复打包与skinny Gram退化两项P2，修正后复核关闭且有回归。

## 同尺寸Rover对照

[24次当前实际运行](quality-runs.json)对照保留RT3b的24次off运行：256²，16／64／256SPP各8seed
（81–88），同GLB／HDR／镜头／柔光箱／无舞台／透明背景／曝光0／OIDN2.5.1 High，aux关闭。
[量化程序](measure-quality.py)同时使用旧、新算法自身1024SPP seed701 raw参照，均非独立物理真值。
实际filtered HDR重新编码PNG到1byte内、99%以上字节相同；降噪只改RGB，guides／alpha完整保留。

相对**当前**高SPP参照的平均结果：

| SPP | 降噪display PSNR 旧→新 | SSIM 旧→新 | 原始HDR MSE 旧→新 | display seed方差变化 |
| --- | --- | --- | --- | --- |
| 16 | 33.3755→33.3802 | .985938→.985948 | .00331464→.00332902 | +0.11% |
| 64 | 36.4872→36.4969 | .992899→.992911 | .000931143→.000932001 | +0.19% |
| 256 | 39.0003→39.0049 | .995804→.995809 | .000270030→.000270114 | +0.23% |

[全部双参照统计](quality-metrics.json)包含固定mast／suspension ROI、边缘、raw／filtered HDR。
误差变化很小且原始HDR MSE／seed方差略升，不能宣称Rover明显更清晰或闪烁改善。
两个1024SPP参照全图RGB均值.057055759→.057056185，差约0.00075%；这是自身参照，不能证明无偏。
新旧raw alpha有13/24对逐字节相同；其余每张最多3个像素变化，最大coverage差1/16，符合
primary alpha使用实际过滤后的纹理，而不是要求旧LOD0覆盖完全不变。
没有细字／镜头运动／独立白炉验收；粗checker解析fixture另提供精确minification证据。

下列是未修改的实际CLI输出（seed81），透明区域在预览器中呈黑色：

| SPP | 旧LOD0 | 当前primary mip |
| --- | --- | --- |
| 16 | ![before16](before-16.png) | ![after16](after-16.png) |
| 64 | ![before64](before-64.png) | ![after64](after-64.png) |

## 成本与限制

初始24次质量运行的头段与编译／测试时间重叠，不据其wall作隔离性能结论。
之后[24次串行cold复跑](timing.json)各SPP4seed（81–84），不写NPY、没有其他GPU作业；
旧、新PNG全部与对应质量运行逐字节匹配。

| SPP | 整体wall均值 旧→新 | 全进程峰值RSS均值 旧→新 |
| --- | --- | --- |
| 16 | 1.103→1.114s | 548.0→548.1MiB |
| 64 | 1.992→2.266s | 545.2→549.4MiB |
| 256 | 5.629→6.746s | 548.3→528.0MiB |

256SPP端到端约慢20%，应由RT4单独优化／复核；RSS受驱动／系统回收影响，不能作为硬内存上限或
证明新布局更省内存。这是同机有限cold样本，不是跨平台性能保证。

secondary／shadow／NEE emitter仍LOD0；isotropic而非anisotropic；未做Mask coverage修正或
normal方差驱动roughness补偿。预处理默认512缩图仍可能损失细节，质量档继续下一段实施。
旧renderer与prepared profiles严格拒绝，[实际回放与拒绝](recipe-results.json)记录对应命令。

生成物在ignored/private tmp；QA包`/private/tmp/Cell-Raytrace-RT3c-QA.app`没有启动。
仓库只保存原始四张PNG、JSON记录与[运行](run-quality.py)／[量化](measure-quality.py)／
[成本](repeat-timing.py)／[回放](replay-check.py)程序，没有复制来源模型、HDR、OIDN或大量NPY。
