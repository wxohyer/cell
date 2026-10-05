# 设备资源域与双层预算

`DeviceResources` 显式拥有一个新请求的Instance/Device/Queue组合及DeviceBudget。
`RenderContext::new`接收新请求的owned Device/Queue；额外Context使用`from_device_resources`克隆同一域，
不能把raw wgpu handle再包装成第二个预算。已有消费者仍可取得同一`shared_device` Arc，用于跨目标身份校验。
不同wgpu Device不共享GPU对象；设备域的代次是进程内身份，不是项目持久ID。

## 生命周期

DeviceBudget对兼容PhysicalKey（内容digest + representation）准入，类/字节不一致的同key被拒绝。
设备物理账对同key计一次；每个Scene/Asset/Workbench消费者按自己的完整去重工作集收费。
同一场景的多视图应克隆其ConsumerLease，不能每个视图再注册新场景来绕开场景限额。
默认设备2GiB、单消费者1GiB，可显式配置；资源数、消费者数、在途帧与pin数量也有限额。

reserve同时预留设备与消费者责任，覆盖并发准备和旧新替换峰值。commit发布lease，失败/Drop回滚；
共享准备的其他消费者等待唯一创建者，创建者退出后可接管。PhysicalLease允许pool保留实际分配，同时退出某个场景的工作集。
lease必须与实际GPU对象同生命周期保留，不能仅申请数字后在分配仍活跃时提前丢弃。

每个encoder对应自己的FramePins，`submit_tracked`先登记这些pins，再提交同一command buffer，
通过`on_submitted_work_done`退休。没有全设备“下一次提交取走所有pin”的旁路。
未提交帧直接Drop释放；已提交记录即使丢失回执handle仍保守计费，直到completion或确认的terminal device loss。
宿主必须在仍有在途帧时继续queue/device poll；停止渲染不等于可以忽略完成回执。
`device_lost_callback`使域失效并退休终止帧，旧业务/pool仍持有的物理lease继续计费直到释放。
普通surface resize/lost不调用invalidate；普通Context析构也不保证触发device-lost回调。关闭Host时仍须poll至完成，或确认终端设备销毁后再invalidate。所有可能重入账本的lease销毁都在预算锁外。

## 分阶段覆盖

R09证明账本、域身份与真实GPU完成回调桥梁，尚未把原有所有create_buffer/create_texture纳入服务。
测试有一个先reserve再分配的实际buffer，并验证两个Context共享域及完成后退账；这不是显卡物理内存读数。
可计量分配按声明的字节收费；驱动内部缓存、对象隐藏分配及分配器余量不在精确字节内。

后续R10迁Mesh/Texture/FX/Gaussian分配，R11迁共享pipeline/studio与UI，R13迁动态/上传，R16迁view/Graph目标。
在最终覆盖审计前，DeviceBudgetStats仅表示已经纳管的分配，不能将其零值或上限称为整应用GPU内存已受控。
见[实施计划](../../docs/development/render-pipeline-integration-plan.md)与[进度](../../docs/development/render-pipeline-integration-progress.md)。


R13的队列上传、CPU准备许可、每帧额度与Host完成通知见[分帧资源上传](frame-resource-uploads.md)。
分帧速率与设备/消费者驻留预算是两层约束；只有已迁入服务的路径包含在对应计数中。

## 合作式离屏工作准入

Host 通过 `domain.shared(GpuWorkScheduler::default)` 使用每设备一份调度器。Interactive、Thumbnail、
Background 的持续等待按 4:1:1 轮转，同类 FIFO；当前只允许一个合作式离屏批次在途，UI 提交独立。
不同类的像素 quantum 有界，但材质、场景与反弹成本仍影响真实 GPU 时间。这不是 preemption。

`GpuWorkClient::try_acquire` 不阻塞。Host 把 permit 移入成功提交的 completion 或 map callback，
回执结束才 Drop；取消／暂停只 withdraw 尚未准入的请求。等待者必须设置 waker，surface-only
生产者在 Host 的 `gpu_surface_unavailable` 回调中撤回请求，以免隐藏窗口挡住离屏任务。
callback 和闭包析构均在调度锁外，避免取消／释放资源时重入死锁。

`has_submission_capacity` 表示有可用 tracked slot。缩略图不能要求整设备完全 idle；不满足 CPU、
上传、驻留或在途额度仍须返回推迟／明确错误。原有 GPU、UI、上传路径不被该准入全局串行化。
