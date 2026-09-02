# Cell Editor Web Splash v1

## 元数据

- 状态：`review`
- 负责人：Codex / Cell
- 最后更新：2026-09-02
- 目标平台：Web 桌面布局
- 目标尺寸：响应式，视觉稿 1440 × 900
- 外部设计源：无，仓库内 SVG
- 关联产品规范：待批准后补充到 `docs/product/ui/`
- 关联实现：`app/cell_editor/index.html`（尚未接入）

## 目标

WASM、GPU 与首个 EUI Frame 准备期间不能只显示技术状态文本。Splash 需要同时传达：

- Cell 是思想的超跑，带来迅捷、顺滑、非线性的创造体验；
- Cell 也是属于用户的一方小天地，保持安静、专注和自主；
- 等待过程诚实可理解，不显示无法测量的虚假百分比。

## 核心画面

- 发光方格是 `Cell`：外层空间代表个人世界，内层核心代表正在形成的思想；
- 横向弧线是“安静赛道”，速度感来自轨迹、位移和留白，不使用跑车写实图；
- 主文案为“思想的超跑”，副文案为“让不一样的思想，在自己的一方小天地里尽情驰骋。”；
- 色彩沿用 Workbench：`#0C1015` 画布、`#171C23` 表面、`#3FB2FF` 强调色。

## 启动状态

| 状态 | 主状态文字 | 阶段标识 |
| --- | --- | --- |
| Bootstrap | 正在唤醒 Cell | BOOTSTRAP |
| WASM fetch/compile | 正在点亮思维引擎 | WASM |
| GPU 初始化 | 正在铺设思想赛道 | GRAPHICS |
| Project Provider/EUI | 正在打开你的小天地 | WORKSPACE |
| 首帧完成 | 准备出发 | READY |
| 失败 | 这次没有顺利点火 | ERROR + 可复制诊断 + 重试 |

阶段来自真实生命周期事件。下载大小不可用时使用不定长流光，不显示百分比；如果未来通过
`ReadableStream` 获得 Content-Length，才允许展示真实进度。

## 动效提案

- Cell 核心以 1.6 秒低振幅呼吸，透明度和光晕变化不触发布局；
- 三条轨迹以不同速度向右滑动，最大位移 48 px，制造加速感；
- 阶段切换时当前节点点亮，前序节点保持完成态；
- EUI 首帧成功后 Splash 用 180 ms 淡出并立即从 DOM 删除；
- `prefers-reduced-motion: reduce` 下停用轨迹位移，只保留阶段颜色切换。

## 图层与实现边界

Web Splash 属于平台 Bootstrap DOM：它出现时 EUI Scene 和统一 OverlayManager 尚未建立，
因此不能挂到 `EditorArea`，也不能伪装成 EUI Modal。它只覆盖 Web Canvas Bootstrap 阶段：

1. `index.html` 立即绘制 Splash；
2. JS/Rust 通过稳定启动阶段事件更新文字与标识；
3. GPU 与 EUI 首帧都成功后移除 Splash；
4. 首帧后的所有 Popup、Modal、Message 继续由 EUI `ApplicationLayerHost` 与唯一
   `OverlayManager` 管理。

## 响应式约束

- 宽度 ≥ 1100 px：文案与 Cell 图形左右构图；
- 720–1099 px：图形缩小并移到文案右上方；
- < 720 px：只显示品牌、主文案、简化 Cell 与加载阶段，隐藏英文长标和装饰轨迹；
- 安全区最小 24 px，文本最大宽度 620 px；首屏不能产生滚动条。

## 无障碍与失败恢复

- 主状态使用 `role="status" aria-live="polite"`，阶段装饰不重复朗读；
- 错误态使用 `role="alert"`，提供“重试”和“复制诊断”按钮；
- 对比度目标不低于 WCAG AA；
- Splash 最长等待不隐藏真实错误，原始错误仍写入 Console 和诊断区。

## 评审问题

1. “思想的超跑”是否作为正式品牌主张，还是仅用于启动体验？
2. 副文案是否保留“驰骋”，还是改成更安静的“生长”？
3. Cell 图形是否可以继续演进为应用图标/品牌符号？

## 评审记录

| 日期 | 结论 | 说明 |
| --- | --- | --- |
| 2026-09-02 | review | 第一版“安静赛道”方向，等待确认后实现 |

## 验证

- [ ] 已同步产品规范
- [x] 已映射到现有颜色与层级约束
- [ ] 已接入 Web Bootstrap
- [ ] 已完成 Web 首帧与错误态检查
