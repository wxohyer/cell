# RT3d 用途正确缩放与纹理质量档

基线`fb64b2a8`，2026-10-06，Apple M4／Metal。修改仅涉及Native只读Host与派生纹理，
不新增作品写入；RT3其余算法、RT4–RT9仍在推进。

## 实际合同

- GUI纹理质量与CLI `--texture-edge`仅接受512／1024／2048／0；默认512。
  0保留尺寸，WebP仍转PNG；PNG／JPEG未缩小时保留编码字节。
- 从原始文件重新准备，不能扩大已缩小的Frozen；Existing／Frozen档位不匹配明确拒绝。
  取消／失败恢复已应用档位与旧来源；质量重载保持镜头pose。
- 源相机locator含prepared digest。旧key不再存在时，只在原始摘要、selected scene、
  node、pose、projection相同且camera可用时重限定；否则保留pose、标记Custom。
- Color解sRGB后面积box，再编码sRGB；normal／MR／occlusion与alpha线性box。
  Normal平均保留长度，消费时normalize；没有normal方差／roughness或Mask coverage补偿。
  Alpha独立线性平均，不是预乘RGB的重新分配，也未验证所有透明边缘的能量误差。
- 同源图按color／normal／data用途拆分，并逐材质槽重绑。保留TextureInfo、UV transform、
  sampler、normal scale／occlusion strength、PBR因子与alpha mode。未知extension引用需要
  缩小时拒绝；原尺寸保留引用，由正式importer继续判断是否支持。
- 用途变体和完整mip链进入既有6Mi转换预算，非trace引用至少计base；每张输出base≤16MiB、
  边≤16384、输出纹理≤256张。实际HDR加全部正式用途链仍受8Mi共同限额。
  超额拒绝，不静默降档、不删除mip。缺省minFilter为linear／mip=None，与正式importer一致。
- `gltf-prep-v2`与三份实际工具摘要进入receipt/cache；旧算法或摘要变化的GLB快照拒绝。
  作者格式、正式shader与PreparedInput profile此次未变化。

## 验证分层

[检查日志](check-results.json)同时保留实际初始失败与修复后的结果，未把失败改写为通过。

| 层次 | 结果 |
| --- | --- |
| Node | 3项通过：linear color=188／data alpha=128，NPOT奇数边，encoded vector mean，四档尺寸，共享槽及TextureInfo，原PNG字节及输入不变，完整链超额拒绝，2048²缺省sampler预算，extension保留／拒绝 |
| Arena | 79项通过、5项默认ignored；新增三项为质量取消／失败、camera重限定和四档receipt |
| Native硬件 | 显式运行上述5项通过：RasterHost、controller配方、receiver、canonical upload及OIDN容量；无Window |
| 编译 | Native bins与Arena all-targets wasm通过；wasm不等于浏览器运行 |
| 文档与边界 | fmt／diff、check_docs、format baseline、dependency checker，见检查记录 |
| Native GUI | 桌面锁屏仍未解除，未运行新Select的实际点击、重开或布局验收 |

只读审计发现并修复两项P2：缺省sampler误计mip导致假预算拒绝，以及保留pose却留下失效的
prepared相机key导致快照导出失败；复核未发现剩余P1/P2。审计不是运行验证。

## 实际四档Metal配方重放

[测试源GLB](source-camera.glb)为程序生成的混合用途1025×4 PNG、单三角、显式源相机。
同Material的base／emissive／normal／MR／occlusion共享源图，含UV1、transform、独立sampler、Blend。
CLI各档128²／16SPP／seed41／light-box／transparent；512输出512×1，1K输出1024×3，
2K与原图均保留1025×4。不同档位的nearest采样与Alpha随机coverage可以产生明显不同图案，
这组图仅验证实际路径与配方复现，不是画质提高或coverage无偏的证明。

[实际命令与比对](recipe-results.json)、[重放脚本](replay-check.py)记录：

- 每档首次PNG与回放PNG逐字节相同。
- 每档beauty-rgba、albedo-rgb、normal-rgb NPY均逐字节相同。
- 每档配方与重导出JSON语义完全相同，含真实texture_edge和源相机限定。
- 原始GLB摘要前后相同；旧RT3c GLB配方、768和4096均exit1，未写PNG。

| 档位 | 实际Native输出 |
| --- | --- |
| 512 | ![512 fixture](fixture-512.png) |
| 1K | ![1K fixture](fixture-1024.png) |
| 2K | ![2K fixture](fixture-2048.png) |
| 原始 | ![original fixture](fixture-0.png) |

## 实际Rover与预算

[命令／日志](rover-results.json)、[执行脚本](run-rover.py)使用原始1.7MiB
NASA Perseverance GLB与Aristea 1K HDR；256²／64SPP／seed81、light-box、无舞台、透明背景。
512成功：199307三角、29材质、23用途变体、13缩小、23WebP→PNG，4653568计划texels，
派生GLB32913964字节。所有源文件只读，GLB摘要前后相同。

1K／2K／原始尺寸均明确超过6Mi用途完整链预算，exit1且无PNG；不自动改用512。
“有四档选项”不表示所有模型都能在固定预算内使用高档。原始来源仍保留供正式资源导入，
此次只提供有界预览转换。

![Rover 512 quality](rover-512.png)

未新增多seed能量／细线／运动量化。单次wall包括CPU、GPU和读回，且部分命令与CPU检查
重叠，不能作为性能结论；Node JS heap不是Sharp／WASM／进程RSS硬上限。
