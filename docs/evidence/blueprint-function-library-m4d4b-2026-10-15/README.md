# M4D4B 函数库 Inspector：复合值 Draft 与原字段队列

2026-10-15。基线 `054a5c511a0a64316e246d6e7a363bc82100b33a`。
本目录是提交前证据；已并入最终 Editor、前端及同封口 guest Native/Chrome 门禁，尚未做
阶段提交后的源码核对。当前状态、原始文件及摘要分别见 [receipt](receipt.json)、
[manifest](manifest.json) 和 [13 文件源码快照](source-sha256.json)。

## 当前结果和范围

函数库 Record、List、tag Enum、Color 和 Vector 字段现在使用已有的有界 Slot 表单形成
Inspector 本地 Draft。路径来自实际声明，保留完整库导入地址及稳定 FieldId/VariantId；
parameter-only Named 类型没有默认值时，只在打开表单后生成本地建议，不自动写入作品。
取消不发作品命令，确认复用原 revision-bound `SetProperty` 队列；Reset 清除显式覆盖，
不把缺省值制造成零、false 或空复合值。标量编辑仍保留既有控件和语义。

[schema](../../../editor/blueprint/src/inspector_schema.rs) 从实际 Definition、节点、库导入和
稳定字段解析候选。合同默认值使用库内 Named 地址，作品覆盖使用当前 owning import 的
LibraryType 地址；验证后才复制、归一和限定地址，不授予 Runtime Source 或安装权限。
[Views 提交入口](../../../frontend/blueprint/src/blueprint_surface.rs) 在完整原 context、
metadata、选择及可编辑门下进入原 `queue_field`，返回的候选是确认后的规范值，
不是 Project 已完成写入的 Applied 回执。

[新 wrapper](../../../frontend/blueprint/src/inspector_library_value.rs) 在静态 row owner
路由前接收动态表单事件。路径/叶值/增删元素只修改 Slot Draft，apply/reset/cancel 由
wrapper 截获，不派发 `behavior.slot_*` 请求。另一行编辑或 Reset 不能丢弃未确认草稿；
busy、拒绝、revision 冲突保持原 lease，只有显式取消/新建才绑定新 lease。临时 context
缺失隐藏 Modal 并保留 retained 控件与草稿，已派发表单的取消不取消 Views 中的原命令。
Reset 的完成以实际 override 消失为准，回退后的 merged 默认值不被误判成失败。

Number32 叶值显示最短 f32 文本，确认候选仍保留规范 bits；普通 binary64 与 Vector 不
套用 f32 显示舍入。有限 HDR 和负 Color/Vector 分量不 clamp，库值确认归一正零。

## 已核对的执行证据

| 门 | 实际结果 | 原始日志副本 |
| --- | --- | --- |
| EUI/LFS 环境检查 | `failures=[]` | [environment](frontend-environment.log.txt) |
| Native Inspector rows | 33 通过、0 失败、0 ignored；225 filtered；6.98s | [Native rows](frontend-inspector-native-second.log.txt) |
| Native 数字展示 | 4 通过、0 失败、0 ignored；254 filtered；6.83s | [Native numeric](frontend-numeric-native-first.log.txt) |
| 实际 headless Chrome | 9 通过、0 失败、0 ignored、0 filtered；2.99s | [Chrome](frontend-chrome-first.log.txt) |
| Native 测试列表 | 258 项，仅列举，不计为执行通过 | [list](frontend-test-list.log.txt) |

33 项包含新 compound 5 项、原 library 6 项、color 5 项及其他 rows 17 项；数字展示
4 项与这 33 项分开执行。Chrome 注册并实际执行同一 compound 5 项和数字展示 4 项，
日志明确包含 `Running headless tests in Chrome`、`running 9 tests` 和最终结果，
没有将 wasm 构建或 Native 37 项冒充全部浏览器测试。

[compound 5 项](../../../frontend/blueprint/src/inspector_compound_tests.rs) 沿真实
`fixture_for`、retained 控件 UIAction、metadata、`create_call` 和 Views 队列覆盖：

- Record 输入内的 List/Enum 路径、稳定成员身份、f32 `0.1` 规范候选、Color/Vector
  正零 bits 与有限 HDR 分量；Draft 零队列，确认一次精确字段 `SetProperty`。
- parameter-only Enum 无默认的建议、取消、确认和 Reset 后恢复 absence，重复 Reset
  不制造零值或额外命令。
- 另一行打开保护、busy、终端拒绝及同目标 revision 冲突保留候选和原 lease，不自动
  rebase；取消后可重新建立新 lease。
- 同步 dispatch 接收后关闭 Modal、临时 context 交接、迟到的正式 reducer 投影交付及
  pending 退休；不重复派发、不把 submission acknowledgment 称为 Applied。
- 迟项越界、非有限 Color/Vector 及同形 foreign import 候选原子拒绝，投影不变，
  修复叶值后一次确认完整值。

[数字展示 4 项](../../../frontend/blueprint/src/slot_numeric_presentation_tests.rs) 覆盖
Record/Array 的实际 Number32 声明宽度、最短显示不改规范 bits、普通 binary64/Vector
完整精度、反复路径选择无请求，以及录入/取消只影响 Draft。

这些测试使用真实 retained 控件和正式字段 reducer 进行 Host 交付建模；库描述 fixture
不证明实现已安装，也没有在这五项里运行真实 ProjectSession、guest、窗口或保存冷重开。
先前 D3/D4A 的 Command/保存证据与本阶段前端交互证据分开记录。

## 原始失败和修复边界

原失败副本保留，未覆盖为通过日志：

1. [最初 check](check-first.log.txt) 有三处 `FieldEditorKind::AuthorValue` match 未穷尽。
   Root 补齐实际展示分支后，最终 Native 和 Chrome 均完成编译与执行。
2. [首轮测试编译](frontend-compile-first.log.txt) 在 fixture 把
   `Option<LibraryImportId>` 直接传给 `PinType::LibraryType.import`，报 E0308。
   fixture 改为明确要求 `create_call` 绑定真实 import，没有制造替代来源。
3. [首次 Inspector](frontend-inspector-native-first.log.txt) 为 32/33；唯一失败来自
   late-delivery fixture 在 context handoff 前缺少同步 submission acknowledgment。
   [正式 App 入口](../../../app/cell_editor/src/ui/blueprint.rs) 的
   `apply_blueprint_action` 在 `apply_blueprint_edit` 返回后立即调用
   `move_submission_result`，随后才 `apply_project_outcome`；中间没有 poll/yield。
   fixture 现在先确认 accepted dispatch，再关闭表单/交接 context，最后通过正式
   `apply_override` 和作者 snapshot 交付建模迟到 Applied。原 pending 保留断言仍在，
   没有改生产回执状态机或把未派发草稿冒充已接受的命令。

## 只读审计的解释

[schema-review](schema-review.md) 是原样保留的只读审计，不是执行日志。其 7 文件
source receipt 只表示当时审计的只读快照，不能替代本阶段 13 文件源码快照。
审计提到的无关 override clone 放大问题已关闭；
`editor/blueprint/src/function_library.rs` 不在本阶段源码修改清单中。

原审计第 3 节把“已连接 input”与 Readonly 展示门并列的表述不准确：连接输入仍可编辑
断线后的 fallback，Readonly/拒绝来自 actual spec/editor、原 context、busy/read-only
等实际门，连接本身不把字段变为只读。原 library 的 connected-input 回归在上述
Native 33 项内通过。保留审计历史，不依据这处文字修改生产语义。

有界字段/树验证不等于整个 GUI 的精确总 heap 上限；本阶段没有 allocator 峰值测量。
取消、一次排队及候选不变的断言也不替代实际项目事务、历史或磁盘冷重开。

## 源码快照与待补门

[source-sha256](source-sha256.json) 只列指定 D4B 的 13 个文件：Editor schema/README，
frontend Cargo/README、Views/rows/color/Slot/new wrapper/new tests/numeric tests/XML，
以及 Cargo.lock。按路径排序的 `sha256 + 两空格 + path + 换行` 聚合 SHA256 为：

```text
c2e71d06cdbc85b6fe61b95c2e6415caadf949e7ff1309f647e2569582781aca
```

D4B 的 Cargo.lock 变更给 frontend 本地包增加已有 workspace `wasm-bindgen-test` 依赖边。
当前快照按现有完整文件取 SHA，可能包含并行阶段依赖边；不将完整锁文件归为 D4B 独占变更。
并行 M5 的 App、Project、producer 与其测试不纳入这份阶段源码清单。
本证据来自授权共享工作树和共享 target，不声称整个 workspace 处于干净、纯阶段提交。
Root 提交后还需核对这 13 文件的提交内容；当前 `phase_commit` 为 null。

本次已并入 Root 最终门禁和下述封口发行身份。当前 App 修复后的 Native 包和 Web 构建
证据，以及真实 Native Query、Draft/确认/UndoRedo 证据见
[D4C Query 修复](../blueprint-function-library-m4d4c-query-2026-10-15/README.md)。
Native/Web已完成的GUI作者/运行/重开门见后续D4D；视觉/焦点及其它未列覆盖仍按各自范围验收；
M5 全量 App、发行、离线、故障与性能门单独关闭，不以本目录自动化或包构建通过替代。

[早期草稿自检](draft-validation.log.txt) 是历史记录；本次刷新另见
[当前证据自检](evidence-verification.json)，核对源码/原件/副本哈希、JSON及相对链接。
本次没有运行 Cargo；完整 `check_docs.py` 会调用 Cargo metadata，留给 Root 的最终文档门。

## 复跑配方

以下给出同环境的复跑配方；Chrome 原始日志没有内嵌完整 shell command，因此不把这段
配方称为原命令转录。日志与原件 SHA256 对照在 manifest 中，复制时仅删除末尾空白行，
保留所有诊断正文。

```bash
export CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
cargo test --locked --offline -p blueprint_editor_frontend --lib inspector_rows::
cargo test --locked --offline -p blueprint_editor_frontend --lib slot_inspector::numeric_presentation_tests::

export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
export CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
export WASM_BINDGEN_USE_CHROME=1
export WASM_BINDGEN_TEST_TIMEOUT=120
cargo test --locked --offline -p blueprint_editor_frontend --lib --target wasm32-unknown-unknown
```

## 最终门禁增补（2026-10-15）

[八项 exit0 汇总](final-gates.stdout.txt)与[准确命令记录](final-gate-commands.json)
保留原配方和原日志。Editor Bytes1、作者命令4及复合作者3、Native compound5、
实际 Chrome9 均通过；Chrome 最终耗时2.60s。额外通过向量重新生成、Native typed
probe、Web release validator构建与 Native buffer性能probe构建。构建probe不等于性能门通过。
最初 Editor Bytes fixture 的 generic-path 编译失败也保留于
[历史日志](editor-bytes-native-generic-fixture-first.log.txt)，最终 Bytes1 通过没有覆盖它。

| 最终门 | 证据 |
| --- | --- |
| Editor Bytes1 | [日志](editor-bytes-native-final.log.txt) |
| Editor author4 + compound3 | [日志](editor-library-author-native-final.log.txt) |
| Native compound5 | [日志](frontend-compound-native-final.log.txt) |
| 实际 Chrome compound5 + numeric4 | [日志](frontend-chrome-final.log.txt) |
| 同封口 typed guest Native9 | [报告](native-typed-release-final.json)、[日志](native-typed-release-final.log.txt) |
| 同封口 typed guest Chrome9 | [报告](web-typed-release-final.json) |
| 重新生成向量 | [日志](vectors-fresh-final.log.txt)、[原始向量](vectors-fresh.json)、[准确模块plan](release-probe-vectors.json) |

封口[receipt](release-seal.json)的 module digest 为
`sha256:5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22`，
704190 bytes；package digest 为
`sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f`。
Native/Chrome报告的9个case均pass且使用该digest；宿主拒绝、业务错误case按预期判定通过，
不表示9个均产生成功输出。Web最终统计active/queued/preparing/staging/input/output
transport均归零；lifecycle数组为空，不据此宣称取消/超时生命周期已覆盖。

源码SHA刷新读取时 HEAD为 `6a176cdc10e558e04b018aacc23a8a84ebd76c47`，仍是共享dirty
工作树。此读取快照不能反向证明每项历史编译输入完全相同；原基线和历史失败均保留。

## GUI后续状态（D4D）

[实际GUI补充证据](../blueprint-function-library-m4d4d-gui-2026-10-15/README.md)
已补Native作者确认/运行/冷重开完整snapshot相等及新会话重新授权复跑；Web完成
正式包导入、GUI编辑、未授权拒绝及批准后实际caption输出。此前“仍待GUI”的表述
是当时范围，以上已完成项目由D4D更新。Web后续冷reload、同项目重开后的caption保持、
新会话重新授权复跑均已有D4D可见证据（无Web全snapshot比较）；本阶段测试/Query本身不扩称完整里程碑验收。
