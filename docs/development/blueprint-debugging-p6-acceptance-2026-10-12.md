# 蓝图调试 P6 收尾验收

日期：2026-10-12。P6 的执行收敛、审查修复与下列验收门禁已完成。
本记录不把 workspace 编译称为 workspace 全部测试，也不把默认 ignored 项称为通过。

## 固定候选版本

基线为 `blueprint-improve / 2fe233820f083d2a7999b50b069d7450a3bfd60c` 加本次 P6 变更。
完整 App 测试前冻结所有变更中的非 Markdown 文件，之后没有再修改代码。
最终文档同步不改变运行候选。

```text
source_sha256 = 4b136a2de5c9bcd953eb58338d02e9c3993671bd1ff04527bc4d4c70723b2633
wasm_sha256   = c50008f3e02366553c5a6cefceba1166ca741bfc1ba543d7d5e048b4c049ec05
```

本机原始证据根目录为 `/Volumes/App/codex/cell-blueprint-debugging-20261012/p6`。
`closeout-source-manifest.json` 保存冻结文件清单；`closeout-build-identity.json` 保存同一
候选的 Native 打包元数据与 Web 产物 hash。构建各门禁前后均检查相同源码 hash。
前序失败日志保留，不混入本表的最终通过结果。

## 关闭的审查问题

1. 明确拒绝的声明结果按原请求关联，解除提交锁定但保留草稿，不再依赖缺失的展示标志。
2. 已接受命令与首次回显成功分离；回显失败后保留回执，重读投影，不重放作者命令。
3. 调试目录按 task/scope/状态比较，覆盖等数量任务替换；终态历史和作者状态保持不变。
4. 准备扫描对空 schema、空 locals 外层项和空输出字符串计费，超限在语义校验与索引构建前拒绝。

补充回归保留了原来的单次事务、草稿、历史、冻结身份与不推进运行的断言。
新增任务替换夹具先收集首次输出，再合并后续输出，仍断言两次激活共 8 条双通道输出，
没有把错误的末端队列计数改为较弱期望。

契约与正式入口见[执行内核说明](../architecture/blueprint-execution-kernel.md)。

## 自动测试与编译

| 门禁 | 结果 | 原始日志（根目录下 `logs/`） |
| --- | --- | --- |
| Core 新增准备预算边界回归 | 6 通过 | `closeout-core-budget.log` |
| Core、Runtime、Definition、Compiler、Frontend 全目标测试 | 31 组，756 通过、0 失败、2 默认忽略 | `closeout-core-runtime-frontend-all-targets.log` |
| 声明回执专项 | 13 通过 | `closeout-sidebar.log` |
| 最终 App 定向组 | 37 通过、0 失败 | `closeout-app-targeted-corrected.log` |
| 完整 App lib | 974 通过、0 失败、25 默认忽略；810.20 秒 | `closeout-app-full-frozen.log` |
| 实际 Metal 冷字形与 Host 完成回调 | 1 个 Frontend + 2 个 Host GPU 回归通过 | `closeout-real-gpu.log` |
| workspace 全目标编译 | 通过 | `closeout-workspace-all-targets.log` |
| App/Core/Runtime wasm 全目标编译 | 通过 | `closeout-wasm-all-targets.log` |
| Native 打包与严格签名验证 | 通过 | `closeout-native-package.log` |
| Web 构建 | 通过 | `closeout-web-build-cached-tools.log` |

使用 Rust 1.99.0 与锁定 Cargo.lock，Cargo 命令采用 `--locked --offline`。
App 全量测试期间不并行修改源码或编译 App，避免覆盖子进程使用的同一测试可执行文件。
主要命令：

```bash
cargo test --locked --offline -p blueprint -p cell_runtime -p blueprint_definition \
  -p blueprint_editor -p blueprint_editor_frontend --all-targets
cargo test --locked --offline -p cell_editor --lib -- --test-threads=1
cargo check --locked --offline --workspace --all-targets
cargo check --locked --offline -p cell_editor -p blueprint -p cell_runtime \
  --all-targets --target wasm32-unknown-unknown
```

专用 `CARGO_TARGET_DIR` 为 `/Volumes/App/codex/cell-blueprint-refactor/current-native-acceptance-target`，
`TMPDIR` 为 `/Volumes/App/codex/cell-blueprint-debugging-20261012/tmp`。
Web 使用已缓存的 wasm-bindgen 0.2.128，不升级依赖；Trunk 采用 `NO_COLOR=true`，
并将缓存 CLI 所在目录加入 PATH 后离线构建。

## 同版本 Native 与 Web 实际验收

Native 使用 `native-authoring/Cell Editor.app`，Bundle ID 为
`dev.cell.bpdebug.p6-authoring-c03e`，独立用户状态为 `native-user-state`。
Web 使用 `web-dist`，在 `http://127.0.0.1:18116/` 的 Chrome 实际页面执行，
不是只验证 wasm 编译或无窗口夹具。

| 场景 | Native | Web |
| --- | --- | --- |
| 首次打开调试页 | 一次点击出现真实控制器 | 一次点击出现真实控制器 |
| 冷打开蓝图 | 节点标题、Pin 与文字正常 | 无额外缩放或输入即出现完整文字 |
| Function | 冻结来源与持久个人断点生效，返回 42 | 冻结来源正确，返回 42 |
| Task | 真实 HostTask 等待后继续，返回 42；无需刷新自动清理 | 独立 Task 返回 42；完成后目录自动清理 |
| 嵌套 Function | 返回 42，停止后日志保留 | 返回 42，停止后日志保留 |
| Shared | 冻结代码与宿主端点区分，返回 42 | 冻结代码与宿主端点区分，返回 42 |
| UI 按钮 | 一次物理点击产生两条 42，停止后保留 | 一次物理点击产生两条 42，关闭测试窗口后保留 |
| Scene/Prefab | 同一 Run、不同 Owner，分别 Ready/Closed | 同一 Run、不同 Owner，分别 Ready/Closed |
| 声明接受与拒绝 | 新增变量、重复名称不写入、保留草稿改名后再次成功、函数新增 | 相同流程通过；成功编辑序列 2、3、4，拒绝不增加成功序列 |
| 保存与冷重开 | 正常退出并重启后，函数与两个变量仍在 | 保存并重载页面后，七个项目与新声明全部保留 |

Web 在原有六个正式导入、持久化项目上验收，没有以新源码夹具替代重开数据。
另通过真实 GUI 创建 Native `closeout-authoring.cell` 与 Web `P6 Closeout Web Authoring`，
用于声明修改，不污染原有运行样本。

截图统一在 `screenshots/closeout-*`，例如 `closeout-native-task-auto-retired.png`、
`closeout-native-nested-function-console.png`、`closeout-web-task-console.jpg`、
`closeout-web-auto-retired.jpg`，以及两端的 `scene-prefab-console`、
`ui-button-console` 与 `declaration-cold-reopen` 对应记录。
Native 完整控件观察另存于 `closeout-native-ui-evidence.json`。
Web 本轮和冷重载后的 warning/error 捕获均为空，分别见
`closeout-web-warnings.json`、`closeout-web-cold-warnings.json`。

## 作者状态与限制

- 32 个既有 Native QA 作者文件及 HEAD 在本次运行验收前后 hash 全部相同，见 `closeout-native-author-before.json` 与 `closeout-native-author-after.json`。
- 独立 Native 声明项目的重复名称尝试前后，蓝图正文及 HEAD hash 均不变；改为合法名称后确认成功，随后冷重开验证持久化。
- 前序 Function 样本从 P5/D0 到 P11/D20 的变化仍未归因。用户批准保留后，本次以 P11/D20 为 Native 基线；Web 正式导入后的对应冻结版本为 P12/D20。不宣称整个历史验收过程从未改动样本。
- 默认忽略项包含另行指定项目的性能、导入与视觉生成工具；没有全部执行 25 个 App ignored 项，也没有运行整个 workspace 的全部测试。所需真实 GPU、Native 和 Web 门禁按上表单列。
- `check_environment.py` 确认 EUI 的 simsun 字体已实体化，但仍报告 48 项既有、与本次应用路径无关的 Arena/exports LFS 指针，见 `logs/closeout-environment.json`。不把环境脚本报告成全绿。
- Native 音频设备出现过 Audio Xrun 提示；本次不是音频质量验收。Scene/Prefab 样本验证生命周期与身份，不作三维画质结论。
- 索引复用与预算回归不等于实际 RSS、分配次数或端到端加速测量；条件断点、日志断点、命中次数仍为后续增强。
