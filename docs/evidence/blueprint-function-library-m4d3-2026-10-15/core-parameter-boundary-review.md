# M4D3 Core parameter/default 边界最终复核

日期：2026-10-15。HEAD：`c73a4772c6c777e0ae217678f3a4c91dea356596`，D3修改尚未提交。当前审计范围为blueprint library.rs/library_projection.rs/program.rs/invocation.rs，并交叉读取Runtime capture/manifest/value入口。本代理不改生产源码；按Root后续授权仅在独占新library_compound_tests.rs增加第11项深层压力回归。

## 当前判断

**当前源码未再发现可证实的实质预算或Source阻塞。** binding_spec_bytes复制份数与实际保存结构一致；parameter冻结前借用检查，后续公有API只给不可变引用；input+parameter共用投影预算，完整tuple通过前不物化候选。Runtime capture先核真实receiver source/layout、预检并取得copy credit，再投影，参数不会退回App另行未计费clone。

本轮发现并已由Root窄修两项：metadata TypeKey不应因同完整Source的不同Arc误拒，capture/take/output metadata门现取实际Program table canonical key后验证；实际Runtime Value的物理canonical门未放宽。Array候选/Runtime双方向投影现使用with_capacity(exactlen)+push，消除Result collect增长slack与len计划的不确定关系。二者均不再列为当前未修。

## binding费用份数与顺序

`library.rs:155`只借用实际CallableSpec；reference先按传入verified digest与LibrarySpec验证。Source检查匹配完整LibraryIdentity、真实publication和实际声明上下文；不能从Named UUID或参数值自身推导授权。

`binding_spec_bytes`（当前:739）计算：

| retained对象 | 正式副本数 | 当前收费 |
| --- | --- | --- |
| input/output的key/name/default | 2：完整spec与port map | `2*(4096+key+name+default_copy_cost)` |
| parameter的合同key/name/default | 1：完整spec | `4096+key+name+default_copy_cost` |
| effective parameter（override或default） | 1：parameters map | 构造器借用validate得到的`cost.bytes+2048`单独累加 |
| resolved input/output/parameter maps与小控制对象 | 独立控制结构 | 每field的4096/2048保守行allowance与固定4096控制额覆盖；部分有余量，不少算副本 |
| capabilities/errors/文本 | 各正式拥有的metadata | 有界合同验证后计行及完整正文 |

input/output default不因为合成Const另加为binding第三副本：合成Const属于Program graph自己的Value和prepared/runtime收费；不应在binding里漏掉第二份，也不应把别处持有的值假装存于binding。

构造器先检查所有effective parameter的完整结构、numeric、required/unknown keys及Source需求，累加retained并在1MiB门前拒绝；随后才clone ports、effective parameters、spec。override生效时原spec default仍保留，因此合同default与effective override两份分别计费是正确行为。`parameter_bytes`沿同一结构copy_cost加map allowance，不再只看UTF8正文；`retained_bytes`使用冻结估算，且PreparedProgram另限制全库binding累计4MiB。

## parameter冻结、投影与VM

- CompiledLibraryCall.parameters是私有拥有AuthorValue map；公有parameters()/spec()不可变，parameter_value_type保留actual library Source的类型地址。构造时按actualLibrary声明归一，手写candidate不能在冻结后替换声明或放宽numeric。scalar_parameter显式TryFrom，仅支持旧scalar子集；Named/Color/Vector不会字符串化进入legacy backend。
- `preflight_task_projection:401`以同一Budget先scan_inputs再scan_parameters。参数候选、root key/map rows、nested rows/string/node/depth、bounded ID临时费均参与；后置参数错误/aggregate预算失败不会先投影前面的输入。`project_task_arguments:680`先做完整预检再构造inputs和parameters；再调用input子预检不会放松前一整tuple检查，借用上下文不可变，期间没有可变resolver/callback。
- `project_input_default:709`先按actual input ValueType/实际table检查完整库内候选，再to_runtime。绑定/外来地址、wrong member/variant、None、窄整数与f32溢出拒绝；构造器和Runtime输入完整性没有因descriptor有default而静默补漏键。
- two-way Array materializer使用明确容量；String clone按len计划，Record map按2048行保守计，表中TypeKey的物理归一由正式受控Value构造器/receiver table完成。
- `program.rs:628`在Program.validate对所有required call预检参数类型，parameter-only也不能遗漏actual table。`invocation.rs:1799`在输入canonical materialization前做参数借用预检并retain参数费用，之后输入canonical预算继续使用剩余额度；Runtime DTO捕获阶段仍做独立input+parameter总费用，不拿前一层费用替代后一层真实copy。

## Runtime source/credit交叉复核

`typed_tasks.rs:69–95`遍历inputs和parameters的resolved types；对于metadata Typed key先从actual Program.types取full-Eq命中的canonical key，再由manifest校验source、完整layout/numeric。不同namespace/publication/package provenance/type digest不会因这次canonical lookup变成相同Source。metadata不要求物理Arc相同；实际Value仍由value_boundary.rs经validate_receiver_source保留物理canonical要求。

capture随后preflight_task_projection→reserve_bytes_copy(scope.owner,cost+capture control)→project_task_arguments。两个map随同一个不可拆copy reservation保存，permit准备时借原suspended scope/ticket核对并在clone binding前预约完整retained控制费；claim时重验活票据与参数metadata manifest，Owner stop/取消/过期proof不能新增claim。

type_source_boundary.rs扫描call.source及每个parameter ValueType，Program table每个declaration另外执行manifest exact layout/numeric检查；parameter-only Named不依赖inputs或outputs中恰好含名义值。授权依然来自Host对实际冻结catalog/full LibrarySpec的批准，不来自AuthorValue、Arc地址或本Core测试的verifieddigest参数。

输出成功仍重验receiver Source及最终Runtime接纳；失败回执不要求伪造有效output Source。原FIFO满保留同candidate、取消/清理回收与actual exit生命周期未由D3参数接口绕开；本报告不把SDK返回候选直接视为VM输出。

## 本轮回归与证据状态

原Core10/Runtime10日志仅为补改前历史。本轮最终Core11和Runtime新增two-Arc回归11的Native/实际Chrome证据如下，旧10不冒充最终counts。

新增第11项 `shared_deep_singleton_lists_pay_for_each_owned_candidate_and_fail_atomically`：16层单项List、128个共享Runtime Arc分支，投影形成2177个独立AuthorValue节点。它确认真实输入共享Arc，候选保留全部128份内容，独立遍历实际Vec/String capacity求和受preflight费用覆盖；低于实际候选payload额度，以及少1node的后置预算失败，两次API都要求0materializations。它测实际数据/所有权/费用，不镜像某条生产公式，也不只断言实现某行。

最终执行已完成：

- `core-compound-pressure-native-final.log`：Core11pass、0failed，包含新增深层压力用例。
- `core-compound-pressure-chrome-final.log`：实际headless Chrome11pass、0failed，日志有真实浏览器marker。
- `runtime-parameters-twoarc-native-final.log`、`runtime-parameters-twoarc-chrome-final.log`：本轮独立读取Runtime agent最终日志，各11pass；新增`equal_full_source_metadata_and_distinct_receiver_arc_capture_both_groups_and_resume`经真实suspended ticket、两组capture、claim及resume通过，并有foreign full Source拒绝对照。报告中的metadata Arc误拒问题已有实际回归闭环。
- 新Core文件rustfmt检查通过。编译仅有fixture未使用list字段的dead_code warning，不是生产代码警告或测试失败；本轮不为清警告改动已验收候选。

本代理Core验证命令均为指定专用环境：

```text
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp cargo test --locked --offline -p blueprint --lib library_compound_tests
```

Chrome同一过滤组增加`--target wasm32-unknown-unknown`，使用指定wasm-bindgen-test-runner、CHROMEDRIVER、WASM_BINDGEN_USE_CHROME=1、TIMEOUT=120；没有扩大额外套件。

本报告不声称Core能独立密码学验证调用方传入digest。fixture沿已有projection tests，以真实LibrarySpec/LibraryTypeSource/TypeTable测试Core完整身份和投影；Core没有SDK依赖，也没有假Definition或Runtime grant。Runtime agent的原suspended ticket/manifest测试以及App真正冻结包测试是另行证据。Core/Runtime/真实Native App算法通过也不等于GUI参数编辑、Inspector或保存冷重开完成。

## 最后源指纹

9文件集合（按path排序，每行`sha256  path\n`后SHA256）：`3ba651dd12e2416b2a157877f3ab91a7446c11d3e8f11d777ebd7b43e186cf9a`。包含两项窄修和第11项压力测试；Root若继续fmt/变更应刷新最后receipt。

| 文件 | SHA256 |
| --- | --- |
| blueprint/src/library.rs | 323ca92e723bee9dbee9ea6f1934240559d1805bab8cd8d29347d64e89690ede |
| blueprint/src/library_projection.rs | aba1e619b4aa7e38338cf879bf266d4426a74b46f658cd120f3a407b6c1c30bf |
| blueprint/src/program.rs | 50188961b419b4961087b8b827e50d08fd15b71f2321dfc2636b862e16ab8007 |
| blueprint/src/invocation.rs | 8e36be5742424c82bb15e56ce8e3f290ece6fdf50cb193aa248e47aeae35cd39 |
| blueprint/src/library_compound_tests.rs | 4acabe46da0288151b26152a33d9f2e549705876c58aab110dcbbd5f13b08cfa |
| runtime/src/typed_tasks.rs | ee2898007713aaada653921d0b8ad3c0609aec47d1b3eb1f9881cb17d711b797 |
| runtime/src/type_source_boundary.rs | 2079d54d73db6ce0e6e91fd8c3d67228df45d537408193e674522fd3cb0ae8a0 |
| runtime/src/library_types.rs | 41753fb5a8823a940710def64bbf37639b11965f76909933bf40649037580ea0 |
| runtime/src/value_boundary.rs | 9d85d0921ee72a10ccdacf6fdb3d878132c0ddd50e6cc93328d0de7530dec0f9 |
