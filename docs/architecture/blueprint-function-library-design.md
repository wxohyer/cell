# 蓝图函数库统一设计方案

> 状态：2026-10-11 已批准分阶段实施；M0 契约与实现状态见[里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-milestones.md)。
> 源码核对基线：`5730aef29c9054435b6ccadc5e83f4f9f35aa2e6`，核对开始时工作区干净。
> 本方案统一内置 Rust 函数与外部 WASM 函数的描述、作者引用和调用语义；未完成阶段不视为已可用能力。
> 实施拆分与验收见[实施里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-milestones.md)。

M0 已明确的字段与编码以[标量契约 v1](../history/blueprint-function-library-contract-v1.md)和对应 Rust 校验为准；
本页描述总体范围及后续演进，不把后续 Bytes、复合类型或 Host 能力算作标量 v1。

蓝图函数库允许开发者通过 Rust 标签发布函数，让用户从同一个节点面板查找、创建、连接和运行。
内置函数随 Cell 构建，外部函数编译为标准 WASM 节点包后导入项目。两类函数共用静态契约与编译校验，
具体执行由受控后端承担。项目保存稳定引用和精确依赖，不保存函数指针、Worker 或客体内存。

本方案沿用《Cell 可执行项目与 WASM 节点扩展设计》v0.2 的静态描述、项目内嵌包、Task 调度、
调用隔离和双端探针方向，并补充内置函数、标签、现有 Pure 语义、类型映射和临时结果接入。
该 PDF 是 2026-10-05 的提案，其旧源码定位和协议名不视为当前实现。

## 1 目标与首版边界

### 1.1 使用体验

开发者写普通 Rust 函数及标签，SDK 生成节点签名、调用适配和库目录。发布外部库时，打包工具输出
WASM、静态描述、完整性索引、帮助和许可。用户导入一次，即可在节点面板按名称、分类和输入类型查找。
节点以普通数据引脚、执行引脚、属性控件和诊断呈现，不要求用户理解 ABI。

兼容的 Cell 已具备本底座后，新增符合契约的外部算法无需修改 Cell 业务代码或重新编译主程序。
新增文件、网络、GPU、场景写入等宿主能力仍须由 Cell 正式实现，节点包声明不能自行授予能力。

### 1.2 支持矩阵

“内置”描述来源，不等于“只能在 Native 执行”。内置 Rust 也可以编进 Cell Web 主程序；
耗时任务可以作为随应用分发的标准 WASM，在两端使用客体后端。

| 来源与调用 | 首版决策 | 图中形态 | 执行位置 |
| --- | --- | --- | --- |
| 内置纯计算 Function | 支持 | 数据输入输出，无执行引脚 | 已注册的有界 Rust 适配器，Native/Web 各自构建 |
| 内置只读查询 Function | 支持受控 QueryContext | 数据输入输出，无执行引脚 | 正式 Host 查询边界 |
| 内置 Impure Function | 支持短时同步效果 | exec/then 加数据引脚 | 正式 Host 效果与安全点边界 |
| 内置计算 Task | 支持 | exec/then 加数据引脚 | 首版优先作为应用随附 guest WASM，两端共用任务后端 |
| 外部 WASM 计算 Task | 支持 | exec/then 加数据引脚 | Native 后台 guest 执行器；Web 专用 Worker |
| 外部 WASM Function | 首版拒绝，后续独立里程碑 | 暂不提供数据节点或同步效果节点 | 需要证明有界同步执行或调整 VM 执行位置 |
| 外部写场景、文件、网络等 Task | 首版拒绝 | 显示需求与不可执行原因 | 后续逐项扩展 Host 能力 |

首版支持固定端口、标量与后续里程碑中的 Bytes，不支持任意原生动态库、跨调用客体状态、
插件自定义 UI 脚本、自动热替换、任意 Rust 类型导出或跨包重入调用。
标准主机节点、蓝图编写的 Function/Task 继续存在；函数库不重写整个节点系统。

## 2 最初基线与具体缺口

本节保留方案实施前的源码基线，不是当前能力清单。M0–M5 的实际实现、依赖、
测试与产品验收见[阶段进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)；
用户已批准继续 [M6 五类能力](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6-plan.md)。

以下是核对基线的源码事实；下文拟议类型名均非现成接口。

| 位置 | 已有事实 | 本方案增量 |
| --- | --- | --- |
| [NodeTemplate 和 FunctionPurity](../../blueprint_definition/src/types.rs) | 模板封闭枚举；Pure/Impure；逻辑与表现分开 | 一种 LibraryCall 模板、库调用属性、逐节点效果解析 |
| [作者定义](../../blueprint_definition/src/behavior.rs) | Function/Task/稳定 PortId；Task 不能标现有 Pure；PortDeclaration 没有通用默认值 | 独立库导入与 CallableSpec，不伪造 InterfaceDeclaration |
| [节点签名](../../blueprint_definition/src/signature.rs) | 按模板与上下文生成签名 | 冻结库目录解析、缺失时静态占位 |
| [节点面板](../../frontend/blueprint/src/blueprint_palette.rs)、[语义目录](../../editor/blueprint/src/semantics.rs) | 从 NodeTemplate::ALL 构建 | 各自投影同一 CallableCatalog，支持多个条目对应一个模板 |
| [编译输入](../../editor/blueprint/src/program_compiler.rs) | definition、初值、bindings、host_specs；无函数库目录 | 新增冻结目录输入与已解析绑定；编译中不读存储 |
| [HostOperation](../../blueprint_definition/src/host_operation.rs)、[Host 协议](../../blueprint/src/program.rs) | HostOperation 及现有任务请求封闭 | 新增通用库调用协议，保留已有 HostOperation 语义 |
| [Pure 查询测试](../../blueprint/src/invocation_function_tests.rs)、[VM](../../blueprint/src/invocation.rs) | Pure 可包含 HostQuery；Function 可 CPU Yield 但不能等待 Task | 细分读取、确定性和等待，不自动把现有 Pure 当输入确定 |
| [运行值](../../blueprint/src/value.rs)、[受控类型](../../blueprint/src/controlled_value.rs) | Int 为 i64；Float 为 f64；名义类型来源绑定真实 Definition；无 Bytes | 基础类型严格适配；Bytes 与包来源类型分阶段新增 |
| [HostDispatcher](../../runtime/src/host.rs)、[完成门](../../runtime/src/scheduler.rs) | 任务作用域、票据、引用和队列预算；拒绝迟到或重复完成 | 扩展执行桥与结构化诊断，复用唯一调度器 |
| [冻结运行输入](../../app/cell_editor/src/run_input.rs) | 精确 revision、作者 fingerprint、资源闭包 | 纳入库资源、锁与模块 blob；活动运行不跟随作者升级 |
| 导入准备（`../../project/src/import_prepare.rs`）、[Session 端口](../../project/src/session_port.rs) | stage/seal/prepare/apply 与原子发布 | 库领域 Adapter 和依赖解析；Project 不依赖 WASM 引擎 |

最初基线的 Cargo manifest/lock 没有 Wasmtime 执行后端；M2 随后已接入锁定后端。
Cell 自身可构建到 Web 不等于可导入用户 WASM，后者已有独立的静态包与双宿主验收。
当前 `ResumePayload::HostTask` 的错误为 String，恢复错误会终止当前任务；不存在通用失败执行引脚。

## 3 核心决策

1. 统一的是 CallableSpec、稳定引用、类型校验、节点发现和执行结果合同；平台引擎保持窄适配。
2. 新增通用 LibraryCall；一个库里的每个函数成为目录条目，不逐函数增加 NodeTemplate 或 HostOperation。
3. `pure/impure` 必须由作者明确声明；`call = function/task` 也必须明确，互不推导。
4. 读取依赖、确定性与状态归属独立保存；标签不是纯度证明，也不是权限。
5. 首版外部 WASM 只支持 Task；即使算法纯计算，仍通过执行流等待结果。
6. 编译和运行只消费冻结目录及字节；不在打开、浏览、搜索或创建节点时运行客体。
7. 作品修改统一经 Project Command，运行修改遵守现有 Host；两者不互相替代。
8. 缺库工程可读写，执行必须解析真实契约；占位端口不能成为运行权威。
9. 首版缓存只在现有求值阶段内；Task 不自动记忆结果，不引入跨运行缓存。
10. 首版取消不回滚已发生效果，不自动重试；只接纳一个终态，迟到结果必须回收。

## 4 概念与模块归属

### 4.1 三种库和一个发现入口

| 概念 | 正文和实现归属 | 在面板中的呈现 |
| --- | --- | --- |
| 蓝图代码 Library | 现有 BlueprintLibraryDocument；函数体是图 | 蓝图函数，沿用现有调用入口 |
| 内置函数库 | 应用构建注册；Rust 或应用随附 WASM | 函数库条目，标注内置与调用类型 |
| 外部函数库 | 项目保存节点包、锁和静态描述；标准 WASM 实现 | 函数库条目，显示来源、版本与可用状态 |

统一搜索不改变三个实现来源的权威。CallableCatalog 是已注册内置描述与项目静态包的只读解析结果，
以 CatalogRevision 标识可重建投影。UI 搜索索引、Agent 分页和编译快照都是该目录的消费者，
不能各自维护一份可编辑签名。目录版本不是 ProjectRevision。

### 4.2 责任映射

| 模块 | 责任 | 不承担 |
| --- | --- | --- |
| blueprint_definition | 持久库引用、库调用属性、纯描述 DTO、结构与预算校验 | 引擎、包 I/O、Widget、函数指针 |
| blueprint | 编译调用表示、值协议、Function/Task 调用语义与源定位 | 读取包文件、平台线程、项目保存 |
| cell_runtime | 作用域、任务接续、结果接纳、Bytes 生命周期与预算 | 作品作者状态和第二 VM |
| blueprint_editor | 目录消费、签名适配、作者 reducer、编译、项目 Adapter | 执行客体和独立保存历史 |
| frontend/blueprint | 搜索、节点、标准属性、帮助和诊断投影 | 直接修改图或启动客体执行 |
| 拟议 SDK 与宏 crate | 类型适配、元数据生成、库声明、WASM 入口 | Cell Editor、ProjectSession、宿主权限实现 |
| 拟议包与执行适配模块 | 静态校验/打包；Native/Web 后端及 Host wrapper | 接管蓝图调度或绕过 Command |
| app 组合根 | 注册内置库、选择执行后端、授权与运行接入 | 被正式库反向依赖 |

拟议 SDK 可分为 `cell_blueprint_function` 与 `cell_blueprint_function_macros`，方便外部开发者独立依赖。
其元数据依赖纯定义，客体 Wire 类型由 SDK 承载；外部 guest 不需要依赖整个 blueprint/runtime。
Native Engine 只在目标平台适配模块中引用。具体包拆分在 M0 形成依赖图后落实；禁止为名称统一
把 Wasmtime 引入 blueprint_definition 或把具体函数库反向塞进 blueprint。
基础 math 函数通过上层适配函数导出，math 本身不依赖蓝图 SDK。
所有新增依赖边同步更新[依赖规则](dependencies.md)与[可执行政策](../../scripts/workspace-policy.json)。

### 4.3 总体数据流

```text
Rust 函数与标签
  → SDK 生成 CallableSpec + 类型适配 + 分派
  ├─ 内置：应用注册表 + 精确库发布清单
  └─ 外部：静态节点包 + WASM + 完整性索引
        → Project Command 导入、锁定
  → CallableCatalog
        ├─ GUI / Agent / CLI 发现与创建
        └─ 编译冻结签名与实现绑定
  → LibraryCall 编译节点
        ├─ Function：受控同步调用
        └─ Task：Runtime ticket → 后台执行 → 完成门
  → 类型、引用、权限、预算校验 → 数据结果 / 运行效果
  → 需要永久保存的结果另经 Project Command
```

## 5 标签与 SDK 契约

以下语法是待实现的 API 设计示例，不能作为当前可运行代码。

### 5.1 纯计算 Function

```rust,ignore
#[blueprint_function(
    id = "lerp", version = "1.0.0",
    name = "线性插值", category = "数学/插值",
    pure, call = "function", reads = "inputs", deterministic,
    inputs(
        a(id = "a", default = 0.0),
        b(id = "b", default = 1.0),
        t(id = "t", default = 0.5)
    ),
    outputs(result(id = "result"))
)]
/// 按 t 在 a 与 b 之间线性插值；允许 t 超出 0 到 1。
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
```

函数 ID 在库内稳定，完整身份由库 ID 与函数 ID 组成。每个输入、输出和属性显式声明稳定 ID；
Rust 参数名仅用于生成绑定，改名时保留 ID。没有返回值时无 outputs；一个返回值也显式声明输出 ID。
不从声明次序、显示名称、Rust 模块路径或随机 ID 推导已发布端口身份。

### 5.2 计算 Task 与固定属性

```rust,ignore
#[blueprint_function(
    id = "compress", version = "1.0.0",
    name = "压缩字节", category = "数据/压缩",
    pure, call = "task", reads = "inputs", deterministic,
    inputs(source(id = "source")),
    parameters(level(id = "level", default = 6, min = 0, max = 9)),
    outputs(result(id = "result"))
)]
pub fn compress(source: Bytes, level: i64) -> NodeResult<Bytes> {
    // 业务实现由作者提供；Bytes 在 M3 才开放。
}
```

`call = "task"` 表示 Cell 的调用调度方式，不要求 Rust 函数写成 async。
WASM 客体函数可同步计算，宿主在后台运行它并等待完成。
input 可连线，并允许未连线时使用经验证的默认值或作者覆盖；parameter 是不连线的持久属性。
两者共同构成 Rust 实参，同一参数不能同时列入两处。改变 input/parameter 分类属于契约变化。

### 5.3 查询与效果上下文

```rust,ignore
#[blueprint_function(
    id = "read_value", version = "1.0.0",
    pure, call = "function", reads = "host",
    inputs(target(id = "target")), outputs(value(id = "value")),
    capabilities("ui.read_value")
)]
pub fn read_value(ctx: &QueryContext, target: UiHandle) -> NodeResult<f64> {
    ctx.read_value(target)
}

#[blueprint_function(
    id = "set_value", version = "1.0.0",
    impure, call = "function", reads = "host",
    inputs(target(id = "target"), value(id = "value")),
    capabilities("ui.set_value")
)]
pub fn set_value(ctx: &mut EffectContext, target: UiHandle, value: f64) -> NodeResult<()> {
    ctx.set_value(target, value)
}
```

QueryContext/EffectContext 是 SDK 注入参数，不生成 pin。它们只包装正式 Host 能力，不暴露
Widget、ProjectSession、场景正文或可任意转型的 Rust 对象。ctx 不能逃逸本次调用。
以上宿主操作先作为内置示范；外部首版禁止这些接口。
Task 不持有借用的 EffectContext；准备阶段冻结输入，后台计算，完成后由宿主接纳。

### 5.4 标签字段规则

| 字段 | 规则 |
| --- | --- |
| id、version | 必填；稳定函数 ID 与公开契约版本，不能用标题替代 |
| pure / impure | 必选且互斥；不指定时报编译错误 |
| call | 必填 function 或 task；不按 async、返回值或 purity 猜测 |
| reads | 默认 inputs；host 必须声明并申请 Query/EffectContext 与能力 |
| deterministic | 默认未承诺；只允许输入与明确快照决定结果的声明，host 可变查询不能标记 |
| inputs / parameters / outputs | 稳定 ID 必填，完整覆盖业务参数和输出，跨三组不能重复 |
| name、category、doc comments | name 默认 Rust 名称，category 默认库分类；说明不影响身份 |
| default、min/max、长度/单位等 | 进入正式校验；语义单位必须在类型或参数中表达，不仅作为显示文字 |
| capabilities | 声明上限，实际调用还取授权、平台与运行策略交集 |
| state_model | 首版固定 invocation，拒绝跨调用客体状态 |

标签中的 purity/reads 是作者语法，序列化 CallableSpec 只保存归一化的 effect、call_kind、
determinism、state_model 和能力集合；UI 的 pure/impure 显示从 effect 投影，不保存可冲突的第二组字段。
CallableSpec 还包含精确函数身份、端口/属性/类型声明、错误码目录、文档与示例，以及实现引用。
`errors(...)` 可声明有界的包命名空间业务错误；SDK 基础错误由固定目录提供，NodeResult::Err
必须转换到这两个目录之一。未知 guest 错误码归为协议错误，不让客体冒充宿主权限或预算判定。

契约摘要投影包含身份、call/effect/determinism/state、稳定端口与类型、默认值存在位及值、约束、
能力、错误码和重试建议。集合按稳定 ID 规范排序，默认值的有序数组保持次序，以版本化规范编码
加域前缀求摘要。标题、帮助、分类、UI 排序和实现地址不参与契约摘要；实现字节单独锁定。
任何会改变数值解释的单位或适配规则属于类型合同，必须参与摘要。M0 固定完整投影与黄金向量。

### 5.5 宏与库级汇总

属性宏生成元数据构造器、类型转换适配器及错误映射，保持原函数可由普通 Rust 调用和测试。
库级宏显式列出导出函数，不采用运行时扫描源码、链接器构造函数或全局可变自注册：

```rust,ignore
blueprint_library! {
    id: "org.example.math",
    namespace: "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",
    version: "1.0.0",
    functions: [lerp, clamp, remap],
}
```

显式列表定义导出集合；每个函数的签名、分类和端口只写在函数标签处。
示例 namespace 仅作展示；SDK 新建库时生成自己的值，已发布后不重生成或从示例复制。
内置模式生成静态注册入口；外部模式生成 NodeSpec、WASM 分派表与不执行的 custom section 索引。
SDK 构建工具提取最终 WASM 的静态 section，再生成 nodes.json 并交叉验证指纹。
打包器不实例化 guest 获取描述；同源生成仍须验证最终字节，不能当作安全证明。
宏不在展开阶段猜测类型别名；生成受限类型 trait/const 描述，由 Rust 类型检查后的编译期编码形成
section。M0 必须验证别名、SDK crate 重命名和 cfg 平台差异，不能把源码类型名称当成最终类型契约。

第一版只导出非泛型、非 async、非 unsafe、无 self 的自由函数。关联方法通过自由函数包装；
数据参数采用受支持的拥有值，拒绝普通引用、可变引用、raw pointer、trait object、闭包和隐式生命周期。
Context 是唯一受控借用例外。类型转换 trait/代码生成负责让别名经过 Rust 类型检查，不用字符串名称
猜测实际类型。外部作者不能自定义一个转换器就绕过白名单发布任意 ABI。

tuple 返回按显式输出 ID 映射，只有整个 tuple 校验完成才接纳；`()` 对应零数据输出。
`Result<T, E>` 仅支持经 SDK 明确注册的有界错误转换，便捷别名为 NodeResult<T>。
Err 走第 10 节的失败协议，不自动生成 error Pin，不默认为零值。

普通 Rust 属性宏不能完整证明传递调用没有外部读取或修改；可证明的签名/Context 冲突在编译期拒绝，
内置库由代码审查和测试约束，外部库再通过 imports、隔离和额度限制实际能力。
依据：[Rust 属性宏输入与展开边界](https://doc.rust-lang.org/reference/procedural-macros.html#attribute-macros)。

## 6 效果与调度语义

### 6.1 保持当前 Pure 的含义并补足细分

库标签 `pure` 的含义定为“不产生外部业务写效果”；`reads = inputs` 再表达只依赖输入，
`reads = host` 表达受控查询。这样与现有 Pure 允许 HostQuery 的事实衔接，又不把查询当作数学纯函数。
内部归一化为 `effect = compute / query / write`；这是从 purity 与 reads 得到的唯一事实，
不再要求作者手填一组可能矛盾的 effect。

`deterministic` 是对成功结果的承诺；它不承诺任意设备上均不超时或不耗尽预算。
同一程序集、输入、固定依赖和数值规则下进行比较，浮点按契约容差，不默认跨后端位级相等。
随机种子作为显式输入且算法固定时可声明确定；读取随机源、系统时钟或消费全局状态不能声明。
日志输出等业务可观察效果属于 impure。Task 的宿主进度与运行诊断可作为非业务遥测，但不可驱动
算法结果或蓝图控制流；首版不缓存 Task，不能据此承诺这些遥测恰好输出一次或永不丢弃。

### 6.2 组合与 Pin 规则

| 库声明 | 归一化效果 | 执行引脚 | 是否可在蓝图 Function 中调用 |
| --- | --- | --- | --- |
| pure + inputs + function | compute | 无 | Pure/Impure Function 均可 |
| pure + host + function | query | 无 | 可；保持既有 Pure 查询规则 |
| impure + function | write | exec/then | 仅 Impure Function；具体结构效果遵守现有同步限制 |
| pure + task | compute 或 query | exec/then | 不可，必须在允许等待的调用链 |
| impure + task | write | exec/then | 不可；外部首版不开放 |

库级 pure Task 是独立 CallableSpec 的效果描述，不把现有 InterfaceDeclaration 的 Task.purity 改为 Pure。
蓝图图函数的 Pure 校验同时检查后代调用是否写外部状态或等待；纯计算 Task 仍因等待被拒绝。
Function 的 CPU slice Yield 保留同步段，不等于 Delay/HostTask 的业务挂起。
一个函数的 Function/Task 形式是不同契约；切换调用方式影响执行 Pin，必须显式升级重绑定。

LibraryCall 模板无法通过固定 `NodeTemplate::has_external_effect()` 判断所有实例。
新增按已解析签名查询节点效果/等待性质的共同入口，编译、函数抽取、验证、调试和缓存共用。
未解析节点不能默认当作 pure；禁止仅为显示而隐藏执行 Pin 改变语义。

### 6.3 缓存与调用次数

首版只复用 VM 已有的 invocation/frame/求值阶段缓存，完整考虑输入、局部变量 epoch、Host epoch、
恢复阶段与冻结实现。M1 直接拒绝没有完整 Host epoch 失效机制的 Query 注册，不只关闭 Query
本节点缓存而让依赖它的父节点或 Pure Function 继续缓存。进入现有数据需求缓存路径的 compute
Function 必须声明 deterministic；未承诺确定性的 compute 首版须由作者显式改声明为 Task 或
Impure Function，编译器不自动改变执行引脚或调用方式。
新增编译验证确保效果、读取与缓存资格传递到依赖闭包，不能只检查叶子节点。

Impure Function 和所有 Task 使用 EffectCallId 与访问序号：同一次执行流到达执行一次，
读取第二个输出不重跑函数；循环下一次到达是新的调用。任务即使 deterministic 也不自动跳过、合并或重试。
后续结果缓存须单独定义版本键、权限、失效、诊断与成本语义，不从 `pure` 标签直接开启。

## 7 类型与值映射

### 7.1 首版基础类型

| Rust 类型 | 蓝图类型与运行值 | 校验与阶段 |
| --- | --- | --- |
| bool | Boolean / Value::Bool | M1；不把 0/1 当隐式布尔 |
| i64 | Integer / Value::Int | M1；Wire 使用规范十进制字符串，JS 不经过 Number |
| f64 | Number / Value::Float | M1；只允许有限值；两端适配器都将负零归一为正零 |
| String | String / Value::Str | M1；有界 UTF-8；不自动混同 Text/Name |
| () | 无数据输出 | M1 |
| 固定 tuple | 多个命名输出 | M1；成员均须支持，显式输出 ID |
| Result<T, E> | T 的输出或调用失败 | M1；受限错误转换，不是新的动态 Pin |
| i8/i16/i32/u8/u16/u32 | Integer 加固有范围与声明范围的交集 | M3A 已实现；进入函数前检查范围，不截断或回绕 |
| f32 | Number / `number32` binary32 转换声明 | M3A 已实现；显式舍入、有限性与舍入后约束检查，签名保留该规则 |
| SDK Bytes | Bytes / 不透明运行期引用 | M3B Runtime、M3C scoped SDK/双端真实算法已实现；App/GUI 继续 M3D；无持久字节默认值 |
| SDK Color/Vector | 现有 Color/Vector | M4；逐分量有限性与数值规则 |
| SDK Handle/Resource | 现有类型化引用 | 内置受控适配；外部首版只给字节快照，不传活动对象身份 |

M1/M2 不直接支持 u64、usize/isize、char、Option、任意 Vec/HashMap/struct/enum。
所有函数调用的输入与输出边界执行相同有限性和负零归一规则，包括不经过 JSON 的内置 Rust 适配器；
默认值与范围校验消费归一后的值。M3 的 f32 舍入也在共同适配层执行，Native/WASM 行为一致。
u64 全范围无法放进当前 i64，不能用字符串伪装成 Integer；需要显式领域编码或后续正式类型扩展。
Vec<u8> 不默认为数组或 Bytes，作者使用 SDK Bytes 表达边界。
类型相容规则由 Cell 定义；库调用适配不沿用所有宽松 cast，也不通过 Any/Object/String 绕过检查。

### 7.2 复合类型与稳定来源

M4 才开放受限 List、Record、tag Enum。使用显式 derive/声明注册固定 TypeId、FieldId、VariantId，
禁止递归无限类型和动态字段，沿用现有 TypeTable 预算与构造校验。
List 必须映射到具名且有限容量的 Array 类型；tag Enum 首期无 payload，Option、携带数据的 enum
与跨库嵌套类型仍不支持。一个库必须带齐自身类型闭包，不能先用匿名 JSON record 代替它。

当前 TypeKey 来源固定为 DefinitionSourceKey。拟议演进为带标签的 TypeSource：
`Definition(现有完整来源)` 或 `Library(精确库来源与契约)`；保留现有 Definition 身份完整性。
作者侧新增明确 LibraryType 引用，与运行编译的来源解析对应；不伪造 DefinitionId、ImportId 或
FrozenResourceRef 来冒充另一个蓝图的公开接口。不同包摘要或不同库类型版本默认不相等，
跨版本转换只能经过显式转换函数。平台函数指针和打包次序不参与 TypeId。

Wire 仅是 TypeTable 校验后的传输表示。解析成功、字段形状相同或 Rust 内存布局相同，均不授予名义类型相等。
同库多个函数共享同一类型声明；类型签名是统一目录的一部分，不在每个节点复制第二套权威。

### 7.3 Bytes 与临时输出

新增 Bytes 是正式运行值扩展，不把临时 buffer 伪装成 FrozenResourceRef 或 Object 字符串。
M3B 采用 `Value::Bytes(BytesLease)` 与正式 `OwnerHandle`，字段私有；验证同时匹配
RunSession 安装的真实 authority allocation、完整 Run/Owner/generation 和对象 allocation。
实体身份不能由公开 ID 或原始字段重新构造；不另建可序列化 RuntimeBytesRef 或第二种 Owner。
最窄 API、分账与门禁见[Runtime Bytes 契约](runtime-bytes.md)。
底层存储不可变；guest 仅能读取本次输入，并写自己申请的 staging 输出。

生命周期：

1. 运行期数据由 Runtime 的 Bytes store 拥有；外部输入在授权后形成不可变快照。
2. Task 输出先进入 staging，未验证前对 VM 和其他调用不可见。
3. 完成门一次性校验票据、完整输出集合、类型、所有权和总额度，发布运行引用并交付恢复载荷。
4. 输出成为 VM 的值后，不随生产它的 guest 实例或 Task 结束而释放；后续消费者继续持有有效引用。
5. Runtime 跟踪 frame、变量、效果结果缓存、等待项及队列的存活引用；最后引用释放或 Owner/Run 关闭时回收。
6. 取消/拒绝/重复/迟到完成释放 staging；首版禁止跨 Owner 和跨 Run 传递，复制到另一个作用域需显式授权。

VM 与 Bytes store 之间需要统一的引用保留/释放协议，不能只在 GUI 更新时扫描回收。
preparing/running guest 同样持有输入与 staging lease，归入独立执行资源账本。Owner/Run 关闭先撤销逻辑访问权，
已经交给后台执行器的内存必须等 guest 停止、所有 Host 调用退出或 Worker 终止确认后再物理释放；
取消票据不等于释放输入。
实现可使用受控 lease 与 store 内部共享存储，但序列化、guest 和 API 不暴露实际指针。
单实体多引用只计一次存活字节，引用数和传输/处理量分别计费；小句柄不能掩盖大内存。
发布入队失败必须撤销尚未公开的 store 登记，不能出现无消费者但永久占额度的结果。

Bytes 不进入持久默认值、作品参数或保存的变量初值；运行变量可以持有受控引用。
要保存为资产，必须通过具体领域转换、内容验证及 Project Command；原始 Bytes 不自动获得资产类型。

### 7.4 默认值和约束

CallableSpec 默认值使用受支持的作者值；NodeProperty 保存按稳定字段 ID 的覆盖。
输入优先级为连接值、作者显式覆盖、契约默认值；缺少必需输入时编译失败。
连接已存在但上游失败或值非法时，不回退默认值掩盖错误。
UI 范围提示与运行校验来自同一契约；越界拒绝，不静默 clamp。
当前 PortDeclaration 没有此机制，因此默认值字段、GUI 与 Command 属于正式新增工作。

## 8 身份 目录与作者模型

### 8.1 精确身份

| 层级 | 拟议身份 |
| --- | --- |
| 库 | library_id + library_version，ID 采用稳定命名空间 |
| 可调用函数 | library_id + function_id + contract_version + contract_digest |
| 内置实现 | 内置库发布清单中的 implementation_release，与支持的平台实现对应 |
| 外部实现 | package_digest + module_digest + entry_key + ABI/profile |
| 作者使用点 | owning 文档完整身份 + LibraryImportId + NodeId + PinId |
| 运行调用 | 现有 InvocationScope + EffectCallId + Task ticket / generation |

显示标题、Rust 函数名、entry_key 和节点坐标都不能替代稳定函数 ID。
同一个外部包版本但摘要不同仍是不同实现；禁止按名字回退 latest。
内置库不能按整个应用版本任意漂移：项目锁记录库契约和 implementation_release，应用声明自己支持的
精确发布；更新库实现需显式依赖更新。平台机器码不进项目，同一逻辑发布的不同平台实现须通过相同向量。
不允许从外部实现静默切到恰好同名的内置函数，或反向切换。

### 8.2 持久化对象

拟议 `BlueprintDefinition.library_imports` 保存库身份、精确实现来源与所用契约引用。
外部引用通过正式领域资源引用指向项目中的函数库资产和精确版本；内置引用指向应用发布清单中的库。
`NodeTemplate::LibraryCall` 的 property 只保存 import、function 引用与字段覆盖。
节点的端口库存沿用 NodeData.pins/dynamic_pins，PinDefinition.port 保存 PortId；不在 property
另外保存第二份端口快照或 binding。library_imports 保留使用到的受预算契约及类型闭包快照，
供缺包时的结构验证；该快照与节点端口库存必须一致，运行时仍以精确授权目录核验真实契约。

SDK 端口 key 是函数内稳定字符串；库声明另保存一次生成、发布后不可变的 namespace CellId。
复用 [NamespacedIdGenerator](../../id/src/generator.rs)，以 namespace 与规范编码的
`function_id + role + port_key` 派生正式 PortId；role 区分 input/output/parameter，编码必须无拼接歧义。
版本、显示名和声明次序不参与 PortId 派生，参数类型变化仍由契约摘要阻止静默重绑。
作者模型的 PinId 由 cell_id 正式分配，节点通过现有 pins/dynamic_pins 保留 `PortId → PinId` 映射，
不按端口排序、哈希截断或每次重绘重新生成身份。
parameter 使用相同命名空间和 parameter role 派生正式 FieldId，作为覆盖值的键，不分配 PinId。
库 ID 与 namespace 的关系由目录核验，不能在同一库名下偷偷换 namespace；UUID 也不代替完整来源校验。
复制节点分配新 NodeId/PinId，保留函数契约与端口 ID；整资产复制按现有 identity map 重映射作者身份，
外部包内容摘要及库声明 ID 不变，项目资源引用通过复制计划重映射。

语义 Diff 覆盖 imports、实现锁、字段覆盖、pin 映射和所有真实连线变化；布局仍在 presentation。
增删函数库不扫描重写全部图正文；目录变化只使相关依赖和投影失效。更新引脚须由明确重绑定事务执行。

### 8.3 缺库与升级

结构校验和可执行校验分开：缺包、后端不可用或未获授权时，已知 LibraryCall 保留有界原始参数、
签名快照、PinId、连线与布局，可查看、移动、删除、复制和无损保存；不能执行。
快照只用于恢复显示，不替代实际包契约。首版解析失败时冻结接口参数编辑，允许显式修复依赖。
未来未知文档主版本仍拒绝读取；“保留未知节点”不等于接受任意未知 Serde 变体或无限 JSON。

升级由用户查看变更后提交一条重绑定 Command，核对精确旧基线、新契约、字段与 Pin 映射。
显示名变化可保留身份；类型变化、端口删除、默认值/效果/等待变化不得静默覆盖。
存在不能保留的连接时拒绝默认提交，用户可提供明确断线或转换计划，整个候选原子接受。
旧资源由 Undo、快照与活动运行保留引用，不能仅按当前画面垃圾回收。

## 9 编译与执行接入

### 9.1 编译

CompileProgramInput 新增只读 FrozenCallableCatalog，包含授权解析的签名、精确来源与目标平台可用性。
Compiler 校验完整身份、引脚集合、类型、默认值、能力需求、图的效果/等待限制，并生成库调用绑定。
编译输出保存精确解析键和布局，运行绑定表再将其映射为可信函数适配器或 prepared guest。
不在编译产物序列化函数指针；Compiler 不执行客体或访问项目存储。

一个作者 LibraryCall 可降低为 `LibraryFunction` 或 `LibraryTask` 运行节点；两个运行分类共用一个
CallBinding，不建立两个编辑器模板。Host 新增对应窄入口，类型化参数和结果使用稳定端口 ID。
现有 HostOperation 保持封闭业务目录，新函数不伪装成字符串 HostOperation。

SourceMap 同时保留真实作者 NodeId/PinId 与库/函数/实现身份。默认值合成节点保持合成来源；
调试定位回真实调用点，不给插件伪造用户蓝图内部 frame。

### 9.2 Function

同步 Function 只用于已注册可信内置函数。调用前校验输入、权限及预算，调用后校验完整输出。
pure compute 用数据需求求值，query 遵守 Host epoch；impure 在执行流的效果边界调用。
输出大小检查不能撤销已经产生的业务效果；EffectContext 要求宿主先预检权限、输入和可预见额度，
无法原子完成的领域操作沿既有 Host 事务/安全点规则实现，不承诺通用回滚。

原生 Rust 函数的一次调用不会因为 VM 步数耗尽而自动中断。内置 Function 必须代码审查为短时有界，
长算法改为 Task。Web 不把同步函数包装 Promise 后声称已离开主线程。
结构写操作必须触发既有安全点；同步公开函数不能执行的结构效果仍拒绝。

### 9.3 Task

Task 使用 Runtime 现有调用作用域和唯一调度器：准备输入 → 签发关联 ticket → 后端执行 →
提交 staged result → 完成门校验 → 一次恢复。后端不能直接恢复 VM、写项目或调用 Widget。
复用 complete_host_task 的有效性与队列门禁，扩展必要载荷和诊断，不旁路现有校验。

首版内置耗时计算优先也生成应用随附 guest WASM，两端使用同一后端合同。若后续确需直接运行
Native Rust Task，须显式注册后台 executor；Web 需提供 Worker 构建产物或同一契约的 guest 实现。
主 Cell WASM 中的 Rust 函数指针不能作为 Worker 可调用接口直接发送。
平台实现变体在发布清单中声明和验证，缺少目标实现时不可运行，不自动换语义。

### 9.4 输入变化与结果应用

计算读取冻结值和精确资源版本，作者后来编辑原资源不使这次快照计算自动失效。
作用域仍存活时，结果可以作为“基于旧快照”的数据继续使用。
只有应用结果到特定对象/文档时，才按其身份、版本和明确前置条件拒绝陈旧覆盖。
STALE_INPUT 用于违反声明的前置条件，不作为整个项目任意 Revision 变化后的通用取消理由。

## 10 失败 取消与调试

统一 CallError 至少包含 kind、稳定 code、有界 message、可选字段 ID、SourceLocation、库实现引用；
kind 区分解析/授权/输入/业务失败/trap/预算/输出/内部协议。retryable 仅是描述，首版不自动重试。

第一版 `Result::Err` 或任务失败终止当前 invocation 的调用链；其他独立调用按现有调度规则继续。
没有隐式 failed/catch 引脚。为了避免把算法错误全部显示成 Protocol，M1/M2 增加类型化库错误传递
或有界诊断关联，必须保留可信错误种类和节点来源；不要靠解析任意 guest 错误文本决定宿主错误等级。
需要可捕获业务结果的算法可声明普通的 status/ok/data 输出，不能把 trap 包装成正常结果。
正式 Result 类型或失败分支作为后续语言能力，需与 VM 一同设计。

M6A 已实现调用点显式的业务错误捕获并通过本版验收，决策见
[ADR-0031](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0031-library-business-error-capture.md)。普通调用仍保持前述首版行为。
仅有声明错误的 compute Task 可选择捕获；新增失败口和错误文本属于调用模式，不改
外部成功合同。先核验实际错误 code/field，再决定捕获；系统错误仍终止调用链。
编译及 Core 同时检查成功/失败分支的数据支配、循环结果退休和显式完整 Return，
不能从错误文本或上一轮结果合成成功值。具体实现/实际验收状态仍以阶段进展为准。

Task 状态为 queued/preparing/running/staged/completed/failed/cancelled；只有一个终态可接纳。
staged 表示 guest 已结束，宿主持有有界成功或失败候选，尚未提交完成门。
队列满时保留同一候选和 ticket，按有界背压等待后重新尝试交付，不重跑算法、不重复发布输出。
所有权、预算、权限或协议错误属于不可重试拒绝；等待/存储额度耗尽则通过 Runtime 的受控失败路径
退休该调用并释放候选，不能依赖向已经满的同一队列追加无限错误消息。
接纳成功、失败或取消均由 Runtime 串行裁决，只有原子接纳后才进入终态。
取消先退休恢复票据，后请求 guest 停止并回收；结果已被接纳时返回 AlreadyCompleted，不能声称撤回结果。
取消/重复/Owner 关闭/运行结束后的完成必须释放输出，不复活旧流程。
Native guest 使用独立调用取消标志、fuel/epoch 与有界 Host；Web 使用外部监督者终止专用 Worker。
取消消息不能指望无限循环中的 Worker 自行消费。

调试停在调用前和结果接纳后，Task 等待显示包、函数、状态与耗时；不承诺进入 Rust/WASM 源码单步。
Run 调试暂停期间，后台任务可完成到有界 staging，但不得擅自推进 VM；取消仍可胜过未接纳候选。
guest deadline 从实例化/首次受预算执行开始，到 guest 退出结束，以墙钟计时，不宣称是精确 CPU 时间。
Run 暂停不暂停已启动 guest 的 deadline；guest 完成后等待用户恢复的时间不计 guest deadline。
排队、编译与 staging 保留分别有独立限额；Owner/Run 关闭仍退休任务并清理 staging。

## 11 外部 WASM 包与调用 ABI

### 11.1 包与静态检查

外部包包含 manifest、nodes.json、标准 code/*.wasm、声明资源、帮助与许可；项目依赖锁是解析结果。
沿用 v0.2 的按规范路径与原始文件字节建立完整性索引、SHA-256 摘要和 JCS 规范编码方向。
代码、NodeSpec 和运行所需资源全部受摘要保护；ZIP 时间戳与压缩方式不参与语义身份。
解析限制条目数、路径、文件大小、展开总量、嵌套与压缩比，拒绝 symlink、路径越界、重复或大小写冲突。
全部静态校验通过后才通过 sealed import 原子发布。摘要证明内容一致，不证明作者可信。

SDK 生成静态 custom section 绑定 function ID、契约摘要、entry_key、ABI 和 profile。
加载器验证 exports/imports 的真实类型、内存、start 与指令特性，不执行 ABI 查询函数来发现节点。
浏览器能 validate 某模块，不等于符合 Cell 的允许特性集合。

### 11.2 调用边界

首版沿用 Core WASM 字节 ABI，不暴露 Rust ABI 或 JS 对象：

```text
memory                                  一块非共享 memory32
cell_abi_version() -> i32                授权执行阶段读取
cell_alloc(len: i32) -> i32              0 为失败，指针按 u32 位模式解释
cell_invoke(entry: i32, request_ptr: i32,
            request_len: i32, response_meta_ptr: i32) -> i32
```

返回 0 为成功、1 为业务错误，其他值为协议错误；响应描述符为两个小端 u32，表示 pointer/length。
每调用新实例、调用期 arena；宿主复制并校验结果后销毁实例，不调用 guest free 清理不可信地址。
读取所有范围时检查无符号溢出、边界、别名、响应大小和 UTF-8；memory.grow 后重新获取视图。
导出版本读取、分配、分派共享同一预算，不能每次导出调用重置额度。

Wire 的首版 Cell 类型子集为 bool/i64/f64/string 与受控错误；i64 用规范十进制字符串。
M3 再添加 bytes token，M4 添加正式复合类型；不照搬旧 PDF 中所有类型为首版已支持。
JSON 对象拒绝重复键、未知必需字段、非法 Unicode、NaN/Infinity 和超额深度。
输入/输出使用稳定 ID，不依赖数组位置；JS i64 不经 Number。
协议/包/签名/profile 分别版本化；正式名称与机器 Schema 在 M0 固定，不能以本提案示例冒充已发布 v1。

### 11.3 能力

有效能力取包声明、节点需求、本地授权、平台和运行策略的交集。首次执行前完成授权，导入和浏览不执行。
授权绑定精确包摘要和范围，不随工程交付。未获授权仍能展示静态节点。
M2 无宿主数据访问；M3 开放 buffer.read/create/write，输入只读，输出仅本调用所有。
日志/进度为有界可选诊断。禁止时间、随机、WASI、文件、网络、GPU、线程、共享内存或 guest 重入蓝图。
新增任何一种能力须说明对象身份、失败、取消和额度；WASM 标签不能绕过宿主限制。

### 11.4 可移植性与隔离

目标为同一标准 WASM 在 Native Wasmtime 候选后端与浏览器 Worker 执行；不分发 Wasmtime 原生缓存。
禁用 start、未知 imports、线程/共享内存、memory64、多 memory 和未批准特性；允许集合由 M0
根据最终 Rust 输出与目标浏览器确定并在加载器执行，不能只凭 target 名称保证兼容。
Rust `wasm32-unknown-unknown` 部分 std 功能不可用，库作者须使用 SDK 提供的可移植边界。

首版共享已编译 Module，不共享 guest 可变内存。包发现不编译客体；准备编译在有界后台队列执行。
编译耗时和峰值内存另设预算，fuel 不能约束编译或阻塞宿主函数。
进程内 Wasmtime 降低客体越界风险，但不消除引擎、Host 或编译器缺陷；面向任意互联网来源且要求
强进程资源隔离的产品形态，须先增加 Native 独立进程/OS 限额里程碑，再扩大开放范围。

依据：[Rust WASM 目标](https://doc.rust-lang.org/rustc/platform-support/wasm32-unknown-unknown.html)、
[Wasmtime 中断](https://docs.wasmtime.dev/examples-interrupting-wasm.html)、
[Wasmtime 资源限额](https://docs.rs/wasmtime/latest/wasmtime/trait.ResourceLimiter.html)、
[浏览器实例化](https://developer.mozilla.org/en-US/docs/WebAssembly/Reference/JavaScript_interface/instantiate_static)、
[Worker 终止](https://developer.mozilla.org/en-US/docs/Web/API/Worker/terminate)。

## 12 预算与性能

当前 VM 默认单值 1 MiB、累计数据 16 MiB，运行时还有完成消息和队列限制。
guest 内部指令、编译、线性内存、宿主缓冲与复制峰值不由这些限制自动覆盖。

| 资源 | 归属与处理 |
| --- | --- |
| 输入输出控制值 | 继续经过 VM/完成队列预算；请求 JSON 不超过目标端现行限制 |
| guest 指令与时间 | fuel/epoch 或 Worker 外部截止；超额产生受控失败 |
| guest 线性内存/表/实例 | profile 和后端限制；Web 超过模块 maximum 策略即拒绝 |
| Bytes 存活实体 | Runtime 同时按 buffer/Owner/Run 记账 |
| pending/staging/复制 | 在接纳前预留；失败释放，不能只记最终对象 |
| Host 调用、日志、进度 | 次数、累计字节、队列和单次时长有界 |
| 准备与并发 | 编译队列、模块大小、缓存、任务数、等待数和公平调度分别限制 |

M0/M2 探针使用明确测试档，建议从控制值 64 KiB、guest memory 32 MiB、每调用 2 秒、
每项目 2 个活跃任务起步；M3 Bytes 测试档从单块 8 MiB、单 Run 32 MiB 存活数据起步。
这些是可调整的实验配置，不是产品上限或所有算法的运行承诺。具体 engine fuel 数、总进程预算和
平台支持集合必须由探针记录，发布前冻结。禁止直接把旧 PDF 的 256 MiB 草案当作已批准默认值。

测量分解为排队、冷编译、实例化、编码、复制、算法、验证和接纳，保留冷/热调用与峰值内存。
标量高频计算优先走内置 Function；外部 Task 适合批量工作，不先声称与一次 Rust 直接调用等价。
实例池、持久状态、跨运行缓存和同步 WASM Function 仅在新证据支持下增加，保持可回退。

## 13 作者操作与编辑器体验

### 13.1 命令路径

```text
人机输入 → Input 语义意图 → 可选 Draft → Project Command
        → owning Domain Adapter → 候选校验 → Transaction → Diff / Revision
Agent / CLI ──────────────────────┘
```

| 操作 | 作者权威与事务 |
| --- | --- |
| 导入库 | 授权读取来源，静态准备，sealed import 一次提交包资源及锁 |
| 新增调用节点 | 完整图目标与精确函数引用；必要 import、节点、pin 映射一次提交 |
| 编辑默认输入/属性 | 更新 Draft 不改作品；确认一次 delta，取消零历史 |
| 连线/删除/复制 | 复用正式作者 reducer；库依赖与实际身份校验 |
| 升级或重新绑定 | 一次事务更新锁、引用、显式端口/连线计划，Undo 恢复完整旧状态 |
| 卸载包 | 被引用时默认拒绝；可显式保留占位引用，活动运行继续持有冻结旧字节 |
| 应用并保存结果 | 通过目标领域 Command；运行完成不自动改作者作品 |

GUI、Agent、CLI 查询相同目录，命令接收完整 SemanticRef、预期 Revision 和精确契约引用。
查询可分页，执行前权威比较必须完整；不能只根据客户端截断的函数或端口列表验证。
迟到 Applied 仍消费，未知写结果按已有恢复处理，不重复提交“安装”或“升级”。

### 13.2 面板与 Inspector

节点面板保留现有分类，并增加来源筛选；内置与外部条目共用搜索、文档和类型过滤。
同名不同库显示来源和版本，不能按标题自动选择。Task 显示等待标识，缺包/未授权/平台不支持
显示具体原因；用户可从缺失节点打开依赖修复入口。

Inspector 以用途、输入/属性、约束、结果、失败条件为主；来源、版本和许可在可展开详情。
普通创作者不需要填写 ABI、digest、entry_key 或 raw token。函数作者 SDK 文档才展示这些技术字段。
图标复用现有函数、任务、库和诊断语义；具体图标键在 UI 里程碑核对现有 icon catalog 后确定。
外部包只提供静态帮助和标准参数规格，不提供执行的自定义 Inspector。

## 14 项目格式与发布

### 14.1 格式演进范围

新增 imports、LibraryCall、覆盖值和 pin 映射影响 Program、Blueprint Library、UI、Scene、Prefab 的
内嵌 Blueprint、片段复制以及恢复/自动化投影。必须同步[格式机器登记](format-baseline-registry.json)、
identity map、编解码、语义 Diff 和保存重开测试。

2026-10-13 合并后沿用当前统一格式基线：所有已登记作者信封和函数库描述均使用版本 1，
不写入格式代际标记；版本数字不表示旧正文兼容。取消此前基于旧基线的 2 → 3 升版安排。
新增库声明进入当前完整作者模型，仍须通过结构、身份与预算校验；片段继续按实际载荷合同处理。
不提供旧项目转换、迁移或兼容读取，读取失败保持原字节。
库后续升级走明确重绑定，不执行来自包的迁移代码，也不改变 ProjectRevision/事务历史的原语义。

### 14.2 分发与离线

项目发布携带外部包原始 WASM、描述、锁、必要资源和许可；内置依赖携带精确发布要求，
由目标应用确认实现可用。包仓库 URL 仅是来源提示，不替代已锁定内容。
发布器冻结完整可达依赖并检查目标平台、能力、类型与字节完整性，缺库时阻止可运行发布。
可编辑工程归档可以保留不可运行状态，但须明确标记。

不发布用户授权、秘密、原生机器码缓存、Worker 状态或临时输出。
Native 离线在无 Rust 工具链、无全局缓存环境验收；Web 离线明确为完整本地静态服务包或
已经完整安装缓存的应用，不承诺首次访问远程 URL 时断网取得应用。

## 15 评审与验收边界

本方案给出可实施的默认选择，M0 冻结 SDK 语法、机器 Schema、后端/profile 和测试档，随后按
[实施里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-milestones.md)逐版交付。
内置标量闭环与外部标量闭环分别验收；Bytes 和复合类型不得以 mock 数据或 JSON 后门提前宣称支持。

首版完成要求包括：内置与外部目录统一、实际函数调用、错误与取消、GUI/无窗口 Command 等价、
Draft/Undo/Redo、精确依赖保存冷重开、缺包无损、真实 Native/Web 与发布闭包。
编译、单元测试、运行、视觉和分发是不同证据层。当前设计文档没有代替这些实现验收。

相关约束：[输入与作品权威](architecture-contract.md)、
[受控数据作者说明](../../editor/blueprint/docs/controlled-runtime-authoring.md)、
[格式基线](format-baseline.md)、[验证矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/validation-matrix.md)。
