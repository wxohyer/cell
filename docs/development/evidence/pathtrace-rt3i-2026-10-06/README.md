# RT3i 可选法线 mip 高光过滤

2026-10-06，基线`00cf9606`，Apple M4／Metal。默认保留原有归一化；新增档案属于实验，
没有修改作者roughness、纹理格式或来源字节。RT3其它验收、RT4–RT9继续。

## 参数与范围

必填`RecipeTrace.normal_filter`：`renormalize-v1`／`unit-mean-vmf-ggx-code-v1`。
GUI“光追法线高光滤波”与CLI `--normal-filter`共用版本；已知新值只重置一次Raw／退休派生降噪，
同值或未知值保持状态。GUI显示潜在适用法线绑定数，不把选择开启等同所有像素都得到过滤。
本轮没有操控或关闭用户正在使用的旧QA窗口，因此新控件的实际Native视觉验收未完成。

仅primary实际选取非零mip、Core从base生成链、normalScale==1、解码base每个法线长度近1且
Z为正时尝试。证书在首次用途链解码内检查并缓存；作者显式链、无mip、非单位输入、其它scale
等回退。长度来自切线空间纹理均值，**不读取TraceImage.normal的像素／coverage均值**。
有效roughness统一进入Surface，BSDF eval／sample／PDF／LUT共用；法线方向和guides不改。

## 有明确限制的公式

采用[Neubelt／Pettineo作者论文](https://blog.selfshadow.com/publications/s2013-shading-course/rad/s2013_pbs_rad_notes.pdf)
HLSL代码的`1/kappa`约定；论文式37为`1/(2*kappa)`，本档明确冻结前者。它是vMF到GGX的
近似，不能把GGX参数解释成精确统计方差，不能保证所有分布、长尾或掠射准确。

```text
Lsafe = min(1, |mean_normal| + delta_q)
delta_q = sqrt(3)/255, f32向上近邻0.0067923563
V = (1-Lsafe²)/(Lsafe*(3-Lsafe²))
rho_effective = fourth_root(min(1, rho⁴+V))
```

量化死区、资格限定和近零均值回退是本实现的保守策略。先饱和再除法；无变化区域直接返回
原rho，避免浮点往返改变delta判断。近单位检查只证明解码数据接近单位，不证明作者分布是vMF。
显式链和源缩图已丢失的统计不恢复；非均匀实例、曲面法线与几何法线不一致仍有建模限制。

证书复用binding.rotation.w，uniform复用sampling.y；仍16vec4／256字节、4storage，无新贴图。
CPU缓存value由16到20字节，按锁定Rust的BTree节点布局核算：64位上界512→568字节，
scratch增加56×(纹理变体数+1)；32位仍512。纹理／HDR／BSDF表共用原预算，上限未提高。
三条有界生成diagnostic的既有预留涵盖资格摘要。Prepared与Renderer档案更新，旧快照严格拒绝。

## 验证

- 参数7项；准备filter选中12项，其中11项CPU和1项既有Metal选光测试；新增资格／预算5项。
- 独立f64／CPU／实际WGSL 168组边界：最大误差CPU4.34e-8、GPU6.28e-8，单调区、保留区逐bit、
  量化边界和非有限回退通过。helper验证不等同BSDF能量验证。
- 实际Job3项：粗级平均法线反射在窄亮环境中由4降至约2.002，证明有效roughness影响真实积分；
  guides、alpha、SPP逐bit保持。10类回退、normal诊断逐bit保持。
- 对齐几何／过滤法线的单位环境白炉：金属／非金属×rho0/.35/1×8seed，16²128SPP；18个RGB均值
  按`.005+6SEM`验证。只证明有限对齐白炉，不证明一般normal-map能量守恒。
- Job17、prepare9、feature-off库144（另15ignored）、Arena普通98及显式Native GPU5通过。
  Native构建、核心受影响wasm目标及Arena wasm编译通过；未进行Cell Web运行。
- M26执行文件与当前默认的固定fixture：HDR／guides／samples／PNG逐字节相同。
  新实验配方PNG／NPY／JSON严格重放相同；旧M26配方与未知filter无输出拒绝。

第一次GUI静态标签漏空格，枚举一致测试失败1项；补齐后98项通过。原始失败日志保留。
量化常数按独立f64检查修正为近邻f32，不将编码短向量误称完整法线方差。

## 三组同尺寸、多seed结果与退化

153/153次64²运行：三种过滤策略，16／64SPP、8seed；每组另有1024SPP有限参照。
Point以无mip／nearest读取原base，估计现有法线着色模型；**不是几何位移物理真值**。
单向交错法线属于双峰分布，正是单一isotropic长度近似的局限。

| 64SPP相对Point1024 | 原有mip MSE | 实验 MSE | 结论 |
| --- | --- | --- | --- |
| 大起伏，rho=0 | 16.000 | 4.044 | 假高光降低，参照0而实验均值仍2.009；残余误差很大 |
| 中起伏，rho=.25 | 13.198 | 5.045 | MSE约-61.8%，seed方差约-35.1%；均值2.516仍明显偏离参照.274 |
| 小起伏，rho=.25 | .03850 | .11922 | MSE约3.10倍，seed方差约+39.7%，过度过滤退化 |

因此**默认保持关闭**。不能把高光展宽、变暗或白炉通过当普遍质量改善。
[逐seed观测](quality-gentle-observations.json)与[全部命令](quality-gentle-runs.json)保留。
无运动／时间残差验收，不宣称闪烁改善。Wall包含CPU、GPU、读回与外部负载，不据此冻结性能。

以下是同64²／64SPP／seed81、实际生产输出，仅将冻结配方EV改为-2后重新CLI出图，未修图。

| 案例 | 原有mip | 实验 | Point参照策略 |
| --- | --- | --- | --- |
| 大起伏 | ![original](steep-original-ev-2.png) | ![filtered](steep-filtered-ev-2.png) | ![point](steep-point-ev-2.png) |
| 中起伏 | ![original](moderate-original-ev-2.png) | ![filtered](moderate-filtered-ev-2.png) | ![point](moderate-point-ev-2.png) |
| 小起伏 | ![original](gentle-original-ev-2.png) | ![filtered](gentle-filtered-ev-2.png) | ![point](gentle-point-ev-2.png) |

完整NPY／源GLB／HDR在本机`/Volumes/App/Cell-RT3i-QA/`，生成与测量程序归档本目录。
Mask coverage、源缩图统计、secondary／shadow／emitter footprint一致性、真实模型与GUI／运动验收
继续；这些不能从本组平面fixture外推。
