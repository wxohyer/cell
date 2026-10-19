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

面向体积与正常运行的候选包显式使用 `--release`，例如：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-release/native-target \
python3 scripts/package_macos_app.py cell_editor --release --offline \
  --output /Volumes/App/codex/cell-release/app-bundles
```

Native Release 打包默认关闭调试信息、剥离符号，使用 Thin LTO 和单个代码生成单元；
这些参数只传给本次打包的 Cargo 子进程，不修改 workspace 的 Debug／perf 或 Web 配置。
显式的 `CARGO_PROFILE_RELEASE_DEBUG`、`CARGO_PROFILE_RELEASE_STRIP`、
`CARGO_PROFILE_RELEASE_LTO`、`CARGO_PROFILE_RELEASE_CODEGEN_UNITS` 环境覆盖仍被保留，
实际值记录在包的 `cargo_release_overrides` 中。开发调试入口继续使用默认 Debug。
Release 的首次构建时间通常更长，包体大小以实际文件统计为准，不承诺固定大小。
本入口保留完整 Editor 功能和内嵌字体；课件项目仍由 Startup 指定位置加载，不自动嵌入包中。

VS Code 的 **macOS: Release Cell Editor (.app)** 配置通过同名 Release 打包任务构建后，
启动 `/Volumes/App/codex/cell-release/app-bundles/Cell Editor.app` 内的主程序。
构建缓存集中在 `/Volumes/App/codex/cell-release/native-target`。此优化且剥离符号的配置用于
Release 运行与体积验收；源码断点调试使用原 Debug 配置。当前路径是本机工作区约定，
其他 checkout／机器需使用各自的输出位置，受管包来源校验仍会拒绝不同 checkout 覆盖。

独立 Cell 运行器使用同一个打包脚本，包名为 `Cell.app`、主程序为 `cell`，默认 Bundle ID 为
`dev.cell.cell`。VS Code 提供以下两个配置，均先运行对应打包任务，再启动包内主程序：

| launch 配置 | 应用包输出 |
| --- | --- |
| `macOS: Debug Cell (.app)` | `/Volumes/App/codex/cell-runtime/dev-app-bundles/Cell.app` |
| `macOS: Release Cell (.app)` | `/Volumes/App/codex/cell-runtime/release-app-bundles/Cell.app` |

两项任务共用 `/Volumes/App/codex/cell-runtime/native-target` 构建缓存，分别使用 Debug 和上述
Release 优化配方；均保持 `--locked --offline`，首次创建与后续受管更新复用 `--update`。
Cell 启动后由“文件 → 打开”选择 `.cellapp`；也可在 launch 的 `args` 中填写已发布文件路径。
打包仍包含已签名并固定摘要的 Native 函数 helper。`--project`、`--access` 和
`--automation-write` 属于 Editor 作者工程启动参数，不能传给 Cell。上述 launch 配置生成通用
运行器；项目捆绑使用相同脚本的 `--cellapp` 入口，见下方。

### macOS 项目捆绑

将已发布的 `.cellapp` 与运行器打包，不需要作者 `.cell` 工程或 Editor：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-runtime/native-target \
python3 scripts/package_macos_app.py cell --release --offline \
  --cellapp /Volumes/App/codex/cell-player/p4/engine-lesson/published/EngineLesson.cellapp \
  --app-name EngineLesson --bundle-id dev.cell.project.enginelesson \
  --output /Volumes/App/codex/cell-player/p5/app-bundles
```

输出 `EngineLesson.app`。双击直接运行 `Contents/Resources/Project.cellapp`，移动或重命名 `.app`
后仍按自身位置加载；显式 CLI 项目覆盖默认项目，检查模式省略项目参数时也使用内嵌项目。
`--app-name` 默认输入文件 stem，必须为安全的单个文件名；两个参数仅允许用于 `cell`。
默认 Bundle ID 是 `dev.cell.project.<输入文件 SHA256 前24位>`，不是逻辑 content id。
连续版本更新应显式固定 Bundle ID，并在同名包打包命令追加 `--update`。

打包顺序为 helper 签名与摘要固定、运行器构建、真实运行器校验源项目、独立复制到 staging、
真实运行器再次校验包内项目、核对复制前后 SHA256/大小、完整签名与严格核验、原子发布。
`cell-dev-build.json` 增加固定 `relative_path`、`sha256`、`bytes` 的 `embedded_project` 对象，
不记录输入课件绝对路径。其既有 source path 只作构建来源记录，运行器不会跟随它查找课件。
回执不授予执行权限；其解析限制为 64 KiB，有声明却缺固定项目文件时明确报错。
源文件/签名/并发修改校验失败不会替换旧应用。转换回通用运行器时清除旧内嵌课件及其声明。

当前脚本生成本机 ad-hoc 签名的标准 `.app`；未完成 Developer ID、公证及其他 Mac 的分发验证。
实际应用、分项体积和运行证据见[实施记录](cell-player-implementation-progress.md)。

### 历史体积观察与受管更新

2026-10-16在arm64 Mac上的本轮实测：旧课件验收Debug包304,768,787字节；以
`3c82fa83`的Rust源码和上述四个profile覆盖生成的完整Editor Release包64,023,915字节，
约缩小79%。这是保留编辑器与全部内置字体的结果，尚未达到20–30MB。
Native实际打开EngineLesson、运行Main.eui、显示中文与模型、点击播放推进曲轴角度和宿主
暂停均已观察；没有把此冒烟检查扩写为全部功能或音画同步重验。正式工程PR51的HEAD保持。
证据在`/Volumes/App/codex/cell-app-size-audit-20261016/`，包本身不包含课件模型与音频。




`--update` 仅接受本 checkout 生成、有开发身份记录且 Bundle ID／Executable 相同的包。
无身份记录的旧脚本产物和其它应用会拒绝更新，应选择新的 `--output` 目录。
Bundle 本身及内部的 symlink／特殊文件也会拒绝。脚本暂存并签名验证后通过 macOS 原子目录
交换发布；未受管普通文件保留内容、inode 与元数据。新包全部内容与签名完成后，仅更新
暂存应用包根目录的修改时间，再校验和发布；保留旧根日期可能使包级聚合观察者继续显示旧统计。
未受管子目录的时间等元数据继续保留，已有包在构建、签名或最终校验失败时保持原状。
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
体积比较应同时记录逐文件逻辑字节、磁盘分配字节、可执行文件／helper／资源组成，以及
profile、实际覆盖参数和源码标识。Finder 的应用包根聚合读数可能与其 `Contents` 子树和逐文件
统计不一致；遇到矛盾保留原始读数，不仅根据 Finder 根目录日期判断包版本，也不将 Debug QA
包与优化 Release 包直接比较。窗口、项目运行和音画同步仍须独立验收。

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
