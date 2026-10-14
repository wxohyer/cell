# M4C2B typed Wire / raw / Native backend 独立只读审计

日期：2026-10-15，UTC取样时间 `2026-10-14T17:56:40.521860+00:00`。仓库 `/Volumes/App/worktrees/09ff/Cell`，分支 `codex/blueprint-function-library`，当前HEAD `9ddcb7d9706bf5603e997d5770a2ec3906b6e7b3`。工作树仍有实施中的未提交修改；本报告只对应下方源码指纹，不将HEAD本身当作新功能清单。Root在审计期间已修若干发现，以下以最后复读为准。

本次没有修改源码或执行Cargo；仅写本报告并读取现有日志。用户提及的 `typed/guest/abi.rs` 当前不存在，正式ABI源码实际为 `blueprint_function/src/guest/abi.rs`，本次已按该入口审计。

## 当前代码结论与阻塞

当前最后复读未发现仍开放的typed Wire/raw/Native来源、完整tuple或取消发布漏洞。初读发现的超长JSON key先copy、generic JSON AST staging低估、静态profile不完整、tightened编码限制不兑现、Store实际生命周期flag与request Vec实际capacity问题，均已由Root修复并在源码复读确认。

旧探针profile证据项已关闭：已复核 `root/typed-native-scoped-final.json` 与 `root/typed-web-scoped-final-report.json`，两者profile均为 `cell.typed.v1`、configuration均为 `typed-task-1`，6个向量都引用新冻结模块 `sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470` 并通过。各自10次warm sample也全部通过。旧 `typed-native-probe.json` 的scalar标签仅保留失败历史，不再是当前证据或阻塞。

Root已产生同冻结模块的真实Native与浏览器worker执行证据，本报告没有沿用初始“尚未执行guest/未核实Web”的状态。Runtime/App正式接纳与最终源冻结/跨调用方回归仍单列限制。

## 已修项与最后复读证据

| 初读发现 | 最后复读修复 |
| --- | --- |
| JSON map key先String分配后64字节门 | `typed/wire.rs:37-41` Key DeserializeSeed在visit_str中先检查≤64再owned copy；map用next_key_seed，未知/重复/组数量拒绝保持。转义解析scratch由host总包的4MiB部分覆盖，不将Key visitor误称为serde内部零scratch。 |
| raw-byte×32无法覆盖generic JSON AST稀疏map峰值 | `wire.rs:32-61` 16MiB ParseBudget：每Value64、每array位置128、每mapentry1024+key、String实际len，allocating branch前预约。Native从旧ratio改为固定HOST_STAGING_BYTES36MiB，64MiB typed池，先预约再copy/decode。 |
| ModuleSection仅scalar拒Bytes，profile类型门不完整 | `blueprint_definition/function_library/validation.rs:697-753`共享按actual callable的validate_wasm_callable_in_library用于Exact ref/LibraryImport，避免把其他独立Native Function重标成WASM Task；ModuleSection仍用validate_wasm_library_profile全module wrapper。scalar/buffer类型类别禁令及typed禁止Bytes保持；package.header同时比较完整type table，包含numeric。 |
| 编码可能产出同tightened limits下无法解码的JSON | `wire.rs:71-75` encode先byte-bounded serialize，再同parse admission检查nodes/depth/string/IDs/JSON allocation；request/success/business error encoder都走该helper。没有只把限制应用在decoder。 |
| is_running在Instance构造期false而Store已存在 | `native.rs:1018起`在Store创建前标executing=true，ExecutionGuard先于Store局部声明，反向drop使Store先清理、flag后false。typed任务另用TaskRetirement，try_recv/is_finished等待TaskJob持有raw request/module完成退休。 |
| 小request长度配超大Vec.capacity进入长期队列 | `native.rs:507-514` typed submit在decode/queue前拒capacity>2MiB；len仍受Wire1MiB。2MiB是允许bounded serializer Vec增长的保守backing门，避免只按len声明物理费用。 |

这些是最后源码顺序证明，不以compile成功代替预算/生命周期验证。

## ParseBudget / 36MiB 常量是否覆盖实际容量

- 当前JSON使用serde_json默认BTreeMap：workspace没有preserve_order；已读build fingerprint亦无该feature。serde_json-1.0.151 map.rs:23-34确认MapImpl=BTreeMap；本机Rust1.99 btree/node.rs:43-66的B=6、leaf11槽说明“一个entry不是只分配一个entry”。旧32倍raw ratio因此不足，但现1024/entry费用足以覆盖所观察64-bit String/Value leaf/internal行及64字节key，避免稀疏map反例。
- 数组每项先收128，再Seed收Value64，涵盖JSON Value数组amortized growth；不是只收len而忽略capacity。末尾试读也保守收位置费用，属于偏高，不形成低估。
- String branch从slice反序列化走visit_str，先string limit再收实际len后copy；UTF-8预扫描与JSON bytes≤1MiB先于Deserializer。serde解escape scratch仍可能先分配，但raw≤1MiB、解析buffer增长和wire copy纳入额外4MiB，而不是假设所有String token零临时空间。
- DTO解码全值节点≤16384、深度≤32、List≤4096、Record≤256，后续DataLimits总费用≤16MiB。候选decode在AST消耗过程中创建；固定预留同时覆盖JSON16MiB+DTO16MiB+wire/parser/output scratch4MiB。拒绝路径也持permit到copy/decode结束，没有为invalid generic AST只收valid typed shape成本。
- Native typed pool累计64MiB而每成功output持36MiB，因而最多保留一份完整typed staging；第二份在第一份output drop前可受控Budget拒绝。该设计已在typed生命周期测试中明确检验，不应宣传ACTIVE_TASKS=2等同于可保留两份typed输出。
- 以上是显式保守allocation reservation，不是精确allocator RSS。typed pool64MiB也不是整个进程（编译cache、Store、scalar/buffer池）的总RSS上限。
- Parent告知Web使用同36MiB同步transient，Promise之后由Runtime另计。本任务未审Web JS结果寿命，不将“返回JS对象继续持host permit”写成保证。

## 完整tuple / numeric / status与错误

- encode_request在host展开合法scalar defaults并按actual spec准备；decode_request要求完整inputs/parameters长度，再用prepare检查全部实际键，漏传不回退defaults。unknown keys在prepare拒绝，primitive类型与Named closure按同库声明校验。
- strict tree拒duplicate JSON keys、未知shape/key；Record FieldId数组再次去重；List/Record/Enum IDs解析后均按actual library context核type/field/variant库存。候选只有AuthorValue/IDs，无TypeSource/Project/Host authority。
- integer坚持规范十进制字符串，parse i64后重编码相等；number有限，f32按声明归一，Color先检查原f64有限和cast f32后有限，再正零，Vector固定3个f64分量。i64最大值不经过JSON number精度路径。
- 成功status0必须完整outputs字段集合，经validate_outputs numeric/shape/budget门。status1只承认声明business error，字段必须属于本callable，拒cell.sdk保留码、未知code、超限错误及unknown error key。System/SDK错误不编码为business success或默认输出。
- guest invoke_typed遇SDK/协议失败返回2，不生成成功descriptor；Native只对0/1解析消息，其他status受控Abi拒绝。当前message沿旧scalar“undefined status”措辞，不据此将status2当已声明business错误。

## raw/profile/guest ABI

- 独立magic CELLBTF1与raw.typed.v1；record≤1MiB、types64、members4096、fields每组256/总4096、functions256、List4096等先于receiver metadata接纳。raw携stable key而非Rust布局/指针，Native/raw均使用唯一Definition derive IDs。
- raw decoder拒truncation/trailing/magic/count非法、unsupported default/parameter与wrong constraint mode，最后完整LibrarySpec验证。pack只接受一条raw，typed/scalar/buffer混用或raw+final拒绝；最后final section/digest/profile另验证，不执行guest describe。
- 旧scalar/buffer库存与magic没有被typed字段偷偷扩展；最终ModuleSection/Exact ref/LibraryImport现在复用真实profile gate，不只依赖Native submit的后验request拒绝。
- guest arena只登记两次host allocation，总输入≤requestlimit+8；指针必须精确匹配owned request和8字节descriptor、不得同ptr。attempt consumes one invocation，失败不重试旧实例；响应owned Box进入arena后才写descriptor。没有从任意数字重建Rust slice，也没有把DTO当Runtime lease。
- 每Native call fresh Store，memory32≤32MiB、fuel10M、deadline2秒，version/alloc/invoke共享fuel，profile禁imports/start/shared memory等。invoke后重新借用memory并检查response范围、wrap/null/empty/overlap，再stage copy。

## staging ownership / cancel / actual exit

- NativeOutput私有StagingPermit与raw wire/typed DTO同寿命；NativeTypedOutput借用getter不拆出permit。完成/取消同一terminal锁，迟到finish不覆盖旧terminal；take后cancel不把已完成结果变成二次cancel。
- typed try_recv/is_finished受TaskRetirement旗标约束；Job drop后才能消费，queued cancel同步移除job与rawrequest，running cancel等epoch/fuel/gate退出并drop Store/Job。compile缓存本身仍独立拥有verified module，不能把task retirement解释为cache全部释放。
- store gate在关键调用及decode后检查cancel/deadline；错误不发布部分typed outputs。Store flag在create前true且drop guard在Store之后false，避免cancel receipt先于实际guest退出的误读。
- inputrequest只保留有限backing（2MiB/queued slot），outgoing host stage固定36MiB并计入typed64MiB池；backend drop继续取消任务，epoch线程保持到实际worker退出。Data/source permission接纳仍属于后续Runtime/App，Backend候选不授予Run来源。

## 已读取的局部与真实执行证据

| 证据 | 观察结果与范围 |
| --- | --- |
| root/raw-conformance-first.log | SDK typed_raw 2通过：Native描述/raw完整IDs/numeric/hash对照与截断/尾部/magic/count拒绝。 |
| root/typed-wire-first.log | SDK typed_wire 2通过：完整tuple、IDs/duplicate/非规范integer拒绝与直接Rust guest body对照；该测试本身不是实际WASM执行。 |
| root/typed-abi-wasm-first.log / typed-budget-check.log | wasm SDK check与Native backend check日志通过；编译不能代替实际host执行。 |
| 初版root/typed-seal-profile.log | memory recipe修正后初版seal成功，digest be2caf36…59d7881。当前双端正式证据已换成新摘要914eaaa0…ef585470；旧typed-seal.log的memory maximum拒绝及旧摘要均只作历史。 |
| root/typed-native-scoped-final.json | 新摘要914eaaa0…ef585470，profile/config正确，6 case全部pass；nested/negative-zero成功和business-range有实际Wasmtime回复/fuel证据，后三是host Wire前置拒绝；warm iterations=10、samples=10，每sample pass且同module digest。 |
| root/typed-web-scoped-final-report.json | 同新摘要/profile/config，6 case全部pass；warm iterations=10、samples=10，每sample pass；Web lifecycle数组为空，不能把这份向量报告当浏览器cancel/pressure验收。 |
| root/typed-chrome-scoped-final.log | actual_typed_guest_vectors_in_browser_workers实际headless Chrome WBT 1通过/0失败，日志含Running headless tests in Chrome。 |
| root/definition-scoped-profile-final.log | 新function_profile_contract subset回归1通过：实际WASM Task引用可以与无关Native Function共存；whole-module wrapper仍拒该Native Function。较早scoped-profile-first.log失败不作通过。 |
| root/native-typed-lifecycle.log | 真实Native backend native_typed 2测试通过：fresh Store/profile/partial tuple/duplicate/overlap/undeclared error/status fault；permit持有/释放、cancel退休、backend drop。初版Range<u64>索引编译失败已被后续日志替代，不再列当前编译问题。 |

测试日志未与本次最后源码哈希逐一绑定，仍不能合并宣称“所有最后改动最终冻结通过”。本次没有执行真实guest，但读取到了Root新产生的真实Native日志，因此也不再说真实Native guest完全未验。

## 未验证与后续门

- 已核实同摘要Native/Web 6向量+warm10以及实际Chrome WBT1；未核实Promise后Runtime复制信用、App正式ticket/source接纳或作者作品闭环。Web报告lifecycle=[]，不扩张为Web取消/资源压力门通过。
- 未执行完整workspace/跨调用方、旧golden/全profile回归，也未重新跑parser allocation boundary/2MiB request capacity/retirement最窄故障用例。局部日志的测试源可能继续变，最终receipt须绑定最后source SHA。
- probe profile/config已正确重出并与同摘要双端证据一致；正式profile协议文档、最终源码格式及跨调用方冻结仍由Root闭合。
- 当前代码只读审计可关闭，没有剩余独立确认的代码或旧probe标签阻塞。上述Runtime/App与广泛验证门继续由Root推进，不能用此关闭宣称App阶段全完成。

## 最后补充复核：callable scope与双端冻结

`blueprint_definition/src/function_library/validation.rs:680-705` Exact ref先选择并核实际function身份/version/digest，再在WASM分支调用 `validate_wasm_callable_in_library(actual LibrarySpec, actual CallableSpec, profile)`。`library_call.rs:190-200` LibraryImport也只对确切引用的实际callable执行profile规则。其snapshot可有其他Native函数，但没有被同WASM profile强制重新分类。

`validate_wasm_library_profile` (:717-719)只作为complete static module wrapper，对该module所有functions循环；`blueprint_function_wasm/src/section.rs:113`仍使用该wrapper。因此subset引用放行不意味着静态WASM module可携Native Function，也没有取消scalar/buffer named/Color/Vector类别禁令或typed Bytes禁令。非typed profile仍限制拥有的type-table类别；本回归不证明任意类型发布能跨profile混入。

`LibraryImport::source_key` (`library_call.rs:118-139`)仍对实际callables逐个比较implementation publication。原混publication拒绝fixture `library_types.rs`仍保留，后续Definition日志的library_types 10项通过；single-reference subset不构成混publication放行。初版subset日志曾失败，后续已修并通过，不能据旧失败把新代码列成阻塞。

最后module digest为 `sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470`。scope补丁之后已重新编译/seal；Native每case及warm10样本都带此digest，Web六case带此digest、warm10 sample有pass/worker metrics并与同配置plan关联。两个报告顶层pass和performance.pass均true，profile=cell.typed.v1、configuration=typed-task-1。实际 `scoped-final/cell_function_typed_fixture.wasm` 与可见Chrome所用 `web/fixture/cell_function_typed_fixture.wasm` 已逐字节SHA确认都是914摘要。前一07d8候选及其frozen文件只保留历史，不能与914证据混用。新增subset Definition单测已有后续pass；双端运行仍不代替其所有App/Runtime调用方验收。

## 审计源指纹（更新）

最后补充取样UTC `2026-10-14T18:12:26.440595+00:00`；HEAD `9ddcb7d9706bf5603e997d5770a2ec3906b6e7b3`。共23个审计入口/manifest/test文件，聚合SHA256 `696b682ff7409d3685bdc7d3938464008e26e26ed45dcd5231cb4845220d3b25`。算法仍为排序路径 + NUL + file SHA256 + newline的拼接SHA256。新增callable gate/LibraryImport/subset测试已计入；该指纹为本次只读快照，不代替最终提交。

| 仓库相对路径 | SHA256 |
| --- | --- |
| Cargo.lock | 83ab0c6304a0ad69154d219861daeab1b35cfdd4d5af0b966006261007cddd2d |
| Cargo.toml | f9b0f42ad7ec260229c5600f5d1ec907eb33301d4d4e9e2bc1c74d1ef6884d07 |
| blueprint_definition/src/function_library.rs | 8a898638a07c2ecbde1aa4d677b262d6b812b15dea4684e8d32da7b6c207d7d2 |
| blueprint_definition/src/function_library/validation.rs | 44a3f2e86683add97ed15bf1147e14b5da8ddafac86421486a155b11ec39d24c |
| blueprint_definition/src/library_call.rs | b2d48296b9a90680447afea1b19664567a2ee890965645c577ea0fe58f3f173b |
| blueprint_definition/tests/function_profile_contract.rs | cbaa51264e94b7fff189f29e15439d7dc04ef9777b41f2e296b0f4162d8bf36f |
| blueprint_function/src/guest/abi.rs | fa2c266e1ae752fd764b932fa79b1371fdd464f6749a997c6021408d7430c39f |
| blueprint_function/src/guest/mod.rs | 33b6b3188d0d820485885e424f4fd54fdf1dade97c16256b45ad47a90e1f48b2 |
| blueprint_function/src/guest/raw.rs | 071b3b8df07f7e8f9d4fc32d0aa82eb4b7814ad91320ab1d9fe8c80c42c789a8 |
| blueprint_function/src/typed/invocation.rs | 405b787d2e8d63f2366e46fa2c7b52ceb244afd08cf9a347fe18de45930fad90 |
| blueprint_function/src/typed/mod.rs | 23389fb864a11ecc4822bbc3161f050f024dae880143a15668e8167c211044f7 |
| blueprint_function/src/typed/raw.rs | df89d077c5e253b02220c14376cb7c2f4b6313b0821351ce282a2e156711b638 |
| blueprint_function/src/typed/wire.rs | 2e0cdda1e2e9d244e73b492f7304a2c8f27398f165aad863c1da9bc1ca1c30f4 |
| blueprint_function_macros/src/typed_expand.rs | 57bd22f32908855d8c4968366ef602046284ca468283cbf1ce4d00f1998a8448 |
| blueprint_function_wasm/examples/support/native_vector_plan.rs | cd31aa4fe815e31e27bf1500e3242fbd88da6e0b3b630f4f213e794110c7ad0b |
| blueprint_function_wasm/src/native.rs | 81464e1b0d90e7b0c778aa82d00451ae027a5bb73708bba64f2d5c50473f91ee |
| blueprint_function_wasm/src/native/buffer.rs | 0dde698303cbdac12064269c7fb67def05efcd8236aa2a518da51b0a0ebb3821 |
| blueprint_function_wasm/src/native/tests.rs | ad5477f92ced19b19e1c7fd3301de9e131383f259883d52021cfface71c69929 |
| blueprint_function_wasm/src/pack.rs | 3a210aa5a6dd0df77905390ea8735004af033f232a7aecf124b1eeead84820c3 |
| blueprint_function_wasm/src/package.rs | 6ab38a547d7caf15b458c27154328d6fcef8b2090d8c6ee4bdcf7a2305674b06 |
| blueprint_function_wasm/src/profile.rs | 2aa2fc2943931dcbcce1bc699208c9a9950b8f75e23b838a36fe68c5f5a9c9d4 |
| blueprint_function_wasm/src/section.rs | 0cd06c9e15cbb09505357dd6cf13ac5f8e49c338d227518b46f5f69bbd5c399b |
| blueprint_function_wasm/tests/native_typed.rs | 37696a9d968fe4b9d024b39ada3d5400e04316f69124bd0a5debe9ad34a514b2 |

## 最后 scoped-final 证据与文件指纹

复核UTC `2026-10-14T18:19:13.280100+00:00`。最后摘要914eaaa0…ef585470；此前07d8ed62…1155c96只是前一冻结候选，不作为最后交付摘要。以下文件已直接读取/计算SHA，原base目录be2 fixture也不作为最后产物。

| 文件（m4c2b内相对路径） | SHA256 |
| --- | --- |
| root/typed-native-scoped-final.json | 97bc8721a24d66b077067f5798dfe96b29289d5f189d283bbfacde90d8260acb |
| root/typed-web-scoped-final-report.json | a5c2712fd89dd3f850a6fcd1317ddc6cff32e246875ae0c0893773c7580b0c1e |
| root/typed-chrome-scoped-final.log | 1e6245890c5b5deade49fdd2f9fbe2f8cc30e1d2339024f93442d947aa492316 |
| root/typed-scoped-final-seal.log | 6b4b0fb7e64a4e406aec1f500c9e096637181675ae26f9898a3fcbf0b8d94568 |
| root/definition-scoped-profile-final.log | dfc4ff4dc955dfbb4df46a136ee95fbe5aebbf4f468064741e677c4d65b4001d |
| scoped-final/cell_function_typed_fixture.wasm | 914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470 |
| web/fixture/cell_function_typed_fixture.wasm | 914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470 |
| scoped-final/probe-vectors.json | 15718d99188ba369c315da3d7274fef537675aff0654485d13dbf7d6580b6b21 |
