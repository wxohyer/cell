# M4D4C 公开复合 constructor 查询与 GUI 表单防御修复

2026-10-15，读取/实现基线 HEAD `9dbdc9d584386bd74830e20d977b963b2058289a`，共享工作区含 Root 的其它 M5 修改。仅本报告列出的5项源码/README属于本代理本轮；没有提交，没有修改其它生产文件、manifest或依赖。Root 授予的 Cargo 窗口已在最终 App 5项通过后释放。

## 结果与实际影响

两个正式 QA UI 已在修复前通过当前 Native 唯一 ProjectSession 创建并 Save，详情见 `ui-constructor-gui-recipe.md` F节。正式实际 scoped Query 证明 PublicCtorInstance 合同为62679B，因原16KiB策略返回ui.omitted。原始 `formal-preparation/42-parent-exact-form-contract-wait.reply.json` 和最初 prepare/apply conflict/busy 原件全部保留，未覆盖。

本轮修复后，`ui.resource_contract` / `ui.constructor_exports` 保留完整操作合同；超过正式预算显式 `ProjectErrorCode::BudgetExceeded`，不再用展示摘要改变“是否有公开属性”的含义。直接复用 `cell_project::DOMAIN_QUERY_MAX_BYTES` 的2MiB，无新增更宽预算；完整Project query继续执行schema+node余量、分页与响应总2MiB限制。`behavior.attachment_record`、`ui.attachment`、`ui.resource_instance` 的16KiB展示摘要保持，unit边界在两端验证。

App资源表单只接受version1及完整三字段合同（schema_version/constructor_exports/public_slots）。omitted、错误shape、缺字段、畸形exports、超预算均报可见错误；错误路径清掉verified/exports/properties，并将constructor panel替换为错误Label，不能显示成已验证的空接口。实际ResourceInstance若缺contract也拒绝，普通本地builtin容器无引用合同仍合法。现有query_json深度/节点数/文本限制、各列表1024项限制保持。

沿现成UiProjectAdapter、ProjectDomainQuery、actual public signature、SlotTypes/SlotInspector与Project constructor setter处理；没有另一套来源、类型表或作者正文/adapter，没有扩大执行权限。

## 变更和验证映射

- `editor/ui/src/project_adapter.rs`：两个操作合同完整有界返回；私有预算回归验证超2MiB显式拒绝、64KiB合同完整、其它三类展示仍摘要。
- `editor/ui/tests/constructor_contract_query.rs`：冻结9155包原始LibrarySpec声明，Settings/Samples默认逐层LibraryType限定；实际MemoryStorage ProjectSession注册正式UiProjectAdapter，经正式内容Command保存child、正式resource_instance_create建立parent，然后沿与App相同scope/limit1查询返回超过16KiB的完整合同。actualsignature包含actualchild/declarationsource/required_library_types，取其签名执行正式constructor setter，history+1且f32规范，child声明字节不变。
- 测试中的库声明无package_source/guest安装和执行grant，明确是保存在真实UI中的库**声明**，不声称VM或guest成功。真实已导入包/actualsource product fixture仍是修复前创建的Native QA资产。
- `app/cell_editor/src/ui/ui_resource_author.rs`：实际合同消费者严格解码和可见错误；新 `ui_constructor_contract_tests.rs` 用同冻结声明经正式UI adapter生成actualsignature，超16KiB双Property解析成真实SlotTypes/SlotInspector，Draft输入不发请求、取消不发请求且恢复original、确认产生一个候选请求，再编码为现成constructor DTO。另测omitted/缺失/畸形/超预算不可当空exports。该focused表单测试不宣称真实产品窗口GUI已经操作过。
- `editor/ui/README.md`：说明操作合同预算与展示摘要、App错误边界。

## 最终结果

| 门 | 实际结果 | 原始日志 |
|---|---|---|
| UI既有compound5+forwarded1+新增完整query1 Native | 7通过，0failed/ignored；各组1.78s/0.23s/0.37s | `constructor-contract-ui-native-final.log` |
| 同7项实际Chrome | 7通过，0failed/ignored；6.05s/0.65s/0.89s；明确headless Chrome URL | `constructor-contract-ui-chrome-final.log` |
| UI完整合同预算/旧摘要策略 Native | 1通过，0failed/ignored，0.12s | `constructor-contract-budget-native.log` |
| 同预算测试实际Chrome | 1通过，0failed/ignored，0.16s；明确headless Chrome URL | `constructor-contract-budget-actual-chrome.log` |
| App `ui_resource_author` focused Native | 5通过，0failed/ignored，12.88s | `constructor-contract-app-native-final.log` |
| 文档 | 694份Markdown通过 | `check-docs-final.log` |
| 所有本代理Rust文件rustfmt --check + owned diff --check | 通过 | 本次工具输出；命令如下 |
| 构建环境/LFS | check_environment failures=[] | `environment.json` |

App5项含新增消费者/复合SlotInspector2项、原metadata/geometry2项、原真实App/EUI+Project Command资源创建/公开Number constructor Draft、冲突保护、一次确认、reset、Undo/Redo1项。自动化EUI意图不等于本次compound真实产品窗口截图。

保留的首次错误未冒充通过：新fixture先有parameter/port异型和Named tuple写法编译错误，修正测试代码；App第一次因未直接依赖blueprint_definition的import编译错误，改为现有blueprint_editor正式reexport；下一次误用文件名filter跑到0tests，后用ui_resource_author正确过滤执行5项。早期budget wasm单元没有run_in_browser配置，只当wasm执行，不当Chrome；已加明确browser配置并实际重跑，最终有headless Chrome证据。没有回滚Root源码、放宽结果或替换失败日志。

保留已有Project dead_code warnings、App大型测试链接compact unwind warning、Chrome wasm初始化deprecated-parameters提示；最终所有命令exit0，未改其它owner文件消除这些warning。

## 实际命令

所有Cargo均使用：

```sh
CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
```

最终Native目标：

```sh
cargo test --locked --offline -p ui_editor --test constructor_compound_authoring --test constructor_forwarded_authoring --test constructor_contract_query -- --nocapture
cargo test --locked --offline -p ui_editor --lib constructor_query_budget_tests -- --nocapture
cargo test --locked --offline -p cell_editor --lib ui_resource_author -- --nocapture
```

UI同组Chrome另加 `--target wasm32-unknown-unknown` 并使用：

```sh
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
WASM_BINDGEN_USE_CHROME=1
WASM_BINDGEN_TEST_TIMEOUT=120
```

```sh
rustfmt --check --edition 2024 editor/ui/src/project_adapter.rs editor/ui/tests/constructor_contract_query.rs app/cell_editor/src/ui/ui_resource_author.rs app/cell_editor/src/ui/ui_constructor_contract_tests.rs
git diff --check -- editor/ui/src/project_adapter.rs editor/ui/tests/constructor_contract_query.rs editor/ui/README.md app/cell_editor/src/ui/ui_resource_author.rs app/cell_editor/src/ui/ui_constructor_contract_tests.rs
python3 scripts/check_docs.py
```

## Root接手与未验证

本轮修复开始后没有继续任何Native QA作者命令、Bridge view/preview.perform、CUA或窗口操作；没有重建/替换Native/Web bundle。当前PID78268旧Native仍可能显示原ui.omitted结果，不能用旧进程否定新源码，也不能将新自动化通过当作新bundle GUI通过。

Root可重建Native/Web，打开已有 `Typed Constructor Host.eui`（asset:01a13d83-b428-7721-82b1-d5016fdf9ea6），层级选 `PublicCtorInstance`（uinode:01a13d83-b679-7fa3-aaeb-d0a07b58c0e8），打开“UI资源组合”，等待actualsource合同读取。应出现Settings/Samples两个entry。按配方C节完成真实GUI五字段/Array、Draft/cancel/confirm、保存退出冷重开。子UI `Typed Constructor Component.eui` 为asset:01a13d80-335c-7851-b5bb-d7a1cbc4b381，仍有actualLibraryImport及真实保存默认。无override首屏采用合法建议值，不保证展示child原default。

本轮不声明：真实产品compound GUI编辑、Native磁盘冷重开、Web产品窗口、guest/Runtime执行、M4D4C/M5整体完成。以上由Root在新bundle单独验收。

## 最终文件SHA-256

| 文件 | SHA-256 |
|---|---|
| `editor/ui/src/project_adapter.rs` | `1fdd38e649ee765e0769d777c1712e1b50d2317fd7224dd8b69359cf1d16144b` |
| `editor/ui/tests/constructor_contract_query.rs` | `a7c1f71a2373ed331469ff780612f08b6837b613f60e4fc4f5ceafbd6aef38fb` |
| `editor/ui/README.md` | `edb82dc21e86631985e73c08344201f308b64c18a31832c81b4c7b2bdeedbb69` |
| `app/cell_editor/src/ui/ui_resource_author.rs` | `9fca1359d97d7c1ee5a726927b1f55fb4402eae4c0b4f22f6b11785ec8a2ad11` |
| `app/cell_editor/src/ui/ui_constructor_contract_tests.rs` | `c1b54520f3b728ac1c329fca39756444a4415b422925e19e12bf6fe8905c151a` |

原始log/source大小及SHA-256另存 `ui-constructor-contract-validation-manifest.json`；修复前正式QA准备manifest和63KiB omitted证据保持原件。
