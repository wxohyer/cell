# Cell 应用图标

六份 SVG 来自用户于 2026-09-07 提供的品牌稿，`source/` 原样收录。
这是应用身份资源；ProjectBrowser、AssetView、Hierarchy 的界面图标仍使用现有 builtin 图标包。

| 原稿 | 用途 |
| --- | --- |
| [app-dark](source/cell-icon-app-dark.svg) | Windows/Linux 默认窗口图标；macOS 可显式选用的深色底座 |
| [app-light](source/cell-icon-app-light.svg) | macOS Dock/Finder 打包默认图标，浅色底座与蓝青渐变标志 |
| [primary](source/cell-icon-primary.svg) | 透明背景彩色品牌标志 |
| [flat-blue](source/cell-icon-flat-blue.svg) | 固定蓝色品牌标志 |
| [current-color](source/cell-icon-current-color.svg) | 跟随界面颜色的品牌标志 |
| [small](source/cell-icon-small.svg) | 小尺寸符号，Web favicon 使用蓝色派生版 |

## 接入

- `cell_icons::app::window_icon_rgba()` 在 `builtin` feature 下提供默认深色 256 px RGBA。
- Cell Editor、Blueprint/UI/Scene Workbench、旧版 Cell Blueprint 和 Cell App 的原生入口均设置窗口图标。Windows/Linux 由窗口系统显示；macOS 使用下述应用包的 ICNS。
- 三个现有 Web HTML 入口通过 Trunk 复制 `web/`，使用 SVG/32 px PNG favicon 和 180 px Apple touch icon。
- `generated/` 包含六种图稿的 PNG、深浅两版 ICO/ICNS。ICO 已备齐，当前没有 Windows 安装器或 EXE 资源打包接入；窗口图标与 EXE 文件图标是独立入口。

## 重新生成和校验

在仓库根目录执行：

```sh
python3 scripts/generate_app_icons.py
python3 scripts/generate_app_icons.py --check
```

生成器使用锁定版本的 resvg 离线渲染受审查的品牌源文件，保留 SVG 滤镜。
不修改运行时图标导入器的安全限制；不把含滤镜的品牌 SVG 加入界面 builtin 包。
`checksums.json` 记录原稿、派生图片和 Web 资源摘要；`--check` 校验归档一致性。
`currentColor` 的 PNG 与 favicon 派生图固定使用 `#2F6DF2`，原始 SVG 保留主题能力。

## macOS 应用包

```sh
python3 scripts/package_macos_app.py cell_editor
python3 scripts/package_macos_app.py cell_editor --theme dark --output /tmp/cell-dark
```

当前为正式 Cell Editor 应用包生成图标。默认选用亮色 `cell-icon-app-light.icns`；深色版只在显式 `--theme dark` 时使用。默认输出 `target/app-bundles/<程序名>.app`，已有输出不会覆盖。
`--release` 生成优化构建。脚本写入 `CFBundleIconFile` 并复制 ICNS，执行本机临时签名；
生成物用于本机开发运行，未做发布公证。直接 `cargo run` 启动裸二进制不会拥有 Finder 应用包图标。

这些品牌原稿由用户授权用于本项目；本记录不额外授予第三方品牌使用权。
