# cell_blueprint_function

Rust 蓝图函数 SDK。普通 Rust 函数经标签生成静态 CallableSpec 和真实调用包装，显式库表
注册为不可变 NativeLibrary。SDK 使用 `blueprint_definition::function_library` 的唯一合同，
不拥有编辑器、作品保存、权限权威或第二套 VM。

当前代码提供内置 Function、scalar/buffer/typed Task 的严格 Wire、编译期记录和 guest ABI。
Native/Web 引擎、项目接入与 GUI 分别验收，不能因 SDK 示例运行就视为完成外部插件产品闭环。架构与阶段见
[统一设计](../docs/architecture/blueprint-function-library-design.md)、
[M0 标量契约](../docs/architecture/blueprint-function-library-contract-v1.md)。

## 开发接口

默认 `macros` feature 重导出 `blueprint_function` 与 `blueprint_library`。禁用该 feature 可直接
使用 SDK 适配与注册 API。宏保留原函数；生成 `__cell_blueprint_<函数名>` 的静态注册工厂。
库宏生成 `blueprint_library(implementation_release, targets)`，应用组合根提供确切发行标识与
支持平台。发行标识、库版本和合同摘要全部进入精确绑定，不能按同名替换实现。

`BlueprintScalar` 是 sealed 类型合同，支持 bool/i64/f64/String、i8/i16/i32/u8/u16/u32 和 f32；类型别名沿用实际类型，
用户不能通过自定义 trait 实现导出任意 Rust 布局。`BlueprintOutputs` 支持单标量、零输出 `()`、
1 至 8 项标量 tuple，以及 `NodeResult<T>`；未注册的其他错误类型没有隐式 Display 转换。
f64 在输入输出边界检查有限性并归一负零，i64 保留完整范围。窄整数的真实 Rust 固有范围
进入输入和输出合同，与声明范围取交集；进入业务函数前使用 checked 转换，不截断或回绕。
f32 使用显式 `number32` 合同，传输仍为 Number(f64)。输入、默认值和输出先检查有限性，
舍入至 binary32、再次检查有限性并归一负零，最后比较未经舍入的 min/max。
两种 Number 的合同摘要不同；Number32 语义相同的默认值归一为同一摘要。

`NativeLibrary::new` 验证描述、wrapper 类别、唯一身份和平台发行，冻结规范合同摘要。
`invoke_exact` 先检查完整引用与当前平台，再填充合法默认值、验证全部输入与属性，调用 Rust
包装器，最后校验完整输出集合与预算。未知键、错类型、越界和非法上游值不会回退默认值。
Function 同步入口明确拒绝 Task。`guest::GuestLibrary` 使用独立的计算任务入口，保留 Task 合同；
它供已隔离的 guest 执行器和直接 Rust 对照使用，不把 Task 重标为 Function，也不提供原生代码隔离。

## 标量 guest 与共享 Wire

库表显式写 `guest: true` 才生成客体导出；默认库表行为保持不变，避免 Cell Web 内置多份库时
出现重复 ABI 符号。guest 导出集必须非空，并且全部是 compute Task、invocation state、无 Host
能力。宏生成的 `StaticCallable` 使用真实 Rust 的 TYPE/TYPES；库的显式函数顺序决定 u32
entry_key，未列出的标签函数不进入记录或分派。

`wire::encode_request` 在宿主展开并验证默认值，`decode_request` 要求请求已经包含完整 input/
parameter key 集，不能在客体补默认值掩盖漏传。`decode_response` 验证所有输出或声明的业务错误；
`encode_response` 可供客体和 Web 信任边界重新编码。四个入口共享同一标量约束、负零、完整输出
和错误目录规则；对象、键、版本、Unicode、UTF-8、字节与深度限制均先于接纳，重复键不被 map 覆盖。
i64 的 Wire 值一直是十进制字符串，`NodeError.kind` 不进入不可信业务错误 JSON。

默认 WireLimits 为 request/response 各 64 KiB、深度 8、字符串 32 KiB、错误 4 KiB。业务错误使用
status 1；未声明错误、SDK 失败或非有限输出保持受控失败，不能伪装成业务错误或成功零值。

WASM ABI 为 `cell_abi_version`、`cell_alloc`、`cell_invoke` 与 memory。每实例只接受一次调用；
宿主仅能申请请求区和八字节响应描述符，SDK 通过本实例申请表查找精确缓冲，不从任意整数地址
重建 Rust slice。结果保留在有界 arena，宿主复制完后销毁实例，不调用 guest free。
guest 本身不使用 wasm-bindgen，SDK 不添加文件、时间、随机或网络导入；最终字节仍由 profile
检查，而不是凭源码依赖或编译目标推断安全。

### 编译记录与打包

`guest::decode_raw_library` 是 Native/Web 打包器共用的唯一 raw decoder；不执行 guest describe。
`cell.blueprint.functions.raw.v1` 中恰好一条记录：`CELLBPF1`、u32LE payload 长度，再接有界
长度前缀 UTF-8 与固定小端 scalar bits。整条记录最多 1 MiB、函数最多 256、每组字段最多 256、
全库字段最多 4096，const 编码器和 decoder 分别检查预算，decoder 还执行完整 LibrarySpec 验证。
记录只含字节，不含 Rust 指针、String/Vec 布局或原生机器码。

打包器从这条已编译记录构造最终 `cell.blueprint.functions.v1` JCS section，计算合同摘要并验证
最终 WASM/profile。最后才计算 module_digest，不能先签摘要再改 section。实际 fixture 见
[wasm_functions](../examples/blueprint/wasm_functions/README.md)，它提供 16 组直接 Rust 成功/业务错误
向量及真实 f64 溢出的受控失败向量；这些向量需要 Native/Web 后端实际执行才能形成双端验收。

## 宿主上下文与错误

Query/Effect 的宿主须先解析真实目标和 invocation scope，再提供 `BoundScalarQuery` 或
`BoundScalarEffect`。接口只有 `get_bound_value` / `set_bound_value` 和 `state_epoch`，不接收
以 String/i64 假冒的对象句柄。宿主可以覆盖 read/write capability 名称，以映射现有正式 Host 操作；
默认分别为 `cell.bound_scalar.read`、`cell.bound_scalar.write`。

注册函数的全部能力必须被本次 scope 授权；Context 内每次 get/set 还检查该具体操作确实在函数
声明内。Query 调用前后 epoch 不同会拒绝结果。VM 缓存仍须把宿主变更的 epoch 传播到完整数据
依赖闭包；SDK 本身不缓存结果。宿主负责真实目标身份、生命周期和权限，SDK 不自行授予权限。
同次调用的输入、属性、Host 读写传输和最终输出共用累计字节预算；set 在产生宿主效果前预留额度，
get 在把结果交给函数前计费，Host 调用次数也共享上限。默认单值 64 KiB、累计 256 KiB、
错误 4 KiB、Host 调用 64 次，宿主可收紧。Host 自身须约束取得查询结果前的分配与读取成本。

业务失败使用 `NodeError::business`，code 必须列在该函数声明的错误目录中。SDK 保留 code、
message、field，检查文本预算与字段归属；未知业务码变为受控的 undeclared_error。
失败不产生默认成功输出，效果已经发生时不声称回滚。原生 Function 必须是可信、短时且有界的代码；
本 SDK 不对任意原生 Rust 代码提供抢占或客体隔离。

## 显式绑定 Host 上下文（B2a SDK）

`host_context = "ui_widget"` 函数标签生成唯一 Definition 元数据
`{"kind":"bound_object","object_kind":"ui_widget"}`，只用于业务字段为 Number 的借用 Query/Effect Context
Query/Write Function。Context 仍不是业务 Pin，不进入 CallArguments、ScalarValue 或普通
parameter；SDK 不接收 BindingId、控件名、RuntimeHandle，不负责解析真实对象或授予权限。
生产 `org.cell.ui_value` 的真实对象 proof、当前 Run 授权及有限 Number 类型检查由 Runtime/App
单独接入，本层 Rust adapter/测试不代表实际 Native/Web UI 或作者保存重开完成。

NativeLibrary 注册及 invoke_exact 沿原完整引用、target、全部声明能力与输入校验。Context 的
get/set 共用同一次调用的 ValueBudget 与首个非 Business 系统错误；权限、Host、次数/字节、
归一化错误一旦发生，后续 get/set 不再调用 Host。函数捕获局部错误后返回 Ok、合法常量或声明
Business 都不能覆盖系统失败；Query epoch 的晚变化也不能覆盖更早 fault。错误文本在复制到
sticky 状态前有界检查，最终仍校验 error 大小与 field 归属。正常声明 Business 与旧 None
Context 的本地业务错误处理保持；已有成功 Host 写入不补偿、不重放，最终失败不声称回滚。

Some host_context 进入原 canonical 函数投影及摘要；None 完全省略，旧 Compute/B1/raw 黄金
不新增字段或 tag。StaticCallable 的 Rust 构造新增 host_context，旧源码需显式 None；只有
Native 的静态描述可为 Some，旧 scalar/buffer raw、三类 Wire/guest、typed、owned Task 均
拒绝 Some，不增 imports。旧 Query/Effect 演示 None 仍可在 SDK 测试宿主中使用；生产授权
不能因为 metadata/目录存在而自动放行。通用 Rust Host 和函数体仍须受信、短时有界，SDK
不提供任意原生 Rust 的抢占或 heap 沙箱。

## 可信内置有限 Task（M6B1 SDK）

`observations=true` 显式选择 owned Task adapter，仅用于 scalar compute Task；第一个参数为
`OwnedTaskContext`，返回 `BlueprintTask<O>`，O 仍为 sealed `BlueprintOutputs`，可为
`NodeResult<T>`、tuple 或 Rust 别名。Context 不进入 Pin，也没有公开构造器/Default。
`NativeLibrary::start_task_exact` 校验完整引用、当前目标、全部当前 grants 和标量输入后调用短时
factory。这个 SDK 入口不签发 Runtime permit，也不授予外部代码运行权限。

`ctx.finite_fold(total,state,step,finish)` 只接受 1..1,000,000 总量；`NativeTask::poll` 每次最多
256 units（宿主可收紧），`work_units` 表示本次真实执行的 step 次数，成功 step 后才推进
completed。返回 Pending、只出现一次的 Ready、随后 Consumed；零额度不执行 step/finish。
Context clone 保留同 call 身份、累计工作/值/Host-call 预算、取消与 sticky fatal；factory 返回
其他 call 的 Task 或提前 poll 未正式接纳的 driver 均拒绝，捕获局部系统错误后返回 Ok 也不成功。
`TaskCancellation` 只能取消，不能复位；取消使用系统 `NodeErrorKind::Cancelled`。

内置诊断使用 `cell.diagnostic.log`、`cell.diagnostic.progress`，声明与宿主当前 grants 同时必需。
注册和启动共用 [TaskContract](src/task/contract.rs) 校验声明。启动时将诊断权限和进度上限
保存在本次调用的上下文中，逐步执行时无需再查找能力名。
`log` 限 4096 UTF-8 字节，`with_progress(label)` 限 256 字节。进度从实际成功完成量派生，
不能提交任意百分比。普通诊断可报告初始零和最多 32 个里程碑。声明 `cell.host.progress` 时，
初始零占用一次 Host 请求，最多再发出 31 个里程碑。内置 Task 同时声明两种进度能力时
也遵守这一上限，授权仍须覆盖两项声明。外部 Host Task 只接受单独的 `cell.host.progress`。

每 call 最多 64 events / 64 KiB，计费先于复制，
并与输入/最终输出共用 InvocationLimits 的累计字节和 64 次 Host-call 上限。
`drain_observations` 只取候选，不退款、重置序号或授予 Source/Run/Owner 权威；Runtime 必须另行
接纳每个候选。100% 只表示计算步骤已完成，不能替代最终输出接纳。

旧同步 Function、guest/raw/Wire、buffer 和 typed 执行入口保持原边界，不能导出这种 owned Task。
泛型 Rust step 无法被本 SDK 抢占，也没有 heap/硬实时沙箱；只适合受信、已审计且短时有界的
内置算法。App 第一版单独批准 SHA-256 32 字节状态，不因此开放任意 Rust 插件。
[finite_task 示例](examples/finite_task.rs)真实分片计算 65,536 轮 SHA-256，核对独立循环参考与实际
单位/观测数；运行入口为 `cargo run --locked -p cell_blueprint_function --example finite_task`。
这层 SDK 验证不代表 Runtime、实际编辑器双端运行或保存重开已经完成。

## 摘要与验证

`canonical_contract_bytes` 按契约固定投影剔除展示元数据、规范排序稳定集合、归一标量，
使用 RFC 8785 JCS 编码。`contract_digest` 为域前缀 `cell.callable-contract.v1\0` 与规范字节
的 SHA-256。实现地址不进入合同摘要，由 ExactCallableRef 单独锁定。

M4B 的库类型声明复用 Definition 唯一 `LibrarySpec.types` / `TypeDeclaration`；
`canonical_library_type_contract_bytes(&LibrarySpec)` 先验证完整闭包，再投影
`{"version":"1","types":[...]}`。类型、Struct 字段、Enum 变体分别按稳定 ID 排序，
类型名、字段名、变体名、完整 PinType 和 Array 上限均进入合同。
`library_type_contract_digest` 使用独立域 `cell.library-type-contract.v1\0`。
LibraryIdentity、精确 publication 和 package provenance 由正式 LibraryTypeSource
单独限定，纯声明摘要不能自行授权运行来源。

含 `Named(TypeId)` 输入/输出的 callable 合同额外纳入整库 `library_type_contract_digest`，
未被当前函数直接引用的声明改变也会改变该函数摘要。原 primitive callable 投影与黄金字节
保持不变；类型/member 名称属于运行合同，函数/端口展示名称仍遵循原 scalar 投影规则。
这些 canonical helper 可供正式描述与编译读取。scalar 与 buffer 的注册、静态记录和 Wire
继续拒绝 Named 和非空类型表；复合值应在独立的 typed profile 中声明与执行，不能用这两种
profile 传输。

```bash
cargo test --locked -p cell_blueprint_function
cargo run --locked -p cell_blueprint_function --example tagged_library
cargo check --locked -p cell_blueprint_function --target wasm32-unknown-unknown
```

[tagged_library 示例](examples/tagged_library.rs)实际执行插值、多输出、中文输入、受控 Query/Effect
与已声明失败，并比较普通 Rust 调用与已注册调用的结果。测试分别覆盖纯标量/多输出、完整输入输出、默认值、受控 Host Query/Effect、
错误、预算、精确绑定、JCS 黄金向量，以及宏正反编译案例。实际 Native/Web 后端和产品运行入口见 [WASM 模块](../blueprint_function_wasm/README.md)。

数值边界的真实 guest、直接 Rust 对照和 Native/Web 向量见
[numeric_functions](../examples/blueprint/numeric_functions/README.md)。Bytes 的 Runtime authority 与接纳边界独立于数值适配；当前有限 Task API 见下节，不以数值验收替代字节流执行验收。

## 有限 Bytes Task

M3C 新增显式 `buffer=true` 标签与 `cell.buffer.v1`。`buffer::Bytes` 仅是当前调用的
不透明 marker/slot，没有 serde、FromVec、公开构造器或 Runtime 引用权限。`BufferContext`
提供有限只读 input read 与本 call 自有 output create/write/seal，流式 Reader/Writer 共享
局部上下文；没有 global/TLS。`NativeLibrary::new_buffer` / `invoke_buffer_task_exact`
和 `GuestLibrary::new_buffer` / `invoke_buffer_task_body` 保持完整冻结合同/实现身份。
原 scalar 注册、调用、Wire 和 raw/profile 仍拒绝 Bytes。

控制消息64KiB、错误4KiB、片段64KiB、host calls4096、单块8MiB、输入/输出各16MiB、
累计处理128MiB、slot256，调用方只可收紧。输入 Vec 实际 capacity 与输出预约 capacity 均受限。
`HostCall` 和 CompletedOutputs 是短命 transport DTO，不能自行发布 Runtime Bytes；平台宿主
须在物理复制前预约预算，并把完整候选交给 Runtime 的 scope/ticket/staging 接纳门。
status1 只接纳已声明业务错误、没有输出传输；成功输出要求精确完整字段和当前调用已封口的 owned
slots。共享 length-only validator 让 Web 校验标量、slot和预算而不额外复制大payload。

真实标签、gzip/gunzip、UTF-8来源和可复现同模块对照见
[buffer_functions](../examples/blueprint/buffer_functions/README.md)。

buffer ABI 保持终态0成功、1已声明业务错误、2系统/协议拒绝。SDK 本地容量或处理预算失败可在调用
Host import前发生，此时status2不携带输出，宿主不能仅凭guest终态推断实际Host Budget原因。
宿主确已观察到容量、调用、fuel或deadline超限时由该宿主证据分类。错误、取消和迟到都不得发布
部分tuple；输入pins与实际复制预算要保持到guest真正退出。

## Native typed 接口

显式 `BlueprintData` derive 支持 Record、有限容量 List newtype 和无payload tag Enum；
类型/字段/变体稳定key复用Definition派生helper，真实Rust traits保留f32/窄整数约束。
SDK的DataValue是既有AuthorValue的未受信任候选子集，未新建持久值、DefinitionId或Runtime
TypeSource；实际不可变LibrarySpec按唯一声明校验全部in/out。手写trait仅供应候选转换，
不能授予来源。共享AuthorTypeContext为不可变Definition/Library slice，验证使用有界递归
借用遍历，避免callback改resolver或先分配whole-work Vec。

`typed=true`函数标签和显式`profile:"cell.typed.v1", types:[...]`库表生成同一static描述与
Native typed invoker。`NativeLibrary::new_typed/invoke_typed_exact`保留完整ref/targets与
compute边界；原scalar/buffer注册、调用与raw仍拒新Named/Color/Vector类型，不按新trait
扩展sealed BlueprintScalar。Color为[f32;4]，Vector为[f64;3]，逐分量有限与正零，无颜色clamp。

显式 `guest:true` 现通过同一 static 描述导出 `cell.typed.v1` 编译记录和零 imports ABI，
实际 guest、直接 Rust 对照与执行配方见
[typed_functions](../examples/blueprint/typed_functions/README.md)。SDK 接入不等同于作品的保存重开。

## 作者值边界

库default与作品override现在只有Definition `AuthorValue`正文；legacy scalar/buffer
执行参数和Wire仍用明确的ScalarValue窄adapter。primitive默认先计费、校验后才复制，
canonical合同采用同一窄library codec，不让i64经过JSON number。typed默认仍先验证完整
given/default tuple与累计额度再复制。静态描述和复合参数/默认接纳仍在M4D后续门，
这一权威切换不等于开放复合作者编辑。

## 复合默认值与参数

Definition字段沿用同一AuthorValue，library-local Named TypeId与完整实际声明参与借用
校验、复制计划和原地数值归一。Named只在parameter出现时也冻结全类型闭包摘要。
复合default允许Record/List/tag Enum及既有叶子；Bytes、None、Binding、外来作者地址拒绝。
每值1MiB/16384节点/深度32/String64KiB，库default累计16MiB/131072节点，文本仍受1MiB
库预算。完整tuple与额度通过前不复制默认；相同默认给多个字段仍按多份收费。

唯一静态描述`StaticAuthorValue`使用稳定type/field/variant key，`guest::StaticScalar`只是
其源码别名。legacy scalar/buffer明确拒绝新variant，原raw tags/字节保持。typed raw新增
有限值tag，Native与guest从同一声明派生IDs并按实际完整types归一；只携带候选，不授Source。
注册在clone callable spec前预检整个metadata/default库存；Sparse BTree行预约独立于逻辑值。
raw在String/Vec/map分配前同时扣单值与累计预算，预算错误保留BudgetExceeded。

显式typed标签可用`default_value = SOME_CONST_PATH`，与primitive `default`互斥；常量
类型为StaticAuthorValue，禁止任意表达式、输出默认和scalar/buffer使用此选项。Native
非guest库也在const阶段检查完整声明/default闭包，宏不是唯一的动态SDK校验入口。
示例见[typed Functions](../examples/blueprint/typed_functions/README.md)。
作者命令、Runtime 参数投影及产品保存重开仍应分别验证，不能由 SDK 验证代替。

## Typed Task Wire 与编译记录

`typed::raw::StaticTypedLibrary` 使用独立 `CELLBTF1` 编译记录，const 检查有界显式类型表、
稳定键、缺失引用、重复成员/函数/跨组端口及闭包循环/深度。header/label 等完整合同再由
动态 `LibrarySpec::validate` 复核。封包器读取静态记录，不实例化 guest，最终 section 保持
同一 TypeDeclaration、numeric 元数据、ID 派生与完整 callable digest。旧 scalar/buffer raw
各自保留 decoder 与 golden，不回退为 typed。

`typed::wire` 消费完整冻结 LibrarySpec 与 compute Task 合同。整数是规范 i64 十进制字符串；
名义类型使用源内 TypeId/FieldId/VariantId，候选不携带 Runtime TypeSource。输入先验证完整
tuple，默认值须展开；成功只返回完整输出集合，失败只接纳已声明且有界的业务错误。
Bindings、None、Bytes 和来源伪造字段不属于此 profile。Color/Vector 沿现有有限数值规则，
f32 与窄整数按唯一声明归一。

请求/响应各 1 MiB，JSON 深度 128、节点 131072、字符串 64 KiB、错误 4 KiB；候选继续使用
DataLimits 的单值 1 MiB、总量 16 MiB、深度 32、节点 16384。JSON 树另有 16 MiB 解析分配
预算，在节点、数组行、map entry 和字符串复制前收费；key Seed 在 owned copy 前限制 64 字节。
宿主在响应复制前预约 36 MiB，覆盖 JSON 树、候选 DTO 与 bounded Wire/parser scratch，
Native 累计 staging 64 MiB且随不可拆出的 NativeTypedOutput 保留；Web 同步复制/验证/接纳后
归还此 transient 费用，Promise 后的值仍需拥有者 Runtime 另行计费。限制只可收紧，编码后的
消息也经过同样的 JSON 门，不能生成同限 decoder 拒绝的消息。

## Animator 标签

`host_context="animator"` 生成原 `HostContextSpec::BoundObject` 的 Animator 类别。
Number-only 的 sealed 参数/返回别名、`QueryContext` / `EffectContext`、
`BoundScalarQuery` / `BoundScalarEffect` 和 `NativeCallContext` 全部复用原 API。
SDK 不解析 Scene Binding、Prefab、clip 或 Owner，不凭 `animator.get_phase` /
`animator.seek` 名称构造 proof，也不授予 Scene 执行权限。

新 kind 进入 canonical 合同；旧 None 与 UiWidget 投影/raw 黄金不变。Native 静态
描述可以声明 Animator，旧 raw 编码与 scalar/buffer/typed/owned Task 入口仍拒绝
Some，guest 无新 imports。SDK trait Host 回归仅证明原调用边界，不能替代真实
Animator phase/seek、Scene Owner/endpoint、撤权及 Native/Web 作品验收。

## 公开 Number 属性 Task

`OwnedTaskContext::public_number_write(value)` 返回真实 `BlueprintTask<()>`。
`OwnedTaskContext::public_number_read()` 返回 `BlueprintTask<f64>`。在 `UiPublicPropertyNumber`
上下文中，两者都是 Invocation 状态、无 Query epoch 的 Write Task，均无参数和业务错误。
写入只接受一个 Number 输入、零输出和唯一能力 `ui.public_property.write`，读取只接受零输入、
一个 Number 输出和唯一能力 `ui.public_property.read`。注册与启动校验同一合同，启动另核对当前授权。
多余授权不能改变声明的操作。调用共享预算、取消和首个系统错误，只有工厂实际返回且已接纳的
`NativeTask` 可以取出请求并提交回执。未发出匹配请求或未消费成功回执时，任务不能成功完成。

Host driver 调用 `NativeTask::poll` 后，使用 `take_public_number_write_request()` 一次取得
已计费的 Number；没有 receiver、lease 或 Runtime 状态进入 SDK。请求等待期间 poll 保持
Pending 且不重复耗工作单位。Runtime 原目标 FIFO 产生 typed ack 后，driver 成功时调用
`complete_public_number_write(Ok(()))`，失败时调用 `reject_public_number_write` 的闭合
`PublicNumberWriteFailure`；下一 poll 才产生最终结果。重复、提前、取消后的 ack 拒绝且不能
恢复成功。导出请求占一次 Host call 与 8 bytes；请求发出和 ack 消费各占一个工作单位。
Runtime 的正式权限、完整来源、Ready UI、FIFO、回执和取消验收不由该 SDK 接缝代替。
读取通过 `take_public_number_read_request()` 取出一次请求，由宿主用
`complete_public_number_read(value)` 返回有限 Number，或用 `reject_public_number_read` 拒绝。

## 显式外部 Host Task

`cell.host.task.v1` 复用原 finite-fold 诊断工作计数，增加逐次 ACK 的 cooperative guest
入口；metadata、严格 wire、实际 factory、raw record 和单次完成仍由 SDK 同一合同负责。
能力只开放 `cell.host.progress`，旧三 profile 保持无 Host。完整 ABI、负向边界及平台门见
[Host Task 合同](docs-host-task.md)。这份源码切片尚不等于 Native/Web/App 验收通过。

[公开 Number 外部 Task](docs-public-number-host-task.md) 和 [Animator 外部 Task](docs-animator-host-task.md)
记录旧版外部协议。当前 `GuestLibrary::new_host_task` 仅接纳进度协议。上述公开 Number 读写
由内置 `NativeLibrary` 提供。Animator 绑定对象仅支持同步 Query 和 Write 函数。

## 有界同步 Number 源语言

`sync_number::SyncNumberProgram` 与可选宏 `blueprint_sync_number!(|value| value*2.0+1.0)`
提供闭集表达式 IR。WASM 领域 `sync_guest::generate` 生成独立 `cell.sync-number.v1` 的真实
Number→Number Function；它不是任意 Rust 转译器或原 Task profile 的隐式升级。精确合同、
预算、原包证书和本版未验收范围见[同步合同](../blueprint_function_wasm/docs/sync-number-function-d2.md)。

## 同步 Number 声明错误

`blueprint_sync_number_try!(|value| value*2.0+1.0, reject_negative="org.cell.qa.negative")`
生成私有验证的 `sync_number_errors::SyncNumberFallibleProgram`。索引和原生 oracle 必须
消费实际 LibrarySpec/function_id；错误 code ASCII 排序零基，消息取该目录 description，
field=None。原 sync_number 源码及旧 profile 保持原规则；完整 API、真实 WASM 与验证入口见[错误合同](../blueprint_function_wasm/docs/sync-number-errors-d4.md)。

## 共享只读函数目录

`LibraryCatalogEntry` 由 SDK 唯一声明，包含完整 `LibrarySpec`、`ExactCallableRef` 与可选精确
`LibraryPackageSource`；compiler、发布构建与 Player 共享该类型，运行器无需依赖作者编译器。
`validate` 只核验结构与来源自洽，不授予执行权限；组合根仍需核验实际实现、摘要、目标平台和能力。

## 快照对象

[发动机示例](../examples/blueprint/object/engine.rs) 用 `#[derive(BlueprintSnapshot)]`
将具名结构的字段按声明顺序映射到只读属性和构造参数。字段可用
`#[snapshot(key = "angle", constraints = ...)]` 固定外部名称和标量范围。
`#[blueprint_object(...)]` 只收集当前 impl 中有 `#[method(id = "...")]` 的方法。
`&self` 用于查询，`&mut self` 用于修改。声明 `emits` 时最后一个参数必须接收
`&mut ObjectEvents`。它只在调用内有效，业务失败会丢弃候选状态和事件。
返回值支持空、单个标量或对应的 `Result<T, NodeBusinessError>`。

`BlueprintObject::api()` 和 `export_object_guest!` 共用同一方法顺序。
[构建脚本](../examples/blueprint/object/build.py) 将受信任的 Rust 示例编译为描述工具和
Wasm，独立编译 [C 实现](../examples/blueprint/object/engine.c)，然后封装并比较两份成品。
接收外部成品时仅使用 [inspect](../blueprint_function_wasm/README.md)，无需执行描述工具。
