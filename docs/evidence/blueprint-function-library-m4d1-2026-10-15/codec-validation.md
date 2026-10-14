# M4D library AuthorValue codec 独立验证

日期：2026-10-15。基线 HEAD `2bda292534243d6d44342dc627cda8e88e53b23b` + Root正在实现的M4D工作树。代理唯一新增源码 `blueprint_definition/src/function_library/author_value_codec_tests.rs`；Root接测试module、实现codec与修其它消费方。本代理未改实现、其它源码或提交。

## 结论与fixture边界

**当前最终codec同组Native16通过、真实Chrome16通过，均0失败/ignored。** RootBounded修正后的最终Native原日志 `codec-rootbounded-native-final.log`：编译6.86秒，16/16、51 filtered、0.04秒；最终WBT原日志 `codec-rootbounded-chrome-final.log`：含共享build锁等待，编译34.16秒，明确Running headless tests in Chrome，run_in_browser下16/16、0 filtered、0.12秒。此前codec-bounded两份日志保留历史。单文件rustfmt --check和当前工作树git diff --check通过。原8项日志保留历史；当前同组不替代Definition全量、SDK/宏/guest/Runtime/App或GUI门。

唯一正文为现有AuthorValue。Library codec Borrowed/deserialize不建立第二种名义值权威；只在库字段/override路径将Integer叶子编码成原ScalarValue的规范十进制字符串，ordinary AuthorValue维持原Serde JSON number。使用仓库已有固定namespace与正式derive_type_id/derive_type_field_id/derive_type_variant_id/derive_port_id/derive_parameter_id派生小写stable keys，没有构造假的Runtime Source、Grant或TypeTable。

复合fixture为 root Struct→rows Array→row Struct→integers Array以及state Enum，嵌套i64 MIN/MAX/±9007199254740993和Text/Name/Number/Color/Vector。它验证codec对稳定Type/Field/Variant和叶子的保存；本测试没有宣称该fixture已安装完整TypeDeclaration或已完成LibrarySpec语义验证。实际defaults/overrides接线使用正式CallablePortSpec、CallableParameterSpec、LibraryCallProperty DTO进行编码/解码。

## 原8项有效回归（Native/Chrome均保留）

| 测试 | 证据 |
| --- | --- |
| primitive_bytes_match_scalar_golden_values | boolean true/false、i64 MIN/MAX/±超过JS安全整数/0、Unicode/换行/引号/反斜杠String、Number 0.1/-0.0/MIN_POSITIVE/MAX；与现ScalarValue逐字节to_vec相等，MIN/MAX和-0有明确黄金字节，Number roundtrip核位模式 |
| ordinary_author_integers_stay_json_numbers | 普通AuthorValue root与compound内Integer仍为JSON number并完整回转；ordinary路径拒十进制string，窄库路径拒JSON number，两条格式隔离 |
| nested_identity_and_decimal_leaves_round_trip | Struct/Array/Enum完整回转、重新序列化字节稳定；逐层检查全部TypeId、FieldId路径、VariantId与每层整数string，没有Number中转 |
| actual_defaults_and_override_maps_share_the_codec | 真实port/parameter defaults、PortId input_overrides和FieldId parameter_overrides存同复合值并回转；缺省default省略，显式null在两个default DTO均拒绝 |
| duplicate_override_and_nested_field_keys_are_rejected | 原始JSON重复PortId/FieldId键、嵌套Struct FieldId、重复kind/value均拒；原始字符串直接解析，不先经Json::Value丢重复项 |
| invalid_decimal_is_rejected_at_every_integer_depth | root/row/deep Array中的integer拒空串、+1、01、-0、空白、浮点/科学计数、i64上下溢、全角数字；各层拒合法i64的JSON number形状 |
| unknown_and_sequence_shapes_are_rejected_recursively | root及nested拒unknown kind/keys、缺value、wrong primitive shape、array替代tagged object/compound payload、items/fields错容器、重复ty/items/value；独立合法Struct/Enum payload加unknown key后拒，重复value使用各自合法payload以隔离duplicate检查 |
| binding_and_none_are_rejected_in_both_directions | Binding/None在root与深层Array/Struct序列化报错；ordinary Binding/None JSON进入窄codec和nested items解析均拒，不产生Runtime引用或None通道 |

## 新增8项预算/严格形状回归（Native/Chrome均通过）

| 测试 | 合法与拒绝对照 |
| --- | --- |
| list_syntax_limit_accepts_4096_and_rejects_4097 | 4096个合法Boolean组成的真实AuthorValue Array完整parse回转；增加第4097个时明确array count budget拒绝；只测codec语法门，不借TypeDeclaration容量拒绝 |
| string_byte_limit_accepts_64k_and_rejects_one_more | 16384个四字节🦀正好65536 UTF-8字节通过；再加一个ASCII字节以string/key budget拒绝；不按字符数或JSON逃逸长度计数 |
| record_field_limit_accepts_256_and_rejects_257 | 正式派生256个不同FieldId和Integer值的Struct通过；第257个map count budget拒绝 |
| override_map_limit_accepts_256_and_rejects_257 | 正式LibraryCallProperty分别256个PortId input/FieldId parameter override通过；两种第257个都override count budget拒绝 |
| many_empty_collections_are_bounded_before_kind | kind放在value之后，4个empty Array合法对照通过；4096个nested empty Array均在单map/list/string/depth上限内，但整体以parse allocation budget拒绝，锁住tag缓冲之前的16MiB gate |
| depth_budget_is_owned_by_the_codec | 10层合法Array通过；50层（每层多级syntax）以parse depth/node budget拒绝。直接把serde_json::Value交给正式CodecValue::deserialize，以排除JSON文本parser自身recursion cap的混淆；不是替代生产codec |
| nominal_addresses_require_exact_object_shapes | LibraryType及ImportedLibraryType全量身份合法回转；inner unknown、各自合法import/library/type_id的逐项重复、outer重复key与zzz多key、inner/outer sequence均拒；NamedType outer extra也拒 |
| color_vector_width_and_f32_range_are_checked | Color f32::MAX/-0/0.1/1与Vector f64::MAX/-0/0.1位模式合法回转；Color3/5分量、Vector2/4分量拒；finite f64 ±3.4028236e38向Color f32溢出拒；Number/Color/Vector nonfinite序列化拒 |

预算测试锁住可接受边界，并核对超限具体error category，避免用未知kind、非法声明或最终Validator代替parse预算。node数131072有硬上限，但每syntax node先计256且总16MiB，allocation门通常会先拒绝；本组不谎称大量空集合命中了131072节点计数门，也不将预算估算当精确allocator/RSS测量。

## 开发中发现与Root闭合

1. 原nominal路径 `strict_serde::map_only::<_,Nominal>`接serde MapAccessDeserializer的EnumAccess时只消费首outer key，剩余nonduplicate extra可能被忽略。已向Root立即报告源码路径；Root改为显式Address visitor，要求恰好一个outer key、inner对象使用严格AddressSeed。当前NamedType/LibraryType/ImportedLibraryType outer extra回归全部拒绝。
2. bounded syntax原每map row计2048（含结束探测），4096个最低合法Boolean leaf必先超过16MiB，即List合法上限无法通过。已即时报告；Root保16MiB总预算、node256，map row改384并保结束探测费用。真实4096合法对照现Native/Chrome均通过，4097仍拒。
3. Root另补Raw Seq/Map经value Deserializer.deserialize_any进行end检查、Color/Vector转换后有限检查。本代理按要求补额外分量/f32 overflow回归，没有改实现；同组双端通过。

这三项当前无未闭合codec blocker。前两项发现发生于源级复核，未冒称本代理在Root修复前实际运行失败回归；补丁后的真实双端正/负向结果已保存。

## 最终RootBounded入口复核

Root新增私有BoundedOwned后，本代理只读确认：

- `author_value_codec::deserialize`（当前290）必须先BoundedOwned::deserialize→bounded_author_serde::decode完整syntax树→私有Owned；不会直接进入Owned/Wire。
- `optional::deserialize`（当前302）调用同public deserialize。真实CallablePortSpec/CallableParameterSpec defaults的serde with依然为optional；缺省None只表示没有值树，显式null仍拒。
- `map::deserialize`（当前318）每个entry（341）用next_value::<BoundedOwned>，保外override256/重复ID门。每个完整entry有自身预算，nested Array.items/Struct.fields才用私有Owned。
- Owned、Wire、Array/Struct/Enum、unique_fields均无pub，不提供外部解码入口；bounded_author_serde模块自身也私有。源码检索没有其它外部路径构造或解码Owned；canonical消费者只使用Borrowed serializer。
- nested Owned只对已根级预算检查的树做strictmap Wire，保nominal、duplicate/unknown、integer decimal、Color/Vector width后finite门，避免每层再构造Raw与重计子树预算。该改动不放宽根syntax限额。

本轮没有改测试或实现，测试文件仍同16项/hash635783e4…3600。最终Native `codec-rootbounded-native-final.log` 16/16、0fail/ignored、0.04秒，编译6.86秒；实际Chrome最终 `codec-rootbounded-chrome-final.log` 16/16、0fail/ignored/filtered、0.12秒，含build锁等待后编译34.16秒；两次之后采样codec SHA均73752802…d966，测试hash未变。外override每entry的预算和文档/调用方aggregate字节限制各有作用，本审计只确认没有通过外部deserialize路径绕过完整entry预算。

## 实际命令

```sh
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
  CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
  TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
  cargo test --locked --offline -p blueprint_definition --lib author_value_codec -- --nocapture

rustup run 1.99.0 rustfmt --check --edition 2024 --config skip_children=true \
  blueprint_definition/src/function_library/author_value_codec_tests.rs
git diff --check

env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
  CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
  TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner \
  CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver \
  WASM_BINDGEN_USE_CHROME=1 WASM_BINDGEN_TEST_TIMEOUT=120 \
  cargo test --locked --offline -p blueprint_definition --target wasm32-unknown-unknown \
    --lib author_value_codec -- --nocapture
```

使用既定锁定工具链1.99.0，不升级依赖。所有Cargo日志在本目录。运行时可能与Root的workspace check争共享build目录锁；仅等待，不使用新cache或并行改实现。

## 首次错误与保留证据

1. `codec-native-first.log`：新测试288行format原始字符串缺一个转义右括号，编译报unmatched `}`。仅修代理独占测试，不是codec漏洞。
2. `codec-native-second.log`：编译成功，primitive测试通过，其余7项在fixture正式ID派生处失败：大写key不满足 `[a-z][a-z0-9_-]{0,63}`。只修fixture为小写稳定key，没有放宽生产校验。
3. `codec-native-third.log`：8通过/0fail/ignored。随后将复合重复value负例改为两份各自合法payload，避免unknown-key同时拒绝掩盖duplicate检查。
4. `codec-native-final.log`：原8项源码8通过/0fail/ignored，0.00秒，保留历史。
5. Root授权新增bounded syntax/strict address验收后，补8项并给全部16项接同一cfg Native/WBT标注；最终 `codec-bounded-native-first.log` N16、`codec-bounded-chrome-first.log`实际Chrome16双端通过。没有扩大到其它Cargo套件。
6. Root进一步将bounded syntax pass只放私有BoundedOwned根入口、消除nested子树重复Raw构造/预算后，本代理只读复核并按同一命令重跑：codec-rootbounded-native-final.log N16、codec-rootbounded-chrome-final.log actualChrome16均0失败/ignored。没有新增或修改测试/实现。

## 源码SHA256采样

```text
blueprint_definition/src/function_library/author_value_codec_tests.rs
635783e4bad14b13a5a1b0a9cd069b5ac9776927d6962c4e13a77a14401e3600
blueprint_definition/src/function_library/author_value_codec.rs
7375280253007069bbb11c302b9eb45095e38a5c247921ccfd03b68e9aefd966
blueprint_definition/src/function_library/bounded_author_serde.rs
ea863448a06a687732e370942c4cf459bc09ca2aa641fa5bd460f6f052a22699
blueprint_definition/src/function_library.rs
a44dc0b3fd15e6bab3dd2df3c9472ebc5f96cb30d1e4dfc5b2ac6c6e6a0cc14f
blueprint_definition/src/library_call.rs
9060be390c01dd2a7207efe163f4d10178faff9310309ae93232ec1c4c2d9ea2
```

这是并行实施中的采样，不冒称最终冻结源码。codec非有限/parse allocation/depth/list/map/string/override及nominal shape门已实跑；完整库闭包/默认类型合同、canonical digest/profile、输入encoded bytes与各caller总预算仍由正式LibrarySpec validation和消费边界负责。本组不把codec单独视为授予来源或执行权限的入口。当前已运行同组实际WASM/Chrome，没有运行guest业务、Editor GUI或Project Command保存重开。
