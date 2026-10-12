# V06a.1 ResourceCache 同域准入基础交接

基线2c6190e3，源码只改editor/resources/src/resource_cache.rs。source-proof镜像/patch/SHA见
cache-source-proof-01/proof.json。本代理不GPU、不提交，Cargo窗口已释放。

## 真实入口及Owner

new_with_managed_admission为可选constructor，new/default仍None。一个opaque共享keeper只有
一个domain receipt，不建无界history Vec。真实leader先拿临时同域fullreservation，再local
preflight；local成功与globalcover成功均先于LRUcommit和调用producer。Ready/follower不另charge。
同步gate不跨await；预算仍由旧localcap/LRU与新同域cap各自独立权威。

keeper aggregate保守保留所有已准入value+scratch+typedcontrols，包含error/cancel/forceddrop/
evicted准备，直到cache/Inspection/Trace/retainedFailure的最后sameScope owner。
这避免依赖async future字段drop顺序。entry receipt与真实C0原子cover，不先refund，不P+C0双加；
fixed domaincontrol本来独立charge，caller P减它传cover，Domain snapshot显示真实保守金额。

## 失败与析构

global拒绝发生旧LRU前；local拒绝临时receipt在所有锁外drop。严格路径的Candidate/Victim/
ReadyEntry vectors事前有界且try_reserve_exact，实际ready取出后在cache/gate外drop，clear_unused
同样处理。取消完成的旧Ok payload、ReadGuard waiter/lastRawWaker也外移；strict waker clone/
retire不在flight锁中，唤醒前移出所有guard。None路径保留原即时退休/clone与stable sort。

## 计量

Domain只数字收费。constructor在Arc/cache/control创建前准入Self+实际keeperArc/control、
B6 tree/Flight/Waiter/proof wrapper及有界vectors。每producer含value/scratch、actual sizeofF
boxedfuture、ReadGuard/PreparedValue，以及按sealedMip已计非零header反推的Arc control上界。
vector小n最低cap4独立计算；Wake的whole/per-flight/FlightArcscan均有单独项。
strict候选按(tick,key)无heap全序排序，与原stabletick+BTree key序相同；None稳定sort原样。
settled_residency_upper仅加actualkeeper metadata一次，不把完整历史reserve冒充实际occupancy。

## CPU证据

cache-tests-02.log 47passed：原cache27、domain10、新增strictcache10。覆盖global/local拒绝
不动LRU、samekey一次、成功/evict保守hold、真实producer取消/强drop时金额仍活、
error/retry、entrycover失败/foreigndomain/最后scope、tinylimits1/2容量/LRU，以及lastRawWaker
析构重入try_lock。前轮45pass和编译日志保留。rustfmt/diffcheck通过。

## 实际范围

不实现Scene loader overload，也不把Loader11Missing变green。泛用ResourceCacheValue仍公开
裸Arc，cache最后drop后的payloadescape/Weak tail必须另证明；opaque caller/provider/executor/
waker/任意error heap、allocator/RSS仍排除。保守历史reserve可能在多次失败/eviction后
先到同域cap，这是基础策略而非提高原512Mi门。App依赖自己的TypedSource/owner/callerCap验证，
该crate不授完整ManagedSource或未来所有CPU分配资格。Native/Web/GPU由Root实际门负责。
