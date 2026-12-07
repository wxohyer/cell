# EUI Workbench 示例

`eui_workbench` 是只针对 [`eui_components::Workbench`](../../../eui_components/README.md)
的交互测试程序。界面使用假数据展示 VS Code 风格空间组织，不依赖文件系统、编辑器、终端、
Git、Blueprint 或其它业务服务。

macOS 主窗口启用 `WindowSpec::with_title_bar_overlay()`：EUI Title Bar 直接使用系统标题栏区域，
同时保留原生交通灯和窗口行为。Floating View 仍使用系统标题栏，避免普通 View 内容被窗口
按钮覆盖。Workbench 将命令中心和布局按钮标记为交互式标题栏区域，macOS 不再把这些区域的
双击解释成窗口缩放；其余标题栏空白仍可用于窗口拖动。

示例使用声明式 `TitleBar/CenterSlot` 放置 Quick Access，并声明空 `BottomBar` 使用默认状态文本。
应用可以在两个 Bar 的三段 Slot 中放置真实 Widget；左侧 Primary 与右侧两个布局按钮由
TitleBar 内建。

## 运行

```bash
cargo run --locked -p eui_workbench
```

可直接启动视觉验收预设：

```bash
CELL_WORKBENCH_PRESET=primary-right-panel-right cargo run --locked -p eui_workbench
```

其它预设为 `primary-right`、`panel-left`、`panel-right`、`centered` 和 `merged-views`；
最后一个预设用于直接检查 Secondary Side Bar 内共享一个 Activity Container 的纵向 View 栈。

主题验收：

```bash
CELL_WORKBENCH_THEME=light cargo run --locked -p eui_workbench
```

未设置时使用 Dark Theme；两套主题共享同一份 `token(...)` CSS。

Web：

```bash
cd examples/eui/workbench
NO_COLOR=false trunk serve --locked --release
```

默认优先 WebGPU；内嵌浏览器出现不可呈现的 WebGPU surface 时，可用
`http://127.0.0.1:8080/?backend=webgl` 验证 WebGL2 后备。

早期构建体积和字体占比见[历史 Web 体积基线](docs/web-size-baseline.md)，不要作为当前产物尺寸。

## 覆盖范围

- Activity Bar 与 Primary Side Bar 页面联动；
- Activity Bar/Status Bar 无框，Primary/Secondary/Editor/Panel 由 Workbench 统一绘制一次
  1 px 小圆角外框；Editor Group 之间只使用单条直线 splitter；
- Editor View Tab Bar 使用 28 px 紧凑高度、小圆角 Tab 和带悬停/按下高亮的关闭按钮；
- Title Bar 的 Workspace Search 使用真实 AutoComplete，可聚焦、输入、显示候选并提交；
- Primary Side Bar 左右换位，Activity Bar 始终位于外缘；
- Secondary Side Bar 显隐；
- Panel 的 Bottom / Left / Right、显隐与最大化；
- Primary、Secondary、Panel 和 Editor Group 分割线拖动；
- 外层 Side Bar/Panel 使用 4 px 三点手柄 sash 和独立 1 px 区域边框；Editor Group 之间保持
  无额外缝隙的 1 px splitter；
- View Tab 组内排序、跨 Group 移动、拖到上下左右 Drop Zone 创建新 Group；
- 可嵌套 Split Tree、非规则跨行/跨列布局、Group Lock 和 Reset Views；
- Group Maximize/Expand、Pinned/Preview Tab 和 Split-in-Group；
- Alt/Option 拖动复制请求，以及拖出窗口的 Floating Host 请求；
- Centered Editor Layout；
- 可序列化布局快照、恢复与 Reset Layout；
- 900 × 620 最小窗口下优先保留 Editor Area。

桌面端不再在 Editor Area 顶部放置三排测试按钮。原有命令进入 macOS 系统菜单的
`Side Bars`、`Panel` 和 `View Groups` 三组；因此测试控件不会再改变 Editor Area 的实际布局。
Web 没有系统菜单，仍可通过应用命令或自动化测试调用同一组稳定 command。

平台入口由 `eui_winit::PlatformCapabilities` 选择：macOS 把三组命令安装到原生全局菜单；
Windows 和 Web 把同一组命令放进 Workspace Search/Quick Access 候选。Web 中 Floating Window
候选显示为不可用，拖出窗口也会保留原 View；Windows 与 macOS 使用原生辅助窗口。只有 macOS
为交通灯保留 78 px Title Bar inset，Windows 与 Web 不保留这段空白。

Primary Side Bar 使用标题 + Activity SVG 图标，Secondary Side Bar 使用单行紧凑文字 Tab。
Bottom Panel 使用同一 SideBarPage Host，三个区域的页面可以相互拖动。按下后移动超过阈值会
启动拖拽，View 图标和标题随指针移动，目标区域使用 Accent 覆盖反馈，释放后完整页面状态移动
到目标 Host，并自动切换图标/文字 Tab 表现。
拖到 Activity Bar 或页签左/右半区会作为独立容器精确插入排序；拖到当前页面内容的上/下半区
会并入该容器，形成共享一个 Activity 图标的纵向 View 栈。Activity 图标自身也可上下排序，
文字页签可左右排序。
纵向 View 栈的标题栏支持点击折叠/展开；相邻展开 View 之间的水平 sash 可调整高度比例；按住
标题拖动可把单个 View 再次移到其它 Container，或放回 Activity Bar 成为独立入口。
外层 Tab、Primary 标题和 Activity 图标/标签始终显示 Stack 最上方 View；顶部 View 被拖出后
立即切换到新的第一项，但内部稳定 Container key 保持不变，后续拖拽仍可继续执行。
拖拽期间指针流由 View 独占，经过 splitter 不会触发布局 resize。Activity Bar 左侧竖排入口
同样支持拖动重排，拖动不会顺带切换当前 Side Bar 页面。
底部 Panel 的 Problems/Output/Terminal 也使用 VS Code 风格单行 Tab、选中圆角背景和悬停高亮，
窄宽度时裁剪溢出标题而不换行。
Primary、Secondary 与 Panel 的外层 splitter 继续向区域内部拖过 72 px 收起阈值时会自动隐藏
对应区域；再次从标题栏布局按钮或系统菜单打开时恢复此前的正常尺寸。
Primary 隐藏后，Activity Bar 靠 Editor 的边缘仍可命中 EW-resize sash，向外拖动可直接重新
拉出 Side Bar；短距离拖动会重新吸附隐藏，超过阈值后恢复到正常最小宽度。
拉出操作会在同一指针帧绘制完整 Side Bar 内容。Primary、Secondary 或 Panel 的页面全部移走
后，空区域继续显示 `Drop a View here` 并接受新的 Tab/View；只有显式隐藏命令才折叠区域。

工作区内部内容仅作为空间占位和交互演示。
编辑区初始为三个 Group：右侧 Locked Group 贯穿全高，左上包含两个可拖 View，左下为布局
状态 View。拖动任意 Tab 时会显示半透明 Drop Zone；`Reset Views` 恢复初始树与 Tab 顺序。
`View Groups` 系统菜单用于检查 Main Group Maximize/Expand、Split View、Split Axis 和 Pin View。

Desktop 使用 `eui_winit::run_multi_window_app` 创建真实 OS 辅助窗口。View 只在宿主开始创建
窗口时 detach；创建失败或辅助窗口关闭后，完整 Widget 状态自动回到原 Group。Web 保持单
Canvas，并通过失败回调立即归还 View。

多窗口宿主启用后可直接启动 Floating View 验收：

```bash
CELL_WORKBENCH_FLOAT_ON_START=workbench-rs cargo run --locked -p eui_workbench
```

主窗口首帧后会创建独立 OS 窗口；关闭辅助窗口时，View 自动回到原 Group。

自动关闭并验证回流：

```bash
CELL_WORKBENCH_FLOAT_ON_START=workbench-rs \
CELL_WORKBENCH_FLOAT_AUTO_CLOSE_FRAMES=120 \
cargo run --locked -p eui_workbench
```

## 验证

```bash
cargo test --locked -p eui_workbench
cargo check --locked -p eui_workbench --target wasm32-unknown-unknown
cargo run --locked -p eui_workbench
```

自动化测试覆盖声明式构建、布局管理命令和首帧可见网格；桌面运行用于检查拖动、光标、
面板换位、最小窗口和视觉密度。

macOS 自动化检查可将 `target/debug/eui_workbench_desktop` 放入标准 `.app` 的
`Contents/MacOS/CellWorkbench`，并复用 [`macos/Info.plist`](macos/Info.plist)。稳定的
`dev.cell.workbench` bundle identifier 只用于定位 QA 窗口。
