# RT3e BSDF 合同与 DropMesh 首轮对照

2026-10-06，基线 `3ae90913`，macOS Apple M4／Metal。此段只改变正式渲染运行表示与
算法档案；不增加作者材质字段。RT3 的选光、采样档案、输出及 RT4–RT9 继续。

## BSDF 与预算

普通 `f`、连续混合立体角 PDF、离散镜面事件分开。Single GGX/VNDF、可分离互易 MS、
能量耦合 diffuse 共用一份出射方向状态和 PMF；NEE／续射都只乘一次 cosine。
镜面 `roughness²<.001` 用 `F/PMF`，之后三类发光命中 MIS=1。
中性 receiver 保持直接白 Lambert，未替换其语义。

有色 MS 是 hemispherical Fresnel 几何级数近似；diffuse 使用镜面剩余方向能量归一化。
129² log-alpha/log-cosine 表按实际线性 cosine 插值计算平均值。16,641 vec4、266,256 字节
进入现有 texel、CPU、GPU binding 和上传预算；没有提高上限。初版33²均匀roughness表在
独立积分的狭窄掠射区域出现约2.65%单位能量差，已改为当前布局。

[独立 NDF quadrature](independent-quadrature-129.json) 覆盖156对roughness／cosine，
对白非金属，旧公式的一例积分为1.885；当前模型约1。
512×2048网格观测最大单位项差.001022、Schlick项差.000894；这些不是严格误差上界。
最难roughness=.078125、cosine=.0002，quad加密后单位项差
[1024×4096](independent-convergence-worst.json)为-.000499，
[2048×8192](independent-convergence-worst-2048.json)为-.000238，参考本身尚在收敛。
不以表内恒等式或自身高SPP图证明物理真值。

## 实际验证

- 生产 WGSL 白炉194组，每组8 seed、4096 samples/seed、两种proposal；含白色非金属／金属、
  混色、近delta阈值、表间隙、cosine≤1e-6、黑色／极暗色、lobe禁用与互易。
  白炉法线等于几何法线；均值与proposal对照不触发反弹上限。
- 实际Metal Job新增镜面命中环境／矩形灯／发光mesh，以及粗糙白炉带3×2 HDR、可选2×2纹理，
  验证真实非零LUT offset；两种布局的相同输入像素保持到1e-5。
- 原有纹理／coverage、guide、receiver、取消、epoch、readback与实际controller回放分别保留。
- 首次shader用了保留字` smooth `而失败；数值harness首次遗漏wgpu30映射Result解包；
  新offset fixture首次误用不存在的Default实现。均已修正，原始日志保留。
- Native／feature-off／wasm编译是独立记录，wasm编译不表示Cell浏览器运行。

## DropMesh 实际对照

通过用户已打开的Chrome页面操作并下载实际PNG。共用GLB来自当前Material Shader Ball导出；
保留全部原始几何与材质，仅在单独QA文件加命名相机和三个标准glTF发光矩形。
[配方记录](common-fixture.json)与[生成程序](../../../../arena/raytrace/scripts/dropmesh-comparison-fixture.py)
说明来源摘要、camera node7、45°、aspect1、position[0,1.35,6.5]。
两边67,838tri、512²、实际260SPP、max depth5、gain1，额外解析灯和展示构件关闭。
Cell用全黑1×1 HDR；DropMesh保持解析灯模式的环境关闭状态，三个额外灯均隐藏。
自动文件导入因Chrome文件URL权限受阻，用户实际拖入共用文件后完成测试。

| 输出 | DropMesh | Cell |
| --- | --- | --- |
| 原始260SPP | ![DropMesh raw](dropmesh-common-260-raw-aces.png) | ![Cell raw](cell-common-260-raw.png) |
| 降噪260SPP | ![DropMesh filtered](dropmesh-common-260-denoised-aces.png) | ![Cell filtered](cell-common-260-denoised.png) |

这是原始导出，未移位、重采样、改颜色或修图。
DropMesh选择ACES Filmic、OIDN WGSL Clean Aux Large；Cell为当前Narkowicz fitted ACES、
官方OIDN2.5.1 CPU High、aux预滤关闭。因此不是同一显示曲线／降噪模式。

[观测统计](comparison-observations.json)：raw alpha面积53003.353／53003.263，
质心DropMesh(256.003,272.664)、Cell(255.499,273.169)，mask IoU .99007。
尺寸、构图与部件接近，但约半像素偏移尚未归因。Cell raw/filtered alpha完全相同；
DropMesh有300像素变化，当前保存PNG中最大5/255。
Cell明显更亮，差异已经在raw存在；不能把PNG亮度比当作辐射能量比、BSDF偏差或画质评分。
两边降噪均平滑颗粒并保留主要孔洞／侧缝／底座，此尺寸不能证明细纹理或运动闪烁已改善。

DropMesh字段按10SPP取整，输入256实际为260；更改显示后出现过“已完成／0 Samples”冲突，
通过新任务从零采样确认260/260。暂停后续采样／开启降噪的显示计时包含空闲，不能当GPU时间。
一次fresh raw的UI读数6.1s，Cell不同运行总wall约15.4–23.7s，统计口径与外部GPU负载未隔离，
不据此冻结性能倍率或同耗时画质结论。需在RT4继续分段、重复测量。

![实际页面完成证据](dropmesh-common-260-aces.jpg)

## 电动车案例与限制

用户载入的电动车原图导出176,397,220字节，超过现有64MiB输入限制；保留的512px导出
7,051,968字节，实际转换又因完整mip／用途变体超过6Mi texels而退出1，没有PNG。
源材质包含非中性clearcoat与transmission；尚未走到对应正式材质验收，未删除这些参数来出图。
其源码输入／大GLB与数值NPY保留在本机QA目录，不复制进仓库。

原始CPU／GPU／转换／回放日志、hash与命令保存在本目录检查记录。
本轮只证明上述Mac Metal及外部DropMesh页面实际运行，不能替代Cell Web、Windows／Linux、
正式Scene编辑和项目保存重开。旧Renderer／Prepared档案仍须明确拒绝。
