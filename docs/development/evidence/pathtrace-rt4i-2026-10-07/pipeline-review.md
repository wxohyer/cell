# RT4i 共享 pipeline 候选：独立只读复核

## 基线与结论

- 基线 `e8edbda7`，加当前 `pipelines.rs/tracer.rs/mod.rs` WIP；已有timing测试文件未执行或修改。
- 只读复核生产候选、DeviceResources、SharedGpuPool和相关预算实现；唯一写入为本报告。
- **未发现确定的新增consumer/physical/pin、domain环或当前key错配问题。** 范围符合2个trace+1个display有界key，未引入format LRU。
- 未编译、运行测试/GPU/CUA。下面是源码判断，不是运行验收或性能结论。

## 1. 设备域与key

`pipelines.rs:20–67` 的PipelineCache持有两份SharedGpuPool、三枚PhysicalKey；pool持有DeviceBudget，没有DeviceResources/另一个service的Arc。`tracer.rs:752–754` 用domain.shared构建，closure借domain只用于立即提取budget，不存入cache结果；未形成domain→service→domain环。

三key为：trace Compact4 family0、Extended8 family1、display family2；digest是对应完整source的SHA256，representation带 `cell.pathtrace.pipeline.v1` 和family。当前mod.rs的shader_sources_for_abi与用于key的const对应一致。

当前trace descriptor的storage4/8分支与family一致；layout、compute pipeline在同bundle创建并取得。entry `trace_main`、Default compilation options、uniform/storage布局等都是固定实现，由representation版本约束。未来若Rust descriptor变更而WGSL不变，必须更新该版本；本轮没有这种动态descriptor变体或已确认key碰撞。

display support的shader、fragment bind layout及pipeline layout不依赖trace ABI或输出format，单一key成立。format-specific render pipeline仍为各tracer最后format缓存；每次创建都使用同一display bundle的pipeline layout和shader，不会把不同ABI的compute layout用于resolve。

## 2. consumer / physical / handles

`tracer.rs:756–764` 在allocation_transaction内分别取得trace/display的SharedGpuAcquire。tracer保留整个acquire，包含resource Arc、consumer ResourceLease和created状态；没有只clone裸handle然后丢失physical owner。

compute bind group采用 `trace.resource.layout`，pass采用 `trace.resource.pipeline`；两者来自同一acquire。resolve bind group、shader和pipeline_layout同样引用 `display.resource`，GPU handle未从该cache逃逸到不受owner约束的全局缓存。

SharedGpuResource在销毁GPU value之后释放physical lease；SharedGpuPool的reclaimable要求resource没有外部Arc且physical exclusive。tracer引用与在途FramePins均阻止错误回收。每个bundle是一次逻辑PipelineAuxiliary allocation，不是每个底层wgpu handle各自一条精确GPU物理字节记录。

`ResourceInfo { class:PipelineAuxiliary, bytes:0 }` 与现有静态renderer入口一致：计资源条目/consumer claim，driver字节未知。三key限制cache对象数量；不能把stats.bytes=0当作零driver成本或整个GPU内存上界。

## 3. pin接线

- `tracer.rs:1392–1402` 在同domain检查之后pin `trace.lease`，再pin每个scene buffer与Pixel；encode_batch在上传和dispatch之前调用此入口。
- encode_readback复用同pin入口，保守地保留trace资源；没有漏pin，但这一copy路径不实际执行compute pipeline。
- `encode_resolve_profile`在使用display shader/layout/format pipeline前pin `display.lease`与presentation_front；其uniform也有既有upload lease。
- publication/denoise的纯buffer copy路径继续pin所用buffer，不执行trace/display pipeline，因此不必额外pin这两者。
- format-specific resolve pipeline仍按原per-tracer ownership持有，未被纳入新长期cache；本轮不能把它称为已迁入SharedGpuPool。新增cached handles均有匹配的acquire owner与提交pin。

## 4. Result与构造回滚

constructor仍先分配私有scene/Pixel/front/back，再取得shared bundles。trace.acquire失败时局部GPU buffers、consumer及reservation按RAII释放；display.acquire失败时本次trace consumer lease也释放。

如果trace已成功提交到pool而display随后失败，trace的physical warm entry可以留存。这符合本段有意保留的缓存语义；全device.stats不必完全回到失败前。后续非法material patch导致candidate失败同理：private payload与candidate claims返还，缓存physical entry有意保持，旧job与source不应被覆盖。

SharedGpuPool的cache hit也先reserve/try_commit，不绕过consumer/device预算；unsatisfiable admission返回Err，旧active/unselected缓存仍保留。factory后DeviceBudget失效时try_commit返回Err，候选GPU value在释放reservation前销毁；核心已有此rollback源码和既有回归机制，本轮未运行。

**Result口径：**当前factory在wgpu create之后返回Ok；返回类型ResourceBudgetError覆盖reserve/acquire/commit，不包含异步shader validation结果。故 `trace()`/`display()` 返回Ok不能独立证明GPU验证通过。静态sources/descriptor当前可核对，未确认由此导致的非法cache entry实际案例；验收仍需device error scope捕获首次真实创建，不能将pool committed allocation计数替代validation结果。

## 5. 设备失效与生命周期

domain.new注册loss callback失效DeviceBudget；pool.reserve/try_commit及FramePins的budget有效性检查会拒绝旧域使用。新实际device拥有新的DeviceResources和typed service；没有通过adapter名、裸handle ID或global OnceLock跨域复用。

正常resize不替换immutable bundle，也不清除device pool；actual ABI保持。cache keys固定只有三项，空闲条目可以存活到domain/service释放或正式资源压力回收，未引入无界format key。

cache方法虽然接收borrowed Device和consumer，但当前唯一生产调用均来自同一domain的device/consumer。在这些调用点没有发现传错device或逃逸callback持有domain的路径。

## 必须由主代理运行的验收

1. 同device同ABI重复构造命中：trace allocations不增长；4→8→4最多两trace entry，display只有一项；新domain独立创建。
2. 捕获首个factory的GPU validation，确认source/descriptor合法；区分cache hit、committed creations与driver编译耗时。
3. display admission失败和非法material candidate：旧状态保留、private buffers/consumer claims退款；physical warm entry允许留存，后续hit。
4. 在途pins阻止physical回收；terminal device loss拒绝旧域，替换device新建bundle。
5. Compact4/Extended8输出、resize与material patch既有合同不变；resolve格式仍为原策略。

以上未在本轮执行。没有新增测试或源码修改；未验证Native/Web实际loss、并发创建、driver字节和缓存收益。当前结论仅支持这份候选的静态接线完整性。
