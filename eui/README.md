设计目标概述
结合项目强调的跨平台愿景与既有模块划分，MVP UI 需要复用 wgpu/winit 渲染与输入抽象，并与 render、doc、blueprint 等子系统协同工作以服务图形化编程场景。

当前桌面端入口基于 eframe/egui 的立即模式 UI，仅承担示例用途，正好为我们提供替换为自研保留模式系统的落脚点。

2026 UI 质量基线
----------------

本轮借鉴 egui 的紧凑间距、清晰状态层级和“按下后持续捕获指针”的交互原则，统一了 EUI 的基础体验：

* 文本以字体逻辑行高参与 measure，glyph 直接采用字体引擎定位，避免 bearing 重复叠加；字体图集扩容会保持旧 glyph UV 对应的 texel，并在 shader 中对灰度 coverage 做轻量 gamma 修正，提高中英文细笔画可读性。
* Button、Checkbox、Radio、Slider、TextInput、Switch、Segmented、Panel 与 Scrollbar 使用更紧凑的默认尺寸、更克制的阴影以及一致的 hover/focus/pressed 色阶。
* UiScene 在 pointer down 后捕获命中路径，直到 pointer up；滑杆、窗口与滚动条拖出原边界后仍能连续响应并可靠释放。
* `UiRuntime::scroll(Vec2)` 以逻辑像素接收滚动量，优先滚动指针下方最内层可滚动 Panel；滚轮与高 DPI 坐标统一使用逻辑像素。
* 文本输入按实际字体测量结果定位光标，不再用固定的 `font_size * 0.6` 猜测字符宽度，因此中文和比例字体点击定位更准确。

MVP 分层与职责拆解
Model（数据/资源层）
以 doc 模块规划的 Document/Canvas/Node 数据模型为蓝本，新增 UI 资源类型（Widget Blueprint、样式表、动画数据等），支持读写、版本管理与后续协作需要。

Widget Blueprint 描述可复用的 UI 子树；运行时通过实例化产生 Widget Instance，维护局部状态（Visibility、绑定值、动画进度等）。

结合 blueprint 运行时的 Live Values/Debugger，定义数据绑定协议：Presenter 在节点执行后更新 Widget Instance 的绑定，或将交互事件回推至蓝图图节点，实现 UI ⇆ 逻辑的解耦。

View（渲染与布局层）
构建保留式 Widget Tree：每个 Widget 持有子节点、布局约束（布局模式、优先级、尺寸策略）和渲染描述（几何/材质/文本样式）。

布局分两阶段执行：measure（自顶向下传递约束、自底向上回收理想尺寸）与 arrange（确定最终位置与裁剪），先支持 Flex + 绝对定位，再逐步扩展栅格、Anchor 等模式，满足 UMG 式组合诉求。

渲染树生成：将 Widget Tree 转换为批次化的绘制命令（纹理、网格、实例化参数），提交给 render 模块的 wgpu 管线，实现文本、矢量与九宫格等基础控件。

Presenter（交互与状态同步层）
统一使用 winit 事件流：事件首先映射成高层语义（指针按下、拖拽、键入、焦点变化），再沿 Widget Tree 执行命中测试与冒泡，触发回调或状态机更新。

Presenter 负责：

驱动数据绑定（从 Model 推送到 View，或从 UI 事件回写到蓝图输入/触发器）；

调度动画/过渡；

汇集 Diagnostics（脏节点、性能统计、调试可视化）供编辑器或调试器使用。

将 blueprint 调试接口暴露为 UI 操作（断点列表、单步按钮、Live Value 面板等），通过 Presenter 订阅 Debugger 回调并刷新对应 Widget。

事件传播机制
----------------

* 指针事件在 `dispatch_pointer_event` 中先命中测试出从根节点到目标控件的路径，再依次穿过捕获（Capture）、目标（Target）、冒泡（Bubble）三
  个阶段，与 Web/HTML 的事件模型类似。【F:eui/src/widgets/scene.rs†L631-L659】【F:eui/src/widgets/scene.rs†L665-L716】
* 捕获阶段会自顶向下遍历路径上的所有祖先控件；目标阶段只对命中控件本身调用；冒泡阶段则自底向上返回父节点，允许在更高层统一处理。
  每个阶段都会把 `UiEventPhase` 写入 `EventContext`，便于控件根据当前阶段调整逻辑。【F:eui/src/widgets/scene.rs†L665-L716】【F:eui/src/widgets/scene.rs†L718-L770】【F:eui/src/widgets/widget.rs†L50-L88】
* 控件可在任何阶段调用 `EventContext::stop_propagation` 终止后续传播，既可拦截捕获链路，也可阻止事件在目标或冒泡阶段继续上行，实现与 HTML
  `event.stopPropagation()` 等价的行为。【F:eui/src/widgets/widget.rs†L72-L84】【F:eui/src/widgets/scene.rs†L677-L703】【F:eui/src/widgets/scene.rs†L735-L770】

帧循环与增量更新策略
输入阶段：winit 事件进入 Presenter，执行命中测试，修改 Widget Instance 状态或派发命令至 blueprint 执行上下文。

逻辑阶段：处理 Model → View 绑定（例如蓝图变量变化更新文本），合并 doc 模块的外部变更（热重载、协作编辑）。

布局阶段：仅对被标记为脏的子树重新布局，减少全局计算；支持局部坐标系与剪裁栈。

渲染阶段：生成绘制批次，交由 render 模块提交 wgpu 指令缓冲；可在 Debug 模式下叠加布局边框、命中区域等辅助层。

后处理阶段：清理脏标记、收集帧统计，准备下一帧事件。

迭代路线建议
最小可用：实现 Button、Text、Panel 三类 Widget；完成 Flex 布局与鼠标点击事件；打通蓝图变量绑定显示。

编辑器集成：新增 Widget Inspector（显示实例属性）、Hierarchy 面板（展示 Widget Tree），并利用 doc 模块将布局保存回工程资源。

扩展能力：补充动画时间线、数据表驱动（Repeater/ListView）、样式主题系统，以及布局调试可视化工具。

重构说明：布局容器与视觉外观解耦
---------------------------------

* 2025 年 10 月迭代起，`Panel`、`VBox`、`HBox`、`GridPanel`、`WrapBox` 等所有布局容器均专注于测量与放置子节点，不再携带背景、描边、阴影等视觉属性。
* 视觉装饰统一交由 [`Frame`] 与 [`FrameContainer`] 组合完成：在布局树上保持纯粹的尺寸/位置计算，在渲染阶段通过外部 Frame 包裹生成填充、描边与阴影。
* Modal、弹窗等需要叠加显示的组件通过 `Panel::add_overlay` 注册覆盖层，避免面板内部根据具体 Widget 类型进行特判，容器 API 更加通用。
* 应用代码需显式创建 Frame 并包裹布局控件（例如：`FrameContainer::new(Frame::group(&style), Box::new(VBox::new()))`），以体现组合式样式系统。

> 以上改动确保布局与渲染职责的单一性，后续在不同渲染后端或 AR/VR 场景中复用 Frame 视觉描述时，不需要改动现有的布局实现。

导航菜单 Menu
-------------

`Menu` 用于页面顶部或侧边的常驻导航，和临时弹出的 `ContextMenu` 分工明确。它支持
`horizontal`、`vertical`、`inline` 三种模式，以及普通项、子菜单、分组、分隔线、禁用项、
危险项、选中态和展开态。业务层从 `UiFrame::menu_events` 读取稳定字符串 key：

```xml
<Menu id="navigation" mode="inline" selected-key="home">
  <MenuItem key="home" label="首页" icon="⌂"/>
  <SubMenu key="assets" label="素材" open="true">
    <MenuItem key="models" label="模型" extra="⌘M"/>
    <MenuItem key="delete" label="删除" danger="true"/>
  </SubMenu>
  <MenuDivider/>
  <MenuGroup label="系统">
    <MenuItem key="settings" label="设置" disabled="true"/>
  </MenuGroup>
</Menu>
```

CSS 可设置 `background`、`color`、`hover-background`、`selected-background`、
`selected-color`、`danger-color`、`item-height`、`item-padding`、`inline-indent`、
`active-bar-color` 等菜单专属属性。

命令下拉菜单 Dropdown
---------------------

`Dropdown` 用于把较多命令收纳到临时浮层中，内部复用 `MenuEntry`，与用于选择值的
`Select` 保持不同语义。当前支持 `click`、`hover`、`manual` 三种触发方式、12 个弹出方位、
箭头、自动防溢出、禁用状态，以及点击菜单项后自动关闭：

```xml
<Dropdown id="export-menu" label="导出" trigger="click"
          placement="bottom-right" arrow="true">
  <MenuItem key="export.image" label="导出图片" extra="⌘E"/>
  <MenuItem key="export.pdf" label="导出 PDF"/>
  <MenuDivider/>
  <MenuItem key="export.clear" label="清除记录" danger="true"/>
</Dropdown>
```

业务层从 `UiFrame::dropdown_events` 读取 `DropdownEvent`：`open_changed` 区分触发器、菜单、
外部点击和程序控制四种来源，`menu.clicked` 则提供被点击菜单项的稳定 key。EUI 当前通用
指针协议只传递主按钮状态，因此 Dropdown 暂不声明支持右键触发。

属性检查器 Inspector
--------------------

`Inspector` 是面向编辑器的复合属性控件，右侧实例可使用 UE 风格名称 `DetailsPanel`。
业务层使用稳定 key 描述分类和属性，并消费 `InspectorEvent::ValueChanged` 写回对象模型：

```rust
let mut details = DetailsPanel::new("Details Panel");
details.set_categories(vec![
    InspectorCategory::new("node", "节点")
        .with_property(InspectorProperty::new(
            "node.title", "标题", InspectorValue::Text("Add".into()),
        ))
        .with_property(InspectorProperty::new(
            "node.enabled", "启用", InspectorValue::Boolean(true),
        )),
]);
```

MVP 支持文本、数值、布尔、二维/三维向量、枚举选择、只读值、分类折叠、文本焦点和
数值失焦提交。控件内部复用 `TextInput`、`InputNumber` 与 `Switch`。

Testing

运行 `cargo test -p eui` 验证控件、声明式构建和交互行为；运行
`cargo check --workspace` 验证所有调用端仍可编译。
