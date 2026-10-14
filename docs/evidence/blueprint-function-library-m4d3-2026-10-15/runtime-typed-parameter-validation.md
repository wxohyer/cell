# M4D3 Runtime typed参数回归

2026-10-15，读取基线HEAD `c73a4772c6c777e0ae217678f3a4c91dea356596`，含Root进行中的D3生产实现与metadata来源canonical修复。独占新增源码 `runtime/src/typed_parameter_tests.rs`；未写其它生产/测试文件，Root负责mod接线与实现。已单文件rustfmt。经Root通知执行，**最终Native11项、实际Chrome11项全部通过**，无提交。

## 最终结果

| 验证 | 原始日志 | 结果 |
| --- | --- | --- |
| 预算断言修正后的定点Native | runtime-parameters-budget-second.log | 1通过、0失败，0.01s，Cargo exit0 |
| 原10项参数Native回归 | runtime-parameters-native-final.log | 10通过、0失败、0ignored，0.01s，Cargo exit0，保留历史 |
| 原10项实际Chrome/WASM回归 | runtime-parameters-chrome-final.log | 10通过、0失败、0ignored，0.17s，Cargo exit0，保留历史 |
| 新增两Arc来源回归后的完整Native组 | runtime-parameters-twoarc-native-final.log | 11通过、0失败、0ignored，0.02s，Cargo exit0 |
| 同11项实际Chrome/WASM组 | runtime-parameters-twoarc-chrome-final.log | 11通过、0失败、0ignored，0.16s，Cargo exit0；runner明确headless Chrome/127.0.0.1 |

这是同11项测试在两宿主运行，不把22平台执行数当22个独立用例。Native命令曾等待共享Cargo目录锁；原10项的2m35s、新11项的3m10s是编译/锁等待合计，不是测试执行时间。

Chrome保留现有两项test-helper dead_code warning（target_for_test、begin_public_request）和绑定初始化的deprecated-parameters提示；测试仍全部成功。未修改这些其它owner文件，也未宣称消除warning。

## 测试实际路径

同现有typed_task_tests的Runtime层夹具：完整不可变LibrarySpec/catalog→正式LibraryTypeSource（Wasm publication/package digest/pinned Project/asset/revision）→实际CompiledLibraryCall参数默认值→唯一Program TypeTable→Host只批准同完整catalog→freeze_library_types/resources→Owner/Instance注册与mount→RunSession::start/tick→真实LibraryTask suspended ticket→Runtime原始input/parameter capture→typed permit一次take→原FIFO stage/complete→VM Return。

该层不执行真实Wasm或App，也不声称GUI/ProjectSession验收。Blueprint代码来源与名义Library来源独立，不以DefinitionSourceKey冒充Library类型。

## 已写11项

1. parameter-only Named：inputs空、outputs仅Integer，名义类型只存在parameters；实际manifest/source、count255/f32归一、一次take后stage/原ticket恢复结果255。
2. 同一次take移动原始两组：primitive probe输入与Named Options+Bool参数，Host丢弃其arguments副本仍返回Runtime原值；二次take两种API都拒绝。
3. legacy take_inputs仍一起消费parameter group，后续新arguments API不能再领取；Stop/drop permit退款。
4. missing manifest和weak numeric layout在register_instance前拒绝，Host0调用、无capturedmap、copycredit0。
5. 注册/排队后实际catalog library最后Arc释放，Weak proof自然失效；tick在Host dispatch/capture前拒绝，credit0。
6. suspended permit取得后proof过期，take_arguments及旧take_inputs重新校验来源并拒绝，不变更现credit；Stop/drop最终清零。
7. 32KiB参数参与whole-tuple preflight cost，实际Run剩余额度不足时tick拒绝，Host0调用、无capture/credit残留。
8. Owner close和Run stop各使同一permit的两组/take/stage/重复prepare退休；外部permit存活期信用保留，drop后0。
9. 重复Host ticket不能替换原scope与冻结input/parameters；原permit仍取原值，最终Stop/drop清零。
10. full FIFO保持同permit/原ticket/byte stats连续4次；实际idle task释放队列后一次接纳，原VM输出255，不重调Host，drop后0。
11. call metadata Source Arc A与接收表Source Arc B完整身份相等但分配不同，参数only Named真实注册/capture/take→stage→FIFO恢复合法；同时错pinned package revision的Source仍注册拒绝、Host0/capture0/credit0。

测试与现Runtime suite同样支持Native test与wasm_bindgen_test属性，服从Root通知后运行。

## 新增same-full-Source两Arc误拒回归

`equal_full_source_metadata_and_distinct_receiver_arc_capture_both_groups_and_resume`明确验证metadata A与actual table B逐字段Eq，Arc::ptr_eq为false。没有回滚Root源码：在测试中只读调用旧式gate `validate_receiver_source(metadata_key, actual_table)`，得到InvalidHandle和`library value source is not canonical to receiving Program table`，Native与实际Chrome日志都保存此repro。现有gate对接收表canonical key成功，证明没有放宽actualValue的物理canonical要求。

随后现生产路径从完整Source身份找到actual表canonical key，实际Run start/tick能捕获唯一Named参数，permit一次take返回原参数，stage成功，FIFO满时保原ticket与credit，idle释放后原VM输出255，Host仅调用一次且最终copycredit0。该例保持inputs空、outputs仅Integer，确保Named来源只来自参数。它覆盖metadata参数门、领取门以及后续正式stage/complete流程；不冒称额外测试了Named输出的所有来源组合。

第二子例只更换pinned package revision，保TypeId/layout/library digest等其余内容，完整Source不再相等，实际实例注册仍拒绝、无capture/dispatch/credit。没有用同名/同shape替代精确来源，也没有生产test bypass。

## 原始失败与预算断言修正

`runtime-parameters-first.log`由Root执行，9通过/1失败。唯一失败为预算测试末尾按外层message查找`budget`。Host0、capturemap空、copycredit0等此前断言均已通过。

源码实际路径是capture_library_typed_inputs先whole-tuple preflight→reserve_bytes_copy→project_task_arguments，实际额度不足时拒绝，structured LibraryCallError保留Budget和`cell.library.typed_preparation`。scheduler在整步之后发现总存量/步分配超额时，会把外层RuntimeError.message替换成`session live allocation or per-tick allocation limit exceeded`，而保留VM原library_error。因此搜外层单词不准确。

只把独占测试断言改为检查结构化Budget、exact code=`cell.library.typed_preparation`和`copy/control allocation`原因；fixture额度未放宽、生产实现未改，Host0/capturemap空/copycredit0检查保留。定点Native `runtime-parameters-budget-second.log`：1通过/0失败，0.01s，Cargo exit0。

## 命令

```sh
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
  CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
  TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
  cargo test --locked --offline -p cell_runtime --lib typed_parameter_tests -- --nocapture

env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
  CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
  TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner \
  CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver \
  WASM_BINDGEN_USE_CHROME=1 WASM_BINDGEN_TEST_TIMEOUT=120 \
  cargo test --locked --offline -p cell_runtime --target wasm32-unknown-unknown \
    --lib typed_parameter_tests -- --nocapture
```

原始日志放同 `/Volumes/App/codex/cell/blueprint-function-library/m4d/d3/`。包名、生产接口以Root通知时状态再复核，不更换锁或升级依赖。

## 限制

仅验证Runtime真实ticket/manifest/参数投影协议，未运行外部guest算法、App桥接或GUI。未执行整个Runtime全量、其它调用方、workspace或保存冷重开。本组不能替代M4D3 App真实compound parameter包验证与GUI作者验收；后续生产修改需重新核对快照与相关门。
