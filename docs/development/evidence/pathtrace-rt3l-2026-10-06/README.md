# RT3l 固定着色法线合同与光滑极限数值修复

2026-10-06，基线 `fd5d2483`，Apple M4 / Metal。默认面积灯采样保持原实现；本段修复光滑极限
漫反射余量的浮点消减，并将正类别概率表示为实际随机选择器可访问的区间。

## 已定位的问题与修复

固定 `ng=ns=z`，base=(.8,.3,.05)，metallic=.5、roughness=0，
`wo=(1,0,1e-7)`、`wi=z`。旧式先算接近1的reflectance再相减，得到的连续f：

| RGB | 正向旧f | 反向旧f | 独立f64解析值 |
| --- | --- | --- | --- |
| R | 4.7811323e-8 | 4.7811323e-8 | 3.8770137e-8 |
| G | 2.3905661e-8 | 2.6893868e-8 | 2.0805527e-8 |
| B | 4.9803464e-9 | 4.9803464e-9 | 3.9898148e-9 |

双向G相差约11.1%，绝对差仅2.9882e-9；这是微小量的数值问题，不能解释材质球整体亮度差。
保留[原始失败](normal-diagnostic.txt)，没有放宽互易／PDF／权重阈值。

令 `g(μ)=1-(1-μ)^5`。新实现用有界Horner多项式
`μ*(5+μ*(-10+μ*(10+μ*(-5+μ))))`，在smooth/delta分支直接计算原模型的解析极限：

`f_diffuse = D*(1-F0)*21/(20π)*g(ns·wo)*g(ns·wi)`，`D=base*(1-metallic)`。

相应选择权重为 `luminance(D*(1-F0)*g(ns·wo))`。合法f32 F0<1时平均余量大于旧1e-8
denominator floor；F0=1时diffuse为0，因此此分支无除零奇点。粗糙GGX／多散射、法线构造、
离散镜面反射及作者参数保持原模型。Renderer profile 更新，旧严格快照明确拒绝。

另在μ≈1e-8发现 `p_mirror=1` 而 `p_diffuse>0` 的表示极限。smooth只有两个类别，镜面阈值现在
量化到实际u24网格；两者皆正时各至少占一个格，diffuse质量明确为 `1-p_mirror`。
evaluator/sample/PDF共用实际概率，避免声明了却无法选中的正分量。只有一个非零类别时质量为1。
没有新增随机地址、uniform、storage或纹理。

## 实际验证

- [固定法线GPU](normal-independent-final.txt)：312配置×512次尝试，倾角0/15/45/75°，
  metallic0/.5/1、roughness0/.032/.3/1，包含1e-7及平面1e-8/1e-12极掠射。
  原有互易相对阈值1e-3保持，最大观测6.4474e-7；sample/evaluate PDF与权重误差0。
  平面smooth双向结果另与独立f64公式比较，绝对最大差1.81385e-8；每值要求
  `abs_error <= 1e-12+2e-5*abs(reference)`，微小值也受约束。
- delta离散事件、几何背面裁剪与null事件不重采样；u24区间和互补质量通过。
  cosine proposal 的几何背面概率按独立 `(1-cosθ)/2` 检查，未将接受PDF重新归一化。
- [原BSDF白炉](smooth-u24-final.txt)194配置、解析辐射3项与生产shader1项通过；
  核心Job17与原选光GPU1项通过。Arena普通99项（另5ignored）通过。
  Native两个二进制、核心与Arena wasm编译通过；未进行Cell Web运行或新Native点击验收。
- 最终实际共用GLB 128²64SPP seed81：HDR/alpha/guides/samples与M29逐字节相同。
  PNG/完整配方/全部NPY严格重放逐字节一致，manifest SHA正确，见[输出检查](final-observations.json)。
  本镜头未得到可见提升；修复范围是已证明的极限数值与采样类别支持。

`f_s`的固定法线互易与几何面积测度的输运互易不同。当前相机路径使用着色法线余弦，
与[PBRT radiance约定](https://www.pbr-book.org/3ed-2018/Light_Transport_III_Bidirectional_Methods/The_Path-Space_Measurement_Equation)
一致；一般shading normals仍有[Veach §5.3](https://graphics.stanford.edu/papers/veach_thesis/thesis.pdf)
讨论的能量与非对称限制。`surface()`观察方向相关的法线回退不在本测试范围，没有据此添加
全局normal correction或修改亮度。

## 未采用的面积采样候选

34次实际128²出图：原版与连续linear/bilinear候选，16/64SPP各8seed，各有4096SPP有限参照。
相对合并参照的平均MSE比为 .988735/.991378，像素seed方差比 .990864/.990010；
两组配对差值仅约1.52/2.01个SEM，收益不足以支持默认升级。两个有限参照都用于核对，
不能把高SPP估计当物理真值。alpha/guides/samples逐字节一致；wall不是GPU时间。
[观测](quality-observations.json)与[全部命令](quality-runs.json)保留。

四区域初案有浮点边界归属风险；连续案的helper/新增pairing测试尚有测试harness错误
（回读API、WGSL保留名称meta/target），未完成分布验收。这些失败没有计入通过项，候选代码
已撤出默认源码，原代码与执行文件留在本机QA目录供后续研究。

## 生成物位置

本轮所有运行输出、候选源码、二进制和完整NPY位于 `/Volumes/App/codex/Cell-raytrace-qa/rt3l/`。
13个已确认生成目录已迁入 `/Volumes/App/codex`，包括其它对话的蓝图示例/UI QA与专用缓存，
保留原目录inode及旧路径软链接。清单在 `/Volumes/App/codex/migration-2026-10-06.json`；
全局路径约定保存于 `~/.codex/AGENTS.md`。历史命令和配方保持原记录，通过软链接访问数据。
新Native控件、运动残差、真实模型质量与RT3其它项、RT4–RT9继续。
