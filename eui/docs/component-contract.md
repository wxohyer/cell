# EUI Component Contract v1

本文定义所有 `eui` 基础 Widget、布局容器和 `eui_components` 组合控件必须遵守的公共
协议。能力不适用时必须在组件清单中显式标记，而不是通过缺少实现隐式表达。

## 公共协议

- 输入只通过 `Widget::handle_event` 接收路由后的 `UiEvent`；应用输出只使用 `UiAction`。
- 程序化 setter 静默更新状态；只有用户交互产生 Action。
- `WidgetState` 是可见性、enabled、命中、焦点策略、语义与失效级别的统一快照。
- 禁用或隐藏的 Widget 不参与命中和焦点，并结束捕获、拖动、编辑与临时浮层状态。
- 浮层只通过 `OverlayDescriptor` 注册；关闭由 Overlay Manager 根据策略提交。
- 默认构造使用 Theme；显式 Rust/CSS 覆盖只拥有被覆盖字段。
- 稀疏覆盖用 `StyleOverride<T>` 区分继承、显式值与显式 `none`；不得因无匹配属性的
  `style_mut` 调用把整个组件降级成自定义样式。
- Theme 只由 Scene 沿 `visit_all_children_mut` 传播一次；隐藏、折叠和非活动子树必须包含在
  retained 遍历中，组合控件不得再次递归普通子节点。
- 声明式 Descriptor 只能公开构建器实际消费的属性、绑定、Action 和 child policy。
- 视觉状态只请求 Paint；尺寸、字体、子树或内容流变化才请求 Layout。

## 组件完整性

每个公开组件必须具备以下证据：

1. Rust 构造、状态 setter/getter 与稳定 Widget ID；
2. 事件、焦点、取消和 disabled 测试；
3. 如拥有浮层，具备定位、点击不穿透、Escape 和嵌套顺序测试；
4. Dark/Light Theme 与局部显式覆盖测试；
5. 正式声明式标签，或记录明确的 Rust-only 理由；
6. Showcase 默认、交互、禁用、焦点和错误/空状态；
7. Desktop、Web、自动化和视觉证据分别报告。

## 迁移规则

Scene 只调用 `Widget::handle_event`。公共事件先归一为单事件 `EventState`，再由组件状态机
产生 `UiAction`；不再存在 `update_runtime`、`WidgetInteraction`、`WidgetEventMode` 或
Scene Legacy 分发分支。具有复杂纯状态测试需求的组件可以保留 crate-private 状态转换函数，
但不能形成第二条生产分发路径。
