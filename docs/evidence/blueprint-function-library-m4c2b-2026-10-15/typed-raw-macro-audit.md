# M4C2B typed raw / 宏 / 静态 profile 封包审计与独立回归

2026-10-19 路径复核：文中标为“本机已缺失”的生成物已无法在原位置读取。历史运行结果由当时的记录描述；仓库内已复制的证据仍按原链接访问。

日期：2026-10-15。开始审计 HEAD `9ddcb7d9706bf5603e997d5770a2ec3906b6e7b3`，工作目录 `/Volumes/App/worktrees/09ff/Cell`，其上有 Root 的未提交 M4C2B 修改。本代理首先只读审计；经随后授权，仅新增 `blueprint_function_wasm/tests/typed_profile_package.rs` 并执行该文件。没有修改实现、其他源码或运行 GUI，没有提交。

当前结论：最初发现的静态 profile 隔离和 package 完整 types 对比缺口，已经由 Root 修复，并通过本代理独立 **5 passed / 0 failed / 0 ignored** 回归。raw 的重复/缺失/递归/深度 const 闭包检查已经加上；其完整“任意手写 static metadata”检查仍有下述边界，不能宣称所有动态校验都已有 const 等价门。实际 guest 执行与静态回归分开报告。

## 独立测试与拒绝来源

新增 [typed_profile_package.rs](../../../blueprint_function_wasm/tests/typed_profile_package.rs)。源码 SHA256：

```text
cd277884d9854516f854767ddca2ee90683d443e9bc40b84df20b13ea22411f3
```

执行命令：

```bash
CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
cargo test --locked --offline -p cell_blueprint_function_wasm \
  --no-default-features --test typed_profile_package
```

最终 typed-profile-package-diagnostic-final.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-profile-package-diagnostic-final.log`）（本机已缺失）：5 passed / 0 failed / 0 ignored；只验静态模块与包，不启用执行后端。owned-file rustfmt（skip_children=true）及 diff check 通过。首轮 typed-profile-package-first.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-profile-package-first.log`）（本机已缺失） 仅因 fixture 把 wasmparser 的 Range<u64>直接索引Rust slice编译失败，已改检查转换为usize；没有修改实现门禁。

| 场景 | 真实基线与断言 |
| --- | --- |
| scalar / buffer 禁止 types、Named、Color | [测试:233](../../../blueprint_function_wasm/tests/typed_profile_package.rs) 使用既有 common 的合法 scalar 模块和 support/buffer_faults 的合法八 imports/buffer exports模块，先确认 ValidatedModule通过，再只替换final JCS元数据。断言精确 ModuleErrorKind::Contract及相应 profile合同错误消息。不是因缺imports或错误exports假拒绝。 |
| typed 禁止 Bytes | [测试:272](../../../blueprint_function_wasm/tests/typed_profile_package.rs) 合法numeric nominal Typed模块作为基线；Bytes字段仍是合法一般LibrarySpec并重算正确entry digest；ValidatedModule明确拒绝profile Bytes，错误为Contract。 |
| 同 IDs 不同完整 type 合同 | [测试:290](../../../blueprint_function_wasm/tests/typed_profile_package.rs) 两模块各自ModuleSection与entry digest均合法，函数ID不同，library identity及TypeId完全相同；分别改Array cap、Number32→Number numeric、同FieldId的member name。pack聚合精确拒绝“module library headers differ”。 |
| nodes.types篡改与重建index | [测试:323](../../../blueprint_function_wasm/tests/typed_profile_package.rs) 先生成合法package，再修改nodes.types上述三种合同并重新生成所有index长度/SHA；ValidatedPackage仍在Contract门拒绝“module library metadata differs from nodes.json”。不是Integrity拒绝。 |
| 排序等价 | [测试:355](../../../blueprint_function_wasm/tests/typed_profile_package.rs) types、Record fields、Enum variants顺序分别反转；同函数完整type摘要和callable摘要一致，跨两模块pack通过；nodes也只改变排序并重建index，cold包校验通过。 |

合成模块的ABI函数体只用于静态合法性，不执行实际typed算法。上述5项不能代替真实SDK guest、Native/Web执行、权限、取消或GUI验收。Root全目标回归随后更新共用Bytes诊断；本代理仅把typed测试改为明确 `Bytes is unsupported by cell.typed.v1`，Contract分类与合法ABI基线保留，完整5项再次通过。旧 `typed-profile-package-final.log` 为诊断更新前的历史通过。

## 最初发现与当前修复

### 1. ModuleSection profile 与 Definition 的政策不同 — 已关闭

初读 `ModuleSection::validate` 只拒绝旧scalar Bytes，并检查通用Compute Task；合法Named/Color/Vector/types可以进入旧profile，Typed Bytes也没有在此门拒绝。ExactCallableRef则有严格profile规则，两个入口不一致。

Root现让 [section.rs:113](../../../blueprint_function_wasm/src/section.rs) 调唯一 [validate_wasm_library_profile](../../../blueprint_definition/src/function_library/validation.rs)，Exact引用也调用该同门；Callable的profile政策继续归Definition。上述旧profile/Typed Bytes独立负例均通过，保持scalar/buffer隔离，没有新增平行profile规则。

### 2. 包头未比较完整 types — 已关闭

初读 `same_library_header` 只比较schema/identity/name/description，pack聚合和ValidatedPackage都复用它；函数层的CallableSpec比较只携带Named TypeId，不能证明同ID的整个library.types相同。各module自己的entry digest仅对各自Section重算，不会自动把nodes的完整types绑到module。

Root在 [package.rs:366–372](../../../blueprint_function_wasm/src/package.rs) 加入Definition `library_type_tables_equivalent`，pack及包重读共享。独立回归确认不同容量、numeric、member合同拒绝，纯排序允许；既验证完整闭包，也没有将数组/成员顺序冒充合同差异。

### 3. raw const 闭包检查不足 — 关键结构检查已补，剩余范围见下一节

初读const仅有计数、容量、Task、字段numeric/default与1MiB限制；重复types、缺失Named依赖和递归直到动态decode才拒绝。现在 [raw.rs:106](../../../blueprint_function/src/typed/raw.rs) 的 `validate_closure` 在record之前核验稳定keys、type/member/function/error重复、完整Named lookup、所有type DFS cycle与高度≤32；[distinct_groups:202](../../../blueprint_function/src/typed/raw.rs) 又加跨inputs/parameters/outputs的全局key唯一性。动态decode继续调用唯一LibrarySpec完整验证，没有删动态门。

Root已在actual macro_compile源加入重复、缺失和递归guest const负例；本代理核读 typed-negative-compile-codec.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-negative-compile-codec.log`）（本机已缺失）：真实consumer compile wrapper 1 passed / 0 failed，typed_wire 3 passed / 0 failed。负例要求编译失败并匹配指定错误文字，故这些新增const negative已经有实际编译证据；本代理未重跑该suite。

## raw 新检查的剩余边界

1. **手写 StaticTypedLibrary metadata 并未完全等价于动态LibrarySpec门。** `validate_closure`核验keys与结构，但library id/version/namespace、类型/member/function的labels与各类文本上限仍直接由 [record:304](../../../blueprint_function/src/typed/raw.rs) 写入。比如手写StaticTypeDeclaration使用合法key但空name，const可以生成记录，decode的LibrarySpec才拒绝；手写静态header非法namespace/version同理。实际宏的显式library/function/derive属性已有parser检查，因此这是公共手写static候选路径的const覆盖差异，不是已验证的无效包接纳或Runtime越权。若阶段声称“任意错误metadata都双门拒绝”，仍需补const文本/header检查，或明确const只保证当前结构/数值/记录预算，完整语义由动态门核验。
2. **const预算顺序原观察已补源修。** 最新validate_closure已把有限functions、Record/Enum组长度、callable fields/errors组长度及累计成员/字段数前移到相关扫描之前。本代理只读确认，不再把原顺序当当前遗漏；未额外运行这些const容量负例或构造大输入耗时。
3. **同一记录不能替代实现体正确性证明。** const/raw/Section能约束描述、entry映射、ABI/profile和最终字节摘要，但不证明任意WASM算法符合业务描述。必须使用实际同模块直接Rust对照和完整guest输出向量；不会通过执行guest describe来补元数据。

## 宏、raw、封包、profile的一致路径

- [typed_expand.rs:222–226](../../../blueprint_function_macros/src/typed_expand.rs) 从显式`types`的同一 DECLARATION及显式functions的同一StaticTypedCallable生成StaticTypedLibrary、const raw长度和raw字节；WASM section为 `cell.blueprint.functions.raw.typed.v1`，magic为CELLBTF1。Native `blueprint_guest_record`借同一字节数组。
- 实际guest工厂 [:229–231](../../../blueprint_function_macros/src/typed_expand.rs) 从同一types.resolve及同一helpers列表生成GuestLibrary，entry_key按显式函数次序；raw decoder也按这个次序生成entry表。type/field/variant ID都使用Definition既有namespace/key helpers。
- guest导出仍是 `cell_abi_version/cell_alloc/cell_invoke`，但alloc/invoke调用typed入口。Typed和scalar共享无imports的ABI形状，profile身份由finalSection区分；buffer继续八个限定imports及独立buffer exports。profile.rs末尾仅buffer走其独立ABI，typed按无imports/core ABI路径验证，这与当前宏名字一致，没有凭名称推断profile。
- [seal_module:37](../../../blueprint_function_wasm/src/pack.rs) 只接受一份raw，混合scalar/buffer/typed raw或raw+final拒绝。typed raw先动态decode完整LibrarySpec，再生成每个entry的contract_digest；[final section:146–158](../../../blueprint_function_wasm/src/pack.rs) 使用完整LibrarySpec、正确typed profile与entries，写JCS后重新ValidatedModule校验。
- final metadata仅在 `cell.blueprint.functions.v1` 中；profile拒绝未封口或未知cell.* section。Module digest对最终完整WASM字节算SHA256，Package index再绑定所有文件长度/SHA；不是先签原模块再追加section。
- 旧scalar/buffer raw decoder继续拒绝CELLBTF1及typed tags；typed raw不编码Bytes或预派生foreign IDs。Root的 raw-conformance-first.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/raw-conformance-first.log`）（本机已缺失） 2 passed，其中测试完整LibrarySpec equality、唯一canonical types bytes、callable digest、entry id/key及两个旧decoder拒绝；本代理核读该日志，未重跑。

## 真实 guest 证据与当前报告标签

Root先前 typed-seal.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-seal.log`）（本机已缺失） 的真实guest seal因未设置memory maximum失败；该失败日志保留。后续 typed-seal-profile.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-seal-profile.log`）（本机已缺失） 已正式seal，functions=1，该轮历史候选模块SHA：

```text
sha256:be2caf36ea3249fa85e816273eeed0a7fc80a5db72e0206c22a3d69fe59d7881
```

本代理重算 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/cell_function_typed_fixture.wasm` 得到相同SHA；Root的 typed-native-probe.json（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-native-probe.json`）（本机已缺失） 六项均pass且每项module_digest相同，含嵌套canonical、负零、业务错误，以及完整参数/TypeId/窄整数负例；warm10亦pass。实际分派根据module.section.profile调用submit_typed，因此这是真实Native guest向量证据，和本代理五项静态回归分开。

**探针标签问题：**审计采样时上述JSON顶层仍写 `profile=cell.scalar.v1`、`configuration=scalar-probe-1`，由旧probe硬编码造成，不能将它作为正确typed profile标签。Root现已在probe源码加入plan.profile与实际section的比对并输出typed-task-1，但此报告采样时没有看到重跑后的刷新JSON，仍需Root提供更新报告。错误标签没有把真实submit_typed改为scalar执行；原six-vector/WASM摘要事实与标签修正必须分别描述。

本报告没有自行运行Native/Chrome guest probe，但已核读 Root typed-chrome-postmessage.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2b/root/typed-chrome-postmessage.log`）（本机已缺失）：明确 Running headless tests in Chrome，actual_typed_guest_vectors_in_browser_workers **1 passed / 0 failed / 0 ignored**。测试要求profile=cell.typed.v1、cases恰为6、每项pass且module digest等于编译时冻结值，并检查active/queued/typed staging归零；浏览器plan指定warm10，runner将performance结果并入report.pass。本轮Native6+warm10与Chrome6+warm10是实际执行证据，不能和局部编译混用。GUI/作品保存重开和完整guest故障矩阵不由此验收。**最终guest source正在重建；上述be2caf…d7881摘要仅属于已经执行的历史候选，不作为最新源码最终冻结摘要。新候选必须重新核验sealing、全值输出及双端同字节摘要。**

## 审计采样源 SHA256

```text
blueprint_function/src/typed/raw.rs
9038874f8bb84beffc1fe8b3bbce30f845c88d61d5cf2452dbab1098bc998aef
blueprint_function_macros/src/typed_expand.rs
57bd22f32908855d8c4968366ef602046284ca468283cbf1ce4d00f1998a8448
blueprint_function_wasm/src/pack.rs
3a210aa5a6dd0df77905390ea8735004af033f232a7aecf124b1eeead84820c3
blueprint_function_wasm/src/profile.rs
2aa2fc2943931dcbcce1bc699208c9a9950b8f75e23b838a36fe68c5f5a9c9d4
blueprint_function_wasm/src/section.rs
0cd06c9e15cbb09505357dd6cf13ac5f8e49c338d227518b46f5f69bbd5c399b
blueprint_function_wasm/src/package.rs
6ab38a547d7caf15b458c27154328d6fcef8b2090d8c6ee4bdcf7a2305674b06
blueprint_definition/src/function_library.rs
9c3e3086b055811eaa00db52b6c3fbfb27350ae7b3006e412f5ea284af7618b6
blueprint_definition/src/function_library/validation.rs
813cd7b522c20ac5a6d55f471966bb653c408ebb733bb5e904e39cfce7accc88
```

Root并行推进实现，上述为审计采样。新增测试文件是本代理唯一源码修改；最终整合仍应重新冻结完整candidate来源。初次审计缺口、Root修复、独立静态测试和Root实际guest向量在此分别记录。

诊断更新复验日志 SHA256：`d5f28e1035444f261ad6815a63e24c0ec07e220f570b75af9ba026f964daaab9`。
