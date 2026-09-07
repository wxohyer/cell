# Cell Blueprint 程序图标 v1

本目录保留 2026-08-13 的历史设计与效果图同步来源。正式应用图标已由
[2026-09-07 用户提供的品牌资源](../../../../icons/assets/app/README.md)替代；
下文使用规则仅适用于本目录历史稿件。

## 元数据

- 状态：`historical`
- 最后更新：2026-08-13
- 主画布：1024 × 1024
- 主文件：[app-icon-v1.svg](app-icon-v1.svg)
- 尺寸预览：[app-icon-preview-v1.svg](app-icon-preview-v1.svg)
- 目标：macOS、Windows、Web

## 主图标

[![Cell Blueprint 程序图标](app-icon-v1.svg)](app-icon-v1.svg)

## 尺寸与环境预览

[![Cell Blueprint 程序图标尺寸预览](app-icon-preview-v1.svg)](app-icon-preview-v1.svg)

## 设计语义

- 深蓝黑圆角底座代表稳定、专业的图形化开发环境。
- 青色弧形连接构成抽象字母 **C**，同时表达 Blueprint 连线和 Cell 产品名。
- 三个连接点代表事件、数据和执行结果，也保证小尺寸仍有明确节奏。
- 开口处的紫色星芒代表未来 Agent 能力：它参与设计，但不取代蓝图主体。
- 背景网格只在大尺寸隐约可见，32 px 以下自动融入底色，不制造噪声。

## 使用规则

- `app-icon-v1.svg` 是程序图标唯一主稿；其他设计不得手工复制图标路径或渐变定义。
  同步脚本将主稿转换为带命名空间的内部 `<symbol>`，写入尺寸预览和工作台效果图，因此
  Markdown 预览不依赖外部 SVG。VS Code/Cursor 会监听主稿，文档检查也会拒绝过期内容。
- 主图形不可旋转、拉伸或替换渐变色。
- Dock 和桌面图标使用完整圆角底座；窗口标题栏可仅使用中心 C/节点符号。
- 16 px 下允许隐藏紫色外发光，但保留紫色星芒实形。
- 不在图标内加入文字或版本号。
- 获批后从 1024 px 主稿生成 16、32、64、128、256、512 和 1024 px PNG，随后打包
  macOS `.icns` 与 Windows `.ico`；Web 使用 32 px favicon 和 180/192/512 px 应用图标。
