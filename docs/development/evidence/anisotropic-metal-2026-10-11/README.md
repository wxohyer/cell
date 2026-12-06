# 各向异性金属：作者合同与 BSDF 核心验收

日期：2026-10-11。基线为提交 `7883292c133f2a592a44f44055781df7918a0caa`
加玻璃快照tree `3c8d4dfbb0b0c40b8e4445c42b1029a343025b1a`。玻璃继承文件不属于本片新增成果。

首阶段关闭作者合同、CPU数值与生产BSDF函数级GPU检查；恢复阶段的完整Job平面子集、
NEE/MIS、实际实例切线／镜像变换、光栅像素与共同平面Cycles对照结果见下文Phase 2。
球面完整画质矩阵和Native/Web实窗仍待验收。
没有根据数学测试宣称材质产品入口已全部验收，也没有把一次GPU执行时间当作性能测量。
机器结果见[summary.json](summary.json)，实现边界见[渲染合同](../../../../render/docs/anisotropic-metal.md)。

## 作者与平台

- 领域材质扩展：12项通过，严格范围、未知/重复键、默认省略和关闭后旋转保留。
- Scene reducer：21项通过；真实Project：12项通过，包含权限/身份、取消、no-op、冲突、一次事务、
  Undo/Redo、七用途纹理身份保留、保存和只读重开。
- 挂载Inspector：12项通过，包含100次更新与取消/确认，以及GUI与无窗口完整DTO命令一致。
  初次检测到模板将π经f32放大后夹取越界；仅材质表单挂载处恢复f64精确边界，原断言保留。
- `asset_preview --features pathtrace` 的 `wasm32-unknown-unknown` 编译通过。
  这不代表实际浏览器运行通过。

## CPU数学与准备

独立NDF积分与生产VNDF生成器分开，最终9项数学测试通过。
5组材质各60个方向的 E/B 与白炉保持固定0.003绝对误差门；最坏 E/B 为
0.002186667 / 0.002859033。低粗糙度833方向额外扫描及最坏点加密复核记录在
[数值参考](../../../../render/docs/anisotropic-metal-reference.md)。

旧各向同性MS补偿有收敛反例：白炉0.5750931895至1.0682686903，未放行该候选。
生产改为每唯一粗糙度/强度的129×33方向表，并保存零强度旧表极限。
准备测试覆盖两ABI零强度数据逐字节稳定、表复用、16组上限、内存估算与取消。
各向异性筛选4项、完整材质映射17项、输入布局5项、导入17项及旧BSDF harness解析1项均通过。
各向异性筛选与材质映射筛选重叠1项，不相加冒充唯一测试数量。
542个Markdown文档检查、32个变更Rust文件格式检查与`git diff --check`通过。

## 生产WGSL GPU

在Apple M4、Metal运行显式数值入口：

```text
gpu::anisotropy_production_wgsl_furnace_pdf_reciprocity_and_abis
```

一次测试通过，36组条件、每组65536样本、两种ABI。
条件含粗糙度0.1/0.35/1、强度1/0.75、三个出射cosine、旋转/镜像手性与另一套合法混合PMF。

| 检查 | 实测 | 固定门 |
| --- | --- | --- |
| 白炉 | 0.99311399–1.00654352 | 距1小于0.025 |
| sample/eval PDF | 最大相对差0 | 小于0.00002 |
| 互易性 | 最大相对差3.522918e-7 | 小于0.0001 |
| 非有限/非法样本 | 0 | 0 |
| 旋转、镜像手性和方向D点值 | 全部通过 | 与独立f64点值比较 |
| Compact4 / Extended8 | 原始输出逐字节一致 | 完全一致 |

测试执行46.80秒、进程总耗时47.063秒，包含CPU建表、冷编译与回读，**不是帧性能指标**。
Probe调用真实生产prepare/eval/sample函数，但Surface由测试直接提供，能量表也由测试缓冲上传；
因此不覆盖完整Job或实际实例的参数/切线传递。

本机完整生成物在 `/Volumes/App/codex/Cell-raytrace-qa/rt6/anisotropic-metal-01`。
`gpu-probe-01` 保留两份实际shader、输入、方向表、原始f32输出和结果汇总；
`render-logs/gpu-probe-01-command.json` 保留准确命令/退出码/耗时。
其它CPU、Project、Inspector、编译与修复前失败日志均留在同一任务目录，没有覆盖旧结果。

## 后续验收

固定对照配方（`../../../../render/tests/fixtures/anisotropic-metal-v1/comparison-plan.json`）
规定共同网格、显式切线、相机、线性灯光、材质矩阵与seed。
下一阶段应先验证正式Job、两ABI及零强度旧结果，再完成光栅方向变化、Native实际输入、
保存重开与Cycles对照。Cycles相关Smith、轴裁剪和能量补偿与本模型不同，须记录实际closure，
不能仅以同名参数或相似高光声称逐像素等价。

## Phase 2：实际 Job 与光栅像素

恢复阶段继续在同一 `codex/anisotropic-metal` 工作树执行，保留首阶段证据。
实际面积光与实例合同由 pathtrace_anisotropy_jobs.rs（`../../../../render/tests/pathtrace_anisotropy_jobs.rs`）
执行，光栅由 [raster_anisotropy.rs](../../../../render/tests/support/raster_anisotropy.rs) 执行。
机器结果见 [phase2-jobs-raster-summary.json](phase2-jobs-raster-summary.json)。

Apple M4 / Metal：完整Job显式GPU测试 **1 passed**，包含两ABI的108次面积光Job及6次白炉Job。
每Job为16×16、256SPP；固定种子11/37/101；每像素完成目标SPP，非有限／非法样本为0，
两ABI每份面积光原始RGBA浮点输出逐字节相等。完整Job实际经过prepare、三角形与实例缓冲、
交点插值、Surface、生产eval/sample、NEE/MIS与RenderJob完成路径。

实际帧覆盖0°/45°/90°、作者Y切线、负tangent.w、X镜像、非均匀缩放与缺切线局部X后备。
显式矩形灯与发光矩形几何分开测试，45°增加depth1与depth2，分别覆盖直接采样与后续命中/MIS。
SS目标来自独立f64面积积分；MS只共享已单独合格的方向表系数，不调用生产shader或生成器采样。
96与192阶目标差小于0.00001，实际最大均值绝对误差 **0.000815586**、最大SEM **0.000807736**。
原门为绝对误差0.003+6SEM、SEM<0.003；白炉6个种子的均值为 **0.9985016503–1.0004096995**，
原白炉门为距离1小于0.025。57.65秒测试时间含准备／冷编译／提交／回读，属于验收耗时。

光栅实际GPU测试 **1 passed**，8次64×64 RGBA8UnormSrgb绘制。
粗糙度0.35／强度0.75的0°/45°/90°直接光，线性中心读数分别为
0.027320892／0.017641954／0.007499032，对应独立f64相关Smith目标
0.027712846／0.017358073／0.007321311，均通过既定0.007绝对门。
作者Y切线与90°旋转全图误差不超过1个8bit级别；IBL使用计划内粗糙度0.7、强度0.75，
0°/90°有1352像素至少改变3级，最大差6级；关闭后闲置旋转全图原始字节相同。
这验证光栅近似有实际方向传递，不验证物理路径积分或与光追等价。

![实际光栅测试 viewport 原值，放大采用最近邻](raster-pixel-grid.png)

实际回归发现顶点shader新读取材质强度，但MaterialUniform绑定仅允许片元阶段访问，
导致正式pipeline Validation失败和全零回读。修复为binding0的VERTEX_FRAGMENT，
432字节材质stride保持原值，回归在断言前保留raw与validation错误。
随后修正测试灯的局部-Z方向；低粗糙度IBL仅产生2级8bit差，改用原计划0.7粗糙度，
保留原大于600像素／至少3级的门。所有失败日志与raw保持在phase2目录，没有覆盖。

修复后的 `render --features pathtrace` wasm32编译通过；实际浏览器仍未运行。
本阶段的平面测试不关闭球面完整画质矩阵、Native实窗或三材质组合验收。
Cycles脚本已固定同网格／切向量／轴映射，实际执行与结果见下一节。

## Phase 2：共同平面 Cycles 参考

实际使用官方 Blender 5.2.0 LTS，build hash `fbe6228777e7`，CPU两线程，16×16，
1024SPP，种子11/37/101，8层反弹；降噪、自适应采样和辐亮度裁剪均关闭。
原始32bit EXR与重载的raw均处于 `Linear Rec.709`，实际加载颜色空间逐文件记录。
54次渲染分为8个实例／切线条件×GGX与Multi-GGX×3种子，另非均匀实例的两种白炉×3种子。
所有54份raw的SHA-256、有限／非负／alpha1、重算均值、18份blend与EXR存在性已复核。
原始输出在本机 `phase2/cycles-02`，机器比较与完整文件摘要见
[cycles-comparison.json](cycles-comparison.json)。固定执行／复核／作图源码在
对照fixture（`../../../../render/tests/fixtures/anisotropic-metal-v1/render_cycles.py`）、
数值复核（`../../../../render/tests/fixtures/anisotropic-metal-v1/analyze_cycles.py`）及
作图脚本（`../../../../render/tests/fixtures/anisotropic-metal-v1/plot_comparison.py`）。

首次54渲染发现未连接的Tangent输入default未导出有效切线，Cycles走了各向同性路径，
0°/90°近乎相同。该轮 `phase2/cycles-01` 保留为失败证据；使用显式CombineXYZ连接Tangent后，
在全新cycles-02重跑，方向、Y切线与镜像校准通过，没有用那一轮作为有效参考。
Glossy输入为 `sqrt(1−0.9s)−1`，共同材质s=0.75时约−0.4299123，
得到与Cell相同的双轴约0.2148792／0.0698357。参数同义性与closure区别见
[数学参考](../../../../render/docs/anisotropic-metal-reference.md)。

正对平面 `wo=N` 时，相关与非相关Smith的单次散射相同；该特定子集可以用独立SS面积积分
核对Cycles GGX。96→192阶积分差小于0.00001，8组实际均值相对独立SS的最大绝对差为
**0.000186711**。Cycles单次散射白炉均值 **0.965885320**，独立NDF积分为 **0.965907124**。
这些结果不外推到斜视的相关／非相关Smith差异。

Cycles Multi-GGX白炉均值 **0.983844800**，相对单位能量少约 **1.61552%**；
Cell方向可分离MS的6份白炉均值为0.9985016503–1.0004096995。
核对固定版本的 `microfacet_ggx_preserve_energy`，Cycles用面积等效粗糙度查询各向同性E/Eavg
并乘 `energy_scale`，没有对应Cell逐方位方向表。因此绝对均值差是补偿模型诊断，
未宣称Cell与Cycles MS逐像素等价，也未把Cycles SS强行当作Cell完整MS的真值。

![同双轴共同平面的线性均值与白炉；补偿模型不同](cell-cycles-plane-comparison.png)

本阶段完成共同平面的方向、完整Job与光栅像素子集。原计划球面／斜视／高粗糙度轴裁剪
画质矩阵、Native实际控件、浏览器实际运行和三材质组合仍为单独验收边界。
