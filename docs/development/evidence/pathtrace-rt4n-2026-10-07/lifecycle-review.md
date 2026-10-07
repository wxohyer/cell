# M47 refit 增量复制生命周期审计

基线：`raytrace` / `def69b99`，开始时工作区干净。只读生产源码；未编译、运行测试或 GPU。

## 当前正式路径

- `render/src/pathtrace/tracer.rs:623`：PathTracer 持不可变 `Arc<PreparedScene>`，GPU scene buffers 在构造时一次准入；Compact4 3 段、Extended8 7 段。不存在通用 scene-use 在途 guard。
- `tracer.rs:1392`：`pin()`保留 pipeline、全部 scene buffer 和 accumulation 的资源租约，检查 device domain；FramePins 是预算/保活，不是数据读写 hazard fence。
- `tracer.rs:1404`：初次上传有有界 cursor，最多4MiB，先 reserve_dynamic_upload/report_cpu_prepared/Upload lease，然后 staging→scene copy；receipt 0等候、1才推进 uploaded、2丢弃不推进。最终 upload 确认之前不 dispatch。
- `tracer.rs:1302`：MR patch 保留 coalesced 请求；确认只删除与 receipt 同值的请求，较新请求保留；丢弃重试。最后一组 patch 可以在同一 encoder 后面采样，靠 queue 顺序保证，不要求先 callback。该条件比本次拟定 refit“全部确认后才采样”宽。
- `tracer.rs:928` / `894`：publication copy使用 back buffer；只有 completion=1、未取消、epoch/size匹配才 front/back swap。旧 completed front 保持独立。
- `tracer.rs:1837`：readback复制工作 accumulation，ticket冻结 epoch/size；MapGuard 在 encoder 未提交析构时写错误并唤醒，旧 epoch可只退役而不解码。
- `render/src/pathtrace/job.rs:23` / `421`：EncodedJobBatch 单在途，提交成功后 into_completion；callback置 COMPLETED/ready。Drop置 ABANDONED/ready，retire明确错误，不能伪作采样成功。
- `job.rs:182` / `269–319`：reset先排队；ready之前不应用，旧 readback先排空，旧 commit先退役，再清 tile/SPP并 tracer.reset。正常 Job 路径不会让旧完成推进新 epoch。
- `arena/raytrace/src/job.rs:181–225`：Host先 submit_tracked 成功，再注册 batch callback；回调完成 Core guard并释放合作式 permit。DeviceResources::submit_tracked 先接管 pins再 Queue submit，完成回调退款。

## 最小候选与准入

建议首版 `RenderJob::queue_instance_refit(candidate)`为公开入口，tracer推进接口保持内部。候选持当前基础 Arc及 CPU owner，只有 TLAS suffix、instances、lights、bounds/light_power和身份标量；不克隆 triangles/BLAS/texels/完整 packed records。

- candidate冻结 base identity、device generation、ABI、scene generation、固定origin、tlas_root、counts/offsets；完整 source ordinal TRS已验证，membership/拓扑/材质/解析灯不变。
- CPU所有者在候选分配前准入：候选最终数组、构造 scratch及Arc/owner开销；base Arc已经由既有owner负责，只重复计新数组，但旧/新 overlay重叠不能提前退账。不要让多次 refit形成无界 Arc候选链。
- GPU只增加有界 Upload staging租约；不新增常驻scene副本。每批同时受upload、CPU prepare、consumer/device预算和pin数限制；先分配/准入本批所有 staging与destination pins，再开始编码copy，避免中间失败留下未登记的半批状态。
- Compact4目标三段：`16*(record_offsets[0]+3*tlas_root)`后的48B/node suffix；`16*record_offsets[1]`后的160B/instance；`16*record_offsets[3]`后的80B/light。不能copy整个packed尾部，否则会覆盖已接受MR preview。
- Extended8对应 `scene_buffers[1]` node suffix、`[2]` instances、`[4]` lights；零light跳过0字节copy，既有80B minimum binding不改变。三角、材质、texels和BSDF LUT不上传。
- 同时更新有效CPU scene view的bounds/light_power；否则当前 `tracer.rs:1557/1607` uniform仍使用base旧bounds/proposal。初始upload若未完成，先完成base上传再refit，不能换upload来源却沿用旧cursor。

## 状态与丢弃策略

最小状态：旧场景运行 → candidate等待旧batch/readback退役 → frozen serial有界copy → 所有copy确认 → 一次安装overlay并reset新epoch → 新场景采样。

- 等待旧工作时cancel pending publication/denoise，继续退役back-buffer copy，保留旧front可resolve；工作accumulation、snapshot/image的“当前”资格应失效。
- Patching期间 `encode_batch`、`encode_readback`、`encode_publish` 和 denoised上传均不能读取/发布半新scene；输出-only resolve旧front可以继续。该门槛必须也在tracer入口检查，不能只由Job pump选择分支。
- 每个copy receipt绑定patch serial与冻结cursor；0等待，1只推进对应serial，2保留cursor并重试。最终确认之后才发布有效CPU view/scene_generation、epoch和tile/SPP reset；旧front metadata/tag不改。
- **原地跨提交copy没有自动回滚**：前几批已经成功，后一encoder丢弃时GPU scene已混合。轻量方案可继续同一冻结candidate直至完成，期间禁用所有工作scene读取；若允许取消返回旧scene，须在同一门槛下重传旧三段直到确认。另一方案是准入shadow目标并原子换bindgroup，代价是额外常驻副本。保留旧front不能替代scene回滚。
- 一旦任一chunk提交，不可直接切换下一候选/丢掉owner；新请求先coalesce等待当前serial完成，或实现明确rollback。device loss终止当前job，旧snapshot仍保留，重建走正式replacement device。

## 裸入口与旧 guard

`Job.tracer`公开；裸PathTracer的encode_batch/publish/readback公开。当前raw sample encoder没有统一登记在途receipt，所以PathTracer不能证明调用 refit 时没有此前编码但尚未提交的旧scene reader。仅查domain.has_pending_frames也遗漏未提交encoder，且会牵连无关UI消费者。

因此首版refit只经Job单在途通道接受；不要提供可以立即改GPUscene的任意裸tracer public refit API。若未来需要裸API，必须另有scene-use guard覆盖encoded/submitted/abandoned各阶段。

EncodedJobBatch目前所有batch共享一个ready AtomicBool，BatchCommit不含epoch。现有reset延迟规则使它安全；本次不能在旧guard还活着时直接清ready/pending_commit并启动新batch。建议commit冻结epoch、scene generation和batch serial；只接受当前serial outcome，旧callback不能设置新batch ready或推进新SPP。若要重叠，ready须按每batch outcome派生，而不是仅让旧closure写共享bool。

## 必要回归，尚未执行

1. 两ABI与empty lights：只三段变化，tri/BLAS/material MR/texels/LUT不变，新GPU遍历与refit snapshot一致。
2. upload未完成、sample在途、readback映射中接受refit：新scene不得抢跑，旧ticket不发布为新epoch。
3. 低upload预算分多批，分别丢弃首/中/末encoder：cursor不推进；已提交部分期间所有裸工作入口拒绝；恢复后一次新epoch且与fresh CPU candidate一致。
4. CPU/GPU预算或pins拒绝：候选/Upload退账、旧front保持；不能将失败copy当完成；device loss明确失效。
5. refit连续请求及同时MR patch/reset/resize：frozen serial不被换源，材质最新请求不覆盖，旧batch迟到完成不推进新tile/SPP。
6. patch过程中resolve旧front、完成后新完整sweep才换front；过期OIDN不能重新发布旧scene；Raw readback只在确认后恢复。

以上是源码生命周期结论和可实施边界，未证明任何本轮GPU、Native或性能结果。
