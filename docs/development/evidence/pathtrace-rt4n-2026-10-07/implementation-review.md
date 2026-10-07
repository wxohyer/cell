# M47 已落盘 refit 实现第二次只读审查

基线：`def69b99` 上的 WIP，2026-10-07。范围：tracer/instance_refit.rs、tracer.rs、job.rs、Arena cpu_prepare.rs。未修改源码、运行测试或启动 GPU。主代理在审查期间修复了两处已报告缺口，以下结论已复读修复后的源码。

**结论：两项确定缺口已在当前 WIP 修复；修复后未发现新的确定阻断。** 这不是测试通过或 Native/异步 worker 接入的结论。

## 审查中发现并复读的修复

1. **初始上传的后段失败可能留下无回执旧 encoder。** 原 advance_upload 在整个 buffer 循环结束后才记录 receipt/scene-use；前段已编码而后段准入失败时，保留的旧 encoder 可迟到覆盖 refit 数据。当前实现已移到每个已编码 span 后立即安装 receipt 和 scene-use guard，后续 Err 不再遗失前段等待条件。仍需实际覆盖“后 span Err、原 encoder 延迟提交/丢弃”的回归。
2. **部分 refit 期间 snapshot/cancel 会触发 readback gate Err。** 原 Job 不先处理 pending refit，直接进入 snapshot readback。当前实现 pending refit 优先调用专用 preparation；paused/cancel 时返回预期等待；refit_snapshot_deferred 延后快照直到第一个新完整 sweep 确认，避免 pending-refit Err 和新 epoch 的 0 SPP 读回。

## 协议与所有权核对

| 项目 | 当前源码判断 |
| --- | --- |
| 同一 base | queue 先检查设备有效性及 `Arc::ptr_eq(self.scene, candidate.base_scene())`；不同 PreparedScene 的候选不能因 digest 相同而混用。 |
| 单 pending / serial | 每次替换 pending 使用新 serial、cursor 从 0 开始，保留旧 receipt。旧 receipt 未完成时返回等待；完成后只有 serial 相同才推进当前 cursor，旧 serial 不推进新候选。 |
| 部分上传 supersede | 与 pending 不同的新候选必须完整覆盖三段，不能只上传旧 cursor 后半段；候选等于旧 active、但 pending 已部分写入时也会重新覆盖。已有部分 GPU copy 不称为 rollback。 |
| 每 span receipt | 每个实际 copy 后立即挂其 end/serial/state。后 span 的分配或 pin 失败仍保留此前已编码段的 receipt。多段在同一 encoder 中时，最后 receipt 的完成代表该 encoder 中此前所有 copy 已执行；各 closure 保留候选 Arc。 |
| 丢弃 encoder | UploadGuard 将未完成回执标记 abandoned，cursor 不前进，后续可重新编码当前段；SceneUseGuard 在 closure 丢弃时减计数。未提交但仍被调用者保留的 encoder 继续阻止 refit，是预期等待。 |
| active / reset | refit 状态机仅在最新候选全部字节回执确认后替换 active 并执行最终 tracer.reset，而且该次 preparation 返回不采样。Job 原有 deferred view reset 可先退休旧批次并清零计数，但不会据此宣称 refit 已上传或已呈现。 |
| 旧 scene/accum 使用 | sampling、publication copy、readback copy、denoise upload、材质 patch、initial upload 均挂 scene_uses AtomicU64 guard。advance_instance_refit 在旧使用未 completion/drop 前不修改场景数据，也不接受新 active。裸 job.tracer 入口不再仅依赖 Job.ready。 |
| pending 时入口门槛 | encode_batch 先完成初始化/refit，才进入材质与采样；publish 返回等待；readback/queue_denoised 明确拒绝；denoise encode 返回等待。Job 现在预先协调这些门槛，不把正常 pending 当作错误。 |
| 旧 front resolve | presentation_front 的显示 resolve 不读取被 patch 的 scene/accum 数据，可继续显示已完成旧图；未把该旧图的存在当成新 refit 完成。 |
| 旧批次/读回 | Job 先退休已有 batch；reset_pending 下旧 readback 不解码为新 image，然后重置 tile/SPP。旧完整 sweep 的回执在 reset_pending 时不会误清 refit_snapshot_deferred。 |
| 请求 fence | 新 InstanceRefitRequest 绑定 exact Job 的 Weak owner 和单调 generation；新 begin、同步成功 set、reset、cancel 使旧请求失效，accepted apply 消耗 ticket。wrong-base 在 generation 写入前返回错误，不消耗原有效请求。该 fence 与 GPU 上传 receipt serial 职责独立。 |

## pause / snapshot / deferred 的静态状态推演

- pending refit + paused/cancelled：needs_encode=false，直接 encode_next 也返回 None，保留旧 front；不是内部死锁，也不自动替用户恢复采样。
- 恢复 paused，或通过显式 reset 退出 cancelled：在有效 `target_spp >= 1`、调用方持续退休批次/回执且提供资源额度时，先继续 pending upload，再进入新 epoch 采样。
- 上传完成而新完整 sweep 尚未确认：deferred 仍为 true，snapshot 不抢先读 0 SPP；running 分支仍能编码采样。
- 第一轮新完整 sweep 的有效回执将 deferred 清为 false；随后 snapshot/readback 可推进。此逻辑未发现自行阻断恢复路径。
- 调用者永不提交/丢弃旧 encoder、持续暂停/取消、不给预算或不轮询 completion，都会保持等待；不能将这些外部停滞解释为协议已完成。

## Host CPU 准入

`prepare_instance_refit_with_budget` 先以独立 `reserve(0) + bind_arc(base, base_retained + header)` 验证同 ledger 登记；随后仅 reserve 候选增量峰值+header。reservation 先声明，候选 Arc 后声明；core 返回后再检查取消、计量并 bind 候选。失败时先析构候选，再退剩余额度；成功只保留候选直接 retained+header，base 由候选 Arc 保活其既有 keeper，没有重复计费。

## 未验证范围

- 所有上述结论来自源码及状态推演；实际 span Err、旧 serial 晚到、unsubmitted encoder、cancel/resume、device loss、预算退款和输出等价仍需主代理测试。
- 当前 GPU apply 是同步 API。请求 fence 已有源码，但异步 CPU worker 与正式 Host 请求生命周期未接入，不能声称已完成该集成。
- completion receipt 是队列完成观察；不等价于屏幕显示或将未知 GPU 错误结果自动视为成功。部分写入后失败应保持 gated/恢复或重建，不能描述为恢复了原 GPU 数据。

## 复读时文件 SHA-256

- `render/src/pathtrace/tracer/instance_refit.rs`: `d93ef177102ebd8c63be3276dce9b6fa09da3f0df2c53c347c58426f9d771e8e`
- `render/src/pathtrace/tracer.rs`: `cf82d34a5c2fdca0b0637649a3ea863d6133c44eb36d056584586cb2d8349684`
- `render/src/pathtrace/job.rs`: `58c891a0ebbf99315bc1dd1a5fa182ef6e9e7d8969bdd05270727ab399dae432`
- `arena/raytrace/src/cpu_prepare.rs`: `10b5fcee771f7e7ebcefbfe94929b0a0164f682f16b2618cd8385a4f58098ef5`
