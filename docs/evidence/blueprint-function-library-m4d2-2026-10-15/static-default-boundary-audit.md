# M4D D2 static default 最终边界复核

日期：2026-10-15。基线HEAD：`c2ef67e5a9722fa60743ef62dbaaab46ccb147b6`；工作树含Root未提交D2实现。本轮只读检查当前源码、文档与现有日志/冻结产物，仅更新本报告，没有改源码/测试，也没有运行额外Cargo套件。

## 当前结论与范围

**本审计范围内未再发现可证实的生产Source、metadata或默认值预算阻塞。** 原中间报告R1–R5及后续指出的single raw默认、ID scratch、Native unused declaration检查均已修复，不再列为当前未修。完整tuple的借用预检在默认clone前；所有profile注册的完整metadata/default检查在CallableSpec clone前；静态描述与actual LibrarySpec接纳共享同一AuthorValue/声明合同，没有新Source registry、持久值体系或候选自授权。

本结论只覆盖Definition/SDK/macro/default/raw/隔离WASM后端。Core/Runtime作者参数投影、正式Command/Inspector与Editor保存冷重开仍属后续独立门，不能从本报告推导完成。已有Core/App typed执行基础也不自动证明本次D2新增compound默认/parameter作者接入。

复核期间Root在最终冻结运行之后又补了const全文本累计检查；该源码已读到，下面明确区分它与之前的运行证据，不以旧编译结果替这次补改背书。Root的最终统一source/guest冻结核对仍需采用最后候选。

## 已关闭问题与当前证据

| 原问题 | 当前源码路径/顺序与证据 | 状态 |
| --- | --- | --- |
| R1 legacy Native/Guest先clone再拒compound默认 | native.rs::new_profile和guest/mod.rs::new_profile对所有profile先做header检查及preflight_registration，再clone callable specs；六种正式constructor的primitive内compound、depth40回归均拒绝，预算错误Kind保留 | 已关闭 |
| R2 完整metadata/default库存不足，直接static spec缺aggregate门 | preflight_registration计header/types/全callable metadata/default text、字段4096、函数256/group256/errors64/capabilities64、默认bytes16MiB/nodes131072；StaticTypedCallable::spec在resolve前检查全descriptor metadata、copy_plan和default文本合计 | 已关闭 |
| R3 静态List收集capacity超过len计划 | StaticAuthorValue.resolve先可失败copy_plan，再Vec::with_capacity(items.len())后push；不再Result<Vec>增长分配；运行时非法metadata不会直接触发const assert panic | 已关闭 |
| R4 稀疏BTree叶节点费用低估 | top input/parameter与嵌套Record按2048 allowance收费，from_return用reserve_map_rows，Vec rows分开；tight-budget单input/parameter/record/output公有转换回归通过 | 已关闭 |
| R5 BudgetExceeded降成InvalidContract | NodeError::contract_validation/definition_validation按code映射；raw default_text/default_count/depth/node/bytes使用BudgetExceeded；实际constructor与raw边界回归通过 | 已关闭 |
| raw仅有aggregate限制，单默认晚检查 | DefaultBudget在String/Vec/map分配前双扣local1MiB/16384与global16MiB/131072，depth32；tiny raw含三个256-field Record的超额default在single gate拒绝 | 已关闭 |
| stable ID helper临时文本未明示覆盖 | static copy_plan/checked_cost加入256 scratch，raw每默认local scratch及总账本保留；helper仍为Definition正式derive_type_id/field_id/variant_id，无宏自行UUID | 已关闭 |
| Native const门遗漏unused member numeric/List容量 | validate_closure对所有Record member.checked，对所有List max_items和element.checked；真实macro consumer新增unused List0、4097、错误numeric三负例通过 | 已关闭 |
| const文本总额文案强于当时实现 | 本次复核及时反馈后，Root在validate_defaults加入header/types/callable/error metadata和default正文的统一text累计；default_group接收text且使用checked_cost第三项；1MiB gate已读到。此为本轮末次补改，运行证据时序见下 | 源码已修；末次补改证据单列 |

## 仍然成立的边界

- Definition author_values.rs的noheap copy_cost按计划clone长度计String/List/Record，深度32、nodes16384、single1MiB、String64KiB、List4096/Record256；given候选由SDK预算按实际capacity收费。两者职责不同，没有用clone len抹掉已拥有候选的slack。
- validate_library_author_field按实际immutable AuthorTypeContext校验完整同库type地址、Record所有成员、Enumvariant、List容量及nested NumericContract；normalize随后才原地归一。Binding/None/Bytes/foreign作者地址拒绝。
- StaticAuthorValue只有库内稳定type/field/variant key；单独resolve返回source-less候选，不授Runtime来源、publication、import或运行许可。actual LibrarySpec/完整元数据仍在正式注册/调用时复核。
- typed prepare先检查完整given/default inputs和parameters与aggregate额度，再clone任何默认、再归一/业务转换；晚missing或非法given不会fallback默认。相同default用于多个field按多份收费。
- macro default_value只允许typed input/parameter的显式静态路径，与primitive default互斥，任意表达式、output默认与legacy新语法拒绝。真实Rust traits决定type alias、f32/窄整数；宏不执行Rust Default，不自己派生ID。
- Native guest=false宏表也执行StaticTypedLibrary.checked，guest raw复用相同闭包/default签名；完整record fields、enumvariant、List容量、nested numeric及未使用声明都检查。原scalar/buffer StaticScalar是同描述的受限alias，sealed执行类型与旧raw tags不扩张。
- scalar/buffer显式窄adapter与library codec保持规范decimal i64；compound嵌套Integer也不经过f64。canonical参数仅有Named时同样冻结类型闭包；type声明/numeric变化进入摘要，Source授权单独由真实publication限定。
- typed Wire仍要求guest完整tuple，不能因有默认而在decode漏键后补齐；输出完整性、status、已声明business错误和后端staging/actual exit门未被默认值接口放松。

## 现有验证复核（本轮未重跑）

1. 独立新增default_registration_bounds：`registration-native-final.log` Native10pass；`registration-chrome-final.log`实际headless Chrome10pass，包含run_in_browser marker。六种public constructors有合法control，72次非法注册/宿主；sparse input/parameter/record为body0；from_return低预算为conversion0；raw single/string/container Kind通过。报告见registration-bounds-validation.md。
2. `macro-native-const-second.log`：真实consumer harness1pass。结合当前macro_compile.rs的用例内容核实default path、duplicate member、wrong root、numeric range、SDK rename+shadow positive和Native unused List0/4097/错误numeric三个负例，不把1个harness误报成1个compile-fail case。
3. `contract-sdk-wasm-alltargets-first.log`：按每crate测试分段独立求和，Definition99、SDK87、Macro9、Wasm53，总248pass，未见失败。87中包含macrocompile harness和newbounds10，不能再把子项重复加总为另一测试总数。
4. `static_author_defaults.rs`在全量日志5pass，覆盖新静态/raw默认；compound_defaults.rs在全量日志6pass。旧scalar/buffer raw黄金独立1pass仍在日志，当前default记录未默默换profile。
5. 实际冻结Native与Chrome报告如下，均9case+warm10、pass=true，profile=cell.typed.v1、configuration=typed-task-1；用例含author-default-tuple、author-parameter-override、author-business-range。Web的lifecycle=[]，所以这些报告不证明取消/Owner/FIFO压力或Core/App接入。

本轮末尾新增的const全文本累计检查，发生在上述macro/all-target及de005冻结证据之后；本代理按要求不运行额外套件。Root需要把它包含在最后source冻结确认中，不能把前面日志改称该补改已验证。

## 冻结产物身份（已独立核对实际字节）

- module：`frozen-final/cell_function_typed_fixture.wasm`，701548 bytes，`sha256:de00507f92bc471fb43f21ff60a5aed5ca37d9848b5abfde2f819abded81f03c`。
- vectors：seal.json记录9cases，vector_sha256=`7a6621b62ef8162d492a5f62127d74baf1478f5100ec3962631cf2e57acedd71`。
- package合同摘要：`sha256:b8cc6eeec859617060b094dd51e4dc2de36f04c8d733bd75797c85044858e91b`。已解压index.json核对全部4个index内容项长度/SHA，并依正式package.rs算法计算SHA256(domain cell.function-package.v1\0 + canonical index)，与pack日志一致；包内code/typed.wasm也为同de005。
- ZIP文件物理SHA：`dfead10f814231f088c1ebff3571efae2b7fe60f9579fcd02c2acf54f37d4cc5`。它与上述package合同摘要语义不同，不混写。
- Native：native-author-frozen-final.json，wasmtime49.0.2，9/9case、10/10warm，全部样本module_digest同de005。
- Chrome：web-author-frozen-final.json，实际Chrome155，9/9case、10/10warm；实际执行case的module_digest同de005，host拒绝向量按预期在执行前失败。最终staging/input/output transport统计均0；lifecycle无case。

这些产物属于本轮末次const text补改前的已验证冻结候选；后续若重新编译字节改变，最终报告应换成新module/package身份，保留本段为历史证据，不声称de005永远对应后续源码。

## 文档复核

当前SDK README M4D2、macro README M4D2与typed fixture README均把SDK/隔离WASM和Core/Runtime作者投影、Command/Inspector、编辑器冷重开分开，未发现把后端验收冒充GUI/产品闭环的当前断言。新增const全文本门补齐后，macro README的node/text/copy总额表述有对应源码；最后补改验证时序仍应如上保留。

SDK README的M4C2A及M4D1段保留了当时尚未接入的描述，与后面的D2当前节有历史阶段差异；应按阶段读，D2节是本次default能力当前范围。它们没有扩大验收范围；若整合文档可加“历史阶段”标签减少歧义，但不是本审计的代码阻塞。本代理不修改README。

## 最终只读源指纹

下列20文件含实现、相应新增回归/macroconsumer与真实guest fixture；按path排序、每行`sha256  path\n`后SHA256为 **`0223ae588388c6087c1d29fd4ca464b6754eadbf3c260355a9c0c02ff4e2ca1b`**。这是本轮末次const text补改后的只读receipt，不是将前一冻结运行的源码伪称成同一snapshot。若Root后续继续修改，应更新指纹。

| 文件 | SHA256 |
| --- | --- |
| blueprint_definition/src/function_library.rs | 88dfa3ba23995a331be270dc91ad99f317f6a7cd3c5e334a97f9110d4b87aeab |
| blueprint_definition/src/function_library/author_values.rs | 50ba36bf30d54c544180e1a7b3d328be8021eb1ffe32b60d1dd7ef1e3c9b3dde |
| blueprint_definition/src/function_library/validation.rs | 08df8d6f95ff52b966db9f97b33d3bafbcefb855f44b238ee9458735b5c60b53 |
| blueprint_function/src/static_author.rs | 0c65dd3d4b6cac788565aa2d211daeca7b446f530e6e36e58efe972079775b9c |
| blueprint_function/src/typed/invocation.rs | 46a58b2e457910c8181366338aa48e4f522c9bcd4db71ddc534a0b323c8d8c40 |
| blueprint_function/src/typed/raw.rs | 270c6a5c3315d2e07e7a0fbdb8a2de7d7cd5f40b6aad689f0d361928e8609a66 |
| blueprint_function/src/typed/mod.rs | 5f0ce587a3e07758b58b9a049ba5c05ea9b98b4bb76d5b9e9d8913b59453a48f |
| blueprint_function/src/native.rs | e421b9ab96d807209bf9b50b44bca71246f663404c24be82fa5c2e1c1e26ddd9 |
| blueprint_function/src/guest/mod.rs | abb95486726dbf899145ff8201cf53664aae141ba3e71e8c9735a3b66834a978 |
| blueprint_function/src/guest/raw.rs | 44cd47b7e55a9dd536c98bb9f941fe9518b3e6b60fddefeeab9d1770daec2123 |
| blueprint_function/src/error.rs | 5299c4719d8d700ca83ace00fa1d74ce46430f40dbd1f814134438103c8e4eed |
| blueprint_function/src/canonical.rs | b03b2a6184a39b8dbb311813367c9000472294d9f9c267079805fae5d8134a15 |
| blueprint_function_macros/src/args.rs | c7e4b4c44a16f49862d6e949e55280f93551a186b61cff9c860e10fb3d14ddce |
| blueprint_function_macros/src/typed_expand.rs | ae9d5515c324aaebf4af30318558fc3f7f8c812291b0d4d3453c00f807924498 |
| blueprint_function/tests/default_registration_bounds.rs | 195a7c74be811c10e0c43fceb9040686c6e579a89acaedf3d74c41d4e8c86636 |
| blueprint_function/tests/static_author_defaults.rs | 08a2414082c1cb3d5f26875a294e6a664e42b62169bc446765f24e8d993f496f |
| blueprint_function/tests/compound_defaults.rs | 54dba421a5e2421318e6af152f478dc90915b92da816af2e52b652d6fa4a01e7 |
| blueprint_function/tests/macro_compile.rs | ef296ad524176bb8a38a84703046bd957f847193e7e7b3e828a373be6f94d03b |
| examples/blueprint/typed_functions/src/lib.rs | 1a2412c5e665b3e79bc95be3446307a05bef24fe99354a2c5cf68436f5d98af8 |
| examples/blueprint/typed_functions/src/bin/vectors.rs | d36e05972f754f79c4e39ebb60b16071261313a4cd5a2bc57604ddfa9df71967 |

原中间报告的R1–R5均保留在上方关闭表中。原快照集合摘要9df9675841b45b637fe56b1393ac2a4347c618d4d19b62c256096ccace34e211仅用于追溯，不能作为当前未修证明。

Root最终补充：已用最终源码重新执行release构建与正式seal，输出与此前冻结模块逐字节同SHA de00507f92bc471fb43f21ff60a5aed5ca37d9848b5abfde2f819abded81f03c，见guest-source-final-recheck.log.txt。
