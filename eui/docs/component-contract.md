# EUI 组件统一契约（版本 1）

本文定义所有 `eui` 基础 Widget、布局容器和 `eui_components` 组合控件必须遵守的公共
协议。它是维护约束，不代表全部控件已完成每种平台和交互验收。
正式入口及适用范围见[控件总表](component-catalog.md)，实现与证据缺口见[维护规范](library-maintenance.md)。

## 公共协议

- 输入只通过 `Widget::handle_event` 接收路由后的 `UiEvent`；应用输出只使用 `UiAction`。
- 程序化值／状态 setter 静默更新，不伪造用户编辑、选择或确认 Action。
- `Message` 的到期、容量淘汰和显式销毁允许排队一次有明确原因的 `Closed` 生命周期通知
  （`Expired` / `Evicted` / `Destroyed`），负载保持真实 Message 身份；宿主按原因处理，
  不能把它解释成用户提交。该例外不扩展到普通值 setter。
- `WidgetState` 是可见性、enabled、命中、焦点策略、语义与失效级别的统一快照。
- 禁用或隐藏的 Widget 不参与命中和焦点，并结束捕获、拖动、编辑与临时浮层状态。
- 浮层只通过 `OverlayDescriptor` 注册；关闭由 Overlay Manager 根据策略提交。
- 默认构造使用 Theme；完整 Rust `with_style` / `style_mut` 接管整份样式，
  字段 setter/patch 与 CSS/XML 仅拥有明确覆盖的字段。
- 稀疏覆盖用 `StyleOverride<T>` 区分继承、显式值与显式 `none`；不得因无匹配属性的
  `style_mut` 调用把整个组件降级成自定义样式。
- Theme 只由 Scene 沿 `visit_all_children_mut` 传播一次；隐藏、折叠和非活动子树必须包含在
  retained 遍历中，组合控件不得再次递归普通子节点。
- 声明式 Descriptor 只能公开构建器实际消费的属性、绑定、Action 和 child policy。
- 视觉状态只请求 Paint；尺寸、字体、子树或内容流变化才请求 Layout。
- 虚拟语义条目的可用性由所属控件按同一输入策略计算；语义父条目的禁用不隐式改变
  独立子条目的能力。真实 Widget owner 及结构祖先的禁用始终阻断全部后代动作。

## 组件完整性

每个公开组件必须具备以下证据：

1. Rust 构造、状态 setter/getter 与稳定 Widget ID；
2. 事件、焦点、取消和 disabled 测试；
3. 如拥有浮层，具备定位、点击不穿透、Escape 和嵌套顺序测试；
4. Dark/Light Theme 与局部显式覆盖测试；
5. 正式声明式标签，或记录明确的 Rust-only 理由；
6. Showcase 默认、交互、禁用、焦点和错误/空状态；
7. Desktop、Web、自动化和视觉证据分别报告。

## 注释与接口层次

- 模块说明职责及依赖边界；核心类型说明持有什么状态、谁能修改、何时失效或退役。
- 构造和配置方法说明默认策略、参数范围与所有权。`style_mut` 必须明确完整样式接管，
  字段 patch 必须说明保留哪些继承来源。
- 状态修改方法说明是否静默、是否产生 Action、是否取消未确认输入，以及 Paint/Layout 影响。
- 核心算法说明输入前提、预算、失败后的状态和结果用途；简单查询只写必要的一句，避免照抄方法名。
- 作品写入、持久化和平台事件循环不进入基础控件；不得用注释替代实际边界。
- Rust 标识、协议值、路径、代码示例及第三方许可保留原义；解释性注释统一中文。
- 按 rustfmt 排版，关联操作就近放置；先复用既有事件、主题、布局与失效入口，再考虑新抽象。

## 迁移规则

Scene 只调用 `Widget::handle_event`。公共事件先归一为单事件 `EventState`，再由组件状态机
产生 `UiAction`；不再存在 `update_runtime`、`WidgetInteraction`、`WidgetEventMode` 或
Scene Legacy 分发分支。`Widget::apply_event_state`、部分公开 `update_interaction` 仍供组件
状态转换及既有 Rust 调用方使用；它们不是第二套 Scene 分发机制，也不能代替有序输入入口。
新控件优先保留私有状态机，已有公开兼容入口按调用证据维护，不能仅因本库无生产调用而删除。
