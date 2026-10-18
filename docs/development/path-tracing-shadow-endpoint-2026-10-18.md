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
| E2 | 显式采样端点、有限阴影重连接、精确primitive排除及共享运输入口 | 待实现 |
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
