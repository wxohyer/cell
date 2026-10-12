# 可选光追基础版收尾验收

对应[批准的 C0–C5 计划](../../path-tracing-closeout-plan-2026-10-12.md)，
当前进度以[执行记录](../../path-tracing-closeout-status-2026-10-12.md)为准。
本页按完成证据累加，不以编译或 CLI 出图代替 Native／Web 作者操作。

## C1 非窗口检查

基线 `e2fb532c`。Native CLI 的 `pathtrace-denoise-oidn` 构建通过，冻结二进制 SHA256 为
`668110f3eaa711dc0b18a192c242770a686cf80d82c5cc7c739073939a4307f6`。
feature-off 材质 schema 15 项、无 Surface 晚到回执、同尺寸／强制恢复 resize、晚到成功不覆盖错误
三个 Host CPU 测试均通过，共 18 项。命令、源码和日志摘要见
[非窗口收据](c1/non-desktop-result-01.json)与[二进制封存](c1/oidn-binary-seal-01.json)。
这些 CPU 状态测试不代表真实最小化或物理设备丢失验收。

## C3 Native CLI 实际出图

使用上述冻结二进制、Apple M4／Metal、compact4，保持原保存配方的 512×512、260 SPP、seed 81。
原项目 284 个文件在运行前后与独立复核时 SHA 全相同。三项成功输出和两项预期拒绝均由本轮实际运行得到：

| 项目 | 实际结果 |
| --- | --- |
| Off → 线性 EXR | 完成 260 SPP；每像素 min/max/mean 均为 260；invalid=0、pending=0 |
| OIDN → 线性 EXR | 相同完成状态；真实 CPU OIDN 2.5.1 库加载，所选库摘要相符 |
| Off → PNG | 相同完成状态；独立从 Off EXR 依生产 f32 显示转换复算全部 RGBA8，0 字节差 |
| OIDN 未提供库选择 | exit 1，明确缺少选择，不创建输出目录 |
| OIDN 不存在的库路径 | exit 1，明确文件错误，不创建输出目录 |

三项成功运行均记录 validation／out-of-memory／internal GPU error scopes 通过。
两个 EXR 的所有 float32 RGBA 有限，262,144 个 alpha 逐字节相同，透明像素 RGB 为零；
OIDN 确实改变 RGB，不能仅凭这一点推断降噪质量通过。Root 查看 PNG，完整 shader ball 与底座可见。
PNG 使用显示转换与 straight alpha，EXR 保持 scene-linear Rec.709 与 associated alpha。

原始[命令与退出结果](c3/runs.json)、[PNG 命令](c3/raw-png-run.json)、
[Off 报告](c3/raw-off/report.json)、[OIDN 报告](c3/oidn/report.json)、
[PNG 报告](c3/raw-png/report.json)及[独立复核](c3/independent-proof-01.md)已归档。
本轮未单独输出 raw guide／sample 数组，不授予它们直接逐字节比较的新结论；
原有未改变组件证据按来源继续复用。SDK 内部内存仍 unknown，完整 CPU／RSS 门保持未关闭。

## 原门与证据复用

本批没有修改光追积分器、光追shader、累计算法、原配方或独立参考；最后的Mask修复仅改变光栅主颜色覆盖，
[累计精度验收](../pathtrace-accumulation-precision-2026-10-12/README.md)与
[C0 读取准入复核](../pathtrace-project-read-admission-2026-10-12/README.md)的适用结果保留：
原镜面 `3e−7`、历史像素零 ULP、原 SSS 质量门不变。不据 UI 文案变化重复整个图像矩阵。

所有本机输出位于 `/Volumes/App/codex/Cell-raytrace-qa/closeout-c0-c5-2026-10-12`；
图像与二进制保留本机，仓库归档小型原始报告、日志与[摘要清单](archive-manifest.json)。

## C2 界面反馈与实际作者链

最终提示候选03修正四类实时近似、feature-off入口说明、可滚动状态区，以及配方未保存依赖
错误被同帧候选文本覆盖的问题。保存版消费门限不变，Native/Web都实际观察到错误可见→Save恢复。
新文案、窄槽真实Widget布局、两feature、原dirty依赖拒绝与Workbench回归均通过；
详见[c2归档清单](c2/c2-archive-manifest.json)。

[Native运行收据](runtime/native-runtime-proof-03.json)记录feature-off的多字段编辑、取消、
Apply、Undo/Redo、正常保存退出与重开；记录feature-on默认Raster、SSS38SPP暂停、
最小化46→64、改尺寸、取消重启与正常关闭。设备丢失另有2项CPU模拟，未冒充物理拔除GPU。
普通材质的Texture浮动→精确pin与UV U0→.125通过同一表单确认，取消/Undo/Redo/Save/重开成立，
[前](runtime/native-texture-before.json)/[后](runtime/native-texture-after.json)的持久binding ID相同。

[Web运行收据](runtime/web-runtime-proof-03.json)来自实际Codex内置浏览器、普通Trunk应用、
新localhost来源目录导入。三原配方各64SPP；准备取消、重启、切换与尺寸变化未观察到警告/错误。
最终候选新编辑材质基础色R与粗糙度、Recipe相机X，取消/Apply/Undo/Redo/Save与销毁页面后重开均实际执行。
[导出复核](runtime/web-saved-package-proof.json)确认10资产仅预定3字段改变，
[对象完整性](runtime/web-package-object-integrity.json)与[保存/重开包同字节](runtime/web-reopen-package-proof.json)通过。
“冷”仅指本浏览器首次使用该origin、初始空项目列表；不宣称OS/驱动缓存清空或新Chrome profile。

## C4 集中检查

候选03环境/LFS、全库fmt、文档、依赖、diff全部通过；完整Material作者组6项与Recipe作者组4项通过。
见[集中收据](c4/summary-01.json)、[Native构建](runtime/native-build-summary-03.json)、
[Web构建](runtime/web-build-result-03.json)及[运行归档清单](runtime/runtime-archive-manifest.json)。
UI截图已由Root在实际工具中逐步查看；本归档不虚构不存在的截图文件或raw通道。

## 最终候选04：Mask 修复与实际复验

候选03验收发现原cutout的Mask .6在Native Raster主体全部消失。临时诊断Draft已取消，
原素材、cutoff和作者值保留。固定原输入的Metal回归先得到0个绿色主体像素，修复后为1630个。
仅Mask主颜色管线改用预乘透明颜色与正向远平面深度表达被裁片元；保留原cutoff条件、
opaque排序、深度写入与原材质着色。Opaque/Blend、阴影/轮廓各自的入口和光追代码保持。
实现约束见[材质局部更新说明](../../../../render/docs/material-only-updates.md#mask-的颜色与深度覆盖)，
不把具体驱动或编译器确定为根因，也不承诺early-Z或性能提升。

新GPU门一次执行25个控制render：全遮罩地面/空背景、两种真实opaque批次顺序的后景透孔、
近Opaque、共面LessEqual与后绘Blend的透孔/深度遮挡，对照逐字节相等且参考有非空像素门。
原完整Draft GPU门和CPU管线键门通过；不设置输出env时新GPU门仍通过。
[实际GPU收据](mask/gpu-acceptance.json)、[原始日志](mask/mask-depth-gates.log)、
[其余命令结果](mask/final-checks.json)与[独立测试复核](mask/test-review.md)均已归档。

| 最终应用 | 本轮实际操作与结果 |
| --- | --- |
| Native feature-off04 | 原保存Material1的Mask .6、精确Texture revision、UV U .125均未变；默认球体与原高UV模型恢复绿色片元和孔洞；Save/正常退出 |
| Native feature-on04 | 重开同一保存项目，原Material1球体画面、.6、精确引用与.125仍正确，正常退出；本候选未另跑新的Trace作业 |
| Web04／Codex内置浏览器 | 普通Trunk应用正式导入原GLB；原.6、浮动Texture、UV0保持；球体与高UV模型可见；Save/销毁页面/打开同一持久项目后球体和参数正确，观察时无warn/error |

Native的工具栏“导入模型”通过正式导入器在QA项目新增一份相同fixture资源文件夹；
[差异收据](mask/native-project-delta-04.json)记录原文件仅HEAD变化，原材质文档未改变。
Web此项是正式导入和视觉重开验收，不追加新的Texture引用编辑结论。

见[Native04运行](mask/native-runtime-04.json)、[Native04构建](mask/native-build-04.json)、
[Web04运行](mask/web-runtime-04.json)、[Web04构建](mask/web-build-04.json)。
五个冻结修复文件与Native/Web构建及当前源码[逐SHA匹配](mask/candidate04-source-identity.json)。
原数值门的[源码复用复核](mask/source-reuse-04.json)保持18/20份V05P输入相同（两份文档不同），
C1 CLI的10份身份输入相同；这些是组件身份复核，未伪称新一轮数值实验。

![Web04重开后原Mask .6材质](mask/web-mask-reopened.jpg)

本版C0–C5的新增阻断已清零，交付名称为“可选光追核心与RenderRecipe出图基础版”。
最终[环境/LFS、文档、依赖与差异检查](mask/closeout-checks.json)全部通过；
Rust全库fmt记录在上述最终命令结果中。
全量RT0–RT9、普通视口Trace、Compare、GUI OIDN、批量/Bake、11项CPU/RSS Missing与未验平台
继续保留，详见[收尾计划的后续范围](../../path-tracing-closeout-plan-2026-10-12.md)。
最终小型原件与截图见[候选04归档清单](mask/archive-manifest.json)；完整截图、HDR、应用包和dist保留本机。
