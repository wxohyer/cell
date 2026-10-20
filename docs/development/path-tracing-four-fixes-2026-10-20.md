# 光追四项审查缺陷修复

基线为最新 main `30d04af02f848d815be9b1083d3bc7e2f56e6d97`，工作分支
`codex/pathtrace-four-fixes-20261020`。本轮只处理本次审查的四项缺陷；此前
[第一项计划收尾](path-tracing-shadow-endpoint-2026-10-18.md)的版本证据保留，
后续 GUI 出图/OIDN、资产扩展、通用视口、批量和 Bake 不纳入本轮。

## 阶段与退出条件

| 阶段 | 范围 | 验收边界 | 状态 |
| --- | --- | --- | --- |
| S1 | 高级材质取消后的发布回执退役 | 真实 publication 已编码时取消/reset+cancel，正常完成与放弃均能清理且不发布；后续预览可继续；静态作业身份保护保留 | 实现、独立 GPU 与 Native 取消/重开通过 |
| S2 | HDR 正辐射区域丢失采样支持 | 实际随机网格、CDF 与 PDF 一致；HDR 暗半球、黑环境与既有物理门；双 ABI 实际作业 | 修前四个真实 Job 全黑已复现，待实现 |
| S3 | 偏斜面积灯求交退化 | 合法平行四边形反射/无限阴影/有限阴影一致，保留真实遮挡及边界语义 | 双 ABI 反射漏交与 Directional 漏挡已复现，待实现 |
| S4 | 窄聚光灯柔边误变硬边 | 可表示的非零过渡保持衰减，CPU 功率估计同步；中间/内外锥/普通角度实际 GPU 门 | 双 ABI 真实 Spot/Point 比值错误已复现，待实现 |

每阶段先保存有效修前失败，再实现、独立测试、运行查看结果、同步文档并提交。
独立测试使用 GPT-6.1 Sol 轻度，失败转对应实现负责人；主代理复核证据并整合。
CPU 数学复算、编译、实际 GPU 作业和 GUI 验收分别报告，默认忽略项不计为运行通过。

## 基线与生成物

全部可控日志、截图、渲染、QA 项目、应用包和临时文件位于
`/Volumes/App/codex/Cell-pathtrace-four-fixes-2026-10-20`（下文记为 Q）。
专用构建缓存沿用 `/Volumes/App/codex/cell/build-cache`，固定 Rust 1.99.0，
Cargo 使用 `--locked --offline`，不升级依赖。Q 中每次执行使用独立 label，
保留命令、源码 HEAD、退出码、时长和日志 SHA，失败原件不覆盖。

审查时确认 main 与此前收尾版本的 `render/src/pathtrace` 内容相同；
调用方已前进，故本轮从最新 main 建立工作分支并验证正式调用路径。
相机重定位和近奇异实例矩阵的额外候选仍属于待验证边界，不借此扩展本轮修复范围。

## S1 取消退役

原路径在 `diagnostic_failed` 后进入仅清理批次和读回的 drain；被标记取消的
`pending_publication` 仍等待消费。正式预览只有在发布回执清空后才能释放 retiring 槽，
因此可能保留旧作业并阻塞后续来源。

修复仅改变普通动态作业的取消/失败回执清理：完成前继续等待，完成或放弃后仅退役，
不得发布旧图。静态作业仍使用其原身份绑定的清理规则，不能通过公开可替换的 tracer/domain
取得另一所有者的清理权限。模块私有方法只消费已取消且 completion 非零的回执；
不调用正常发布、不交换 front、不创建新图片。

独立实际 Metal/Coat/Compact4 回归在真实 `publication_copy_bytes=1536` 后截停，
覆盖 cancel/reset+cancel × 完成/abandon 四组合。原源码四组合均在批次已清空后持续
`publication_pending=true`；修后均清空且没有 image/front 发布。同一个 Job 重置后
完成 1SPP，全部像素计数正确、invalid/diagnostics 为零，并有非黑辐射和真实几何命中。
CPU 回归用真实 UploadGuard callback/drop 覆盖在途保留、两种终结、未取消回执保留、
幂等与 Arc 释放；原 Job 17 项和 strict no-wake 双 ABI 三类负例均通过。
这些不是 Thin/Solid/SSS 的新独立 GPU 材质矩阵。

Native 包 `Q/native-s1/Cell Pathtrace S1 QA.app` 由冻结的本阶段工作树构建成功，
源码基底为 `30d04af0`，修复文件 SHA、工作树 diff 和签名后二进制身份另存。
共享 wasm 与 feature-off 编译通过。独立代理通过正式 GUI 创建
`Q/CancelRetirementQA.cell`，导入普通 GLB，在材质作者界面设置清漆 weight=1、
roughness=0、IOR=1.5，并应用/保存；创建绑定该模型的 64²/64SPP、M/D/G/RR=2 配方。
导入 1×1 白色 Radiance HDR 后，运行中取消、再次 Trace 均能完成；正常退出并重开
同项目后，材质与配方参数、资源绑定和 Clean 状态保持，实际再次完成64/64SPP。
主代理直接查看了白背景蓝色受光面的完成截图。

首次电脑工具因锁屏无法操作，用户手动解锁后完成上述 Native 验收。最初无 HDR 的黑图
仅是无照明配置；绑定白 HDR 后才计入非黑视觉门。HDR 导入/保存后出现的 Busy 状态经
正式重新读取恢复，未直接写作者 JSON。GUI 点击不能证明命中精确 publication 时点，
该精确时序由前述真实 GPU 四组合回归承担；未新增 Web 实际运行或性能结论。

[S1 独立报告、原始收据及 Native 截图](evidence/pathtrace-four-fixes-2026-10-20/s1/archive-manifest.json)。
