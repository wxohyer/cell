# EUI 运行时资源

这里仅保存由 EUI 通用能力在运行时加载的共享资源，例如字体和通用图标。视觉探索稿、
评审截图和设计源文件应放在 [`../../design/`](../../design/README.md)。

新增资源时应说明许可证、来源、格式、加载位置以及桌面和 Web 的兼容性。应用专属资源
放在对应的 `app/*/assets/`，不要为了方便把它们提升为 EUI 共享资源。

## 目录

- [`fonts/`](fonts/)：Cell 自带字体与许可证；
- [`icons/`](icons/README.md)：跨应用共用的运行时 SVG 图标。

`assets/fonts/` 保存 Cell 自带的最终 fallback 字体。`eui/build.rs` 会拒绝 Git LFS
pointer、空文件、损坏的 SFNT/TTC 目录和越界字体表，避免应用在 VSCode 启动后才因字体
解析失败而崩溃。内置字体保证系统字体不可用时仍能启动，但不再是 Desktop 的唯一默认
字体来源。

应用字体通过 `FontManager::register_font` 注册；系统字体通过字体族发现，不允许应用或
Widget 猜测 macOS/Windows 字体路径。字体注册错误应处理 `FontLoadError`。
