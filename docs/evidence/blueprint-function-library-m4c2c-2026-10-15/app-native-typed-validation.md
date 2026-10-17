# M4C2C：Native App真实typed Task回归

2026-10-15。代码基线HEAD `eec8446750eba9f7e92f9adf925d651a28d0b4fc`，含Root正在实施的Core projection、Runtime typed permit、App typed桥接未提交修改。子代理唯一修改源码 `app/cell_editor/src/application_runtime_host/function_tasks/typed_tests.rs`，Root负责module接线和实现。没有修改其它源码或提交。

## 冻结输入与实际链

测试全部标注 `#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]`；必须显式提供环境变量，缺失/错误文件/不同digest明确失败，不静默跳过、不构造替代guest。

- 实际包：`/Volumes/App/codex/cell/blueprint-function-library/m4c2c/typed.cellfn`
- package digest：`sha256:568d513b9ea4ff8b2fef021a493bd4bd4df530ae2db955f618825447eafb79af`
- 唯一guest digest：`sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470`
- 库/函数：`test.typed/transform`，真实profile `cell.typed.v1`。

链路：完整ZIP/package校验→实际ModuleSection/LibrarySpec→LibraryCatalogEntry完整ExactCallableRef和Wasm publication/pinned LibraryPackageSource→PreparedFunctionLibraries/grant→正式create_call及LibraryType Event参数、三项typed/Integer变量与SetVariable作者节点→compile_definition生成真实LibraryTypeSource与唯一Program TypeTable→Host仅批准同实际catalog完整类型闭包→RunSession冻结resources/library manifest→Owner/Instance→actual Event start/suspend→FunctionTaskHost typed Task/Native Wasmtime→原Runtime permit/ticket/FIFO→正式变量捕获输出。

没有用fake Definition/任意Source取代库来源，没有App直接restore VM，没有compound Scalar override。Event输入使用实际Program表构造合法Samples Array/Record；参数scale仍是本阶段已支持的ScalarValue:Number。

## 验证命令

```sh
env CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home \
  CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build \
  TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp \
  CELL_TYPED_TASK_PACKAGE=/Volumes/App/codex/cell/blueprint-function-library/m4c2c/typed.cellfn \
  cargo test --locked --offline -p cell_editor --lib \
  application_runtime_host::function_tasks::typed_tests -- --ignored --nocapture
```

只用现锁定工具链1.99.0，不升级依赖；复用Root指定cache。单文件rustfmt由 `rustup run 1.99.0 rustfmt --edition 2024 .../typed_tests.rs`执行。

## 最终执行结果

**真实Native App专项7通过、0失败、0ignored，运行1.15秒。** 新增catalog proof生命周期回归后，按上述同一env/--locked/--offline重跑全部组；最终日志 `app-native-typed-proof-final.log`，Cargo exit0。最终源码在本组运行前单文件rustfmt，之后rustfmt --check通过。链接器保留一项macOS `__eh_frame section too large (max 16MB)` warning；本次链接/测试成功，未声称消除此警告。之前6项组 `app-native-typed-final.log` 的6通过记录保留作历史。

| 正式测试 | 结果 |
| --- | --- |
| typed_package_author_compiler_manifest_and_real_app_task_preserve_values | 通过：Samples/Record的count1和255、f32位模式、Color/Vector分量与正零、State Done、i64::MAX、实际完整Library Source |
| typed_real_app_business_range_has_no_success_fallback | 通过：test.typed.range、Business kind、exact callable/source attribution、正式变量保持初值、credits归零 |
| typed_full_fifo_keeps_same_staged_candidate_without_rerunning_guest | 通过：正式idle Handler占FIFO、原ticket/同candidate/stats连续4次不变、释放FIFO后一次typed dispatch交付合法结果 |
| typed_revoked_staged_success_never_writes_author_variables | 通过：冻结成功候选后revoke、Permission/code、没有成功变量写入、不重派发、credits归零 |
| typed_staged_success_with_expired_catalog_proof_fails_original_live_ticket | 通过：真实catalog/provider所有者替换使已批准LibrarySpec的Weak proof自然失效；grant/实例/ticket仍有效，原ticket交付Unavailable cell.wasm.typed_source，原scope没有成功completion，Integer max0，nominal槽读取拒绝，credits/pins/pending归零 |
| typed_owner_retirement_and_stop_refund_peak_only_after_real_backend_retirement | 通过：post-submit caller_peak=37,775,719 bytes，Owner close与Run stop后真实backend lease最后copy_bytes/pins/pending/tasks为0、无完成结果 |
| typed_peak_credit_refusal_finishes_original_ticket_without_starting_backend | 通过：8MiB Run live限制、Budget失败、backend None、正式变量初值、原ticket结束、credits/pending为0 |

## 保留的首次失败与修正证据

1. `app-native-typed-first.log`：测试源码编译E0282，`let arguments`类型推断不足；已在独占文件显式标注NamedValues修正。
2. `app-native-typed-second.log`：真实执行5通过/1失败。FIFO正确变量断言通过，但额外diagnostics使最终无诊断断言失败，未当作通过。
3. `app-native-typed-third.log`：增加完整diagnostic与取消phase/peak trace，仍5通过/1失败。确认原测试用第二个typed事件占FIFO，让两项36MiBcaller峰值竞争Run默认64MiB；第二invocation得到 `cell.wasm.typed_admission: runtime Budget: Bytes copy/control allocation exceeds session budget`。这项资源限制保留，不修改Root实现或放宽budget来掩盖。
4. 测试改为正式空idle作者Event/Handler占FIFO，独立隔离“一个原始typed guest候选在FIFO满时保ticket/credit、不重跑、空出后交付”要求。变更仅独占测试；原失败日志完整保留。staged revoke同样以idle占FIFO。该版6项通过；不据此宣称Run64MiB可以并发执行两个36MiBtyped peaks。
5. Root修复最终接纳InvalidHandle区分后，新增第7项真实catalog proof lifecycle回归，`app-native-typed-proof-final.log` 全组7通过。

## 新增来源批准proof生命周期回归的实际边界

先保真实成功结果staged且ready FIFO满，再用同内容、通过完整LibrarySpec/LibraryCatalogEntry验证的新Arc替换Host的closure.library与PreparedFunctionLibraries各entry.library所有者。包摘要、Source、frozen dispatch reference与active execution grant保持相同。旧LibrarySpec最后strong引用释放后，测试确认旧Weak.upgrade为None；不修改Runtime manifest、不伪造来源、不增加production bypass。

此时receiver Instance仍为live，原HostTaskHandle仍pending。FIFO空出后drain通过原ticket受控失败，验证 `LibraryCallErrorKind::Unavailable`、`cell.wasm.typed_source`、`frozen proof expired`、exact callable和作者SourceLocation。最后旧ticket再次完成被InvalidHandle拒绝，证明原票据已被受控失败消费，不是永远挂起；原invocation scope未进入成功TaskCompletion，最大值capture保持0，Host dispatch一次，pending/retained/copy/pins清零。

proof失效后，Samples/State名义槽的正式session.variable查询本身必须InvalidHandle，因此不能合法直接比较其存储值。测试明确断言该读取拒绝，并以真实Integer capture和原scope无成功completion验证没有成功发布；没有内部peek或绕过授权来读取nominal正文。

测试检查Samples两条Record、count1/255、f32算术后的widened bits/+0，Color binary32/+0、Vector binary64/+0、State Done和i64::MAX；业务失败后result空/maximum0，不回退成功。FIFO检查同staged candidate、原ticket、同bytes stats与无Host重派发；撤销staged成功不写变量且报告Permission。低8MiB live budget明确backend None，Host calls=1表示进入Host dispatch，不能当作guest业务执行。

取消测试使用短transform，最终两项trace均 `observed_running=false`，实际覆盖post-submit queued/preparation取消竞态及>=36MiBcaller峰值、最后credit/pins/pending归零；不宣称已观察到App确定running停点。确定running fault guest/Native backend lease验证由Root单独负责，不能混同本组链路。

## 边界

本组为真实Native App Host桥接与Runtime执行证据，没有启动Editor GUI，没有浏览器/Web App执行，没有ProjectSession作品GUI导入/保存/冷重开。作者compiler与Runtime正式包/Source链已经实跑，但不据此宣称M4D compound default/parameter/override或GUI闭环完成。
