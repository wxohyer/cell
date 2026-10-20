# 光追四项审查缺陷修复

基线为最新 main `30d04af02f848d815be9b1083d3bc7e2f56e6d97`，工作分支
`codex/pathtrace-four-fixes-20261020`。本轮只处理本次审查的四项缺陷；此前
[第一项计划收尾](path-tracing-shadow-endpoint-2026-10-18.md)的版本证据保留，
后续 GUI 出图/OIDN、资产扩展、通用视口、批量和 Bake 不纳入本轮。

## 阶段与退出条件

| 阶段 | 范围 | 验收边界 | 状态 |
| --- | --- | --- | --- |
| S1 | 高级材质取消后的发布回执退役 | 真实 publication 已编码时取消/reset+cancel，正常完成与放弃均能清理且不发布；后续预览可继续；静态作业身份保护保留 | 已提交 `1741e932`，独立 GPU 与 Native 取消/重开通过 |
| S2 | HDR 正辐射区域丢失采样支持 | 实际随机网格、CDF 与 PDF 一致；HDR 暗半球、黑环境与既有物理门；双 ABI 实际作业 | 已提交 `b8bf3953`，独立概率/物理回归、身份拒绝与 Native 前后对照通过 |
| S3 | 偏斜面积灯求交退化 | 合法平行四边形反射/无限阴影/有限阴影一致，保留真实遮挡及边界语义 | 已提交 `e415d00b`，独立双 ABI 实际出图、76 边界及范围回归通过 |
| S4 | 窄聚光灯柔边误变硬边 | 可表示的非零过渡保持衰减，CPU 功率估计同步；中间/内外锥/普通角度实际 GPU 门 | 已完成，实现、独立 CPU/GPU、最终 Native 累积验收与文档随本阶段提交 |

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

## S2 HDR 离散采样支持

旧CDF把f64累计值直接窄化为f32；2×1 HDR亮/暗为`1e8/1`时两项都变成1，
正能量暗半球没有任何实际selector。独立探针上传真实PreparedScene原始buffer，
调用生产选光/PDF/环境查询；修前四个32²/1024SPP真实Job（两个seed×两ABI）
均值严格0，但有效样本/诊断正常，未通过预冻结的`0.5 ± 0.025`门。

实现将CDF限定在实际u24网格，每个正像素至少一个整数bin，再分配剩余概率，
并加入5%的正像素立体角混合；PDF仍读取实际存储CDF之差。原权重Vec原位复用，
不增加按像素数组；黑环境有效强度仍为0，1×1 CDF及RGB位保真，原预算与取消边界保留。
支持域和方差代价见[模块合同](../../render/docs/path-tracing.md#光源选择估计)。
所有Prepared材质域、受控R1与Arena renderer身份增加`env-u24-v1`，不修改作者参数。

修后原GPU门通过：seed143均值`.49703608332492877`、seed83991均值
`.4959029741148697`，双ABI完整raw逐位相同；每Job有1,048,576个有效样本，
invalid/diagnostics为零。原环境纹理8项CPU及额外实际GPU配对、radiometry3项GPU、
uniform Lambert双ABI六类条件均通过。8项新CPU包含全部`2^24` selector穷举、
最大texel数的流式分配证明、极点、黑/均匀/单像素、取消及实际prepare预算/位保真。
完整render默认库测试最终488通过/43忽略，忽略项不计GPU通过。

全库首轮仅有当前Aniso profile字面量仍期待旧版本，已更新为新的精确值后全组通过，
原失败收据保留，历史profile拒绝fixture未改。Arena首次`--locked`因旧锁文件漏记
当前EUI对既有`log`与`ttf-parser 0.20.0`的两条边而失败；在Q隔离解析候选后确认
没有包/版本增删，仅补齐这两条边再执行锁定验证。Arena实际身份拒绝测试1项通过，
覆盖旧renderer与各Prepared域；共享wasm编译通过。

Native对照沿用S1封存包作为修前版本，通过正式GUI新建并保存第二份`HDR Support`
配方，保留旧S1配方。最先的亮65280 HDR被现有60000预览上限明确拒绝，不算黑图复现；
随后预冻结合法`HighContrastPreview.hdr`：RGBE/half均精确表示的亮32768、暗`2^-11`，
SHA为`e6366e2b4d2108a9ca3c566834cc9d9c0ffb5e20b42ad6ed4e4871430dded8a9`。
固定64²/256SPP、EV10、M/D/G/RR=1，在旧包实际完成256SPP且receiver全黑。
新包`Q/native-s2/Cell Pathtrace S2 QA.app`对同一已保存项目、来源和参数实际完成
256SPP，receiver从全黑恢复为非黑蓝色受光面，仍有采样噪点。主代理直接查看前后图。
正常退出后冷启动同包，配方Clean、Model/HDR绑定及全部参数保持，随后正常退出；
全项目文件SHA仅因退出删除session锁与lease heartbeat，其余文件逐字相同。
期间用户切换Model/Recipe页签及工具scroll瞬态错误均记录，没有据此声称作者修改；
最终完成截图绑定真实候选。截图证明正式入口与效果，定量辐射由独立GPU物理门承担。
固定EV0的raw前后PNG另存；不扩生产HDR支持上限，不声称消除噪声或Web已运行。

[S2 原始收据、数值图与 Native 对照](evidence/pathtrace-four-fixes-2026-10-20/s2/archive-manifest.json)。

## S3 偏斜解析面积灯

合法平行四边形的Gram行列式会在f32中相消为零。独立f64二维逆解先确认整个
真实Job ROI位于面内部；原源码双ABI的镜面结果均为RGB0（目标`[2,1,.5]`），
Directional挡板图仍受光（目标精确黑），无挡板Lambert控制和invalid0资格成立。
76个实际生产函数probe保留闭面边界、开射线区间、相邻f32 maximum、正反向、
平行及边外点；修前每ABI的偏斜有效命中38项失败，另38项通过。

实现改用原ray与解析平行四边形的q三重积。首候选统一缩放位置、边和direction，
原门虽通过，主代理进一步发现范围风险；独立测试确认prepare接受的`1e13`距离单位
矩形，旧函数可命中而首候选静默miss。该真实回归原件保留，未通过拒绝合法输入掩盖。
回修改为U/V/direction各自2幂归一，delta独立归一并保留净整数指数；有界商先比较
指数与q尾部，确认`a/b<=1`及`0<t<maximum`后恢复结果，避免先构造溢出比例或虚构FAR终点。
单面发光、双向遮挡和原finite endpoint分支保持。

最终生产shader SHA为`5bc878a31382ca61bfe165f60f2540a642a5fb589fd1f0fe6d5e214212a28627`。
独立同门复验通过：真实镜面彩色/Directional精确黑、每ABI76/76边界、固定`1e13`
单位和偏斜组合（`t=z,a=b=.5,fault0`），原端点4CPU+3实际GPU及radiometry3实际GPU。
所有新运行源前后SHA不变；原76点与Job输入/阈值逐字保持，只追加范围回归。
主代理直接查看最终Job彩色反射和全黑遮挡PNG；图像由真正RenderJob读回，不是测试替身。
完整render默认库测试488通过/43忽略，shared wasm编译通过。

此阶段验证正式Core的解析灯行为；GUI没有该偏斜解析灯作者入口，本轮不新增入口或
将无窗口出图冒充GUI作者验收。q仍是有限精度，未证明任意指数/斜率，也未做吞吐对照。
首probe的不可达finite分支缺少fixture声明曾导致Naga失败，修正测试adapter后才执行GPU；
该工具资格失败与首生产候选的真实范围回归均分别保留。

[S3 修前、范围回修及最终独立证据](evidence/pathtrace-four-fixes-2026-10-20/s3/archive-manifest.json)。

## S4 窄聚光灯柔边

旧 shader 将非零但不超过 `1e-6` 的 cosine 宽度当硬锥，CPU 选光功率也使用同一阈值。
独立真实 Spot/Point 作业及生产 sample_light 探针在双 ABI 复现了中间带的衰减错误。
修复对每个正的可表示宽度执行原平方衰减，CPU 功率同步使用该平方过渡的积分；
只有显式相等的原始 TraceLight 角度保留硬锥。共享准备校验拒绝不同角度的 cosine
坍缩；Model 桥接额外拒绝 f64 不同作者角窄化为同一 f32，返回 Unsupported 并保留作者值。
不借此改写角度、扩大锥面或改变存储 ABI；S3 矩形求交保持不变。

四项 CPU 回归覆盖 prepare/pack、正式 Model 入口、原参数保持和独立 Simpson
积分（普通/窄角/等角/零强度）。首轮仅是测试访问 input 字段错误，修正测试后才取得
合格的修前 1 通过/3 行为失败；修后 4 项通过，所有原始收据分别保留。
独立 CPU/Naga 两项、实际 Spot/Point 作业和完整生产 sample_light 探针均通过；
实际双 ABI 中心/中带/外部比值分别为 1/.25/0，原门限保持为 `2e-5`；
探针五个位置沿用 `2e-6` 门限。测试源 SHA 为
`b71bc34050f5a4f6ae2c1caa25d588241e3bacc2b907ce547709d2092da56522`。

最终 shader SHA 为 `4dde1517dc464a586136d858aedf9fed7b99b5e36e15d56445d460c587514769`。
同一最终源码完成完整 render 默认库 **492 通过/43 忽略**、共享 wasm 与 feature-off 编译。
独立最终交叉回归十份执行收据全部 exit 0，生产源码前后 SHA 相同：S4 三组、S3
真实 Job/76 边界/远距三组、S1 取消四组合、S2 实际 selector 与四个辐射 Job、
原 radiometry 三项和原 Job 十七项。不同阶段重复执行不累加为唯一用例数；
默认忽略项不计实际 GPU 通过。并发及构建锁等待时长不作为性能证据。

最终 Native 包为 `Q/native-final/Cell Pathtrace Review Final.app`，
签名后二进制 SHA 为 `a3efeeb01a75caef53ad6f664f43ef518e1b06acbc5271d17df93f7497dc41e9`。
构建基底为 S3 提交加冻结的 S4 修改，身份收据记录生产文件 SHA，并在二进制中验证
五份完整 shader 字面量。构建时身份收据的 pending 是历史时点；后续完成结果以
`s4-native-after/report.json` 为准。

通过正式 GUI 导入 `NarrowSpot.glb`，第三份配方 `Spot Soft Edge` 使用源 Spot
内角 0、外角 .001rad，白色强度 1、无环境；相机 [0,0,.5] 朝原点、FOV .5°、
near .001，128²/64SPP、EV0、四深度均 1。源文件 SHA 为
`006d0b87c8adb766307a00deb8d688d52d93f3ea85acc6622eaf77efa8b99978`。
旧 S2 包同一已保存来源和参数完成 64SPP，外圈大范围近恒亮；最终包同配方完成
64SPP，外圈出现径向衰减。修前已有的中心同心暗环仍可见，原因未经本轮定位，
作为后续视觉问题保留，不计入这四项已解决结果，也不声称整幅完美平滑。

同一最终包对原 S1 配方实际 1/64 时取消，再次 Trace 完成 64/64，非黑；
HDR Support 原 64²/256SPP、EV10 配方完成非黑画面。正常退出确认进程消失，
冷启动同包重开同项目，Spot 配方 Clean、引用及参数保持，再次完成 64/64；
排除退出删除的 session 锁与 lease heartbeat 后，作者文件 SHA 没有变化。
最终应用留在完成画面，主代理直接复核截图。GUI 提供正式入口与生命周期证据，
定量衰减由实际 GPU 门承担；没有新增 Web 实际运行、其它 GPU 后端或吞吐结论。

[S4 原始收据、最终交叉回归及 Native 前后对照](evidence/pathtrace-four-fixes-2026-10-20/s4/archive-manifest.json)。

## 本轮收尾范围

四项缺陷已按阶段实现、验证、实际运行和记录；本分支提交包含对应回归及证据。
S2 改变多像素 HDR 的离散提案和固定 seed 轨迹，renderer 身份已更新，不能复用旧
零 ULP 图像相等结论；物理门和当前画面结果如上。最终格式、文档、依赖与 diff 检查
收据随 S4 归档。本轮停在这四项修复，后续产品计划第 2–6 项未继续。
