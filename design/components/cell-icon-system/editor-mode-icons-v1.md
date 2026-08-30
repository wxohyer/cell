# Cell 编辑器入口图标 v1

## 元数据

- 状态：`review`
- 最后更新：2026-08-31
- 格式：SVG
- 标准画布：24 × 24
- 默认描边：1.75 px
- 目标位置：Workbench Activity Bar、编辑器切换器和文件类型入口

[![Cell 编辑器入口图标 v1](editor-mode-icons-v1.svg)](editor-mode-icons-v1.svg)

## 图标语义

| 图标 | 名称 | 核心轮廓 | 避免混淆 |
| --- | --- | --- | --- |
| [![code-editor](icons/code-editor.svg)](icons/code-editor.svg) | `code-editor` | 编辑器窗口与代码括号 | 不使用单独 `</>`，避免与 `compile` 重复 |
| [![blueprint-editor](icons/blueprint-editor.svg)](icons/blueprint-editor.svg) | `blueprint-editor` | 三个节点与连接路径 | 不复用单节点 `node` 图标 |
| [![scene-3d-editor](icons/scene-3d-editor.svg)](icons/scene-3d-editor.svg) | `scene-3d-editor` | 等距线框立方体 | 不加入固定 XYZ 颜色，状态色由主题决定 |
| [![ui-editor](icons/ui-editor.svg)](icons/ui-editor.svg) | `ui-editor` | UI 画布、选中控件与鼠标指针 | 不再使用通用窗口布局，直接表达可视化 UI 编辑 |

## 评审要求

- 在 16、20、24 px 下仍能凭轮廓区分四种编辑器；
- 默认、Hover、Active 三种状态只改变 `currentColor`，不改变路径；
- Activity Bar 当前项可用 Accent 背景或左侧指示条，但图标本身不保存业务颜色；
- 评审批准后再复制到 `eui/assets/icons/` 并纳入运行时图标清单。
