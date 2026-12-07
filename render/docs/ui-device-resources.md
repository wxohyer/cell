# UI 与外部图像的设备资源记账

`UiMeshRenderer::with_consumer` 接收设备域内的工作台消费者；
`try_new_with_format` 创建工作台消费者。原来的 `new`/`new_with_format` 只保留失败时
panic 的兼容包装，也走同一设备预算。Host 应使用可失败入口并呈现原有 UI。

## 所有权与覆盖范围

| GPU 分配 | 记账范围 | 保活 |
| --- | --- | --- |
| UI glyph atlas / image atlas | 实际尺寸乘通道字节数；每个实际纹理独立计一次 | renderer 与对应提交 |
| UI vertex / index buffers | 实际容量，包含容量扩展余量 | renderer 与对应提交 |
| UI screen / wireframe uniforms | 实际 buffer 字节数 | renderer 与对应提交 |
| 2D grid uniform | 实际 buffer 字节数 | grid 与对应提交 |
| SVG compact geometry / gradient tables | 实际 vertex、index、paint、stop buffer 字节数 | vector cache 与准备提交 |
| SVG resolve / RGBA raster | 实际纹理尺寸乘 4 | PreparedVector Arc、cache 与提交 |
| SVG 4x MSAA scratch | 实际纹理尺寸乘 16 | 当前 scratch 与准备提交 |
| ExternalImage target | 按格式与目标尺寸计；一个物理 key | target Arc、registry、view 与提交 |
| UI 离屏目标 | 独立 `UiTargetPool` 统计；空间目标一并计入 mip 链 | target Arc、pool、消费视图与提交 |

设备总账与消费者工作集使用同一个分配租约；本地 LRU 和旧诊断计数仍提供各子系统的
逻辑驻留视图，不用于替代设备总账。纹理 view、bind group 不重复收取它们所引用的纹理
字节数。驱动内部 pipeline 编译、bind group 元数据、隐式 staging、内存页对齐开销并没有
可移植的精确字节查询，不冒充已计入这些 payload 字节数。

UI atlas 可由多个 CPU 图集消费者更新，但每个实际 GPU atlas 仍是单独分配。这里完成记账，
没有声明所有工作台窗口共享可变 atlas 或可变 mesh buffer。

## 准备失败与提交

正式 Host 使用 `prepare_frame(context, font, images, mesh)`。发生 atlas 变化时，它先保留旧纹理
和旧绑定，上传候选 atlas，再准备 mesh。任一后续预算失败均恢复原 atlas 的大小、revision、
绑定与原 painter plan。由于 mesh 使用归一化 UV，不能将新尺寸 atlas 与旧 mesh 混用；
atlas resize 必须同时提供对应 CPU 图集生成的 mesh。

候选 atlas 即使回滚，已提交的上传仍保留它的设备租约直到完成。Vertex/index 的两个增长
分配在写任何 buffer 前同时准入。SVG 的缺失几何、目标纹理与 MSAA 候选也先准入再分配。
局部的 cache 清理仅影响可重新生成的缓存，不改变当前绘制计划。

`try_update_font_atlas`、`try_update_image_atlas`、`try_upload_mesh` 是低层单项入口，只有
`prepare_frame` 提供跨 atlas/mesh 的失败恢复。空闲且 revision 相同的 atlas 不上传，未变化
的 vertex/index 不重复上传。变更 atlas 的候选上传使用全图，避免修改旧 UI 正在采样的像素；
其后可按帧代际复用闲置纹理优化，不能以破坏失败恢复为代价恢复原地写入。

`UiMeshRenderer::pin_frame` 必须用于任何编码后即将提交的 UI。独立的 `UiGridRenderer` 也需
`pin_frame`。UI 自己发起的 atlas、mesh、SVG、raster 上传使用设备域的 tracked submission。
队列饱和返回可重试的预算错误，Host 保持旧 UI，在提交退休后重试，不主动等待 GPU。
Host 仍负责设备轮询与退出 drain。

## 外部图像交接

`ExternalImageRegistry::with_consumer` 使用设备域与工作台消费者创建目标。目标持有原始分配
租约，因此替换/注销 registry 项不会让外部保留的旧 Arc 消失于总账。其它 managed registry
注册同一目标只增加自己的工作集绑定，不重复物理收费。

生产者视图调用 `ExternalImageTarget::bind_consumer` 并持有返回的租约，将同一目标计入视图
的工作集。生产提交 pin 该租约；UI 提交 pin registry 的消费绑定。两者引用同一物理 key。
目标 `pin_frame` 也可用于只需保活目标的提交。相同消费者多次引用同一目标只收取一次工作集。

仅接收 `Arc<Device>` 的旧 registry 构造器仍是显式未记账兼容路径。它创建的未记账目标不能
注册到 managed registry，以防通过旧 API 绕过设备准入；正式 Host 与预览生产者需共享同一
设备域。跨设备目标在创建采样 bind group 前被拒绝。

`UiTargetPool` 不占外部注册槽，但 UI 离屏纹理仍由同一设备预算与提交租约保活。
同帧目标由后续 pass 采样时须保留租约；编码、提交与 GPU 完成不是同一回执。
窗口分区、空间目标及整层合成的使用见[渲染说明](../README.md#二维容器离屏缓存)。

## Web Trace 管线准备

`PathTracer::prepare_pipeline` 只从实际 PreparedScene 派生设备／ABI／transport cache key，
返回不透明 `TracePipelinePreparation`；owner 不复制 Scene 或作者参数。Web 使用正式
`create_compute_pipeline_async`，Native 原构造器继续同步缓存路径。Shader、entry、constants、
layout 和 ABI 与原正式描述符相同，Web 构造 Job 时必须命中真实 Ready 管线，缺失不回退同步编译。

同一设备最多一个真实编译 Promise，其余既有20键使用固定有界队列；同键用
SharedGpuPool 的 Creation／Waiting／Resident reservation 共享一个 producer，最多64观察者。
等待期间不持 pool mutex 或 allocation transaction。Ready owner 持实际资源 Arc 与 consumer lease，
防止 Job 接手前被驱逐；队列仅持弱设备／cache 引用，owner／active future 保设备生存。

取消只撤回兴趣。尚未调用后端的 queued 工作可释放；已启动 Promise 继续排空，settle 后先销毁
不再需要的 GPU 对象，再释放 creation charge。成功与失败都推进串行队列；通知在状态发布和锁释放后
调用，Host 在安全点 poll，不靠 continuous redraw 等待编译。Cell 控制布局上界包含 owner、固定观察者
state、实际 Rust future、单记录 ledger／cache 元数据和4KiB错误文本；opaque compiler／driver／JS executor
及 HostWake capture 不在该上界内，不声明为完整显存或系统CPU内存覆盖。

Web 可在启用 `cell_pathtrace_pipeline` target 的 Debug 日志时观察正式准备生命周期，
默认关闭。每条消息以 `CELL_PATHTRACE_PIPELINE ` 开头，后接仅含数字与固定枚举的 JSON：
`Stage`（Creation／WaitingJoin／Resident）、`QueuePush`、`QueueFinish`、
`NativeCallBegin`／`NativeCallReturn` 及 reader 首次提交的 `ReadyLease`。
记录含现有 key index、cache／state／interest 地址和设备 budget generation；没有新业务
状态、公共诊断 getter、作者正文或日志缓冲。地址只在对应保留 span 内用于关联，不能作为
跨生命周期持久身份。队列前后 head／len 快照在锁内取得，输出均在所有该入口锁释放后。
Resident 已在 Stage 给出，重复 Pending poll 或 Ready 快速返回不刷日志。

`NativeCallBegin` 是 Render 调用侧、紧邻正式 async API 的边界；`NativeCallReturn` 是
真实 await 返回，仍须按原逻辑提交缓存。它们不宣称驱动物理编译开始／结束时刻。
证明 native Promise 已开始期间的 same-key join 或 FIFO 入队，还须与真实 WebGPU API
call／settle 观察对齐；queue.active 或 UI Preparing 单独不足以证明该区间。
只有一个实际等待项时，日志证明 FIFO 入队与接手，不外推为多个等待项的排序验收。

## 验证入口

- `external_image_composition`：原有 alpha、文字/图像 painter order、resize、跨设备回归；新增
  同目标多消费者单次物理收费、旧目标在途退休、跨 atlas/mesh 准备失败后像素不变与恢复。
- `ui::vector::tests::managed_vector_raster_allocations_remain_charged_through_retirement`：真实 GPU
  SVG/raster/geometry/MSAA 准备及输出 Arc 释放后提交退休前的总账；显式 ignored GPU 测试。
- `vector_composition`：原有 GPU 混合与几何复用回归。

这些测试入口不代表每个平台已经执行。Native 实测、Web 编译与浏览器运行必须分别报告。

2026-09-16 的本次 Native 验证：Apple M4 / Metal，外部图像组合 6/6、原有 vector/raster
像素组合 3/3、共享图集像素 1/1、managed SVG 预算 GPU 1/1、UI 单元测试 14 条通过（另 4 条显式 GPU 测试
默认忽略）。预算测试检查可复现的物理 key/消费者计数及实际渲染像素，不是系统显存采样。
