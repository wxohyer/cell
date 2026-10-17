# M4B 公开转发收尾源码审计

基线 `d5d42afd03b013364614c153cf96de14aa63f6fd`，路径 `/Volumes/App/worktrees/09ff/Cell`，分支 `codex/blueprint-function-library`。无提交。

## 来源与作者权威

- `frontend/blueprint/src/slot_inspector.rs:59` 的 `from_public_signature` 先校验完整实际签名，只按真实 input/output 端口出现的 `ImportedLibraryType { import, library, .. }` 关联完整 `LibraryImport`。相同 input/output 不重复加入 descriptor，不按裸 TypeId、库名、installed 状态或伪造 outer 推断来源；嵌套子声明由同一 descriptor 继承完整来源。
- `editor/blueprint/src/typed_compiler.rs:250` 的公开 literal 编译仅在实际签名端口证明 `(outer, library)` 时使用该签名的完整 type_contract 和已核验 library_type_sources。其它 ImportedLibraryType 仍要求 caller 的冻结类型上下文。Array/Struct/Enum 每层核验完整 TypeKey；错误 outer/library/variant/body 明确拒绝。
- `editor/blueprint/src/program_compiler.rs:1598` 的规范化只提升实际 code source 同 project/asset/definition 的 floating reference_owner pin；已有错误 pin 拒绝。foreign owner/pin 保留并接受后续实际来源比较。
- `frontend/blueprint/src/slot_library_type_tests.rs:228` 从真实 provider→forward Definition 公共 Property 生成签名，检查 Array→Record→Enum 默认值、受约束选择、取消、一次确认请求、错误 outer/library/variant。Draft 与确认均不写 readonly Definition；现有 SlotRequest/Command 通路保持作者所有权。
- `app/cell_editor/src/run_compile/shared_library_type_tests.rs:304` 使用真实 SavedPublished Library 字节与 Shared 端点读取，验证声明 owner 是 provider code，foreign floating/pinned 来源不被端点改写，错误 asset/definition/pin 拒绝，编译实际 InstanceBindingPlan。
- 同文件 `:448` 创建实际 Provider/Forward ResourceInstance，使用 ApplicationRuntimeHost / ApplicationRun 进行组合安装；断言公开构造值进入实际 Forward child VM 变量，诊断为空，stop 后 owner 完全退役。该证据超出单独 literal 编译，但不表示 typed SDK guest 或 GUI 验收。

## 当前验证

| 门禁 | 结果 | 日志 |
| --- | --- | --- |
| Editor Native all-targets + memory-first-authoring | 254 passed / 0 failed / 3 ignored | native-closeout-final.log |
| Editor 实际 headless Chrome（run_in_browser） | 8 passed / 0 failed / 0 ignored | chrome-closeout-final.log |
| Frontend Native all-targets | 271 passed / 0 failed / 2 ignored | ../frontend/frontend-closeout-second.log |
| Editor + Frontend wasm all-targets check | 通过 | wasm-closeout-final.log |
| App 实际 Shared reader / plan / CompositeHost | 3 passed / 0 failed / 0 ignored | root-regression/shared-closeout-final.log |
| Docs / scoped fmt / diff check | 651 Markdown 通过；fmt/diff通过 | docs-closeout.log / fmt-closeout.log / diff-closeout.log |

每个 Cargo 显式使用共享 CARGO_HOME、CARGO_TARGET_DIR、TMPDIR、`--locked --offline`。Chrome 使用指定 wasm-bindgen-test-runner、CHROMEDRIVER、WASM_BINDGEN_USE_CHROME=1、120 秒超时。此前新 Frontend 测试出现一次 typed slot fixture 编译失败与一次跨 Project fixture 拒绝，均保留日志并修正真实身份，最终完整门禁重新通过。

## 文件所有权与限制

本代理独占 Editor、Frontend 两个 Slot 文件、App 新回归文件；未修改父代理 App/root 生产、Core/Runtime、Definition 或 SDK。当前冻结 SDK12 / Definition17 SHA256 逐项复核，0差异。Editor / Frontend receipt 记录当前源码 SHA256 和日志摘要；App 新回归 SHA256 在 Editor receipt。

Frontend 没有添加 browser dev dependency，本次 Frontend 的 wasm 证据是全目标编译；实际 Chrome8 属于同源 Editor 回归。Native/Web GUI 的新 typed library 导入、作者、连线、运行、保存重开尚未验收，M4C typed SDK/profile/guest 未启用。注入 Builtin bounded 静态合同不替代这些门禁；Root 完整 workspace/App 验证另由父代理报告。
