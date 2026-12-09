# 各向异性金属

本模块复用正式 `StaticSceneRenderer` 与软件路径追踪入口，作者参数来自
[PbrAnisotropy](../../editor/scene/docs/material-anisotropy-authoring.md)。作者可保存完整范围；
活动渲染首片要求 `metallic=1`、Opaque、`roughness∈[0.1,1]`、无贴图、无清漆与透射。
同一材质的活动 Aniso、Sheen、SSS 互斥；活动 Aniso 也不能与清漆或透射组合。
统一作者 schema、共享字段判据、不同物体的 surface／closed 组合档案与当前集成验证状态见
[材质组合合同](material-composition.md)。活动强度和非零旋转还须可表示为normal f32，避免GPU把非零subnormal静默冲为零。
不满足时返回明确 Unsupported，保留作者数据。编译、数值参考、GPU与真实编辑器验收分开记录。

## 参数与坐标

强度 `s∈[0,1]`，旋转 `θ∈[-π,π]` 弧度。采用 `a=r²`、
`aspect=sqrt(1−0.9s)`、`ax=a/aspect`、`ay=a*aspect`。
此映射有正有限双轴；与当前 glTF anisotropy 扩展的映射不同，尚未导入该扩展。
同粗糙度下 s=0 与现有各向同性模型相同。关闭时保留作者旋转，GPU 将闲置lane设为原零值。

优先使用网格作者 tangent。切向量经实例线性变换后对着色法线重投影并归一化；
bitangent 的手性同时包含 tangent.w 和实例负行列式。θ在该带手性坐标中旋转，因而镜像实例
随对象旋转刷纹。没有作者 tangent 时使用对象局部 +X；其投影退化时使用确定性的世界轴后备。
后备在法线与局部 +X 重合处可能有接缝，精确方向应提供作者 tangent。首片不推导 UV 切线贴图。

## 光追

单次散射使用椭圆 GGX `D` 和与原不透明材质一致的 uncorrelated Smith `G1(wo)G1(wi)`。
采样采用 Heitz 的双轴 VNDF，反射 PDF 为 `D(h)G1(wo)/(4N·wo)`。
低于表面/几何法线的结果保留为空事件，不重采样或把PDF重新归一化。
强度0走旧公式与旧能量表；正强度的各向异性坐标同时用于评价与采样。

直接复用旧各向同性能量损失会出现显著白炉误差，独立NDF积分已复现最暗0.57509、
最亮1.06827。因此活动材质生成匹配双轴的 E/B 表，MS仍为现有互易的separable补偿，
不宣称等价于微表面随机游走或Cycles的Multi GGX。
每份表为129个cosine节点×33个方位节点，储存 `(E,B,Eavg,Bavg)`；
方位使用GGX双轴的四象限对称，cosine节点采用与旧表一致的对数分布和真实cosine线性插值。
表生成、独立误差门和Cycles对照计划见[数值参考](anisotropic-metal-reference.md)。

每个prepare内按完整 f32 `(roughness,strength)` 位键复用表，旋转与颜色不改变表。
最多16个不同键，超过在生成前拒绝。表在现有texels缓冲、固定BSDF表之前；
两种ABI共用同一CPU数组及同一绝对偏移，无新GPU绑定。
每组4257×16=68112字节；预估同时计入一份512KiB有界生成暂存、16个缓存节点和表驻留。
每个方向节点可取消，生成失败不发布部分PreparedScene。

Material仍32条vec4/512字节：`emission.w`为强度，`flags.w`为旋转f32位值，
`coat_factors.w`在正强度时为表偏移。其余旧lane保持原义；零强度所有新增lane为原零值。
单一活动 Aniso 输入使用 `ANISOTROPY_PREPARED_INPUT_PROFILE`；不同物体组合使用
[组合档案](material-composition.md#不同物体与场景档案)。中性材料沿用原profile。
shader源码摘要继续参与正式管线缓存key。

活动Aniso的能量表在prepare时固定；Core的MR局部patch明确要求fresh prepare，
包括相同因子请求。整个patch批次先验证再入队，混入非法Aniso更新不会留下部分普通材质更新。
混合场景中非Aniso材质的合法局部更新仍可使用原路径；不为动态更新改写作者参数。
实际回归见[审查修复记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-audit-fixes-2026-10-18.md)。

## 光栅

MaterialUniform仍432字节；`coat_tint.w`为强度、`params.y`为旋转。
直接光使用同一双轴D与现有光栅的height-correlated可见性，维持光栅旧各向同性极限；
这和光追原有uncorrelated模型有差别，不声称两后端逐像素一致。

IBL以五个带mip的反射方向采样近似椭圆高光，窄轴控制mip、轴差控制宽轴方向的采样距离，
权重和为1。强度趋零时方向差趋零且mip回到原值，精确0走旧单次采样。
现有split-sum颜色能量拟合继续采用面积等效粗糙度。这不是各向异性预过滤环境或多次反弹，
有方向性过滤近似误差；正式view graph、灯光、阴影与材质更新/资源缓存路径保持统一入口。

## 此前独立工作树验证与边界

以下记录来自 `codex/anisotropic-metal` 独立工作树，不能直接作为当前三材质集成结果。
当前集成的 CPU／着色器检查与尚未完成的 GPU、Native/Web 项目统一记录在
[材质组合合同](material-composition.md#当前集成验证状态)。

独立工作树的 CPU合同覆盖严格作者往返、ProjectCommand/Draft、保存重开、零强度双ABI准备字节稳定、
表复用/预算/取消、独立NDF与VNDF采样质量以及真实生产shader的Naga解析。
生产BSDF函数级GPU数值已通过36组条件；两ABI数值输出一致，含旋转/手性、PDF与互易性检查。
结果见[阶段证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/anisotropic-metal-2026-10-11/README.md)。
完整Job的平面面积光、实际切线/负变换传递、NEE/MIS和光栅直接光／IBL像素已通过Phase 2。
首次光栅实际回归发现顶点读取材质而binding仅对片元可见，现binding0允许两阶段访问。
同双轴共同平面Cycles参考已实际完成54份CPU渲染，GGX SS对独立目标最大绝对差0.000186711；
Multi-GGX与Cell方向MS的差异单列诊断。球面完整画质矩阵和实际Native控件仍待完成，
浏览器目前只有编译证据。
独立验收的平面样本与函数级数值不能代替这些完整产品检查。
