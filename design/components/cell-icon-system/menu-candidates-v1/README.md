# 菜单图标候选 v1

用户于 2026-10-22 提供的 9 个图标，按原顺序整理。设计来源包保留原始整理状态；这 9 项现已注册到正式内置图标包 `cell/menu/`，未替换现有菜单。

## 规格

- 标准画布：24 × 24，透明背景、`currentColor` 单色填充，保留原始填充规则和路径。
- 尺寸：16 / 20 / 24 / 32 逻辑像素。均为等比缩放规格，不冒充逐尺寸光学校正。
- 前六个保留原 24px 坐标；后三个从遮罩 URL 下载真实 SVG，保留比例并居中放入 20px 内容框。
- 浏览器专用 aria/class/style/mask 包装不进入运行源。原始 SVG 与版权说明保存在 sources/。
- [manifest.json](manifest.json) 复用正式 `cell.icon_pack` 格式，独立命名空间 `cell-menu-candidates`，可用于隔离验证。
- [sources.json](sources.json) 记录来源、原始 viewBox、SHA-256 和规范化方式。

## 清单

| 顺序 | 名称 | 含义 | 标准 SVG |
| --- | --- | --- | --- |
| 1 | `grid-2x2` | 四格网格 | [24px](assets/grid-2x2.svg) |
| 2 | `folder-plus` | 新建文件夹 | [24px](assets/folder-plus.svg) |
| 3 | `sparkles` | 星光 | [24px](assets/sparkles.svg) |
| 4 | `library` | 书籍／类库 | [24px](assets/library.svg) |
| 5 | `plug` | 插件／连接 | [24px](assets/plug.svg) |
| 6 | `bolt` | 闪电／执行 | [24px](assets/bolt.svg) |
| 7 | `magnifying-glass-chart` | 图表搜索 | [24px](assets/magnifying-glass-chart.svg) |
| 8 | `rocket` | 火箭 | [24px](assets/rocket.svg) |
| 9 | `diagram-project` | 节点关系图 | [24px](assets/diagram-project.svg) |

尺寸变体位于 `assets/variants/16/`、`20/`、`32/`。正式应用可通过 `cell/menu/` 引用新图标，来源包本身不被运行时读取。

## 验证

使用 Cell 正式 IconPack/Registry 与 SVG 光栅后端隔离加载，9 × 4 尺寸 × 2 DPI = 72 项检查通过，
各图标均有非透明内容；另生成明暗主题预览供检查。验证使用 GPT-6.1 sol low。
整理阶段仅隔离验证；随后接入正式图标库，并在 ui_showcase 的 Icons 页面提供集中展示。
