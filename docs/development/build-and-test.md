# 构建与测试

所有命令默认从工作区根目录执行；使用仓库 rust-toolchain.toml 和已跟踪 Cargo.lock。
浏览器 runner 版本由 `python3 scripts/wasm_runner_version.py` 读取，检查时增加 `--check`。
锁定依赖的公告与处置见[依赖安全检查](dependency-security.md)。

## 工具链与资源预检

仓库固定 Rust 1.99.0 stable，使用 minimal profile，并在 `rust-toolchain.toml` 中声明
rust-analyzer、rustfmt、clippy 与 wasm32-unknown-unknown。CI 从同一文件激活工具链。
在仓库根目录确认实际生效的工具链，再安装该工具链的检查组件；不要为修复环境而升级依赖或改锁文件。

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
python3 -m unittest discover -s scripts -p 'test_*.py' -v
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings
cargo test --locked --workspace --all-targets
cargo test --locked --workspace --doc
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

macOS/Linux 的完整 Editor 库测试包含实际外部函数执行，先使用正式 Native 测试入口：

```bash
python3 -B scripts/run_editor_native_tests.py \
  --target-dir /Volumes/App/codex/cell-runtime/native-target \
  --output /Volumes/App/codex/Cell-editor-regression/editor-native-01 --offline
```

输出目录必须全新；filter/exact/no-run 的使用见
[R32 分阶段修复记录](editor-regression-r32.md)。入口先准备并固定签后 helper，再编译原
Editor libtest，将同一测试二进制和 helper 复制到本次独立布局，清除运行时 pin 环境后执行。
默认单线程限制这些真实执行/后台读取夹具之间的资源竞争，不改变产品的执行预算、断言或
ignored 项。需要并发复核时显式传 `--test-threads`，保留实际配置与结果。

普通 `cargo test` 不自动取得 Native helper 的构建期摘要；缺少摘要时产品按合同拒绝外部
函数，不能把设置运行时环境变量或跳过正向测试当作修复。此入口不替代全 workspace、
Web、平台签名或真实 GUI 验证。

只修改单个 crate 时，优先运行对应包测试：

```bash
cargo test --locked -p math
cargo test --locked -p input
cargo test --locked -p blueprint_editor -p cell_editor
# 项目创建、保存、租约或恢复相关修改
cargo test --locked -p db -p cell_storage -p cell_project -p cell_editor
```

严格 Clippy 应针对本次作用域执行；不要把未清理的历史建议误报为本次已经达到
全工作区零警告。
Windows 项目工作区相关修复必须运行真实 Windows 测试，不能用 macOS/Linux 通过代替。
多个失败若停在公共 fixture 的创建阶段，应先定位公共根因，不当作多个独立领域缺陷。

## Web 检查

已安装目标后检查共享存储、项目层与正式统一应用：

```bash
cargo check --locked -p cell_storage -p cell_project -p cell_editor --target wasm32-unknown-unknown
```

具体应用可能还需要 Trunk。参见[桌面与 Web](desktop-and-web.md)。

浏览器测试还需要相互匹配的 wasm-bindgen runner、浏览器与 WebDriver。
runner 版本必须与 Cargo.lock 的 schema 一致；浏览器和驱动不能只靠 PATH 猜测。
CI 应记录实际 browser binary、browser version、driver path 和 driver version，并显式绑定
所安装浏览器的 binary。仅指定 CHROMEDRIVER 不能证明驱动打开的就是预期浏览器。

wasm-bindgen-test 支持 WebDriver 配置，Chrome 可通过 goog:chromeOptions 指定 binary；
具体配置见[官方浏览器测试指南](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html)。
在执行下列测试前，按该指南配置实际浏览器，而不是把示例路径原样提交为机器固定路径。

```bash
# CHROMEDRIVER 指向与实际 Chrome 主版本匹配的驱动
CHROMEDRIVER=/path/to/chromedriver \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_session
```

远程流式 fixture 与其浏览器测试的启动/清理见[验证矩阵](validation-matrix.md)。
浏览器会话创建失败属于测试环境失败；测试目标编译成功不等于浏览器断言通过。

## CI 覆盖

[Rust workflow](../../.github/workflows/rust.yml)保留失败状态并继续执行独立检查，覆盖范围如下。
这些是待执行的门禁定义，具体提交是否通过应以对应 Actions 日志为准。

| 平台 | 自动执行范围 |
| --- | --- |
| Linux / macOS | 根 workspace 的全部目标与 doctest、Project 与 App 的内存作者配置、Input 的两种 feature 配置 |
| Linux / macOS 可选渲染 | render 启用 pathtrace-denoise-oidn 的全部目标与 doctest；独立 arena/raytrace workspace 的全部目标与 doctest |
| Windows | DB / Storage / Project 测试和统一编辑器库测试 |
| Chrome | Storage、Project、Scene Editor、3D、3D Tools、Blueprint、Render、Gaussian 的全部 43 个已声明浏览器 integration targets；另跑 Project 内存作者变体和 pathtrace shader 变体 |
| wasm32 编译 | Storage / Project / App、Input 两种 feature、Animation、Render pathtrace |
| Python 工具 | Linux / macOS / Windows 运行 scripts 下全部 unittest；macOS 包发布测试在 macOS 实际执行，其它平台保留明确的平台跳过 |
| 依赖 | 锁文件安全公告检查 |

Chrome 使用匹配的 driver 和显式 binary。GPU 目标在 CI 中指定 SwiftShader 软件适配器，
实际执行 BrowserWebGPU 的设备、着色器和像素断言；它们不代表真实显卡的帧率或驱动验收。
`--use-gl=angle --use-angle=swiftshader` 明确初始化 SwANGLE；
`--use-webgpu-adapter=swiftshader` 同时为 Dawn 指定软件适配器。
启动配置依据 [Chromium SwiftShader 说明](https://chromium.googlesource.com/chromium/src/+/main/docs/gpu/swiftshader.md)
和 [Chromium 的 WebGPU SwiftShader 测试配置](https://chromium.googlesource.com/chromium/src/+/HEAD/third_party/blink/web_tests/FlagSpecificConfig)。
浏览器目标仍由各自测试配置选择 run_in_browser，不能用 Node 或原生通过代替。

CI 关闭增量编译和生成调试符号以限制多配置、全目标构建的磁盘占用；调试断言、优化级别和
测试阈值保持原设置。Linux 原生测试结束后清理根 workspace 与独立 Raytrace 的构建产物，
再执行 wasm32 编译，避免两阶段产物叠加耗尽运行器磁盘；测试步骤的失败状态仍然保留。
普通测试不会自动执行已有 ignored 项。真实 OIDN 验收另外需要
受支持的 OIDN 动态库及原始 beauty / albedo / normal 输入，见 render 的验证入口。

## GPU 与实际交互

普通 `cargo test` 不执行显式 ignored GPU 测试。涉及矢量颜色、MSAA、缓存回收、图集上传或
后端能力的修改，需要按 [render 验证入口](../../render/README.md)单独执行对应测试，记录真实后端。
GPU 测试、GUI 检查与 CPU 单元测试应分别报告，不能把 draw call 计数当作 GPU 耗时。

当前改进与验证入口见[系统改进计划](system-improvement-plan.md)和[验证矩阵](validation-matrix.md)。
历史 ProjectSession 实施计划用于追溯，不再作为新任务的停止规则。
[2026-09-07 审查记录](cell-project-review-2026-09-07.md)描述其固定基线的失败，不代表这些失败已修复，
也不应未经复核把该状态套用到后续提交。

## 结果报告

交付时分开列出：

1. 格式和静态检查；
2. 自动化测试；
3. 原生或 Web 编译；
4. GUI/浏览器/GPU 实际运行；
5. 尚未执行或被环境阻止的验证。

结果应包含提交、命令、平台/后端和失败阶段；修复回归保留同输入的修复前后证据。
