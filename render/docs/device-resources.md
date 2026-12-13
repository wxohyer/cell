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
见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)与[进度](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-progress.md)。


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

## CPU metadata：账本首阶段

`render::core::resource_budget` 提供 `DeviceBudget::cpu_metadata()`、
`FramePins::cpu_metadata()` 及各自的 `forecast_cpu_metadata`。它们描述既有 accounting owner
的受管 Rust 布局，不创建第二份GPU预算，也不反向依赖App/Arena。

当前查询区分 `inline_bytes`、`owned_heap_upper_bytes` 和 `transient_upper_bytes`。
内联值已经包含于父结构时不要再加；同一Ledger的Arc allocation按原owner计一次，不能按
Arc引用次数或DeviceBudget clone重复收费。generation是诊断值，不能代替实际owner身份去重。
ResourceInfo/GPU physical bytes、来源/图像payload、pool/registry/PathTracer的独立嵌套堆不在
此首阶段内。allocator、平台同步/runtime及wgpu/backend/driver私有分配也不冒充已知布局或RSS。

查询不创建临时BTree/Vec/payload，不upgrade弱引用，也不调用会分配统计树的旧 `stats()`。
这不是“任何平台首调用均零分配”：锁定Rust 1.100.1的macOS mutex可能在首次lock初始化私有Box。
纯CPU计数回归分别观察cold lock和steady query；后者无查询容器/负载分配。平台mutex私有堆
属于明确排除项，构造器没有为了该测试被改成预热。

BTree采用锁定Rust B=6的保守节点公式，按当前entry数估上界，不称作可查询的实际capacity。
即使len=0，也保留一个潜在空根；树header已在父值布局中，不再次加。Arc布局用两AtomicUsize
头与T的 `Layout::extend` / `pad_to_align`，覆盖高alignment，不假设简单头长相加足够。
所有加乘checked，溢出为 `ResourceBudgetError::Overflow`，不分配错误字符串。

### 提交与锁外退休

`FramePins::submit` move两棵pin树到FrameRecord；它们随后由DeviceBudget查询计入，不能再以
已消费的旧FramePins重复相加。丢弃receipt不解除submitted强lease，重复complete只有第一次成功。

完成或terminal invalidate移出active表时，内部 `RetiredFramePins` 在同一锁区间登记退休量并
接管真实树/强lease；在锁外先drop payload，再解除metadata退休量。批量invalidate还计被移出
的外层frames树（含空根上界）。因此active帧表为空不代表退休树已经消失。退休referent Arc
可保守重复形成upper，不能称为去重后精确值。guard的析构尾/调用栈不作为瞬时heap释放测量。

Metadata算术异常会留下明确的sticky overflow查询错误，但仍执行原pin/lease清理。
原物理准入、resource/consumer/frame/pin限额及三个普通Arc owner的Drop行为不变。

### 覆盖缺口与条件forecast

当前query只覆盖 **registered live records + explicit retiring frames**，并明确标记：

- caller持有的未提交FramePins，须按其独立owner查询/计入；当前new frame没有全局open数量cap。
- 外部 `WeakConsumerLease` 可在live consumer记录消失后继续保留控制块；live consumer数量不等于
  历史弱owner数量，不能用max_consumers自动界定它。
- 普通business lease的ConsumerBinding/ConsumerOwner/PhysicalAllocation析构会先移除表项，
  Arc allocation至完整Drop结束才释放；并发普通析构尾不是本query的完整覆盖。

`CpuMetadataWorkloadLimits` 必须显式声明未来physical/consumer/member/submitted/pin上界，并给出
`max_unsubmitted_frames`、`max_external_weak_consumer_owners`、`max_ordinary_owner_drop_chains`、
`max_retiring_frames` 和 `max_retiring_batches`。缺任一生命周期界限时，返回
`MissingBounds` 与 `footprint=None`；不是把缺失量填0。普通析构链上界保守纳入Binding、Owner、
Physical三份Arc布局，调用方必须控制至Arc Drop/deallocation尾结束。

界限齐全也仅返回 `CallerBounded`：调用方须在分配前通过原CPU账本保留该峰，并实际约束并发。
这些新metadata方法不执行该限制，默认GPU admission也不会因此限制open或retiring数量。
Retirement批次数应约束整个完成/invalidation析构调用的并发，不能只抄当前active帧数量。
过大的声明与checked overflow明确拒绝；当前空query不是未来分配许可，不能作为剩余额度。

首阶段不关闭整条CLI 512MiB CPU门。SharedGpuPool entry/eviction metadata、DeviceResources typed
registry、PathTracer/Job私有receipt/Vec/patch树及其余payload owner仍需独立组合；固定三个pipeline
key不代表这些量都已计入。该阶段验证为纯CPU，未据此声明新的GPU、Native或完整进程内存验收。

## 无分配的报告计数

`DeviceBudget::usage_summary()` 返回 `DeviceBudgetUsageSummary`，包含 `physical_bytes` 与
`submitted_frames`。两个数在同一个原账本锁内读取，保证这一观察点的一致性；不构造
`stats()` 使用的分类或 pin 集合树，不获得 lease、capacity 或新准入许可。既有
`submitted_frame_count()` 与 `has_pending_frames()` 继续用于只需要帧数的调用方。

摘要里的帧数只计 active submitted records；完成回执将记录移出后，实际退休 pins 仍可能
保活物理资源，因此可以出现 `submitted_frames=0` 且 `physical_bytes>0`。摘要不覆盖
open frames、全部 CPU owner 或历史生命周期，不能据此关闭上方的 MissingBounds。
回归覆盖真实资源准入、提交、锁外退休、物理释放、invalidate 与重复完成。

## 设备账本高水位

`DeviceBudget::peaks()` 返回本generation自创建以来的固定Copy高水位：declared physical／reserved／resident bytes、
unique resource count与submitted frame count。原authority锁内成功新physical reserve、resident commit、frame insert更新；
共享key不重复，失败准入不提高，释放／retire／invalidate保留历史。各字段独立，不得相加。
查询无新容器、clock、GPU调用或owner保活；现`arc_layout<Ledger>`自动计入新增40B固定State。
这些是managed声明charge（含reservation及全部live leases）的精确max，不是driverVRAM；
opaque0字节的backend成本仍未知。范围与原两ABI预算回归见
[RT0来源／峰值证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/pathtrace-rt0-source-peaks-2026-10-12/README.md)。
