# Cell 项目身份图标候选 v3

## 元数据

- 状态：`review`
- 最后更新：2026-08-31
- 格式：SVG
- 标准画布：24 × 24
- 默认描边：1.75 px
- 目标语义：正在创建、打开和编辑的 Cell 项目，而非导出包或发布包

[![Cell 项目身份图标候选 v3](project-identity-icon-options-v3.svg)](project-identity-icon-options-v3.svg)

## 三个候选

| 方案 | 文件 | 参考逻辑 | 主要语义 |
| --- | --- | --- | --- |
| A 项目文件 | [`project-identity-file`](icons/project-identity-file.svg) | UE `.uproject` | 文件轮廓承载简化 Cell C 核心 |
| B 项目缩略图 | [`project-identity-thumbnail`](icons/project-identity-thumbnail.svg) | UE Project Browser / Unity Hub | 用缩略图卡片识别具体项目 |
| C 工程容器 | [`project-identity-container`](icons/project-identity-container.svg) | Cell 独立方向 | 六边形容器承载简化 Cell C 核心 |

## 边界

- 三案表示日常编辑的项目身份，不使用包装箱、压缩包或发布语义；
- 简化 Cell C 核心仅取自现有品牌方向，不包含 Blueprint 节点、Agent 星芒或编辑器业务符号；
- B 适合项目列表和最近项目；A、C 更适合文件关联、树根节点和紧凑工具栏；
- 选定方向后再替换 `project-document.svg`，其余候选保留到评审结束。
