# RT0 当前数学端点与光栅兼容验收

日期：2026-10-12。起始源码 `f07c87bf1fab9a9b171e03c851812f5c757e79a2`。
本版使用原测试和原断言，实际设备为 Apple M4／Metal；没有改 shader、作者参数、采样次数或质量门。
当前结果补齐了以下数学与光栅子范围，**RT0 整体仍开放**。

## 当前实际运行

| 入口 | 实际结果 | 证明范围 |
| --- | --- | --- |
| `pathtrace_radiometry` | 3 passed | 已知发光 HDR／单次 sRGB、相机覆盖与质心、矩形灯及两发光三角形的独立 Lambert 积分 |
| `pathtrace_uniform_lambert --ignored` | 1 passed，五案例 × 两 ABI | uniform／last-bounce／black／nonuniform／roulette；64 SPP、实际 raw 字节两 ABI 相等 |
| `pathtrace_mask_filter_correlations` | 4 passed | 顶点 alpha 与同 UV 关联、两层孔洞关联、receiver 与 beauty 独立域、各材质图 base 查询 |
| `pathtrace_bsdf` | 3 passed，1 ignored | 原 194 组白炉、8 seed、4096 samples/seed、两 proposal；保留互易性及原均值／SEM 断言；65536 诊断没有代替原门 |
| `static_scene_gpu` | 修复后 42 passed，4 ignored | 像素、材质身份、pin／slot 重排、几何／纹理复用、视图顺序及资源失败恢复 |
| `static_scene_gpu --ignored` | 正确输出配置后 4 passed | 实际 Sheen、SSS、玻璃屏幕采样／恢复与三个目标尺寸 |

解析 Lambert reference 为 `0.554126423979572`。八 seed 矩形灯均值 `0.5542589667`、
SEM `0.0005177295`；发光三角形均值 `0.5538626422`、SEM `0.0005549402`。
原门含独立 footprint／f32 预算与 `6×SEM`，同时要求 `SEM<0.002`，本次没有调整。
恒定环境 target0.5 的 mean `0.50000000005820766`、RMSE `1.86264515e−9`；
黑环境精确零，两个 ABI 五 payload 字节相同，validation／OOM／internal／uncaptured 均无错误。

Sheen 与 SSS 的实际 PNG 已查看并封存；测试图显示有效三角形，恢复的像素有严格原断言。
它们是离屏光栅近似验收，不代表窗口交互或物理模型等价。

## 陈旧记录大小断言修复

初始光栅组 40 passed／2 failed，原始日志 [static-scene-gpu-01.log](static-scene-gpu-01.log) 保留。
两项失败的 observed bytes 是432／864，旧 expected 为240／480。
正式 `render/src/three_d/scene.rs` 的固定 `MaterialUniform` 早已有独立编译期432字节及字段 offset 断言，
材质组合文档也已登记432字节；旧测试与静态预览文档仍沿用扩展前大小。

本次将测试的单记录精确等式统一为432，双记录仍精确要求两倍；没有改变生产布局或上传路径。
像素容差、材料数量、零 geometry／texture 上传、零 block reread、shared hit、pin 与未编辑实例零变化门保持。
修复后全常规组通过，见 [static-scene-gpu-02.log](static-scene-gpu-02.log)。

显式 ignored 首两次调用没有完整提供测试要求的输出环境变量，分别2 passed／2 failed及3 passed／1 failed；
原始日志保留。最终使用 `CELL_SHEEN_RASTER_DRAW_OUTPUT` 与 `CELL_SUBSURFACE_RASTER_OUTPUT`
指向新目录，四项通过，见 [static-scene-gpu-ignored-03.log](static-scene-gpu-ignored-03.log)。

## 原镜面精度门：当前仍失败

[原门与运行前身份](mirror-preregistered.json)固定原64²／64 SPP、法向正交相机、单位白环境、
metallic1／roughness0／baseRGB0.3,0.6,0.9；通过正式已保存项目和 CLI EXR 输出，没有外部参数覆盖。
[当前冻结二进制](current-recipe-binary.json)和[双 ABI 结果](current-mirror-proof.json)给出来源与 SHA。

当前两个 ABI 仍复现最大解析误差 `5.125999450461549e−7`，超过原 `3e−7` 门。
图像相互精确相等、完整64 SPP、alpha1、invalid0、GPU验证与排空通过，**不授解析精度通过**。
旧 Cycles 独立 producer 同样未过该解析门；独立 f32 逐项求和能解释这个有限端点，
但不能替换解析目标或提高门限。本次未修改累计算法，精度修复仍需当前原门和历史像素门一起验证。

## 来源、限制与后续

[math-plan.json](math-plan.json)冻结测试／shader／锁文件 SHA；[artifact-index.json](artifact-index.json)
保留各次日志和运行生成物摘要。完整原始数据在
`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05`。

全量 wasm 测试编译发现 Native 线程／同步 GPU helper 错误进入 Web 目标，现已逐测试修复并通过。
[修复复核](wasm-tests/report.md)确认生产源码未改、共享纯状态测试仍编译，19项受影响 Native CPU 测试通过。
同步 GPU／真实线程测试仅限定其原生目标，未删除断言、增加生产 unsafe Send 或 Web pollster；
不得把 wasm 编译或这些离屏结果当浏览器实际运行。Native 固定构建已完成实际首次 SSS 光追64/64 SPP、资源缩略图观察、Scene实体X=1.25确认／保存、
UI Button文本确认／取消瞬态文本／保存，两次独立进程重开后AX值正确，UI测试对话框实际渲染保存文本。
两个进程正常退出，签名二进制未换，原已有Content资源逐文件保持不变；见[native-acceptance](native-native-acceptance.json)。
GUI次数／revision／history的完整不变量不能只靠AX声称，仍与正式Command测试分列。
原室内、完整独立 bias／降噪矩阵、GUI／Web 时延及完整预算仍在[总清单](../../path-tracing-current-status.md)中。
