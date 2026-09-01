# 平台模型

## 共同原则

- 领域模型和编辑器状态保持平台无关。
- 桌面与 Web 共用核心 UI、图模型和执行逻辑。
- 平台 API 集中在应用 runtime 或窄适配器中。
- 新依赖必须确认 `wasm32-unknown-unknown` 可用性，或使用清晰的 `cfg` 隔离。
- `eui_winit::PlatformCapabilities` 只描述当前已经实现的宿主能力；应用不得从“非 Web”推断
  系统菜单、Overlay Title Bar 等具体能力。

当前 Workbench 平台矩阵：

| 平台 | 命令入口 | 标题栏 | Floating Window |
| --- | --- | --- | --- |
| macOS | 原生全局菜单 | 原生控件上的 EUI Overlay | 原生辅助窗口 |
| Web | EUI Title Bar Menu | 浏览器外壳 | 不可用，View 留在原 Group |
| Windows | EUI Title Bar Menu | 系统标题栏 | 原生辅助窗口 |

## 桌面端

桌面应用使用 winit 事件循环和 wgpu surface。macOS 编辑器交互优先支持触控板双指
平移和捏合缩放，同时保留鼠标回退操作。

macOS 是首要本地交互基准。Windows 使用同一套 Widget、命令和多窗口协议，但保留系统标题栏，
应用菜单位于 EUI Workbench Title Bar；不能把 macOS 全局菜单视为 Windows 已实现能力。Desktop
项目创建使用原生 Save Dialog 选择新的 `.cell` 路径，打开项目使用原生 Folder Dialog。

## Web 端

Web 应用通过 Trunk 或 wasm-bindgen 相关工具构建。不得在共享代码中直接使用文件
系统、线程阻塞或仅桌面可用的窗口 API。

Web 使用单 Canvas。Floating 请求在应用层被拒绝，原 View 保留在 Group 中；不能先 detach
再依赖窗口创建失败回滚。Web 构建不编译 Workbench 的原生 Floating 应用组合。
浏览器没有可复用的本地目录路径语义；Web 项目应使用 IndexedDB 逻辑身份和独立会话适配器，
不能把下载文件名当作 Desktop `ProjectWorkspace` 路径。

## 验证边界

- 原生 `cargo check` 不证明 Web 可以编译。
- wasm 编译成功不证明浏览器 WebGPU 页面完成加载。
- 进程启动不证明 GUI 可见或交互正确。
- 平台相关交付应分别报告编译、页面/窗口和实际交互证据。
