# 共享 CPU 资源

`ResourceCache` 是宿主注入的共享服务；`ProjectController` 把同一 Arc 交给 Scene、Model、Material、Effect 与缩略图读取器。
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

见[显示需求](static-scene-snapshot.md)、[实施计划](../../docs/development/render-pipeline-integration-plan.md)。
