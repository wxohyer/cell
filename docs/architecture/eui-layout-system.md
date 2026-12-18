# EUI 统一布局契约与编辑器接入详细设计

状态：已批准，核心与编辑器接入已实施，综合验收中。日期：2026-09-09。设计核对基线：`0d766dd`。
公共契约采纳决定见 [ADR-0028](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0028-eui-slot-layout.md)；阶段完成情况见实施方案。

本文定义 Slot、尺寸、百分比、对齐、AnchorPanel、OverlayPanel、输入和作者文档的目标契约。
[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/eui-layout-implementation-plan.md)负责阶段、改动入口、验收与回退。
本文中的 Rust/XML 用于表达契约；当前公开 API 见 [Slot 布局接口](../../eui/docs/slot-layout.md)。
本文取代实施方案中同主题的早期概述，作为详细规则来源；实现范围和验证结果由实施方案记录。

## 1. 目标与架构边界

提供统一且有界的布局计算，使同一界面在 EUI 运行、UI 作者预览和编辑器工具层中获得相同几何。
本轮支持 Auto/像素/百分比、尺寸限制、四边边距、线性对齐与 Grow、单点与双边锚点、局部叠放、
可拖动工具面板，以及完整的声明式、作者操作、保存和迁移路径。

不实现浏览器级 CSS、通用约束求解、任意布局表达式、全新停靠系统或新的全局浮层栈。
键盘、鼠标和未来 Agent 输入可共用正式语义操作。

| 层 | 所有权与职责 |
| --- | --- |
| eui | 无副作用几何函数、运行时 Slot、基础容器、Widget 布局/命中协议、声明式校验 |
| eui_components | 浮动工具面板、视口工具组合、交互暂态和动作输出；不拥有文件或场景相机 |
| ui_editor | 结构化作者布局、稳定 NodeId、合法变更、编码和项目 Adapter；不保存运行时 Widget |
| app/cell_editor | 组合 UI/Scene/Blueprint、注册控件、消费动作、持久化工作区偏好、构建作者预览 |
| scene_editor / 场景控制器 | 相机与实体操作及其验证；布局层不执行场景语义 |
| eui_winit / render | 沿用平台输入、DPI、GPU 图像与提交边界，不解析作者布局 |

UI 作者模型目前已依赖 EUI；本轮复用该正式依赖，不新增基础 crate，也不扩大到依赖清理。
几何值与文档 DTO 都不含 WidgetRef、纹理或窗口句柄。

```mermaid
flowchart LR
  D[UI 作者文档] --> V[统一声明式和布局校验]
  X[应用 XML / Rust 配置] --> V
  V --> W[EUI Widget 树与父级 Slot]
  W --> L[测量与排列]
  L --> G[同帧几何与裁剪]
  G --> P[绘制与命中]
  G --> E[作者选择框与布局反馈]
  A[正式语义操作] --> D
```

Rust 构造使用相同值类型和校验构造器；图中的校验不是强制先转成 XML。
几何报告按需查询，不在每帧复制整棵树，也不形成可写的第二份布局状态。

## 2. 现有缺口与复用入口

| 源码事实 | 对设计的约束 |
| --- | --- |
| [LayoutConstraints](../../eui/src/widgets/widget/widget_trait.rs)只有 min/max | 有限 max 不能代表确定的百分比基准，需要逐轴基准信息 |
| Widget::arrange 默认调用旧 layout；Button 等仍按 preferred size 排列 | 不能宣称指定 Slot 宽度就必然改变按钮宽度，需要精确排列契约与叶子适配 |
| [命中路由](../../eui/src/widgets/scene/routing.rs)先检查父可命中及 bounds，未命中孩子则返回父 | 不能用 hit_test_visible=false 实现透明工具层；必须区分自身与子项命中 |
| [Canvas](../../eui/src/layout/canvas.rs)是单内容平移缩放工作区 | AnchorPanel 是新布局容器，不能替换现有 Canvas 职责 |
| [Panel](../../eui/src/layout/panel/widget.rs)是纵向滚动布局 | 作者旧 Panel 的绝对定位必须显式转换，不能改全局同名容器 |
| [OverlayManager](../../eui/docs/layer-management.md)已统一 Portal、排序与焦点 | 新增局部叠放不能维护第二份全局浮层列表 |
| [UiNode 与 layout_node](../../editor/ui/src/lib.rs)有独立 position/size 和近似算法 | 新布局只保存一个权威来源，作者几何改为正式 EUI 结果 |
| [validate_commit](../../editor/ui/src/project_adapter.rs)只 parse XML/CSS | 提交和重开都要校验 child policy、单位与 Slot 组合 |
| [声明式工厂](../../eui/src/declarative/builder/registry/mod.rs)已有 Descriptor/child policy | 扩展现有注册表，不另建编辑器私有 Palette/schema |

## 3. 公共参数与 Slot 模型

### 3.1 建议值类型

```rust,ignore
enum LayoutLength { Auto, Pixels(f32), Percent(f32) }
enum Align { Start, Center, End, Stretch }
struct Insets { left: f32, top: f32, right: f32, bottom: f32 }
struct LayoutSize { width: LayoutLength, height: LayoutLength }
struct SizeLimits { min: Vec2, max: [Option<f32>; 2] }
struct ItemLayout { size: LayoutSize, limits: SizeLimits, margin: Insets }

enum AnchorAxis {
    Point { at: f32, offset: f32 },
    Stretch { min: f32, max: f32, start_inset: f32, end_inset: f32 },
}
struct AnchorSlot { item: ItemLayout, x: AnchorAxis, y: AnchorAxis, pivot: Vec2 }
struct OverlaySlot { item: ItemLayout, horizontal: Align, vertical: Align }
struct LinearSlot { item: ItemLayout, grow: f32, cross_align: Align }
struct LayoutChild<S> { widget: WidgetRef, slot: S }
```

上述字段通过校验构造器创建；不靠任意 public f32 值绕过验证。
默认 size 为 Auto、min 为 0、max 无限制、Margin 为 0；新容器 Padding/Gap 为 0，
应用皮肤显式添加间距。旧容器的 12 像素等默认值保持原样。

Percent 内部 0..1，对应界面 0..100%。Pixels、限制、Margin、Padding、Gap 有限且非负；
Point.offset 可为负；锚点和 pivot 在 0..1；Stretch.min < max，等点必须使用 Point。
SizeLimits.min 不得大于 max。长度、比例、权重有明确有限值检查。

### 3.2 所有权

运行时父容器的 `Vec<LayoutChild<S>>` 唯一拥有孩子及其 Slot。顺序同时决定叠放和稳定遍历。
Slot 不生成 WidgetId，不进入独立焦点树；子项 ID 仍是 Widget 的稳定 ID。
remove 同时移走孩子和 Slot；reorder 同步调整；修改 Slot 请求 Layout 失效。

声明式 Slot 是父读取的参数，叶子 Button 不需要理解 Anchor 或 Grid。
控件内部 padding/文字对齐仍由控件决定；外部占位尺寸、Margin 和父区域对齐由 Slot 决定。
内容槽 Content Slot 表示组件扩展入口，与 Layout Slot 分开命名、描述和存储。

## 4. 测量、排列与兼容协议

### 4.1 确定基准

```rust,ignore
enum AxisBasis { Indefinite, Definite(f32) }
struct MeasureInput {
    constraints: LayoutConstraints,
    known_outer_size: [AxisBasis; 2],
}
struct SlotPlacement { rect: Rect }
```

constraints 约束测量结果；known_outer_size 表示当前 Widget 的哪些轴已由父级明确决定。
二者不能互相推断。Scene viewport、明确分配的区域可给出 Definite；Auto 父只有宽度上限时
仍是 Indefinite。零尺寸是合法 Definite(0)，与未知基准不同。

百分比基准由父 Slot 求解器持有：父项处理自身 Padding 和非覆盖式滚动条后，生成孩子的内容基准。
解析孩子的 Pixels/Percent/Grow 后，向下一层传递孩子已确定的外部尺寸，不把父的百分比基准
原封不动传给所有叶子。旧代码把 Infinity 归零的
metrics::extent 不用于 AxisBasis。必须在数值解析前识别未知或无界状态。

MeasureInput 必须自洽：已确定轴的 known_outer_size 必须落在该轴 constraints 内。
父先求解 Slot 并应用 min/max，再把已确定轴的子测量约束锁定到该结果；Auto 轴保留相应范围。
例如父可用宽 100、孩子 min-width=200，求解后给孩子确定宽 200 和紧约束 200，
父的 100 只用于分配与溢出/裁剪，不能作为孩子 max 再次截断。互相冲突的 MeasureInput 拒绝进入测量。

### 4.2 渐进接口

建议在 Widget 上增加带默认实现的 `measure_with(MeasureInput)` 和 `arrange_in_slot(SlotPlacement)`，
以及明确的 Slot 布局能力查询。现有 `measure/layout/arrange` 入口不直接改变行为。

- 旧 Widget 默认 measure_with 委托旧 measure，保留现有行为；不能把这个默认值视为已传播基准。
- 新容器、经升级的原容器和透明包装器主动传递 MeasureInput；Slot 子树中不允许无提示丢失基准。
- Frame、SizeBox、ScrollView、Canvas、ApplicationLayerHost 的包装路径必须显式转交确定尺寸；
  Scene 的正常帧、输入后重排、render 与 mesh snapshot 根布局先收敛为同一内部入口再切换协议。
- 已适配 Widget 的 arrange_in_slot 必须令 bounds 等于 placement.rect，并按该矩形安排内部内容。
  不通过修改样式中的 min_size 假装实现显式宽度。
- 默认能力为 Legacy；Auto 内容可按旧本征几何放置。Percent、Stretch 或明确外部尺寸要求精确排列时，
  未适配的 Widget 返回可定位诊断，在声明式作者路径拒绝使用该组合，不能静默退化成无效属性。
- Descriptor 的布局能力信息与 Widget 注册一致性有测试，避免 Palette 显示不可运行属性。
- 第一批必须覆盖 Button、Label/Text、TextInput、Slider、Frame/SizeBox、ImageViewport 和基础容器，
  以完成 UI/Scene 目标；其他控件按公开能力清单逐项适配。
- 新方法默认实现不调用彼此，避免 measure → measure_with → measure 的递归桥接。

SizeBox 旧 resolve_dimension 会按 available 截断。新 Slot 模式下 min 为硬限制、可溢出的规则
必须单独进入公共求解器，不能复用旧 helper 后声称两者语义一致。

旧容器 push/add_child 构造 Legacy 模式子项，新 add_child_with_slot 显式采用 Slot 规则。
父级算法共用几何工具，但不得通过“只要一个孩子用了 Slot 就改变全部兄弟行为”的隐式模式切换。
若线性 Grow 等规则无法与某个 Legacy 子项组合，构建时拒绝并指明迁移入口。

### 4.3 有界求解流程

1. 校验并规范化输入；识别每轴的确定基准。
2. 测量 Auto 内容。未知基准的 Percent 按 Auto 提供本征贡献；不进入固定点迭代。
3. 父级确定区域，减去 Padding、保留式滚动条，计算子项分配。
4. 解析 Pixels/Percent/Auto、应用限制；在最终确定宽度下重测依赖换行的内容。
5. 排列，输出稳定的实际布局矩形与裁剪；溢出不反向反复扩大 Auto 父级。

单次父布局内，文本宽度确定后的重测有明确一次机会；必要的滚动条判定最多按无条和有条两个
候选配置计算，并采用能覆盖溢出的保守结果，避免同帧显隐振荡。改变窗口或内容是下一次布局输入。
具体“两个配置”需覆盖水平/垂直滚动条组合：第二个候选可同时预留两个有溢出可能的轴，
宁可暂留可解释空间，不做无界循环。不得改变旧 ScrollView 默认行为而缺少对应回归。

## 5. 尺寸、百分比与对齐

### 5.1 百分比参照表

| 父上下文 | 百分比基准 |
| --- | --- |
| AnchorPanel / OverlayPanel / HBox / VBox / Panel / WrapBox | 确定的父内容宽或高；不扣除兄弟尺寸、Gap 或当前子项 Margin |
| Grid / UniformGrid | 确定的已分配单元区域；首轮拒绝依赖本征内容决定尺寸的 Auto 单元上的 Percent |
| Dock 区域内部 | 已分配区域；DockSize 仍决定区域自身尺寸 |
| ScrollView 的内容轴 | 只有该轴明确限定时有基准，无界内容轴不使用 Infinity |
| 文档根 | 宿主指定预览/运行区域；根不能参照自身定义百分比 |

父容器有 20 像素左右 Padding、外宽 840 时，内容宽 800；子 width=50% 为 400，
即使还有左右 Margin 各 10，内容宽仍为 400，占位外框为 420。
边框对内容区域的影响沿用 Frame/容器自身规则，由父级统一给出内容矩形，子项不再次扣减。

### 5.2 请求与限制

Pixels 和 Percent 是互斥的尺寸来源，不存在“固定比百分比优先”的运行时竞争。
先解析所选模式，再 min/max 钳制。可用空间比 min 小时允许溢出并诊断，不偷偷破坏最小尺寸。
首轮 min/max 只接受像素，保留后续单位扩展空间。

对齐在父分配区域内工作：Start 靠起点、Center 居中、End 靠终点。
Stretch 只在 Auto 轴填满可用区域；显式尺寸与 Stretch 并存时保留显式尺寸并按 Start 放置，
Inspector 展示其效果，不能显示“拉伸已生效”。
对于 available、size 和 align_factor（0/0.5/1），起点为 `region_start + (available-size)*factor`；
负差值按同一公式产生对称或定向溢出，由同一裁剪处理。

### 5.3 线性布局

主轴首先计算非 Grow 子项、所有 Margin 和 Gap。Grow 子项主轴 size 必须为 Auto；
在剩余空间内按权重分配，min/max 达界后冻结并重分配，最多冻结 n 个子项。
Grow 空间不足以满足最小尺寸时按最小尺寸排列并报告溢出，不执行自动 shrink。
主轴剩余空白由 Start/Center/End/SpaceBetween 分配，交叉轴按各自 Align 排列。
SpaceBetween 仅分配正剩余空白，不制造负间距；0/1 个子项按 Start。

现有 Dock 的 `fr` 是剩余区域比例，不是 Grow 权重；旧 Dock auto 和 splitter current 的解释不变。
SizeBox 约束自身内容区域，外层 Slot 约束 SizeBox 占位，两层作用于不同框，不能重复扣 Padding。

## 6. AnchorPanel 与 OverlayPanel

### 6.1 AnchorPanel

占用父级给出的矩形；不根据自由定位子项反向撑开自身。每轴默认 Point(0,0)，pivot=0。
其 Auto 本征尺寸仅含自身 Padding；使用时由宿主分配、Slot 填充或显式像素决定区域。
视觉默认透明，默认只命中孩子，裁剪到内容区域。

以单轴为例：父内容起点 P、长度 L、子内容尺寸 S、前后 Margin M0/M1、pivot Q。

```text
Point:
  outer_size  = M0 + S + M1
  child_start = P + at*L + offset - Q*outer_size + M0

Stretch:
  begin       = P + min*L + start_inset + M0
  end         = P + max*L - end_inset - M1
  available   = max(0, end-begin)
  S           = clamp(available, min_size, max_size)
  child_start = begin + Q*(available-S)
```

Stretch 对应轴 size 必须为 Auto；显式 Pixels/Percent 属于非法组合，错误发生在应用变更之前。
另一轴可独立使用 Point 和任意合法尺寸。Inset 非负；若 inset/margin 超过区间，available=0 并诊断。
Pivot 控制钳制后额外或不足空间的分配，不是三维旋转中心。

### 6.2 OverlayPanel

所有正常布局子项共用同一内容区域，支持各自 size、Margin 和 Align。
本征尺寸取普通子项外框的逐轴最大值，再加自身 Padding；未知百分比按前述规则处理。
使用 `LayoutParticipation::Overlay` 的子项不贡献本征尺寸，仍接受相同区域的排列。

后加入/后排序的孩子在上，不增加独立整数 z-index。调整到顶层是稳定子项重排。
OverlayPanel 与 AnchorPanel 共用尺寸、Inset、裁剪和遍历辅助，不共享一个包含所有专用字段的对象。
简单层叠可只用 OverlayPanel；复杂定位使用 AnchorPanel；视口可以将二者组合。

## 7. 局部命中、裁剪与全局浮层

### 7.1 命中策略

建议将布局新路径的命中策略表达为 SelfAndChildren、ChildrenOnly、None，并保留旧默认行为。
不能把现有 hit_test_visible=false 直接改义为 ChildrenOnly，因为它目前会屏蔽子树。

命中流程：检查祖先有效裁剪和可见性 → 判断是否允许访问孩子 → 按绘制顺序逆序找最上层结果 →
必要时判断自身。ChildrenOnly 在孩子未命中时返回 Miss，让下面的兄弟区域继续获得机会。

禁用与穿透分开。新 Slot 子树中，禁用的可交互表面占据区域但不执行操作，产生阻断结果；
布局空白仍为 Miss。建议内部结果区分 Miss、Target、Blocked，Blocked 不获取焦点或派发激活动作。
旧界面的 disabled 路由不全库静默改变，需通过新策略显式采用并增加回归。
Hidden 不绘制不命中但保留布局，Collapsed 不参与布局；父禁用时不允许子项绕过限制。
新的策略进入 Scene interaction_signature，改变后重新校验 hover/capture/focus；若捕获目标已
不可访问，先按现有约定发送 Cancel 再清理。无障碍 bounds/children clip/translation 使用同一几何。

### 7.2 裁剪

布局矩形、实际绘制裁剪和命中裁剪各有明确语义；最终命中有效区域与最终可见区域相符。
默认内容裁剪；滚动复用既有容器；Popup 使用现行 Portal。
若开放 Clip=None，路由不能在父 bounds 外无条件早退，必须允许在继承 viewport 内检查溢出孩子，
同时绘制使用相同继承裁剪。首阶段可只公开 Bounds/Content，Clip=None 在该回归通过后才开放。

工具条打开的菜单仍进入唯一 OverlayManager；工具条本体属于视口局部覆盖。
不为导航球、选择框或坐标轴新建系统浮层层级。既有 FocusScope、Portal、捕获路径继续有效。

## 8. 声明式接口与统一验证

### 8.1 建议属性

| 属性 | 类型与归属 |
| --- | --- |
| slot-width / slot-height | Auto / px / %，属于父安排子项的请求 |
| slot-min-width / slot-max-width / 对应 height | 非负像素，Slot 限制 |
| slot-margin | 1、2 或 4 个像素值，按 CSS 四边简写次序解析 |
| slot-align-x / slot-align-y | start / center / end / stretch；Overlay/Grid 使用 |
| slot-x / slot-y | point(at, offset) 或 stretch(min, max, startInset, endInset)；Anchor 使用 |
| slot-pivot-x / slot-pivot-y | 0..1；Anchor 使用 |
| slot-grow / slot-cross-align | 非负权重与对齐；线性父级使用 |
| padding / gap | 父容器内容布局参数，沿用已有含义并扩展四边解析 |

`slot-*` 独立于旧控件 width/height；旧属性不静默改为百分比布局。
新作者文档对外部尺寸只生成 slot-*，不同时输出旧 width/height。直接 XML 在同轴同时写两套
外部尺寸来源时拒绝；控件自身的文字对齐、内容 Padding 等不是重复布局来源。

以下是目标语法示例，导航区域使用普通文本占位，不代表已实现导航控件：

```xml
<OverlayPanel padding="0">
  <ImageViewport id="scene" slot-width="100%" slot-height="100%" />
  <AnchorPanel id="tools" slot-width="100%" slot-height="100%">
    <VBox id="transform-tools" padding="8" gap="4"
          slot-x="point(0, 12px)" slot-y="point(0, 64px)">
      <Button text="平移" />
      <Button text="旋转" />
      <Button text="缩放" />
    </VBox>
    <Label id="navigation" text="导航"
           slot-width="104px" slot-height="104px"
           slot-x="point(1, -16px)" slot-y="point(0, 16px)"
           slot-pivot-x="1" slot-pivot-y="0" />
    <Label id="selection-summary" text="当前选择"
           slot-width="50%" slot-height="28px"
           slot-x="point(0.5, 0px)" slot-y="point(1, -16px)"
           slot-pivot-x="0.5" slot-pivot-y="1" />
  </AnchorPanel>
</OverlayPanel>
```

### 8.2 描述与校验

扩展现有 WidgetDescriptor 的布局元数据：属性类型、合法单位、默认值、Slot 类型、适用条件、
能力支持和可绑定性；原有构造器兼容默认值。Palette 和 Inspector 消费同一注册描述。
父描述决定孩子可使用什么 Slot，叶子描述决定是否支持精确排列；不能只检查标签是否存在。

统一纯验证器接受文档、样式与声明式 schema，输出规范布局值和有界诊断，不创建窗口、GPU、
不调用自定义工厂。内置控件的参数约束与工厂复用同一验证函数。
自定义控件要进入可保存作者文档，必须提供足够的声明式 schema；仅提供运行时回调的控件
可以用于应用 Rust 组合，但不能以“没法校验”为由自动通过作者文档提交。

CSS 级联后、XML 显式属性覆盖的顺序保持现状。Slot 样式也保留来源信息；主题改变后解析到
新的几何值才请求 Layout 失效。非法新值保留上一成功结果并回报错误。
布局绑定不得在布局执行过程中同步写回文档；一次事件事务结束后应用输入，再进行布局。

## 9. UI 作者模型、操作与预览

### 9.1 唯一持久来源

建议下一作者 schema 将父子边存为有序 `ChildLink { child: NodeId, slot: StoredSlot }`；
节点保存 kind、内容、外观、容器参数，不再另外保存 position/size 作为当前布局真值。
StoredSlot 使用带 kind 的 DTO，复用公共值校验；不序列化运行时 WidgetRef。
无父根节点没有 incoming Slot，尺寸由 PreviewHost/运行宿主确定。

父子身份由文档图唯一确定；查找 parent 可以派生缓存，但不能再写入另一套 parent/slot 映射。
复制子树生成新 NodeId；重排保留 ID；删除连同边删除；reparent 在一个事务内转换 Slot 并检查环。

### 9.2 正式操作

建议在现有 ui.widget_* 与 ui.property_set 入口之上，增加可发现的布局操作：

| 操作 | 内容 |
| --- | --- |
| ui.layout_set | 对某个孩子的 incoming Slot 应用类型化 patch；同次编辑可原子改变模式与值 |
| ui.layout_apply_preset | 九宫格或拉伸预设；明确 keep-rect / reset-offset 模式 |
| ui.layout_convert_unit | px / % / Auto 转换；必须带可验证的当前父基准，未定/零基准拒绝无法反算的转换 |
| ui.widget_reparent 扩展 | 指定转换策略与新父，转换结果可预览，提交完整旧边删除与新边增加 Diff |

patch 使用规定字段与类型，不接受任意属性路径执行代码。目标必须包含完整资产/节点身份和
expected revision。应用中的转换控制器先校验测量快照与当前文档、视口、布局 generation 一致，
再把预设/单位转换降低为明确的 layout patch；领域 Adapter 只验证结果、父引用和事务，不读取 Widget。
不能把调用方随意给出的矩形当成“当前布局”凭证。缺少可信当前几何时拒绝保持矩形转换，
仍可执行显式语义值或明确的重置布局策略。

### 9.3 预览与直接操作

由应用中的作者预览适配层将文档降低为声明式 IR 并构建正式 EUI 子树，建立 NodeId → WidgetId 映射。
不在每帧生成再解析 XML；XML 是导出/交换入口。
现有 BuildOutput 只有 XML id → WidgetId 索引，需增加与作者名称无关的 SourceElementKey 来源表。
EUI 只认识通用来源 key，ui_editor/应用适配层提供 NodeId 映射；不把 XML id 改成 UUID，
以免破坏现有 #id 样式和名称引用。生成的包装节点也有独立来源标识。
布局算法仍只在 EUI。几何查询返回文档修订、布局 generation、NodeId、父内容区、分配矩形和实际 bounds，
选择框/锚点/尺寸工具读取同一代结果；重建或切换文档后拒绝旧几何输入。

Design 模式由设计交互层截获选择、移动和尺寸手柄，阻止按钮执行用户业务；Preview 模式让
内容正常接收输入。设计交互层只改变输入目的，不另算控件几何。
画布缩放只改变查看坐标，不改变文档百分比或固定工具层尺寸。

一次拖动保留开始快照并生成暂态预览，释放后提交一个完整布局 patch；Esc/失焦/对象失效取消。
属性面板按父 Slot 展示有效字段，支持单位、锚点、对齐、边距和 min/max；多选保留未改字段。
现有正式 UI 编辑器仍需完整 Canvas/Inspector 接入，实施计划不得把本节简化为只加字段。

## 10. 兼容与显式迁移

旧 schema 2 使用多子 Canvas/绝对 Panel、position/size 和 attributes；旧 DTO 保留专用解码器，
新字段只写入新版本。旧运行 XML 的 Canvas/Panel/Dock 含义不改变。

迁移步骤：

1. 解码旧文档，校验层级、身份、重复属性、有限尺寸及资源预算；保留原字节。
2. 选择明确迁移意图：默认保留作者预览意图，生成转换摘要，不声称同时保留已不同的旧运行结果。
3. 绝对 Panel 转 AnchorPanel；旧 Canvas 下增加单一内容容器，再承接原子项的左上 Anchor Slot。
   原节点 ID 保留，新增容器按现有迁移身份机制生成稳定新 ID，重复执行迁移得到相同映射。
4. 显式保留原 padding/gap 与有效小数。Panel 改标签会影响 tag 样式，新包装也可能被 `*` 规则命中；
   必须比较转换前后 resolved style，保留原 id/name/class，并转换受影响规则或局部显式值。
   当前 CSS 只支持 tag/id/classes，不为尚不支持的后代选择器增加迁移机制。
   冲突的 attributes 不静默丢弃；旧布局包含动态裁剪差异时
   用多视口夹具比较，不能自动等价转换的文档返回阻断诊断和原始内容。
5. 纯校验通过后构建受控预览，验证 child policy 和实际可安排性；完成前不覆盖旧资源。
6. 使用现有 prepare_domain_migration 与 apply/recovery 正式流程处理 saved/dirty 双镜像、备份和
   历史屏障；不以普通属性写入替代格式切换。原子发布新 revision，失败保留上一成功版本。

重开与提交使用相同不变量。未知新 schema 拒绝有损写回；回退代码后通过旧版本资源恢复，
不得要求旧程序降级保存新布局。稳定 semantic Diff 完整描述新增容器、边和 Slot 变化。
兼容路径只服务旧文档，不继续加入锚点、百分比等新功能。

## 11. 场景编辑器工具层

```text
Cell Editor / Editor Area
└─ OverlayPanel
   ├─ ImageViewport：场景图像与视口输入
   └─ AnchorPanel：固定于视口坐标的工具层，ChildrenOnly
      ├─ FloatingToolPanel：手柄 + VBox/HBox + 变换按钮
      ├─ 导航区域：右上 Anchor Slot，控制器负责相机命令
      └─ 选择摘要：底部定位
```

工作区边栏和底部资源区仍由现有 Workbench 决定，不能把整个工作台迁移成 AnchorPanel。
ImageViewport 的图像 ID、相机和 GPU 生命周期保持宿主所有权。

浮动面板状态机：Idle → Armed → Dragging → Commit 或 Cancel。
手柄按下后捕获指针，超过已有风格一致的阈值才拖动；按钮不启动拖动。
DragMove 只更新暂态 offset，Up 提交一次偏好动作；Cancel/失焦/视口切换恢复开始位置。
拖动开始时记录父视口身份、坐标基准、尺寸与变换；这些基准在手势中变化才取消，
避免沿用旧坐标继续写入。DragMove 自己造成的 Slot 排列与布局 generation 更新不取消手势；
视口基准 generation 与普通子项布局 generation 分开，不能用任意重排判定拖动失效。

位置模型保存角落、偏移、方向、可见性和版本，按稳定工具 ID 由应用通过既有
ProjectUserStateWriter 存为工作区偏好；组件不直接持有持久写入器。
恢复时按当前视口重新夹取，至少保留手柄；工具大于视口时保留可触达区域和内部滚动。
窗口临时缩小只计算有效位置，不覆盖用户希望恢复的原始偏移；完成主动拖动才保存新偏移。
方向切换后重新测量，提供四角放置与重置操作；精确吸附和跨视口 Dock 留到后续。

布局偏好不进入 Scene 文档 History；实体移动/旋转/缩放仍通过场景事务。
工具层接入必须证明同一手势不会同时触发 ImageViewport 相机事件和工具操作。

## 12. 失效、预算与验收契约

布局参数或内容测量变化请求 Layout；纯悬停、颜色变化只请求 Paint。
移动单个工具的 Slot 不重建 Widget ID；现有 Scene 仍可安排活动树，本轮不承诺全新的局部布局调度器。
高频查询使用已完成布局的几何，不能让 Inspector 查询反过来触发另一次文档写入。

输入预算包括节点数、深度、单条属性长度、诊断条数和单次重测次数；优先复用现有文档预算，
缺少的在 L0 固定常量并测试边界，不通过递归深度或循环次数无限扩展。
Grow 的冻结次数上限为子项数；百分比解析没有迭代；几何不接受 NaN/Infinity 作为结果。

验收必须分别证明：

- 几何：百分比、限制、Margin、锚定/拉伸、Grow、换行、零尺寸与未定基准。
- 输入：局部 ChildrenOnly、禁用阻断、顺序一致、嵌套裁剪、取消和焦点。
- 一致性：Rust 与 XML 构造、作者预览与运行、保存重开使用同一规则。
- 兼容：旧构造入口、旧文档、旧 Dock fr、Canvas 多子迁移及失败恢复。
- 集成：真实 Cell Editor 工具层和 UI 作者操作；Desktop/Web 与不同 DPI 分别记录。
- 性能：100/1,000 子项基线、静止帧、持续拖动；区分测量、排列和绘制成本。

完整测试矩阵、源码工作包和阶段退出条件见[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/eui-layout-implementation-plan.md)。
