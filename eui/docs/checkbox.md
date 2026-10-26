# Checkbox：选择、半选与标签布局

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `Checkbox`、`CheckboxStyle`、`CheckboxEvent` |
| 实现 | [控件源码](../src/widgets/checkbox.rs) |
| 职责与边界 | 布尔选择与半选展示；不拥有项目属性或事务。 |


`Checkbox` 是基础 `eui` Widget，值仍为布尔 `checked`，沿既有 `ValueChanged(Bool)`、
声明式绑定和 Runtime／Blueprint 接口传递。它不拥有作品、表单提交或作者事务。

## 参考与本轮决策

参考日期为 2026-10-23，官方页面显示 Ant Design 6.6.7。依据分别为
[官方文档](https://ant.design/components/checkbox-cn/)、
[样式源代码](https://github.com/ant-design/ant-design/blob/master/components/checkbox/style/index.ts)
及[全选示例](https://github.com/ant-design/ant-design/blob/master/components/checkbox/demo/check-all.tsx)。

| 维度 | Ant Design 参考事实 | Cell 源码基线 `032657e0` | 本轮合同 |
| --- | --- | --- | --- |
| 外观 | 16px 框、14px 字号、8px 标签间距、4px 圆角；选中底色配白勾 | 默认字号 15，内填充和勾同色叠加 | 采用参考尺寸与选中结构，颜色与字体保留 Cell 主题 |
| 半选 | indeterminate 与 checked 独立，供全选示例派生 | 只有布尔 checked | 独立视觉半选，辅助功能报告 Mixed；值仍是 bool |
| 输入 | 原生 checkbox 的标签、Space 及受控行为 | Pressable 每次 Space／Enter Key 均激活 | Space 释放切换一次，重复 Down 不连跳；Enter 不切换 |
| 布局 | 标签与方框对齐，标签可换行 | 按估计行高定位，旧 layout 未遵守可用宽度 | 实际字形居中；受约束测量、换行与最终绘制使用同一宽度 |
| 组合 | 全选状态由选项值派生 | Showcase 仅有两个独立 Rust 示例 | 正式 XML 布尔绑定、全选／半选、横纵排列与整组禁用演示 |

以上样式与 API 是官方参考事实；Cell 基线是源码事实。官方交互由独立 Computer Use
检查标签点击、禁用三态、外部受控更新、全选与子项选择、Tab／Space／Enter。
当前 Cell 的实际运行与视觉结果应与构建、自动回归分开记录，不能从这张表推断通过。

本轮优先交付单框状态、输入、可读布局、主题反馈及正式组合演示。
React Form、DOM／ref API、ReactNode 标签和新的集合值协议不在本轮范围。
不创建并行的 CheckboxGroup 选择引擎；选项集可以由普通 Checkbox、布局容器和宿主状态组合，
Showcase 的全选示例复用这一路径，不声称完整兼容 Ant Design Checkbox.Group API。

## 状态与动作

- `is_checked()`／`set_checked(bool)` 保持原有布尔合同；程序设置不发用户动作。
- `is_indeterminate()`／`set_indeterminate(bool)` 独立设置半选视觉；设置 checked 不清除半选。
- 用户激活清除半选，并切换原 checked；只发一次 `ValueChanged(Bool)`。
- 禁用保留状态，弱化方框、标记和文字，拒绝指针、键盘与辅助功能激活。
- 点击方框或标签均使用同一 Pressable 输入路径；移出后释放、Escape、取消、失焦或禁用
  不确认按压。Space 按下只准备，释放时确认一次；重复按下不连跳。Enter 不切换。
- 辅助功能 Activate 走同一切换入口；半选报告 `CheckedState::Mixed`，不改成三值数据绑定。
- 启用时方框和标签采用 Pointer 光标，Native／Web 共用 Host 映射。禁用命中遵守共享输入策略，
  不为模仿 CSS 的 not-allowed 光标绕过禁用路由。

Showcase 的 Tab 回归同时覆盖正式 InputManager 快捷键消费与 Widget 焦点路由。
原有控制台全局 Tab 消费会在控制台关闭时截走焦点导航；现在补全由有焦点且有候选的
CommandInput 处理，普通 Checkbox 的 Tab／Shift+Tab 不再经过全局截获。

## 显示与定制

默认使用 16px 方框、14px 字号、8px 标签间距、4px 圆角与 1px 边框。
选中时采用 Cell Accent 底色和白勾；半选时采用中性底色与居中的 8px Accent 实方块。
键盘 focus-visible 使用框外描边；悬停、按压、选择动画只请求 Paint，结束后休眠，
遵守减少动画设置。

单行标签按实际字形墨迹与方框居中，较长标签按可用宽度换行，方框与整段标签居中。
固定窄槽用实际 clip 限制绘制；完整文字仍保留在语义标签中。空标签不再强占最少 72px。
SizeBox 仅指定宽度时，会先按该宽度测量子控件，再计算自动高度；不需要为多行标签猜测固定高度。

XML 使用 `text`、`checked`、`indeterminate`、`disabled` 与布尔 `bind`：

```xml
<Checkbox text="显示网格" checked="true" bind="settings.grid"/>
<Checkbox text="全选" checked="false" indeterminate="true"/>
<Checkbox text="不可修改" checked="true" disabled="true"/>
<SizeBox width="240"><Checkbox text="根据可用宽度自动换行的中文与 English 标签"/></SizeBox>
```

半选是独立显示状态，不新增 `bind-property="indeterminate"` 或字符串集合往返协议。
宿主可在选项变化后用 Rust API 派生 checked／indeterminate；Showcase 展示了这种组合。

保留原 Rust 样式字段；新增 `selected`／`selected_hover` 与独立 focus ring 颜色、宽度和偏移。
声明式定制包括 `box-size`、`background`、`border-color`、`border-width`、`corner-radius`、
`checked-background`、`checked-hover-background`、`check-color`、`indeterminate-color`、
`disabled-background`、`disabled-border-color`、`disabled-color`、`focus-ring-color`、
`focus-ring-width`、`focus-ring-offset`、`check-stroke-width`，以及原有字体、间距和物理尺寸。
显式文字颜色作用于正常、悬停、按压与选中态，禁用态继续使用禁用色。

## 验证入口

```bash
cargo test --locked -p eui --test checkbox_interaction --test checkbox_layout --test checkbox_declarative
cargo run --locked -p ui_showcase
```

Showcase 的 Data Entry 首张卡片为 Checkbox：基础三态、禁用三态、受控双向绑定、外部更新、
全选／半选、整组禁用、横纵排列和长文换行。实际验收应分列 Native 与 Web，
并检查主题、焦点外环、标签点击、按键、全选和禁用恢复。
