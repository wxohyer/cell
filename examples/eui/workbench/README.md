# EUI Workbench 示例

`eui_workbench` 是只针对 [`eui_components::Workbench`](../../../eui_components/README.md)
的交互测试程序。界面使用假数据展示 VS Code 风格空间组织，不依赖文件系统、编辑器、终端、
Git、Blueprint 或其它业务服务。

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
trunk serve
```

## 覆盖范围

- Activity Bar 与 Primary Side Bar 页面联动；
- Primary Side Bar 左右换位，Activity Bar 始终位于外缘；
- Secondary Side Bar 显隐；
- Panel 的 Bottom / Left / Right、显隐与最大化；
- Primary、Secondary、Panel 和 Editor Group 分割线拖动；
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

当前 `eui_winit` 尚未提供多窗口创建 API，因此 Floating Window 在示例中只展示已验证的宿主
请求，原 View 不会提前消失。真正创建 OS 窗口后，宿主应调用 `detach_view` 完成移交。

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
