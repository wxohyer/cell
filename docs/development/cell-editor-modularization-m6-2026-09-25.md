# M6 Inspector 阶段记录

以当前程序实跑截图作外观基准：[Blueprint](evidence/cell-editor-modularization-m0/blueprint-current.png)、
[UI 选中 Button 原状](evidence/cell-editor-modularization-m6/ui-inspector-current.png)、
[Scene](evidence/cell-editor-modularization-m0/scene-current.png)。
[结构与交互设计](cell-editor-modularization-m6-design-2026-09-25.md)及其 SVG 是提案，
不能替代这些实跑画面。本阶段保持 Workbench、Tab、配色和编辑视口结构。

## 所有权与实现

- `frontend/{blueprint,ui,scene}/ui/inspector.eui.xml` 各自声明 Inspector 插槽；
  Scene 的字段布局与 CSS 也下沉其 frontend。Shell 只把三个模板合成到同一
  Workbench 的属性 TabView，运行时仍是原 UiScene、原控件 ID 和 ProjectSession。
- Scene 的位置、旋转、缩放沿用九个原 `InputNumber`，以共享的
  `AxisTripleField` 显示为三行 XYZ。`SceneUi` 的原 Draft、一次确认、取消及
  材质槽绑定继续工作。只读模型/网格摘要从已授权快照生成，以版本、选择和资源
  驻留代数缓存，不成为第二份作者数据。
- UI Inspector 根据实际父容器显示 Slot 分组；水平/垂直/交叉对齐由四态条操作，
  Anchor 预设由紧凑弹层选择。后端仍用原有 `StoredSlot` 验证与几何租约，
  只发一次带 Revision 的 `SetSlot/SetSlots`，未确认前不修改文档。
- Blueprint 布尔字段在右栏直接显示和单击切换复选状态，仍经原
  `BlueprintEditAction::SetProperty` 以及提交回执；其他节点族字段保留现有结构。

## 运行画面与边界

[UI 改造后](evidence/cell-editor-modularization-m6/ui-inspector-m6.png)与
[Blueprint 改造后](evidence/cell-editor-modularization-m6/blueprint-inspector-m6.png)以及
[Scene 改造后](evidence/cell-editor-modularization-m6/scene-inspector-m6.png)均由
完整 `CellEditor`、临时真实 ProjectSession、Metal GPU 离屏帧生成。它们证明当前
源码的绘制和 GPU 校验，不替代 Native 物理窗口或 Web 指针验收。UI 截图所选
Button 属于 OverlayPanel，因此不展示 Anchor 弹层；该动作由指针单测覆盖。
Scene 截图的三轴控件是本次可见差异；其他区域沿用当前运行态。

原规划中的 Margin 十字控件、Scene 等比缩放锁、复杂模型只读资源选择行，
以及把所有动态 Inspector 字段替换为声明式子树仍未完成。当前保留原可编辑字段，
不能把结构稿上的控件当作已经实现。M7 仍须分别验收真实 Native/Web 输入、
保存重开、共享资源压力和端到端响应 P95/P99。

## 验证

- `cargo test --locked -p blueprint_editor_frontend -p scene_editor_frontend -p ui_editor_frontend -p eui_components --lib --quiet`：
  四包 132/238/17/57 通过，另两个显式忽略。
- `cargo test --locked -p cell_editor --lib --quiet`：279 通过、19 个显式忽略；
  后续新增的 Prefab 网格摘要、窄弹层与 Blueprint 单击布尔测试分别定向通过。
- `cargo check --locked -p cell_editor --target wasm32-unknown-unknown`：通过。
- `python3 scripts/generate_icons.py --check`、`python3 scripts/check_docs.py`、
  `python3 scripts/workspace_dependencies.py --check`、`git diff --check`：通过。
- Blueprint/UI/Scene 的 Metal GPU 离屏截图分别通过验证作用域与非空像素检查；
  Scene 截图复用完整应用实际视图，内容见上文链接。
