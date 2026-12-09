# 共享 CPU 资源

[`editor_resources::resource_cache::ResourceCache`](../../../resources/src/resource_cache.rs)
是宿主注入的共享服务；`ProjectController` 把同一 Arc 交给 Scene、Model、Material、Effect 与缩略图读取器。
`load_with_cache` 仍先经 ProjectSession 授权完整descriptor/manifest、冻结精确引用，准备后再次核对根与版本。
命中缓存不授予访问权限，也不掩盖调用方传入的污染previous块。

Raw 以已校验digest计费；Geometry/Mips以规范内容与布局指纹计费，不能只按AssetId。
`VerifiedPrimitive`、`VerifiedTextureMips`只能由规范decoder构造，字段不可变；正式render source返回这些对象，
renderer再次核对当前descriptor的指纹。基础RGBA、几何和decoded Arc可以跨快照共享；材质/颜色空间解释仍属于使用方。

准备先预留输出与scratch，在锁外执行。有界single-flight合并同一key；等待者可以独立取消。
leader仅token取消而另有等待者时，继续完成原producer；最后消费者取消才取消共享context，producer退出后释放预留。
宿主每轮异步调度调用`wake_cancelled_waiters`，不依赖自唤醒忙循环。强制Drop整个leader Future属于异常生命周期，
会回滚并唤醒其他等待者重新选举producer；这种情况不承诺仍只读取一次。取消中的旧producer尚未退出时，新请求得到Busy。

默认预算raw768MiB、decoded768MiB、scratch128MiB、总计1024MiB；Editor宿主显式将总计设为1536MiB。
总计包含已驻留数据、准备输出预留和scratch；这些是可计量分配负载，不是进程RSS或分配器隐藏开销。
producer必须遵守声明额度；普通RGBA读转换按块预留scratch，规范解码使用输出预算与保守容量预留。
失败、错误类型/指纹及超额输出不会留成功entry；无用缓存按LRU退租，有消费者的值不能被淘汰。
单mip Arc或geometry decoded Arc继续被使用时，整个entry仍保守计费；所有权释放后可clear_unused。
Snapshot的PreparedResources与SceneEffects保活服务，避免服务先消失而已返回的数据还在视图中使用。

显示需求集合决定要解码哪些Texture，Blob恰好因另一张贴图驻留不等于被请求；同Blob异布局有独立回归。
规范Mesh/Texture的Scene/Model/Material/Thumbnail、FX资源准备和Picker复用已验证结果。Gaussian源数据共池另在R10b接入。程序生成的地面/球体保留规范decoder fallback，
Picker的独立BVH/转换缓存仍按其已有预算计费。GPU上传、GPU共享、GPU在途峰值由后续设备资源服务管理，不属于本服务。

见[显示需求](static-scene-snapshot.md)、[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)。

`PreparedResources::from_verified` 只聚合已由规范 decoder 密封的 primitive/mip 对象，供离线或
procedural 来源使用；不执行 IO、解码或授权。查询仍对 descriptor fingerprint，不能伪造 seal。
若输入来自 ResourceCache，宿主必须同时通过 `cache` 字段保留计费 owner；普通离线值没有共享缓存账。

## Raw 内容证明与重复校验

`VerifiedBlob::verify` 必须实际执行内容 hash 才能构造证明；内部保留原始不可变 Arc，
没有公开的“已验证”布尔捷径。相同指针只在原分配仍由证明持有时才可匹配；
`Arc::make_mut` 会产生新分配，不能继承旧证明。缓存仍返回原有 `ResourceCacheValue::Raw`。

Raw entry 内部持有数据 Arc 和证明 Arc；淘汰只忽略这两个内部引用。外部只保留证明、
没有保留普通 bytes Arc 时，原分配仍保持计费，直到最后消费者释放。证明不复制 payload。
缓存 key 只证明内容身份，不授予 Project 权限或保证某种 typed 解释合法。

读取器先核对端口返回的 Project、Revision、Asset、role、长度以及 descriptor 的 blob ID，
再执行一次内容 hash，并将同一证明传给 cache 和 descriptor/role 校验。缓存命中复用其强 Arc
内容证明，避免重新扫描大贴图；Model 的 bounds、indices、joints 等 typed 用途仍逐 descriptor/role 检查。
同一次调用中 previous 已按当前 descriptor/role 检查且缓存返回同一 Arc 时，不再重复 typed 扫描。
previous 是调用方输入：只要它换成另一个分配，即使缓存已有正确数据，也必须先验证它，不能隐藏污染。
无 cache 的跨 batch 旧块仍重新检查，不宣称获得跨 batch 的证明复用。

`SceneSnapshotStats.payload_content_hashes/payload_content_hash_bytes` 记录读取器执行的 payload hash，
`payload_role_validations` 记录读取器的 typed/role 校验调用；`ResourceCacheStats.raw_content_hashes`
另记普通 raw producer 未提供证明时缓存自身的校验。错误内容的 hash 工作也计入读取器计数。
这些计数不包含 header hash、Project 端口自身的完整性检查和独立 canonical decoder 校验。
本优化把读取器/producer/cache/outer 链的首次 payload hash 从四次降为一次，warm 命中为零；
并未宣称整个系统首次加载只做一次 hash，也没有跨 load 缓存 Model typed 校验结论。

内容身份正确但某个 Model typed 用途非法时，该调用者仍失败；已验证的 Raw 可保留给另一个合法用途。
缓存 producer 自身失败、身份错误或超预算仍回滚。现有每次 header 授权、最终根/版本复核不变。

Model typed 校验不能用 `VerifiedPrimitive` 的缓存命中代替：现有 primitive fingerprint
包含 primitive 和引用 blocks，而 typed 校验还依赖当前 skeleton joint count 等上下文。
本次保持每个当前 descriptor/role 的 typed 检查；未来缓存 typed 结论必须把完整验证上下文
纳入 key。Renderer/procedural 对 sealed 几何聚合的使用仍须核对当前 Model 上下文，
内容 hash、decoded fingerprint 都不是授权凭据。

渐进 `SceneLoadPlan::step` 在每个 batch 中，从原任务队列持有的不可变 Arc 文档建立借用表，
只为实际处理到的 resource 懒建一次 `ValidatedAssetDocument`，随后各 blob 复用该 metadata/
ModelBlobUses 证明。替换任务队列前释放所有借用，不使用裸地址或跨释放后的对象身份。
`SceneLoadProgress.payload_metadata_validations` 记录本 batch 实际构建次数；小 batch 不会预校验整队列。
每 batch 的 header 重授权和每个 blob 当前 descriptor/role 的 typed 内容检查仍保留。

本次只读 Engine 测量与完整验证口径见[性能证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/payload-proof-performance.md)：
最终同二进制首次 CPU 快照 7.237 秒、第二次 1.944 秒，后者零 payload IO/零新增 decode；
这不是 GPU 首帧，尚未达到 0.1 秒。
