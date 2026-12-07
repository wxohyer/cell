# D4 同步声明错误的 Native/Web 内部终止（M6D4）

2026-10-17 当前状态：Main以E3正式 `522efcc6` 接入D4，本版必要功能验收已完成。
**Web原软2ms仍允许冷首及保存冷开首Run系统Timeout；原红全保，后继有限独立Run CODE不改称冷首成功，
无零超时或无条件冷可用保证。** 系统Timeout不会误捕获为Business，时长不归因于单一JIT/GC。
Native r06首CODE/7/9与新进程冷CODE闭合；Web r10固定三样本全保、3→7/4→9、连接Propagate拒绝、
恢复-3Save/冷开source/精确regrant与revoke拒绝闭合。Web仅可见作者核对，无full Query/history/cursor。
组件54、prelink2/business5、opt3 split exact1、r09独立2+5与r10独立3+1保留各自来源，不重标全套新跑。
正式web-dev整体2+SDK/blueprint3保断言/overflow/release，Native dev与原预算/Fresh不变。
本版产品、实际来源、历史失败与作者检查限制见[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)。

原后端增量的历史基线为 `12528d2c` 与 E2/E3 审计 `510b13bf`；当时开发分支未运行Cargo或窗口。
该历史状态不代表当前Main：现已整合唯一policy、SDK、Core/App与后端，组件和Native实际结果
按页首来源记录；后端仍不另建静态政策、运行权威或诊断信用。

## 入口与不可伪造的终止

只允许证书 `supports_business_errors()` 的独立 `cell.sync-number-errors.v1`。
`business_errors()` 是实际声明 code ASCII 排序目录，索引零基，与完整 canonical contract
一致。旧 `cell.sync-number.v1` 不链接 failure import，原 profile、输出 f64 ABI 和 Fresh
默认均保持。所有调用继续使用同一 Frame、原 admission/charge/gas、完整 96 字节身份与
原 pre/post 授权，不增加业务 Host、Run 权威或重入 RunSession。

原模块唯一内部 `cell_sync_business.fail(i32)->()`，派生模块 import 0 是 charge，
import 1 是 fail，具体索引和前缀覆盖仍由 D2 唯一 policy/audit 证明。
Native PreparedSyncCode 仅冻结是否支持及目录数量，原证书 binding 仍绑定完整目录。
Web 同样读取原证书；两个 driver 仅在这个明确 profile 下链接 fail。

每次 fail 先检查已记录系统失败、原取消/截止、至少一次成功 charge、非负且小于目录数量
的索引和一次 signal 约束。已 charge 并不能独立证明 fail 紧邻前缀；这个完整证明来自
原 policy 对派生字节的独立覆盖审计。后端不信 guest 自报计费或 reset。

- Native 在 Frame 中记录临时 index，立即返回私有 `BusinessTrap` typed error。消费结果
  时同时核对实际 `downcast_ref::<BusinessTrap>()` 与同 Frame index，绝不解析 Display。
- Web 在 Frame 中记录临时 index 和新建私有 JS object token，立即 throw 该对象。
  消费结果用 `Object.is(actualThrown, token)` 核对对象身份，不看 message/name/字符串。
- 普通 trap、NaN、负/越界索引、token 不符或成功返回却压制了 signal 都属于系统失败。
  只有匹配的私有 signal 才生成 `FailureKind::Business` 与 `SyncError.business_index=Some(index)`。
  所有其它错误的 index 为 None。

有效 signal 同样经过原 gate、BeforeAcceptance、再次 gate 和取消 CAS；系统 budget、
cancel、deadline、权限失败优先于 Business。App/VM 原 sticky meter 的首个 typed fatal
仍优先，RuntimeHost dispatcher 前后原 library_preflight 仍是当前 scope/source/grant 权威。
立即终止意味着 fail 后的 guest 指令不可再执行；不以正常返回或 NaN 值表达错误。

## 池、诊断及预算

Business 是终态 Err 路径，**一律淘汰实例**，不能归入 idle。Frame signal、JS token/
Native marker、meter 与 execution/output guards 随原调用清理；旧独立 f64 输出的 guard
继续归原结果。后继成功必须新实例。未知退出沿原 take-idle/poison 规则，不变成 Business。

后端只返回已验证 index 和技术计数，不生成 code/message/field，不接受 guest 字符串。
App 从原证书同一 sorted catalog 解析 code 与冻结 description，field=None；Core 按原完整
声明再次核验，并在 Host call 前独立预收有界诊断 retained 信用。后端 Output(8) 仅代表
数值 payload，不冒充错误字符串成本；初始化库存、instruction steps 与 retained bytes 分列。
trap/Business 不返还已消费工作和输出预约。纯错误捕获的作者/VM 分支仍由原 Core 完成，
该后端不把 Function 变成 Task 或建立第二调度器。

## 同源实际双端回归

[共享 fixture](../tests/support/sync_business_fixture.rs) 为 Native 与浏览器生成相同正式封包，
使用 SDK 同一受限 program 的独立 Rust oracle；不从 guest 结果生成 expected。
[Native](../tests/sync_business_native.rs) 与 [Web](../tests/sync_business_web.rs) 各五组：

1. SDK affine 成功的完整 f64 bits、负零、声明负输入错误；实际 index 与原 SDK code/
   description/None field 对照。fail 后紧接 unreachable 仍必须先按 Business 终止。
2. 负/上界外索引 Protocol、普通 unreachable Trap、NaN 输出 Protocol，index 均 None，
   失败后 idle0，后继成功新实例。
3. fail 前最后一条 charge 的 gas/VM meter 拒绝或取消优先；signal 后 BeforeAcceptance
   撤权/取消优先，不能按 Business 接纳。
4. 作者声明顺序反转时 contract 与 sorted catalog/派生代码相同；原 package/module
   metadata 已变化，certificate binding 必须不同，旧池不能被重标使用新发布。
5. Business 清除原 meter 和执行/输出 guards；已保留的旧 f64 值/信用独立，后继新实例。

中心在 D4 policy/SDK/Core/App 与本增量整合后运行，缓存和原始输出仍置 `/Volumes/App/codex`：

```bash
cargo test --locked -p cell_blueprint_function_wasm --test sync_number_errors_policy --test sync_number_errors_guest --test sync_business_native -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --test sync_reuse
cargo test --locked -p cell_blueprint_function_wasm --no-default-features --features web-backend --target wasm32-unknown-unknown --test sync_business_web --test sync_web --test sync_web_pool -- --nocapture
cargo check --locked -p cell_blueprint_function_wasm --no-default-features --target wasm32-unknown-unknown
python3 scripts/check_docs.py
git diff --check
```

真实 Chrome 的完整五项通过才是 Web gate；静态 wasm 编译不是执行证据。原 App capture/
Propagate、系统错误不可捕获、作者 Command/保存重开和双端 GUI 则继续其正式中心门。
原独立增量当时只做定向静态检查；当前已有组件、Native与Web必要实际记录，冷首限制见页首。
这些正确性与产品结果不构成性能收益或内存硬cap声明。

正式上下文见[声明错误合同](sync-number-errors-d4.md)、[E2 资格](instance-qualification-e2.md)
及 [E3 实例池](web-instance-pool-e3.md)。

## Web r09 无权威 Host bindings 准备

`PreparedSyncCode`最多持一份Host导入namespace/closure储备，无Frame、Owner、Run或调用授权；
当前调用通过原门后一次性移取，活跃时Prepared储备已空。正常缺货走原工厂，借用冲突/污染则拒绝，
不把污染当缺货降级。真正GuestInstance仍在invoke新建，原收费、完整身份门和2ms保持；
这不是实例预热或新增复用模式，Fresh默认不变。

新真实Chrome的私有bindings2为2/0、独立受影响Business5为5/0，不合称同一harness7；
原r08 Business5保留历史来源。Native生产cfg不变，r06实际绿保留。r09 App历史上已构建；当前GUI终态以r10最终收据为准。
