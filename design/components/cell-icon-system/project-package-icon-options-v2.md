# Cell 项目打包图标候选 v2

## 元数据

- 状态：`review`
- 最后更新：2026-08-31
- 格式：SVG
- 标准画布：24 × 24
- 默认描边：1.75 px
- 目标语义：一个 Cell 项目及其全部资源已经被打包为整体

[![Cell 项目打包图标候选 v2](project-package-icon-options-v2.svg)](project-package-icon-options-v2.svg)

## 三个候选

| 方案 | 文件 | 主要语义 | 特点 |
| --- | --- | --- | --- |
| A 正面包装箱 | [`project-package-box`](icons/project-package-box.svg) | 关闭的包装箱 | 最直观，轮廓稳定，不表现内部资源 |
| B 等距包裹 | [`project-package-parcel`](icons/project-package-parcel.svg) | 带封装带的立体包裹 | 更有空间感，但需要与 3D Scene 图标保持区分 |
| C 资源束带包 | [`project-package-bundle`](icons/project-package-bundle.svg) | 多层内容被束带封装 | 更偏数字归档和工程资源包 |

三个方案都刻意删除了旧稿中的折角文档、资源类型和层级细节。选定方向后再把最终文件命名
为 `project-document.svg`，同步设计说明，并决定是否进入 `eui/assets/icons/`。
