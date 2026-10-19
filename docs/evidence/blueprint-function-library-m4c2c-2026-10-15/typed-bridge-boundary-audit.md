# M4C2C typed Task 桥边界只读审计

> 2026-10-18 路径维护：共享函数执行实现已迁入 Player，源码链接转向当前同职责位置；本页历史基线和验收结论保持原记录。
日期：2026-10-15。HEAD `eec8446750eba9f7e92f9adf925d651a28d0b4fc` + 当前未提交 C2C，工作目录 `/Volumes/App/worktrees/09ff/Cell`。本轮仅核读Core/Runtime/App/Native/Web实现、锁定Wasmtime源码与Root日志；没有修改源码、运行Cargo/Node、操作GUI或提交。仅生成本报告。

结论：当前真实Scope/capture、完整Library source、grant检查、单个Native 36MiB caller峰值池、Store退出顺序、staged FIFO、成功/失败/取消的lease转移方向符合约定；没有把32MiB Store与36MiB DTO阶段叠加预约成68MiB。此前发现的 **P2 InvalidHandle错误分支遗漏**已由Root窄修，并由真实Native App catalog proof生命周期回归闭合。最终只读复核的当前实现blocker为 **0**；具体原发现、补丁和实际验证保留在第6节。后台桥验收与GUI/M4D作者值能力仍分列，不据此宣称它们完成。

## 1. Scope、完整来源与grant

- [Runtime bridge:448](../../../runtime/src/bridge.rs) 调正式library_preflight，验证实际VM scope/call/binding；输入先validate_inputs_in、canonical admission、validate_value_for_instance，再dry projection及copy reservation。捕获的是原VM入参，外部算法不能提供issuer、TypeTable或来源授权。
- [typed_tasks.rs:90](../../../runtime/src/typed_tasks.rs) prepare先completion_scope(ticket,true)，要求实际suspended library call为typed profile，capture.scope与原scope相同；在control reservation后才clone binding并移出capture。take inputs再次核验原ticket与精确binding，消费一次。
- bridge对foreign/重复live ticket会cancel并丢弃新capture，不能覆盖旧permit；捕获随completion、VM completed/faulted、cancel、Owner retirement和stop清除。对应清理在bridge:681、scheduler:550/921/967/1242/1339。
- App [function_tasks.rs:89](../../../player/src/application_runtime_host/function_tasks.rs) 核验Scope自身和EffectCallId.invocation，拒绝同effect重复task；[PreparedFunctionLibraries::resolve](../../../app/cell_editor/src/frozen_function_input.rs) 要求完整ExactCallableRef、真实CallableSpec、Task与active grant匹配。随后核验module digest、entry_key、ABI及实际profile。
- Runtime stage前核验actual Program/Manifest receiver source，完整tuple preflight→reserve→project→validate_outputs_in→validate_value_for_instance；final commit前canonical/owner/source再次核验。Manifest比较完整来源与已授权声明，并要求receiving table的canonical Arc，不能按TypeId/shape/包摘要单独推断来源。

这些门分别负责：Core可产生source-less候选；Runtime拥有实际Source/Owner/ticket；App持本次可撤销执行grant；已封口module/package只证明字节与合同，不授予当前Run执行权限。

## 2. 默认64MiB Run与caller峰值

`RunLimits::default.live_bytes=64MiB`。App [typed.rs:88–99](../../../player/src/application_runtime_host/function_tasks/typed.rs) 在take输入、参数clone与Wire编码前预约SDK `HOST_STAGING_BYTES=36MiB`：Native overhead=0；Web额外8MiB + 4×module bytes，覆盖桥侧副本。Runtime捕获输入/control与后续projection scratch有各自credit，不被36MiB掩盖。

Native `submit_typed_leased` 把该caller credit包装在真实Job中；execute把Store限制为32MiB，返回Wire<=1MiB。只在raw response范围/长度核验、staging预约和复制后，调用 [native.rs Store.into_data](../../../blueprint_function_wasm/src/native.rs)，再decode_response。

已检查锁定Wasmtime49.0.2的 `Store::into_data`：它调用manual drop routines并销毁StoreInner，返回用户InvocationState而不保留实例/linear memory；SDK的Instance/Memory/TypedFunc局部变量是Store关联句柄，没有独立保存这个Store。故DTO JSON/树分配发生在guest Store已经退出之后，正确模型是一个36MiB保守caller池覆盖这两个不同时段，不是32+36同时预约。

该credit是逻辑保留，**不等于进程RSS/精确allocator峰值**；编译器/机器码缓存、引擎线程与浏览器GC另有平台边界。默认Run的实际包Native fixture已经通过，小负载峰值记录为37775719字节（36MiB加原输入/控制等），不能推断默认64MiB能接纳任意最大16MiB DTO或多个并发36MiB调用。预算拒绝必须发生在后台启动前并交付原ticket的失败；Root已有对应真实回归。

## 3. caller lease直到真实Job退出或完整Output/drop

- [NativeTypedTask:257](../../../blueprint_function_wasm/src/native.rs) 只有TaskRetirement的retired标志为true才交付try_recv；cancel终态通知可能先到，但不会因此宣称guest已退出。
- TaskJob持CallerLease；排队拒绝/删除直接drop Job，运行失败在真正execute退出后drop；成功输出把 `job.call_lease.take()` 移到NativeOutput中。实际typed Outputs与Wire先释放，caller lease/staging随后释放；完整输出保留期间lease不提前退还。
- App `CallLease`同时强持Runtime permit所在SharedPermit和peak credit。成功回执后只claim原permit一次；输出只借用DTO，没有额外复制一套算法输出。cancel/retire仅标记请求，drain等待实际平台回执；Host close即使清App pending，后台Job/Output的caller lease仍独立保留必要数据。
- Web `Closure::once_into_js`捕获相同lease。submit throw由Rust执行一次release；成功/错误将callback转移到outcome；TypedTask.take要求!running；取消running task直到promise finally才release。RustTypedOutput.drop先清OwnedOutputs再dispose JS outcome。JS dispose/close/cancel先清callback引用并有disposed/terminal guard，晚回执不能二次发布或二次release。

Native job真实退出、输出drop与submit失败的DropSpy回归已核读；Web当前真实worker成功/业务错误与loading cancel的DropSpy通过。完整running cancel/close的JS可控harness支持上述源路径，但不能把它称作浏览器实际GC回收时刻证明。

## 4. Node/JSON容量与projection预留

- Core input/output projection对完整tuple做dry scan，核验完整Source、IDs、numeric、String/depth/nodes与结构费用；Runtime在build前预约input copy或 `output_cost.bytes×2 + temporary_bytes + output port control`。有Named constructor的temporary另列2MiB。失败不进入builder或保留部分result。
- [typed/wire.rs:161](../../../blueprint_function/src/typed/wire.rs) 的JSON allocation budget为16MiB，HOST_STAGING为36MiB；自定义seed在节点、Array增长和Map键/值分配前计费，键先限制64字节，duplicate/unknown shape、字符串、depth/nodes随后共享严格typed schema校验。DTO实际String.capacity、Array.capacity、map/row费用与转换预算继续由SDK计费；不是只检查最终Wire长度。
- Native在Store内只做bounded raw复制；销毁Store后才建JSON树/typed DTO，caller lease始终存在。Web外层typed receipt有2MiB+8192限制，decoded Wire仍走共享Rust typed decoder；caller callback直到完整RustOutput与JS wire释放，覆盖其间桥副本。
- 固定peak pool不会替代Run对额外Runtime结果、FIFO logical payload和prepared metadata的计费。Root Core N8/WBT8、Runtime N10/WBT10的cost/refusal回归证明它们是独立门。

## 5. staged后的撤权与FIFO

App每次 [typed::drain:152–165](../../../player/src/application_runtime_host/function_tasks/typed.rs) 重验当前Run/Instance和grant；revoked时cancel仍执行的平台Task，丢原Output/permit/shared中的staged成功，并保留Permission失败，不再次启动算法。实际Native包回归 `typed_revoked_staged_success_never_writes_author_variables` 在full FIFO中先staged成功再revoke，最终没有写成功变量且算法调用数仍1。

[complete_staged:265](../../../runtime/src/typed_tasks.rs) 先completion_preflight原ticket、absolute payload/live bytes、FIFO ready容量；Budget返回RetryableNotAccepted，尚未clone staged HostValues、没有重跑projection/guest。只有容量与资格通过才clone/canonical-admit并commit，一次移除原ticket、清permit候选与credit。

完整tuple的source/canonical检查仍在真正final admission。Runtime10和实际App full-FIFO回归保持同ticket、同candidate、同credit，成功/错误都不伪造新ticket。终态错误fallback使用有界LibraryCallError clone，是失败交付路径，不应把“staged成功FIFO无clone”扩张为任何错误分支都零分配。

## 6. 原P2 InvalidHandle原因混用：已修复并实跑闭合

原采样App typed.rs SHA256 `0fa76ccb70c5dc3a2ef91082f9653a5213a73ba4944327e984796d8935c2b318` 在最终complete分支对所有InvalidHandle直接Ok(true)，删除pending并drop staged permit。Runtime [library_types.rs:29](../../../runtime/src/library_types.rs) 对missing/expired Manifest proof也返回InvalidHandle；已通过的 [typed_final_admission…:845](../../../runtime/src/typed_task_tests.rs) 在staged后drop实际Host candidate触发final admission失败，同时保留staged permit、credit和原host ticket，ready_count=0。两处组合构成活跃VM可能丢唯一Host pending的liveness遗漏。初报时只有源码与Runtime回归证据，未冒称已执行App反例。

Root现修 [typed.rs:250](../../../player/src/application_runtime_host/function_tasks/typed.rs)：先释放成功Output、原permit及shared源候选，再用**原ticket**交付有界Unavailable/typed_source错误。失败completion仍使用 [scheduler.rs:371](../../../runtime/src/scheduler.rs) 的实际suspended binding、source attribution、completion_scope和FIFO/budget门；Err分支不再重新接纳已过期名义成功值。如果原票据真正late/consumed/retired，普通失败completion再返回InvalidHandle才移除；如果Budget/FIFO暂拒，work.failure保留并通过 [typed.rs:274](../../../player/src/application_runtime_host/function_tasks/typed.rs) 同ticket重试。该修复没有重派发guest、猜错误字符串或弱化Manifest。

已核读 `root/app-source-retirement-fix-check.log`：cell_editor及受影响依赖check成功，8.22秒；这条日志只证明编译。随后独立Native App验证新增 [typed_staged_success_with_expired_catalog_proof_fails_original_live_ticket:735](../../../player/src/application_runtime_host/function_tasks/typed_tests.rs)：使用真实typed package、实际catalog/provider，先staged成功并占满FIFO，替换同完整内容且重新validate的LibrarySpec/LibraryCatalogEntry所有者，确认旧Weak proof自然过期、grant仍active、receiver Instance和原ticket仍live；不改Runtime manifest或伪造source。

`app-native-typed-proof-final.log` 实际组7/7通过，0fail/ignored，1.15秒。新增项确认：原ticket收到Unavailable `cell.wasm.typed_source` 和 `frozen proof expired`，保完整callable/source attribution；原scope没有成功completion，Integer capture保持0，名义槽查询因过期proof被InvalidHandle拒绝；再完成旧ticket被拒说明失败已消费原票据；Host dispatch仍1，pending/retained/copy_bytes/pins最后为0。此前候选现有App实际路径与修复验证，当前该问题闭合。

仍有验证边界：新增项在FIFO空出后触发source final-admission失败，未单独构造“失败fallback本身再次FIFO/Budget拒绝”的真实App停点；同ticket保留work.failure路径已经源码复核，既有Runtime/App full-FIFO回归另行通过。正常GUI何种动作会替换catalog所有者未由本审计演示；这是后续GUI/作者生命周期验收范围，不将受控真实Host/provider回归扩张为GUI全覆盖。

## 已核读证据与未验收边界

| 门 | 原日志/结果 |
| --- | --- |
| Core projection | core-projection-native-frozen.log N8；core-projection-chrome.log actualChrome8 |
| Runtime capture/stage/FIFO/manifest/cleanup | runtime/typed-native-final.log N10；runtime/typed-chrome-final.log actualChrome10 |
| 实际Native App typed包 | 最终app-native-typed-proof-final.log 7/0、0ignored、1.15s；原app-native-typed-final.log 6/0保留历史；新增真实catalog proof自然过期、活跃原ticket失败与清理 |
| Native Backend | root/native-leased-tests-second.log lib13+backend8；root/native-lease-actual-lifecycle.log typed3/0，实际exit/drop credit回归 |
| JS桥harness | root/app-web-typed-host-tests.log实际20/0、0skipped/cancelled，48.549083ms；已核读源码与原日志，含typed output disposal及running cancel promise retirement一次lease释放 |
| 源过期窄修check | root/app-source-retirement-fix-check.log实际cell_editor check通过，8.22s；不作为运行测试 |
| 实际App-linked Web backend/worker | root/app-web-typed-real-first.log明确Running headless tests in Chrome，2/0：完整typed worker值/peak lease与loading cancel一次释放；本代理核读源和原日志，未自行执行 |

新增的Web2是实际Backend/worker门，不是完整GUI项目作者流程；当前没有由本审计证明新的typed库GUI导入、节点连线、项目Run、保存重开或全部并发故障向量已验收。上述各部分不能合并为完整C2C完成声明。日志计数按实际来源分列，不把重复lib13两次计为26个unique tests。

## 当前审计采样 SHA256

```text
blueprint/src/library_projection.rs
556006ac12b63888dd0c823853f9019d7c0c3245b983a061844469fd48813144
runtime/src/typed_tasks.rs
5ce9f6b6a17328134a119a02ce2f7eeeff9abef358be945292bf53b9dd8194ef
runtime/src/bridge.rs
771687a2bf459a8b6b1d36a04231942f7006657af1a945357f99582798ca8486
runtime/src/scheduler.rs
929a05540027e1eeaa7537ea9127b4413a589b35324b194b7bd780ab6266791f
runtime/src/session.rs
3cea1c56c2527699dbba562cd5b7d1f9966711250c43b13405b9af92d525d7cf
app/cell_editor/src/application_runtime_host/function_tasks.rs
87b34b989abcd269eef64c7a5859ba34da7d73180797af17f808a601fc8e84ea
app/cell_editor/src/application_runtime_host/function_tasks/typed.rs
51e4f04fc437df3dfe86f37568bb045ff5bffaa31294e36b08f3300644d9e940
app/cell_editor/src/application_runtime_host/function_tasks/typed_tests.rs
9d024d032f9f81e5744c4605083e1b3266166d24a1df2744a17204569c772872
app/cell_editor/src/application_runtime_host/function_tasks/native.rs
9a75b73d14a8a0b6281db0b6b0a6fceacc4f708da3b9e50c24342cde627e434a
app/cell_editor/src/application_runtime_host/function_tasks/web.rs
9803a9be14400ff4f8927851d6e47df306b4815025bdd015059760f2d440f1ab
app/cell_editor/web/function-tasks.js
ad340b6311d916900f9e812996a7df754021157c7b2126679e23099947ad218a
blueprint_function_wasm/src/native.rs
0addeb46c7662746d5fcd539f51c84b4c7fb0753e408acf804918681fb6b9c0b
blueprint_function/src/typed/wire.rs
2e0cdda1e2e9d244e73b492f7304a2c8f27398f165aad863c1da9bc1ca1c30f4
```

以上是最终只读复核的源码采样；本报告保留原发现、Root补丁、实际回归和新hash。最终冻结candidate由Root整合证据确定。本代理没有运行新Cargo/Node或修改任何生产/测试源码。当前只读审计范围blocker为0；GUI Project作者闭环、M4D compound default/parameter/override与进程RSS/浏览器GC精确峰值不在这些后台门的完成范围。
