# 文档格式统一重置为 1.0

## 范围与基线

- 日期：2026-11-06。
- 源码基线：`ef8b2f8a1fa43440892b70797295d5178770964d`。
- 用户已确认：项目容器、领域作者文档及其关联持久化格式全部重置为 1.0，wire 保留整数 `1`，以当前完整格式作为初始 1.0，删除全部旧格式兼容代码、迁移／能力协商／升级回退 API 与实现，不保留退役壳；相关测试确认通过后独立提交。
- 生成物目录：`/Volumes/App/codex/cell-format-reset-20261106`。

当前映射与严格校验边界见[格式基线](../architecture/format-baseline.md)，兼容政策见
[ADR-0035](../adr/0035-single-project-format-baseline.md)。
全部已登记 family 的当前版本为整数 `1`；Reference、SemanticDiff、UI runtime、
Blueprint standalone descriptor／NodeInsert／working schema 与 WAL schema／magic 同步重置。
作者 revision、发布 generation、命令 sequence、项目／函数库发布版本及 Host ABI 保留各自语义。

## 实现与材料保护

各 reader／writer 使用同一当前基线，保留当前完整数据结构、必填身份、来源／birth、
未知字段拒绝、资源预算、权限、完整 Diff 和保存恢复不变量。Blueprint 与 UI／Scene／
Prefab embedded working schema 的标识切换到对应 `.v1`，WAL 物理 magic 为 `CELLWAL1`。
同一整数版本不能代替这些独立身份与结构检查，也不使旧同名版本布局自动合法。

旧格式兼容 reader、P1 迁移计划／执行／查询／恢复、capability 协商与升级回退 API
及实现全部移除，相应旧迁移 family 不再作为当前格式登记。Reference 只读取当前
Bootstrap／HEAD 选中的对象，未引用的旧迁移残留不作 reader 或恢复输入。原项目、
意图、终态与 journal 保留原字节；不自动转换、不覆盖为空项目、不批量改写或删除
旧课件或 QA 数据。本轮验证使用受控任务目录内的新建材料。

职责沿用原分层：领域 codec／Adapter 拥有正文、增量及语义校验；ProjectSession 拥有
接受状态、历史、精确 Saved 与恢复；Storage 只处理路径和字节。版本重置不新增具体
节点、业务函数库或存储后端特判，不扩大领域能力或容量承诺。

## 本轮验证

以下结果来自删除兼容实现后的最终源码。生成物与原始日志均位于
`/Volumes/App/codex/cell-format-reset-20261106`，汇总为
`logs/final-test-summary.json`。命令使用 `--locked`，专用 `CARGO_TARGET_DIR` 与
`TMPDIR` 指向该任务目录；未更改工具链、Cargo.lock 或第三方依赖。

| 类别 | 最终结果与原始日志 |
| --- | --- |
| 环境与 LFS | 958 项资源全部实体化、0 缺失；`logs/environment-after-checkout.log` |
| 格式登记与拒绝检查 | `check_format_baseline.py --check --self-test` 通过：136 family、115 header；explicit binding 12 项、portable enum parameter 43 项、registry 45 组负例；`logs/format-clean-self-test.log` |
| 最终补充检查 | `test_format_initial_baseline.py` 6 项通过，含 25 个禁止兼容入口的变异负例；binary constant 1 项通过，最终 `--check` 再核通过；`logs/format-initial-policy-tests.log`、`logs/format-clean-binary-tests.log`、`logs/format-final-check.log` |
| 基础 codec | Semantic 15、UI 13、DB 53，共 81 passed / 0 failed；`logs/initial-base-codecs.log` |
| Blueprint 当前格式与增量 | format/factory 9、NodeInsert 9、LocalNodeDelete 8、WirePatch 14、PinShape 13，共 53 passed / 0 failed；`logs/initial-blueprint-baseline.log` 及 `logs/initial-{node-insert,node-delete,wire-patch,pin-shape}.log` |
| Project 当前格式与恢复 | 正式 Reference 初始格式、旧版本/旧字段拒绝、历史 codec/WAL、opaque root 共 42 项；Reference 格式模块 215 项；普通 publication 故障恢复 15 项。合计 272 passed / 0 failed；`logs/initial-project-tests.log`、`logs/initial-reference-format.log`、`logs/initial-publication-recovery-tests.log` |
| 领域消费者 | Scene 93、UI 150、UI frontend 203，共 446 passed / 0 failed / 2 ignored；`logs/initial-domain-tests.log` |
| CLI | 实际库目标参数测试 19 passed / 0 failed，包含被删除格式命令的拒绝；编译后的 CLI 执行 `project format plan` 返回 `invalid_request`、退出码 2；`logs/initial-cli-parser-tests.log`、`logs/initial-cli-removed-command.log` |
| Native 真实生命周期 | 接线 Undo/保存重开/Redo 1 项、节点身份恢复 2 项、真实外部 SDK 保存及新 OS 进程冷开 1 项，共 4 passed / 0 failed；`logs/initial-native-{wire-lifecycle,node-identity,sdk-new-process}.log` |
| Native 编译/构建 | Core/Editor 消费方检查通过；Editor/CLI 含 `read-scale-benchmark` 检查通过；正式 Desktop/CLI binary 构建通过；`logs/initial-core-check.log`、`logs/initial-app-cli-check.log`、`logs/initial-native-app-build.log` |
| wasm | Web Editor 含 `read-scale-benchmark` 检查通过，覆盖共享 Core、领域与 GUI 组合；`logs/initial-editor-wasm-check.log` |
| 真实 Chrome | 历史对象 9、Sequence WAL 14，共 23 passed / 0 failed；runner 0.2.128 与 Cargo.lock 匹配，Chrome/Driver 主版本 156 匹配；`logs/initial-browser-codec-tests.log` |
| Native GUI | 实际启动任务应用，检查文件菜单，确认不存在格式升级/迁移/回退入口；保存窗口截图 `initial-editor-window.png`、菜单 AX 证据 `logs/initial-gui-file-menu.txt`。启动使用 `CELL_USER_DATA_PATH` 与独立 automation 目录；进程清理详情见 `logs/initial-gui-cleanup.txt` |
| 文档与代码边界 | `check_docs` 通过（1026 Markdown）；`workspace_dependencies.py --check` 通过；95 个当前已改 Rust 文件 rustfmt 检查通过，`git diff --check` 通过；`logs/initial-docs-check.log`、`logs/initial-dependencies-check.log`、`logs/initial-changed-rustfmt.log` |

Native 以上各门共 875 次测试执行通过，2 项显式 ignored，另有真实 Chrome 23 次执行
通过。它们按门分别记录，部分 codec 在 Native/Web 复用同组案例，不把平台复跑算作
独立语义覆盖。忽略项是 retained RawBody 成本观察和 Release 拖动性能验收，均非初始
格式正确性门。GUI 本轮范围为启动、窗口呈现与文件菜单；作品编辑和持久化生命周期
使用上表正式 Command / Provider 用例。

主要可复跑命令如下；完整参数、任务路径与子进程日志保留在上述日志中：

```bash
python3 scripts/check_format_baseline.py --check --self-test
python3 scripts/test_format_initial_baseline.py
python3 scripts/test_format_binary_constant.py
cargo test --locked -p cell_project --features memory-first-authoring \
  --test initial_format_qa --test format_baseline --test history_objects_codec \
  --test history_payloads_codec --test history_sequence_wal --test p1_root_qa
cargo test --locked -p cell_project --features memory-first-authoring \
  --lib reference_format:: -- --test-threads=1
cargo test --locked -p cell_project --features memory-first-authoring \
  --lib publication::tests -- --test-threads=1
cargo test --locked -p ui_editor -p scene_editor -p ui_editor_frontend \
  --features cell_project/memory-first-authoring --lib -- --test-threads=1
cargo test --locked -p cell_editor_cli --lib args::tests -- --test-threads=1
cargo check --locked -p cell_editor -p cell_editor_cli --features cell_editor/read-scale-benchmark
cargo check --locked -p cell_editor --features read-scale-benchmark --target wasm32-unknown-unknown
```

真实 Chrome 入口使用 `history_objects_codec` 和 `history_sequence_wal`，设置匹配的
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER`、`CHROMEDRIVER` 及本任务
`webdriver.json`。Native opt-in 的产物根通过 `CELL_FORMAT_QA_ROOT`、
`CELL_GENERIC_SDK_ROOT`、`CELL_WIRE_QA_ROOT` 和 `CELL_NODE_INSERT_QA_ROOT` 指定；
SDK 归档直接使用仓库受跟踪 fixture，不依赖旧任务目录中的生成归档。

## 基线问题与最终复验边界

删除兼容代码之前的中间候选曾执行基础包、领域包、Native 新进程、真实 Chrome 和
wasm 检查；这些结果用于定位修改影响，删除完成后必须按最终源码重新验证，不计入
最终通过数。旧迁移退役入口回归将随 API 移除，不保留为当前产品验证。

已有未修改文件使全 workspace `cargo fmt --all -- --check` 在 15 个文件失败；不得以
本次受影响文件格式通过冒充该全库门通过。Blueprint 广域测试的 29 个同名失败已在源码
基线复现；中间候选广域 32 个失败中的 2 个规模用例尚未完成基线对照，不能归为既有问题。
最终 PinShape 串行 13 项与相关格式门均通过，结果见上表。

较宽的中间 Reference 测试诊断中，一个旧 Session 创建夹具失败已在基线复现；两个
依赖读序的 Saved 故障注入断言在基线和当前候选独立进程中均通过。原中间广域进程
在用户要求物理删除兼容代码后中止，记录见
`logs/pre-removal-wide-reference-status.json`，不作为最终收据。额外 G2 扩展创建探针
曾因现有 staging 预算拒绝，未扩大预算或将该探针记为通过；最终真实外部 SDK 的
导入、作者编辑、保存与新进程冷开门已单独通过。

CLI 使用 Native 入口验收。探索性的 CLI wasm 组合因 Native-only automation/delivery
符号不适用于该目标而失败，原始错误见 `logs/initial-wasm-check.log`；正确 Web 入口
Editor 的 wasm 检查随后通过。二进制目标不含 CLI 参数单测，最终改跑实际库目标的
19 项测试；未将零匹配或中间失败计入通过数。本轮未声明全 workspace/all-targets、
完整 GUI 作品编辑、GPU 性能或上述 ignored 性能门通过。

## 提交边界

本次修改作为单独的格式基线重置提交，提交前确认全部相关检查与测试的真实结果；
任何环境限制或未验证项据实记录。旧历史证据与其格式版本保留，不回写为新候选证据。
