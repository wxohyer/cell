# C0：V06a2.1 Project 读取准入收束

日期：2026-10-12。本批收束先前已实现的 V06a2.1；属于已批准的
[C0–C5收尾范围](../../path-tracing-closeout-plan-2026-10-12.md)，不扩展到新的解析器或Catalog证明。
原生产基线 `f33f4c28`，整体计划文档提交 `23a34645`；具体源码/构建和原件摘要见
[归档索引](archive-manifest.json)与[最终源](final-source-01.json)。

## 实现与边界

Project定义可选数值准入端口；严格Native/ReadOnly入口复用原Provider、Registry、Session、
Workspace拓扑/格式验证和Storage权限路径。Some在已知Future/原始缓冲分配前取得许可，
已有Session只接受相同实际handle，None保持原入口。Manifest没有新增64KiB限额；Head保持原64KiB门。
原始FD reader验证regular file、精确容量、增长/截断与metadata变化；Unix非阻塞打开防止FIFO替换等待。
App早期cache、Project adapter与后续Trace/失败Owner保留同一512MiB keeper，追加金额原子处理。
配额失败明确为BudgetExceeded，原Head输入政策失败保留原类别，不把配额拒绝误报为恢复故障。

详见[Project合同](../../../../project/docs/managed-read-admission.md)。当前工作不关闭原11项Missing：
JSON/Catalog/descriptor、未计私有路径/registry增长、JS/异步尾部和公开逃逸仍在后续范围。
没有改变作者格式、采样、材质算法、原参考或数值门。

## 已有实际验证及C0复核

| 层次 | 已执行结果 |
| --- | --- |
| 原始读取端口 | 最终9 CPU；首轮调用方穷尽匹配编译失败保留，修正后通过 |
| Project | 最终生产源码lib186通过；随后只增强已有Session保活断言，最终Provider5通过 |
| App/cache | atomic2＋CLI17＋Job15，共34独立通过、5ignored未冒充执行 |
| DB/错误映射 | Workspace9、remote映射1、history分类1通过 |
| 编译 | 正式CLI、App全部wasm test targets、feature-off均exit0 |
| 实际Mirror | 原64²/64SPP、两ABI均maxAbs=2.384185793236071e−8≤3e−7；EXR相同、作者项目不变 |
| 历史字段 | 原4case×2ABI、16²/2SPP/seed137，完整前80字段零ULP通过 |
| 正式发光 | 5真实导入来源×2ABI、2560RGBA端点零ULP通过 |
| 作业生命周期 | 原两ABI发布、pending取消/读回与排空GPU测试通过 |

GPU命令/真实终态见[gpu-results](gpu-results-01.json)，镜面见[原门结果](mirror/current-mirror-proof.json)。
这些运行在本会话前段已完成；C0核对源码/日志/原件摘要后复用，没有以修改文档为由重复运行。
此前独立Owner审阅的源码与限制另归档；编译不代替实际Web或窗口验收。

C0全库fmt检查发现`project/src/lib.rs`两个相邻pub-use块顺序不规范，仅按rustfmt交换；
所有导出保持，操作及before/after SHA见[格式修正](format-only-change.json)。其余15个Rust源摘要未变，
没有改renderer/shader/输入；原数值运行证据按该组件范围保留。

C1–C4继续以固定候选完成feature-off/on的窗口与Web、当前材质作者链和正式出图检查。
C0完成不代表C1–C5或整个RT0–RT9完成。

C0独立复核见[审阅结果](closeout-c0-review01.md)：源码关系、真实二进制、GPU日志与原镜面项目均复核通过。全库fmt、文档与依赖检查通过。
