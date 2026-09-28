# 桌面与 Web 开发

## Cell Editor

桌面端：

```bash
cargo run --locked -p cell_editor
```

Web 端：

```bash
cd app/cell_editor
trunk serve
```

Web 项目使用 IndexedDB 逻辑 `ProjectId`、Web Locks 单写者租约和 BroadcastChannel generation；
浏览器下载文件不等同于“保存项目”。

Blueprint、UI 和 Scene 编辑器均集成在此应用中。领域模型与运行时分别见
[`blueprint_editor`](../../editor/blueprint/README.md) 和 [`blueprint`](../../blueprint/README.md)。

### macOS 开发应用与调试

使用[打包脚本](../../scripts/package_macos_app.py)生成带 Bundle ID 的开发应用：

```bash
python3 scripts/package_macos_app.py cell_editor --update --offline --output target/dev-app-bundles
```

第一次创建、后续重复运行共用此命令。默认 Bundle ID 为 `dev.cell.cell-editor`，
Debug 二进制位于 `target/dev-app-bundles/Cell Editor.app/Contents/MacOS/cell_editor_desktop`。
VS Code 的 “macOS: Debug Cell Editor (.app)” 配置先运行对应打包任务，再调试包内二进制。
已有裸进程调试配置仍可使用；外部工具识别应用时优先使用开发包的完整路径或 Bundle ID。
脚本始终使用 Cargo `--locked`；`--offline` 要求依赖已在本机缓存，`--release` 选择 Release。

`--update` 仅接受本 checkout 生成、有开发身份记录且 Bundle ID／Executable 相同的包。
无身份记录的旧脚本产物和其它应用会拒绝更新，应选择新的 `--output` 目录。
Bundle 本身及内部的 symlink／特殊文件也会拒绝。脚本暂存并签名验证后通过 macOS 原子目录
交换发布；未受管普通文件保留内容、inode 与元数据，已有包在构建或签名失败时保持原状。
并发修改检测到后拒绝发布。打包锁的 PID 位于同级 `.Cell Editor.app.package.lock/owner.json`；
中断留下的锁需在确认对应打包进程结束后移除。

更新不会关闭或重启正在运行的进程。旧进程继续运行原有代码；验收新版本前先关闭它，再启动
新包。应用身份记录不代表窗口、事件循环或辅助功能已经就绪，这些应由真实应用运行另行确认。

独立 QA Bundle ID 与启动项目可以显式指定，例如对已有临时项目只读打开：

```bash
python3 scripts/package_macos_app.py cell_editor --update --offline \
  --output /private/tmp/cell-editor-qa --bundle-id dev.cell.cell-editor.qa \
  --project /private/tmp/qa.cell --access read-only
```

`--project` 必须是已存在的 `.cell` 目录；脚本只在 `Info.plist/LSEnvironment` 写入
`CELL_PROJECT_PATH` 和 `CELL_PROJECT_ACCESS`，不创建、复制或改写作品。
参数沿用正式 `DesktopProjectStartup` → ProjectSession 接入；`--access` 仅允许 `writable`／
`read-only`，省略时为 `writable`，单独传 `--access` 会拒绝。
通过 LaunchServices（例如 Finder 或 `open`）启动时使用这些包环境；直接 LLDB 启动二进制时
若要指定项目，需在调试配置 `env` 中显式传同样两个变量。不同 QA 项目使用不同 Bundle ID，
以避免 LaunchServices 缓存和现有应用实例混淆。

每个包的 `Contents/Resources/cell-dev-build.json` 记录 source path、Git HEAD／dirty、profile、
Bundle ID 和 `source_binary_sha256`。该 hash 明确对应本次复制的 Cargo 产物、位于打包签名前；
签名会改变 Mach-O 字节，因此不把签名后整个二进制的 hash 写回已封印资源形成自引用。
新包完整执行 `codesign --verify --strict`；旧包更新前验证代码和 Info 签名及受管资源 hash，
允许用户增加无关资源文件。此开发包使用临时 ad-hoc 签名，未执行发行公证。

打包回归可独立运行，包含真实 macOS 原子更新和签名验证；GUI 就绪验收另行执行：

```bash
python3 -m unittest discover -s scripts -p test_package_macos_app.py -v
```

## EUI 验证程序

桌面端：

```bash
cargo run -p widgets
```

EUI Showcase Web 端：

```bash
cd examples/eui/ui_showcase
trunk serve
```

EUI、Input、Blueprint 和 Showcase 的 Web 兼容性可通过实际 WASM 目标编译验证：

```bash
cargo check -p eui -p input -p cell_editor -p ui_showcase --target wasm32-unknown-unknown
```

桌面控件示例见 [`examples/eui/widgets`](../../examples/eui/widgets/README.md)。

## 平台差异

- 桌面端可以使用原生窗口、文件系统和平台事件。
- Web 端必须使用浏览器可用 API，并避免阻塞主线程。
- `cfg(target_arch = "wasm32")` 分支应尽量保持在 runtime 或适配层。
