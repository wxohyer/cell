# SegmentedControl：稳定身份的即时单选

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `SegmentedControl`、`SegmentItem`、`SegmentId` |
| 实现 | [控件源码](../src/widgets/segmented.rs) |
| 职责与边界 | 稳定身份的单项选择，支持受控与空选择；领域值由外层适配。 |


`SegmentedControl` 用于少量互斥选项的即时切换。当前业务动作仍是
`SelectionChanged`，载荷仍为 `Selection { index, key: StableId(SegmentId UUID) }`。
默认 Selected 绑定捕获 Number 下标，输入保留既有 Number／可解析数字 Text 兼容。

## 参考与本轮范围

参考日期为 2026-10-24，当前 [Ant Design Segmented](https://ant.design/components/segmented-cn/)
显示 6.6.7。官方实际运行覆盖基础／受控选择、动态追加、禁用、三尺寸、横纵排列、block、
胶囊及图标；删除选中项只有上游源码说明，没有官网 live 操作入口。
源码、参考实测、Cell 运行和决策四类证据分别记录，完整验收见
[本轮实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/segmented-control-refactor.md)。

| 维度 | 官方参考事实 | Cell 基线 `0cbe265e` | 本轮合同 |
| --- | --- | --- | --- |
| 选项值 | string/number value 与 onChange | Number 下标、StableId 载荷 | 保留数字协议；Item key 只定义项身份，不改成 Text 值绑定 |
| 尺寸与排列 | 24/32/40、横纵、block、round | 固定默认样式，忽略布局 max | 三尺寸与精确 Slot，默认自然宽度，block 横向等分，纵向按行排列 |
| 内容 | 文本／图标／任意 ReactNode | 只有 label | Text 和正式 IconRef，完整语义名称；受约束时按字素省略 |
| 指针 | 拖出及跨项释放均取消 | 按住 Move 可改写 pressed index | Down 锚定同一个稳定 ID；同项释放才确认 |
| 键盘 | 四方向循环、跳禁用；Home/End 未改值 | 没有键盘选择 | 四方向即时选择；Space 释放确认当前内部焦点项；Enter/Home/End 不改选择 |
| 焦点与语义 | radiogroup + radio，实测有根／checked 两个 Tab 站 | TabList、无单项语义 | 单组 Tab 焦点、内部项导航，复用 Group + RadioButton 虚拟项，明确为 EUI 简化 |
| 动态项 | 官方追加保持选中；上游 value 缺失不自动改值 | 删除当前项静默选邻近项 | 幸存 ID 保留；沿既有邻近下标删除策略，Host 配置不发用户动作 |
| 作者接入 | React state 与 DOM | KeyedMultiple/Data，正式 UiTree 与 Player 拒绝 | 继续保持数据项组件边界，Slot 不是作者可用声明 |

本轮优先基础控件、声明式构建与绑定、现有 Inspector/顶栏调用方和 Showcase。
任意 ReactNode、DOM name/classNames、tooltip 系统、RTL、自定义任意子树、字符串值协议，
以及正式 UiTree 数据项／Player／Blueprint 作者化均不在本轮范围。

## 状态、身份与动作

`SegmentId` 是项的稳定运行身份，label 和当前位置都不充当身份。
`selected()` 返回 ID，`selected_index()` 返回当前位置。`set_selected` / `set_selected_index`
是静默 Host 更新，允许保留指向 disabled 项的当前值；用户入口始终拒绝禁用项。
Rust API `set_selection(Option<SegmentId>)` 支持显式无选择，`None` 可用于混合值展示；
无效 ID 不改变投影。`set_controlled(true)` 使用户操作只输出意图，宿主接受并调用
`set_selection` 后才改变选中值，拒绝不需要补偿写入；默认仍即时更新自身选择。
受控模式的集合更新保留幸存 ID，选中项被删除后变为 None，追加／重排不替混合值选择第一项。
`SegmentItem::with_selection_value` 可在 Rust 组合适配中指定动作载荷，例如对齐字段的 Text；
省略时保持 `Selection { index, key: StableId }`，声明式与绑定协议不变。
`set_segment_icon` 在同尺寸图标间替换时只 Paint；出现或移除图标仍重测布局。
同值投影保留有效按压，不同值更新取消待确认输入。

`from_items`、`set_segments`、`push_segment`、`remove_segment` 与旧 `segments_mut` 保留
或补充集合操作。替换／重排后优先按原 ID 保持选择；选中项被删除时沿旧邻近下标策略
选择幸存项（受控模式保留 None），空列表为 None。这些都是 Host 配置，计数不能伪装成用户 Change。
若宿主使用数字下标模型，数据变更后由宿主明确协调模型下标。

每个有效项应具有独立 ID。Rust 便捷集合入口以及旧可变切片的下一次布局会为后续重复 ID
分配新 ID，避免重复虚拟身份；声明式显式重复 key 直接拒绝。稳定业务引用应使用合法唯一 ID。
集合、启用状态、宿主值或控件轨道边界变化会退役按压，恢复之后的迟到释放不再提交。

指针仅接受 Primary，真正命中正面积的项才建立捕获。跨项／拖出释放、Cancel、Escape、失焦
均取消；空白、间隙及零尺寸不选择。同项重复点击不产生 SelectionChanged。
四方向键循环并跳过禁用项，纵向也接受四键；Space 不取消已有单选。
空列表、整组禁用或所有项禁用时不进入 Tab 焦点环。整组禁用仍弱化显示原选择。

项级普通语义 Focus / Activate 走同一用户选择函数，虚拟 ID 同时包含 control owner 和项 ID。
有界观察提供带预算的名称／当前值与选项元数据；未扩展通用 guarded selection 协议。
系统读屏和 Web DOM 辅助功能是否可用必须看实际 Host 证据，不能从内部语义单测推断。

## 布局与显示

`SegmentedSize::{Small, Medium, Large}` 的单行最小外高为 24/32/40，内距 2，字号 14/14/16。
`SegmentedOrientation` 默认 Horizontal，`SegmentedShape` 默认 Default，`block` 默认 false。
默认按内容自然宽度；显式 block 填可用宽度，横向项等分，纵向项铺满内宽且保持自然行高。
明确的自定义 min_size、segment-size 和字体继续生效。

measure 遵守约束，arrange 保留权威 Slot；实际轨道在宽槽内保持自然尺寸并垂直居中。
窄槽按可用空间收缩各项并裁剪内容，不生成反向 Rect。长标签按字素边界省略，完整标签
保留在语义中；图标和文字共同量字，最终文本按实际字形墨迹垂直居中。
`display_label(id)` 查询的是布局后的显示缓存，原始 label 始终保留在 SegmentItem。

Light 默认轨道背景为精确作者 sRGB `#F5F5F5`（245/245/245），选中面使用 Surface。
选中块从当前可见矩形直接插值到目标矩形，不沿下标绕经中间项；位置与尺寸使用 300ms、
`cubic-bezier(0.645, 0.045, 0.355, 1)`，对应 Ant Design thumb 的 slow/easeInOut。
进行中的重新选择从当前画面连续重定向；首次显示、结构与布局几何变化直接对齐新选中项。
Host 设值后即使立即 render，尚未观察的新目标也会保持唤醒；首次观察不消耗此前 idle 的
时间差。关闭 motion 或中途开启 reduced motion 都将选中块立即对齐，不影响逻辑值或事件。
交互动画仍复用 MotionTheme 的启用／减弱策略；选值、shape 与纯颜色变化只 Paint。
动画结束休眠，同项内稳定移动重用 mesh。自定义 `with_style` / `style_mut` 保有显式样式所有权；
声明式从主题尺寸预设后应用覆盖，未声明的 Host 配置不会在主题刷新时丢失。

## Rust 与 XML

```rust
let mut control = SegmentedControl::from_items([
    SegmentItem::new("列表").with_icon_ref(cell_icons::builtin::navigation::LIST_VIEW),
    SegmentItem::new("看板").with_enabled(false),
]);
control.set_size(SegmentedSize::Small);
control.set_block(true);
```

Rust 图标常量应以实际注册包为准；声明式示例使用正式已注册引用：

```xml
<SegmentedControl selected="0" bind="view.mode" size="medium"
                  block="true" shape="round" semantics-label="视图模式">
  <Item key="list" text="列表" icon-ref="cell/navigation/list-view"/>
  <Item key="board" text="看板" disabled="true"/>
  <Item key="calendar" text="日历"/>
</SegmentedControl>
<SegmentedControl size="small" orientation="vertical">
  <Item icon-ref="cell/status/check" semantics-label="已完成"/>
  <Item icon-ref="cell/actions/close" semantics-label="已取消"/>
</SegmentedControl>
```

父属性为 `selected`、`bind`、`size`、`orientation`、`shape`、`block`、`disabled`、
`semantics-label`；size 接受 small/medium/default/large。每组最多 256 项，文字、名称和 key
各最多 1024 UTF-8 字节；显式 key 非空且唯一，以 owner/key 生成内部 ID。key 不成为绑定值。
非法整数、非有限数、负数、小数或越界索引拒绝而不夹为零或截断。

父名称与 Item 文字／名称保留 XML 字面空格和 `token(...)` 样文本；CSS 按自己的值语法解析。
原先宽泛 descriptor 中未实现的 items/mode 与多余动作登记已移除，实际只发 SelectionChanged。

样式保留 width/height、segment-size、background/border-color/color、selected-background/color、selected-font-weight（选中段字重，默认 regular，工具栏场景可 semibold）；
补充 font-size、control-padding、segment-padding、segment-spacing、rounding/radii、各状态色、
icon-size/icon-gap、focus ring 和 divider。完整登记以 `WidgetFactoryRegistry` 为准。
顶栏 88×32 使用紧凑 segment-padding 保住 Dark/Light 完整文字；Inspector 保留 42×26
自定义项尺寸，在实际 28px 槽内收缩，并使用明确紧凑留白。
内置顶栏和 Inspector 过滤器不再覆盖基础轨道背景；显式应用 background 仍可自定义。

正式 UiTree 的 Data topology 校验仍拒绝此组件；不能把 Item 当作普通 UiNode 子控件，
也没有新增 options JSON、作者历史、保存或运行值 writer。需要作者化时应另行决定可信数据项
与公开协议，然后走 ProjectSession 现有命令，不以本轮基础 Widget 冒充完成。

## 验证入口

Showcase 的 Navigation 页有独立 Segmented 卡：基础尺寸、方向、均分、胶囊、图标、禁用、
受控数字镜像／计数、静默 Host、动态项与空／全禁用。实际验收还需检查顶栏主题入口，
构建、自动、Native/Web 运行、视觉和辅助功能边界分别记录于
[本轮实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/segmented-control-refactor.md)。
