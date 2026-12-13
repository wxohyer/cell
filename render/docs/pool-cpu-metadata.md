# SharedGpuPool CPU metadata

本片沿用 [DeviceBudget metadata](device-resources.md) 的 `CpuMetadataFootprint`，
描述已有 `SharedGpuPool<T>` owner 的受管 Rust 布局。它没有添加 CPU admission lease，
也没有改变现有 GPU 准入、驱逐排序、八次串行重试或资源保活规则。
实现位于 [shared_gpu_pool.rs](../src/core/shared_gpu_pool.rs) 与
[cpu_metadata.rs](../src/core/shared_gpu_pool/cpu_metadata.rs)。

## 不可变的嵌套知识

旧 `acquire`、`acquire_reserved` 和内部 `adopt_existing` 继续可用，其创建值默认记录
`ImmutableNestedCpuMetadata::Unknown`。新增的 `acquire_with_cpu_metadata`、
`acquire_reserved_with_cpu_metadata` 由原创建 factory 返回 `PoolValue<T>`：

- `PoolValue::unknown(value)` 保留未知嵌套堆。
- `PoolValue::with_owned_metadata_upper(value, bytes)` 声明 T 直接拥有的受管 metadata 堆上界。
  该声明必须覆盖 T 的整个生命期，包括内部可变行为与析构期间的暂存；不能仅填当前 len。

没有新增查询 callback，也不在 pool 锁内遍历任意 T。factory 仍按原路径在 pool 锁内执行，
其创建、失败和未执行闭包的析构峰由调用方另行声明。cache hit 不执行新 factory，也不升级
已经缓存的 Unknown。内部 adopt 也有相应的 `PoolValue` 入口，仍验证原设备域与物理身份。

`sizeof(T)` 只在 `Arc<SharedGpuResource<T>>` 中计一次；Vec/String header 已包含于 T，
对应 capacity 的 heap 才属于嵌套量。共享 Arc referent 和数据 payload 由其原 owner 单独负责，
不能沿 Arc 递归累加。`ResourceInfo.bytes` 是 GPU 物理逻辑量，绝不用于推导 CPU metadata。
PhysicalLease 句柄属于值内联布局，其 PhysicalAllocation referent 由 DeviceBudget 负责。
wgpu handle 的 Rust 内联可计，不代表 driver/shader compiler 的内部内存已知。

## 当前查询的范围

`SharedGpuPool::cpu_metadata()` 返回：

| 字段 | 范围 |
|---|---|
| `direct.inline_bytes` | pool 本身，含 Mutex、树 header、计数与句柄 |
| `direct.owned_heap_upper_bytes` | 当前 entries 树节点保守上界及各 resource Arc allocation |
| `direct.transient_upper_bytes` | 已登记、仍由真实退休 owner 持有的直接布局 |
| `known_registered_nested_upper_bytes` | 当前已知的 T 嵌套声明之和 |
| `unknown_registered_nested_values` | Unknown 的当前值数量 |
| `retiring` | 真实退休批次、entry 数、aggregate Vec capacity、直接量、已知嵌套量和未知数量 |
| `registered_and_retiring_upper` | 仅当这一 owner 子集没有 Unknown 时为 Some |

该查询不创建临时 Vec/BTree、不 clone/upgrade resource Arc、不调用旧 `budget.stats()`。
平台 mutex 首次初始化可能分配私有存储，因此不声称所有平台的首次调用零分配。
allocator、平台同步/runtime、backend/driver 内部始终是明确排除项，结果不是 RSS。
BTree 使用锁定 Rust 1.100.1 的 B=6 保守节点公式，包含 len=0 时的潜在空根；它不是实测 capacity。
Arc 采用两个 AtomicUsize 头和 `Layout::extend` / `pad_to_align`，覆盖高 alignment。
所有加乘检查 overflow。

`SharedGpuResource::cpu_metadata()` 可供持有原 resource 的外部调用方查询其单份 Arc 与
不可变嵌套声明。多个 Arc alias 不应重复计其 allocation。pool query 不枚举外部所有者，
Some 只描述 registered + explicit retiring 子集，不代表完整生命周期或未来分配许可。

## 真实退休与析构顺序

clear_unused 和压力驱逐均将真实 removed `Vec<Entry<T>>` 移入 `RetiredPoolEntries`。
同一 pool 锁区间内登记其实际 capacity、强 resource allocation 和已知/未知嵌套量；随后
释放锁，先销毁实际 entries，再扣除退休量。T 的 Drop 可以重入 pool 查询；此时 entries 树
可以为空，而退休 owner 及 PhysicalLease 仍然存在。value-before-physical 字段析构顺序保留。

Metadata overflow 设置 sticky 查询错误，但不阻断 T/PhysicalLease 的原清理。
若任意 T::drop panic，本片不拦截 panic；退休计数可能保守残留，不会提前宣称释放。
退休 guard 的析构尾与调用栈不作为精确堆释放时刻测量。

构建 removed Vec、keys 的 IntoIter、候选 available/victims Vec、稳定排序 scratch，
以及原 eviction 路径调用 `budget.stats()` 的临时树，不是当前查询的完整峰值快照。
原驱逐算法保留，这些量由 forecast 的显式 scratch 与 capacity 条件负责。

## 条件 forecast

`SharedGpuPool::<T>::forecast_cpu_metadata(device_limits, workload, nested)` 返回
`MissingBounds` 或 `CallerBounded`。除 cached entry 上界外，调用方必须显式给出：

- 外部强 resource allocation、外部 weak-only allocation、普通 resource 析构尾的数量上界。
- retiring entries、aggregate retiring Vec capacity、retiring batches 上界；包含构建中的批次。
- concurrent factories 及单 factory 的创建/闭包/T 临时峰上界，含错误和未执行闭包的锁外销毁。
- concurrent evictions 及单 eviction scratch 上界，含 Vec growth、稳定 sort 和旧 stats 临时树。
- 适用于每个 T 整个生命周期的不可变、已知嵌套 metadata 上界。

缺任一条件，footprint 为 None，不能用 0 填补。retired 数必须不大于声明 capacity，
有退休量必须有批次数上界；cached entries 不得超过 device 的资源数上界。
forecast 保守累加分类包络，允许 alias 或并发阶段重复形成 upper，不称作精确去重。
工厂的最终驻留 resource 归缓存/外部/退休包络；其尚未发布的候选值与失败销毁由 factory peak 覆盖。

固定 key 集合不能约束历史 Weak：同一 key 重建多次后，多个旧 Arc 控制块仍可能存活。
pool 析构后外部强 owner 也能继续保留 T。即使当前 entries=0，仍不能把这些量归零。
所有条件须由调用方在相应分配前实际保留或执行；本 API 不自动限制任何外部 owner 或 scratch。
CallerBounded 不等于整应用 CPU 预算闭合，也不是 B/512 MiB 验收结论。

## 验证边界

纯 CPU 测试覆盖 Unknown 与 cache hit、真实 Vec capacity、锁外阻塞析构可重入、物理保活、
pool 退出后强 owner 与同 key 历史 Weak、所有缺失条件、overflow 清理、旧/新增 reserved/adopt，
并对首片公开 FramePins forecast 校验树布局公式及高 alignment Arc。
共享 default render 路径另做 wasm32 编译；这些证据不代表真实 GPU、Native 或浏览器验收。
