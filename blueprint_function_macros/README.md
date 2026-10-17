# cell_blueprint_function_macros

标量蓝图函数库的编译期标签与显式库导出。应用通过
[`cell_blueprint_function`](../blueprint_function/README.md) 使用重导出的宏；本包不注册项目、
不解析运行期 JSON 为函数、不持有全局注册表，也不依赖 Editor/VM/UI。

## 函数与库

```rust,ignore
use cell_blueprint_function::{blueprint_function, blueprint_library};

#[blueprint_function(
    id = "lerp", version = "1.0.0", name = "线性插值", category = "数学/插值",
    pure, call = "function", deterministic,
    inputs(a(id = "a"), b(id = "b"), t(id = "t", default = 0.5)),
    outputs(result(id = "result"))
)]
pub fn lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }

blueprint_library! {
    id: "org.example.math",
    namespace: "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2",
    version: "1.0.0",
    functions: [lerp],
}
```

库宏在当前 Rust 模块生成 `blueprint_library(implementation_release, targets)` 工厂；同一
模块只声明一份库。调用方传入精确实现发布与目标平台，得到 SDK 验证后的 NativeLibrary。
namespace 由真实库新建时生成，示例值不能复制到独立发布库。

原函数保留原签名和普通 Rust 调用语义。宏另生成 `__cell_blueprint_<name>` typed adapter 与
隐藏 ID 常量；库宏列出原始定义的 Rust 路径，通过这些编译期符号汇总。重导出函数后改变 Rust
别名不会同时重导出适配符号，库列表应引用实际定义路径。没有运行时源码扫描或函数名查找。

输入参数的实际类型使用 sealed BlueprintScalar；返回值使用 BlueprintOutputs，因此 Rust
类型别名不会绕过类型白名单。返回 tuple 支持 SDK 的 1～8 个标量成员，并按 outputs 槽位
绑定稳定 key；输出槽数通过关联常量在编译期检查。NodeResult 的业务错误由 SDK 接纳规则验证。

M3A 增加 i8/i16/i32/u8/u16/u32 与 f32。整数的实际 trait 提供固有范围，宏将其与声明
min/max 取交集，输入使用检查转换；空交集和非法默认值在编译期拒绝。f32 声明为
`number32`，默认值先按 binary32 舍入、检查有限性，再检查声明边界；声明边界本身不舍入。
Native metadata 与 guest raw 记录共用同一 const 字段校验，类型别名遵循相同规则。

M4B 的正式库类型描述和 canonical 摘要不扩张本宏的执行类型集合。
Scalar 与 Buffer 的 sealed Rust traits、Native/Guest adapter 及 `CELLBPF1` / `CELLBBF1`
原静态 ABI 继续拒绝 `ScalarType::Named`，即使手工构造 StaticField 也在编码前拒绝。
compound derive/typed raw/Wire 待 M4C；本阶段不把 Struct/Enum/Vec 自动编码为 String。

`pure + reads=host` 要求第一个参数为 `&QueryContext`，`impure + reads=host` 要求
`&mut EffectContext`；普通引用禁止。Context 的真实作用域、能力和目标由受信宿主适配。
标签不会自动证明 Rust 函数体的传递副作用。compute Function 必须 deterministic，宿主查询
需要完整 Host epoch；同步 Native Function 调用始终拒绝 `call=task`。

## 显式绑定对象 Context

`host_context="ui_widget"` 或 `host_context="animator"` 显式生成唯一 Definition
`HostContextSpec::BoundObject` 的 `UiWidget` / `Animator` 类别。
标签要求 Number Query/Write Function、reads=host 和原首借用 Context；Compute、Task、
observations、typed、buffer 与 guest 导出拒绝此能力。静态与 Native 描述生成相同元数据，
没有从 capability 字符串猜对象类型，也不把 Context 增加为输入/参数或允许 Handle 标量。

实际输出仍走 sealed BlueprintOutputs，支持 Rust 输出/NodeResult 别名；同名假 Context、
错误借用、Context 写进 inputs metadata 或假 Handle 输入由真实 consumer 编译拒绝。
None 不加入 canonical 投影、raw 不编码新增位。Native 注册只证明完整内置实现，真实对象
绑定、撤权与当前调用权限由 Runtime/App 的原权威入口检查；宏不会生成 proof 或 grant。

## Owned 诊断 Task

显式 `observations=true` 只用于 scalar `pure,call="task"`。首参数必须是实际 owned
`OwnedTaskContext`（别名可用），返回 `BlueprintTask<O>`；宏通过 sealed
`BlueprintTaskReturn::Output` 的真实关联类型获取输出合同，不解析返回类型拼写。
O 继续受 `BlueprintOutputs` 白名单和完整输出槽数约束，包括 `NodeResult` 与 tuple 别名。
宏生成 `NativeInvoker::TaskFactory`，只有 SDK 独立 `start_task_exact` 可正式接纳 driver；
原 Function、borrowed Context、typed、buffer 和 guest 导出明确拒绝此标签。

仅允许显式 `cell.diagnostic.log` / `cell.diagnostic.progress` capabilities；标签不授予权限。
函数体用 `ctx.finite_fold(total,state,step,finish).with_progress(label)`，没有自报百分比 API。
进度、取消、sticky fatal、累计预算和单次 Ready 由同一 SDK call 状态管理。
真实 Rust consumer 回归包含 SDK 重命名、Context/Task/NodeResult tuple 别名、错误 output、
错误能力/上下文与 guest/profile 拒绝；旧 raw ABI 黄金保持独立验证。

## 显式 guest 导出

M2 为库表增加可选 `guest: true`（默认 false）。此模式要求显式 exports 全部是无 Host 能力的
compute Task；编译期拒绝 Function、Query、写效果、跨调用状态和空导出集。普通函数标签不变。
一个 guest 二进制只声明一份这样的库，库代码例见
[wasm_functions](../examples/blueprint/wasm_functions/README.md)。

每个标签函数生成 `__cell_blueprint_static_<name>` const 描述，TYPE/TYPES 仍由 Rust 解析后的
真实类型提供，包含类型别名与相同 cfg。guest 库表只汇总显式函数，const 编码器生成有界、无指针
的 `cell.blueprint.functions.raw.v1` 静态记录。WASM 才导出 cell_abi_version/cell_alloc/cell_invoke；
Native 对照程序通过 `blueprint_guest_record()` 读取相同记录。没有运行时扫描源码或执行 describe。

`blueprint_guest_library()` 生成受控计算 Task 表，分派次序与原始记录一致。打包器负责把 raw
转换为最终 JCS section 并验证 profile；宏成功不能替代实际 Native/Web 执行、取消或资源验收。

SDK 依赖更名通过 proc-macro-crate 解析；cfg 及 cfg_attr 中的条件存在规则同步到生成项。
库仍引用被 cfg 删除的函数会正常报编译错误，不静默删除公开导出。

## 文件与验证

- `args.rs`：标签语法、显式列表、字面量与声明冲突；
- `signature.rs`：自由函数形状、参数覆盖、Context 和条件编译；
- `expand.rs`：typed 元数据与 invoker、库工厂、SDK 依赖路径；
- `tests.rs`：parser/签名/条件展开回归；SDK 集成测试编译真正正反例。

真实编译测试只在 Native 运行。它使用当前 SDK manifest、仓库 lock 和与测试二进制相同的
default/macros feature 组合，以 `--locked --offline` 构建独立缓存，再从 Cargo 的 artifact JSON
核对源码路径、feature 和 rlib。测试不按文件时间猜测 rlib；生成物默认位于当前 target profile
内的 `cell-function-macro-compile/`，可通过 `CELL_FUNCTION_MACRO_TEST_ROOT` 显式指定。
嵌套 Cargo 使用该目录下固定 `cargo-target/`，不会竞争外层测试的 target 锁。

```bash
cargo test --locked -p cell_blueprint_function_macros
cargo test --locked -p cell_blueprint_function
cargo check --locked -p cell_blueprint_function --target wasm32-unknown-unknown
```

契约详见 [M0 规范](../docs/architecture/blueprint-function-library-contract-v1.md)。宏/SDK 测试通过
不代表蓝图 VM、GUI、保存重开或外部 WASM 已验收。

## 显式 buffer profile

`buffer=true` 仅用于无 Host 能力的 Compute Task，要求首个 `&mut BufferContext`。
Inputs/Outputs 用 sealed BlueprintBufferField/BlueprintBufferOutputs 支持标量与当前调用的
SDK Bytes；别名、tuple、NodeResult 仍取真实 Rust trait。Bytes 参数、default、数值约束、超过8MiB
的 max_bytes，以及 Vec/普通引用冒充 Bytes 均拒绝。库表显式选择 `profile:"cell.buffer.v1"`，
每个函数的上下文常量必须与库 profile 匹配；未选时仍为原 scalar。

相同 const 静态字段生成 Native metadata 与独立 buffer raw 记录；scalar raw 编码器/decoder
仍拒 Bytes。buffer guest 导出 cell_buffer_abi_version/cell_buffer_invoke，栈内有限 Context 使用
严格窄 buffer imports，没有新的 global/TLS arena。实际编译和算法 fixture 见
[buffer_functions](../examples/blueprint/buffer_functions/README.md)。

## M4C2A typed Native 标签与 derive（历史基础阶段）

`#[derive(BlueprintData)]`要求显式`#[blueprint(record/list/tag_enum,key="...")]`；每个Record
字段/Enum变体均有稳定key，List必须有限max_items与一个Vec<T>新类型字段。f32 alias和窄
整数取实际trait而非拼写。泛型/where、payload、错shape、多个List字段拒绝；缺失/重复/递归
类型闭包由正式LibrarySpec工厂校验，不把Rust编译成功当发布成功。

函数标签显式`typed=true`，库显式`profile:"cell.typed.v1",types:[...]`，当前Native compute
Function与descriptor Task分开；actual Task guest/raw尚未接入。静态默认值消费共用检查器
规范结果；Result/Option/assert展开使用绝对路径，caller遮蔽不能关闭编译门。
真实consumer harness已覆盖SDK依赖改名、shadow Prelude/assert与函数名__cell_inputs，
以及错slots、泛型、空整数交集、payload Enum和匿名Vec的编译拒绝。

## M4D2 显式复合默认

typed input/parameter可写`default_value = SOME_CONST_PATH`，常量为SDK唯一StaticAuthorValue
描述，支持有限Record/List/tag Enum、Color/Vector和已有叶子。primitive `default`语法保留，
两者互斥，输出默认、任意表达式及legacy profile使用新选项均拒绝。不是运行Rust Default。

Native非guest也在const阶段检查完整库声明和所有默认值，包括unused type的成员numeric、
List容量、missing/duplicate/foreign field与variant、闭包深度、node/text/copy总额。
guest raw与Native metadata都用Definition的稳定ID helper，动态SDK仍核实际完整LibrarySpec。
真实consumer的SDK改名、Prelude/assert遮蔽及默认路径保持卫生性；旧scalar/buffer raw tags
没有因为StaticScalar成为同一描述的alias而变化。示例见
[typed函数](../examples/blueprint/typed_functions/README.md)。

B2b Animator 使用同一 Number-only Context 路径，种类来自标签而非 capability 字符串。
真实消费方编译用例同时覆盖 Animator 别名成功及 bool/f32、Task、buffer、typed、
observations、Context 业务 Pin 与 guest 的拒绝；该新增源码仍待主测试中心执行。
Scene-only Owner/endpoint 与精确发行授权由 Runtime/App 核验，不在宏层假造。

## B2c 公开 Number 上下文（待集中验收）

`host_context="ui_public_property_number"` 生成统一 unit `HostContextSpec::UiPublicPropertyNumber`。
Read 沿用 `pure, call="function", reads="host"` 与首 `&QueryContext`。
Write 明确使用 `impure, call="task"`、首 owned `OwnedTaskContext`，返回 `BlueprintTask<()>`，
调用 `context.public_number_write(value)`。Writer 不声明 `reads="host"` 或 `observations=true`，
不能混用 buffer/typed adapter。宏生成真实 `NativeInvoker::TaskFactory`，该上下文的任意 guest
导出继续由统一 Host context seal 拒绝。Number 别名仍按解析后的 sealed scalar 类型验证。

M6C3b 的显式 `guest:true,profile:"cell.host.task.v1"` 要求所有导出为真正的
`observations=true` TaskFactory，capability 恰为 `cell.host.progress`，生成独立 Host Task
raw section 与 `cell_host_step`。进度仍来自 finite-fold 成功工作计数；原三种 guest profile
继续拒绝 observation adapter。实现与待验收边界见 [SDK 合同](../blueprint_function/docs-host-task.md)。

M6C3c `guest:true,profile:"cell.host.public_number.task.v1"` 仅导出原
`host_context="ui_public_property_number"` owned Tasks；read和write分别恰一项能力。
read Task沿 `impure,call="task"` 标记，真实 `ctx.public_number_read()` 挂起后等父typed
Number；write沿原 `public_number_write` 等原FIFO ack。两者均生成实际TaskFactory而非
普通Compute包装；新raw/ABI和旧profile保持分离，见
[SDK合同](../blueprint_function/docs-public-number-host-task.md)。

M6C3d 显式 `guest:true,profile:"cell.host.animator.task.v1"` 只接受原
`host_context="animator"` owned read/seek Tasks，真实ctx.animator_read/animator_seek
等待原typed回执后恢复。new raw/ABI与旧profile分离；详
[SDK合同](../blueprint_function/docs-animator-host-task.md)。
`blueprint_sync_number!(|value| value*2.0+1.0)` 单独编译受限 Number 表达式 IR，拒绝任意调用、
状态、await 和转换；实际 WASM 生成、正式包验证及预算入口见
[同步 Number Function](../blueprint_function_wasm/docs/sync-number-function-d2.md)。源码未验收。

`blueprint_sync_number_try!(|value| value*2.0+1.0, reject_negative="org.cell.qa.negative")`
复用同一闭集表达式规则，只接受精确的 reject_negative 字符串字面量选项；声明码仍须
在生成/执行时用真实 LibrarySpec 验证。宏不接纳错误文本或 field。
详见[同步 Number 声明错误](../blueprint_function_wasm/docs/sync-number-errors-d4.md)，待中心验证。
