# ADR-0012：EUI Kernel 2 采用破坏式核心迁移

- 状态：Accepted
- 日期：2026-08-19

## 背景

ADR-0011 确立了统一输入、事件、图层和焦点内核，但原迁移方案要求迁移期间保持所有
`app/*`、`arena/*` 与 `examples/*` 消费方持续编译。实践表明这会迫使正式 UI 内核长期
保留 `WidgetRole`、控件专用 `UiFrame` 事件数组、具体类型适配器以及可逃逸的 Widget
树引用。

当前应用、演练场和示例仍处于探索期，其中相当一部分预计会删除或重写。继续让正式
内核为这些调用方承担兼容成本，会妨碍 EUI 尽快形成单一、可验证的长期协议。

## 决策

- `input`、`eui`、`eui_components`、`eui_winit` 和 UI 渲染路径是本次迁移的正式范围；
- `app/*`、`arena/*` 和 `examples/*` 不构成旧 API 的保留理由，调用方在核心协议稳定后
  迁移或重写；
- 每个里程碑只保证正式 UI crates 通过格式、Clippy、测试和 Desktop/Wasm 编译门槛；
- 旧机制在正式内核存在替代协议后立即删除，不设置跨版本双写期；
- 删除顺序为 typed-event 数组与 `WidgetRole`、`LegacyInteraction`、旧布局入口、绑定
  downcast、应用自定义宿主；
- 不允许通过新增第二个兼容 facade、事件镜像或具体控件分支来恢复旧消费方编译；
- 每次破坏式修改必须记录迁移映射，并在同一里程碑更新权威文档。

本 ADR 只替换 ADR-0011 中“每一步都保持现有应用可编译”的兼容策略；ADR-0011 的输入、
事件、Overlay、Focus 和 Widget 目标架构继续有效。

## 第一批删除

Kernel 2 第一批立即执行：

- `UiFrame` 只保留统一 `actions`，删除所有控件专用事件数组；
- 删除 `compat_events.rs` 与仅供兼容映射使用的 `WidgetRole`；
- 删除 `WidgetEventMode` 与 Scene 的 `LegacyInteraction` 分发分支；保留状态机尚未重写控件
  的 Widget 默认逐事件适配，不在 Scene 恢复双轨；
- 声明式双向绑定直接消费 `UiAction`；
- `UiScene::widget/widget_mut` 替换为 callback-scoped
  `with_widget/with_widget_mut`，生产构建不再使用 raw pointer 逃逸树借用；
- Scene 为活动节点和全部拥有节点建立稳定 ID 路径索引，焦点顺序读取索引快照，重复 ID
  不参与路由；
- Widget 公共协议增加 visibility、enabled、FocusPolicy、TabIndex 与 Semantics 状态。
- `LayoutParticipation` 进入 Widget 公共状态；Panel、线性/换行/网格容器不再按 Modal 等
  具体类型决定覆盖布局，并统一提供结构增删与 Layout 失效。
- 声明式工厂、Descriptor 和 binding adapter 合并为单一注册项；删除 Builder 集中绑定
  downcast 链，并允许自定义复合工厂通过受限上下文构建子树。
- Scene 输出统一 Semantics Tree；主题进入运行时前校验尺寸与对比度；动态字体加载返回错误，
  默认字体在构建期验证 LFS/SFNT 结构，不把资源错误推迟到应用启动。
- Scene 根改为通用 Widget；声明式运行时删除指定根 ID、根 `SizeBox` 和 resize downcast，
  视口布局由 Scene 统一负责。
- `UiRuntime` 消费规范化的窗口激活状态；失焦期间逻辑焦点保留，但焦点视觉、Semantics
  focused 标记与 IME 输出暂停，重新激活后统一恢复。
- Modal 在 Scene 的 overlay preparation 阶段按完整 viewport 重新布局，遮罩、命中阻断和
  FocusScope 不再受声明位置的父容器 bounds 限制。
- Overlay 关闭策略改为可组合状态，outside-click/Escape 由全局栈选择 owner 并通过
  `Widget::dismiss_overlay` 提交；Focus scope 使用节点索引完成初始焦点、约束和恢复；
- `input::UiInputFrame` 增加平台无关的瞬时 cancel 请求，Scene 不解析原始 Escape 键。

## 质量门槛

- 正式 UI crates 不得引用 `WidgetRole`、控件专用 `UiFrame` 事件数组或
  `compat_events`；
- `scene.rs` 生产构建不得使用 `unsafe` 查找 Widget；
- 应用输出只通过 `UiAction`，服务输出通过 `EventContext`；
- 焦点和命中必须读取统一 Widget 状态，不得 downcast 判断 enabled/visible；
- 每一阶段仍需独立报告自动化、Desktop 运行、Web 运行和视觉证据。

## 后果

- 旧 app、arena 和 examples 会在迁移窗口内编译失败，这是显式接受的结果；
- 核心 API 可以更快收敛，但每次里程碑必须提供明确的替换方式；
- UI Showcase 将在 Kernel 2 稳定后按正式 API 重写，不反向约束内核设计；
- 工作区全量构建暂时不能作为核心里程碑的唯一门槛，需分别报告正式 UI crates 与试验
  消费方状态。

## 替代方案

- 长期保留双协议：短期减少调用方修改，但会继续扩大 Scene、Builder 和测试复杂度；
- 一次性重写全部 UI 与应用：边界最整洁，但失去逐版测试和视觉回归能力；
- 把旧接口移动到独立兼容 crate：仍会固化尚未成熟的应用协议，暂不采用。
