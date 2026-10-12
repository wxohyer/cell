# RT4 pipeline 重用机会：独立只读审计

## 基线与结论

- 基线 `c4a09af2`，分支 `raytrace`，加当前 M40 Native ABI 控件 WIP；仓库已有修改全部保留。
- 只读 production、现有测试/运行日志与正式资源池文档；本轮未修改源码、未新增或运行测试/GPU/CUA。
- 当前每次 PathTracer 构造都创建相同ABI的shader/layout/compute pipeline；同设备重复构造有已运行路径证据。可以按设备域与ABI缓存 immutable bundle。
- 首段最小落点：每ABI一个trace bundle，共2个key；一个共用display shader/layout bundle，共1个key。resolve格式pipeline继续保留原per-tracer最后format缓存。
- 没有pipeline初始化计数或专门时间测量，不能从重复create API调用推导重复后端编译成本、启动收益或SPP吞吐收益。

## 1. 当前生产创建路径

`render/src/pathtrace/tracer.rs:755–810` 的 `new_with_abi` 每次执行：trace bind group layout、pipeline layout、integrator shader module、compute pipeline，随后创建同一个resolve shader与resolve bind group layout。没有device cache查询。

`encode_resolve_profile` (`tracer.rs:1780–1828`) 在本tracer无render pipeline或目标format变化时创建resolve pipeline。它只保留最后一个format，A→B→A会重复create；同一format的正常逐帧resolve已复用，不应描述成每帧编译。

`RenderJob::set_view/reset`、材质patch与PathTracer::resize继续复用同一tracer。因此相机/尺寸/普通材质调整已避开constructor，缓存收益主要出现在来源重建、ABI切换及多个job/tracer共享同device时。独立CLI进程的新DeviceResources不会命中另一个进程的缓存。

## 2. 实际重复证据的层次

1. 已运行 `/Volumes/App/codex/Cell-raytrace-qa/rt4h/controller-gpu.log` 显示两项controller GPU测试通过。
2. 其中 `app/buffer_abi_controls.rs` 的 `native_abi_reuses_prepared_and_rolls_back_material_failure_then_freezes_actual_abi` 先在同domain构造Extended8 candidate，之后故意使用非法material index令配置失败；再清空override，重新构造同ABI candidate。验证失败发生在构造完成之后；所以当前两次均实际调用相同ABI的GPU create入口。
3. 当前Native验收文档还记录同窗口8→4→8完成64SPP；`replace_buffer_abi`以同 `domain.clone()` 和prepared Arc新建candidate。它支持重复初始化路径存在，但没有直接pipeline计数。

这些是重复 **API创建路径** 的证据，不是GPU driver内部未复用编译缓存的证明。`cache:None`也不能证明驱动没有内部缓存。本段不要引入依赖可选wgpu PipelineCache特性的跨进程二进制缓存。

## 3. 已有正式入口

- `render/src/core/device_resources.rs:66–80` 的 `domain.shared<T>` 提供每设备唯一typed service，在registry锁外初始化；返回值不可捕获该domain Arc，避免 `domain→service→domain` 强循环。
- `render/src/core/shared_gpu_pool.rs` 的 `SharedGpuPool<T>` 已提供typed PhysicalKey、reserve/acquire、consumer lease、physical lease、LRU回收、创建去重和stats。
- `render/src/three_d/auxiliary.rs` 与 `render/src/effects/auxiliary.rs` 已用 `domain.shared + SharedGpuPool` 管理layout/shader/pipeline辅助，`ResourceClass::PipelineAuxiliary`、bytes=0表示driver尺寸未知。
- 普通 `OnceLock<Arc<PipelineBundle>>`可以作为service内部初始化细节，但不能替代正式pool与lease记账，不能形成另一套长期GPU cache。

建议 `domain.shared(|| PathtraceAuxiliary::new(domain.budget().clone()))`，service只持budget和typed pool。factory可短暂借device创建，结果只包含wgpu immutable handles。每个tracer保留acquire得到的resource Arc及consumer lease，encode时将匹配lease加入FramePins；不要只clone底层handle后丢记账owner。

## 4. cache身份

| 对象 | 必须区分 | 不作为key |
| --- | --- | --- |
| trace bundle | DeviceResources域、Compact4/Extended8、实际shader bytes、binding/layout ABI版本、entry及compilation options | PreparedScene/source、camera、SPP、seed、尺寸、sampling/normal/mask运行时选择、输出format |
| display support | DeviceResources域、resolve shader bytes、uniform/Pixel与binding/layout ABI版本 | trace ABI、scene、EV/display-profile运行时选择、尺寸、输出format |
| 未来resolve render pipeline | 上述display身份，加TextureFormat、固定blend/sample/vertex/entry等descriptor | camera/SPP、输出尺寸 |

设备身份由domain-local service隔离，不能使用裸wgpu handle ID、adapter名称或全局静态cache跨域共享。trace layout必须与对应compute pipeline作为同一bundle取得；Compact4与Extended8不能混配。

首段3个编译时固定key有界。若实际shader/descriptor以后可动态变化，应更新key或重新讨论容量；不让任意字符串profile产生无界entries。纯初始化缓存不改变canonical buffers/shader指令/recipe语义，不要求为此重新定义作者参数。

## 5. 预算、失败候选与生命周期

- 3个pool entry均以PipelineAuxiliary、bytes0准入；0不是零GPU成本，也不是RSS上界。资源条目数和consumer claim仍参与设备预算。每tracer预计取得trace+display两份claim，而物理创建按域去重。
- scene buffers、Pixel、front/back、staging仍各自分配与pin；pipeline重用不能把来源上传误当作已完成，不能复用另一个job的bind group或可变材质buffer。
- pool保持未引用的warm entry，才能给ABI来回切换及来源重建命中。不要在每次tracer析构时clear_unused全清；有限key及正式资源压力回收可以维持有界留存。
- **失败material candidate的回滚口径需调整：**candidate取得cache entry后，后续非法patch会使candidate drop。其consumer leases与私有scene/view/upload资源应返还；已成功提交到pool的immutable物理entry可有意留存。
- 因而不能要求device资源总stats每个字段全部回到候选前：新trace ABI可能留下1个bytes0的PipelineAuxiliary entry。应断言旧job/source/image未变、candidate私有payload/claim无残留、新增physical留存仅属于有限cache，下一次同ABIhits且allocations不再增长。
- 未被选中的active/in-flight资源由lease与pins保活；SharedGpuPool只有在Arc和physical lease均可回收时才清理。GPU对象销毁应先于physical记账释放，现有SharedGpuResource已按字段顺序落实。

## 6. device loss

`DeviceResources::new`注册loss callback使DeviceBudget失效；新实际device得到新domain/service。SharedGpuPool的peek/acquire/reservation验证预算有效性；不能绕过acquire直接拿以前peek的handle使用。

缓存只服务同域。terminal loss后不应在旧域自动重新创建或继续返回“可用”pipeline；错误应促使Host建立新domain并重新取得bundle。正常surface resize/lost不等于terminal device loss，不能清空整个设备pool作为resize措施。

pool initializer不得持有domain Arc或执行GPU poll/await；factory沿用正式pool的bounded GPU创建合同。创建失败不提交新entry，旧active/unselected缓存保持；设备在创建后失效的reservation rollback已有核心测试覆盖机制，路径接入后还需实际验证。

## 7. 可回退落点与验收范围

新增私有 `render/src/pathtrace/pipeline.rs`，接 `mod.rs`；tracer仅把immutable trace/display对象改成有lease的共享bundle，并在pin入口补对应pins。scene上传、Pixel、patch、Job控制、resolve最后format缓存保持原逻辑。该初始化边界可独立回退，不把它和BVH、shader算法或scene GPU payload共享合并。

建议暴露正式pool的committed allocations/hits：同domain同ABI第二构造trace allocations不增；4→8→4最多2个trace entry；display只有1个entry；新domain独立创建；设备4仍在取得Extended bundle前拒绝。区分bundle allocation计数、shader/layout对象数和driver编译时间。

还需接入后验证：租约不足失败旧job保留、非法material candidate的consumer退款/physical留存、在途pin阻止回收、device-loss拒绝、两ABI输出等价、Native同device重复初始化时长。上述均是后续验收建议，本轮没有运行。

## 未验证部分

实际pipeline初始化时间、driver内部缓存/内存、缓存命中后的构造耗时、首帧输入延迟、并发factory及Native/Web设备loss尚未实测。现有M40 PNG/回放证据不证明缓存后的性能收益。此次只支持缓存边界与正式资源入口选择。
