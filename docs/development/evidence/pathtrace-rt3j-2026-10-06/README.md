# RT3j Mask 基底超采样与透明度端点修复

2026-10-06，基线 `e317ebdd`，Apple M4 / Metal。DropMesh 是视觉参考；本段使用已知覆盖率、
相关遮罩与实际生产 GPU 输出验收，不将另一渲染器的亮度当真值。

## 修复与可选策略

旧顶点颜色重心插值可能将恒定 alpha=1 算成略小于1，使 cutoff=1 的完全不透明面出现孔洞。
生产 WGSL 现在保留加权插值，并约束到三个顶点分量的凸范围。CPU 发光面功率估计采用相同
范围约束与 alpha 乘法顺序。曾尝试差分形式，但审计发现极小端点消减与负值问题，最终未采用。
实际 WGSL 的 19,194 组计算验证常量、三个顶点逐位保留、所有分量有限且在范围内；相对独立
f64 参考最大误差 `7.861e-8`。此计算测试不替代完整场景 ABI 测试。

必填 `RecipeTrace.mask_filter` 新增两个版本：默认 `mip-threshold-v1`，可选
`primary-base-material-v1`。后者在所有 primary Mask 命中上统一读取提供的 base 级材质贴图，
包括 base color/alpha、normal、metallic-roughness、emission，利用既有相机抖动超采样。
仍按原 footprint 选择 min/mag 空间过滤；保留 wrap、UV、变换与原来源字节。其它路径仍为
已有 LOD0；不增加随机维度、纹理、storage binding、uniform 字节或准备内存。

全材质一致采样保留孔洞与颜色／法线的空间关联；不按 base-color 自身是否缩小来切换其它贴图。
实际 normal LOD=0，因此本策略下不叠加 M27 的 mip 法线滤波。它不能恢复来源缩图已丢失的信息，
也不修复既有 bilinear 透明边缘 RGB 污染；可能增加颗粒与采样带宽，**默认保持原有策略**。

GUI“光追遮罩过滤”、CLI `--mask-filter` 和严格快照共享枚举。变为另一已知值只重置一次 Raw、
退休派生结果；同值和未知值保持原状态。Prepared/Renderer profile 更新；旧配方明确拒绝。

## 实际 GLB 前后结果

128²、64SPP、seed17、单反弹、正交来源相机、黑 HDR、线性检查输出、OIDN 关闭。
方片覆盖中心96²像素；细棋盘实际半数覆盖，cutoff=.6。PNG 是未经编辑的 CLI 原始输出，
完整 HDR/guide/sample 数组位于本机仓库 `target/qa/rt3j/`，小型 GLB/HDR 与脚本已归档。

| 案例 | M27 默认 | 当前默认 | 当前基底超采样 |
| --- | --- | --- | --- |
| 完全不透明，中心平均 alpha | .958903 | 1 | 1 |
| 完全不透明，中心最小 alpha | .609375 | 1 | 1 |
| 半覆盖棋盘，中心平均 alpha | 0 | 0 | .499556 |
| 半覆盖棋盘，全图 alpha 面积 | 0 | 0 | 5239.15625 |

当前默认仍会在此缩小棋盘上将平均 alpha=.5 与 cutoff=.6 比较而丢失覆盖；可选策略恢复
对当前 base 定义的覆盖采样。单 seed 64SPP 的像素噪声仍明显，不据此声称时间稳定性改善。

| 完全不透明修复后 | 棋盘基底超采样 |
| --- | --- |
| ![opaque](opaque-endpoint-base-final.png) | ![cutout](cutout-base-final.png) |

四次最终二进制运行的 PNG/NPY 与先前常量 fixture 逐字节相同；新配方 PNG/NPY/JSON 严格回放
相同，所有 manifest payload SHA 正确。旧 M27 配方及未知档案无输出拒绝，见
[最终检查](final-verification.json)和[实际命令](final-runs.json)。这不表示一般场景默认与 M27
逐字节相同：本段有意修复了顶点插值端点。

## 验证与限制

- 参数8项、生产 shader 验证1项通过；CPU 选光5项包含 cutoff=1 完整发光功率回归。
- 实际 Mask 基础3项、关联4项通过。nearest 半覆盖约 .502678；bilinear cutoff .4/.5/.6
  的测量约 .762726/.502686/.240028，独立积分期望 .760944/.5/.239056。
- 红色不透明与黑／白透明 texel 的颜色覆盖均值符合各空间过滤定义；normal Z 与 coverage、
  单位 emission 与 alpha 逐位一致。覆盖端点、顶点 alpha 与纹理关联、重叠同相遮罩保持关联。
- receiver 与可见孔洞关联、不同分辨率材质贴图、显式 mip=None 等价、normal-filter 交互通过。
  这些固定夹具不证明一般阴影 footprint 或所有多次反弹的过滤一致性。
- 核心 Job17、Arena 普通99（另5项 ignored）、Native 两个二进制构建通过；核心 lib 与 Arena
  wasm 编译通过。`core-final.txt` 另含独立辐射校准3项，具体解释在下一段证据中记录。
- 新控件尚未实际 Native 点击／视觉验收；未操作用户正在使用的窗口。未运行 Cell Web。
  无本段性能基准、真实模型运动或时间残差验收，不宣称普遍画质提升或 RT3 全部完成。

保留了原始 cutoff=1 GPU 失败日志；初次测试代码的 Rust 数字字面量拼写错误也已归档。
最终测试结果与早期失败分开列出，不能用编译或 helper 算术通过替代实际渲染结果。
