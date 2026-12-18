# 蓝图函数库 M0 契约 v1

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

> 状态：M0 标量契约，2026-10-11；M1 已实现纯描述、SDK、标签宏与受控运行调用。
> M2/M2A 已实现标量双宿主及项目闭环；M3A 数值、M3B Runtime 与 M3C buffer 双宿主已实现；Bytes App/GUI 继续 M3D。
> 总体边界见[统一设计](../architecture/blueprint-function-library-design.md)，阶段见[实施里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-milestones.md)。

本契约固定标量函数库的作者声明、静态描述和后续执行适配边界。M0 不修改现有作品格式，
不把函数库 DTO 接入 BlueprintDefinition 正文，不增加可运行的 LibraryCall。
Bytes、复合类型、外部同步 Function、外部 Host 效果均不在 `cell.scalar.v1` 内。

M3B 在同一描述版本中增加 `bytes` 字段类型及 `bytes { max_bytes }` 约束，限 input/output；
`max_bytes` 不超过 8 MiB，零允许空块，none 约束采用 Runtime 全局上限。
没有 ScalarValue::Bytes、字节持久默认值或字节参数。标量 SDK、raw/static 记录与
`cell.scalar.v1` profile 显式拒绝 Bytes，正确摘要也不能绕过门禁。
Number32 的 Schema 枚举在 M3B 补齐，修正 M3A 代码已支持而结构 Schema 未同步的差异；
Rust 校验和既有数值摘要向量不变。详见[Runtime Bytes 契约](../architecture/runtime-bytes.md)。

M3C 独立 `cell.buffer.v1` 使用八个严格传输 imports、栈内 finite BufferContext、本 call
只读 input 和 owned/sealed output。buffer 控制消息与 raw 记录单独登记为版本 1，旧 scalar
ABI、Wire、imports 拒绝保持不变。完整 profile、预算、退出和平台边界见
[WASM 模块](../../blueprint_function_wasm/README.md)与[SDK](../../blueprint_function/README.md)。
无 SDK Runtime Bytes 权限，不通过 JSON 传正文；完整 slot/type/length 集合验证后仍需
App 在真正 suspended ticket 上完成 Runtime staging 接纳。该作者运行闭环属 M3D。

## 1 版本、身份与最小描述

静态目录信封不写入格式代际标记，使用
`schema_id = cell.blueprint_function_library`、`schema_version = 1`。
未知信封版本、未知字段和未知枚举值拒绝。当前 Rust 类型位于
[`blueprint_definition::function_library`](../../blueprint_definition/src/function_library.rs)。
结构 Schema 见[机器 Schema](../architecture/schemas/blueprint-function-library-v1.schema.json)，语义校验仍由 Rust
validator 拥有；[标量目录 fixture](../../blueprint_definition/fixtures/function_library/scalar-library.json)
是可复用输入。[校验示例](../../blueprint_definition/examples/function_library_contract.rs)只读取描述、
校验并打印身份，不编译或执行客体。
包 ABI、Wire、允许特性 profile 和契约摘要编码分别版本化，不能仅用库版本推断它们。

- `library.id` 为小写 ASCII 点分命名空间，最长 128 字节，各段以字母开头并由小写字母、数字、
  `_`、`-` 组成；至少两段，例如 `org.example.math`。
- 库 namespace 是创建时生成且持久保留的非空 CellId；更改 namespace 即新库，不复制示例 UUID。
- 函数 ID、端口 key 和属性 key 使用 `[a-z][a-z0-9_-]{0,63}`；一个函数的 inputs、parameters、
  outputs 三组 key 不重复。它们不取决于 Rust 符号名、源码位置、展示名称或数组次序。
- 库版本与函数契约版本均为无前导零的 `major.minor.patch`，每段在 u64 范围内、完整文本最多
  64 字节；v1 不接受范围、预发布或 build 后缀。
  版本标签不替代内容摘要；同版本不同摘要是不同实现。
- 所有摘要文本为 `sha256:` 加 64 位小写十六进制。函数契约、原始模块与包索引按各自规则计算，不能互换。

以下是一个完整的标量目录示例。它只描述函数，不包含 package_digest 或函数指针；
未提供默认值的字段省略 `default`，不以 null 表示缺省。字段数组允许展示顺序，摘要时按 key 排序。

```json
{
  "schema_id": "cell.blueprint_function_library",
  "schema_version": 1,
  "id": "org.example.math",
  "namespace": "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",
  "version": "1.0.0",
  "name": "示例数学库",
  "description": "M0 契约示例，不代表已经安装的函数库。",
  "functions": [
    {
      "id": "lerp",
      "version": "1.0.0",
      "name": "线性插值",
      "category": "数学/插值",
      "description": "按 t 在 a 与 b 之间插值，允许外推。",
      "effect": "compute",
      "call_kind": "function",
      "determinism": "input_deterministic",
      "query_epoch": "none",
      "state_model": "invocation",
      "inputs": [
        {"key":"a","name":"起点","value_type":"number","default":{"kind":"number","value":0},"constraints":{"kind":"none"}},
        {"key":"b","name":"终点","value_type":"number","default":{"kind":"number","value":1},"constraints":{"kind":"none"}},
        {"key":"t","name":"比例","value_type":"number","default":{"kind":"number","value":0.5},"constraints":{"kind":"none"}}
      ],
      "parameters": [],
      "outputs": [
        {"key":"result","name":"结果","value_type":"number","constraints":{"kind":"none"}}
      ],
      "capabilities": [],
      "errors": []
    }
  ]
}
```

目录默认结构预算：256 个函数；每组至多 256 个字段、每函数三组合计 768 个字段、全库
4096 个字段；描述与标识累计文本 1 MiB；单个默认字符串 64 KiB；每函数 64 项 capability、
64 个错误声明。预算是拒绝条件；实现不得在校验前无界展开目录。

## 2 SDK 标签语法与归一化

### B2a 绑定对象上下文声明

当前格式版本仍为 1。`CallableSpec.host_context` 是可选的纯合同字段：

```json
{"kind":"bound_object","object_kind":"ui_widget"}
```

缺失或显式 null 均为 None，序列化时省略；原无上下文 callable 的正文与摘要黄金字节
保持。非 None 进入函数合同投影及摘要，不能只靠 capability 文本推断对象类别。
对象严格使用上述 tag 和字段，重复、未知字段、其它类别或 sequence 形式拒绝。
只允许 Query / Write Function、Invocation 状态和 Number 输入、参数、输出；数值继续
执行原 finite、范围、默认值和累计预算。Query 必须 HostEpoch，Write 必须 None epoch，
二者保持 Unspecified determinism 和显式能力声明。三种 WASM profile 均拒绝该上下文；
具体 Builtin 发行和当前执行权限由 SDK、冻结编译目录与中央 Host 再次核验。

`LibraryCallProperty.context_target` 是独立作者字段，可选形状为：

```json
{"kind":"binding","binding":"bpbinding:12345678-1234-4234-8234-123456789abc"}
```

缺失/null 为 None 且序列化省略。这里只保存所属 Definition 的原 BindingId，不能保存
RuntimeHandle、Widget/Owner/Run/generation 或 grant。声明有 Host 上下文但尚未选择目标的
节点可以保存，编译必须报告未配置；Some 目标必须引用本定义真实 LocalTarget，当前
LibraryRequirements 另须为 Local UiWidget。普通 compute、B1 Task 和没有 Host 上下文的
调用拒绝 Some。删除/改变绑定类别会使定义校验失败；完整复制经原 bindings 身份映射
重写 target，不按同名对象重新寻找。库代码只保存抽象绑定，物理 UI 目标仍由原实例
attachment 解析。该字段不进入普通 AuthorValue、ScalarValue 或业务 Pin 通道。

本段定义结构与字段语义，不代表 B2a 的 SDK / Runtime / Command / GUI 已全部接通或验收。
当前实施范围及独立出口见 [M6B2 方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6b2-plan.md)。

下列语法已由 M1 宏实现，当前用法见[宏说明](../../blueprint_function_macros/README.md)。
逗号分隔允许末尾逗号，顺序不影响语义；重复字段、
重复标签和未知选项报错。业务参数必须一一列入 inputs 或 parameters；Context 不计入业务参数。

```text
function-attribute := #[blueprint_function(function-option, ...)]
function-option := id = "key" | version = "x.y.z"
                 | pure | impure | call = "function" | call = "task"
                 | reads = "inputs" | reads = "host" | deterministic
                 | name = "text" | category = "text"
                 | inputs(field, ...) | parameters(field, ...) | outputs(field, ...)
                 | capabilities("capability", ...) | errors(error, ...)
field := rust_binding(id = "key", name = "text"?, default = scalar_literal?,
                      min = numeric_literal?, max = numeric_literal?, max_bytes = integer_literal?)
error := code(id = "stable_error_key", name = "text", description = "text")
library := blueprint_library! {
    id: "reverse.dns", namespace: "uuid", version: "x.y.z",
    name: "text"?, description: "text"?, category: "text"?, guest: true?, functions: [rust_path, ...]
}
```

`?` 表示可选语法，不是实际 Rust token。`outputs` 的 rust_binding 是给返回槽命名的 SDK 名称，
按声明次序绑定 Rust tuple 槽；稳定 key 决定图中的身份。输出不接受 default。
min/max 只适用于 integer/number/number32，max_bytes 只适用于 string；不提供通用表达式、宏求值或
函数调用作为默认值。v1 暂不接受 unit、任意 JSON schema 或自定义转换代码。`number32` 明确表示 binary32 舍入，
该规则进入契约摘要；传输值仍为 Number(f64)，不通过展示后缀或字符串改变数值类型。

| 项目 | 必填与默认 | 序列化结果 |
| --- | --- | --- |
| id、version | 必填 | CallableSpec.id / version |
| pure / impure | 恰好一个 | 归一化 effect，不重复保存标签 |
| call | 必填 | call_kind = function / task |
| reads | 默认 inputs | pure+inputs → compute；pure+host → query；impure → write |
| deterministic | 默认未承诺 | 存在为 input_deterministic，否则 unspecified |
| Query epoch | 由受控注册器提供 | query Function 必须 host_epoch；其他组合 none |
| 状态 | 固定本次调用 | state_model = invocation，不开放跨调用状态参数 |
| name / category | 函数 Rust 名 / 库分类；库分类缺省为“函数库” | 仅展示，不参与合同摘要 |
| 文档 | Rust doc comments；缺省空文本 | description，仅展示 |
| errors | 缺省空集合 | code = library.id + "." + stable_error_key，名称/说明用于展示；retryable 固定 false |
| capabilities | 缺省空集合；集合内无重复 | 仅声明需求，注册/执行分别核验 |

库 name 缺省取 library.id，库 description 缺省为空；字段 name 缺省取对应 Rust 参数名，
输出 name 缺省取标签槽名。所有显示 name/category 非空且各最多 1024 UTF-8 字节。
capability 使用与库 ID 相同的点分 ASCII 语法；query/write 必须声明非空集合。

M1 compute Function 必须声明 deterministic；无法承诺时作者须显式选择 Task 或 Impure Function。
compute Function 的 capabilities 必须为空；需要宿主能力的同步读写必须声明 query/write。
Query Function 只能使用受控 QueryContext，必须有非空能力集合和完整 Host epoch 注册；
不接受以“禁用本节点缓存”回避上游缓存传播。write 不得声明 input_deterministic。
Task 的 compute 可 unspecified 或 input_deterministic，但两者均不自动缓存。
query/write Task 仅在描述层表达未来合同；scalar WASM profile 在绑定阶段拒绝它们。

`pure` 保持 Cell 的无外部业务写效果含义；可读 Host 状态，并非严格数学纯度证明。
宏只能检查签名、选项和已知 Context 冲突；任意 Rust 传递调用是否诚实遵守声明需要作者、
内置审查与外部能力隔离共同约束。Rust 属性宏操作 token，且不自动得到外置模块正文，
因此库级导出使用显式函数列表，不依赖“扫描全仓库”。
依据：[Rust 属性宏](https://doc.rust-lang.org/reference/procedural-macros.html#attribute-macros)。

### 2.1 函数形状

支持普通同步、非泛型、非 unsafe、无 self 的自由函数；普通函数仍可直接单元测试。
M1 数据参数限 bool/i64/f64/String 的拥有值；M3A 增加 i8/i16/i32/u8/u16/u32 与 f32。
窄整数固有范围与声明范围取交集，checked 转换拒绝越界；f32 先舍入再校验约束。
原生类型别名须经受限 trait 与 Rust 类型检查归一。
Context 是唯一借用例外：`&QueryContext` 或 `&mut EffectContext`，只由宿主注入，不能逃逸。
外部 scalar guest 不提供 Context。`async fn`、普通引用/返回引用、raw pointer、闭包、trait object、
impl Trait、extern fn、关联方法、泛型参数与 where clause 均拒绝；作者可另写自由函数包装。

`()` 是零输出；单 T 是单输出；tuple 是按标签槽位分配的多个输出而非新数据类型；
`NodeResult<T>` 或受限 `Result<T,E>` 的 Err 转为已声明业务错误。v1 不接受任意 Display 错误
作为错误等级，也不产生 failed/catch Pin。完整输出校验后才发布；返回 Err 不意味着之前效果已回滚。

### 2.2 M1 必须有的 compile-fail 向量

| ID | 输入缺陷 | 预期诊断范围 |
| --- | --- | --- |
| C01 | purity 缺失、同时 pure/impure、重复标记 | 定位对应函数标签 |
| C02 | call 缺失、unknown call、async fn | 不推测调度方式 |
| C03 | compute Function 未声明 deterministic | 要求显式承诺或改变调用合同 |
| C04 | query 标 deterministic、write 标 deterministic | 拒绝矛盾效果合同 |
| C05 | pure 获得 EffectContext，host 未声明能力，guest 请求 Context | 拒绝权限/上下文不一致 |
| C06 | 参数未覆盖、重复覆盖、三组 key 重复、tuple 槽数不符 | 定位参数或返回槽 |
| C07 | 参数重命名后标签仍指向旧 Rust 参数 | 要求修正绑定，稳定 key 可以保持 |
| C08 | 泛型、方法、引用、u64/usize/Vec/Option/未注册 struct | 不降级 Any/String/JSON |
| C09 | 错类型默认值、非字面量默认值、min > max、默认超范围 | 编译前拒绝错误描述 |
| C10 | 输出 default、数字 max_bytes、字符串 min/max | 拒绝错用约束 |
| C11 | 重复库导出 ID、未知导出、空 namespace、非法版本 | 库生成失败 |
| C12 | 未声明或冒充 host 的错误码、未知宏字段 | 不忽略未知含义 |

宏正常例另覆盖 SDK crate 重命名、类型别名、条件编译差异和 Native/guest 同签名。
生成的 const 类型描述用于静态 section；宏不把源码中的别名字符串当成最终类型。
构建工具可以先从编译产物读取 SDK 私有的固定静态记录，再生成第 5 节的最终 JCS section，
移除中间记录并重验完整模块。该静态转换不运行客体；模块摘要必须在所有 section 整理结束后
计算。宏不必在展开期实现 Rust 类型解析或在 const 中完成浮点 JSON 格式化。
M0 只实现 DTO 校验，本表宏诊断须在 M1 实际运行后才能标完成。

## 3 标量、规范编码和摘要

ScalarValue 的唯一传输形状是相邻标签对象 `{"kind":...,"value":...}`：

| kind | value | 规范要求 |
| --- | --- | --- |
| boolean | JSON true/false | 不接受 0/1 或字符串 |
| integer | JSON 字符串 | 十进制 i64；`0` 或 `-?[1-9][0-9]*`，检查范围，拒绝 +、-0 和前导零 |
| number | JSON number | 有限 binary64，Rust 和 guest 的输入输出两端均将 -0 归一 +0 |
| string | JSON 字符串 | 合法 Unicode scalar 序列；长度按 UTF-8 字节，不做 Unicode normalization |

ScalarConstraints 为 `{"kind":"none"}`，或 integer 的可选 min/max 十进制字符串、number 的
可选 min/max 有限数、string 的必填 max_bytes 非负 u32。不设字符串长度合同就使用 none；
环境的通用预算仍生效。不允许约束种类与值类型错配。
可选 min/max 与 default 一样，省略合法，显式 null 拒绝。
不存在 ScalarValue::Null；空字符串是合法字符串，零输出为 outputs 空对象。`()` 不是可连线值。

目录/包规范编码使用 RFC 8785 JCS，整数值保留为上述字符串。解析在形成 map 前拒绝重复键；
拒绝非法 UTF-8、孤立代理项、非有限数、未知字段和超额结构。JCS 不提供语义集合排序：
functions 按 id、字段按 key、capabilities/errors 按完整标识排序，再交给 JCS；原始文本不做
Unicode normalization。Rust serde_json 默认对象序列化不应被当作完整 JCS 实现。
依据：[RFC 8785](https://www.rfc-editor.org/rfc/rfc8785.html)。

函数契约摘要使用以下固定投影，并以
`SHA256(UTF8("cell.callable-contract.v1") || [0x00] || JCS(projection))`
计算；`[0x00]` 表示一个 NUL 字节。结果用 sha256 前缀编码。

```text
projection = {
  schema_id, schema_version,
  library: {id, namespace, version},
  function: {id, version, effect, call_kind, determinism, query_epoch, state_model,
             inputs, parameters, outputs, capabilities, errors}
}
```

投影字段仅保留 key/value_type/default 的存在位及值/constraints；错误保留 code 与 retryable。
name/category/description/展示顺序均剔除；implementation 不进入契约摘要。
缺省 default 与合法值必须区分；默认省略的空集合在投影中展开为明确空数组。
摘要代码属于打包/编译适配层，不因摘要需要让纯 DTO crate 依赖 sha2 或项目存储。
M1/M2 增加包含非 ASCII 名称、重排集合、默认值变化、i64 边界和负零的固定输入/摘要向量；
本规范不预填尚未执行编码器产生的哈希。

## 4 精确实现绑定与内置发布

ExactCallableRef 独立于 LibrarySpec，分为 identity 与 implementation；identity 保存 library 的
id/namespace/version、function_id、contract_version、contract_digest。绑定先检查结构，再由
冻结目录比对真实合同；合法 sha256 文本不是已验证内容。

内置 implementation 为 `kind = builtin`，含不可变 implementation_release（1～128 个 ASCII
字母、数字、`.`、`_` 或 `-`）和非空、不重复的 targets
集合（native/web）。release 由库维护者发布，不用应用主版本、编译时间或“当前注册项”替代。
同 release 的 Native/Web 实现必须具备同合同和同测试向量，二者机器码可以不同。
应用内置清单记录 `(库身份, function_id, contract_digest, implementation_release, target)` 的
显式映射；无法满足项目锁时报告缺实现，不 silently fallback 到同名函数或不同发布。

WASM implementation 为 `kind = wasm`，含 package_digest、module_digest、entry_key、
`abi_version = 1`、`profile = cell.scalar.v1`。entry_key 本身是当前精确模块的 u32 dispatch index，
不是逻辑函数身份；目录排序改变不能改变 function ID。绑定仍必须满足 effect=compute、call=task、
state=invocation、capabilities 为空；未满足则该 profile 不可执行。

库、模块与契约元数据不含它们自己的实现摘要，避免摘要自引用。包锁和项目导入资源负责携带
ExactCallableRef。正在运行的绑定冻结到具体字节，作者升级不改变当前调用。

SDK 端口字符串同时可以转换成 Cell 的正式 PortId/FieldId：使用库 namespace 的 UUID v5，
名称字节为 `UTF8("cell.blueprint.function-field.v1") || [0x00]`，之后依次接 function ID、
角色和 key；每段先写 4 字节大端长度，再写 UTF-8。角色只能是 input/output/parameter。
版本、显示名与实现 digest 不参与此派生；作者节点 PinId 仍独立分配，显式映射到端口身份。

## 5 scalar WASM profile

`cell.scalar.v1` 是 Core WASM 二进制模块 profile，不接受 Component Model 或 WAT 文本。
验证器从空的提案集合显式打开下表能力；不得直接沿用 wasmparser/Wasmtime 的默认特性开关。

| 能力 | 决策 |
| --- | --- |
| Core MVP 控制/整数/浮点/单 memory/间接调用 | 允许；导出 ABI 只使用 i32 |
| mutable-globals、sign-extension、nontrapping-float-to-int、multi-value、bulk-memory | 允许 |
| reference-types | 仅允许 func 引用和 table 内部使用；外部 ABI 无引用值；拒绝 externref |
| 线性内存 | 恰好一个定义的非共享 memory32，显式 maximum；允许 memory.grow 至上限 |
| table | 至多一个 funcref table；显式 maximum，禁止导入/导出 |
| imports / start section | 一律拒绝；M2 无任何 Host import，包括日志和随机 |
| GC、typed function references、SIMD/relaxed SIMD、threads/atomics、memory64 | 拒绝 |
| multi-memory、exceptions/legacy exceptions、tail-call、stack-switching、extended-const | 拒绝 |
| 未列出的未来提案 | 拒绝，升级 profile 才可开放 |

在 reference-types 的允许子集中仍逐指令/类型检查；开启一个宽泛 feature flag 不等于满足 profile。
必须导出 memory、cell_abi_version、cell_alloc、cell_invoke；除此之外只允许可选不可变 i32 globals
`__data_end`、`__heap_base`，拒绝额外可调用入口。name/producers 等惯常 custom sections 是有界
不执行数据；唯一 Cell section 名为 `cell.blueprint.functions.v1`，重复该 section 拒绝。

该 section 为 JCS JSON，字段为 `schema_version:1`、`library`（完整 LibrarySpec，但 functions
只包含本模块实现的函数）、`abi_version:1`、`profile:"cell.scalar.v1"`、`entries`；每项包含 function_id、contract_version、
contract_digest 和 entry_key。entry_key 是唯一 u32 分派索引，所有项目从同一已批准 module_digest 解析。
nodes.json 与 section 不一致时拒绝，不能调用 guest describe() 协商。
打包器从这些 section 合并生成 nodes.json；多模块的库级字段必须完全一致，函数 ID 不得重复。
这样完整签名来自最终静态字节，不需要执行 guest 或另扫源码来补齐描述。

Rust 目标固定项目工具链 `1.100.1` 与 `wasm32-unknown-unknown`，guest 使用 panic=abort。
目标默认启用的 WASM 特性会随 Rust/LLVM 演变，最终字节仍须走上述验证；不能靠 target 名称
代替可移植性验证。超出 profile 的 std/第三方产物由 SDK 报告或改构建配置，不能 silently 扩大
允许集。依据：[Rust WASM 目标](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html)。

## 6 ABI 与 Wire v1

```text
memory: wasm memory32
cell_abi_version() -> i32
cell_alloc(len: i32) -> i32
cell_invoke(entry_key: i32, request_ptr: i32, request_len: i32,
            response_meta_ptr: i32) -> i32
```

ABI 版本函数返回整数 1；所有地址/长度/entry_key 按 u32 位模式解释，返回指针 0 表示分配失败。
执行阶段宿主调用 alloc 申请请求区和 8 字节响应描述符，先验证两者非零、内存内且互不重叠，
再写入请求并将描述符置零。长度 0 不作为合法请求；不允许分配器返回重叠区。
invoke 返回 0 表示业务成功、1 表示已声明业务错误；其他整数是协议失败。trap 单独归类。

描述符为小端 `(response_ptr:u32,response_len:u32)`。完整响应非空且不与请求区或描述符重叠；
读取前检查 u32 加法溢出、当前 memory 边界、长度限额和 UTF-8；memory.grow 后刷新视图。
复制到宿主有界 staging 后解析，全部校验通过才提交。每调用新 Store/实例/arena；销毁回收，
不调用 guest free，不把 guest 内存指针传给下一节点。版本查询、alloc、invoke 共享一次 fuel/
墙钟额度，禁止每个 export 重置。宿主准备/排队/编译另记预算。

Wire 不采用规范编码作为运行前提，但必须通过相同严格 JSON 和 ScalarValue 校验。
request 正文形状固定为以下示例；function/entry_key 绑定来自冻结 section，不信任重复的任意路由字符串：

```json
{"wire_version":1,"inputs":{"value":{"kind":"integer","value":"9223372036854775807"}},"parameters":{}}
```

成功返回 `{"wire_version":1,"outputs":{"result":{"kind":"integer","value":"9223372036854775807"}}}`。
失败返回 `{"wire_version":1,"error":{"code":"org.example.math.invalid_input","message":"输入不满足要求","field":"value"}}`；
field 可省略，若出现须指向当前合同字段。message 最多 4096 UTF-8 字节。业务 code 必须存在于
该函数 errors 集合；未声明码、宿主错误码、成功状态携带 error 或错误状态携带 outputs 均为协议失败。
预留的 SDK 错误在宿主侧分类，不作为 guest 可以任意填入的业务码。

inputs/parameters/output keys 必须与冻结签名完全对应。调用前默认值已经在宿主展开；guest 不能
自行补默认值来掩盖传输缺字段。Unknown/duplicate keys、空字段名、额外输出和输出约束违规均拒绝。
一个返回 tuple 作为完整 outputs 一次接纳，不能先发布其中一个成员。

## 7 包索引与完整性

包由 manifest.json、nodes.json、code 下标准 WASM、静态 docs/resources/license 文件和 index.json
组成。manifest 指定 schema/包 library 身份/profile/模块路径与 entry 绑定，不包含 package_digest。
nodes.json 是第 1 节 LibrarySpec，摘要不随 ZIP 压缩器改变。

manifest 的 v1 字段固定如下；该包信封在 M2 实现，不等于 M0 已有包 decoder。
每个 module 的库与 entry 从静态 section 核验；functions 必须恰好分布到这些模块，不能重复
提供同一函数版本。必需 license 文件存在且被索引；docs/resources 只作为静态载荷。

```json
{
  "schema_id": "cell.blueprint_function_package",
  "schema_version": 1,
  "library": {
    "id": "org.example.math",
    "namespace": "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",
    "version": "1.0.0"
  },
  "nodes": "nodes.json",
  "license": "license.txt",
  "modules": [
    {"path":"code/math.wasm","abi_version":1,"profile":"cell.scalar.v1"}
  ]
}
```

上面只演示包形状；实际 nodes.json 必须声明 compute Task，不能将第 1 节 lerp Function 原样
绑定到 scalar guest。开发者可发布同算法的独立 Task 合同；打包器不会自动更改 call_kind。

路径采用 `/` 分隔的相对小写 ASCII 路径；段只含 `[a-z0-9._-]`，不允许空段、`.`、`..`、
反斜线、冒号、绝对路径、NUL、symlink、重复条目或大小写别名。单路径最多 240 字节。
包 v1 拒绝 ZIP 内的嵌套归档作为可执行资源，不跟随路径或 URL 读取索引外的内容。

index.json 形状为 `{"schema_version":1,"files":[{"path":"code/math.wasm","length":123,
"sha256":"sha256:<64 lowercase hex>"},...]}`。files 按 path 的 ASCII 字节升序，列举除
index.json 本身以外的每一个常规文件；length 是原始字节数，sha256 是原始文件字节的 SHA-256。
未索引文件、遗漏的必需文件、长度/摘要不符均拒绝。index 以 JCS 编码；package_digest =
`SHA256(UTF8("cell.function-package.v1") || [0x00] || JCS(index))`，排除自身避免循环。
module_digest 为原始 WASM 文件字节的 SHA-256，不先 strip section。可选外部签名在此版本不定义。

包探针默认最多 128 文件、总展开 16 MiB、单模块 8 MiB、nodes.json 1 MiB、index.json 64 KiB，
单文件解压比最多 100:1；压缩流实时计数，不能解压完成后才检查。最终产品限额在 M5 另行冻结。
全部静态验证先进入 sealed import；Project Command 一次发布，错误不留下部分库资产。

## 8 后端实现、依赖锁与平台矩阵

2026-10-13 M2 已加入 **Wasmtime 49.0.2** 并通过锁定工具链构建，
官方 tag 的 MSRV 为 1.96.0；版本号低于当前 Rust 1.100.1 仅说明声明层兼容，仍须实际 locked 构建。
当前 Cargo features 为 `default-features=false` 加 `std/runtime/cranelift/gc`。
`gc` 在该版本编译期开关同时支撑 reference-types，并非允许 GC 提案；运行 Config 与前置验证仍
关闭 GC、typed function references 等 profile 禁止项。不启用 WASI、Component Model、threads、
async、全局磁盘 cache、pooling、parallel-compilation。同步 guest 在有界后台线程执行，Task
异步语义由 Cell Runtime ticket 提供。依据：[Wasmtime v49.0.2 manifest](https://github.com/bytecodealliance/wasmtime/blob/v49.0.2/crates/wasmtime/Cargo.toml)、
[工具链声明](https://github.com/bytecodealliance/wasmtime/blob/v49.0.2/Cargo.toml)。

共享静态验证使用 **wasmparser 0.258.3**，与该 Wasmtime tag 使用的版本对齐；其 crate 元数据
声明 MSRV 1.85.0，当前 features 为 `std/validate/features/simd`、关闭 defaults。simd 解析支持
用于识别并拒绝禁用指令，不代表 profile 允许 SIMD。Native 与 Web 共用同一允许集测试向量。
依据：[wasmparser 发布元数据](https://crates.io/api/v1/crates/wasmparser/0.258.3)。

这些依赖已在 workspace.dependencies 精确锁为 `=49.0.2`、`=0.258.3`，Cargo.lock 与依赖政策
同步更新。加入时复核官方发布与安全公告，49.0.2 包含 49.0.1 的安全修复；已有锁定依赖
未顺带升级。打包另使用锁定 wasm-encoder 与 ZIP decoder，特性以根 Cargo manifest 为准。
更换实现须同步本节与相关向量；后续执行统一 --locked。

| 平台 | M2 路线 | 当前状态与通过门 |
| --- | --- | --- |
| macOS aarch64 | Wasmtime/Cranelift 后台执行 | 实际 release guest 与 release 宿主已运行；完整证据见阶段进展 |
| macOS x86_64 | 相同 Native 协议 | 待目标机器构建/执行，不以 arm64 结果代替 |
| Windows/Linux | 候选 Wasmtime 支持路径 | Cell 本功能未验证，不列已发布支持 |
| Chromium / Firefox / Safari 桌面 | 同源专用 Worker + 原始 guest WASM | Chromium 已执行实际探针；Firefox/Safari 尚未验证，精确版本见证据 |
| iOS/Android/WebView | 暂不列产品支持 | 另列内存/后台限时/发布政策探针 |

Web 不引入 Wasmtime。worker.js 作为 Cell 随附静态文件，主控持有 deadline/terminate，guest 不
提供任意 JS。以完整本地静态服务验收离线，不使用 file URL 推断产品行为；CSP 的 worker-src
与 WASM 编译策略分别验收。仅 WebAssembly.validate 成功不等于 Cell profile 合格。
依据：[CSP WASM 控制](https://www.w3.org/TR/CSP3/#wasm-unsafe-eval-usage)。

## 9 M2 双宿主探针配置与验收计划

下表是待执行探针的固定起始档 `scalar-probe-1`；不是性能实测或生产承诺。Native/Web 使用同一
WASM digest、相同 inputs 和相同有限结果/错误向量；fuel 仅 Native 有，墙钟超时两端都有。

| 资源 | 起始限额 |
| --- | --- |
| 每次 request / response | 各 64 KiB；JSON 深度 8，单字符串 32 KiB |
| 内存 | maximum 至多 512 个 64 KiB 页，即 32 MiB |
| table | 至多 4096 项；functions 10000、globals 1024；单模块 8 MiB |
| guest 墙钟 | 从版本查询前开始，累计 2 秒；排队/编译另计 |
| Native fuel | 每调用 10,000,000；该值随引擎版本记录，非跨引擎指令单位 |
| Native epoch | 10 ms tick，以取消/截止触发 trap；不是精确 CPU 时间 |
| 准备队列 | 1 个并发编译、最多 4 个待编译；10 秒准备截止 |
| Task | 每项目 2 个活跃任务、16 个排队任务；输出 staging 总计 1 MiB |
| 模块缓存 | 仅进程内，最多 8 个 module；原始模块字节总计 32 MiB |

fuel/epoch 不限制编译成本；10 秒准备截止只停止接纳迟到结果，不声称能抢占进程内编译器。
原生编译器峰值/RSS 必须独立观测，不能用原始模块缓存字节冒充编译后机器码内存上限。
需要硬进程资源上限时先增加隔离进程，不虚报进程内机制已提供。Web Worker 终止无需客体合作，
外部接纳门仍处理已经在途的消息。依据：[Wasmtime 中断](https://docs.wasmtime.dev/examples-interrupting-wasm.html)、
[Worker 终止](https://developer.mozilla.org/en-US/docs/Web/API/Worker/terminate)。

探针按下列顺序实施，各项记录 Native 和各浏览器的真实状态：

1. SDK 生成 identity_i64、lerp、Unicode 字符串拼接、tuple 结果和显式业务失败；真实算法在 guest 中，
   宿主不得返回预写结果。编译一次后两宿主执行同一原始字节，核对实际 module_digest。
2. 边界向量包括 i64 min/max、2^53±1、空/中文字符串、非法 Unicode、f64 -0、最大有限数与溢出。
   Rust 直接函数、Native guest、Web guest 三条路径归一化一致。
3. 注入坏版本、缺导出、错签名、非法 imports、start、禁用指令、缺 memory max、超 table，
   确认实例化前拒绝。别名和 cfg 不得使静态描述与最终适配器漂移。
4. 恶意/错误 ABI：分配失败、重叠区、加法溢出、越界、memory.grow、错误 UTF-8、重复 keys、
   不匹配结果字段、未声明错误码、过大返回和 partial tuple 均被拒绝。
5. guest 死循环、深递归、内存耗尽、排队取消、运行取消和完成竞争；只接纳一次终态，迟到输出释放。
   Run 暂停只阻止恢复，不暂停已启动 guest 的截止；蓝图断点等待本身不占 guest 墙钟。
6. 记录冷编译、热缓存、实例化、编码/复制、算法、校验、接纳、峰值内存和取消时延。
   安装包体积、50 次热调用样本和每轮清理后的内存趋势分别留证；不从相加测试推出大任务性能。
7. 后续 M2A 才接实际 Cell Task 恢复、GUI 导入/保存重开、无窗口 Command、Owner 关闭、缺包和升级。

探针输出根目录为 `/Volumes/App/codex/cell/blueprint-function-library/m2/`，记录 source HEAD、
Rust/lock、engine/browser 精确版本、profile、digest、完整配置与原始错误。通过后再发布平台
支持声明；未运行的目标保持未验证。M3 的 Bytes 将使用新 profile 或明确扩展版本，不改写
scalar v1 的含义或把临时 bytes token 伪装成此处的 string。

## 数值边界扩展

`value_type: "number32"` 表示 finite → binary32 舍入 → finite → 负零归一 → min/max 校验。
min/max 保持声明的 binary64 数值，不先舍入边界以放宽合同。六种窄整数仍使用 `integer`，
其固有 min/max 由实际 SDK trait 生成，作用于输入、参数和输出。默认值在 const 静态记录
与 Native wrapper 的同一检查路径归一；空范围、非法默认值及舍入后越界拒绝。
raw field type tag 4 对应 Number32，既有 tag、ScalarValue 与 Wire version 1 保持原义。
