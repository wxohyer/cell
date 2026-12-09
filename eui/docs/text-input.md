# TextInput：文本输入

## 核心职责与入口

| 项目 | 说明 |
| --- | --- |
| 核心类型 | `TextInput`、`TextInputStyle`、`TextInputEvent` |
| 实现 | [控件源码](../src/widgets/text_input/mod.rs) |
| 职责与边界 | 文字、选区、IME 与局部编辑缓冲；不替代项目 Undo/Redo。 |


`TextInput` 是保留式文本编辑控件。单行与既有 `multiline` 模式使用同一个编辑状态、
UTF-8 字节选区、扩展字素导航、IME、剪贴板 revision 和输入路由。控件只报告输入结果；
作者修改由宿主的 Draft、Project Command 与统一历史处理。

## 尺寸、形态与状态

| 参数 | Rust 类型 / XML 或 CSS 值 | 默认 |
| --- | --- | --- |
| `size` | `TextInputSize`；`small` / `medium`（别名 `middle`）/ `large` | `medium` |
| `variant` | `TextInputVariant`；`outlined` / `filled` / `borderless` / `underlined` | `outlined` |
| `status` | `TextInputStatus`；`none` / `error` / `warning` | `none` |

三档单行基线高为 24 / 32 / 40 逻辑像素。尺寸与形态先从当前主题计算完整样式，
再应用明确的字号、内边距、宽高和颜色；显式 `height` 不被尺寸档位覆盖。
`width` 单独覆盖宽度，保留所选档位的高度。`set_size` / `set_variant` 是 Rust 入口；
声明式原位更新使用一次最终样式和 metadata 应用，避免中间 preset 产生额外 Layout。

Outlined 使用完整边框和焦点环，Filled 使用填充背景，Borderless 不显示框线，
Underlined 使用底边。hover、focus、disabled、read-only 都由真实交互状态绘制。
`set_error` / `error` 继续提供兼容的错误说明，说明行会影响测量高度；`status` 本身
不添加文案行。状态与计数提示不替代宿主的业务验证。

现有 `background`、`background-hover`、`background-focus`、`background-disabled`、
`background-read-only`、`border-color`、`focus-border-color`、`error-color`、
`border-disabled`、`text-disabled`、`text-read-only`、字号、字重、内边距、圆角、
光标与选择颜色继续生效。新增 `hover-border-color`、`warning-color`、
`background-filled`、`background-filled-hover`、`focus-ring-color`、
`focus-ring-error`、`focus-ring-warning`。通用 `background` 同时覆盖 Filled 背景；
明确的 Filled 专用字段可进一步覆盖它。

## 装饰、清除与计数

| XML 功能属性 | 合同 |
| --- | --- |
| `prefix` / `suffix` | 仅显示的文本，不进入编辑正文、选区或提交值 |
| `prefix-icon` / `suffix-icon` | 注册的 `IconRef` key；空字符串清空，非法 key 拒绝 |
| `allow-clear` | `true` / `false`，默认 `false` |
| `show-count` | `true` / `false`，默认 `false`；显示已确认正文的计数 |
| `max-length` | 非负整数，缺省无硬上限；按 UTF-16 code unit 限制用户插入 |
| `count-max` | 非负整数，缺省无软上限；超出只提示，保留完整正文 |
| `count-mode` | `utf16`（默认）/ `graphemes`；决定显示计数与软上限的单位 |

Rust 使用 `set_prefix` / `clear_prefix`、`set_suffix` / `clear_suffix`、
`set_prefix_icon(Option<IconRef>)`、`set_suffix_icon(Option<IconRef>)`、
`set_allow_clear`、`set_show_count`、`set_max_length(Option<usize>)`、
`set_count_max(Option<usize>)` 和 `set_count_mode`。
`count()` 不含预编辑，`count_exceeded()` 报告软计数告警。若使用 `graphemes` 而未设
`count-max`，只显示当前字素数，避免把 UTF-16 硬上限用作另一单位的分母。声明式长度上限统一接受
0..=4294967295，Native 与 wasm32 使用同一个范围。

`A🔥中` 的 UTF-16 计数为 4，扩展字素计数为 3。`max-length` 与 `count-max`
是独立合同：硬上限保持 UTF-16 语义，切换显示策略不会改变硬上限的单位。
输入、粘贴、IME commit 与语义 `SetValue` 共享准入；硬上限按完整字素前缀截取，
不拆开 surrogate、组合字符或 ZWJ emoji，选区替换按最终拼接候选计算。
预编辑不提前截断、不发值变化。宿主 `set_text`、`set_text_silent` 与绑定投影
保留权威原值，即使原值已超上限；普通删除可减长，新的插入或替换须满足硬上限。

装饰、计数与清除保留同一个输入 WidgetId、正文、选区和编辑状态。它们共同预留文字区，
测量、绘制、命中、拖选、横向滚动和 IME caret 使用同一内容矩形；装饰不覆盖编辑文字。

清除在完整点击确认后产生一次 `ValueChanged("")` 和一次 `Cleared`，不隐式 `Submitted`。
按下后移出释放或取消不清除；清除保留输入焦点，退休预编辑和旧剪贴板写回资格。
空值、只读与禁用时不能激活清除。虚拟装饰语义动作遵循 Scene 的正常有界与身份门，
不能绕过 guarded semantics 对未知目标的拒绝策略。

## 密码、只读与赋值

`password="true"` 使用扩展字素遮罩；`password-reveal="true"` 显示显隐开关，
`password-visible` 设置当前显示状态。Rust 入口为 `set_password_reveal`、
`has_password_reveal`、`set_password_visible`、`is_password_visible`。
`set_password_visible` 是宿主配置入口；禁用仍保留指定显示状态，用户按钮与辅助激活
继续拒绝禁用交互。
指针点击显隐开关保留输入焦点与选择，不额外产生失焦提交；键盘 Tab 真正移入显隐
Button 时遵守既有焦点转移与 IME 退休，显式开启 `submit-on-blur` 时仍可正常失焦提交。
在显隐 Button 上 Enter / Space 只激活按钮，不额外触发父输入 `Submitted`。
显隐只改变展示，密码身份始终保持 sensitive；复制、剪切、Debug、辅助语义与外部观察
仍受密码保护。可信宿主收到的值动作保持原有 sensitive 标记。

只读允许聚焦、导航、选择和复制，禁止正文修改、清除和提交；禁用不接受交互。
进入只读或禁用时退休未确认 composition，避免重启后恢复陈旧组合文字。

`set_text` 的同值调用与声明式受控 echo 不重置选区、composition 或 clipboard revision。
新宿主值退休旧编辑状态；`set_text_silent` 即使同值也明确退休旧租约。完整边界见
[密码与作者字段](password-and-author-fields.md)。宿主值不按用户输入规则静默改写。

用户单行插入移除 CR、LF、U+2028 和 U+2029。`multiline="true"` 保留换行、换行导航与
测量能力。默认 Enter 提交，IME 正在组合时的 Enter 不提交；按住 Enter 不重复提交，
释放或失焦解除物理按键锁。`submit-on-blur` 默认关闭，未确认预编辑不发失焦提交。
控件不增加局部 Undo/Redo，也不抢占 Project 历史。

## 声明式与作者校验

```xml
<TextInput id="name" size="medium" variant="outlined" status="warning"
           prefix-icon="cell/navigation/search" suffix="项目"
           allow-clear="true" show-count="true" max-length="20"
           count-max="12" count-mode="graphemes" bind="draft.name"/>
```

功能参数读取 XML 属性；仅 `size`、`variant` 和外观字段支持 CSS 与原位样式更新。
运行构建、注册描述符、作者属性发现和中立 UI 验证共用正式解析器；非法枚举、布尔值、
非有限数字、负数长度与溢出整数拒绝整个候选，不部分发布。长度上限不接受符号、小数、
指数、`px` 后缀或空值。删除可选属性恢复缺省，不新增作品格式或 React 状态模型。

`bind` 仍为单一 `Text` 绑定。事件描述符声明 `ValueChanged`、`Submitted` 和 `Cleared`；
同值回写不构成新的用户输入。视图更新或清除本身不直接调用作者 Command。

## Showcase 与验收

`ui_showcase` 的 `Data Entry` 页包含三档尺寸、四形态、error/warning、disabled/readonly、
前后文本与图标、清除、硬/软上限、emoji/CJK、密码显隐、多行和受控双向绑定。
ID 使用 `text-input-demo-*`；受控框旁的读数分别显示 Change、Enter、Clear 次数，
外部赋超限值不会伪造用户事件。切换装饰保留原编辑对象，顶栏切换真实主题与密度。

自动化、编译、Native/Web 实际交互和视觉验收分别记录。声明式测试或 wasm 检查
不能替代真实中文 IME、剪贴板、焦点、窄窗口裁切与 Light/Dark 视觉检查。
本控件不包括 Search、OTP 或独立 TextArea 家族。
