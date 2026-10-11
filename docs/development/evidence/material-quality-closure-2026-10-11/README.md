# 材质质量门关闭证据

2026-10-11，`3df964ac` 后续：保持原作者作品、光源、相机、128×128、64 SPP、seed 0、
总／漫反射／光泽深度 32、RR 起点 32 与关闭降噪，改善 SSS 小亮窗噪声，并恢复历史
Material30 v7／Material32 的完整 Pixel80 逐字节门。

本目录是版本控制摘要，完整 raw、EXR、Blender 场景、CPU／GPU 日志和原始失败保留在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/material-quality-closure-01`。
实现和限制见[次表面散射](../../../../render/docs/subsurface-scattering.md)与
[材质组合合同](../../../../render/docs/material-composition.md)。

## SSS 同一 64 采样质量门

以下数字已由最终 `CELL_ADVANCED_SURFACE` 能力裁剪构建的正式 CLI 在原 PR27 重新
渲染验证。PNG 与 linear raw 的 SHA 与此前 NEE 构建完全相同，冻结定义／来源保持，
64/64、invalid=0、三类 GPU 错误检查通过，见[最终 CLI 证明](final-cli-proof.json)。

固定 ROI 由原相机中心射线命中原立方体后向内侵蚀 2 像素得到，共 7,676 像素；在新图
比较前登记，未按新误差挑选。新 display RGB MSE 必须 ≤ 原 64 SPP MSE × 0.25，独立
linear RGB ROI 均值每通道绝对差必须 ≤ 0.015。既有 numerical／Job／raw 门全部保留。

| 项目 | 结果 |
| --- | --- |
| 原 64 SPP display ROI MSE | 0.010081987064 |
| 新 64 SPP display ROI MSE | 0.000344128078 |
| 新／原比 | 0.03413296166 ≤ 0.25，通过，MSE 降低约 96.59% |
| 新图独立 linear ROI 均值最大差 | 0.000165949214 ≤ 0.015，通过 |
| 独立 null 参考 2048 → 4096 SPP 均值最大变化 | 0.0000177671 |
| 原 phase-only 64 SPP 对同一参考的均值最大差 | 0.001848113185 ≤ 0.015，通过 |

![原64、新64及独立参考](sss-before-new-reference.png)

[原门登记](quality-gates.json)、[新图结果](quality-result.json)、
[原图能量检查](original-energy-result.json)提供准确数字和输入 SHA。

## 独立参考校正

Blender 5.2.0 LTS `fbe6228777e7`，Cycles CPU 2 线程／4096 SPP，Volume Scatter +
Volume Absorption 使用原 PR27 系数 `sigma_t=[0.8,0.4,0.2666666667]`、
`albedo=[0.8,0.6,0.3]`、HG `g=0.3`。表面使用白色 Transparent 表示 IOR 1 的真实
无反射、无方向折射空接口，未改变 Cell 的作者 IOR。相机显式 right／up／−forward 矩阵
匹配 Cell 的 Y-up；原 HDR 分段辐射函数用 10 个明暗／极区／亮窗邻居 texel-centre
相机探针校准，RGB 精确一致。

最初用 Cycles Glass IOR 1 表示界面时，原、新 Cell 都对 0.015 门失败。仅改变参考的
界面表示后，Cycles null 参考与 196 万路径独立 f64 解析 box／HG 随机游走均值一致；
[独立 f64 结果](independent-f64-mean.json)与[纯 Beer 对照](reference-beer-control.json)
同时确认路径、系数、尺度和相机。原 Glass 参考、全部失败和两次收敛运行保留。尚未追踪
到 Cycles 的具体内核机制，不将单变量表示隔离宣称为 Blender 代码缺陷。

修正后绝对 MSE 门为 0.002520497，比错误 Glass 参考的 0.002878382 更严格。
没有放宽 0.015 均值门、修改原图、给新结果加能量补偿或增加原验收采样。

## GPU 物理与历史严格检查

新增 SSS NEE 回归为独立 32×32／256 SPP 数学矩阵，16 场景 × 两 ABI，共 32 次
正式 Job；它没有替换上述 Native 128×128／64 SPP 质量配方。正／负／零 HG 白炉、RGB
Beer、部分 closure 权重、点／面积／mesh 光源、实体遮挡、匹配／非匹配嵌套介质和有限
深度边沿通过，实际错误检查为空、invalid=0、采样完成、两 ABI 原始像素一致。
准确门见[NEE Job 门](nee-job-gates.json)和[结果](nee-job-results.csv)。既有 12 次 SSS
白炉／吸收／混合权重 Job 也通过。

历史门为 Material30 v7 与当前 Material32 的完整 80 字节 Pixel，包括颜色、guide、
count 与诊断，零 ULP 容差。4 场景 × Compact4／Extended8 的 8 对、16×16／2 SPP／
seed 137 原始字节全部相等，运行二进制前后摘要一致；历史 Shader／raw 未更新。
[原始 verdict](pixel80-verdict.txt)保留每对 SHA 和所有门结果。

## 历史 1 ULP 定位与实现

对 untouched Old／Current 的诊断，加入记录的六份 terms／weight／final-eval 版本都保持
每个256像素的最终Pixel80原输出逐字节相同，错误检查为空，才用于定位。primary ray、hit、
Surface、prepared state、direct light与evaluate、延续方向／PDF／cosine均一致；首个稳定
分歧在depth0延续BSDF的最终SS／MS value累积之后、最终weight换算之前。像素79G、125B、
136G各有1 ULP；后续weight／throughput／环境值是下游差异。

记录更早中间量会扰动58或107个raw words；这些运行没有冒充untouched中间值或通过门。
实际修复采用冻结材质能力的静态分派，恢复完整历史原门，未采用试验中的FMA或补偿。
[GPU诊断结论](ulp-diagnostic.md)、[weight首次差异](ulp-weight-first-differences.json)、
[final eval首次差异](ulp-final-eval-first-differences.json)保留证据与限制。
没有捕获导致差异的具体Metal指令，不能把某个FMA宣称为已确认根因。

## 最终 Native 保存既有配方与重开

最终应用真实运行原128×128／64SPP配方，按Cmd+S请求保存既有配方后重新完成64/64；
正常退出pid33616，再由同一签名二进制重开pid34125，根代理未观察到新的宗卷授权提示。
重开原Subsurface配方，正交相机、原模型／环境、曝光0、关闭降噪保持，窗口再次显示
“采样完成·64/64SPP”。两pid真实pipeline日志均为Compact4、Solid=true、
advanced_surface=false、key8。

![最终 Native 重开完成64采样](native-reopen-64spp.png)

[重开AX](native-reopen-64spp-ax.txt)、[运行日志摘录](native-runtime-excerpt.txt)、
[原项目文件比较](native-project-diff.json)与[签名／运行证明](native-proof.json)独立保存。
文件比较仅出现session lock／lease变化，作者文件全部保持。
**此次验证保存既有配方和重开，没有新增作者参数编辑或写入，不将其冒充新参数持久化验收。**

## 验证与剩余范围

最终render单元434通过、32ignored；相关reference22通过、5ignored；wasm构建及最终
NEE／SSS／混合／Aniso／Sheen／缓存／玻璃／194-caseBSDF／controlled GPU回归通过。
调用方asset_preview182通过、11ignored，应用受影响配方相关97通过、4ignored
（trace_recipe_preview15，其它相关82）。ignored没有冒充通过。

初次全cell_editor931项套件在无关Blueprint长压力用例期间由根代理SIGINT中止，原日志保留；
**全应用套件没有完成，不能宣称全应用测试通过**。后续按影响范围运行的配方相关回归通过。

受影响6个Rust文件格式检查通过；**全库格式检查失败**，是基线
`editor/scene/src/lib.rs` 的既有排版差异。原／当前文件SHA相同，基线独立fmt也exit1，
见[完整基线格式证明](fmt-baseline-proof.json)。未修改该文件，也未将全库格式门改成通过。

完整状态见[摘要](summary.json)。本次实现与范围验收已完成；提交身份以包含本证据的 Git 记录为准。
本轮不授予非匹配IOR直线NEE、任意
玻璃caustic、CyclesPrincipledSSS等价或新Web浏览器验收。
