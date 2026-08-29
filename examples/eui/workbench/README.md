# EUI Workbench 示例

`eui_workbench` 是只针对 [`eui_components::Workbench`](../../../eui_components/README.md)
的交互测试程序。界面使用假数据展示 VS Code 风格空间组织，不依赖文件系统、编辑器、终端、
Git、Blueprint 或其它业务服务。

macOS 主窗口启用 `WindowSpec::with_title_bar_overlay()`：EUI Title Bar 直接使用系统标题栏区域，
同时保留原生交通灯和窗口行为。Floating View 仍使用系统标题栏，避免普通 View 内容被窗口
按钮覆盖。Workbench 将命令中心和布局按钮排除在原生 Drag Region 之外；双击其余标题栏空白
区域会切换窗口最大化。

## 运行

```bash
cargo run -p eui_workbench
```

可直接启动视觉验收预设：

```bash
CELL_WORKBENCH_PRESET=primary-right-panel-right cargo run -p eui_workbench
```

其它预设为 `primary-right`、`panel-left`、`panel-right` 和 `centered`。

主题验收：

```bash
CELL_WORKBENCH_THEME=light cargo run -p eui_workbench
```

未设置时使用 Dark Theme；两套主题共享同一份 `token(...)` CSS。

Web：

```bash
cd examples/eui/workbench
NO_COLOR=false trunk serve --release
```

默认优先 WebGPU；内嵌浏览器出现不可呈现的 WebGPU surface 时，可用
`http://127.0.0.1:8080/?backend=webgl` 验证 WebGL2 后备。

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

顶部两行控制按钮用于构造布局状态；工作区内部内容仅作为空间占位和交互演示。
编辑区初始为三个 Group：右侧 Locked Group 贯穿全高，左上包含两个可拖 View，左下为布局
状态 View。拖动任意 Tab 时会显示半透明 Drop Zone；`Reset Views` 恢复初始树与 Tab 顺序。
第三行按钮用于检查 Main Group Maximize/Expand、Split View、Split Axis 和 Pin View。

Desktop 使用 `eui_winit::run_multi_window_app` 创建真实 OS 辅助窗口。View 只在宿主开始创建
窗口时 detach；创建失败或辅助窗口关闭后，完整 Widget 状态自动回到原 Group。Web 保持单
Canvas，并通过失败回调立即归还 View。

多窗口宿主启用后可直接启动 Floating View 验收：

```bash
CELL_WORKBENCH_FLOAT_ON_START=workbench-rs cargo run -p eui_workbench
```

主窗口首帧后会创建独立 OS 窗口；关闭辅助窗口时，View 自动回到原 Group。

自动关闭并验证回流：

```bash
CELL_WORKBENCH_FLOAT_ON_START=workbench-rs \
CELL_WORKBENCH_FLOAT_AUTO_CLOSE_FRAMES=120 \
cargo run -p eui_workbench
```

## 验证

```bash
cargo test -p eui_workbench
cargo check -p eui_workbench --target wasm32-unknown-unknown
cargo run -p eui_workbench
```

自动化测试覆盖声明式构建、布局管理命令和首帧可见网格；桌面运行用于检查拖动、光标、
面板换位、最小窗口和视觉密度。

macOS 自动化检查可将 `target/debug/eui_workbench` 放入标准 `.app` 的
`Contents/MacOS/CellWorkbench`，并复用 [`macos/Info.plist`](macos/Info.plist)。稳定的
`dev.cell.workbench` bundle identifier 只用于定位 QA 窗口。
