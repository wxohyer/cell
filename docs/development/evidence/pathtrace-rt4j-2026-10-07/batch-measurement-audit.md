# RT4 批次大小测量：独立只读设计审计

## 基线与结论

- 基线 `b74271cb`，分支 `raytrace`；开始时工作区干净。复核headless、Arena pump、Core batch guard、GPU work admission及frame资源统计。
- 仓库只读；未新增或运行测试/GPU/CUA。本报告是计量设计，不是测得的批次时长。
- 最小正式落点是 **Arena `RenderJob::advance`** 的既有poll→retire→permit→encode→submit→Queue callback链。时间留在Host，Core仅补可Copy的批次工作元数据，不重写调度器、积分或完成协议。
- 当前没有可直接复用的GPU execution计时或per-batch duration stats；本段必须报告Host墙钟并区分callback与观察时刻。

## 1. 已有入口与语义

`arena/raytrace/src/bin/headless.rs:579–602` 的循环按原advance/is_complete推进，pending时sleep1ms，定期打印SPP。现有performance report (`:733–809`) 已有身份/ABI/资源量及阶段墙钟，并明确sampling窗口包含CPU encode/poll/admission、初始上传、GPU工作、readback和sleep。这里不能把整个advance调用当成纯encode，也不能从总采样窗口推导单个batch。

报告中的 `stage_scope.render_job_new_host_call` 当前文字含“queued buffer uploads”，但constructor只分配buffers/取得pipeline，uploaded=0；真正初始upload staging/copy在advance中编码提交。建议随计量段修正该scope文字，不把queued upload时间归入new_host_call。

`arena/raytrace/src/job.rs:97–158` 已集中正式无窗口提交：device.poll(Poll)、Core退休/图像admission、needs_encode、device slot、GpuWorkPermit、有限encode、submit_tracked、readback signal与batch completion callback。可在这些边界加可选Host计量，不另设直连Queue的旁路。

`render/src/pathtrace/job.rs:24–49` 的EncodedJobBatch是唯一完成guard：只有submit成功后into_completion；callback设COMPLETED/ready并wake。丢弃guard/未调用completion的drop标ABANDONED。计时不能将Drop算作成功完成，不能替换此协议或提前释放permit。

`DeviceResources::submit_tracked`继续负责pins与正式资源receipt；Host batch callback继续保留permit直到完成。`GpuReadbackSignal`只报告mapping完成，不是sampling batch timer。

## 2. 请求大小与实际大小

`GpuWorkPriority::pixel_quantum`：Interactive=262144，Thumbnail=65536，Background=131072。headless创建Background job。

Arena advance临时设置 `core.tile_pixels=min(requested_tile,priority_quantum)`，编码后恢复requested。Core再按剩余像素与1..1048576限制计算实际TraceTile。因而CLI默认--tile262144以及--tile1048576都可能得到同样的131072上限；小图或尾部tile还会更小。

报告应同时保留requested、priority/quantum、policy effective maximum与 **本批实际TraceTile.start/count**。不能在advance后读恢复的job.tile_pixels当实际值；不能用SPP delta推算部分tile大小。workgroups=ceil(actual_count/64)，多出的invocation不等于实际采样像素。

## 3. 当前能否区分采样与upload-only

不能从现有公开guard直接准确区分：EncodedJobBatch仅含ready/outcome/wake，没有work kind/tile。`Some(batch)`还覆盖readback、derived GPU upload、raw publication、初始upload/material preparation-only，乃至资源预算不足而没有trace dispatch的空encoder。

Core `encode_next_with_image_admission:345–423` 只有在 `tracer.encode_batch()==true` 时创建pending_commit。此时实际tile、是否完成sweep是准确事实；upload-only返回false但仍产生Some guard。advance的changed值由退休/图像/完整sweep决定，不是当前批是否采样。

最小Core增量：在EncodedJobBatch上暴露readonly Copy元数据，至少含 `sample_tile:Option<TraceTile>`，并冻结epoch、completes_sweep与分支kind。sample_tile只在真实trace编码成功后赋值。metadata在into_completion前由Host复制，不改变ready/commit/drop行为。

推荐分支类别：Sampling、PreparationOnly、Readback、Derived/Publication；非采样且FrameResourceStats没有编码upload量时单独计NoOp/Deferred，不把它标成真实upload。sampling批也可能包含material copy或GUI publication，应保留混合标志/资源stats，不能称pure kernel。headless关闭presentation，首版测量可先覆盖Sampling/Preparation/Readback。

FrameResourceBudget::stats可提供cpu_prepared_bytes、dynamic_upload_reserved_bytes等已有计数；它们是admission/work量，不是GPU时长。GpuWorkScheduler当前只有公平permit与priority，没有公开duration/count统计，不宜为了一个CLI报告改成新计量框架。

## 4. 三类时刻与最小时间表

在现有Host回调内部记录，避免额外注册第二个Queue completion改变watermark：

| 字段 | 边界 | 意义 |
| --- | --- | --- |
| encode_and_finish_host_wall | 新encoder/pins/budget准备前 → encoder.finish之后 | CPU侧设置、core编码、admission、对象创建和finish墙钟；不含poll/permit等待/submit |
| submit_call_host_wall | submit_tracked调用前 → 返回后 | CPU Queue/driver提交与跟踪receipt设置；不是GPU执行时间 |
| submit_to_callback_wall | submit调用前 → 既有Queue batch callback进入 | queued work、提交CPU时间、GPU完成和callback派发等待的合计 |
| callback_to_host_observed_wall | callback记录时刻 → Host下一次取得该完成记录 | Host处理延迟；观察点放poll之后、CPU图像decode/retire之前 |
| submit_to_host_observed_wall | submit前 → 取得完成记录 | CLI实际看到receipt完成的墙钟，包含poll/sleep/线程调度影响 |

callback先存计量stamp，再调用原complete()/drop(permit)，防止ready/wake使Host看到完成却还没有对应计量记录。Host在取得已完成mailbox后记录observed_now，避免并发callback晚于预先采样的“观察”时间。

Queue callback是软件通知，不是硬件结束timestamp；Native派发可能依赖poll或其它Queue操作。on_submitted_work_done的watermark覆盖注册前队列工作；并发producer在提交与注册间加入的工作也可能影响这个时刻。headless单producer减少这种混合，但不能泛化为精确GPU batch duration。

GPU批次queue完成与readback mapping完成不同；image freeze/admission/decode也属于后续Host工作。保持现有sampling+final readback总窗口，新增批次量不能不加说明地相减来制造pure sampling/GPU时间。

## 5. 有界收集与失败

- 只在performance报告明确启用时计量；默认路径无per-batch时间数组/日志。
- Core已有一个在途batch gate，可用一个Host mailbox保存该batch的scalar metadata、submit时间及callback stamp。callback仅访问portable Arc/Mutex/计量值，不持GPU handle。
- 完成后合入固定类别的count、min/max与u128 total纳秒等汇总，sample pixels/workgroups与upload计数可累加；不按SPP/batch数增长Vec，不逐批写文件。
- 若需要分布，使用固定bin histogram且说明bucket误差；首版只给min/mean/max即可。没有全样本排序不能声称exact p95，更不能称GUI输入p95。
- encode None、slot/permit拒绝、submit失败、abandoned和device loss分别计次数；失败/未回调条目不混入completed时长。保持现有错误传播/取消，不为拿计时而等待额外GPU帧或重传未知submission。
- 保存计量状态的有限Host分配也要进入CPUDataOwner/现有报告预算；复用headless的argv/path/output字节上限与新文件publication，输出仍在 `/Volumes/App/codex`。
- 最后一次完成应先drain mailbox再生成报告；未完成测量不得写complete=true的成功报告。现有失败不发布成功performance JSON的行为可保持。

## 6. 最小可回退边界与验收建议

Core只增加batch metadata getter；Arena job加可选Host计量collector，headless把固定汇总加入既有performance report并注明范围。无需Shader/ABI/recipe作者字段、GpuWorkPriority量子或readback schedule变化；Runtime批次行为应保持。

先用已知fixture对照：initial upload与patch-only不计sampling；真实TraceTile像素计数等于SPP工作量，尾tile准确；readback单列；callback只记录一次；abandoned/submit拒绝不成功计时；pending sleep仅影响observed口径。CPU合成时刻测试与真实GPU回归分开。

批次大小实验需选择<=Background quantum的不同有效tile，图尺寸足以产生多个tile；记录实际每类count/范围、相同来源/镜头/seed/SPP/ABI以及pipeline冷暖状态。64²小图无法比较131072与262144请求值的不同大批次。

计量启用前后需核对PNG/Raw输出与既有采样prefix一致，报告额外Host开销单列。禁止从headless固定批次数据推导Native分屏/交互响应p95。

## 未验证部分

无新测试或GPU实测；没有callback派发平台差异、其它producer混合、timer开销及实际批次分布数字。该方案只确定可复用入口与计量合同，不证明哪种tile更快或满足实时预算。
