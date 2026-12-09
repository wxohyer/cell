# 各向异性金属数学参考与对照边界

日期：2026-10-11。源码基线：`codex/anisotropic-metal`，
`7883292c133f2a592a44f44055781df7918a0caa` 加本轮工作树修改。
本记录服务于 [RT6 实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-plan-2026-10-05.md)
和[材质升级设计](../../docs/architecture/path-tracing-upgrade-design.md)中的各向异性阶段。

**当前结论：旧各向同性多重散射补偿不能覆盖本任务的各向异性参数范围。**
下述 CPU 参考与白炉计算用于定义数学目标、定位近似误差；它们不代表生产 shader、GPU、
光栅预览、编辑器作者操作或保存重开已经验收。每材质方向性能量表已实现，
首批 CPU 数学资格通过；生产接线仍须另行验收。
后续函数级GPU数值结果见[阶段证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/anisotropic-metal-2026-10-11/README.md)，
该结果仍不覆盖完整场景或Cycles画质。

## 参数与坐标约定

本轮参考的范围是无透射、无清漆、无发光的纯金属反射，先以单位 Fresnel 白炉隔离能量问题。
令感知粗糙度 `r ∈ [0.1, 1]`、强度 `s ∈ [0, 1]`：

```text
alpha  = r²
aspect = sqrt(1 - 0.9 s)
alpha_x = alpha / aspect
alpha_y = alpha * aspect
```

该映射保持 `alpha_x alpha_y = alpha²`、`sqrt(alpha_x alpha_y) = r²`。
`s = 0` 必须连续退化为既有各向同性模型。它允许 `alpha_x > 1`；例如 `r = s = 1`
时两轴约为 `(3.16227766, 0.31622777)`，参考计算不将第一轴裁到 1。
这里不定义 `r < 0.1` 的光滑／delta 策略，也不以本轮结果为那个范围背书。

使用正交局部基 `(T, B, N)`，`x` 对应 `T`、`y` 对应 `B`；`wo` 和 `wi` 都从表面向外。
`mu = w.z`，`phi = atan2(w.y, w.x)`，本记录的方位角均相对于材质旋转后的局部基。
轴旋转 90° 与交换 `alpha_x`、`alpha_y` 应产生对应的同一分布。生产端仍需独立验证
显式切线、手性、镜像 UV、负缩放及旋转单位；单个参考局部坐标系不能证明这些接线正确。

## GGX 单次散射与 VNDF

对于上半球单位半向量 `h = normalize(wo + wi)`，采用：

```text
D(h) = 1 / {pi alpha_x alpha_y [(h.x/alpha_x)² + (h.y/alpha_y)² + h.z²]²}

G1(w) = 2 w.z / {w.z + sqrt(w.z² + (alpha_x w.x)² + (alpha_y w.y)²)}
G2(wo, wi) = G1(wo) G1(wi)
F(c) = F0 + (1 - F0) (1 - c)⁵
f_ss(wo, wi) = F(wo·h) D(h) G2(wo, wi) / (4 wo.z wi.z)
```

`G1` 的形式在掠射角避免显式除以 `mu²`；当 `wo.z <= 0` 或 `wi.z <= 0` 时反射
BRDF 为零。这里固定的是 **uncorrelated Smith**，即两个 `G1` 的乘积。
`D`、`G1`、可见法线分布和椭球变换依据
[Heitz 2018，Sampling the GGX Distribution of Visible Normals，式 1–6](https://jcgt.org/published/0007/04/01/paper.pdf)。
本任务选择的 `G2` 与补偿策略不应写成该采样论文对整个材质模型的保证。

VNDF 的半向量密度及反射方向密度为：

```text
p_h(h | wo) = D(h) G1(wo) max(wo·h, 0) / wo.z
p_ss(wi | wo) = p_h(h | wo) / (4 |wo·h|)
              = D(h) G1(wo) / (4 wo.z)     [有效反射映射内]
```

Heitz 2018 的流程是拉伸视方向、在可见投影圆盘上采样、投回半球，再将法线映回椭球。
对于上半球有效样本，单位 Fresnel 的估计器满足：

```text
f_ss(wo, wi) wi.z / p_ss(wi | wo) = G1(wi)
```

由 VNDF 反射产生的 `wi.z <= 0` 是有概率质量的 null 事件，贡献为零。完整反射方向
分布在球面上的质量为 1，上半球接受质量通常小于 1；不能删除 null 事件后擅自把上半球
PDF 归一化，也不能将拒绝样本重抽为有效样本而继续使用原 PDF。
生产端的 `eval/sample/pdf`、混合 lobe 选择概率和 NEE/MIS 必须遵守同一个约定。

## 独立 CPU 参考的覆盖

入口为参考测试（`../tests/pathtrace_anisotropy_reference.rs`）和
[独立 f64 数学实现](../tests/support/anisotropy_reference.rs)。实现不调用 GPU、shader
解释器或生产采样函数。独立参考只读取系数作为待比较数据，不把该表当成各向异性真值。
同一测试入口的方向表测试另行调用 CPU 生成器，再用独立积分作为 oracle。

能量积分用投影 NDF 的斜率半径 CDF 作变量：

```text
q ∈ [0, 1], rho = sqrt(q / (1 - q))
h = normalize(alpha_x rho cos(phi), alpha_y rho sin(phi), 1)
```

原白炉扫描在 `q` 上使用 Gauss–Legendre；当前 Rust 参考进一步令
`q = sin(theta)²`、`theta ∈ [0, pi/2]`，以规则化掠射端点，再使用 Gauss–Legendre。
方位上使用均匀中点积分。该积分路径与 VNDF 采样函数分开。
另有直接球面 PDF 积分用于交叉核对接受质量和 null 质量。

独立 `rustc --test` 运行记录中 9 条 CPU 测试通过，未加载 GPU 或 EUI；
最终日志为生成物目录中的 `reference-tests-final.log`。Cargo 及完整调用方验证另行记录。
参考测试包括：

| 检查 | 覆盖内容 | 尚不能推出的结论 |
| --- | --- | --- |
| 投影 NDF 归一化 | `∫ D(h) h.z dω = 1` 与两轴面积关系 | 生产 WGSL 数值相同 |
| 互易性与换轴 | `f(wo, wi) = f(wi, wo)`、90° 旋转和轴交换 | 模型切线、实例变换接线正确 |
| 零强度与连续性 | 各向同性闭式公式、`s → 0` | 全部混合材质无回归 |
| VNDF 与 PDF | 球面总质量、null 事件、采样估计与独立积分一致 | 生产混合 PDF 或 MIS 正确 |
| 极值有限性 | 掠射方向、强各向异性、采样边界 | GPU 浮点行为与所有输入安全 |
| 旧 MS 反例 | 保留欠能量和过亮样本 | 新 MS 已通过 |

## 旧各向同性补偿的白炉反例

记各向异性单位 Fresnel 单次散射方向反照率为：

```text
E_aniso(wo) = ∫_hemisphere f_ss(F = 1, wo, wi) wi.z dω_i
```

旧各向同性可分离补偿用 `E_iso(mu)` 及其余弦加权平均 `E_iso_avg`：

```text
f_ms_old(wo, wi) = (1 - E_iso(wo.z)) (1 - E_iso(wi.z))
                  / [pi (1 - E_iso_avg)]
```

当平均值与其实际插值函数一致积分时，这个补偿的半球积分是 `1 - E_iso(wo.z)`。
因此把各向异性单次散射与旧补偿相加，白炉能量成为：

```text
E_total_old(wo) = 1 + E_aniso(wo) - E_iso(wo.z)
```

无吸收、单位 Fresnel、均匀单位环境下，完整能量目标为 1；单次散射本身允许小于 1。
白炉差值检验补偿是否补回对应方向的损失。

本轮已读取的本机生成物根为
`/Volumes/App/codex/Cell-raytrace-qa/rt6/anisotropic-metal-01/cpu/`。
这些是本机数学参考证据，未作为仓库内可迁移生成物发布。

| 文件 | 内容 |
| --- | --- |
| `furnace-192x768.json` | 192 个极向积分点 × 768 个方位点，1008 组参数扫描 |
| `worst-768x3072.json` | 扫描中最暗样本加密到 768 × 3072 |
| `brightest-768x3072.json` | 扫描中过亮样本加密到 768 × 3072 |

扫描参数为 `r = [0.1, 0.2, 0.35, 0.5, 0.7, 0.85, 1]`、
`s = [0, 0.1, 0.25, 0.5, 0.75, 1]`、
`mu = [0.0001, 0.001, 0.01, 0.05, 0.1, 0.3, 0.6, 1]`、
`phi = [0°, 45°, 90°]`。被比较的旧 LUT 文件 SHA-256 为
`b39108d81710b9de62e7b825abdf446f06c075b117f6b161e6b0c002ef37588c`。

| 加密样本 | `r / s / mu / phi` | `E_aniso` | `E_iso` | `E_total_old` | 相对目标 1 的偏差 |
| --- | --- | --- | --- | --- | --- |
| 最暗 | `0.85 / 1 / 0.1 / 90°` | 0.2517190582 | 0.6766258687 | **0.5750931895** | −42.49068105% |
| 过亮 | `0.2 / 1 / 0.05 / 90°` | 0.9522486369 | 0.8839799466 | **1.0682686903** | +6.82686903% |

加密前后这两个白炉值分别相差约 `8.74e-7` 和 `1.18e-5`，远小于其偏离 1 的量级。
1008 组初扫中 `s = 0` 的最大绝对偏差约为 `0.002781`，应作为旧 LUT／参考积分误差背景
保留；它不能解释强各向异性的上述误差。扫描极值也不代表连续参数域的全局极值。

因此旧 MS 在完整强度范围内不予放行。提高样本数、改显示曝光或对结果亮度裁剪不能使这套
方向不匹配的补偿成为合格模型；必须验证所采用的新能量近似及其实际采样。

## 方向性能量表与首批 CPU 资格

CPU 生成器（`../src/pathtrace/anisotropy_energy.rs`）采用每材质 `129 mu × 33 phi` 的方向性 `E/B` 表，利用轴对称将 `phi` 折叠到
第一象限。定义 `E` 为单位 Fresnel 单次散射方向反照率，`B` 为同一积分中乘上
`(1 - wo·h)⁵` 的 Schlick 基函数，因此一般 Schlick 单次散射能量是
`F0 E + (F90 - F0) B`。

为保留原有各向同性基准并减小公共数值误差，用同一组 4096 个确定性 Hammersley
坐标成对计算差分；生成过程为 f64，最终存为 f32：

```text
E_new(r, s, mu, phi) = E_old(r, mu)
                       + [E_num_aniso(r, s, mu, phi) - E_num_iso(r, mu, phi)]
B_new(r, s, mu, phi) = B_old(r, mu)
                       + [B_num_aniso(r, s, mu, phi) - B_num_iso(r, mu, phi)]
```

成对积分必须复用相同样本与算法口径。`s = 0` 时差分应严格消失；有限采样仍会产生误差，
加减差分并不是完整参数域能量准确的证明。

查表在**真实 `mu` 值**与 `phi` 上做线性插值；即使 `mu` 节点使用非均匀布局，也不能
把分段内插值改为对数坐标线性后继续沿用旧平均值。生成器采用
`old_average + integral(quantized_new_directional - old_directional)`，对最终量化修正的
分段函数精确积分。这样保留原基准的零强度极限；它会继承旧表的平均值舍入残差，
不能宣称最终表与平均值逐位相同。独立测试通过另一种分段二点 Gauss 积分检查实际残差。

利用第一象限对称性，余弦加权平均为：

```text
E_avg = (4 / pi) ∫[phi=0..pi/2] ∫[mu=0..1] E(mu, phi) mu dmu dphi
```

`mu` 段 `[u, v]` 上线性函数两端为 `E_u, E_v` 时：

```text
∫[u..v] E(mu) mu dmu = (v-u) [(2u+v) E_u + (u+2v) E_v] / 6
```

`phi` 段的线性函数用梯形积分即可精确积分，`B_avg` 同理。端点外延、第一段到 `mu = 0`
的规则以及系数量化必须与生产查表一致；本实现将 `[0, 1e-6]` 作为恒定掠射延拓。
所有方向 texel 重复完全相同的平均系数，避免方向相关舍入破坏 MS 互易性。

4096 样本差分在 `r=0.1,s=1` 的近法线 Schlick 项中产生过约 `-8.36e-8` 的原始 B。
生成器对 `E` 投影到 `[0,1]`、`B` 投影到 `[0,E]`，单项改变量有固定 `2e-5` 硬门，
超出则建表报错；量化与投影后的差分参与平均值积分。该修正只处理有限样本的矩约束，
不对最终 BRDF 或图像亮度裁剪。独立方向能量误差门始终保持 `0.003`，没有 SEM 放宽。

首批 `5` 组材质的多方向独立参考结果如下，均使用 NDF 变量替换积分，未调用生成器采样。

| `r / s` | 最大 `E` 绝对误差 | 最大 `B` 绝对误差 |
| --- | --- | --- |
| `0.1 / 1` | 0.002186667 | 0.002859033 |
| `0.2 / 1` | 0.001551200 | 0.002390953 |
| `0.5 / 0.5` | 0.000227070 | 0.000280464 |
| `0.85 / 1` | 0.001131664 | 0.000288252 |
| `1 / 1` | 0.001549635 | 0.000254163 |

固定测试已扩为表中的 `60` 方向／材质，含后续扫描发现的困难中间格点。
另对 `r=0.1,s=1` 的困难区域增加 `833` 方向：
`mu` 在 `1e-4..0.3` 的 `49` 个几何间隔点，方位为距 90° `0..0.1` 弧度的 `17` 个点。
最大 `E/B` 误差约 `0.00218645 / 0.00285874`。最差点为
`mu=0.009034012887704057, phi=1.5457963267948966`，再用 `1024 × 4096`
积分复核为 `0.0021863085 / 0.0028586793`，与初扫差异低于 `1.4e-7`。
该中间格点已补进固定测试；这些有限点通过不构成连续全域误差上界。

零强度测试中，`s=1e-5` 和 `s=1e-3` 相对旧表的最大系数变化分别为约
`8.94e-7`、`8.83e-5`。最终 `9/9` CPU 测试运行约 `6.01` 秒。
最终表的独立平均值与存储均值相差不超过首批观测的 `3e-8`。
另对 `r=[0.1,0.2,0.35,0.5,0.7,0.85,1]` 与
`s=[0.1,0.25,0.5,0.75,1]` 共 `35` 组执行实际 Rust 建表，均未触发物理矩硬门。
无效参数和逐方向节点取消检查保留为测试。

生成物另包括 `build-matrix.json`、`check-rust-r01-s1-dense.json`、
`check-rust-r01-s1-dense-worst-1024x4096.json` 与实际 Rust 表的 `f32le` 文件。
每表 `4257` texel、`68,112` 字节；建表暂存包括输出、f64 修正数组与预计算圆盘样本，
约 `240 KiB`。生产准备过程的唯一材质复用、16 份上限、取消/预算传播由调用方另行验证。

仍须验证整个授权参数域的连续误差上界、生产方位折叠和接缝、MS 与完整混合 BRDF、
生产 `eval/sample/pdf`、混合概率和 GPU 精度。此处的通过结论限于已列 CPU 数学资格。

## Cycles 与 glTF 的可比较范围

2026-10-11 核对了
[Blender 官方 Cycles `bsdf_microfacet.h`](https://github.com/blender/blender/blob/main/intern/cycles/kernel/closure/bsdf_microfacet.h)。
该文件读取内容的 SHA-256 为
`71e717bad2afa630b308ec1ee6778e66e1b3b856079fc80fecff30f3878640a2`。
引用来自可变 `main`，不构成已冻结的 Blender 二进制版本或对照渲染证据。

| 项目 | 本文参考 | 核对到的 Cycles 实现 | 对照影响 |
| --- | --- | --- | --- |
| GGX 遮蔽 | `G1(wo) G1(wi)` | `1 / (1 + lambda_i + lambda_o)`，相关 Smith | 相同轴和 Fresnel 也不保证相同 BRDF |
| 轴范围 | 允许 `alpha_x > 1` | GGX setup 对两个轴使用 `saturatef` | 高粗糙度强各向异性可发生轴裁剪 |
| VNDF | Heitz 2018 独立参考 | 源码明确实现该论文的几何采样 | 可以核对采样几何，不代表整套 BSDF 相同 |
| 能量补偿 | 方向表与可分离补偿 | `microfacet_ggx_preserve_energy` 使用 `energy_scale` 及 Fresnel 权重调整 | 不能把两者的 MS 当成同一个模型 |

[Khronos 官方 `KHR_materials_anisotropy`](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_anisotropy)
使用 `alpha_t = mix(r², 1, s²)`、`alpha_b = r²`。其方向／强度纹理采用线性数据，
RG 表示切线空间方向、B 乘强度。这与本文保持轴乘积的映射不同；参数名一致或方向图接入
不等于材质外观无损等价。导入质量须单独记录映射与近似范围。

## Phase 2 固定 Glossy 节点映射

恢复阶段读取本机已下载的官方 Cycles `fbe6228777e7` 源码，并核对
[`svm/closure.h`](https://github.com/blender/blender/blob/fbe6228777e7/intern/cycles/kernel/svm/closure.h)
与 [`bsdf_microfacet.h`](https://github.com/blender/blender/blob/fbe6228777e7/intern/cycles/kernel/closure/bsdf_microfacet.h)。
文件 SHA-256 分别为 `585a5e6a6a9507e76983a2cf2e5fdb757f70e9213c5f1b151e6b8ed47842c673`
和 `9beda8985de2e6aba8003ace3e4ed2e599e26c27863ab848f1e8fcca12e3ff6e`。
后续脚本仍须记录实际二进制 build hash；来源核对不代替 Blender 执行。

Glossy/Anisotropic 节点采用与 Principled 不同的强度映射。
负的 Glossy 输入 `g` 得到 `alpha_x=r²/(1+g)`、`alpha_y=r²(1+g)`。
因此同 Cell 双轴必须输入 `g=sqrt(1−0.9s)−1`；`s=0.75` 时约 `−0.4299123`。
把 Cell 的 `0.75` 直接设给 Glossy 会交换并改变双轴，不能用作同参对照。
节点旋转单位是圈数；CPU参考将对象线性变换后的切向量传给节点，并把 Cell
旋转乘以 `tangent.w × sign(det(world))` 后除以 `2π`。所有变换仍保留在共同网格实例上。

白色 Glossy `GGX` 的 closure 没有角度相关 Fresnel，适合作为 `F=1` 单次散射诊断；
`MULTI_GGX` 额外调用常量 Fresnel 的能量保留，因此可以单独检查白炉补偿。
两者依旧采用 Cycles 相关 Smith，Multi-GGX 的能量保留与 Cell 方向可分离补偿不同。
面积灯均值差仅作模型差异诊断，不设逐像素等价门。

固定脚本见 render_cycles.py（`../tests/fixtures/anisotropic-metal-v1/render_cycles.py`），
完整Job回归见 pathtrace_anisotropy_jobs.rs（`../tests/pathtrace_anisotropy_jobs.rs`）。
本阶段先用共同平面和偏置矩形光验证实际实例传递；它不替代原计划的完整球面画质矩阵。

## 冻结条件后的 Cycles 对照计划

以下是首阶段制定的完整画质计划，尚未全部执行。首阶段函数级GPU及恢复阶段的实际执行状态
以阶段证据为准；计划本身不代表已完成。
固定网格规格、相机、线性辐亮度、材质参数矩阵、采样和输出约束位于
机器可读对照配方（`../tests/fixtures/anisotropic-metal-v1/comparison-plan.json`）。
执行时导出同一份显式切线网格供两引擎读取，记录实际closure/版本，不能以各自默认球体替代。

1. 冻结 Blender 版本、build hash、Cycles 源码提交、渲染设备／后端和脚本哈希；保存 `.blend`
   与全部参数。记录实际 closure 的 `alpha_x/alpha_y`、Fresnel 和补偿模式。
2. 首先使用单位 Fresnel 的纯反射 closure，Cell 端设单位金属反射率；随后单独增加有限
   `F0`／着色金属。若选用的 Blender 节点不能保证单位 Fresnel，应改用可明确控制的 closure
   并记录配置，不能仅凭节点颜色为白色认定 `F = 1`。
3. 固定同一网格、法线、显式切线、手性、相机和世界尺度。先关闭 normal／bump／置换／方向图，
   对 `0°/45°/90°` 旋转逐组核对轴方向；再单列镜像 UV、负缩放与方向图样本。
4. 分开输出均匀单位环境白炉，以及固定面积灯／固定 HDR 的高光方向图样。白炉使用线性
   浮点 EXR、单位环境强度；关闭降噪、曝光乘数、色调映射／显示变换、合成后处理和亮度裁剪。
   直接读取 scene-linear 数值，不能以屏幕截图亮度代替能量读数。
5. 先选两轴均不触发 Cycles 裁剪的交集参数；对超出范围的样本明确标记模型不同。
   即使节点 roughness／anisotropy 数值相同，也要核对实际轴值，不能假定参数同义。
6. 固定采样、路径深度、种子和环境参数，保留多个种子及收敛记录。用白炉均值／偏差评价
   能量，用高光主轴、旋转关系和截面评价图样。分别记录噪声、几何边界误差与模型差异。
7. 报告分别列出独立 CPU 数学参考、Cell 生产 GPU、Cycles 对照、光栅近似和作者流程证据。
   未统一 `G2`、轴裁剪、Fresnel 与 MS 模型时，绝对能量或逐像素差值只能用于诊断，
   不能宣称 Cycles 逐像素等价，也不能凭相似高光宣布生产物理验收完成。
