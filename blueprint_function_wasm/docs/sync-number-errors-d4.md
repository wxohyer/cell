# M6D4 同步 Number 声明错误合同

2026-10-17 当前状态：Main以E3正式 `522efcc6` 接入D4，本版必要功能验收已完成。
**Web原软2ms仍允许冷首及保存冷开首Run系统Timeout；原红全保，后继有限独立Run CODE不改称冷首成功，
无零超时或无条件冷可用保证。** 系统Timeout不会误捕获为Business，时长不归因于单一JIT/GC。
Native r06首CODE/7/9与新进程冷CODE闭合；Web r10固定三样本全保、3→7/4→9、连接Propagate拒绝、
恢复-3Save/冷开source/精确regrant与revoke拒绝闭合。Web仅可见作者核对，无full Query/history/cursor。
组件54、prelink2/business5、opt3 split exact1、r09独立2+5与r10独立3+1保留各自来源，不重标全套新跑。
正式web-dev整体2+SDK/blueprint3保断言/overflow/release，Native dev与原预算/Fresh不变。
本版产品、实际来源、历史失败与作者检查限制见[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)。

本切片在 `058cfb28` 基线上增加独立 `cell.sync-number-errors.v1`，合同常量为
`blueprint_definition::function_library::SYNC_NUMBER_ERRORS_WASM_PROFILE`。
原 `cell.sync-number.v1` 仍要求 errors 空、零原始 imports；原 scalar/buffer/typed
Task profile 的合同不变。本页描述 Definition/SDK/真实客体生成，执行器、派生政策、
Core、作者 Command 与实际 Native/Chrome 验收由中心集成，不能以此源码声明通过。

## 描述与作者签名

新 profile 要求 Compute Function、InputDeterministic、Invocation、QueryEpoch None，
恰一个 Number 输入与输出；types、parameters、capabilities、Host context 均为空，
errors 必须非空，每项 description 最多 4096 UTF-8 字节，且每项 code + description
累计最多 4096 UTF-8 字节；两项约束都严格拒绝超限，不截断。总额度对齐
SDK 默认 InvocationLimits.error_bytes，避免直接 oracle 与普通 SDK 错误接纳的预算分歧。
沿用完整 LibrarySpec 校验与现有 errors 数量、文本和身份预算；
不添加作者字段或格式版本。`CallableErrorSpec` 实际只有 code/name/description/retryable，
没有 required_field，故当前失败通道统一 field=None，不忽略或伪造任何已声明字段要求。

普通 Propagate 仍是无执行引脚的纯数据 Function。
`library_call_can_capture_business_errors(spec, reference)` 使用实际 ExactCallableRef：
原 Compute Task 的非空错误目录仍可捕获；Function 只允许新 profile 的明确声明。
显式 CaptureBusiness 为 Function 添加 exec、then、failed，沿用现有稳定 code/message/field
错误 PortId；原 Number 数据 PortId、作者 PinId 派生角色保持。Function 不变成 Task，
node_semantics 的 may_suspend/has_external_effect 仍均为 false。

## 受限源码与原生对照

`blueprint_sync_number_try!(|value| value*2.0+1.0, reject_negative="org.cell.qa.negative")`
只将原闭集 Number 表达式加上负输入拒绝规则，返回
`sync_number_errors::SyncNumberFallibleProgram`。program 和 code 为私有验证字段，
只提供 program()/reject_negative_code() 借用。它不接受任意 Rust、await、状态、
任意业务函数或运行时错误字符串。

`business_error_index(&LibrarySpec,function_id)` 验证实际完整库及新 profile，再查当前
函数的真实错误目录。索引为 errors.code 的 ASCII 排序零基；不使用作者排列顺序，
与现有 canonical_contract_bytes 的错误集合排序一致。
`evaluate(&LibrarySpec,function_id,input)` 是同一规则的直接 Rust oracle：先按输入
数值合同校验并消费返回的规范 Number，再拒绝严格小于零的有限输入；输入负零按
Number ABI 归一为 +0 后沿正常计算路径。业务失败的 code 与
message 分别取真实目录 code 和 description，field=None。成功输出仍按完整输出数值
合同检查；非有限或越界不伪装为 Business。

## 真实 WASM

`sync_guest::generate_fallible(&ModuleSection,&SyncNumberFallibleProgram)` 消费同一索引，
先验证完整 section，再编码真实原始 WASM 并送入 ValidatedModule 正式静态门。
唯一原始 import 为 `cell_sync_business.fail: (i32)->()`；run 定义/导出索引为 1，
签名仍为 `(f64)->f64`。函数体先比较 input < 0，命中后 i32.const catalogIndex/call 0，
然后为原表达式。Host 必须在 fail 中 trap 立即终止；未知索引属于 Protocol。
没有线性内存、错误字符串、NaN 业务哨兵或业务 Host 接口。

SDK 初版只生成这个 guard；原始新 profile WASM 的 D1 闭集运算及动态索引由正式政策
和后端严格检查，不以 SDK 源语言的较窄集合替代字节验证。

## 中心验证与限制

本独占工作树遵守无 Cargo/无应用/无窗口分工，只做 rustfmt 与 git diff --check。
测试源码覆盖 ASCII 排序和摘要顺序等价、冻结错误消息与 None field、数值合同、错误函数/
目录/profile 拒绝、受限宏正反例、真实生成 WASM import/索引/指令形状，以及作者稳定
引脚与完整序列化重开。中心合入静态新 profile 门后执行：

```bash
cargo test --locked --offline -p blueprint_definition --test library_error_capture
cargo test --locked --offline -p cell_blueprint_function --test sync_number_errors
cargo test --locked --offline -p cell_blueprint_function_macros --lib sync_number_errors
cargo test --locked --offline -p cell_blueprint_function_wasm --no-default-features --test sync_number_errors_guest
```

后续执行器错误 trap/未知索引/计费失败优先级、同 VM 捕获与旧 profile、共享 wasm 检查、
GUI/无窗口 Command 对等、Undo/Redo、保存冷重开与 Native/Chrome 实际运行仍是独立门。
相关基础见[同步 Number D2 合同](sync-number-function-d2.md)与
[M6 计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6-plan.md)。

## IEEE min/max 对照补充

SDK IR 的 min/max 现在严格匹配 WASM：任一操作数为 NaN 则传播 NaN；两个零的
min 符号位取 OR、max 取 AND。输入 ABI 与最终输出边界归一 -0 为 +0；
Constant(-0) 和中间值保留 IEEE 符号，不能提前归一。最终 Number 的有限性仍使用原门；普通 IR 报 InvalidInput，guarded oracle 映射 InvalidOutput，
均不能返回成功的 1 或 Business。

以下同源向量在 `sync_number_errors_guest` 中生成两个正式 profile 的真实 WASM，
检查原始 f64.div/min/max 指令。中心还需用 Native/Chrome 引擎执行这些相同字节，
静态生成与 SDK oracle 测试源码不代替实际执行收据。

| 表达式 | 输入 | SDK 期望 | 实际 WASM 期望 |
| --- | --- | --- | --- |
| (x / x).min(1.0) | 0 | 非有限输出失败 | 非有限输出系统失败 |
| (x / x).max(1.0) | 0 | 非有限输出失败 | 非有限输出系统失败 |
| 1.0.min(x / x) | 0 | 非有限输出失败 | 非有限输出系统失败 |
| 1.0.max(x / x) | 0 | 非有限输出失败 | 非有限输出系统失败 |
| 上述四式 | 2 | Number(1) | Number(1) |
| (1.0 / x).min(1.0) | +0、-0 | Number(1) | 正式 Runtime ABI 先规范输入后为 Number(1) |

四种 +/-0 组合另由 IR 内部规则测试核对精确中间符号位。输入零对照向量用同一份
生成模块分别传入 +0/-0，由正式 Runtime 的实际输入接纳后执行；直接绕过 ABI 规范的
裸引擎调用不属于该向量的入口。输入与成功输出归一 +0，常量和中间零保留符号。

## Web r09 无权威 Host bindings 准备

`PreparedSyncCode`最多持一份Host导入namespace/closure储备，无Frame、Owner、Run或调用授权；
当前调用通过原门后一次性移取，活跃时Prepared储备已空。正常缺货走原工厂，借用冲突/污染则拒绝，
不把污染当缺货降级。真正GuestInstance仍在invoke新建，原收费、完整身份门和2ms保持；
这不是实例预热或新增复用模式，Fresh默认不变。

新真实Chrome的私有bindings2为2/0、独立受影响Business5为5/0，不合称同一harness7；
原r08 Business5保留历史来源。Native生产cfg不变，r06实际绿保留。r09 App历史上已构建；当前GUI终态以r10最终收据为准。
