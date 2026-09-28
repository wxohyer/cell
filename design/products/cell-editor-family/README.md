# Cell 编辑器家族视觉稿

## 元数据

- 状态：`draft`
- 最后更新：2026-08-31
- 目标平台：macOS / Windows / Linux / Web 桌面布局
- 生成画布：1586 × 992（16:10 概念稿）
- 布局基线：[EUI Workbench](../../components/eui-workbench/README.md)
- 视觉基线：[UI 设计系统](../../../docs/product/ui/design-system.md)

本组视觉稿探索 Blueprint、UI 与 3D Scene 三个编辑器如何共享同一套 Workbench
空间组织和视觉语言。它们是开发前的高保真方向稿，不表示对应功能已经实现；文字、图标、
间距和交互状态需要在方向批准后以可审查的 SVG 或 EUI 实现稿精确重建。

## 统一框架

- 固定使用 Title Bar、Activity Bar、Primary Side Bar、Editor Area、Secondary Side Bar、
  Bottom Panel 和 Status Bar。
- `项目文件`、`历史记录`、撤销/重做、输出和问题面板在三个编辑器中保持同一位置与语义。
- 共享 `#0C1015` 应用背景、`#171C23` 顶栏、`#151A21` 停靠面板、`#28323D`
  工作画布、`#3FB2FF` 强调色以及 1 px 分隔线。
- 业务编辑器只替换中央工作面、左侧工具内容、右侧 Inspector 和底部业务页签。

## 视觉稿

### TitleBar 主工具栏

[TitleBar 编辑器主工具栏 v1](screens/titlebar-editor-toolbar-v1.md)：三种中槽组织方向，覆盖文档目标标识、
运行控制与窄窗口菜单。状态为待选择提案，详细行为与分阶段实施见
[设计与实施规划](../../../docs/architecture/editor-titlebar-toolbar.md)。

### Web Splash

[![Cell Editor Web Splash：万象星海 v7](screens/web-splash-cosmic-ark-v7.png)](screens/web-splash-cosmic-ark-v7.png)

v7“万象星海”将星舟细胞缩小并推向中远景，通过深黑负空间、星河消失点和多级世界珠尺度
把宇宙本身提升为主叙事。详细说明见
[万象星海 v7](screens/web-splash-cosmic-ark-v7.md)。

[![Cell Editor Web Splash：星舟细胞 v6](screens/web-splash-cosmic-ark-v6.png)](screens/web-splash-cosmic-ark-v6.png)

v6“星舟细胞”将最大世界珠缩小到约 2/3、方舟放大约一倍，并以能量罩、中心核心和分布式
动力单元建立“飞船 × 细胞”的双重意象。详细说明见
[星舟细胞 v6](screens/web-splash-cosmic-ark-v6.md)。

[![Cell Editor Web Splash：星河远舟 v5](screens/web-splash-cosmic-ark-v5.png)](screens/web-splash-cosmic-ark-v5.png)

v5“星河远舟”拉远镜头并将方舟缩到画面三分之一以内，使星河和小千世界重新成为主空间，
同时完整保留密封船体与能量罩。详细说明见
[星河远舟 v5](screens/web-splash-cosmic-ark-v5.md)。

[![Cell Editor Web Splash：护界方舟 v4](screens/web-splash-cosmic-ark-v4.png)](screens/web-splash-cosmic-ark-v4.png)

v4“护界方舟”将开放式巨构改为完全密封的文明级星际方舟，并增加包裹整船、具有折射与
干涉反馈的透明能量罩。详细说明见
[护界方舟 v4](screens/web-splash-cosmic-ark-v4.md)。

[![Cell Editor Web Splash：星海小千 v3](screens/web-splash-cosmic-ark-v3.png)](screens/web-splash-cosmic-ark-v3.png)

v3“星海小千”将空舟提升为文明尺度的星际方舟，并用多层世界壁、独立山河云海和运行天轨
强化“小千世界珠”。详细说明见
[星海小千 v3](screens/web-splash-cosmic-ark-v3.md)。

[![Cell Editor Web Splash：空舟万象 v2](screens/web-splash-cosmic-ark-v2.png)](screens/web-splash-cosmic-ark-v2.png)

v2“空舟万象”以星际空舟和半透明世界珠表达思想的承载与孕育，将速度感藏在航向、星云流势
和空间纵深中。详细说明见
[空舟万象 v2](screens/web-splash-cosmic-ark-v2.md)。

[![Cell Editor Web Splash v1](screens/web-splash-v1.svg)](screens/web-splash-v1.svg)

“思想的超跑 × 一方小天地”的 Web Bootstrap 方向稿。WASM、GPU 与 EUI 首帧准备期间使用
真实阶段状态，不显示虚假百分比；详细说明见
[Web Splash v1](screens/web-splash-v1.md)。

### Blueprint Editor

[![Blueprint Editor 工作台 v1](screens/blueprint-editor-workspace-v1.png)](screens/blueprint-editor-workspace-v1.png)

参考 UE5 Blueprint：节点库、图画布、彩色 Pin 与连线、Details、运行/编译和图历史。

### UI Editor

[![UI Editor 工作台 v1](screens/ui-editor-workspace-v1.png)](screens/ui-editor-workspace-v1.png)

参考 UE5 UMG：控件库、层级树、响应式设计画布、Inspector、绑定与 EUI XML/CSS。

### Scene Editor

[![Scene Editor 工作台 v1](screens/scene-editor-workspace-v1.png)](screens/scene-editor-workspace-v1.png)

参考 Unity 3D：项目资源、场景层级、Scene/Game 视口、Transform Gizmo、组件 Inspector、
项目/控制台/历史面板。

[Scene 材质绑定属性区 v1](screens/scene-material-bindings-v1.md)：沿用当前实际 Inspector，
补充单实例材质选择、固定版本、来源与显式启用/只读状态。

[Scene 视口环境与 Gizmo v2](screens/scene-viewport-tools-v2.md)：沿用已确认工具位置，
补充默认网格与天空、导航、物体变换的布局与交互设计、分期施工及验收；已批准并进入分阶段施工。

## 生成提示词摘要

三张稿共同使用 `ui-mockup` 高保真桌面编辑器提示，要求复用 Cell Workbench 的深色主题、
紧凑密度、停靠面板、青色强调和共享文件/事务入口，并禁止玻璃拟态、营销文案、透视设备框
与宣传图风格。三张业务提示分别限定为 UE5 Blueprint 节点编辑、UE5 UMG 响应式 UI 设计、
Unity 式 3D 场景与组件编辑。

## 本轮评审重点

- 三个编辑器的共享区域是否足够稳定，尤其是文件系统与事务历史的位置；
- Blueprint 的节点画布、UI 的设计/预览/绑定、Scene 的 Scene/Game 是否代表正确的核心任务；
- 右侧 Inspector 是否应在三个编辑器中保持同宽、同字段结构和同组件折叠规则；
- 底部历史是否作为独立 View Container，还是与输出/控制台共享一个可切换容器；
- 视觉密度是否适合长期专业编辑，而不是只适合展示。
