# Cell 验证矩阵与发布门禁

命令从工作区根目录执行，使用当前 `rust-toolchain.toml` 和 `Cargo.lock`，不顺带升级依赖。
项目审查默认读取 `main`，同时记录完整 commit SHA；分支名本身不是可复现的验收基线。
工作包历史和证据见[实施记录](system-improvement-progress.md)。

## 环境与静态检查

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git diff --check
```

环境脚本只读取本机状态，校验每个受跟踪 LFS 资源的大小和 SHA-256，并检查锁定 workspace。
GPU 和真实浏览器可用性仍需单独运行证明。缺失资源时先检查本地 LFS 缓存，再执行必要的 checkout。

格式和 Clippy 检查还要求锁定工具链安装对应组件。`check_environment.py` 成功不证明
`cargo-fmt`、Clippy 或浏览器可用。2026-09-10 审查基线锁定 Rust 1.90.0，minimal profile
只声明 rust-analyzer；针对这一基线可显式安装并核对：

```bash
rustup component add --toolchain 1.90.0 rustfmt clippy
cargo fmt --version
cargo clippy --version
```

上述版本仅适用于该审查基线；工具链升级后按仓库文件调整，不把审查记录变成另一处版本权威。
CI 应显式准备组件，而不是依赖开发机缓存或通过忽略格式检查使作业通过。

## 分层验证

| 层级 | 入口或方法 | 能证明什么 / 不能证明什么 |
| --- | --- | --- |
| 文档与架构 | 环境检查、check_docs、依赖守卫、diff --check | 结构和声明的一致性；不证明业务行为 |
| 原生业务 | `cargo test --locked --workspace --all-targets` | 实际运行的非 ignored 测试；编译成功不等于断言执行完毕 |
| Windows 项目 | `cargo test --locked -p db -p cell_storage -p cell_project` | 工作区创建、字节存储、租约与恢复；需观察测试是否真正进入断言 |
| 正式编辑器 | `cargo test --locked -p cell_editor --lib` | 控制器与已编写交互模型回归；不替代实际窗口输入 |
| WASM 编译 | `cargo check --locked -p cell_blueprint -p cell_storage -p cell_project -p cell_editor --target wasm32-unknown-unknown` | 目标兼容性；不证明 IndexedDB、OPFS、Web Locks 的运行行为 |
| 浏览器业务 | 实际启动浏览器执行各 web_* 测试 | 浏览器内的存储、传输与会话断言；浏览器启动失败时不能宣称业务断言通过或失败 |
| GPU 离屏截图 | 显式运行 ignored 捕获测试，记录适配器及输出 | 渲染提交、读回和截图；当前不是自动 golden-image 比较，也不是窗口交互测试 |
| 原生 / Web 产品验收 | 运行 `cell_editor`，执行固定用户操作并保存证据 | 创建、编辑、取消、保存、重开和展示链路；与单元测试结果分开报告 |

格式、业务测试、WASM 编译和浏览器运行应保留可独立观察的结果，不让单项工具缺失长期隐藏其余门禁。
不得把没有执行、被跳过或 ignored 的测试记作通过。

## 2026-09-10 观测记录

固定基线：`main@1cceb1697ded9c6017799b1225a211bb0390c376`。
以下是读取已有 [Rust run 34363553566](https://github.com/wxohyer/cell/actions/runs/34363553566)
得到的结果，不是本次重新运行，也不是实时状态。

| 作业 | 该次结果 | 限制 |
| --- | --- | --- |
| native Ubuntu / macOS | 失败；后续 workspace 测试和 WASM 检查被跳过 | Ubuntu 原始日志确认缺少 cargo-fmt；macOS 此处依据作业步骤结果，不外推其具体报错 |
| windows-project | cell_project：89 passed、15 failed、1 ignored | 多项租约失败发生在共用工作区创建阶段；统一编辑器步骤未执行 |
| web-storage-project | 首个目标编译后，Chrome 会话创建失败 | Driver 155 与实际 Chrome 152 不匹配；不是存储断言结果 |
| dependency-security | cargo-audit 作业通过 | 不等于不存在逻辑缺陷、凭据输出或未收录安全问题 |

根因、代码位置、旧审查复核及建议验收见[本次审查](cell-project-review-2026-09-10.md)。
关闭问题必须补充修复提交和同输入回归证据，不能只修改这张表。

## 浏览器运行前提

`wasm-bindgen-test-runner` 必须与锁文件匹配，浏览器和驱动必须配对；记录实际二进制路径及版本。
只设置 CHROMEDRIVER 不足以证明它启动了预期的浏览器。
可按 [wasm-bindgen 官方说明](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html)
通过 `webdriver.json` 或 `WASM_BINDGEN_TEST_WEBDRIVER_JSON` 指定 capabilities，并核对实际启动结果。

远程传输浏览器回归使用隔离的本地流式 HTTP fixture：先启动
`python3 scripts/test_remote_http_server.py`，再执行
`cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_remote_http`，
并通过 CHROMEDRIVER/目标 runner 环境变量指定匹配的工具。fixture 仅监听 127.0.0.1:18093。
测试结束停止 fixture 进程；它不是产品远程服务。
其余 web_storage、web_import_staging、web_import_graph、web_publication、web_session 和
web_user_state_writer 应分别记录是否真正执行和各自结果，具体命令见 [Rust workflow](../../.github/workflows/rust.yml)。

## GPU 捕获与真正的视觉回归

现有 [CellEditor 捕获测试](../../app/cell_editor/src/ui/visual_regression.rs)显式 ignored，
检查 GPU 验证错误、部分场景状态与非空画面，并输出 RGBA/PPM；尚无预期图片差异比较。
在具备适配器的原生环境可显式运行：

```bash
cargo test --locked -p cell_editor --lib capture_full_cell_editor_blueprint_gpu -- --ignored --nocapture
```

该测试当前把输出写到固定 `/tmp` 前缀；执行前检查目录和现有产物，Windows 上不能直接假定路径可用。
固定文件名也不适合并行验收。后续应使用独立临时输出目录、可审阅的基准图片或几何/语义断言，
报告真实后端、分辨率、DPR 和差异阈值；不能把“颜色数量大于 64”当成布局正确性证明。
窗口失焦、捕获取消、IME、分屏切换与保存/重开仍需对应交互用例。

## 既有工作包回归

| 工作包 | 回归入口 | 运行验收 |
| --- | --- | --- |
| S1 | `cargo test --locked -p cell_storage` | 临时 Desktop 目录同路径移动保留原字节；Memory 同一契约 |
| S2–S5 | `cargo test --locked -p cell_project -p db` | 保存/重开、故障恢复与外改在临时项目执行；浏览器另验 |
| E1–E3 | `cargo test --locked -p editor -p ui_editor -p scene_editor -p cell_semantics` | 领域操作、Diff、Undo、重开；实际应用选择与编辑另验 |
| R1–R5 | `cargo test --locked -p blueprint -p math -p animation -p cell_core -p cell_console` | 有界执行、几何与脱敏；GUI/GPU 单列 |

独立 feature 检查和综合门禁见[实施计划](system-improvement-plan.md)。
修复前失败用例和修复后结果必须来自同一输入；进程 abort 的旧行为应在有超时的子进程执行。
历史综合通过项、原始日志与当时未关闭的平台门禁见[系统改进验收](system-improvement-acceptance.md)。
这些历史记录不自动覆盖新的 main 提交。
