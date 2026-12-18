# Slot 布局接口

本页记录已经接入的 Rust 几何与排列接口；完整接入范围与尚未完成的验收见
[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/eui-layout-implementation-plan.md)。长期决定见
[ADR-0028](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0028-eui-slot-layout.md)。

## 尺寸与布局能力

`LayoutLength` 支持 Auto、Pixels 和 0..1 的 Percent。`ItemLayout` 包含尺寸、min/max
和四边 margin；`Insets` 采用 left/top/right/bottom 字段。公开值在容器添加和更新时校验，
纯计算可显式调用 `validate` / `resolve`，错误包含 field 和 reason。

`MeasureInput::known_outer_size` 单独描述确定轴；有限 constraints.max 不自动变成确定轴。
新控件声明 `LayoutSupport::Slot` 并实现 `arrange_in_slot`，实际 bounds 必须保持父级给定矩形。
旧 Widget 默认 LegacyIntrinsic；原 layout/arrange 方法继续保留原有布局行为。
Scene 默认保留旧根排列；需要让支持 Slot 的根占满视口时，调用
`UiScene::set_root_slot_layout(true)`。

## 定位与局部叠放

`AnchorPanel::add_child(widget, AnchorSlot)` 与 `OverlayPanel::add_child(widget, OverlaySlot)`
返回 WidgetId。`slot` 查询，`set_slot` 校验后更新，`remove_child` 返回控件和 Slot，
`reorder_child` 保留两者关联。`arrange_checked` 暴露几何错误；普通排列错误可通过
`last_layout_error` 查询，失败不会部分改写子项矩形。

AnchorPanel 不由自由定位子项撑开自身。OverlayPanel 以子项最大外部占位测量固有尺寸。
Percent 先以父内容区域为基准，再应用子项 margin 和尺寸限制；min 超过父区域允许溢出，
裁剪与几何分开处理。父级指定宽度后重新测量文字，自动高度读取最终换行宽度。

两个容器默认 ChildrenOnly，空白处不抢占下层命中，禁用子项表面仍阻断下层指针。
它们使用内容区域裁剪，属于普通局部子树，不是 Portal 或全局 OverlayManager 条目。

## 包装与调用方

SizeBox、FrameContainer、ApplicationLayerHost、Canvas、ScrollView 和 ImageViewport
提供 Slot 路径。Canvas 的虚拟内容范围独立于视口；ScrollView 的滚动轴保持未确定，
滚动条改变内容宽度时重新测量。覆盖式滚动条沿用完整视口的测量结果；旧式滚动视图
在一次布局中只在内容分配矩形改变时再次排列。Button、Label、TextInput、Slider、ExternalImage 和
Typography 的 Slot 排列会改变实际控件矩形及内部内容布置。

SizeBox 的兼容测量路径也先将显式 width／max-width 传给子控件，再取得换行高度，
避免仅限制宽度的 Checkbox 等内容按父宽度测成单行、最终窄槽中却需要多行。
显式固定高度仍由调用方决定，内容绘制和裁剪不擅自增大该高度。

未声明 Slot 能力的自定义控件不可接收新容器的显式尺寸或拉伸请求。
应用应逐个适配并验证实际背景、文字、命中和语义几何，不能只包一层便宣称控件已支持。

## 线性、网格、换行与停靠

HBox/VBox 使用 `LinearSlot`，Grow 按可用主轴空间和 min/max 有界分配；无隐式 Shrink。
同一次布局中，确定最终宽度后，只有轴约束发生变化的子项才重测换行高度。
新四边 Padding 可通过 `set_padding_insets` 设置，原 `set_padding(Vec2)` 仍是对称参数。
旧 children slice API 保留，兼容容器按 WidgetId 保存并同步父级 Slot。

GridPanel/UniformGridPanel 的 cell 内使用 OverlaySlot。百分比要求明确单元尺寸：
Rust `set_cell_size(Some(size))`，XML `cell-size="宽 高"`；Auto 单元不猜测百分比基准。
XML row/column 最大 65535，Uniform columns 最大 65536，避免索引直接导致巨量分配。
WrapBox 使用 ItemLayout，确定内容宽度后重测文字并按 margin 外框换行。
Dock 使用区域内部的 OverlaySlot；DockSize fr 仍按此前剩余空间分配，splitter 使用区域边界。

上述容器支持 XML Slot 与主题 Slot 来源。主题更新先准备全部视觉/布局 patch，失败保持旧主题
和旧 Slot；值未改变不会安排新的 Slot。BuildOutput 可查询 slot_parent、slot_style_source 和
slot_style_diagnostics；来源配置不成为第二份可写几何。

`validate_layout_document` 不创建控件、字体或GPU，校验布局、已声明子拓扑与资源预算，
不代表任意控件内容/绑定都已验证。作者提交还须经过受控构建。
旧自定义工厂构建入口保持兼容；自定义布局能力和子拓扑须在注册表显式声明。

`Visibility` 提供单内容的 Visible/Hidden/Collapsed；子控件身份保留，隐藏状态同时作用于绘制、
命中、焦点和语义。声明式来源使用 SourceElementKey，与 XML id 和名称完全分开。

线性容器可在一次根布局内把测量所得的 Slot 计划交给排列。两次内容尺寸上限必须一致，
参与百分比、交叉轴 Stretch 或 Grow 的轴也必须具备相同的百分比基准。子项或约束变化
会重新规划，结束根布局后丢弃所有尚未消费的计划。
