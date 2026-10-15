# M4D4C 复合库 Query panic 独立回归草稿

2026-10-15。开始编写时 HEAD：`6a176cdc10e558e04b018aacc23a8a84ebd76c47`。本轮只新增 `editor/blueprint/tests/compound_query_projection.rs`，不改 public_interface.rs 或其它实现、不提交。获得 Root 明确 Cargo窗口后，完成 Native2、实际Chrome2及 Editor lib68；Root 拥有生产 escape/decoder 修复与应用重建。

## 实际故障

本机原日志 `native-runtime.log` 第3–4行记录 Native GUI Query 后台线程在 `editor/blueprint/src/public_interface.rs:225:17` panic：`InvalidSegment`，输入名为 `behavior.bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95`。第7–8行记录主线程随后因 Project session mutex poison 退出。这是作者数据 JSON map 的合法 typed FieldId key 被直接拼为 SemanticName 的 Query 投影故障，作者 JSON 本身合法。

本测试不捕获/吞掉 panic；直接真实 Adapter query，让任何相同 panic 成为测试失败。生产改法由 Root 实施，只调整语义 Query/DTO key 投影，不迁移作者编码、字段身份或 Query 预算。

## 新测试和 fixture

文件 SHA256：`1840b267925ecfd963a332adeab1ca4b840c5fb80ea8e9f4aa449173f512cb2c`。

1. `full_adapter_query_and_public_signature_keep_compound_field_maps_without_author_writes`：从正式 Adapter 创建有效 Inline Program，再用真正 `function_library::create_call` 及 actual LibrarySpec/SDK contract digest 创建库节点。实际类型为 Record、List<Record>、tag Enum，合同输入默认及参数默认都含 FieldId-keyed Struct；参数覆盖通过正式 `apply_override` 校验实际 owning import。值包含 Unicode、i64::MIN/MAX、超过JS安全整数的精确 i64、f32 合同叶值。另有真实 Property/variable 导出，类型来自实际库导入。
2. `equal_typed_member_ids_from_two_actual_owners_never_merge_in_query_dtos`：两个真实独立 Project/Asset/Definition，使用相同库 namespace 和 Type/Field/Variant IDs，分别 create_call 获得独立实际 LibraryImportId。完整查询后，将两个真实 public signatures 放入 SemanticValue DTO JSON 往返，逐项核实际 Project、端点资产、声明 owner、库 import 与完整默认 FieldId map，不能因相同 typed IDs 合并或互换。

本阶段 Blueprint 实际 semantic references 是 DocumentPath，测试用正式 node/graph/member refs 核完整作者地址，不为覆盖矩阵伪造 Element 身份。第二项使用相同类型成员map、不同真实origin验证来源分离。

## 核验断言

- 真正调用 `BlueprintProjectAdapter::query_snapshot_with_project`，构建全部 descendant nodes 和 metadata；并非只查询一个不会触发元数据的字段。
- Query 包含真实图、库节点的每个实际 Pin、变量及 public export；`behavior.library_types` 和 `behavior.public_signature` 必须完整、readonly且未被 Null 省略，继续服从原16 KiB metadata预算。
- 节点 `blueprint.value` 原样解析为 NodeProperty，实际 parameter FieldId、LibraryImportId及整个 AuthorValue override精确一致。
- 从 Query 得到的 `behavior.public_signature` 通过公开 `parse_signature_value` 回转，与实际 Definition 的 `public_interface_signature_with_source` 全值一致。`required_library_types` 内完整 LibrarySpec、嵌套默认值和真实 `reference_owner` 不丢失。
- 公开 `signature_value`/`parse_signature_value` 再往返保持完整值；整份 SemanticSnapshot JSON DTO往返保持相同快照；重复查询稳定。
- Query前后原bytes不变，`encode_program`/`decode_program`全值和精确字节保持。查询不制造author Command或改作品。

没有写 escape 算法的测试镜像 decoder。任意 JSON key、保留prefix、非canonical escape及duplicate decoded-key负例需由 Root 在 private helper module补充，本公开回归只使用实际作者数据与公开API。

## 实际验证结果

| 门 | 结果 | 原始日志 |
| --- | --- | --- |
| 新公开 Query Native | 2通过/0失败/0ignored/0filtered，0.04s；编译5.54s | `query-native-first.log` |
| 新公开 Query actual Chrome | 2通过/0失败/0ignored/0filtered，0.13s；编译8.11s | `query-chrome-first.log` |
| Editor Native lib | 68通过/0失败/0ignored/0filtered，0.71s；编译2.51s | `editor-lib-query-final.log` |

Native/WBT执行同一冻结测试源码，首轮均通过，无fixture修改或失败后放宽。Chrome日志明确包含 `Running headless tests in Chrome`、`running 2 tests`和最终2/2；wasm配置为run_in_browser，使用 `--include-ignored`，不能以编译替代执行。Editor只跑授权的小型lib，未扩为42个all-targets测试二进制，也不把Root另行privatehelper Chrome2再加到当前2项里。

owned文件rustfmt及 `git diff --check` 通过。Cargo窗口已全部释放，交回Root进行Native bundle --update与Web增量重建。原Native GUI panic日志应保留为历史，重建后实际Query须以新日志核验。

## 同源哈希

| 源文件 | SHA256 |
| --- | --- |
| 新测试 `editor/blueprint/tests/compound_query_projection.rs` | `1840b267925ecfd963a332adeab1ca4b840c5fb80ea8e9f4aa449173f512cb2c` |
| Root生产 `editor/blueprint/src/public_interface.rs` | `035de774af32a89ef624db87fe254c4fb30128aac8be71af956a87f25ebba37e` |

以下为命令完成后读取的原始日志SHA256；使用共享授权target，不声明整个workspace干净或阶段commit已冻结：


- `query-native-first.log`：`bd74bb2e3b0b73c85dcc970819aa0fa751d670cd65ccf0859f64470aabf1d3f9`。
- `query-chrome-first.log`：`c146f8a60cc3a87c87b485294a4b2443879f89169292bcbd13823efa13dfec3b`。
- `editor-lib-query-final.log`：`707169f215c4c356b14833b0b6d75d69192d3b4b562892cc380bf525bfd2273f`。

## 已执行配方

```bash
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp cargo test --locked --offline -p blueprint_editor --test compound_query_projection

env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver WASM_BINDGEN_USE_CHROME=1 WASM_BINDGEN_TEST_TIMEOUT=120 cargo test --locked --offline -p blueprint_editor --test compound_query_projection --target wasm32-unknown-unknown -- --include-ignored
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp cargo test --locked --offline -p blueprint_editor --lib
```

这是 GUI实际故障的公开 query/DTO 回归，不能替代修复后重开实际 Native GUI Query、Web GUI、完整作者交互/运行/保存冷重开验收。后续真实运行由 Root 的 D4C门提供。
