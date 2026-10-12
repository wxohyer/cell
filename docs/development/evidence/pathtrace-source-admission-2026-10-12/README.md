# V06a.1 来源／缓存的同域 CPU 准入基础

日期：2026-10-12。基线 `2c6190e3`。状态：**本版基础接线与原数值门已验证；完整预算合同和RT0–RT9仍开放**。

## 实现范围

正式CLI在首个新控制Owner／IO前创建原512MiB CPU域，预留原H、报告、Recipe上限与明确typed控制布局。
原ResourceCache本地cap／LRU继续负责payload准入与保活；可选strict入口的同域receipt负责调用方共存额度。
默认None路径保持。没有Project／作者格式迁移、source或sampling覆盖、GPU额度扩大或新的作品权威。

一个opaque keeper只有一条不可Clone receipt。真实leader在producer前取得临时许可，先做local LRU
preflight，再原子合并许可，最后提交原本地账本；global／local拒绝均保留旧LRU。
Ready／same-key follower不再收费。完整value、scratch和typed控制费保守保留到最后scope退出，
包含失败、取消、强制Drop及evicted历史，避免依赖async Future字段Drop顺序；历史较多时可能更早触及原cap。

内部P仍包含来源S、完整cache、report、H与控制布局；同域cover接入真实C0，不重复P+C0，也不先退款。
固定domain控制费只计一次；所有报告取至少原P和实际保留峰。更小caller cap低于既存峰时，在新分配前拒绝。
Model bridge增加原typed forecast的事前hook，mesh lookup、projection/plan和descriptor scratch在分配前接同域；
旧API复用同实现，原forecast与上限保持。freeze环境、factory和输出沿原forecast接线。

Frozen／PhaseBase／Trace／Inspection／cache及受控RenderFailure保活same keeper。
PhaseBase和Trace末字段保护内部销毁次序；错误handler／显式retry_drain保留原Job／worker与金额。
严格cache的payload、Waiter与RawWaker在cache／flight／keeper／gate锁外退休。
小Vec容量、退休Vec和whole／per-flight wake／flight扫描分别计费；strict LRU用无heap的(tick,key)
全序排序，与原stable tick+BTree key序一致。默认None原行为保持。

## 验证

| 分类 | 本版实际证据 |
| --- | --- |
| CPU基础与cache | 47 passed：原cache27、domain10、strict10；global/local失败原子、same-key一次、producer真实Drop／cancel、最后scope、tiny1/2和RawWaker重入 |
| Model bridge | 10 passed；含两阶段拒绝前geometry/mip getter0与原forecast相同 |
| App | 早一轮52passed/5ignored；最终managed6与Trace17（两组重叠2项）通过，旧编译接线失败保留 |
| 编译 | 最终同源正式CLI、App全部wasm test targets、feature-off均exit0；源摘要在[final-source](final-source-01.json) |
| 实际镜面 | 原保存项目64²／64SPP，两ABI最大误差2.384185793236071e−8≤原3e−7；EXR相同且与V05P全部字节相同，作者项目不变 |
| 历史像素 | 原4case×2ABI、16²／2SPP／seed137完整前80字段零ULP通过，原历史source／raw／pin不改 |
| 正式发光端点 | 10实际Metal Job、2560RGBA像素零ULP，正式import／save／readonly freeze与原作者状态保持 |
| 真实Job | 原两ABI发布、pending取消／readback与排空测试通过 |

命令、终态、完整日志与来源位置见[摘要索引](archive-manifest.json)、[build](build-results-01.json)、
[GPU](gpu-results-01.json)、[镜面原门](mirror/current-mirror-proof.json)、[App时点](app-handoff-01.md)。
Root独占GPU；独立审阅仅做源码与真实产物后处理，不将编译或数值forecast当GPU运行。

本版是私有Native CLI来源预算接线；Web生产仍沿None路径，最终wasm编译通过，本版没有新增浏览器运行证据。
原V05P实际9项Web证据保持其对应版本范围。早一轮默认tempfile未显式设置TMPDIR，正常销毁，
未倒填路径；后两轮和Root最终验证显式使用codex下tmp。Model bridge首轮误filter零测试日志保留，
仅实际第二轮10passed授验证。

## 独立复核与保留失败

[Owner审阅](independent-owner-review01.md)复核最终接线和字段退休次序；
[运行复核03](runtime-review03.md)独立重投影历史80字段、重读镜面EXR和真实GLB的2560发光端点。
复核02把历史count[1]误标为invalid（实际epoch），Root发现后保留02，03按
[sample,epoch,invalid,flags]重算；八对samples2/epoch1/invalid0/flags0。
该后处理诊断索引错误不影响全部字段逐byte相等，正确结论使用03，未覆盖旧记录或重渲原件。

## 仍开放的合同

原11项Missing全部保持。Provider首次open／catalog／descriptor解析、公开裸payload／prepared／plan／report Vec
逃逸，以及直接Drop未排空failure的异步尾部仍无完整事前／寿命证据。
此域只管理声明的known layout；不是allocator permit、完整进程RSS、driver／SDK或GPU物理内存证明。
没有把未知填0、挪进opaque后清Missing，亦不以当前零pending代替历史回调退休证明。
下一版从最早source loader缺口推进Project/provider／db reader与typed descriptor边界；
[当前总清单](../../path-tracing-current-status.md)继续按原计划保持开放。
