# DeviceResources registry CPU metadata

`DeviceResources::cpu_registry_metadata()` 提供现有两个登记表的 **当前直接 Rust 布局**。
它沿用 [设备资源域](device-resources.md) 的 owner 关系，不创建第二个 registry 或准入预算。
实现位于 [device_resources.rs](../src/core/device_resources.rs) 和
[cpu_metadata.rs](../src/core/device_resources/cpu_metadata.rs)。

## 真实 owner 与初始化

`DeviceResources.pools` 的私有 `SharedRegistry` 持有原 typed service 登记表。
每个 `SharedRegistration` 保留原 Box，Box 内装 `Arc<OnceLock<Arc<T>>>`，不是 T 本体；
额外保存单态化的 checked layout 结果和 Core 私有的 initialized 查询函数。
函数只 downcast 原 cell 后调用 `OnceLock::get`，没有任意 T callback、Weak upgrade 或等待。

原 `shared<T>(create)` 继续返回每类型同一个 Arc。先在 registry 锁内获取 cell Arc，
再在锁外初始化；同类型成功创建一次，不同类型可以并发创建。metadata layout overflow
只被记录为查询错误，不阻断原创建路径。initializer panic 后仍遵循 OnceLock 原重试语义。
返回 service 不能持有 DeviceResources 本身，否则形成原本就禁止的 ownership cycle。

`consumers` 保持原 `Mutex<BTreeMap<String, WeakConsumerLease>>` 及 scoped_consumer 算法。
metadata helper 只读这同一容器，不清理或升级 Weak，不参与查找/注册规则。

## 返回字段

| 字段 | 计入内容 |
|---|---|
| `domain_inline_bytes` | DeviceResources 内联一次，含 registry header、allocation gate、Arc 句柄 |
| `shared.registered_types` | 当前 typed cell 条目数 |
| `shared.initialized_types` | 查询观察到已经发布 Arc<T> 的条目数 |
| `shared.uninitialized_types` | 尚未发布的条目，可能正在构造 |
| `shared.owned_direct_heap_upper_bytes` | 实际登记类型的树节点上界、Box 装入的 Arc 句柄、cell Arc allocation、观察到的 value Arc allocation |
| `scopes.entries` | 所有 scope 记录，包含 dead Weak |
| `scopes.key_capacity_bytes` | 当前每个 String 的实际 capacity 之和 |
| `scopes.owned_direct_heap_upper_bytes` | scope 树节点上界和 String capacity heap |

树 header 已在 domain 内联，不再加一次；SharedRegistration 新字段按实际节点类型纳入布局。
`sizeof(T)` 已在 value Arc 中，Vec/String 等 header 属于它的内联。T 嵌套堆容量不由本查询
推断，不能把 Unknown 填0。GPU `ResourceInfo.bytes` 不参与 CPU 布局计算。

树节点采用锁定 Rust 1.100.1 的 B=6 保守公式，包含空表可能保留的根；不是测得的树 capacity。
Arc 使用两个 AtomicUsize 头和 `Layout::extend` / `pad_to_align`，覆盖高 alignment。
所有容量转换、计数和字节加乘 checked；溢出返回 `ResourceBudgetError::Overflow`。

## 两次取样与固定缺口

shared 与 scopes **分别取锁并分别释放**，不是跨表原子快照。service 可以在查询读取
initialized 状态之后发布。尚未发布的 T/临时 heap 没有被观测，不能据此声明其内存为0。

`coverage_gaps` 的六项固定为 true，空表也保持：

- `service_nested_metadata`：任意 T 的直接拥有堆、内部 Pool 或其它嵌套 owner 尚未组合。
- `initializer_peak`：创建 closure、候选 T、错误或 panic 路径的暂存峰未计入。
- `external_service_strong_and_weak_allocations`：registry 外的 service 强引用、历史 Weak 控制块。
- `ordinary_service_drop_tails`：普通 service Arc 的析构尾与并发释放过程。
- `scope_weak_referents`：WeakConsumerLease 所指的 ConsumerOwner allocation。
- `other_domain_arc_referents`：instance/device/queue/budget 等独立 Arc 的 referent。

外层 `Arc<DeviceResources>` 的 header 未计入 domain_inline_bytes；allocator、平台同步/runtime、
backend/driver 私有存储也始终排除。这不是 RSS、整应用 CPU 使用量或 future allowance。
API 不提供 complete、CallerBounded、完整 total 或新的 CPU admission lease。

查询不收集临时 Vec/BTree，不 clone/upgrade 资源 Arc，不调用会构造统计树的旧 budget.stats。
平台 mutex 首次 lock 可能初始化私有存储，因此不承诺任何平台首次调用均零分配。

## 与已有 metadata 组合

若 service T 内含 [SharedGpuPool](pool-cpu-metadata.md)，本查询的 Arc<T> 已含 Pool header。
之后只加 Pool 独立 heap/retirement 部分，避免再加 Pool inline。仍需保留其它未知 nested。
同一个 Arc 的多个 alias 不应被当作多个 allocation 相加。

scope key 的长度上限256字节不是 String capacity 的上界；当前 query 使用真实 capacity。
dead Weak 仍占树节点与 key 容量，也可能保留 ConsumerOwner 控制块。该 referent 属于
DeviceBudget 首片的 external-weak lifetime envelope，本查询不猜私有 ConsumerOwner 的大小。
组合者须明确包含 scope registry 的 Weak，并保持 owner 去重，不能两边都漏记或自称精确。

registry 析构后，外部 service Arc 仍可保留 T；最后强引用消失后，外部 Weak 仍可保留 Arc
allocation。因此当前 registered_types 无法替代外部强/弱 owner 或析构尾的生命周期上界。
未来若接入固定 CLI 类型集合，应由真实 caller 提供初始化、nested、外部 owner 和 scope
capacity 策略，另行形成已证明的 direct 布局组合；本片没有提前引入通用 provider 升级框架。

## 验证

### 静态一服务布局分项

Core 的 crate-private `static_one_service_registry_layout<T>()` 提供下一层事前组合所需的
直接布局。它不构造 T、registry、Device 或 callback，也不读取运行中的登记表。假设由调用方
证明：恰好一个已初始化的服务类型 T，scope 记录为空。

返回分项包含外层 `Arc<DeviceResources>`、Instance/Device/Queue/DeviceBudget 的四个 Arc
wrapper allocation、一份真实 SharedRegistration 树及其 Box/cell/value Arc、scope 保守空根，
以及实际 device-lost callback 的 capture Box。domain Arc 已含 registry header 与各 Arc 句柄。
其 device-lost callback 布局通过原生产注册使用的同一个 factory 返回类型 `Layout<F>` 获取，
不执行 factory，也不以手写 mirror struct 或若干 usize 推测闭包捕获。

`service_value_inline_bytes` 与 `budget_value_inline_bytes` 是**已经计入**相应 allocation 的说明字段，
不能再次相加。T 中的 Pool header 已在 service value 内联；后续只加 Pool 自己的 heap/transient。
DeviceBudget 内联也已在其 Arc 中；组合 ledger forecast 时只加该 forecast 的 heap/transient。

这个入口没有完整 total、CallerBounded 或准入许可。服务 nested、ledger referent、初始化峰、
外部强/弱 owner、普通析构尾，以及 callback 参数中 String 的来源/载荷仍需后续 owner/profile
单独覆盖；runtime/backend/allocator 排除项不变。现 current 查询的六个固定 gaps 完全保留。

### 帧门禁的窄观察值

`DeviceBudget::submitted_frame_count()` 在原 state 锁内读取 `frames.len()`，
`has_pending_frames()` 据此判断。它们不创建 `stats()` 所需的 by_class/inflight keys 临时树。
未提交的 FramePins 不计为 submitted；移出表、仍由真实 retiring owner 保活的 pins 也不计为
submitted。因此0不代表所有 metadata 或物理 owner 已经释放。

DeviceResources 的两个帧门禁以及 AllocationTransaction 的已有 frame capacity 检查使用这个
窄counter。valid 条件、比较方式与真正 submit 准入规则保持；观察值不是新 reservation。
`stats()`、Debug、报告以及 eviction 的旧统计路径保留，相关临时树仍须单独预算。

### 有限读回容器与提交闭包分项

`FrameResourceBudget::try_with_readback_capacity(limits, count)` 接受0–256个唯一signal，
在注册前精确预留并核验Vec容量。此Fixed模式不在push时增长；第一次
`take_readback_signals()`移出真实Vec后封闭注册，空take也封闭，重复take不重新预留。
移出的Vec仍保有容量和强signal owner。旧`new(limits)`保留Dynamic模式、256上限和
take后继续注册的行为。新入口的容量与分配失败使用固定类型错误。

crate-private静态分项计Frame本体、固定Vec heap和Signal Arc实际布局；它只适用于Fixed
构造器。Signal仍能被订阅，NoWake、外部owner、历史callback尾、Native actors和wgpu
wrapper始终是显式缺口；Fixed容量不会自动证明NoWake或完整运行期上界。

tracked submission仍按原顺序提交FramePins、提交queue、登记完成回调。回调由真实
`frame_submission_completion` factory生成，其静态capture Box布局也从同一返回类型计算。
FrameSubmission内联已在capture中，ledger referent另由原账本计费；丢弃未执行的callback
不冒充GPU完成。callback数量、历史尾和wgpu存储生命周期仍须调用方证明。

`DeviceBudget::static_stats_cpu_metadata(limits)`提供一次`stats()`的typed布局：返回的
by_class树与临时inflight keys树在构建中共存，heap上界按两者之和计算。class数用穷举
ResourceClass绑定，keys受真实resource／frame pin限额约束；空树保守根也纳入。
返回树在函数退出后仍存活，所以单返回owner的生命周期保持缺口。该分项不执行准入，
不能据此删除正式CLI的完整管理内存限制说明。

### 检查命令

```bash
cargo test --locked -p render --lib core::device_resources::cpu_metadata::tests::
cargo test --locked -p render --lib core::resource_budget::
cargo test --locked -p render --lib core::shared_gpu_pool::
cargo check --locked -p render --target wasm32-unknown-unknown
```

CPU 测试直接调用实际生产 SharedRegistry 和 scope query helper：空根与固定 gaps、未初始化与
已发布 Arc 布局、spare capacity 的 T 仍未知 nested、并发同类型只创建一次、不同类型初始化与
查询重入、不等待正在初始化的 cell、真实 scope String capacity/dead Weak、外部强/弱生命期、
overflow 不阻断创建、高 alignment 与既有树公式、panic 重试及 unused factory 锁外析构。
静态入口另比较实际 registry 的一服务布局、真实 callback factory 类型，并核对 FramePins
提交/完成/退休/失效过程中 counter 与既有 stats 的一致性和原准入限制。
这些检查和 wasm 编译不代表 GPU、Native 或浏览器运行，也没有关闭完整 CPU 预算验收。
