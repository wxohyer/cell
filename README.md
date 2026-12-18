# Cell

Cell 是一个用 Rust 构建的图形化编程工作区。Cell Editor 将 Blueprint、UI 和 3D Scene 编辑器整合到同一项目；CLI 提供终端与自动化入口，Cell 运行器负责播放已发布作品。

## 快速开始

在仓库根目录运行。使用仓库锁定的 Rust 工具链与依赖；首次构建先检查 Git LFS 资源和本机环境。

```bash
python3 scripts/check_environment.py
cargo run --locked -p cell_editor
```

Web 端从 Cell Editor 应用目录启动，需要 Trunk 和 wasm32 工具链：

```bash
cd app/cell_editor
NO_COLOR=true trunk serve
```

macOS 打包、Web 开发及平台差异见[桌面与 Web](docs/development/desktop-and-web.md)。构建与运行是不同的验证层次，见[构建与测试](docs/development/build-and-test.md)。

## 应用入口

| 入口 | 用途 |
| --- | --- |
| [Cell Editor](app/cell_editor/README.md) | 创建、打开和编辑项目；在同一工作台中调试 Blueprint、UI 与 Scene。 |
| [Cell Editor CLI](app/cell_editor_cli/README.md) | 连接编辑器，或通过本地项目入口执行文档查询、命令和自动化。以所选模式的能力与权限为准。 |
| [Cell](app/cell/README.md) | 打开和运行已发布的 `.cellapp`，不是作者工程编辑器。 |
| [EUI Showcase](examples/eui/ui_showcase/README.md) / [Arena](arena/README.md) | 控件演示与独立实验，不是产品功能清单。 |

当前正式编辑工程使用 `cell-document-project` **v3**。项目按文档加载，每份打开的文档在会话内保留最多 100 项 Undo/Redo，关闭最后一个编辑视图时释放该历史。[当前文档工程格式](project/README.md#当前工程格式与兼容边界)是唯一读写基线，不提供旧数据转换。作者工程、领域格式和发布容器各自独立版本化，见[格式登记](docs/architecture/format-baseline.md)。

## 工作区

- **应用装配**：[`app/`](app/cell_editor/README.md) 装配平台与业务；[`frontend/`](docs/architecture/module-boundaries.md) 负责界面投影和交互；[`editor/`](docs/architecture/architecture-contract.md) 承担领域作者操作并接入 Project Command。
- **项目与存储**：[Project](project/README.md) 拥有项目会话、作者状态、历史与保存；[DB](db/README.md) 提供格式及资源基础；[Storage](storage/README.md) 隔离平台字节存储。
- **执行与发布**：[Blueprint](blueprint/README.md)、[Runtime](runtime/README.md) 和 [Player](player/README.md) 负责执行与宿主；[Publish](publish/README.md) 处理发布准备，[Release](release/README.md) 定义发布容器。
- **界面、输入与渲染**：[Input](input/README.md)、[EUI](eui/README.md)、[EUI Components](eui_components/README.md) 与 [Render](render/README.md) 分别处理输入解释、基础控件、组合控件及 GPU 绘制。
- [一束光的旅程 · Cell 光追优化手记](docs/pathtrace/index.html) 收录 32 个阶段的实测图、交互对照、中文源码讲解和数学推导。用本地浏览器打开后，可以调节参数，逐帧观察 33 个数学实验。

完整入口见[文档中心](docs/README.md)。跨模块核心约束见[顶层架构契约](docs/architecture/architecture-contract.md)，专项技术契约按需见 `.agents/rules/`，各子系统边界规范见对应目录 `AGENTS.md`；找旧版契约、阶段方案或验收证据时，从[历史索引](docs/history/README.md)进入，勿将历史记录当作当前能力。
