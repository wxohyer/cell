# M4C2 derive / typed 宏复核 — 原两项问题已关闭

复核日期：2026-10-15。基线 `82237e1e03a5d4c0c5d0bb0168d4651be3129b9d` + 当前未提交 M4C2。仅复核源码与 Root 已执行的日志，未修改源码、未运行 Cargo、未操作 GUI。**本次宏/静态描述复核范围内没有发现新的阻塞遗漏；原两项 P2 均已关闭。** 下方保留首次采样审计及其旧 SHA，属于历史发现，不作为当前未修复项。

## 当前修复与证据

| 原发现 | 当前源码复核 | 实际证据 | 当前结论 |
| --- | --- | --- | --- |
| StaticTypedField.checked 丢规范 default | [typed/mod.rs:732](../../../blueprint_function/src/typed/mod.rs) 改为 mut self；共用 StaticField.checked 返回 checked，[:749](../../../blueprint_function/src/typed/mod.rs) 保存 `self.default = checked.default`；[:811](../../../blueprint_function/src/typed/mod.rs) Native port 读取该值。没有另写一套 f32/default 规则。 | [typed-canonical-defaults-first.log](root-typed-canonical-defaults-first.log.txt)：typed_macro 2 passed / 0 failed；包括实际 Gain=f32 alias 的 0.1/负零默认位模式与默认调用。 | 已关闭。当前测试直接断言 Native descriptor 的规范 bits 与默认调用；同一 static default 到 Native 的传播同时由源码确认。 |
| Prelude 构造器与 bare assert 卫生 | data derive 的 Option/Result 构造器全限定；[typed_expand.rs:35](../../../blueprint_function_macros/src/typed_expand.rs)、[:79](../../../blueprint_function_macros/src/typed_expand.rs)、[:110](../../../blueprint_function_macros/src/typed_expand.rs)、[:193](../../../blueprint_function_macros/src/typed_expand.rs) 同样全限定；[:191](../../../blueprint_function_macros/src/typed_expand.rs) 和[:227](../../../blueprint_function_macros/src/typed_expand.rs) 生成 `::core::assert!`。 | [typed-real-compile-first.log](root-typed-real-compile-first.log.txt)：真实 macro_compile consumer wrapper 1 passed / 0 failed。[:252–275](../../../blueprint_function/tests/macro_compile.rs) 的 renamed SDK + shadow Some/None/Ok/Err + shadow assert + 原函数 `__cell_inputs` 正例通过；[:278](../../../blueprint_function/tests/macro_compile.rs) 的 shadow-assert 错 return slot 负例仍编译失败，并匹配原明确错误消息。 | 已关闭。不会把调用模块同名 assert 当作当前门禁。 |

动态输入变量采用函数名派生的 [__cell_typed_inputs_<function>:96](../../../blueprint_function_macros/src/typed_expand.rs)，invoker 引用同一生成标识符，真实 `fn __cell_inputs` consumer 已验证；没有把此原函数名误当成固定输入变量。实际 negative harness [macro_compile.rs:495–502](../../../blueprint_function/tests/macro_compile.rs) 要求 compiler exit 失败且 stderr 包含指定错误，不能以任何失败代替预期合同拒绝。

## 当前阶段边界

确认的是 Native 基础 derive/typed 标签/显式库宏及上述原问题的修复；没有新发现需要扩大迁移或删除生产 guard。完整 closure、实际 trait/numeric、候选元数据及输入/输出验证、复用唯一稳定 ID helper 的结论保持；完整 SDK 分配预算审计、全包/wasm 门禁和 GUI 各由对应 owner 报告，不能从本次宏复核推断完成。

[typed_expand.rs:196–201](../../../blueprint_function_macros/src/typed_expand.rs) 仍在 `guest: true` 明确拒绝 `typed guest raw/ABI export is not implemented yet`。本轮没有 typed guest raw、Wire、ABI/profile 或真实 guest 执行验收；compound 参数/default 仍保留阶段拒绝。

主代理日志表明上述实际 Native tests 已通过，本审计只核读，未重新执行。同源原完整验证状态与此两项局部门应分开报告。

## 当前复核 SHA256

```text
blueprint_function_macros/src/data.rs
b0923d11381a63b837b7ff6962bfd38eb1d7ac37030aaed302cbd582c87d90ad
blueprint_function_macros/src/typed_expand.rs
9f97ac887bfce8703521d9f159f16f597ca365da4d20c6d004c4d934fafc20d3
blueprint_function_macros/src/args.rs
6ea503d1ceb1e906fe6c4543251aa09a2a10e0ab760f3776e594c7564d455435
blueprint_function_macros/src/expand.rs
2d56ed439623076896f7ff904eb72d8b2e7ad0de64d778954c27ea8dd8f1829c
blueprint_function_macros/src/lib.rs
13bb2ae2d1a2c95e427f98965ba2fc9d85744dd12e9af273736ba9d7c7e41256
blueprint_function/src/typed/mod.rs
0ca2f928fdcaf92e97a2d8af2cf68c6b39ce5fa84718878af49e38515bb983c9
blueprint_function/tests/typed_macro.rs
4ecfa93cdac912c99fd5ab2403032e7756eade160690e28292e74afb50c4c962
blueprint_function/tests/macro_compile.rs
650d949e391b622fe0201e58d35449176a38343a94f34730b8ff6e6dd70fc407
```

日志 SHA256：

```text
typed-canonical-defaults-first.log
8ff37d71a2867910670d3d9c41eca56d4db28403200f25aa304cd6f700302b9b
typed-real-compile-first.log
7a7c74cc43e7cbfa67be430f6efcbc787b35066161d220ac45f57893812fc537
```

<details>
<summary>首次采样历史审计 — 原发现与旧源码 SHA（已被上面的修复复核替代）</summary>

# M4C2 derive / typed 函数标签 / 显式类型库宏只读审计

审计日期：2026-10-15。基线 `82237e1e03a5d4c0c5d0bb0168d4651be3129b9d` + 当前未提交 M4C2；目录 `/Volumes/App/worktrees/09ff/Cell`。范围为 `blueprint_function_macros/src/{data.rs,typed_expand.rs,args.rs,expand.rs,lib.rs}`，并只读 SDK `typed/{mod.rs,invocation.rs}`、相关 Native/static/Definition 校验。没有源码修改、Cargo、GUI 或提交；只生成此报告。主代理正在运行的实际 typed macro 测试不是本报告新增的验证证据。

结论：发现两项源码可证实问题，均应修正后再冻结本阶段：typed 静态检查丢弃规范默认值；新展开的 caller-scope 构造器/宏名字未全限定，其中 `assert!` 可被合法同模块宏覆盖，使编译期输出 slot 检查失效。稳定 ID、实际 Rust trait、显式 types 完整闭包及候选输入/输出验证方向正确；未把合法手写候选 trait 当作 Runtime 权限。typed guest 仍明确拒绝未实现，不能记为已完成 ABI/profile。

## 发现 1 — [P2] typed checked 丢弃 f32 / 负零规范默认值

采样代码 [typed/mod.rs:296](../../../blueprint_function/src/typed/mod.rs)：

```rust
StaticField { /* real type/default/constraints */ }.checked();
// ...
self
```

`StaticTypedField::checked` 调用了共用 `StaticField::checked`，但返回原始 `self`。共用检查器 [guest/raw.rs:152–192](../../../blueprint_function/src/guest/raw.rs) 对 Number32 默认值先舍入为 f32 再转 f64，对 Number/Number32 的负零归一为正零，并将该值写回返回对象 `self.default`。typed 调用丢弃这一结果。

新标签字段来自 [typed_expand.rs:16–17](../../../blueprint_function_macros/src/typed_expand.rs)，静态 descriptor 持有的是上述原 `StaticTypedField`。随后 [StaticTypedField::port:304–310](../../../blueprint_function/src/typed/mod.rs) 直接把 `self.default` 转为 `ScalarValue`；[StaticTypedCallable::spec:317](../../../blueprint_function/src/typed/mod.rs) 与 [NativeLibrary::new_profile:245–269](../../../blueprint_function/src/native.rs) 将此值存入 Native `CallableSpec`。Definition [validate_field:447](../../../blueprint_definition/src/function_library/validation.rs) 只是对借来的 default 调 `validate_value`，不把它返回的规范值写回作者描述。

因此实际 f32 标签 `default=0.1`（输入或参数）会通过 const 校验，但 static 与 Native descriptor 留下 f64 的原始 0.1 bits；`default=-0.0` 同理保留负零 bits。它们不满足“const 规范结果与 Native 描述共用同一静态字段”的意图。当前 [typed_macro.rs](../../../blueprint_function/tests/typed_macro.rs) 仅用精确可表示的 `default=1.0`，不能覆盖此问题。

影响边界：typed 执行 [invocation.rs:89–95](../../../blueprint_function/src/typed/invocation.rs) 在缺省展开后仍重新规范化实际输入，primitive f32 trait 也做真实转换。因此源码证明的是静态/Native 描述不规范，并不证明业务函数收到未舍入数值或最终输出错误。`port` 已显式重算整数固有范围交集，该交集不属于此次丢弃默认值问题。

建议窄修：保存共用检查器返回的 checked/default，令 StaticTypedField 与 Native spec 都消费它；避免再建一套 f32/default 规则。验证真实别名 `type Gain=f32` 的 0.1、-0.0 与舍入后触界默认值：比对 static descriptor、Native input/parameter default 的 bits 和默认调用所得值；非法/溢出默认值继续 const 拒绝。没有在本报告运行该修复或编译回归。

## 发现 2 — [P2] caller 名称遮蔽会破坏新展开卫生及 const 门禁

新展开存在裸 `Some/None/Ok/Err`：例如 [data.rs:48](../../../blueprint_function_macros/src/data.rs)、[:68](../../../blueprint_function_macros/src/data.rs)、[:81](../../../blueprint_function_macros/src/data.rs)、[:91–93](../../../blueprint_function_macros/src/data.rs)，以及 [typed_expand.rs:16](../../../blueprint_function_macros/src/typed_expand.rs)、[:21](../../../blueprint_function_macros/src/typed_expand.rs)、[:34](../../../blueprint_function_macros/src/typed_expand.rs)。例如调用模块可以合法定义 `fn Ok<T>(value:T)->T {value}`，使 derive `from_data` 中的 `Ok(Self{...})` 返回 Self而非NodeResult，正常合法的用户类型因此产生展开后类型错误。

更具体的编译检查问题：输出数量 [typed_expand.rs:32](../../../blueprint_function_macros/src/typed_expand.rs) 和非空库 [:41](../../../blueprint_function_macros/src/typed_expand.rs) 均生成裸 `assert!`。调用模块可以定义：

```rust
macro_rules! assert { ($($tokens:tt)*) => { () }; }
// 一个 typed 函数实际返回 (f64, f64)，标签仅声明一个 output。
```

这会遮蔽生成的输出 slot const assertion。一个 output只索引真实 `TYPES[0]`，其它字段描述仍合法；于是原本应编译期拒绝的两返回值/一输出 descriptor 可以绕过这个 const 门。最终 `OwnedOutputs::from_return` [invocation.rs:21–24](../../../blueprint_function/src/typed/invocation.rs) 仍拒绝 keys/values 数量不一致，不能据此宣称输出候选会被接纳或获得 VM 权限，但编译期检查不再可信。

建议全限定生成代码里的 Option/Result 构造器及 `::core::assert!`（或 `::std::assert!`）。这是 caller namespace 的问题，SDK crate 内自身 checked 的断言不会被调用模块同名宏覆盖。建议在独立真实编译矩阵加入模块级 Ok/Err/Some/None 和 shadow-assert：合法类型必须通过；错 output slot在shadow-assert存在时仍必须编译失败。当前为源码推导，未运行 Cargo 或把示例写入仓库。

## 逐项来源核验与非问题边界

| 关注项 | 采样源码结论 | 当前验证/限制 |
| --- | --- | --- |
| 稳定 type/field/variant key | data root与member要求显式key，复用args::key `[a-z][a-z0-9_-]{0,63}`；同类型内field/tag重复拒绝。resolve、Context查询均调用Definition唯一derive_type_id / derive_type_field_id / derive_type_variant_id。 | ID由namespace与显式key派生，不依赖Rust名称或列表位置。完整types中重复ID由唯一LibrarySpec校验拒绝。 |
| 别名的实际 numeric | derive和typed标签取 `<actual Type as BlueprintData>::DATA_TYPE/INTEGER_BOUNDS`；SDK primitive_data从sealed BlueprintScalar继承实际TYPE与固有范围；output tuple从真实BlueprintDataOutputs取TYPES。 | 类型别名不会靠拼写冒充f64/i64；u8/i32与f32描述方向正确。默认值问题单列发现1。 |
| 泛型/where/非法 Shape | data.rs:52拒绝泛型和where；Record只Named fields；List必须一个Vec<T> newtype字段、显式1..4096容量；tag_enum只1..256无payload/无discriminant变体；union/形状不符拒绝。 | 这些是直接parser拒绝。成员的实际支持集合继续由Rust trait解析。 |
| 多字段List、匿名Vec与宽整数 | List字段数 !=1明确拒绝。没有BlueprintData的Vec或u64/i128/usize blanket实现；函数顶层不能直接以这些类型进入typed adapter。 | 普通别名仍解析到实际trait。alias-of-Vec用于List根field拼写不是Vec时会被显式List语法拒绝；不会静默发布匿名列表。 |
| 递归 | metadata引用只是稳定Named key；显式types随后进入LibrarySpec统一完整TypeTable校验，该校验拒绝recursive/missing closure。 | List(Vec<Self>)可能到工厂阶段才被完整closure拒绝，不把“derive展开成功”等同于库已发布。 |
| 手写BlueprintData / Outputs | SDK traits是公开、unsealed的候选元数据和转换协议，允许local user types手工实现；不会自动授予Runtime TypeSource。 | `new_typed`验证整库描述；PreparedInputs核验实际字段类型+候选声明；execute先规范完整输入，再核验完整输出key/类型/预算。自定义转换的Rust业务语义本身不是密封白名单证明，不能宣称所有handwritten trait都编译拒绝。 |
| types显式闭包 | args.rs要求显式cell.typed.v1与types列表（可[]）；types只能在此profile出现。library逐一取DECLARATION并resolve；primitive的None拒绝；NativeLibrary执行唯一LibrarySpec完整闭包与类型引用校验。 | 无自动发现/隐式补齐；missing、duplicate、recursive、未列出的Named字段在工厂返回错误，不产生有效库。这里并非所有closure问题都是const诊断。 |
| cfg / cfg_attr | typed function每个新const/invoker/helper沿用signature::conditional_attributes，过滤只控制存在的cfg与嵌套cfg_attr；库引用已删除函数会编译报错。 | source方向一致；derive的条件字段/条件变体与renamed SDK的新路径仍需真实编译矩阵，本只读审计没有声称已运行。 |
| SDK依赖更名 | derive和typed/function/library全用expand::sdk_path，proc-macro-crate识别Itself/renamed依赖；SDK根已有extern crate self as cell_blueprint_function。 | 复用既有正式路径，不另建hardcoded SDK名。没有独立Cargo复验本批typed项。 |
| raw identifiers | function的format_ident!用IdentFragment格式化Ident；quote当前源码明确strip `r#`。库helper path也trim_start_matches("r#")。derive Rust字段/variant引用仍quote原Ident。 | 不把r#关键字helper拼接报成问题；与裸Result/Option构造器卫生问题不同。 |
| Const检查/Native static描述 | actual Rust类型、字段约束、输出长度由typed static descriptor共用；Native helper仅调用descriptor.spec。 | 字段类型/默认/约束及错误输出slot const检查方向正确，但发现1丢默认规范值，发现2 caller assert可遮蔽。 |
| compound参数/默认 | StaticTypedField.checked明确拒绝Named/Color/Vector parameter和compound default/constraints；typed_spec再次拒绝compound参数与Bytes。 | M4D边界没有被typed标签默默开放。 |
| typed guest | typed_expand.rs:38在guest:true明确报“typed guest raw/ABI export is not implemented yet”。 | 无CELL typed raw、Wire、实际guest/profile执行结论，不能由Native宏成功冒称完成。 |

同一稳定派生helper位于 [function_library.rs:479](../../../blueprint_definition/src/function_library.rs)，类型完整闭包校验由 [validation.rs:510](../../../blueprint_definition/src/function_library/validation.rs) 及 [controlled_types.rs:168](../../../blueprint_definition/src/controlled_types.rs) 拥有；不需要宏新建平行资源来源或动态注册表。

## 建议当前阶段的实际验证矩阵

1. 真实positive：renamed SDK、Rust原函数raw identifier、f32/narrow integer aliases、嵌套Record/List/tag_enum、tuple和NodeResult、显式额外unused declaration、cfg/cfg_attr函数及条件field/variant。
2. 真实negative：无key/duplicate key、泛型/where、tuple Record/Named List/多字段List、enum payload/discriminant、匿名Vec、u64/i128/usize、缺失或重复types、递归完整closure、mixed scalar/buffer/typed、compound parameter/default、错误output count、typed guest:true。
3. const/Native共源回归：0.1/-0.0 f32默认和舍入触界；original Rust direct调用与typed adapter结果分开比对。shadow-prelude构造器positive与shadow-assert错slot negative。
4. handwritten candidate：允许受控候选转换进入现有声明，但错误Named source/key、声明不同、missing/extra输出、NaN/overflow/budget必须沿正式边界拒绝；不要把用户手写trait变成Runtime authority或删除实际输入/输出校验。

本报告没有编译这些cases。最终门禁应以Root实际macro编译日志和同源hash为准；已有简单typed_derive/typed_macro源用例不能覆盖上面所有negative/cfg/hygiene边界。

## 审计采样 SHA256

```text
blueprint_function_macros/src/data.rs
42ee9b688a6cfaea292903439df949239a1dc082dc43c0ce02c950992b49bcd6
blueprint_function_macros/src/typed_expand.rs
8a3a584858ff113bd6a3f77331e9fbb83625fb310c6668653a2f5ea3774d7bf0
blueprint_function_macros/src/args.rs
67237d412153bd27676f4c1f578d1b387ce9325a61634a08a492d55200c3ff99
blueprint_function_macros/src/expand.rs
7707954e056d7b2dbae69efcbe36ee37d54cf02b5a809330b01a4ad3627e7730
blueprint_function_macros/src/lib.rs
54569b8fd2b6bb7b8262d71722f186e64408c89bf892cdd5f228cd77f4fc3ccb
blueprint_function/src/typed/mod.rs
fdab08a53bb6c0805d64ef669fd73ad5ab7b0b4b93fc0f58861e763106d2dd42
blueprint_function/src/typed/invocation.rs
e5012e4b2ecce7a086f2daa25fc3f7234ebf3e4242e5344df4cfb3719b69d242
```

这些是审计采样，Root并行修复后应重新冻结，并区分原发现、修复源码与实际复验，不能据本报告声称补丁已经验证。

</details>
