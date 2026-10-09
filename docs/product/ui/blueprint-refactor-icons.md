# Blueprint 重构图标使用规范

- 状态：`approved`
- 版本：v1；确认日期：2026-10-07
- 范围：已授权的统一图标设计、正式资源与消费规则；不表示 GUI 已实现或验收。

设计与完整映射见[Blueprint refactor icons v1](../../../design/products/cell-blueprint-refactor/README.md)、
[映射 JSON](../../../design/products/cell-blueprint-refactor/icon-mapping-v1.json)；
正式来源为[Cell manifest](../../../icons/packs/cell/manifest.json)，接入规则见[图标包](../../../icons/README.md)。

## 正式引用与语义

注册 `cell_icons::builtin::pack()`，各入口共享 `IconRef` / 生成常量。
运行时只读取正式包；设计 HTML/SVG 是评审快照，不得作为应用来源或复制 path 到控件。
以下常量位于 `cell_icons::builtin`，对应 key 为 `cell/<模块>/<常量的小写 kebab-case 名称>`。

| 用途 | 常量 | 使用约束 |
| --- | --- | --- |
| 图折叠 / 展开 | `editor::COLLAPSE_NODES` / `EXPAND_NODES` | 图容器与相反箭头；不同于面板展开箭头 |
| 提取函数 / 函数身份 | `editor::EXTRACT_FUNCTION` / `FUNCTION` | 提取是动作，函数是资源或调用身份 |
| 变量 / 注释 | `editor::VARIABLE` / `COMMENT` | 注释没有执行语义 |
| 普通 / 命名重路由 | `editor::REROUTE` / `NAMED_REROUTE` | 连线点与标签轮廓；命名文本仍显示 |
| 横向对齐 | `editor::ALIGN_LEFT` / `ALIGN_CENTER_X` / `ALIGN_RIGHT` | 左边、水平中心、右边 |
| 纵向对齐 | `editor::ALIGN_TOP` / `ALIGN_CENTER_Y` / `ALIGN_BOTTOM` | 顶边、垂直中心、底边 |
| 等距分布 | `editor::DISTRIBUTE_HORIZONTAL` / `DISTRIBUTE_VERTICAL` | 水平或垂直间隙；不同于自动布局 |
| 自动布局 | `editor::AUTO_LAYOUT` | 自动排列，不替代对齐或分布动作 |
| 纯 / 非纯函数 | `editor::FUNCTION_PURE` / `FUNCTION_IMPURE` | 配合 Pure / Impure 标签；由语义结果决定状态 |
| 显示 / 隐藏内容 | `actions::VISIBILITY` / `HIDDEN` | 表示内容显示状态 |
| 公开 / 私有访问 | `actions::UNLOCK` / `LOCK` | 配合 Public / Private 标签；不使用眼睛表示访问范围 |

菜单和属性行保留文字；独立图标按钮提供可访问名称与 tooltip。
纯度、成员公开性和命名重路由不得只依赖图形或颜色表达。

## 图标、字体与尺寸

所有尺寸为逻辑 px。图标为 Cell-owned Symbolic SVG，使用 `currentColor`；不使用字体字符或 emoji。
源统一圆头和圆角连接，消费者不改写描边或填充。

| 场景 | 图标 / 描边 | 字体角色、字号 / 行高 | 布局 |
| --- | --- | --- | --- |
| 菜单、列表、属性标签 | 16 / 1.5 | `FontRole::Ui`，14 / 22，常规 | 图标与文字间隔 8 |
| 纯度与公开性状态行 | 16 / 1.5 | `FontRole::Body`，14 / 22，常规 | 图标与标签间隔 8 |
| 常规工具栏动作 | 24 / 1.75 | 有标签时 `FontRole::Ui`，14 / 22 | 图标槽 24，按钮区域至少 32 × 32 |
| 分组标题 | 可选 16 / 1.5 | `FontRole::Title`，16 / 24，Semibold | 不用放大动作图标替代标题 |
| 辅助说明、只读元信息 | 可选 16 / 1.5 | `FontRole::Body`，12 / 18，常规 | 不用小字承载唯一动作名称 |
| 标识符、变量名、代码值 | 可选 16 / 1.5 | `FontRole::Code`，12 / 18，常规 | 保留中文与缺字回退 |

字体由 EUI FontManager / 主题角色解析，不新增字体资源或硬编码系统字体。
14 px 正文与 16 px 标题对应当前 [EUI Typography](../../../eui/src/style.rs)；
12 px 辅助/代码字号和间距是本产品的已批准消费规则，不声称所有消费入口已经采用。
评审页的展示字体不构成运行时字体规范。

16 px 必须选择正式 16 px 光学源；2× DPI 请求 32 × 32 栅格但逻辑尺寸仍为 16。
24 px 使用默认设计源；20/32 等其他逻辑尺寸遵守图标包选择机制，不宣称已有独立光学稿。
画布缩放使用正式矢量来源。小图标不得把 24 px 源直接缩到 16 来替代光学源。

## 状态着色

| 状态 | 图标与文字规则 |
| --- | --- |
| 默认 | 图标和主标签使用主题 `palette.text`；说明使用 `palette.muted` |
| 悬停 / 按下 | 图标保持可读，用宿主交互表面表达状态；不改变形状或描边 |
| 选中 / 强调 | 图标使用 `palette.accent`；普通底色上的标签仍用可读文本色，强调色表面用 `palette.on_accent` |
| 键盘聚焦 | 宿主显示焦点环；不能只靠图标换色表达焦点 |
| 禁用 | 图标可使用默认色 40% opacity；同时禁用动作，不将此低对比样式用于可操作内容 |
| 错误 / 危险 | 使用宿主语义错误色并配合文字；重构、纯度或公开性自身不自动采用危险色 |

本规范要求可操作图标实色与所在表面对比至少 3:1，正文标签至少 4.5:1。
对比值针对完整覆盖色；抗锯齿边缘像素覆盖率较低。运行时主题必须在实际表面重新检查。
评审快照的 HEX 色仅为证据样本，不应复制为应用常量。

## 视觉证据与验收边界

[独立视觉检查记录](../../../design/products/cell-blueprint-refactor/visual-verification-v1.md)
覆盖全部 23 个映射项、原生 16 px 栅格及 4× 像素放大、深浅背景和普通/强调/禁用状态。
普通态对比为 11.28:1 / 12.19:1，强调态为 3.25:1 / 4.46:1；40% 禁用态为 2.19:1 / 3.11:1。
强调态图标颜色不应用作普通底色上正文标签的唯一前景。

本轮接受图标设计和使用规范，设计稿维持 `implemented`。
完整 Blueprint GUI、真实字体、主题绑定、键盘与 tooltip、Web 及设备 DPI 验收尚未完成；
这些门禁通过后才能将对应产品运行证据标为 `verified`。
