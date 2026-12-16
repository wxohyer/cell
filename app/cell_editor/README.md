# Cell Editor

`cell_editor` 是桌面与 Web 共用的作者工作台，组合 Blueprint、UI、Scene/Prefab、资源浏览和项目运行。独立命令行作者入口是 [Cell Editor CLI](../cell_editor_cli/README.md)；已发布的 `.cellapp` 由 [Cell 运行器](../cell/README.md)打开，不在运行器中编辑。

## 启动

在仓库根目录先检查锁定工具链和 LFS 资源；桌面默认启动 `cell_editor_desktop`：

```bash
python3 scripts/check_environment.py
cargo run --locked -p cell_editor
```

桌面可以从文件菜单打开工程，也可以把单个 `.cell` 项目拖到开始页，松开后按正常流程打开。若当前项目有未保存的修改，切换前会提示确认。项目打开后，开始页右列显示创建场景、创建 UI、创建蓝图和项目设置，空间不足时合并为单列。

也可为本次启动指定已有工程：

```bash
CELL_PROJECT_PATH=/absolute/Example.cell CELL_PROJECT_ACCESS=read-only cargo run --locked -p cell_editor
```

`CELL_PROJECT_ACCESS` 只接受 `writable`（默认）或 `read-only`，只影响启动路径，不改变之后的菜单打开；非法值显式报错，写租约冲突不会自动降级。macOS `.app` 打包和 VS Code 调试入口见[桌面与 Web 开发](../../docs/development/desktop-and-web.md)。

Web 需要 Trunk 和锁定工具链的 `wasm32-unknown-unknown` 目标：

```bash
cd app/cell_editor
NO_COLOR=true trunk serve --address 127.0.0.1 --port 8080
```

打开 `http://127.0.0.1:8080/`。Trunk 开发使用 `web-dev`，发布可运行 `trunk build --release --locked`；配置监听共享模块，发布仍使用 `release`。启动排障、示例工程及静态托管见 [Web 启动与 Sites 发布](../../docs/development/desktop-and-web.md#web-与静态导出)。

## 工程、保存与历史

- 桌面、Web 和 CLI 的正式文档工程入口采用 **`cell-document-project` v3**。工程容器版本独立于 Blueprint、UI、Scene 等领域各自的 schema 版本。桌面和 Web 均只接受[当前文档工程格式](../../project/README.md#当前工程格式与兼容边界)。
- Web 通过 IndexedDB 管理项目，以 Web Locks 持有同站点的单写者租约。要带入桌面作品，先保存，再选择「文件 → 导入项目… → 选择项目目录…」并选择完整 `.cell` 目录（含隐藏项目数据）；导入后从当前站点的「打开项目」重开。下载交换包不等于保存浏览器项目。详见[项目文件夹导入](../../project/docs/project-folder-import.md)。
- 文档按需打开，历史由 ProjectSession 管理：每个打开的文档最多保留 100 步 Undo/Redo，最后一个编辑视图关闭后释放该文档的历史。历史释放不等于放弃已接受的作者正文；恢复同步与正式保存独立。见[文档存储设计](../../docs/architecture/document-scoped-project-storage.md)。
- 工作台自动保存侧栏和面板的位置、尺寸、显隐、面板最大化和居中布局。下次打开同一个项目时恢复这些设置。桌面配置文件位于工程内的 `.cell/editor/workbench-layout.json`，Web 存在浏览器的项目存储中。布局变更独立于作品的保存和撤销历史。只读项目恢复已保存的布局。
- 「保存项目」发布已确认的修改，不会确认输入中的 Draft；蓝图、场景和 UI 工具栏保存当前文档。v3 工程会先检查保存计划。如果还需发布新资源、其他文档或项目设置，工具栏会保留修改并提示使用「保存项目」。切换项目遇到未保存状态时按提示处理；「保存并打开」在原项目确认保存成功后才打开目标。
- 若项目保存发布失败，工作台会保留这次请求。恢复写入后再次保存，或在退出时，工作台按原票据核实并完成这次发布。未确认成功前请保留当前会话。

## 系统设置

左下角齿轮打开「系统设置」。可按分类或关键词查找、只看修改项，并逐项恢复默认。桌面偏好保存在设备用户数据中，Web 偏好保存在当前站点的 localStorage；都不写入作品。读取时用配置文档中的各项覆盖内置默认值，缺失项沿用默认值。保存时只写与默认值不同的项，恢复默认后移除对应覆盖。

在「编辑器 → 交互设置」中，可以分别开关蓝图节点参考线和吸附。两项设置立即生效，适用于独立蓝图和资源内的蓝图。关闭参考线后，仍可单独开启吸附。

| 设置 | 默认 | 行为 |
| --- | --- | --- |
| 外观 | 默认 | 可即时切换默认、浅色、深色。默认使用冷灰蓝工作台和天蓝选中标记，深色使用中性石墨灰和浅蓝选中标记。浅色以冷灰工作区衬托白色面板和 UI 画板，蓝色标记焦点与选中状态。详见 [EUI 主题](../../eui/docs/theme.md)。 |
| 显示帧率（FPS） | 关闭 | 即时切换底部状态栏的帧率。 |
| 启用原生无障碍 | 开启 | macOS 重启后生效；桌面可用 `CELL_NATIVE_ACCESSIBILITY=0` 或 `1` 覆盖本次启动。 |
| 蓝图节点参考线 | 开启 | 拖动节点时显示与其他节点对齐的参考线。 |
| 蓝图节点吸附 | 关闭 | 拖动节点接近对齐位置时，自动吸附到该位置。 |
| 渲染质量 | 高 | 可切换高、中、低三档全局渲染质量，默认使用高画质。 |
| UI 实时渲染 | 关闭（按需） | 为可见的 UI 编辑画布持续请求刷新；关闭时交互及内容变化仍可刷新。 |
| 场景实时渲染 | 关闭（按需） | 为可见的场景编辑视口持续请求刷新。 |
| UI 离屏渲染 | 关闭 | Desktop 和 Web 即时启用静态 UI 层及支持面板的 GPU 纹理复用。与“实时渲染”独立，也不同于 UI 文档中[单个容器或 Plot 的离屏表面属性](../../editor/ui/README.md#作者结构与布局)。 |
| 模型预览光追 | 关闭（常规） | 有光追能力的构建可为静态网格及支持的暂停姿态启用光追；动画播放仍使用光栅。详见[模型预览器](../../frontend/asset_preview/README.md#模型预览光追)。 |

桌面端找到 Open Image Denoise 2 库后，模型光追面板的「完成帧降噪」默认选择「OIDN 高质量」。macOS 在首帧显示后后台预热 Metal，采满目标样本时优先使用预热好的过滤器。Metal 未就绪、设备繁忙、显存余量不足或执行失败时自动使用 CPU。其他桌面平台使用 CPU。采样状态会标明实际完成降噪的后端。选择「保持实时效果」即可关闭这一处理。关闭实时降噪也会停用完成帧处理。等待期间、库加载失败或内存预算不足时，预览保留实时效果。法线、深度和 Web 预览均跳过 OIDN。

可在启动前将 `CELL_OIDN_LIBRARY` 设为可信库文件的绝对路径。显式指定的路径无效时不会改用其他库。未设置时，macOS 应用先检查包内的 `Contents/Frameworks` 和 `Contents/Resources/lib`，各桌面平台再检查可执行文件所在目录。库文件名按平台分别为 `libOpenImageDenoise.dylib`、`OpenImageDenoise.dll` 或 `libOpenImageDenoise.so`。仅 macOS 调试构建还会尝试 `/Applications/Blender.app/Contents/Resources/lib/libOpenImageDenoise.dylib`。编辑器不在工程中搜索库。发布 macOS 应用时应同时提供对应版本的 Metal 与 CPU 设备插件及依赖，确保 GPU 不可用时仍能使用 CPU。

桌面诊断可以分别用 `CELL_UI_SURFACE_CACHE=0/1` 覆盖工作台缓存及应用向 Host 提供的保留层偏好，用 `CELL_UI_RETAINED_LAYER=0/1` 单独覆盖 Host 保留合成；两者不修改持久偏好。见[原分栏拖动验收记录（历史）](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/ui-surface-splitter-baseline.md)。

## 作者工作流

编辑操作被拒绝或预览交互失败时，工作台通过统一的 Message 播放提示，同类消息按键更新，可手动关闭，默认 8 秒后消失。蓝图画布不再叠加错误条。字段校验、资源加载占位、交互引导和运行调试标记仍在各自位置显示。

| 工作 | 入口 |
| --- | --- |
| 管理项目、资源、页签与分屏 | [工作台操作](docs/workbench-workflows.md#项目资源与文档)、[最近项目](docs/open-recent-projects.md)、[在文件管理器中定位](docs/project-browser-file-manager.md) |
| 蓝图节点、Pin、属性和可调用库 | [蓝图工作流](docs/workbench-workflows.md#蓝图)、[蓝图前端](../../frontend/blueprint/README.md)、[函数库快速上手](docs/blueprint-function-library-quickstart.md)和[项目函数库](docs/function-libraries.md) |
| UI 布局、Logic、资源组合与事件 | [UI 前端](../../frontend/ui/README.md)、[UI 作者命令](../../editor/ui/README.md)和[测试浮窗](docs/ui-test-window.md) |
| Scene/Prefab、相机、材质和 3D 导入 | [空间资源工作流](docs/workbench-workflows.md#场景预设件与导入)、[Scene 前端](../../frontend/scene/README.md)、[Scene 显示设置](docs/scene-display-settings.md)和[场景作者命令](../../editor/scene/docs/scene-editing.md) |
| 图片、模型、纹理、特效及声音 | [资源预览](docs/workbench-workflows.md#图片模型特效与声音)、[资源预览前端](../../frontend/asset_preview/README.md)和[音频作者入口](../../editor/scene/README.md#声音作者入口) |

## 运行与发布

「运行 → 运行项目」（`Cmd+R`／`Ctrl+R`）冻结当前授权主入口及依赖。布局预览只运行控件交互，不执行蓝图；测试当前界面、单次事件、试跑当前图和场景预演各有独立目标，不改项目主入口。视图、调试、个人断点和控制台用法见[运行与调试](docs/workbench-workflows.md#运行与调试)。

「文件 → 发布已保存项目」按所选 Native 或 Web 目标读取已保存的主入口，生成 `.cellapp`；不会顺带保存当前修改，也不会授予外部函数执行许可。Native 应选择工程外的输出位置，Web 制作端使用浏览器下载。用于作者资源交换的 `.cellpack` 则通过资源浏览器导入/导出，不能当运行包打开。见[发布模块](../../publish/README.md)与[资源包协议](../../project/docs/resource-package.md)。

## 渲染配方作者编辑

「文件 → 创建渲染配方」创建 `.cellrenderrecipe`，在支持配方作者编辑的会话中通过右栏绑定 Model、环境并设置相机、输出和追踪参数。「应用配方」确认 Draft，保存另行完成。文档默认光栅；预览的光追开关是临时视图状态，不写作品。可保存参数不等于当前渲染消费者能执行这些参数。

- [配方领域命令](../../editor/scene/docs/render-recipe-authoring.md)和[前端表单](../../frontend/asset_preview/docs/render-recipe-authoring.md)：字段、来源、确认和显示限制。
- [冻结光追输入](docs/trace-recipe-input.md)和[配方任务准入](docs/render-recipe-worker-admission.md)：冻结读取、CPU 预算和安装校验。
- [无窗口配方命令](docs/render-recipe-cli.md)支持从 Saved 检查或出图（PNG、线性 EXR）。`cell_render_recipe` 的 OIDN 仍需显式启用 `pathtrace-denoise-oidn` 并传入 `--oidn-library`。模型预览的开关不影响配方预览或导出。

## 源码与验证

Pin 特效调参使用独立桌面窗口和内存示例。选择「融合预览」或「排斥预览」后，画布会
保持一条预览线，拖动滑块即可看到变化。「转换融合」展示两种兼容类型的颜色混合，
「手动拖线」可以测试靠近和离开 Pin 的手感。
执行 Pin 使用首版融合参数，感应距离为 48 个画布单位。数据 Pin 的默认感应距离为 18.5 个画布单位。松手连线判定保持不变。
「删除消散」会循环播放 Print String 节点碎裂、上扬与淡出的动画，再次点击可重播。
可以调整时长、碎片数量和大小、水平飘移、上扬距离、扰动幅度与辉光强度。负飘移向左，负上扬向下。
演示不删除节点。正式画布在同图作者快照确认节点减少时播放一次，撤销恢复节点时立即停止。
勾选「显示笔刷范围」，画布会标出当前膨胀笔刷的作用圆和中心。
「排斥预览」提供感应距离、画笔大小、画笔压力、膨胀系数和膨胀次数，默认分别为
20、38、67、0.77 和 2。最小间距默认 0.1，设为 0 时相切。画笔平滑上限默认约 15.08，设为 0 时关闭限幅。
融合时附近不兼容 Pin 仍能触发液化。「融合时排斥压力比例」默认为 74%，设为 0% 时仅关闭融合期间的液化。
单目标笔刷位于圆心连线中点，双目标笔刷位于线头与最近两个互斥 Pin 构成的三角形内心。
「预览距离」单独控制线端游标的初始位置。
按住 Cmd 从画布任意位置左拖可移动预览线端点。先松开 Cmd 或左键都能固定当前位置。
「手动拖线」在第一次固定端点前只在拖动时显示预览线，Cmd 拖动时从示例的字符串输出绘制。
移动后的端点随画布平移和缩放，按邻近 Pin 的兼容性显示融合或排斥。效果滑块保留端点位置，
切换模式、改变预览距离、恢复默认或成功加载预设都会清除拖动设置的端点。
「保存预设」将全部效果参数、预览距离和预览模式写入一个本地预设，下次启动时自动加载，
也可用「加载预设」恢复。「恢复默认」将效果参数与预览距离恢复到初始值，保留当前预览模式，
再次保存才会替换原预设。调参和试拖不写入蓝图工程。

预设保存在 Cell 用户数据目录下的 `Pin Effects Lab/preset.json`。macOS 的默认位置是
`~/Library/Application Support/Cell/Pin Effects Lab/preset.json`。可以用
`PIN_EFFECTS_PRESET_PATH` 指定文件位置。加载时会校验整份预设，校验通过后按滑块步进应用。
读取 v1 预设会保留融合参数、预览距离和预览模式，并以默认值初始化排斥参数。旧预设缺少新增的排斥或消散参数时补入当前默认值。
点击「保存预设」时才将当前设置写为 v2。

```sh
cargo run --locked -p cell_editor --example pin_effects
```

变量查看器可以在独立窗口验收。示例使用真实的 `RunSession` 执行内存蓝图，在嵌套函数内命中
断点。窗口提供切换帧、步过、继续和重新启动另一个实例的入口。变量值通过运行时只读查询，
成员通过同一暂停租约分页。

```sh
cargo run --locked -p cell_editor --no-default-features --features memory-first-authoring --example variable_inspector
```

[独立变量查看器示例](examples/variable_inspector.rs)

成员变量的独立验收窗口使用真实 v3 工程。它创建 `Main.bp` 和 `Other.bp`，支持新增、
修改和删除、切换文档、撤销、重做和保存重开。`Main.bp` 中的 `Speed` 已有读取节点引用，
可以用它核对确认框中的引用位置，以及删除失败时的提示与历史。引用列表较长时可以滚动，
确认和取消按钮留在底部。macOS 默认将验收工程放在
`/Volumes/App/codex/blueprint-variable-viewer/member-variables`，可用
`CELL_MEMBER_VARIABLES_QA_ROOT` 指定其他工作目录。

```sh
cargo run --locked -p cell_editor --no-default-features --features memory-first-authoring --example member_variables
```

[独立成员变量示例](examples/member_variables.rs)

同一验收示例也可打开独立函数管理界面。签名表单可滚动，「创建」和「取消」保留在底部。
切换实现图时，预览自动适配画布以显示完整正文和连线。主图中已有 `SampleFunction`
的调用，可用它验证删除保护，再点「删除示例调用」验证后续删除。撤销、重做、保存和重开
由真实 v3 工程处理。

```sh
cargo run --locked -p cell_editor --no-default-features --features memory-first-authoring --example member_variables -- --functions
```

| 入口 | 职责 |
| --- | --- |
| [应用入口](src/lib.rs)、[Workbench](src/ui.rs)、[文档标签](src/editor_documents.rs) | Host、工作台、文档投影与平台适配组合。 |
| [项目控制器](src/project_controller.rs)、[共享 Session 装配](../../editor/host/src/session_api.rs) | 桌面/Web 工程生命周期与 GUI/CLI 共用的无界面正式项目端口（[`cell_editor_host`](../../editor/host/README.md) 与 [`cell_editor_protocol`](../../editor/protocol/README.md)）。 |
| [输入映射](input/cell_editor.input.ron)、[作者接入](production-authoring.md) | 语义输入、Draft 与统一 Project Command；作品状态、保存和恢复归 ProjectSession。 |
| [蓝图读取](docs/blueprint-read-leases.md)、[UI 读取](docs/ui-read-leases.md)、[Scene 读取](docs/scene-read-leases.md) | 授权、版本、读取租约与迟到结果。 |
| [自动化](docs/automation.md)、[CLI](../cell_editor_cli/README.md) | 连接、授权、操作回执与无窗口模式。 |

默认 feature 为 `memory-first-authoring`、`pathtrace` 和 `model-preview-oidn`。`memory-authoring-test` 是 `memory-first-authoring` 的兼容别名。诊断及验收工具按 [Cargo feature](Cargo.toml) 显式启用，入口见[专题验证](docs/workbench-workflows.md#专题验证)。日常检查按[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)执行。Native 窗口、Web 浏览器、GPU 图像与声音分别验收。
