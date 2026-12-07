# 桌面与 Web 开发

## 开发入口

在仓库根目录启动 Native 版：

```bash
cargo run --locked -p cell_editor
cargo run --locked -p cell
cargo run --locked -p ui_showcase
```

三条命令分别启动[编辑器](../../app/cell_editor/README.md)、[独立运行器](../../app/cell/README.md)和 [EUI Showcase](../../examples/eui/ui_showcase/README.md)。编辑器的浏览器启动、场景演示和静态托管见 [Web 指南](web-startup-and-sites.md)。运行器 Web 入口见[运行器文档](../../app/cell/README.md)，不使用作者工程或编辑器的存储权限。

Showcase 的 Web 开发入口独立于产品：

```bash
cd examples/eui/ui_showcase
NO_COLOR=true trunk serve
```

构建目标、浏览器 runner 和 GPU 验证见[构建与测试](build-and-test.md)。窗口、字节存储和输入差异留在 Host／平台适配层；共享领域逻辑不能因平台分支改写作者语义。

## macOS 开发包与调试

从工作区根目录使用同一[打包脚本](../../scripts/package_macos_app.py)：

```bash
python3 scripts/package_macos_app.py cell_editor --update --offline --output target/dev-app-bundles
python3 scripts/package_macos_app.py cell --release --offline --output target/release-app-bundles
```

| 目标 | 包／默认 Bundle ID | 用途 |
| --- | --- | --- |
| `cell_editor` | `Cell Editor.app`／`dev.cell.cell-editor` | 调试或验证编辑器。可指定已有 `.cell` 目录启动。 |
| `cell` | `Cell.app`／`dev.cell.cell` | 运行已发布的 `.cellapp`。用「文件 → 打开」，或在启动参数中指定作品。 |

脚本始终使用 `--locked`，`--offline` 要求依赖已缓存。Debug 用于源码断点；`--release` 使用默认去符号、Thin LTO、单代码生成单元的打包配方，可用 Cargo profile 环境变量显式覆盖。实际覆盖及源码身份记录在包的 `Contents/Resources/cell-dev-build.json`。VS Code 的现有 Debug / Release launch 先执行打包任务再启动包内程序；[工作区 launch 配置](../../.vscode/launch.json)中的绝对路径是本机约定，应在其它 checkout 或电脑上调整。

### 受管更新与独立 QA

- `--update` 仅更新同 checkout 创建且 Bundle ID、可执行文件和受管资源可验证的包；不覆盖其它应用或无身份记录的旧包。构建、签名、校验失败不会替换旧包。更新不会结束现有进程；验收前关闭旧实例再启动新包。
- 包使用本机 ad-hoc 签名，不等同于 Developer ID 或公证交付。比较输出大小时记录实际 profile、可执行文件和资源字节，不混比较 Debug/Release 或用 Finder 聚合读数代替逐文件统计。
- Editor 可用 `--project /absolute/qa.cell --access read-only` 启动已有 QA 工程，可指定单独的 `--bundle-id`。这只写包的启动环境，不修改工程。若 LLDB 直接启动包内二进制，在调试配置中显式提供 `CELL_PROJECT_PATH` / `CELL_PROJECT_ACCESS`，而不是依赖 LaunchServices 读取包环境。
- `--automation-write` 仅在明确选择已有可写 Editor 工程时启用；它不是默认调试选项，也不适用于 `cell`。

打包回归包括 macOS 上的签名与原子更新，不证明窗口已运行：

```bash
python3 -m unittest discover -s scripts -p test_package_macos_app.py -v
```

### macOS 项目捆绑

可将已发布的 `.cellapp` 嵌入独立运行器，无需作者 `.cell`：

```bash
python3 scripts/package_macos_app.py cell --release --offline \
  --cellapp /absolute/EngineLesson.cellapp \
  --app-name EngineLesson --bundle-id dev.cell.project.enginelesson \
  --output target/release-app-bundles
```

双击生成的应用将打开包内的 `Contents/Resources/Project.cellapp`；显式启动参数可覆盖该默认作品。脚本验证源作品并在独立暂存包中复验内容，之后才签名与发布，不依赖源文件原路径。未指定 Bundle ID 时由来源字节摘要派生；需要连续更新同一作品时固定 Bundle ID 与包名并显式使用 `--update`。作品验证和发行限制见[Cell 运行器](../../app/cell/README.md)。
