# M4D D2：静态AuthorValue宏默认与raw独立验证

日期2026-10-15；HEAD `c2ef67e5a9722fa60743ef62dbaaab46ccb147b6` 加Root未提交D2源码。新增独占源码 `blueprint_function/tests/static_author_defaults.rs`；没有修改实现、原始legacy测试或提交。Root另行明确授权修正此前独占compound_defaults.rs的预算fixture，见原author-values-validation.md。

## 最终结果

**Native5/5、真实Chrome4/4通过，均0fail/ignored。** Native专有的一项从正式macro的blueprint_guest_record读取实际编译记录；该API明确cfg(not(wasm32))，没有伪造Chrome第五项。单文件rustfmt --check与工作树diff --check通过。当前本组无实现失败，未发现新漏洞。

- static-author-native-first.log：首轮N5通过，只有新文件unused AuthorValue import warning；随后去除warning，补实际raw默认区畸形和整体copy byte超限。
- static-author-native-final.log：最终N5/0fail/ignored，0.01秒，编译10.99秒。
- static-compound-chrome-final.log：明确Running headless tests in Chrome；static_author_defaults actualChrome4/0fail/ignored/filtered，0.06秒；同命令原compound6/6单独报告，不把它重复计入static项。

## 实际宏与执行链

测试含真实BlueprintData derive的Sample Record、Samples有限List、State Enum、Config Record。Sample有u8固有范围、f32 gain合同、i64::MAX、Color、Vector、Text、Name和State；静态const用StaticAuthorValue Record/List/TagEnum保存完整默认，Config复合parameter另有State与i64::MIN。

Text/Name以本测试手写BlueprintData候选转换trait承接现有StaticDataType::Text/Name，仅在Record成员内使用；在复制String前reserve_conversion，转换后仍由实际immutable LibrarySpec与派生Record完整声明检查。没有用String伪装Text/Name，没有自建权限/Runtime TypeSource。

两个模块分别声明正式Function宏与Task宏，字段均使用default_value=常量路径；共享同一普通Rust业务算法。Task库显式guest:true并真实编译typed raw。Function与Task的call_kind及合同相应不同，分别遵守正式入口：Native synchronous invoke只执行Function，Guest task body只执行Task；测试明确同步入口拒Task，不为比较修改生产guard或临时重标类型。

## 5项有效测试

| 项目 | 观察 |
| --- | --- |
| real_macro_native_guest_wire_and_rust_body_preserve_defaults_and_overrides | 真实Function宏Native invoker、Task GuestLibrary body、普通Rust algorithm经正式candidate转换以及Wire默认展开后输出全量一致；结构比较加Debug表示比较避免−0等值掩盖。复合Config override优先，State Done与9007199254740993保持完整。Wire包含MIN/MAX decimal，i64全程不经f64。native Task同步调用拒UnsupportedCall |
| compiled_macro_raw_metadata_default_ids_and_digests_match_actual_native_spec | Native专有：decode实际macro编译record，LibrarySpec全部metadata/types/defaults与Task NativeLibrary.spec/Guest spec相等；Debug表示、canonical bytes及contract_digest一致，entry0/run完整对应；实际默认候选按正式derive IDs与Rust类型转换逐值对照，含f32归一/Color Vector正零/TextName/i64。截断、tail、wrong profile拒；在实际default编码区按唯一marker修改tag255/count4097/gain NaN都拒，未伪造raw header |
| static_author_resolve_validates_complete_plan_and_returns_controlled_errors | 合法SAMPLES.resolve由正式实际types再次验证；非有限Number/Color/Vector、非法stable key、重复Record字段、String65537、List4097、Record257、34层depth、17×64KiB的whole copy byte超限均catch_unwind无panic并返回InvalidContract/BudgetExceeded。各子String单独合法，整体预算仍拒。稳定但未知Enum variant可以形成候选，实际Declaration validator必须拒，明确resolver不授来源权限 |
| static_callable_spec_checks_inventory_and_aggregate_before_default_resolution | 单字段合法；257字段以inventory Budget controlledError无panic；256个各自合法64KiB string default累计超过16MiB，以default tuple budget拒。核读源码先完整borrowed copy_plan后才port/default.resolve，不用缺失decl掩盖预算门 |
| legacy_byte_vectors::scalar_and_buffer_raw_v1_headers_field_tags_and_byte_vectors_are_unchanged | 新文件独立保留现v1手编码scalar/buffer固定hex黄金，逐字节比较既有magic/field tags/order；两个decoder正常接受各自包并拒交叉。旧test文件未改，expected不是由当前encoder动态算出 |

真实macro guest:true正例通过const StaticTypedLibrary闭包与全defaults检查。非法default_value标签组合（非typed、default互斥、output禁止）的独立compile-fail harness由Root负责；本组没有运行那些负例。checked const API本身按设计以编译期panic拒非法常量，本组不把它的动态panic当resolve受控错误。

## 复用D2默认tuple证据

Root最新private-default-copy-first.log两项2/0已核读，compound早default+迟Missing与total1024两次实际default clone counter为0，完整prepare为1。外integration的body0与私有default materialization计数分开报告，不冒称allocator精确计数或Chrome私有unit覆盖。

按最新map row2048，已授权修原compound_defaults双字段预算：MAP_ROW=2048，output conversion余量8192；显式断言第二完整compound copy成本大于这份余量，保持单字段成功、双字段在before-clone tuple Budget拒且body0。最终sdk-native-map-cost-final.log N6、static-compound-chrome-final.log该组Chrome6通过。该fixture修改没有放宽实现。

## 可复制执行命令

```sh
export CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
cargo test --locked --offline -p cell_blueprint_function --test static_author_defaults -- --nocapture
cargo test --locked --offline -p cell_blueprint_function --test compound_defaults -- --nocapture
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
export CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
export WASM_BINDGEN_USE_CHROME=1 WASM_BINDGEN_TEST_TIMEOUT=120
cargo test --locked --offline -p cell_blueprint_function --test static_author_defaults --test compound_defaults --target wasm32-unknown-unknown -- --nocapture
```

实际每条Cargo均显式env传以上路径，沿用现锁定工具链与离线cache。运行未升级依赖。

## 最终SHA256采样

```text
blueprint_function/tests/static_author_defaults.rs
08a2414082c1cb3d5f26875a294e6a664e42b62169bc446765f24e8d993f496f
blueprint_function/tests/compound_defaults.rs
54dba421a5e2421318e6af152f478dc90915b92da816af2e52b652d6fa4a01e7
blueprint_function/src/static_author.rs
0c65dd3d4b6cac788565aa2d211daeca7b446f530e6e36e58efe972079775b9c
blueprint_function/src/typed/raw.rs
270c6a5c3315d2e07e7a0fbdb8a2de7d7cd5f40b6aad689f0d361928e8609a66
blueprint_function/src/typed/mod.rs
5f0ce587a3e07758b58b9a049ba5c05ea9b98b4bb76d5b9e9d8913b59453a48f
blueprint_function/src/typed/invocation.rs
46a58b2e457910c8181366338aa48e4f522c9bcd4db71ddc534a0b323c8d8c40
blueprint_function_macros/src/typed_expand.rs
ae9d5515c324aaebf4af30318558fc3f7f8c812291b0d4d3453c00f807924498
blueprint_function_macros/src/args.rs
c7e4b4c44a16f49862d6e949e55280f93551a186b61cff9c860e10fb3d14ddce
```

## 未验收边界

这里的Guest task body为正式GuestLibrary的直接Rust对照，Chrome为实际浏览器运行SDK/WBT，不是新冻结zero-import typed guest经Native/Web隔离backend执行。没有构建/打包新.cellfn profile、检验最终guest names/section/digest或App GUI作者、导入、Run、保存冷重开。完整LibrarySpec/IDs/digest默认一致已实测，但不据此宣称这些独立门或D2整阶段完成。
