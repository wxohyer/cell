# 厚玻璃与粗糙玻璃的有限渲染能力

## 作者参数与使用方式

实体玻璃使用正式 Material 的 `PbrTransmissionProfile::Solid`，对应作者字符串 `solid`。
几何提供真实进出界面；基础 PBR roughness 决定玻璃表面粗糙度，原有 IOR 决定折射率。
体积透过色与衰减距离定义均匀 Beer 吸收，不添加独立的人为厚度或玻璃颜色副本。

| 参数 | 作者可保存范围 | 当前活动 Solid 渲染范围 |
| --- | --- | --- |
| transmission factor | 有限 [0,1] | 1；0 关闭并保留其余作者参数 |
| roughness | 有限 [0,1] | [0,1]；极低值采用镜面事件，连续分支使用 `alpha=roughness²` |
| IOR | 0 或有限值 ≥1 | [1,4]，非1值不能在 f32 窄化后变成1 |
| volume attenuation RGB | 有限 [0,1] | 每通道 [1/65536,1]，白色无吸收 |
| attenuation distance | 有限且严格大于0 | [1e-6,1e6]，与准备后场景世界单位一致 |
| base RGBA / vertex RGBA | 作者沿原有范围保存 | 白色 [1,1,1,1]；吸收色通过 volume 指定 |
| metallic / emissive | 作者沿原有范围保存 | metallic=0、emissive=0 |
| alpha / double sided | 原有完整作者字段 | Opaque、double sided=true |
| specular / clearcoat | 原有完整作者字段 | specular weight=1、specular RGB白色；clearcoat精确中性 |
| texture maps / normal scale | 原有完整作者字段 | 不含贴图，normal scale=1 |

界面模型选择、吸收色和距离沿现有 Draft、一次 Apply、Project Command、历史和保存
入口。切换 profile 不自动修改其他材质参数。factor=0 的 Solid/volume 不改变反射基底
能力要求；作者值继续保存。实际 IOR/specular 变化及活动清漆仍单独要求相应能力。
作者存储合同见[透射与体积作者合同](../../editor/scene/docs/material-transmission-authoring.md)。

渲染不满足范围时返回具体 Unsupported，保留原参数和来源。静态 Raster 提供[实时折射预览](raster-transmission.md)，包含冻结不透明颜色、
粗糙 mip 与逐对象背面厚度近似；正式 Recipe 软件光追按封闭边界追踪完整路径。关闭 pathtrace feature 不妨碍保存
作者字段。glTF KHR transmission/volume 仍保留当前 required拒绝／optional损失报告策略，
不将未表示的 thickness/texture 语义无声映射为 Cell Solid。

## 表面与介质模型

连续玻璃使用各向同性单次散射 GGX、height-correlated Smith、介质 Fresnel 与折射
方向 Jacobian。反射和透射的连续评价、提案、离散随机分支及实际采样 PDF 必须配对。
镜面、匹配IOR和全反射分别走对应事件；null事件不重采样。这里没有接入完整
Cycles Principled closure、GGX 多次散射玻璃或各向异性玻璃。

成功的透射事件才修改介质栈，反射和全反射保留当前介质。相对 IOR 来自当前介质与
目标介质。吸收使用当前最内层介质的系数及实际光程，嵌套实体替换当前介质，不把各层
系数叠加。进入／退出统一依据局部几何平面的补偿精度分母符号，不使用已经 faceforward
的着色法线符号；零距离边界过滤与介质变更使用同一判定。

介质 owner 是同一冻结 PreparedScene 内的实例索引，不是作者持久ID，不能跨Job/epoch
复用。重准备建立新的资格与栈；实例 refit、材质patch要求重新准备合格场景。当前不含
历史帧光照复用或 ReSTIR，因此此能力不证明将来的历史引用退役规则已经实现。

exclusive refit和共享candidate的共用验证在任何安装前拒绝闭介质场景的变换变化；
精确packed no-op继续允许。这个限制覆盖整个含Solid/SSS场景，包括仅移动其中普通物体，
避免场景尺度变化绕过原吸收偏移与闭壳资格。拒绝保留原TLAS、实例、光源、bounds和digest，
不产生半安装候选。实际回归见[审查修复记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-audit-fixes-2026-10-18.md)。

普通 visibility 阴影射线仍将玻璃视作遮挡物；没有直线透明阴影替代折射，没有 MNEE、
光子映射或其他专用焦散算法。路径续射可抵达折射／内部反射后的发光端点，但有限深度
和采样数会截断路径并影响噪声，不能据一组场景声称全部焦散收敛。

## 几何与相机资格

CPU 使用实际 packed triangles、实例变换及冻结来源资格，进行以下检查：

- 精确位置焊接、每条边两个反向面、单个连通壳及顶点单环 link。
- 正的有向体积；退化、未闭合、向内或非流形壳拒绝。
- 有界的自身／跨壳三角形接触检查，包含共面处理。自身仅允许拓扑共享边／顶点接触；
  不同实体触碰或交叠拒绝。
- 一般 solid-angle winding 包含判断；实体可为凹体，多个实体须分离或严格嵌套。
- 当前每个活动实例只包含一个连通边界；分离的多个壳使用不同实例。
- 实际 source ordinal 唯一、canonical origin及完整 packed transform 字节匹配。
- 活动玻璃顶点 RGBA 必须白色，失败不修改原模型颜色。

最多8个实体、每壳16384面、256M受预算工作步；取消在有界检查中执行。资格的逻辑
Vec容量工作集限制64 MiB，排除分配器记账与栈，不是整个进程内存上界。包围盒重叠本身
不表示实体相交，也不是免做边界与包含检查的依据。

相机必须位于每个实体包围盒外，near plane不能穿过可见实体包围盒。此约束比单纯
“相机位于介质外”更保守；例如从杯口进入杯的包围盒但仍在空气中，仍会被拒绝。
当前不提供相机初始内部介质选择。

这些是有限 f64 和尺度容差下的数值资格，不是精确几何谓词或所有位置的无自交认证。
近共面、触碰、极薄、大坐标或计算不确定几何可以保守拒绝；共享拓扑接触的残差处理
不能当成严格数学嵌入证明。通过资格的 CPU 测试不代表 GPU 的所有射线偏移、边／顶点
命中和后端都已获得全域证明。

## 有限边界接触处理

活动玻璃场景使用补偿精度的齐次剪切交点，包围盒仅作保守遍历，不膨胀三角面。
准备阶段在旧 triangle stride 内派生同实例共面组及三条边的邻面编号；作者几何和
来源三角编号保留，普通无玻璃场景不写这些标记。共面组采用有限 f64 严格零比较，
不宣称精确谓词认证。

玻璃续射从已命中面的仿射重建点开始，排除刚离开的同实例共面组，保留相邻面的
零距离事件。只有同一边界来源、且与当前介质 owner side 相容的零距离跨越才处理；
正距离 owner mismatch 仍报告故障。单条精确共享边上的相反跨越视作零厚度擦边接触。
这些规则修复固定样本中的棱边漏交和同平面自交；不授予所有顶点、多面角排序、
极端变换或全部浮点输入的数学保证。每次事件仍消耗反弹深度，循环有界。

## 吸收与射线偏移的数值限制

吸收系数在 f64 派生 `sigma=-ln(color)/distance`，GPU表示必须是有限 normal-or-zero。
零色和过极端合法作者值因当前渲染范围不满足而拒绝。NEE 与非玻璃续射的单次射线偏移吸收预算要求
`max(sigma) * epsilon_max <= 0.001`。

偏移 floor 使用 tracer相同的准备后相对坐标 f32 bounds最大extent：
`max(extent*1e-6,1e-20)`；位置项为 `max(abs(position))*2e-6`。资格结合实际 packed
几何包围盒与来源相对边界，向上取一ULP的坐标上界，拒绝高消光系数放大偏移造成
明显遗漏吸收的场景。它是有限的单次偏移限制，不是累计路径能量误差界；也不证明所有
浮点命中恢复误差都被包围盒严格覆盖。真实几何缩放与吸收距离必须同时使用一致世界
尺度，不能仅调距离或曝光掩盖参照差异。

## 设置、验证与 Cycles 参照

Solid 场景要求 Beauty、完整 D/G 深度，无 catcher、grounded background；当前不与
活动 Thin/Coat 同场景组合。RR 可按当前 eta补偿路径运行。首轮对照关闭降噪和曝光补偿；
外部降噪发布未取得实体玻璃来源资格，应明确拒绝。完整采样结果和诊断沿实际Job发布
与同epoch验证链执行，不能只验证helper就宣称正式应用可用。

Cycles 是主要画质参照。对照应保存同一几何、法线、材质参数、世界尺度、相机、环境和
灯光，并记录 Cycles具体玻璃 closure/distribution、SPP、深度、RR、色彩空间、曝光和
降噪配置。在线性图中比较吸收／亮度和噪声，显示图使用相同变换。参数相同不保证
模型相同，有限图像误差或一组双ABI点值不能当成完整 Cycles等价。

必要证据分别包括作者保存重开、数学参考、实际GPU两ABI、白炉／吸收／嵌套与凹体
Job、旧模型回归、同场景Cycles图、正式CLI和实际窗口。执行状态由
[本轮实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-progress-2026-10-05.md)
及当次原件给出；本能力说明不自行授予完整性能、WebGPU或全部RT阶段完成。
