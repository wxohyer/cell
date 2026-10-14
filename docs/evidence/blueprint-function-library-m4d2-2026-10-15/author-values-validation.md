# M4D D2：library AuthorValue defaults/parameters 独立验证

日期2026-10-15；HEAD `c2ef67e5a9722fa60743ef62dbaaab46ccb147b6` + Root正在实现的D2工作树。唯一写入源码为 `blueprint_definition/tests/library_author_values.rs` 与 `blueprint_function/tests/compound_defaults.rs`；不改实现、原测试或其它源码，不提交。

## 当前证据状态

本代理当前最终测试组：**Definition Native6/6、真实Chrome6/6；SDK Native6/6、真实Chrome6/6，全部0fail/ignored。** 共12项独立回归双端通过，不把历史重复运行计为新增测试。Root修复并行static的E0004，并给SDK manifest继承现有workspace wasm-bindgen-test；Cargo.lock只有SDK依赖列表新增已有包1行，没有升级依赖。单文件fmt --check及当前工作树diff --check通过。本组未发现当前实现失败；clone次数独立计数由Root的crate内DEFAULT_COPIES补证，原始private-default-copy-first.log两项2/0已核读，不能从body0替代。GUI及静态compound宏/raw/guest等仍为独立门，不宣称D2完整验收。

## 真实fixture与权威

使用既有scalar-library.json元数据与固定namespace，通过正式derive_type_id/field/variant helper构造完整LibrarySpec.types：state Enum、integers Array、options Number32 Array、record Struct、rows Array。Record有i64 MIN/MAX、±9007199254740993 Array、显式Number32 gain范围、Color/Vector、Text/Name与完整Enum。Rows input默认值和parameter-only options Named默认值均由这份不可变实际types校验。choose为Integer参数，result为Integer输出；业务错误按实际库id `test.author` 限定。

Definition owning import用正式BlueprintDefinition/LibraryImport持同LibrarySpec，并按完整LibraryImportId限定每个compound地址，测试wrong owner拒绝。该fixture用于纯作者合同校验，不拥有实际运行Source/grant、cryptographic package或Project权限；不会借伪造DefinitionId假称Runtime来源验证。

SDK使用正式NativeLibrary::new_typed、NativeCallable/NativeInvoker::TypedCompute，以及完整真实LibrarySpec，手工构建metadata。typed Wire Task协议以同类型闭包的Task声明实际encode/decode完整default tuple；Native以Function声明实际invoke_typed_exact并核对body计数。Native body仅用正式i64 choose getter：没有捏造不存在的Text/Name Rust traits或宣称所有compound已映射为Rust派生struct；全compound候选的展开/校验/归一由正式prepare及共享Wire执行。

## Definition 6项

- 完整defaults/parameter-onlyNamed合法，LibrarySpec JSON回转；f32 binary32舍入、Color/Vector正零、Text/Name/Enum/i64值与copycost核验。
- whole候选wrong TypeId、extra/missing FieldId、错误VariantId、numeric越界、Binding/None、非有限Color、Array容量超限均拒。value/nodes/depth/string预算拒绝。每次失败Debug/serialized候选保持完全不变，含较早未归一gain/负零，不能只用数值==掩盖−0修改。Bytes作为author field明确拒。
- 全量LibraryType owning import地址合法；foreign完整import与裸Named候选不匹配拒绝且candidate不变。
- LibrarySpec defaults/parameters错型、None、Bytes、numeric越界、Array超容量在pure admission拒且库不变。
- copycost按每个重复payload计费，不按相同内容去重；String源多余capacity不会被clone复制，计划费用只按实际len。
- 单个默认Rows4Record合法且copycost<1MiB，32个defaults合法；240个各自合法defaults累计>16MiB，恰以aggregate default byte budget拒绝且库保持不变。

## SDK 6项

- typed Wire完整default tuple保Record/List/Enum/numeric/f32/Color/Vector/TextName/i64全值；归一值用结构及Debug表示对照以确认正零。外Named options和Integer choose覆盖优先，Native body一次且result为覆盖值。
- 早compound默认、晚缺失Named参数和紧total/value/nodes预算失败；body0，不产生outputs。
- 两个相等的owned compound defaults字段必须按两份计划复制成本计费：预算可接单字段，双字段以before-clone tuple budget拒、body0。AuthorValue本身无Arc alias，测试证明按字段出现次数计费，不冒称测试了不存在的引用共享机制。
- 非法显式override不回退default、body0；声明业务错误body一次，Err不含OwnedOutputs，真实Wire status1不含outputs。
- compound default ±0/f32归一等价digest相同；9种leaf任一合法变化改变digest；canonical保精确i64 decimal。
- inputs/outputs全primitive、只有parameter Named时，callable canonical仍含library_type_contract_digest；改变只由parameter引用的Array容量改变digest。

## clone观察的明确限制

外部integration test不能访问 `typed/invocation.rs` 私有 `#[cfg(test)] DEFAULT_COPIES`；作为依赖构建的SDK没有cfg(test)。已把精确路径/default_value报告Root，请用同现私有counter加SDK crate内compound Missing/低tuple预算回归。外部body0只是prepare早拒证据，不当作实测clone次数为0；没有新增production绕过、allocator猜测或公开测试后门。已核读Root原始private-default-copy-first.log：late_missing_required_value_does_not_clone_an_earlier_string_default及compound_default_waits_for_complete_tuple_and_copy_credit_before_clone两项2/0。实际prepare中，早compound default+迟Missing计数0，补required但total1024时计数仍0，完整prepare计数恰1；源码在typed/invocation.rs当前794–857。该counter只计default payload materialization入口，不冒称精确allocator/RSS计数，也不假称Chrome运行过这两项私有unit tests。

## 原始日志

- definition-native-first.log：首次1/5通过，fixture业务错误命名空间和DefinitionId前缀错误；仅修新fixture，未放宽production guard。
- definition-native-second.log：5/5通过。
- definition-native-final.log：新增aggregate门后的6/6通过，0.01秒。
- definition-chrome-final.log：明确Running headless tests in Chrome，6/6，0.07秒。
- sdk-native-first.log：6/6，0.01秒。
- sdk-native-final.log：保留E0004，typed/mod.rs:814 StaticAuthorValue::{Text,Name,Color,Vector,List,…}新增变体未穷尽；Root随后修StaticTypedField.port为shared StaticAuthorValue.resolve(ns)。
- sdk-native-poststatic-final.log：修正后当前6/6通过，0.01秒。
- sdk-chrome-final.log：保留E0432 unresolved wasm_bindgen_test；SDK manifest曾缺wasm32 dev-dependency。Root随后按workspace继承补依赖，代理不改manifest。
- sdk-chrome-postmanifest-final.log：此前实际Chrome6/6、0fail/ignored/filtered，0.06秒，编译20.38秒，保留历史。
- Root后续按审计将顶层BTreeMap行及output map reservation改2048字节。two_equal_default_fields旧fixture用128/1024余量使单字段也不足；本代理按新source计划改MAP_ROW=2048、OUTPUT_ALLOWANCE=8192，并明确断言新增第二字段的完整cost>余量，保持single通过/double before-clone拒、body0，不放宽实现。
- sdk-native-map-cost-final.log：修正fixture后Native6/6、0fail/ignored，0.03秒。
- static-compound-chrome-final.log：同源码actualChrome compound6/6、0fail/ignored/filtered，0.13秒（同命令另一新static测试4/4另报告，不算本组新增测试）。
- private-default-copy-first.log：Root私有clone计数真实2/0，0.00秒；已核读源码断言0/0/1。

## 命令

可复制命令：

```sh
export CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
cargo test --locked --offline -p blueprint_definition --test library_author_values -- --nocapture
cargo test --locked --offline -p cell_blueprint_function --test compound_defaults -- --nocapture
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
export CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
export WASM_BINDGEN_USE_CHROME=1 WASM_BINDGEN_TEST_TIMEOUT=120
cargo test --locked --offline -p blueprint_definition --test library_author_values --target wasm32-unknown-unknown -- --nocapture
cargo test --locked --offline -p cell_blueprint_function --test compound_defaults --target wasm32-unknown-unknown -- --nocapture
```

实际执行时每条Cargo都显式env传入这些值，未改系统环境。所有Cargo显式使用CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home，CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build，TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp；cargo test --locked --offline -p blueprint_definition --test library_author_values -- --nocapture；SDK对应 -p cell_blueprint_function --test compound_defaults。Chrome同命令加 --target wasm32-unknown-unknown，并使用指定WBT runner、CHROMEDRIVER、WASM_BINDGEN_USE_CHROME=1、WASM_BINDGEN_TEST_TIMEOUT=120；两测试文件均run_in_browser。

## 最终源码采样（两个测试文件冻结）

Definition test bec9599596f02fd0b0387b07b68f94265e833cac2bcde4cde940ce814ad9e1bc
SDK test 54dba421a5e2421318e6af152f478dc90915b92da816af2e52b652d6fa4a01e7

author_values.rs 21fadbdf1f5876dfefa7b8c26153cfbe5433695723e17ae33b28d664ab3cfbc8
typed/invocation.rs 46a58b2e457910c8181366338aa48e4f522c9bcd4db71ddc534a0b323c8d8c40
canonical.rs 9b06ff9237a9df060a23912e1ff1001c48abd9d3809830dec76e1f2895e87fcc
function_library/validation.rs 653ba061558e601b86a2eb64bba17c3763dd5fb7ccd0d542c332a572cb491bd5
SDK native.rs f4042457d94cfe1bc70c10e8ee4a93705e7e0599f23358ea7c5b3ff4b0b03b54
SDK Cargo.toml 58a0d8b71801d47362b410a9e951282c4271a3c51e49fa31e8790e7d157f8717
Cargo.lock 6ca0593a0ec946f6dd481f63fb581b3fc5ba5dafd33f7499a5b7ddc554cbbb4e

没有实际guest/Native后端App/GUI/Project Command保存重开验收；本组不能替代全量SDK、宏consumer、raw/profile/digest或Editor完整门。
