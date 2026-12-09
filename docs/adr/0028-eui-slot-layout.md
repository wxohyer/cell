# ADR-0028：EUI 父级 Slot 与精确排列兼容边界

- 状态：采纳，分阶段实施
- 日期：2026-09-09
- 设计：[统一布局契约](../architecture/eui-layout-system.md)
- 实施：[阶段与验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/eui-layout-implementation-plan.md)

## 决策

父布局拥有子项的外部尺寸、边距、对齐和锚点。控件继续拥有内部文字、皮肤与内边距。
公共几何值和求解留在 EUI，不新建布局服务，不依赖编辑器或应用。
`MeasureInput` 将逐轴已确定尺寸与有限最大约束分开；有限 max 本身不是百分比基准。
`LayoutSupport::Slot` 是显式能力声明，`arrange_in_slot` 的矩形必须等于实际 bounds。
旧控件默认 `LegacyIntrinsic`，默认新接口单向桥接旧方法；既有 `layout` 调用不改变含义。
场景更新、绘制与快照共用根排列入口。旧 Scene 默认保留旧根尺寸；
`set_root_slot_layout(true)` 显式请求按视口精确安排支持 Slot 的根。
新 AnchorPanel/OverlayPanel 自身的 layout 已定义为填充分配区域。

新增 `AnchorPanel` 与 `OverlayPanel`，保留既有 Canvas 平移缩放和 Panel 滚动职责。
两个新容器将子项与 Slot 放在同一有序关系内；修改 Slot 前先验证，失败保留旧值。
显式尺寸或拉伸不得悄悄落到不支持精确排列的控件上。

新容器默认 `ChildrenOnly`：空白处可命中下层兄弟，子项正常命中。
禁用工具表面阻断下层输入但不接收事件；旧布局树保留旧禁用命中行为。
局部叠放使用普通子树、内容裁剪与绘制顺序，不产生第二套全局浮层栈。

## 兼容与取舍

不把旧控件的 width/height 或 Dock fr 重新解释为新 Slot。
新类型在构造及更新入口验证非有限数、非法比例、尺寸限制和相互冲突的配置。
包装器保留旧排列路径，并显式传递确定轴；滚动内容的无界轴不虚构百分比基准。

作者格式和声明式保存入口仍按实施计划独立推进；本决定不代表已迁移旧文档，
也不代表编辑器、Desktop 或 Web 的产品验收已经完成。

旧 HBox/VBox/WrapBox 为保留 `children()` / `children_mut()` slice 接口，父容器内部采用
WidgetId 关联的可选 Slot，并在替换、删除和重排时同步；不向外提供另一份可写 Slot 映射。
新定位容器直接将 Widget 与 Slot 保存在同一关系中。Grid 的行列和 Dock 的区域仍归父级拥有。

作者 schema 3 只保存有序边及 Slot，应用中的预览宿主持有运行时 Widget、资源和几何租约。
单内容关系使用不带尺寸参数的 Content；隐藏节点通过独立 Visibility 包装保留原身份与样式名。
批量布局和删除在同一候选内验证后发布，不逐项提交。

## 被否决的替代方案

- 全局修改 `arrange`：会改变既有控件和自定义控件的尺寸行为，无法局部回退。
- 把尺寸只放在外层包装：视觉、文字和命中矩形可能仍保持原大小。
- 用 `hit_test_visible=false` 做工具层：会连同子项一起从输入树中排除。
- 用 Canvas 兼任锚点容器：混淆视口变换与普通局部布局的坐标系。

## 验证与回退

几何内核使用无字体的数值夹具，叶子与包装器验证真实 bounds、换行和旧路径回归，
场景验证空白穿透和禁用阻断。每阶段验证记录在实施计划中。
未接入新 Slot 的调用方继续使用原 API；撤销具体阶段不需要重写旧文档。
