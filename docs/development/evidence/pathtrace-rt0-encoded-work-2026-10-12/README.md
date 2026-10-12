# RT0 V03b：真实编码工作、读回与首完整 CPU 图观测

日期：2026-10-12。基线：`8ae4a8393e38f882ec0d362335d2fed54024edb4`。
本版补齐 RT0-02 的静态配方实际 scene 上传、原 readback 和首完整 CPU 图观察；RT0 整体仍开放。

## 实现与口径

Core `EncodedJobBatch::work_summary()` 返回固定 Copy 标量：实际 scene copy 字节、sample tile、
实际 publication copy 字节、真实 readback ticket 身份和未分类路径标记。
赋值来自原编码点；refit 优先路径的 base scene 上传也传播，空／等待批次不跳过。
不由 `sampling_tile == None` 猜上传；sample 与 publication 可共存。
Refit／material patch／denoise 的标记只证明进入路径，不冒称其实际复制或 dispatch。

原 public 编码接口仍复用唯一实现；没有新 Core 时钟、heap owner、GPU ABI、shader、
额外提交／回调／poll／snapshot／readback 或调度改变。原 completion factory 的实际布局测量
覆盖新增 CPU 摘要，两个 ABI 的真实 callback sizeof 与状态／释放回归保留。

Host WorkState 为固定数据，进入原 BatchDiagnostics owner 的实际 sizeof 准入，callback仍仅保留
原计量 owner 与 sequence；不新延长 Job／PreparedScene／GPU owner。默认关闭不启用 Host 时钟或计量。
上传计量沿实际 submit→Queue callback→Host观察→原 UploadReceipt ready；
读回计量沿实际 ticket submit→原 Core 接受 CPU 图并递增 serial。
核对 ticket、serial、epoch、尺寸和完整计数；零／重复 generation、漏回调／错序／overflow／错总额拒绝成功。
min／max SPP 扫描在 mailbox 锁外，首接受时戳固定存储且不序列化 Instant。

首图报告有运行入口及采样入口两个起点，沿原 schedule，不增加更早 snapshot。
首完整 CPU 图不代表屏幕显示或 target 完成；本组 first=min=max=1 SPP，完整目标为16。
Queue callback不代表 map-ready：单独 mapping_ready 字段明确为null。
末 ticket 的 submit→accepted 图区间为最后读回跨度；不是从总耗时减去采样，重叠跨度不得相加。

## 验证

| 项目 | 结果 |
| --- | --- |
| Arena lib | 170 passed / 0 failed / 15 ignored |
| Headless | 6 passed / 0 failed |
| Render lib | 444 passed / 0 failed / 33 ignored |
| 新实际 encoded-work GPU 用例 | 1 passed；两ABI × 呈现开关 |
| 既有 Job 实际 GPU 调用方 | 17 passed / 0 failed，含取消／resize／迟到读回、失败保旧图、两Job公平准入 |
| strict fixed NoWake 原预算／所有权负例 | 两ABI、三非法frame来源及原receipt排空通过 |
| Native build / Arena wasm check / render feature-off check | 通过 |

新 Core GPU 用例在原编码点记录每 ABI／呈现模式 **262 次真实1024 B预算上传chunk**，
scene总复制267,328 B、sample512 pixel-samples、2次实际readback；呈现关0、开2次publication。
这个专用多chunk用例验证真实编码分类，不替代原质量配方；原质量配方的尺寸／SPP／预算不改。
WorkState 四项 CPU 回归覆盖边界／重叠、错epoch／缺回调／跳serial、零／重复ticket、overflow／总额不符。

首轮 Render test 编译发现测试模块 `super::job_work` 路径错误，改为已re-export的类型；
原 `render-lib-tests-01.log` 保留，最终02通过。审计只读结论见 [independent-review.json](independent-review.json)，
编译命令见 [validation.json](validation.json)，调用方命令见 [callers.json](callers.json)。
两个工作区格式、567份文档、依赖和diff检查通过；128条唯一编号、原计划SHA与源码SHA核对通过，见 [gates.json](gates.json)。

## 实际配方与原门

冻结 V03a／V03b 二进制，串行运行 Apple M4 / Metal；256²/16SPP，原 seed／来源／相机／背景／灯光不改。
三原配方及 Cornell Extended8 的 beauty／albedo／normal／samples NPY 和 PNG 均与 V03a逐字节相等。
Cornell V03b report Off／On 五payload相等，当前Compact4／Extended8五payload也逐字节相等。
相同 ABI 的输入、profile、冻结配方及 shader 摘要全等；仅必然不同的 executable_path不作相等要求，保留两个二进制SHA。

| 配方 | 实际 scene copy 字节／批次 | 实际接受 readback | 首图／末图SPP |
| --- | --- | --- | --- |
| Cornell Compact4 | 976,672 / 1 | 2 | 1 / 16 |
| Cornell Extended8 | 976,672 / 1 | 2 | 1 / 16 |
| Materials | 1,104,800 / 1 | 2 | 1 / 16 |
| Rover | 146,775,520 / 35 | 2 | 1 / 16 |

所有正常输出 min=max=16、invalid=0；所有提交／回调／观察units与真实upload total相等，末serial与Job一致。
原0.05秒whole-sweep诊断保持frozen target16，实际捕获1SPP、invalid0；真实ticket排空计量通过，
暂停图不假称target完成，同耗时SPP不作前后固定要求。
十份samples.npy已解码核对原计数，见 [sample-count-proof.json](sample-count-proof.json)。
四张当前正常图已查看，保持原噪声与构图；本版不作性能收益或新质量提升声明。
完整原始报告／NPY／命令／日志／冻结二进制统一在 `/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v03b`。
[runtime-proof.json](runtime-proof.json)给出真实设备／work／timings／hash，[source-proof.json](source-proof.json)固定源码身份。

## 保留开放

来源转换／解码拆分、准确GPU managed峰值与未知物理范围、完整预算生命周期、历史raw恢复、
原冷／热重复及同SPP／同耗时矩阵继续；动态refit／denoise实际分类、map-ready细分和屏幕首图也未授通过。
本版未进行实际Web浏览器／编辑保存重开验收，Wasm编译不能代替；这些仍由对应原条款推进。
静态成功报告不授取消／reset后的终态报告；物理device-loss不由失效账本测试代替。
[当前总清单](../../path-tracing-current-status.md)保留原门和全部128条编号。
