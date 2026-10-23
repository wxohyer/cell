# 密码输入与可编辑外观参数

## 责任与查询

EUI 的参数是作者文档的渲染投影。作者修改仍由领域 Adapter 和 Project Command
校验、发布与维护历史；运行时密码输入不是需要自动写回作品的作者属性。

`WidgetFactoryRegistry::supported_style_fields(tag)` 无需构造控件，返回该控件实际支持
原位更新的样式字段。内置实现与 `BuildOutput::update_style_field` 使用同一清单；自定义
控件返回其注册的描述符声明。`Label`、`Button`、`TextInput` 和 `Frame` 的描述符也使用
实际清单；其他旧描述符的通用样式列表不应作为可编辑字段的唯一依据。

颜色、token 与 CSS 继承复用现有声明式解析、准备和应用协议。编辑器移除作品中的显式
覆盖时，应重新解析文档及样式表；不能把 CSS 来源替换成控件默认值。EUI 的原位
`StyleSource::Inherited` 只撤销该投影的显式覆盖，保留控件身份与输入缓冲。

## 功能参数

| 控件 | 参数 | 值 |
| --- | --- | --- |
| TextInput | `text`、`placeholder`、`error` | 文本 |
| TextInput | `disabled`、`password`、`submit-on-blur` | `true` / `false` |
| TextInput / InputNumber | `read-only` | `true` / `false` |
| Button | `type` | `primary` / `secondary` / `text`；默认 `secondary` |
| Button | `enabled` | `true` / `false` |

TextInput 的尺寸、四形态、装饰、清除、计数、长度和密码显隐完整合同见
[TextInput](text-input.md)。其中 `size` / `variant` 支持 CSS 与原位样式更新，其他新增功能
参数从 XML 属性读取。不能宣称任意 CSS 声明或绑定会同步改变功能状态。
文本绑定保留现有单一业务路径。公开 Rust API 包括 `TextInput::is_password` 和
`TextInput::set_password`；只读与禁用沿用现有 setter。

## 外观参数

三种控件均支持真实 `font-weight`：`regular` / `normal` / `400`，或 `semibold` / `600`。
布局、编辑几何与绘制均传递完整 `FontRequest`，使用已注册 Inter 的实际字重 face，
不会重复绘制文字模拟加粗。中文 fallback 是否具备同一字重由已注册字体决定；完整字体
管理、多权重 CJK、shaping 和 Bidi 后置。

Label 增加 `text-align: left | center | right`，以实际字体宽度在内边距后的槽位内对齐。
Button 的 `type` 从当前主题重新计算正常、悬停、按下、焦点及禁用状态的基线，再应用显式
颜色覆盖；切换类型、移除覆盖和主题切换保持同一个控件身份。

TextInput 增加可配置状态样式：`background-disabled`、`background-read-only`、
`background-hover`、`background-focus`、`border-disabled`、`text-disabled` 和
`text-read-only`。原有字号、颜色、背景、边框、圆角、内边距及光标样式继续生效。

共享数字解析拒绝所有非有限数值；字号必须大于零，`border-width`、`corner-radius`
和 `padding` 不允许负数。布局位置和外边距保留合法负值。构造与原位样式更新共用此校验，
错误不会部分更新样式。

## 密码模式

真实编辑缓冲保留 UTF-8 字节索引，遮罩状态下每个扩展 grapheme 显示一个 `•`。
开启密码显隐并显示明文时，只改变视觉投影，密码身份与所有 sensitive 保护保持。指针命中、选择、
光标、IME 组合文字、横向滚动、布局与 glyph 准备均使用遮罩字符串及索引映射，不以真实
密码的字符宽度计算显示几何。粘贴和正常 Unicode 编辑仍可用，复制和剪切不导出密码。

`WidgetSemantics.sensitive` 为真，`value` 与 `text_selection` 均省略；平台辅助桥应保留
保护标记并且不生成真实正文 TextRun。`TextInput` 的 Debug 隐去正文和 IME 组合文字。

可信业务和绑定仍收到真实的 `UiActionValue::Text`；这些 Action 的 `sensitive` 为真，
默认 Debug 隐去 value。AI 观察、诊断和协议序列化应明确检查此标记，不能直接导出
`action.value` 或通过 `TextInput::text()` 绕过保护。该机制限制观察与日志泄漏，不承诺对
进程内存中的字符串进行密码学擦除。系统密码管理器、自动填充和移动软键盘接入后置。

## 验证范围

新增回归覆盖 Unicode grapheme 删除与索引映射、IME 与敏感 Action、复制剪切保护、
遮罩几何、语义与 Debug、当前只读参数、类型及字重枚举、真实对齐、主题切换、覆盖
移除以及数值校验。实际 Native IME、辅助桥和 Web 输入仍须在各平台运行验收。

## 宿主静默赋值与编辑退休

`TextInput::set_text_silent` 供运行投影同步：替换文本、清除预编辑、选区、指针选择与
编辑几何，并推进 edit revision，使旧剪贴板写回失效；同值赋值也退休旧编辑租约。
该 setter 不产生 `ValueChanged` 或 `Submitted`，焦点和声明的 `submit-on-blur` 保留。
`has_pending_composition` 只返回是否有未确认 IME，不导出正文，可用于前端开始运行前的 Draft 检查。

宿主在程序化 Focus、隐藏、关闭或重建之前调用
`UiScene::retire_widget_edit_session(widget, true)`；此时原路径必须仍存在。它退休编辑状态和
原焦点 generation，抑制紧接着的一次失焦提交。`request_focus_silent(target)` 先验证目标
可见、可聚焦、身份唯一且符合 modal scope，只有实际转移才退休旧字段；无效和同目标请求
不会抑制下一次用户提交。同目标请求也可取消尚未生效的排队转移并解除一次性抑制。
普通 `request_focus` 不改变既有用户 Blur 行为。
后续真实文字、选区或指针交互重新启用正常提交。旧平台输入帧还需由宿主按实例生命周期
丢弃；当前归一化 Text 没有 IME 来源租约，不能将所有新 Text 当作迟到 Commit 丢弃。

`Slider::normalize_value(f32)`、`InputNumber::normalize_value(f64)` 和
`ProgressBar::normalize_value(f32)` 与各自 setter 使用同一约束算法，且不修改 Widget。
运行投影可以先保存归一化结果再更新控件；数值有限性仍由调用协议校验，不能依赖 clamp
接受无穷或 NaN。InputNumber 只应用 bounds，不将显示 step 当作赋值时的量化步长。

数值控件的文本区只处理光标、鼠标选区与文本替换；按住右侧上下按钮可纵向调数，每 8 个逻辑
像素改变一个完整 `step`，向上增加、向下减少。按钮单击也按一个 `step` 调整，悬停才淡显按钮，
并对当前半区播放放大微动画。`spinner-width="0"` 隐藏按钮时不再提供指针调数。
旧 `drag-snap-to-step` 属性及 `InputNumber::set_drag_snap_to_step` 保留兼容；`false` 不再启用
连续拖动。仅量化按钮拖动的增量，不舍入已有起点、文本确认、绑定赋值或 `normalize_value`。
整数领域仍须拒绝小数文本。文本在 Enter／普通失焦时确认，按钮在松手时确认；Escape／指针取消
撤销当前编辑段，不增加作品历史。
