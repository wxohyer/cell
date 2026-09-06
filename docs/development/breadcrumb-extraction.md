# 通用面包屑抽取

基线 `a6f347c`，2026-09-06。

Project Browser 原先自己维护面包屑布局、命中矩形、按压状态与绘制。现在由正式
`eui::Breadcrumb` 负责通用表现和输入，Browser 仅从当前 source/entry 计算祖先列表，
将稳定 key 映射回导航目标，经原有 reducer 更新导航历史与 Asset View。

- EUI 不依赖 Project、存储或资源目录；程序化路径更新不发送导航 Action。
- 用户操作发送 `Activated + Selection { key, index }`；Browser 只认当前路径的稳定 key，
  不用过期 index、标签或另一 source 的同名目录导航。
- 源控件进入普通 Widget 子树，由 Scene 统一处理指针、焦点、主题与无障碍；Browser
  不再保留面包屑专用绘制/命中状态。
- 左右/Home/End 移动键盘焦点，Enter/Space 激活；禁用、失焦、Cancel 与路径更新
  取消旧按压。窄宽度裁剪，键盘将焦点项移入视野；当前版本没有省略菜单。
- Rust 与声明式入口、主题和样式见 [Breadcrumb 用法](../../eui/docs/components.md)。
  Showcase 的 Navigation 页提供默认、交互、禁用、空和窄长路径示例。

## 验证

- `cargo test --locked -p eui -p eui_components -p ui_showcase -p cell_editor`：23 组，616 项通过，
  1 项原有 release-only 实验忽略。含新增控件 11 项、声明式 3 项、Browser 2 项、Showcase 1 项。
  [测试日志](evidence/breadcrumb-2026-09-06/tests.txt)；首次整体验证发现注册表数量断言需从 52
  更新至 53，保留[首次日志](evidence/breadcrumb-2026-09-06/tests-first.txt)。
- 相同四包严格 Clippy 与 WASM 检查通过，正式编辑器与 Showcase 原生构建通过。最后仅修正
  Showcase 展示计数（49 EUI + 7 组合 = 56），增量重建后在窗口核对；不冒称为工厂标签数量。
- 原生 Showcase 实际点击输出 assets key，Home/Enter 输出 workspace key；深浅主题、禁用
  外观与空/窄路径显示已检查。专用自动化验证禁用项与取消不激活；不把一次工具点击失败当作
  禁用行为证据。
- 正式编辑器隔离工程 `/tmp/CellBreadcrumbAcceptance.cell`：进入 Assets/Materials，点击
  Breadcrumb 的 Assets 返回祖先，后退恢复 Materials，前进回到 Assets；隐藏 Source Tree
  后仍能 Home/Enter 返回根目录，属性与 Asset View 同步。
- [7 张原始截图清单](evidence/breadcrumb-2026-09-06/gui/manifest.json)附时间及 SHA-256；
  Showcase 最终深色图为计数修正后版本，其余 Showcase 图拍于同控件代码、计数修正之前。
  [构建二进制摘要](evidence/breadcrumb-2026-09-06/binaries.json)记录最后可执行文件。
- 本轮未运行真实 Web 浏览器或 Windows GUI；WASM 编译与 Mac 交互为独立验证声明。

验收后保留 Showcase Navigation 页面及隔离工程的 Browser 窗口供复核。
