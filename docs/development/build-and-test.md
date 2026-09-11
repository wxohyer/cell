# 构建与测试

所有命令默认从工作区根目录执行；使用仓库 rust-toolchain.toml 和已跟踪 Cargo.lock。
浏览器 runner 版本由 `python3 scripts/wasm_runner_version.py` 读取，检查时增加 `--check`。
锁定依赖的公告与处置见[依赖安全检查](dependency-security.md)。

## 工具链与资源预检

仓库使用 minimal Rust profile；`rust-toolchain.toml` 现显式声明 rust-analyzer、rustfmt 和 clippy。
最小 profile 本身不保证检查组件存在；旧 checkout 或工具链安装不完整时可用下列命令修复。
在仓库根目录确认实际生效的工具链；不要为修复环境而升级依赖或改锁文件。

```bash
rustup show active-toolchain
rustup component add rustfmt clippy
rustup target add wasm32-unknown-unknown
cargo fmt --version
cargo clippy --version
python3 scripts/check_environment.py
```

环境检查包含 LFS 资源实体与锁定工作区检查；通过不等于 GPU 或浏览器已经可运行。
CI 也需要执行或等效落实上述准备，不能把“配置了格式/测试命令”当成这些命令已经执行。

## 基线检查

```bash
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
git diff --check
```

`check_docs.py` 会调用 Cargo metadata、检查 Markdown 相对链接/位置/Mermaid 围栏，并检查生成设计资源；
需要完整工作区和可用 Cargo。只检查少数文档的链接不能报告为全库文档检查通过。
文档结构检查也不能验证“已实现”“已验收”等文字是否与源码和真实运行一致。

## Editor 作品能力门禁

新增或修改 Editor 输入/作品操作时，按[统一边界契约](../architecture/editor-interaction-command-contract.md)
说明输入意图、Draft、Command、领域 Adapter 或 Project 处理器、Transaction 和权威结果的对应关系，并覆盖
GUI 与无窗口执行等价、连续 Update 不改作品、取消/冲突、Applied 迟到和保存重开。
当前[边界收敛里程碑](editor-boundary-adoption.md)明确存量缺口及未实现的检查器。
依赖检查只核查 crate 边，不能证明 app 内部没有键鼠或存储旁路；这部分必须审查源码和运行契约。

## 聚焦检查

只修改单个 crate 时，优先运行对应包测试：

```bash
cargo test --locked -p math
cargo test --locked -p input
cargo test --locked -p editor -p cell_blueprint
# 项目创建、保存、租约或恢复相关修改
cargo test --locked -p db -p cell_storage -p cell_project -p cell_editor
```

严格 Clippy 应针对本次作用域执行；不要把未清理的历史建议误报为本次已经达到
全工作区零警告。
Windows 项目工作区相关修复必须运行真实 Windows 测试，不能用 macOS/Linux 通过代替。
多个失败若停在公共 fixture 的创建阶段，应先定位公共根因，不当作多个独立领域缺陷。

## Web 检查

已安装目标后运行；正式统一应用与独立画布入口分开检查：

```bash
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
cargo check --locked -p cell_blueprint --target wasm32-unknown-unknown
```

具体应用可能还需要 Trunk。参见[桌面与 Web](desktop-and-web.md)。

浏览器测试还需要相互匹配的 wasm-bindgen runner、浏览器与 WebDriver。
runner 版本必须与 Cargo.lock 的 schema 一致；浏览器和驱动不能只靠 PATH 猜测。
CI 应记录实际 browser binary、browser version、driver path 和 driver version，并显式绑定
所安装浏览器的 binary。仅指定 CHROMEDRIVER 不能证明驱动打开的就是预期浏览器。
仓库 CI 已通过 setup-chrome 输出生成临时 WebDriver JSON，并设置 CHROMEDRIVER 与
WASM_BINDGEN_TEST_WEBDRIVER_JSON；运行前检查 browser/driver 主版本，不依赖 runner 预装 Chrome。
这项配置修复是否通过实际测试，仍以对应提交的 CI 结果为准。

wasm-bindgen-test 支持 WebDriver 配置，Chrome 可通过 goog:chromeOptions 指定 binary；
具体配置见[官方浏览器测试指南](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html)。
在执行下列测试前，按该指南配置实际浏览器，而不是把示例路径原样提交为机器固定路径。

```bash
# /path/to/webdriver.json 的 goog:chromeOptions.binary 指向实际 Chrome 可执行文件
CHROMEDRIVER=/path/to/chromedriver \
WASM_BINDGEN_TEST_WEBDRIVER_JSON=/path/to/webdriver.json \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_session
```

远程流式 fixture 与其浏览器测试的启动/清理见[验证矩阵](validation-matrix.md)。
浏览器会话创建失败属于测试环境失败；测试目标编译成功不等于浏览器断言通过。

## GPU 与实际交互

普通 `cargo test` 不执行显式 ignored GPU 测试。涉及矢量颜色、MSAA、缓存回收、图集上传或
后端能力的修改，需要按 [render 验证入口](../../render/README.md)单独执行对应测试，记录真实后端。
GPU 测试、GUI 检查与 CPU 单元测试应分别报告，不能把 draw call 计数当作 GPU 耗时。

当前改进与验证入口见[系统改进计划](system-improvement-plan.md)和[验证矩阵](validation-matrix.md)。
历史 ProjectSession 实施计划用于追溯，不再作为新任务的停止规则。
[2026-09-07 审查记录](cell-project-review-2026-09-07.md)描述其固定基线的失败，不代表这些失败已修复，
也不应未经复核把该状态套用到后续提交。

当前 main 固定基线的规模、修复前失败和本轮复核范围见
[2026-09-11 审查](cell-project-review-2026-09-11.md)；它不覆盖或改写此前平台验收记录。

## 结果报告

交付时分开列出：

1. 格式和静态检查；
2. 自动化测试；
3. 原生或 Web 编译；
4. GUI/浏览器/GPU 实际运行；
5. 尚未执行或被环境阻止的验证。

结果应包含提交、命令、平台/后端和失败阶段；修复回归保留同输入的修复前后证据。
