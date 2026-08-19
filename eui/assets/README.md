# EUI 运行时资源

这里仅保存由 EUI 通用能力在运行时加载的共享资源，例如字体和通用图标。视觉探索稿、
评审截图和设计源文件应放在 [`../../design/`](../../design/README.md)。

新增资源时应说明许可证、来源、格式、加载位置以及桌面和 Web 的兼容性。应用专属资源
放在对应的 `app/*/assets/`，不要为了方便把它们提升为 EUI 共享资源。

`assets/fonts/` 中的 TTF/OTF 属于构建必需资源。`eui/build.rs` 会拒绝 Git LFS pointer、
空文件、损坏的 SFNT/TTC 目录和越界字体表，避免应用在 VSCode 启动后才因字体解析失败而
崩溃。新增字体必须先确保工作树中是已物化的真实文件；未被运行时引用的字体不要留在
本目录。应用动态字体使用 `FontAtlas::from_bytes` 或 `add_font_from_bytes` 并处理
`FontLoadError`，不得假设外部字节有效。
