# M6D2 正式同步 Number Function 合同（Main 组件验证通过）

本版增加独立 `cell.sync-number.v1`，保留 `cell.scalar.v1`、`cell.buffer.v1`、
`cell.typed.v1` 的 Task、Wire、imports 与既有实现。它接入正式包、SDK、派生政策、Core 与
Runtime 同步入口；没有把现有 Task 改名。Native/Web 执行器与 App/作者接入另分片实施，
本源码不能用作双端实际验收或整个 M6D 完成证明。

## 原包与精确合同

仍用格式版本 1、现有 canonical `cell.blueprint.functions.v1` section、`pack_library`、
`ValidatedPackage` 和原 index/domain package digest。新 profile 每模块恰一个 entry、
`entry_key=0`，唯一 `run(f64)->f64` 导出，零原始 imports、memory、globals、table、
start、segments，拒绝除唯一合同 section 外的 custom sections。合同必须为 input deterministic
Compute Function、Invocation、QueryEpoch None、恰一个 Number 输入与输出，类型表、参数、
错误、capabilities、Host context 均为空。共有默认值/数值约束继续验证。

`CertifiedSyncModule::validate(&ValidatedPackage,function_id,SyncBudget)` 是唯一证书构造器。
构造器核实包中精确成员及原 Module/entry/contract，移除唯一元数据后重新派生代码，独立
重解析计费覆盖。证书绑定原包 digest、完整原模块 digest、包成员路径、entry、合同摘要、
完整政策与变换版本、预算、派生摘要及初始化成本。原发布包和摘要不会改成派生内容。
所有证书字段私有，只读方法提供原字节、派生字节、原包/合同/绑定摘要与预算。

## 源码生成与计费政策

SDK `blueprint_sync_number!(|value| value*2.0+1.0)` 编译闭集 Number 表达式到
`sync_number::SyncNumberProgram`，调用 `sync_guest::generate(&ModuleSection,&program)`
生成真实 WASM，再走正式静态验证器与封包。该源语言支持单输入、有限常量、四则、负号、
abs/min/max；不接受任意 Rust、函数调用、await、状态读写或隐式转换。原始 WASM 导入也能
使用完整闭集政策允许的 i32/f64 有界循环/分支与无环直接调用，并接受相同资格验证。

正式政策 `cell.sync-number.closed.v1` / `charge-prefix.v1` 从已审计 D1 闭集提升到
WASM 领域模块，不依赖 arena。原始/派生模块 64/256 KiB，4096 原 operators，16 函数/类型，
64 locals/operand stack、32 control depth、64 br_table targets。递归（包括不可达递归）、
间接/尾调用、bulk memory、增长、reference、SIMD 等静态拒绝。

派生唯一增加 `cell_sync.charge: ()->()`。每函数入口和原 operator 前收费，Else/End 免费；
所有 backedge 必经过分支自身 charge。最终独立审计不依赖 encoder 的源指令列表。
初始化 units = 完整原模块字节 + 派生字节 + locals 数 + 原函数/类型数；最多 500,000。
执行每次最多 1,000,000 units；8 B Number 输出在进入客体前预约。静态库存成本不是引擎
RSS 或每条机器指令。引擎编译仍属于外部监督的准备阶段，不声称可抢占编译。

## VM 与缓存边界

`Host::library_sync_number(...,input,LibrarySyncMeter)` 是真正同步、普通返回 f64 的专用入口。
Core 只按精确新 profile 选择它，默认 adapter 不可用，不能退回异步 Task 或普通未计费入口。
Runtime 先验证实际冻结调用/作用域/权限，调用后再次验证当前权限，才接纳结果。

短命 `LibrarySyncMeter` 绑定原 VM RunBudget 的分立账本。完整模块库存型 initialization
units 进入同一 RunBudget 的共享 initialization 累计额度；默认上限 512,000,000 units，
配置来源为 `min(ExecutionLimits.steps × 500,000, 512,000,000)`（饱和乘法）。它不把模块
元数据字节充作指令数。每次 instance entry 收当前 scheduler slice 和累计 steps 各一步，
每条实际 charge(1) 同样收一步；reserve_output(8) 扣 retained 并预收一个有界标量接纳步。
StepResult.steps_consumed 包含这些指令，不能绕过原 owner_slice_steps/frame_steps。
库存耗尽返回 Budget / cell.library.sync_initialization_budget，slice 耗尽返回 Budget /
cell.library.sync_slice_budget，均在后续 guest 工作前拒绝，不重建或扩大原预算。

Token 控制分配先收取 1024 B；闭包只能在本调用持有 clone，完成/错误后全部 clone 关闭。
成功必须具备完整计费回执，未计费 adapter 返回 Protocol，取消、失败不退已消耗费用。
App 将原 advance 的绝对截止只绑定一次，init/output/每 op/最终接纳都检查同一截止；
不能在每个 Function 开始时重开两秒。原 VM cancellation/timeout 的首个闭合错误保留，
不会因布尔 ChargeHook 拒绝而统一降为 Budget。

Native/Web adapter 必须把 meter 对接实际 charge callback，并在执行前以相同 token 扣
初始化/输出，不能运行完再补报 gas。Native 池另有 ledger 是额外收紧，不替代 VM 累计账本。
纯函数仍使用原 frame cache；同节点输出 alias/父节点命中不重复求值或计费，不增加跨 Run
结果缓存。输出仍经过原合同完整校验与有限 Number 检查，负零归一化。

## 中心门与限制

2026-10-17：在已接受 C4 的 Main `c3f5876d` 上仅接入本版。SDK4、IEEE1、宏1、
正式证书4、原 VM meter5 与直接同步求值1，共16项实际通过；相同源、索引和锁文件
在每门前后保持。`cell_runtime` 与静态 WASM 包的 wasm32 lib 检查通过。完整命令、计数、
原始日志及来源见 [D2 组件证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-number-d2-2026-10-17/README.md)。

本阶段没有 Native/Web 新执行器或 Editor 作者入口；不以静态 wasm 检查冒充浏览器执行。
既有 C3/C4 双端 GUI 保持原已接受证据，没有无变化产品重建或新 GUI 声明。
实际同步 Web/作者/保存重开由后继 D3/E3 接续，初版也不包含声明业务错误 ABI。
本版精确执行命令以证据中的 `gates.json` 为准。原三 profile 的已接受任务/Wire/
imports证据保持原范围；新执行器恶意循环/恢复、App作者与双端运行、保存冷重开由
后继E2/D3/E3承接。证书静态成功不授予项目执行权限，不绕过原Run/Owner/发布/授权；
初版无同步业务错误状态ABI，后续错误合同仍须独立资格与显式作者映射。
