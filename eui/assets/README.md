# EUI 运行时资源

这里保存由 EUI 通用能力在运行时加载的资源，例如内置字体。共享图标源已统一迁入
[`icons/`](../../icons/README.md)，由独立图标包注册管理。视觉探索稿、评审截图和设计
源文件位于 [`design/`](../../design/README.md)，不作为运行时加载入口。

新增资源时应说明许可证、来源、格式、加载位置以及桌面和 Web 的兼容性。应用专属资源
放在对应的 `app/*/assets/`，不要为了方便把它们提升为 EUI 共享资源。

## 目录

- [`fonts/`](fonts/)：Cell 自带字体与许可证；
- [`icons/`](icons/README.md)：旧图标目录的迁移导航，不再保存运行时源文件；
- [`Cell 图标包`](../../icons/packs/cell/manifest.json)：分类、引用、来源与规格的统一清单。

新增或修改共享图标只维护 `icons/` 下的正式源和清单，不在这里、应用目录和设计目录
双写运行时副本。应用专属图标可通过应用自己的图标包接入相同注册机制。

`assets/fonts/` 保存 Cell 自带的最终 fallback 字体。`eui/build.rs` 会拒绝 Git LFS
pointer、空文件、损坏的 SFNT/TTC 目录和越界字体表，避免应用在 VSCode 启动后才因字体
解析失败而崩溃。内置字体保证系统字体不可用时仍能启动，但不再是 Desktop 的唯一默认
字体来源。

应用字体通过 `FontManager::register_font` 注册；系统字体通过字体族发现，不允许应用或
Widget 猜测 macOS/Windows 字体路径。字体注册错误应处理 `FontLoadError`。
