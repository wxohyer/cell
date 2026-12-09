# Splitter：保留内容的分隔布局

`Splitter` 是基础 EUI 布局容器，分配同一矩形中的相邻面板。它不拥有项目作者状态、
停靠页签或工作区历史。DockPanel、Workbench、ViewGrid 的既有分栏各自保留。

## 参考与决策

参考 [Ant Design Splitter](https://ant.design/components/splitter-cn/)，研究日期 2026-10-24，
官网版本 6.6.7。官方实际拖动、限制、禁用与 Host 重置、纵向、三面板、嵌套、折叠恢复、
lazy 完成后态和双击示例已经观察。拖动中的 lazy 预览只有源码／文档证据；官方 separator
没有 Tab 入口，未观察到方向键调整。EUI 键盘与取消合同属于本轮明确增强。

| 维度 | 官方参考 | EUI 合同与差异 |
| --- | --- | --- |
| 面板布局 | 水平／纵向，像素／百分比大小和限制 | `SplitterPanel` 单内容保留区域，必须支持精确 Slot，可嵌套 |
| 分隔条 | 2px 线、6px 热区、20px grip，不占面板主轴尺寸 | 相同默认规格，面板实际尺寸和填满外框，命中和内容各自裁剪 |
| 拖动 | 只调整相邻两项，任一 `resizable=false` 阻断 | 捕获属于父 Splitter，冻结相邻对与边界；固定分隔条将指针交给子控件，折叠按钮仍可点 |
| 状态 | defaultSize 与受控 size | 初值来自 Panel；Rust Host 静默 `set_sizes`，typed 动作，不扩通用数组值协议 |
| lazy | 释放后更新内容，拖动中显示预览 | 候选与实际 sizes 分离，真实子内容到释放后才重新分配 |
| 折叠 | 内容保留，恢复上次大小；正 min 可阻止拖出恢复 | 相同保留策略；按钮或 Host 可恢复，取消 collapsible 前先恢复 |
| 键盘 | resize 未观察到；折叠按钮 Enter/Space 已观察 | Tab 逐条内部导航，方向键／Home／End 调整，Enter／Shift+Enter 折叠前／后项 |
| 取消 | 版本化源码未见 resize Escape/blur/cancel | Escape、失焦、PointerCancel、Host/结构/尺寸上下文改变退休租约 |
| 双击／动画 | 双击示例由 Host 回调重置；支持折叠 motion | 首版提供 Host Reset；不新增 pointer 双击协议，折叠即时完成 |
| 作者接入 | React Panel 组合 | XML 静态包装可用；正式 UiTree／Player region topology 保持不支持 |

## 尺寸与有限预算

`SplitterSize::{Pixels(f32), Percent(f32)}` 中 Percent 为 0..1。
`SplitterSize::parse` 接受 `120`、`120px`、`40%`，拒绝负数、非有限值和越界百分比。
`SplitterPanelConfig` 提供 `default_size`、`min`、`max`、`resizable`、`collapsible`。
同单位 min>max 直接拒绝；跨单位的可满足性还取决于实际容器。

面板不占用额外 sash 宽度。窗口改变时保留已有分配比例，再施加当前像素／百分比约束；
无尺寸时保留最后正分配，恢复后继续使用，不能把零几何当作新的比例权威。
零尺寸期间的折叠操作同步调整暂存分配，容器恢复后按最后一次折叠或展开请求布局。
所有调整只改变当前相邻对，其它项保持原尺寸。正常布局中 min/max 始终满足。

约束总和不可同时满足时，首版优先保持非负且不溢出精确外框：最小值总和过大则按比例
压缩；所有最大值不足时将剩余空间交给最后未折叠项。`constraints_satisfied()` 返回 false，
不得把该降级称作原限制已满足。设置合适的父尺寸和可行限制是调用方责任。

每组最多 64 项；每项内容必须有 `LayoutSupport::Slot`。输入预算沿既有 EUI 文档预算，
XML 大小参数和语义名称最多 1024 UTF-8 字节。Panel 包装不接受未消费的 id/key/bind/slot。

## Rust 与声明式

```rust
let mut split = Splitter::new();
split.push_panel(SplitterPanel::new(TextInput::new()).with_config(
    SplitterPanelConfig {
        default_size: Some(SplitterSize::Percent(0.4)),
        min: SplitterSize::Percent(0.2),
        collapsible: true,
        ..Default::default()
    }
))?;
split.push_panel(SplitterPanel::new(Label::new("预览")))?;
```

```xml
<SizeBox width="520" height="180" padding="0">
  <Splitter orientation="horizontal" collapse-icons="always" semantics-label="编辑与预览">
    <SplitterPanel default-size="40%" min="20%" max="70%" collapsible="true">
      <TextInput id="editor" bind="draft.text"/>
    </SplitterPanel>
    <SplitterPanel min="40px"><Label text="预览"/></SplitterPanel>
  </Splitter>
</SizeBox>
```

Root 接受 orientation、lazy、disabled、collapse-icons、semantics-label 和正式视觉样式。
Panel 接受 size/default-size（互斥初值别名）、min/max、resizable、collapsible，恰含一个
真实 Widget。Panel 参数是静态包装配置，不另造动态 CSS 或值绑定；内容 CSS、binding、
command、source-key 都沿原构建管线。Root CSS 提供 width/height、bar-size/trigger-size/
grip-size、keyboard-step 和 bar/hover/active/grip/focus-color。

Splitter 的 CSS width/height 提供 preferred size，精确外框仍由父 Slot 决定；Showcase 使用
零内距 SizeBox 明确限定舞台，不能仅查子项尺寸后推断整个控件没有扩张。

## 输入、Host 与动作

Primary Down 在真实分隔条建立一次租约；Move 不创建新租约，Up 使用最终位置确认。
方向键沿主轴每次 10px，Shift 放大十倍，Home／End 到可行边界，KeyState release 完成；
Enter 折叠／恢复前项，Shift+Enter 操作后项。取消后的旧 repeat 和迟到释放不重启交互。
禁用任一相邻项的 resizable 即禁用该分隔拖动，内容仍按自身正常输入；Root disabled
禁用整个子树。零面积不接受调整。

`UiActionValue::Splitter { separator, sizes, collapsed }` 是逻辑像素 ordered 载荷：

- `EditStarted`：租约开始；`Resized`：有效候选改变。
- `Completed` + `EditConfirmed`：一次释放确认；`EditCancelled`：恢复并丢弃旧候选。
- 快捷折叠额外发 `Collapsed`／`Expanded`；所有动作保留同一 ordered 载荷。

`sizes()` 是实际分配，`preview_sizes()` 是活动候选。`set_sizes`、`reset_sizes`、
`set_panel_config`、`set_panel_collapsed` 是静默 Host 设置。相同当前投影保留租约，不同
设置退休旧租约并排队取消；排队取消不会覆盖新 Host 值。镜像 Host 消费取消后应读源控件
当前后态，不能盲目将旧 baseline 写回覆盖后到配置。没有给 `UiValue` 添加数组或把 sizes
伪装成 Range／JSON Text；正式值绑定与 Blueprint 协议不在首版范围。

## 内容、主题与语义

Panel 有独立稳定 ID 与 content_id；折叠只退出活动绘制／命中／焦点／语义树，retained
遍历仍保存同一真实内容。TextInput、绑定与嵌套控件不因拖动、折叠或换肤重建。
新项 push 按初始声明重新分配；移除保留幸存对象。已有作品更改不能直接来自 Widget 状态，
需要接作者能力时仍走统一 Draft／Project Command。

默认主题使用 border/accent/muted 角色；显式 Rust style 保留所有权，声明式适配器保留
未声明 Host 配置、当前尺寸和折叠，不在换肤时重放默认分配。悬停仅 Paint，结束后休眠；
待投递取消可唤醒一帧，不让隐藏内容常态运行。

内部使用 Group、虚拟 Separator 和 Button 角色，稳定身份由 owner 与相邻 Panel ID 派生。
普通语义 Focus/SetValue/Activate 走同一调整／折叠帮助函数，不能打断活动按压。
现有中立语义没有独立的 orientation/min/max 字段；内部语义或 Canvas 截图不代表系统
VoiceOver／浏览器 DOM 辅助功能已经验收。

实现、独立审查与分平台验证见 [本轮开发记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/splitter-implementation.md)。
