# M6 Inspector 结构与交互设计

2026-09-25。**实际运行界面是唯一外观基准**：[选中 Button 的当前 UI Inspector](evidence/cell-editor-modularization-m6/ui-inspector-current.png)、
[M0 Scene 选中对象](evidence/cell-editor-modularization-m0/scene-current.png)以及
[M0 Blueprint](evidence/cell-editor-modularization-m0/blueprint-current.png)。
[可编辑结构稿](../../design/products/cell-editor-family/screens/inspector-proposals-from-current-ui-m6.svg)
和[审阅图](../../design/products/cell-editor-family/screens/inspector-proposals-from-current-ui-m6.png)
只展示本轮增量布局，不替代运行截图，不改变 Workbench、色彩和 Tab 结构。

参照 [Epic UMG Slots](https://dev.epicgames.com/documentation/en-us/unreal-engine/umg-slots-in-unreal-engine)：
Slot 类型由父 Panel 决定，Grid 的行列和 Canvas 的 Anchor 不是同一组字段；
[UMG Anchors](https://dev.epicgames.com/documentation/en-us/unreal-engine/umg-anchors-in-unreal-engine-ui)
区分点锚、拉伸预设及相应偏移。[Unity Transform](https://docs.unity3d.com/6000.0/Documentation/Manual/class-Transform.html)
将本地 Position/Rotation/Scale 按 XYZ 展示，旋转以度显示并支持约束比例；
[Mesh Renderer](https://docs.unity3d.com/6000.0/Documentation/Manual/class-MeshRenderer.html)
按材质条目展示引用。Cell 只借其交互组织，不复制类型或让槽数组下标成为持久身份。

## UI Inspector

当前 Button 的右栏是连续的 `(String,String)` 行和一个共享 TextInput。改造后保留名称、
文本、可见等现有作者字段及焦点租约，将父 Slot 分组置于控件属性下：

- 根节点无父 Slot。选中子节点时显示真实父容器与对应槽类型；换父容器后只呈现该
  父类型支持的字段。Overlay/Grid/Dock/Linear/Wrap 与 Anchor 不能混成一种通用位置。
- 宽高采用现有 `Auto/px/%` 语义；四边 Margin 是父 Slot 值，不与容器 Padding 混淆。
  对齐用横向与纵向四态按钮组，并保留键盘/辅助技术标签；Pivot 与对齐分开。
- 只有 AnchorPanel 父槽显示 9 点加水平/垂直/双向拉伸预设，旁边明确“保持当前矩形”
  与“重置偏移”。若预览几何租约过期，拒绝保矩形转换并说明原因；一次确认是一条
  Project Command，取消不改作者历史。多选只展示共同可编辑字段，mixed 不伪装成 0。
- 复用现有 InputNumber/TextInput 的编辑缓冲，不因每一帧 Draft 或属性回显重建子树。
  一个字段的身份绑定 Project、文档、节点、字段名、Revision 与选择 generation。

已落地的交互保持运行界面的右栏行高与配色：选中子控件才出现
`Slot（实际父容器）`；对齐值使用四态点击条，Anchor 的十二个预设由右栏弹层
选择。四边 Margin 继续用各自的现有 Slot 字段输入，尚未实现结构稿的十字控件。

## Scene Inspector

当前实现已声明式使用 9 个 InputNumber，但逐轴垂直排列。保持原控件 ID、step、
Revision 与 `SceneUi` Draft 路径，把每组 Position、Rotation、Scale 改成一行 XYZ
紧凑输入，轴字母具备颜色与文字。Position 明确单位米、Rotation 度、Scale 无单位；
默认仍是 Local。只编辑位置/缩放时不得重算未改的 quaternion。比例锁只在完整 TRS
Draft 与现有非零缩放约束内联动，确认一次事务，Gizmo 与 Inspector 使用同一 Draft。

材质区保留 Cell 稳定槽 key、当前继承/无材质/覆盖三态与 pin 版本，不模仿 Unity
把增加数组元素映射为末子网格重复渲染。Model 资源行与只读 mesh 摘要由当前已授权
快照提供；没有授权数据时显示占位，不猜路径或提交假写入。

本轮三轴行沿用原九个 `InputNumber` 的 ID、步进、Draft 和提交路径。材质选择、
版本固定、继承/覆盖展示沿用当前运行控件；只读 mesh/Prefab 图元摘要已从
授权快照生成并缓存。比例锁与复杂资源选择行仍待实现，
不能把结构稿上的示意当作已交付功能。

## Blueprint Inspector

[M0 当前运行截图](evidence/cell-editor-modularization-m0/blueprint-current.png)显示
Branch 节点的名称、启用、位置和布尔值是右栏行式字段。通用字段和 Print String、
Format Text 等节点族字段仍由 Blueprint 前端投影，保留当前选中高亮、行距和窄栏
尺寸。布尔行单击复选状态，直接提交同一 `SetProperty`，不用先打开文本输入。

## 共用组件与验证

`eui_components` 已提供三轴行、对齐选择和 Anchor 预设选择的展示机制；
领域前端把动作转成有身份的编辑意图。Margin 十字控件和资源引用行尚未落地。
验证覆盖窄右栏、Tab/分屏、键盘、IME、拖动 Draft、取消、
Undo、保存重开、Web/macOS 行为与 M0 同夹具像素差异。新增 UI 差异仅应出现在
Inspector 对应区域；M7 用同一项目记录输入至回显 P95/P99。
