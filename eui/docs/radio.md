# Radio 单选项与单选组

Radio 用于少量互斥选项，全部选项保持可见。正式入口是基础库 `RadioButton` 与
`RadioGroup`，不依赖应用或项目状态。默认主题与局部完整样式所有权遵守
[组件公共契约](component-contract.md)。

## 参考与边界

本次参考 [Ant Design Radio](https://ant.design/components/radio-cn/)，于 2026-10-28
核对官方 API、示例及主题变量。以下表格区分参考事实、原源码事实和采用的合同。

| 维度 | Ant Design 参考事实 | 重构前 Cell 源码事实 | 本次合同 |
| --- | --- | --- | --- |
| 单选值 | Group 提供 value 与变化回调 | 只有单项 bool，宿主负责互斥 | Group 维护唯一稳定 key，重复激活不发事件 |
| 选项 | 配置 label/value/disabled | 只有独立标签和 enabled | 配置项包含 key、标签和禁用状态 |
| 组织 | 横纵排列及 block | 两个独立 Rust 示例项 | 正式组支持横纵排列、铺满宽度 |
| 外观 | 圆形、按钮描边和填色 | 圆形与单套交互颜色 | 圆形及按钮形态；按钮三尺寸 |
| 输入 | 同组方向键更改选择 | 单项激活，无组内导航 | 一个组焦点入口，方向键循环并跳过禁用项 |
| 控制 | React controlled/default API | setter 静默，Checked bool 绑定 | 沿用 EUI 静默 setter 和正式 ViewModel 绑定 |

不引入 React 组件属性、DOM `name` 或浏览器原生表单提交。组的身份由 Widget ID
隔离，不用标签或数组下标充当应用选项身份。任意 Widget 作为 option 内容、业务表单校验
及 HTML required 暂不纳入本次范围。

## 使用

独立项保留 `RadioButton::new`、`set_selected` 与 Checked 布尔绑定。
其 setter 静默更新，用户从未选中转为选中时产生一次 SelectionChanged(true)。
需要互斥时使用 RadioGroup，避免宿主手工协调多个独立项。

Rust 入口 `RadioGroup::new` 接受 RadioOption 集合；`set_value` 静默投影
`UiSelectionKey`，`None` 清除，未知 key 保留原值并返回 false。`set_options` 对重复或空文本
key、超过 256 项的集合原子拒绝；合法重排保留身份与值，删除当前项后清空选择。
未提供初始值时不自动选择首项。声明式 Text 绑定使用文本业务 key，宿主空串清除选择，未知非空 key 保留原值。
`bind` 开启受控模式：
用户动作交给 ViewModel，再由同步投影值；不绑定时组自行维护选择。

无障碍采用现有 Group 根与虚拟 RadioButton 子项，子项提供 checked、selected、enabled
及 Activate。无需扩展平台角色枚举；禁用组屏蔽所有子项动作，单项禁用不改变宿主选中值。

```xml
<RadioGroup bind="settings.target" semantics-label="运行平台">
  <Item key="desktop" text="Desktop"/>
  <Item key="web" text="Web"/>
  <Item key="soon" text="Coming soon" disabled="true"/>
</RadioGroup>
```

`orientation="vertical"` 纵向排列；`option-type="button"` 使用按钮形态；
`button-style="solid"` 使用填色；`size="small|medium|large"` 设置按钮尺寸；
`block="true"` 分配可用宽度。RadioGroup 当前外观直接由 Theme 派生，不提供每项任意内容或细粒度 CSS 视觉覆盖。
组内选择即时绘制，独立 RadioButton 保留选中动画。

独立 Radio 默认 16px 圆、8px 圆点、14px 字号；
已选中使用主色填充和 `on_accent` 对比色圆点，键盘焦点以独立外圈表达。

## 验证

实际展示入口是 UI Showcase 的 Data Entry 页，包含共享值横纵组、描边与填色组、禁用
已选项、独立项和 block。切换主题应保留值与 Widget 身份。

自动测试、编译、Native/Web 运行与视觉观察必须分别记录。测试命令和本轮结果待候选
冻结后补充；源码能力表不构成界面验收。

## 2026-10-28 验收记录

实现基线为 `ae294299da3a0e0c540d238caded1e42fdeb0f74`。独立自动验证使用
GPT-6.1 Sol／轻度；ComputerUse 参考与界面验证使用 GPT-6.1 Terra／高。
机器可读结果见[本轮凭证](evidence/radio-refactor-2026-10-28.json)。
生成物统一位于 `/Volumes/App/codex/radio-refactor-2026-10-28/`。

- 环境：Rust 1.99.0、锁文件未修改、LFS 检查通过。
- 自动回归：最终定向 `conformance_input` 6、`radio_group` 6、`radio_refactor` 7，全部通过。
- EUI 库测试：默认 889 通过／7 忽略；all-widgets 1018 通过／7 忽略。
- 编译：Native Showcase、EUI wasm、Showcase wasm 与最终 Trunk release 包通过。
- Showcase：新增 Radio 卡曾挤出 Checkbox 初始可见位置，实际指针用例发现失败；
  全套旧布局结果为 85 通过／3 失败／1 忽略（413.22 秒），三条失败分别是指针批量、
  受控镜像点击和 Tab 前置点击。移至 Data Entry 尾部后，全部 7 个 Checkbox 定向回归
  通过（88.03 秒），包含这三条。未再重复整套 Showcase，保留原始失败记录。
- 官方参考实操：互斥、重复选择保持状态、方向键循环和跳过禁用、outline/solid 外观均已观察。
- Native：独立包中点击 Orange，横向、纵向、outline、solid 四组及状态文本同步；
  深色截图可见圆形、按钮尺寸和 block。方向键工具调用超时或中断，结果未获验证。
- Web：最终包通过 HTTP 加载并显示 Overview；canvas 未暴露内部 AX 控件，后续定位点击
  被工具中止，未进入 Radio 卡，故 Web Radio 交互、主题与键盘未计通过。

Native R3 包包含相同控件逻辑，Radio 卡位于 Checkbox 前；最终 R4 仅移动该卡至页尾，
保留已有输入控件初始位置。最终包位于 `native-r4/Cell Radio Final QA.app`，本次未通过
ComputerUse 完成 R4 Native 交互复验。R3 截图不能作为 R4 页面位置的证据。

本轮界面验收不完整，尤其 Native 键盘、Light 与 Web Radio 的实际交互仍需补验。
工具中断没有证明是人工操作，也没有证明控件逻辑错误；Native R1 采样与日志已保存，
未据此修改平台输入或渲染代码。编译与真实 Scene 自动测试不能替代这些缺失证据。

## 后续界面补验（2026-10-28）

本次继续采用 Terra／高执行 ComputerUse。完整 R4 Showcase 在单实例状态读取时仍遇到
超时，已保留进程采样，不能据此归因 Radio；窄验收示例使用同一正式工厂、绑定、Input
和 Native Host，单独验证控件行为，不替代完整 Showcase 的产品页验收。

窄 Native 已实际确认：点击 Orange 后四组与文案同步；Right 在 Orange 与 Apple 间循环
并跳过禁用 Pear；Home 选 Apple、End 选 Orange；Space 保持已选 Orange；Tab 从横向组
进入纵向组。Light 下选择 Orange 后切回 Dark，四组保持 Orange，深浅主题均已截图核对。

Web 使用正式 R4 Showcase（`55128`，Wasm 摘要以原始 R4 凭证为准）：搜索 radio 后进入
Data Entry 页尾，实际点击、Right 循环与禁用跳过、Home／End、Space、Tab 均已完成；
点击禁用 Pear 或禁用组 Orange 不改变值；切 Light 保留四组 Orange，并核对 outline、
solid 和 block。截图为 `web-orange.png`、`web-keyboard-skip.png`、`web-light-orange.png`。

因此 Radio 的窄 Native 键盘／Light 及正式 Web 交互已补验。完整 Native Showcase 状态读取
超时仍单独保留，不以窄界面冒充完整 Native 产品页验收；本次没有证据要求修改 Radio 代码。

窄示例运行方法见 [Widgets 示例](../../examples/eui/widgets/README.md#radio--tooltip-窄界面验收)，
本轮原始生成物位于 `/Volumes/App/codex/radio-ui-acceptance-2026-10-28/`。
