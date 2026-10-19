# M4C2C Core library projection 独立验证

2026-10-19 路径复核：文中标为“本机已缺失”的生成物已无法在原位置读取。历史运行结果由当时的记录描述；仓库内已复制的证据仍按原链接访问。

日期：2026-10-15。基线 `eec8446750eba9f7e92f9adf925d651a28d0b4fc`（M4C2B 已提交），当前 C2C 未提交。本代理只新增 [blueprint/src/library_projection_tests.rs](../../../blueprint/src/library_projection_tests.rs)，不修改实现、module接线、SDK、Runtime或App。Root完成ProjectionFailure Budget分类、2MiB constructor scratch成本及module接线后才开始执行。

**当前同源结果：Native 8 passed / 0 failed / 0 ignored；实际 Chrome/WBT同体8 passed / 0 failed / 0 ignored。** 没有在这些实际路径上发现Core实现缺陷。首轮编译只因新测试缺LibraryPackageSource导入失败，修正测试后通过；没有为通过测试修改实现或弱化来源、预算、完整tuple断言。

## 真实fixture与权限边界

fixture构造唯一完整 `LibrarySpec.types`：Record含u8范围整数、Number32、String、Text、Name、Color、Vector、Enum引用与完整i64；List含Record，Enum含两稳定VariantId。实际LibrarySpec通过Definition校验，完整LibraryTypeSource提供identity、合同version/digest、精确Builtin publication/targets；使用正式 `compile_library_type_table` 和 `CompiledLibraryCall::new_typed`，输入/输出PortId来自真实binding，而不是手写替代映射。

另构造真实typed WASM ExactCallableRef与匹配package digest/publication和Project/Asset/Revision provenance，仍经new_typed及compile_library_type_table；其对照foreign源仅改变project、asset或revision一项，表/声明/TypeId同形，但不得进入实际binding。

Core不依赖SDK，此测试沿Core既有fixture约定，把verified callable/type摘要作为外部冻结输入常量；**不宣称本测试重算或验证SDK密码学摘要**。new_typed绑定、完整Source比较及候选projection是本门目标。DTO的NamedType ID进入output只携带实际binding的来源，Runtime须另验Run manifest、Owner、原ticket和预算credits；纯projection不签发Runtime权限。

## API覆盖与证据

| 回归 | 实际断言 |
| --- | --- |
| [完整回转:383](../../../blueprint/src/library_projection_tests.rs) | preflight_input/output为只读，不进入builder；project_inputs→source-less AuthorValue→project_outputs的Record/List/Enum完整tuple回转。UTF String/Text/Name、FieldId/VariantId、实际LibraryTypeSource保持；Color/Vector负零与f32位规则明确检查。完整i64 MAX和List内MIN保持。 |
| [同形foreign来源:476](../../../blueprint/src/library_projection_tests.rs) | publication release、type合同摘要、namespace、library id/version、targets、WASM publication/provenance分别不同的合法Source；foreign Value由其自己的合法table/constructor生成。实际binding不接受同形foreign值或foreign table，不借原SourceKey伪造形状。 |
| [IDs与形状:542](../../../blueprint/src/library_projection_tests.rs) | wrong TypeId、同长度替换FieldId、wrong VariantId、ImportedLibraryType外层上下文和Array超声明容量全部Output拒绝；原candidate保持，不构造任何前缀。 |
| [禁用数据与非有限值:594](../../../blueprint/src/library_projection_tests.rs) | None、实际BytesIssuer签发的BytesLease、真实Owner Handle输入拒绝，Bytes issuer stats保持；Author Binding/None拒绝。Infinity、f32舍入溢出和NaN拒绝；NaN用位/性质检查原candidate保持，避免错误PartialEq判断。 |
| [迟项与缺项:647](../../../blueprint/src/library_projection_tests.rs) | 按binding真实PortId排序挑最后输入，或最后实际输出key，制造迟项非法/缺失。preflight与project都Err，完整输入/candidate不变，Root测试instrumentation materializations始终0。 |
| [收紧预算:667](../../../blueprint/src/library_projection_tests.rs) | bytes、nodes分别比实际整tuple preflight cost少1；depth/string_bytes收紧。两方向preflight与project统一Budget拒绝，builder进入为0。输出Named constructor的temporary_bytes单独为2MiB；输入temporary为0，未将scratch当retained/copy字节。 |
| [WASM provenance:757](../../../blueprint/src/library_projection_tests.rs) | 实际WASM typed binding正例通过，same package digest但Project/Asset/Revision分别变化的源与表拒绝，不把包摘要当完整来源。 |
| [数值candidate:844](../../../blueprint/src/library_projection_tests.rs) | 外部candidate原始0.1和-0经输出projection变为f32→f64正确bits及正零；i64 MIN/MAX完整保持。nested Number32/Color/Vector同样检查；u8=256、gain=2.1、Color/Vector∞在任何构造前拒绝。 |

失败分类明确：非法schema/value/source按Input或Output；tightened资源预算按Budget。`materializations`仅是Root提供的to_candidate/to_runtime入口计数，**不是精确allocator统计、进程RSS或Runtime credit账**；测试证明整tuple preflight失败时没有进入任何builder，没有部分返回。成功builder计数>0，避免因测试未走真实路径而假通过。

## 执行与当前来源

Native命令（显式统一环境、locked/offline）：

```bash
CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
cargo test --locked --offline -p blueprint --lib library_projection
```

日志：core-projection-native-frozen.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2c/core-projection-native-frozen.log`）（本机已缺失），8 passed / 0 failed / 0 ignored / 183 filtered。`core-projection-first.log`保留新测试缺import的原始编译错误；`second.log`是较早6项通过；`final.log`是新增到8项后的第一轮通过。Root随后格式化实现导致采样SHA改变，因此必要地再跑一次当前来源Native窄门，并非无故重复扩大套件。

同体真实Chrome命令增加：

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
WASM_BINDGEN_USE_CHROME=1
WASM_BINDGEN_TEST_TIMEOUT=120
```

仍使用上述三个Cargo目录环境及 `--locked --offline`，命令为 `cargo test -p blueprint --target wasm32-unknown-unknown --lib library_projection`。日志 core-projection-chrome.log（原路径 `/Volumes/App/codex/cell/blueprint-function-library/m4c2c/core-projection-chrome.log`）（本机已缺失） 明确 `Running headless tests in Chrome`，8 passed / 0 failed / 0 ignored / 43 filtered。新增文件的test/WBT标注复用同一个函数体，不用另一个浏览器简化fixture代替。

owned-file rustfmt（skip_children=true）与diff check通过。当前源SHA256：

```text
blueprint/src/library_projection_tests.rs
8b638614cf45e6bc3a54aa1ff5dfd8c86333ccf520b0e1c27e27ab79934e6453
blueprint/src/library_projection.rs
556006ac12b63888dd0c823853f9019d7c0c3245b983a061844469fd48813144
```

实现由Root所有；本代理仅核读采样SHA。C2C runtime/SDK桥接仍在开发，不能把这8项Core API回归或WBT运行写成完整C2C已经交付。这里没有真正算法guest调用、suspended ticket桥接、Run权限/credit预留释放、UI Command、作品保存重开或GUI验收。
