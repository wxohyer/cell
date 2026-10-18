# 宽角发光面的阴影端点修复

基线 `538650fa`，分支 `codex/pathtrace-audit-fixes`。接续
[尺度修复中发现的宽角候选](path-tracing-scale-fix-2026-10-18.md#g2-发光采样与pdf)。
本轮修复有限光源的可见性连接，保留原BRDF、光强、PDF/MIS、采样地址与作者格式。
所有本机日志、GPU图像、QA项目及应用位于
`/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18`，使用锁定工具链与依赖。

## 阶段与验收

| 阶段 | 边界 | 状态 |
| --- | --- | --- |
| E1 | 独立积分与有效修前场景，保存无遮挡/近端真实挡板/后端挡板 | 已复现，两ABI一致 |
| E2 | 显式采样端点、有限阴影重连接、精确primitive排除及共享运输入口 | 实现及独立6项通过 |
| E3 | 数值与历史门、其他光源/运输、Native及独立测试、最终归档 | 待验收 |

独立测试由GPT-6.1 Sol轻度代理执行，发现问题转生产/测试负责人处理；主代理负责整合、
原件复核与提交。默认ignored不算GPU通过，实际执行和编译分别报告。

## E1 实际失败基线

纯Lambert接收面、黑环境、半宽2/高度1的平面发光正方形，32²/64SPP/seed137。
独立f64面积积分收敛因子`.8310289904190817`，RGB目标约
`[.3324116011,.4986174141,.6648232022]`。两个ABI的无遮挡depth1实际红通道
`.3042226049`（约低8.48%），depth2`.3066456981`，均未通过原2%窗口。
CPU积分通过；实际GPU回归按预期失败，修后必须复用相同有效fixture与阈值。

双面非发光独立挡板置于光源前1e-5世界距离，两ABI、两个深度精确RGB0；移到光源后
得到与无遮挡相同的结果。该正例用于防止修复端点时忽略真实遮挡。首轮探索的背面剔除
及同instance发光面图像前提无效，原日志留在本机，不据其失败判断生产错误。
[E1有效日志与截图](evidence/pathtrace-shadow-endpoint-2026-10-18/e1/archive-manifest.json)。

## 实现合同

有限LightSample保存实际采样点和精确light身份；内部Ray的阴影元数据默认NONE，
local_ray保留。偏移后的阴影起点重指该采样点并重算有限range，不能用固定distance-2epsilon
近似。只排除所选mesh的packed instance+triangle或所选rectangle light；同实例其它面、
其它灯和普通挡板仍参与遮挡。环境/方向光维持原无限路径。

可见性之外的BRDF/phase、radiance、PDF/MIS和原物理距离吸收继续使用原direct数据。
Thin/Coat/Controlled R1/Solid/catcher及SSS连接共用同一合同；SSS经过边界后有限连接仍指向
同一个采样点。内部shader记录改变不修改CPU/GPU storage或作者schema。

## E2 独立测试与回修

实际LightSample保存endpoint/light index，finite shadow重新连接完整段，严格排除所采样
primitive。Ray默认NONE，local_ray保留；interval排除在Solid零距离恢复之前，两个rectangle
遍历入口均接入。SSS有限每次重建边界后重连，原方向/PDF/MIS与Solid物理距离吸收不改。
内部结构不是storage ABI，CPU布局/schema没有变化。

首版Naga通过但实际Metal因packed_float3到uint3的向量bitcast失败；测试代理转生产负责人，
修为逐标量finite检查后复验。随后Point/Spot近端quad漏光被新连接显著放大，不能凭MT源码
未改归为旧问题。受控回放完整备份5个shader、finally逐哈希恢复：旧538650fa meanR约
.0000582842/29非零像素，首版新连接.0257422/541非零像素，约放大442倍。
回放脚本0仅代表恢复成功，产品门分别exit0/101，失败原件保留。

已修复该放大：仅有限shadow在MT重心接近边界的2^-20模糊带切换现有q求交，异常尺度
finite也进入q wrapper；该带仅选算法，不扩面。allow_zero=true禁用未资格adjacency规则，
遍历仍只收t>0和strict maximum；primary/continuation/infinite保持原算法。真实q探针已替换
早期stub，验证边内/shared命中、边外miss、exclusive maximum与负t miss、零t非positive blocker。

独立GPT-6.1 Sol轻度最终`qa-e2-q-full`为3CPU+3实际GPU全部通过，两ABI、原2%门不改。
原Point/Spot quad正式黑门恢复，两ABI精确RGB0，旧小漏和首版新放大均消除；single triangle
只留显式诊断选项。无遮挡宽角depth1 meanR=.3313286563、depth2=.3326113484，对独立目标
.3324116011通过。单面正反、双面反向mesh、rectangle、point/spot前后遮挡、无限光远遮挡
及同instance gap1e-5/1e-6精确端点探针均过。

Direction radiance的Lambert oracle为BASE/pi；environment远square z10/halfwidth20有有限
角覆盖，独立剩余目标BASE*(1-.83102899)，不能要求无限plane的精确黑。修正这些测试前提
未放宽阈值。SSS旧无scene记录的bounded probe适配新内部签名，保留原Beer门；不冒充真实
sampled finite metadata，正式tagged SSS在E3另验。

[E2原始日志、回放与独立报告](evidence/pathtrace-shadow-endpoint-2026-10-18/e2/archive-manifest.json)。
