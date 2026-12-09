# Switch：即时布尔切换

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `Switch`、`SwitchStyle`、`SwitchEvent` |
| 实现 | [控件源码](../src/widgets/switch.rs) |
| 职责与边界 | 即时布尔切换、加载和只读反馈；程序赋值不发用户动作。 |


`Switch` 是基础 EUI Widget，当前值始终为 Boolean。用户改变经现有 `ValueChanged(Bool)`
动作、声明式 Checked 绑定和运行 Host 传递。它不拥有异步任务、作品历史或持久化。

## 参考和决策

本次参考日期为 2026-10-24，当前 [Ant Design Switch](https://ant.design/components/switch-cn/)
显示 6.6.7。官方页面的真实交互覆盖点击、键盘、拖出取消、禁用恢复、加载、两尺寸和两态内容；
受控 checked 则依据官方 API 与 [6.6.7 实现](https://github.com/ant-design/ant-design/blob/6.6.7/components/switch/index.tsx)，
没有将 defaultChecked 演示说成独立受控验收。Cell 的最终构建、自动、运行与视觉结论分别记录于
[本轮实施与验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/switch-refactor.md)。

| 维度 | Ant Design 参考事实 | Cell 基线 `8197b6e5` | 本轮 EUI 合同 |
| --- | --- | --- | --- |
| 用途和值 | 直接改变的二态开关 | checked、Boolean ValueChanged 与 silent setter 已有 | 保留唯一 Bool 值和正式绑定，不新建表单/事务系统 |
| 尺寸 | medium 44×22、small 28×16；滑块 18/12，内距 2 | 38×22、滑块 16、内距 3 | 采用两尺寸，保留显式自定义 Rust 几何 |
| 两态内容 | 文字、图标或组合，按较宽内容稳定撑宽 | 无内部内容 | 两态 Text 与 IconRef；默认按两侧较宽内容量字，不随 checked 改变自然宽度 |
| 不可用状态 | disabled/loading 保留值且不能切换 | 仅显式 enabled | disabled/loading/read-only 在 pointer、keyboard、legacy 和语义入口共用门禁 |
| 键盘 | Space/Enter 切换；Left 关闭、Right 开启；Up/Down 不变 | 通用 Pressable 立即激活 Enter/Space | Space 松开一次，Enter Down 一次且忽略 repeat，方向键设值，取消退役待确认按压 |
| 事件 | 重复方向键保持状态但仍触发同值回调 | ValueChanged 表示值改变 | 只有实际 Bool 改变才发一次 ValueChanged，明确为 EUI 的有意差异 |
| 作者配置 | React props | 只登记 checked/disabled/bind | 同一 registry/builder/纯校验、Inspector、Project Command 与保存重开路径 |

颜色、焦点度量、字体和动画时长继续使用 Cell 主题。任意 ReactNode、DOM 样式/类名、
React Form、checked/value 别名全集、独立异步请求引擎均不在本轮范围。

## 状态和输入

- `checked()` / `set_checked(bool)` 保留；Host、binding 和普通 setter 静默。
  值确实变化时取消尚未完成的按压并立即显示新状态；相同值重新投影不会取消有效按压。
- 指针在实际轨道内按下并在轨道内松开才确认。拉伸 Slot 的轨道外空白不切换；
  拖出松开、Pointer Cancel、Escape 和失焦均不提交。
- Space Down 只准备，松开切换一次；长按重复不连跳。Enter 在非 repeat Down 激活一次。
  Left/Right 直接设置 false/true，重复同向不发多余变化；Up/Down 不改变值。
- `set_loading` / `set_read_only` / 禁用均退役未完成按压。即使随即恢复，迟到的松开也不提交。
- `is_enabled()` 只报告显式 enabled，避免将瞬态 loading 回写为运行模型的 disabled。
  loading 从 Tab 顺序移除，readonly 仍可聚焦；两者都不开放 Activate，也拒绝直接语义激活。
  Host 仍可通过已有正式 setter 更新 Bool。
- 语义角色为 Switch，checked 与可选名称独立；两态可见文字是 value，readonly 报 read_only，
  loading 描述为“加载中”。没有为 spinner 增加一套平台忙碌状态协议。

## 布局、主题和动画

`SwitchSize::{Medium, Small}` 默认 Medium，`set_size` 选择几何预设。
`SwitchStyle::from_theme_size` 供主题和声明式入口复用；自定义 `with_style` / `style_mut`
继续拥有自身颜色和尺寸，不会被主题切换覆盖。默认边框为空，使用白滑块、轻阴影及 Cell Accent。
禁用/加载保留 on/off 的颜色区别并整体弱化；loading 在滑块内部显示 spinner。

两侧内容按同一字体请求量字，自然宽度取最大值；中英文、图标及组合共享同一内容区域。
两态切换、loading 和 Host 设置不请求 Layout。改文案、图标、尺寸或几何样式才需要重新测量。
Slot 是权威 bounds，轨道保留自然尺寸并垂直居中，受约束时收缩并裁剪内容；极窄或零尺寸
不得生成反向滑块。轨道/滑块均走 AA，焦点外环单列。加载旋转和交互动画遵守 reduced motion，
加载结束且动画收敛后停止请求连续帧。

## XML 与样式

```xml
<Switch checked="true" bind="settings.autosave" semantics-label="自动保存"/>
<Switch size="small" checked-text="开" unchecked-text="关"/>
<Switch checked-text="已启用" unchecked-text="未启用"
        checked-icon="cell/status/check" unchecked-icon="cell/actions/close"/>
<Switch checked="true" loading="true" semantics-label="同步设置"/>
<Switch checked="true" disabled="true"/>
<Switch checked="false" read-only="true"/>
```

正式属性为 `checked`、`disabled`、`bind`、`size`、`loading`、`read-only`、`checked-text`、
`unchecked-text`、`checked-icon`、`unchecked-icon` 和 `semantics-label`。
size 接受 `medium`、`small` 和默认别名 `default`，不接受几何向量。
两态文字与辅助名称分别限制为 1024 UTF-8 字节；icon 使用现有 IconRef 解析，`none` 或空值清除。
这三个 XML 文字字段原样保留空格与 `token(...)` 样文字，不解释为主题变量；
样式表继续遵守 CSS 自身的值语法，颜色字段仍支持主题 token。
不新增字符串到 Boolean 的隐式绑定转换。

保留 `width`、`height`、`on-color`、`off-color`、`knob-color`、`knob-on-color`、
`knob-size`、`knob-margin`、`corner-radius`、`border-color` 与 `border-width`；
内容可定制 `font-size`、`color`、`content-margin`、`icon-size`、`content-gap`、`disabled-opacity`，
焦点可定制 `focus-ring-color`、`focus-ring-width` 和 `focus-ring-gap`。
CSS 的枚举预设先选主题度量，再应用显式覆盖，切换主题不会丢失 small。

原 layout 示例的 `size: 42 24` 已明确迁为 `width: 42; height: 24`，继续保留其自定义外观。
UI 作品中的外部布局仍走 Slot；只对已声明枚举 size 的控件窄放配置。
普通容器的几何 size、布局旁路和行为属性仍由领域候选校验拒绝。

## 作者与演示

Inspector 新配置复用已存在的 `UiAuthorAction::SetProperties` → `ui.properties_set` →
领域 Adapter 候选校验 → 一次 ProjectSession 事务。无窗口命令与 GUI 使用同一属性规则，
非法候选不得改变正文、revision 或历史；reset 删除覆盖，Undo/Redo 和保存冷开仍由 Project 管理。
Switch 的显示内容不扩展 Blueprint 的 UiGetText；Boolean Value 和事件接口保持。

Showcase 的 Data Entry 中有独立 Switch 卡片，展示两尺寸、中文/图标、禁用两态、加载两态、
只读、共享绑定双开关、镜像、真实变化计数、Host on/off/reset 和显式 loading 恢复。
Host 按钮不伪造 Change；演示不计时假扮异步任务完成。

构建、自动测试、Native/Web 实际运行、视觉证据与未验证部分见
[本轮实施与验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/switch-refactor.md)。
