# Cell EUI Showcase

`ui_showcase` 是覆盖 [`eui`](../../../eui/README.md) 与
[`eui_components`](../../../eui_components/README.md) 的独立组件实验室。产品结构来自
[`design/products/cell-eui-showcase/`](../../../design/products/cell-eui-showcase/README.md)。

## 运行

```bash
cargo run -p ui_showcase
```

Web：

```bash
cd examples/eui/ui_showcase
trunk serve
```

macOS 自动化或发布检查可把 `target/{profile}/ui_showcase` 放入标准 `.app` 的
`Contents/MacOS/`，并复用 [`macos/Info.plist`](macos/Info.plist)。这样窗口具有稳定的
`dev.cell.ui-showcase` bundle identifier，便于辅助功能和视觉验收工具定位。Desktop
优先使用系统 UI 字体，Web 使用逻辑 `system-ui`，两者最终都能回退到 Cell 内置字体。

窗口默认使用 1600 × 1000 逻辑像素，最小尺寸为 1180 × 720。
视觉检查时可用 `UI_SHOWCASE_PAGE=composites cargo run -p ui_showcase` 直接打开指定分类；
可选值与左侧路由一致，例如 `general`、`data-entry`、`feedback`、`layout` 和
`diagnostics` 和 `icons`。

## Runtime Console

按反引号键 `` ` ``，或点击底部状态栏的 `Console`，会从状态栏上方向上展开 Runtime
Console。再次按 `` ` `` 或 Escape 关闭并恢复之前的焦点。控制台复用正式
`ConsoleSession` 历史/输出模型和 Core 命令分发，不执行操作系统 Shell。

```text
ui.frame status
ui.frame fixed 30
ui.frame fixed 60
ui.frame max
ui.frame dirty
clear
```

`fixed` 和 `max` 持续绘制；`dirty` 只在输入、失效和动画期间绘制，空闲时停止请求新帧。
Showcase 默认使用 `dirty`，避免组件实验室空闲时持续占用 CPU；需要连续观察性能统计或
执行基准时，再显式切换到 `fixed` 或 `max`。PassThrough `StatOverlay` 每 250 ms 发布一个
采样窗口的平均帧间隔和平均 CPU 帧耗时，并作为 Portal 单独重建，不触发布局或基础场景
Mesh 重建。`dirty` 模式显示 `Redraw Hz`：它是事件驱动重绘频率，不等同显示器刷新率。

## 分层

- `ui/showcase.eui.xml`：产品壳、导航、分类页和当前声明式控件示例；
- `ui/showcase.eui.css`：使用 EUI 语义 `token(...)` 的 Showcase 外观层；
- `src/native.rs`：只通过 Rust API 提供的 EUI 控件，以及 `eui_components` 预览；
- `src/ui.rs`：路由、绑定、事件处理和真实宿主渲染指标。

自定义工厂仅属于示例应用，不会把 `eui_components` 或产品结构反向引入 `eui`。
`EditorWorkspaceShell` 预览同时覆盖 Activity Bar 与 Side Bar：48 px rail、Primary/Global
分组、Badge、Tooltip、键盘切换、再次点击折叠、Overflow 以及右键固定/隐藏。
Layout 页面包含使用共享命名 image atlas 的 NineSlice Frame Brush，用于核对四角、边缘和
中心拉伸，并显示 16 shared vertices 的性能契约。
同页 SDF Frame 使用 atlas distance metadata 与运行时 shader 解码，独立展示 fill、stroke、
glow 和缩放边缘；它用于视觉验收，不代表普通 Frame 默认切换为纹理路径。

顶部 `Dark / Light` 与 `Compact / Comfortable` 是可交互验收入口。Showcase 在切换时按新的
Theme 重新解析声明式 CSS Token，并让根 Canvas、基础容器、组合控件和状态栏使用同一外观；
切换使用 `DeclarativeUi::set_theme` 原地更新，保留 Widget ID、未提交输入、当前页面与字体
图集及其 Retina 缩放；不会重新构建组件实验室。

展示计数按左侧六类 EUI 组件汇总：7 + 6 + 11 + 7 + 5 + 13 = 49，加 7 个组合控件，
合计 56；这是展示清单数量，不是声明式工厂注册的标签数量。

Navigation 页包含声明式 `Breadcrumb`：单级默认路径、祖先激活、整体禁用、空路径和
230 px 窄容器中的长路径；长路径还包含重复标签与禁用祖先。点击可用祖先或使用键盘
导航后，示例状态和底部状态栏显示 `UiSelectionKey`，区分显示名称与稳定身份。
可用 `UI_SHOWCASE_PAGE=navigation cargo run --locked -p ui_showcase` 直接打开。

Data Display 页的 Rust API 示例包含完整 Inspector：可搜索属性、Collapse 分类、收藏、
已修改过滤、高级属性、默认值恢复，以及由标准 TextInput/Switch/Select/Number Widget
组成的属性行。

Frame CPU mesh 对比使用 `cargo bench -p eui --bench frame_render`，分别覆盖 1000 个
analytic、NineSlice 和 SDF fill/stroke/glow Frame。

## 验收证据

- `cargo test -p ui_showcase`：构建、路由和首帧几何；
- `cargo run -p ui_showcase`：桌面指针、键盘、浮层、滚动和视觉检查；
- `cargo check -p ui_showcase --target wasm32-unknown-unknown`：Web 目标编译；
- `cd examples/eui/ui_showcase && trunk serve`：浏览器 WebGPU、输入、浮层和视觉检查；
- 桌面运行与 wasm 编译都不能替代实际浏览器验收。

## 性能基准

Showcase 同时是 EUI 的消费方性能基准，覆盖历史兼容帧、transition 完成后的真正干净帧，
以及 12 帧 Drawer Portal 动画：

```bash
cargo bench -p ui_showcase --bench showcase
```

常规渲染应保持一个 GPU batch/draw call；CPU paint range 数只用于验证 painter order，
不应再直接转化为 draw call。完整口径见
[EUI 性能架构](../../../eui/docs/performance.md)和
[性能基准测试](../../../docs/development/performance-benchmarking.md)。

## 图标资源验证页

```bash
UI_SHOWCASE_PAGE=icons cargo run --locked -p ui_showcase
```

也可点击左侧“图标资源”。此页注册 51 个 Cell SVG 和 3 个测试资源，全部使用同一
`IconResourceContext` 与图片图集。搜索/分类、16/20/24/32 px、来源详情和复制引用用于
维护检查；Tree、Tab、ActivityBar 与 Workbench 使用正式控件。向 Workbench 输入文字后，
移动页面到 Primary / Secondary / Panel，再切换主题，检查图标与输入内容保留。

“错误与恢复”提供缺失引用、清空、重复注册、非法 SVG、同 key 替换和预算不足场景。
重复/非法输入验证真实共享库的原子拒绝行为，预算场景使用隔离的小预算实例；成功替换
只针对专用 live 包。状态区显示结果，统计按钮显示准备后的快照，不通过持续刷新制造绘制。
该页不负责文件导入、磁盘持久化或画布三角化。新增图标流程见
[`cell_icons` 维护说明](../../../icons/README.md)。
