# M4C2C Runtime typed permit 独立回归验证

日期：2026-10-15。仓库 `/Volumes/App/worktrees/09ff/Cell`，分支 `codex/blueprint-function-library`，基线HEAD `eec8446750eba9f7e92f9adf925d651a28d0b4fc`。实现由Root开发并接线，本代理只新建 `runtime/src/typed_task_tests.rs`；没有改Core/Runtime实现，没有提交。

## 结果

当前相关回归全部通过：Native 10项、实际headless Chrome 10项、wasm32 all-targets check通过。新测试文件rustfmt --check与git diff --check通过。没有发现能由这些真实路径回归证实的当前Runtime typed permit缺陷；第一次编译仅测试fixture的PortId类型推断缺注释，补类型后通过，不记成生产缺陷。

最终Native日志 `runtime/typed-native-final.log`：10通过/0失败/183 filtered。最终Chrome日志 `runtime/typed-chrome-final.log`：10通过/0失败/31 filtered，日志包含Running headless tests in Chrome。`runtime/typed-wasm-check-first.log` all-targets check通过，记录原有测试helper dead_code两项warning；未伪称无warning。check日志在最后仅测试断言增强之前，最终Chrome实际编译/执行覆盖增强后的wasm测试代码。

## Fixture是正式协议路径

- 真实LibrarySpec包含Record的u8有效范围、Number32成员及String，Function是host-free Compute Task，完整输出为Record+Integer；SDK `contract_digest` / `library_type_contract_digest`计算实际合同摘要。
- LibraryTypeSource是WASM publication，保留package_digest与真实形状的Project/asset/revision provenance；完整manifest候选由HostDispatcher对full Source+LibrarySpec授权并由RunSession.freeze_library_types冻结。这里只是授权fixture，不是假定constructor/Arc自行授予权限。
- Program用new_with_source与单独Published Blueprint代码资源，冻结资源库存一致。名义Record是TypeSource::Library；没有把Library伪装成DefinitionSourceKey，没有graph-only或手动插入suspended task。
- 稳定Type/Field IDs沿Definition derive helpers，Core.new_typed解析该actual库表绑定LibraryTask。真实RunSession.register/mount/start/tick进入Suspended；RuntimeHost先capture original VM参数，再调用外部Host。测试Host刻意clear接收到的arguments，permit仍读到原始input DTO。
- Host创建真实ticket，随后prepare_library_task_typed、session.take_library_task_typed_inputs、stage outputs/error、complete_staged_library_task_typed经过原HostTask FIFO，最后真实VM恢复/return。
- package/module digest在本Runtime fixture中为合法形状的测试标识，未使用实际WASM文件或执行算法后端；这套验证不替代M4C2B双端guest验收或尚未开始的App bridge。

## 10项回归及关键观察

| 用例 | 原始断言 |
| --- | --- |
| captures_original_vm_once_and_resumes_canonical_result | prepare只能claim一次，take只能move一次；count=7/text=original VM input，gain已binary32；输出gain0.2归一、source Arc归到actual receiving table；accepted/late/duplicate完成拒绝，Host仅1调用。 |
| rejects_bad_foreign_and_late_tickets_without_claiming_inputs | 错generation/foreign instance/新TaskId拒绝且credit观察不变；prepare控制预算不足保留captureMap，恢复预算仍可prepare；Ownerclose后不能新take/stage/prepare。 |
| host_foreign_ticket_discards_capture_before_vm_wait_registration | 真正dispatcher返回foreign ticket，Runtime取消该effect，不注册host ticket，不留下typed capture或copy credit，诊断记录foreign。 |
| host_duplicate_live_ticket_cannot_replace_the_first_permit | 第二真实VM调用复用仍live ticket，被suspension正式门拒绝；原ticket仍对应原TaskId，原permit读原count7并能完成，credits最后归零。 |
| invalid_tuple_numeric_or_foreign_nominal_has_no_candidate_or_credit | 缺输出/未知输出、foreign TypeId、自报LibraryType context、count256、f32overflow全部在stage拒绝；candidate未冻结，完整BytesStats保持baseline；合法后仍可stage。 |
| stage_budget_rejects_before_freezing_and_stop_keeps_only_external_credit | live budget收紧至当前用量时stage拒Budget，candidate未冻结、credit观察不变；恢复后stage成功。stop清票，late完成拒绝，真实外部permit仍持copy credit直到Drop，最终0。 |
| fifo_backpressure_keeps_one_frozen_candidate_and_never_reruns_builder | 用真实idle VM填唯一Owner FIFO；完成返回RetryableNotAccepted，ticket/candidate/BytesStats保持，不能换另一个stage；外部原DTO在stage后被改count/text，最终仍交付旧count255/algorithm result；排空后同permitaccepted，builder=1/Host=1，Drop后0。 |
| expired_manifest_cannot_publish_but_can_deliver_original_failure | stage时LibrarySpec weak proof expired，成功输出拒绝且baseline不变；不用output Source权限即可stage已声明business失败，原FIFO恢复后诊断保留error code及真实SourceLocation；Drop后0。 |
| missing_manifest_forged_layout_or_full_source_cannot_register | 未freeze、删除gain.numeric、相同id/digest但WASM package provenance revision不同三种程序都在实际register_instance拒绝；instances/prepared registry空、copy0。 |
| final_admission_rechecks_manifest_and_preserves_candidate_on_rejection | 先合法stage，再expire approved manifest；最终完成拒绝，不消费ticket或candidate、不入FIFO，credit仍baseline；Drop最终0。 |

## 费用与重试结论

输入capture/control与staged结果的copy credit由Runtime正式BytesCopyReservation持有，不由外部算法给费用/issuer。FIFO-full发生在result.clone之前，credit观察完全不变；same candidate冻结后不能另stage，生产算法和Host effect没有重新调用。成功接纳会把结果进入原FIFO，但permit输入/control信用仍保守持到外部执行生命周期Drop；stop/Owner取消不会伪称真实后台已退出。所有完成、拒绝、取消/停止路径的最后copy credit均在测试Drop后观察到0。

stage之后修改原AuthorValue DTO不会改变已冻结Runtime结果；合法Num32输出用实际TypeTable规范化，full Source/Layout与公开错误最终接纳仍重检。过期manifest阻止成功值但不阻止正式失败回执，不把“没有输出Source”误当不能终止真实ticket。

## 验证命令和生成物

全部Cargo使用：

`env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp cargo ... --locked --offline`

- Native：`cargo test --locked --offline -p cell_runtime --lib typed_task_tests` → `runtime/typed-native-final.log`。
- Chrome：相同规范env，加实际wasm-bindgen-test-runner、CHROMEDRIVER、WASM_BINDGEN_USE_CHROME=1、timeout120，`cargo test --locked --offline -p cell_runtime --lib --target wasm32-unknown-unknown typed_task_tests` → `runtime/typed-chrome-final.log`。
- wasm check：`cargo check --locked --offline -p cell_runtime --target wasm32-unknown-unknown --all-targets` → `runtime/typed-wasm-check-first.log`。
- 格式：仅新文件rustfmt（edition2024/skip_children）与--check，未格式化其他owner文件。

未执行完整Runtime全量/其他调用方/整个workspace；本次仅新增相关回归。App bridge未开始，本报告不宣称平台typed worker后端或作者GUI/保存冷重开通过。Root实现后续修改须重核相关日志，不沿用此快照为新版本结果。

## 快照与交付指纹

取样UTC `2026-10-14T19:18:30.707899+00:00`，HEAD `eec8446750eba9f7e92f9adf925d651a28d0b4fc`。7个已测相关入口（实现只读、新测试为唯一写入源）聚合SHA256 `14aedfbda654876eedc3d929514bdb9e539733a181ce30fb72e2d86d91705d20`；算法为排序path+NUL+file sha+newline的SHA256。Root仍开发，快照不等于提交。

| 文件（仓库相对路径） | SHA256 |
| --- | --- |
| blueprint/src/library_projection.rs | 556006ac12b63888dd0c823853f9019d7c0c3245b983a061844469fd48813144 |
| runtime/src/bridge.rs | 771687a2bf459a8b6b1d36a04231942f7006657af1a945357f99582798ca8486 |
| runtime/src/lib.rs | 011351ac55738148fb42ffc5035e1db654d9229b0d8f156b1f29913ea9dfac6d |
| runtime/src/scheduler.rs | 929a05540027e1eeaa7537ea9127b4413a589b35324b194b7bd780ab6266791f |
| runtime/src/session.rs | 3cea1c56c2527699dbba562cd5b7d1f9966711250c43b13405b9af92d525d7cf |
| runtime/src/typed_task_tests.rs | 2b232a9dad44c625f3c50581928d7c8868e68d94aa792da4661ee469e71d3b45 |
| runtime/src/typed_tasks.rs | d0a5ea76671b4bfab650a645c95a58b5a20f10cd51c768f8b26cd162fea1e924 |
