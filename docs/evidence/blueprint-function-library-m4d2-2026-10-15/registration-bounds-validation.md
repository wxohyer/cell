# D2 独立 registration/default bounds 回归

日期：2026-10-15。基线 HEAD：`c2ef67e5a9722fa60743ef62dbaaab46ccb147b6`；Root 在此基础上开发未提交 D2 实现。

本代理独占新增 `blueprint_function/tests/default_registration_bounds.rs`，未修改任何生产实现或旧测试。新文件587行，SHA256：`195a7c74be811c10e0c43fceb9040686c6e579a89acaedf3d74c41d4e8c86636`。

最终结果：**Native 10/10，实际 headless Chrome 10/10，通过**。新测试文件 rustfmt检查、untracked file diff whitespace检查通过。没有因本文件通过而宣称D2全部macrocompile/raw/应用验收完成。

## 回归覆盖

| 测试 | 正式入口与断言 |
| --- | --- |
| all_six_public_profiles_accept_the_valid_control_and_reject_compound_primitive_defaults | NativeLibrary::new/new_buffer/new_typed 与 GuestLibrary::new/new_buffer/new_typed 六种公有constructor各先通过合法control，再给Boolean port放Named Array default，全部InvalidContract，body0 |
| deep_primitive_defaults_retain_budget_kind_in_every_public_registration_profile | 六种constructor输入depth40的compound default；全部BudgetExceeded，body0；没有通过深层对象冒充Boolean |
| oversized_metadata_is_budget_failure_before_any_registered_body | 六种constructor分别拒description>1MiB、inputkey/name64KiB、error正文64KiB；全部BudgetExceeded、body0 |
| function_group_error_capability_and_whole_library_inventories_are_bounded | 六种constructor分别拒257functions、257groupfields、65errors、65capabilities、17×256=4352库字段；全为BudgetExceeded、body0 |
| default_text_is_part_of_the_whole_registration_text_budget | 六种constructor给17个各64KiB的合法String defaults；每个单字符串合法，聚合超过1MiB合同正文预算，全部BudgetExceeded、body0 |
| single_sparse_input_and_parameter_maps_require_credit_before_body | 实际Native typed注册，单Boolean默认分别放input/parameter；total1024时BudgetExceeded、body0；正常额度实际调用通过且body1 |
| sparse_record_default_and_top_map_are_both_charged_before_body | 通过Definition正式stable ID helper建立真实库内Record声明／单Boolean成员；total4000不足以同时覆盖Record与top map，BudgetExceeded、body0；正常额度通过 |
| sparse_from_return_map_reserves_before_public_body_conversion | 无输入typed调用，真实公有BlueprintData候选转换计数；total1024时body进入一次，但from_return在候选into_data前BudgetExceeded、conversion0；正常额度输出真实Boolean且conversion1 |
| typed_raw_single_default_budget_applies_even_when_raw_input_is_small | 手写合法CELLBTF1字节：实际List/Record declarations、完整256Boolean成员。1Record合法control解码通过；3Records raw仍远小于1MiB，但单默认保守map费用超1MiB，明确BudgetExceeded且message为single default gate |
| typed_raw_string_and_container_limits_keep_budget_error_kind | 64KiB String raw合法control通过，64KiB+1 String拒为BudgetExceeded；将合法raw中default List count变成4097，明确在container count门报BudgetExceeded |

注册负例总计72次（每宿主），并有6种constructor的合法control。测试不使用fake Definition、虚构Runtime Source、私有测试绕过或可伪造Opaque来源；只构造SDK source-less AuthorValue候选和实际LibrarySpec。输出Probe仅记录公有转换被调用的时点，不授予来源／布局权限。

公有API没有default clone counter，因此本文件的运行断言是budget错误类别、合法control、不执行业务／转换和tiny raw大实体拒绝；“Spec clone之前”的顺序还通过下面的当前生产源码只读复核确认，没有假称由body0单独证明0clone。

## 当前实现只读复核

之前 `static-default-boundary-audit.md` 是中间快照。以下最新改动已读取，其对应旧问题不继续列为未修：

- Native/Guest所有profile先调用borrowed preflight_registration，随后才构造functions的spec clone；metadata/header/types/default正文合并1MiB text，库存和全库4096字段在clone前拒绝。
- typed top input/parameter、嵌套Record和from_return输出map改为2048 row allowance；公有reserve_map_rows与Vec rows分开。tight-budget regression通过。
- StaticAuthorValue.resolve先可失败copy_plan，再build；List使用Vec::with_capacity(items.len())+push，不再让Result<Vec>的growth策略超过len计划。现固定temporary scratch256在static plan中预约；并未给candidate授予Source。
- StaticTypedCallable::spec先对整个static descriptor做inventory、metadata、default bytes/nodes dry；动态actualLibrary注册仍验证完整声明/default，不靠静态候选自证layout。
- raw DefaultBudget在String/Vec/map分配前同时扣单值1MiB/nodes16384与累计16MiB/nodes131072，depth32保持；default_text和新default_count使用BudgetExceeded，实际边界回归通过。
- NodeError的contract_validation/definition_validation保留BudgetExceeded；本文件实际覆盖了注册depth/metadata/inventory/aggregate text及raw single/string/container count的类别。
- Native guest=false宏库表仍有无条件StaticTypedLibrary.checked const项；validate_closure现在对所有Record members调用.checked，并对所有List的max_items以及element numeric调用.checked。即使空List default或unused declaration，也不再依赖raw record()／default_data偶然访问成员才验证。此前指出的Native const／guest writer检查差异已关闭。
- default_data按完整static signature验证Record字段、List元素及容量、Enumvariant、nested窄整数／Number32约束；root compound默认与actual LibrarySpec仍做独立归一验证。原scalar/buffer StaticScalar是同StaticAuthorValue的受限别名，未放开sealed scalar traits或将compound序列化成String。

本次复核未再发现本范围内可证实的生产阻塞。const/macro的新负例是否实际经Rust编译器拒绝，需以Root独立macrocompile／compile-fail日志为证；本文件未运行那些套件，不用runtime checked的源码推断代替真实compile-fail门禁。

## 执行证据

初轮8项：`registration-native-first.log`、`registration-chrome-first.log`均8pass。Root随后修正合并text、raw string/count Kind及const member检查，本文件增加2项针对回归后进行了最终10项验证；旧8项不是最终counts。

- Native最终：`/Volumes/App/codex/cell/blueprint-function-library/m4d/d2/registration-native-final.log`，10passed，0failed。
- Chrome最终：`/Volumes/App/codex/cell/blueprint-function-library/m4d/d2/registration-chrome-final.log`，`Running headless tests in Chrome`真实marker，10passed，0failed；测试入口使用wasm_bindgen_test_configure!(run_in_browser)。

两次最终Cargo都使用：

```text
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home 
    CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build 
    TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp 
    cargo test --locked --offline -p cell_blueprint_function --test default_registration_bounds
```

Chrome增加 `--target wasm32-unknown-unknown`，并设置：

```text
CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
WASM_BINDGEN_USE_CHROME=1
WASM_BINDGEN_TEST_TIMEOUT=120
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
```

测试文件执行 `rustfmt --edition 2024 --check` 与 `git diff --no-index --check /dev/null <newfile>` 均通过。实际Chrome执行本身包含该integration目标的wasm编译，未无故追加全库Cargo检查或把编译计为额外测试数。

## 指纹与限制

最终测试后只读source receipt（12文件含新测试，按path排序，每行`sha256  path\n`再SHA256）：`47a2075e7746eb90dd9481611aacb92727185686992f741f4f5f637dda7c0d0f`。

该receipt用于标识本次复核所读文件，Root仍可能继续fmt／实现；它不是整个D2冻结fingerprint，也不代替Root对最终全量source的冻结复测。source集合为新测试、Definition author_values/validation、SDK static_author/typed(invocation/raw/mod)/native/guest(mod)/error、macro typed_expand/args。

App真实typed模块、候选manifest／Runtime permit、Editor Command／保存冷重开均未在本文件执行；不作产品闭环验收结论。未提交代码，交由Root整合。
