# TextInput 对齐重构与验收

## 范围与证据

用户要求参考 [Ant Design Input](https://ant.design/components/input-cn/) 对齐 TextInput 的功能、交互和外观。
本轮基线为 `03494e23`，工作区为 `bb2b/Cell`，分支为 `codex/text-input-refactor`。
实现与独立审查使用 Sol 6.1 High，独立测试与运行研究使用 Sol 6.1 Low。
生成物统一位于 `/Volumes/App/codex/cell-text-input-refactor-2026-10-23/`。

本文区分 Cell 源码事实、Cell 实跑观察、Ant 官方参考事实和实现决策。
源码审计及官方 demo 实测分别记录在生成目录的 `source-audit.md` 和 `reference/reference.md`。
Ant 官方页本次显示 6.6.7；底层公开 master 源码仅作为实现线索，不等同本站精确构建。
旧字体收尾的测试与截图不替代本轮重构验收。

## 对照与实施决策

| 维度 | Ant 参考事实 | Cell 基线源码事实 | 本轮决策与所需证据 |
| --- | --- | --- | --- |
| 尺寸 | demo 实测 24/32/40px，圆角 4/6/8px | 只有 TextInputStyle 几何参数及主题 control height | 增加 small/medium/large；保留作者显式几何，测试真实布局和主题切换 |
| 外观 | outlined/filled/borderless/underlined；聚焦反馈按变体不同 | 统一 Field 背景、边框、键盘 focus 外环 | 统一变体样式解算，颜色映射 Cell 主题令牌；分别检查鼠标/键盘聚焦、深浅主题 |
| 校验 | error/warning 与聚焦状态组合 | error 文案、边框和下方说明布局 | 增加独立 status，保留旧 error 文案；紧凑 Inspector 中仍可编辑 |
| 装饰 | prefix/suffix、清除与计数 | 没有统一装饰区 | 文本/图标前后缀、clear、count 共用内容矩形；输入身份、焦点、选区与 composition 不因装饰重建 |
| 清除 | 实测清空后原输入保焦；API 有 onClear | UiActionKind::Cleared 已有，TextInput 尚未使用 | 完整按压释放一次 ValueChanged/Cleared；取消、移出、禁用、只读与空值严格处理 |
| 计数 | 默认 UTF-16，maxLength 限制输入；count.max 可仅告警 | 无长度策略 | 区分硬上限和软告警；默认 UTF-16，提供字素计数；不能把 UTF-8 字节数当字符数 |
| 密码 | demo 显隐保焦，操作有键盘入口 | 已有遮罩几何、敏感 Action、观察与剪贴板保护 | 增加显隐操作且保持保护标记；验证键盘可达、选区、禁用与 AX，不另建文字缓冲 |
| IME/选择 | 官方底层源码有 composition/Enter 保护 | 已有字素导航、预编辑、带字体 stamp 的几何缓存 | 修复只读预编辑、CRLF 与选区替换预览问题，所有输入路径使用一致候选计算 |
| 值所有权 | 受控值应保持宿主给定内容 | text binding 同值跳过；不同值调用 set_text | 宿主超限值仍完整显示；同值回声不重置编辑，不同值退休旧预编辑/剪贴板资格 |
| 作者接入 | React 表单机制不直接移植 | descriptor、builder、ui_eui 与属性发现共同形成正式入口 | 功能参数与样式纯验证共用解析，错误原子拒绝；不新建作品格式或写入路径 |

Ant demo 实测还确认：默认 `A🔥中` 计为 4，字素策略计为 3。
EUI 的编辑、硬限制与光标仍保证完整字素，不切断组合附加符或 ZWJ emoji。
计数须检查最终拼接候选，不能假定各段字素数量可直接相加。

## 实现边界

核心保持同一个 TextInput 正文、Widget 身份、输入路由和字体服务。
装饰布局必须同时供 measure、paint、pointer hit、scroll、IME caret 和缓存资格使用。
清除、密码显隐与辅助技术操作汇入相同控件 helper；不绕过 Scene 的身份、焦点与访问检查。
声明式尺寸、变体、主题及显式样式先形成最终结果，再一次应用，避免临时 setter 锁存 Layout 失效。

已存在的 `multiline=true` 被设置界面与公式编辑使用，本轮保留其兼容行为。
Search、OTP、独立 TextArea 自动高度和组合布局不扩充到本次基础控件。
控件局部 Undo/Redo 涉及与应用作品历史的消费优先级，本轮保持现行路由，不另建作品 Undo。
高级自定义计数回调、任意 ReactNode 装饰、系统密码管理器及完整 Bidi 属于后续能力。

Editor 使用 TextInput 产生的值变化与提交意图时，继续遵守
[Input、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)。
不把控件内部输入缓冲变成作者正文或直接发布作品的入口。

## 验收矩阵

| 证据轨道 | 必须检查 |
| --- | --- |
| 源码与自动化 | 尺寸/变体/status；按压取消与事件次数；密码敏感性；UTF-16/字素与候选拼接；IME/preedit；readonly/disabled；clipboard revision；显式样式和主题失效；声明式与作者纯校验 |
| 调用方 | AutoComplete、CommandInput、Inspector/ColorField 包装、Console 字面量样式、Settings 与公式 multiline；保留原公共入口 |
| Native 实跑 | 新构建 Showcase 中真实输入、选区、清除保焦、密码键盘显隐、软硬上限、动态装饰、深浅主题及正常退出 |
| Web 实跑 | 同一交互矩阵，单列浏览器输入/剪贴板/IME 能力与控制台错误；编译不代替浏览器验收 |
| 视觉 | 三尺寸的高度/圆角/内边距、文字与图标中心、前后缀与计数不遮字、边框/下划线/光晕、错误与禁用状态、窄宽度裁剪 |
| 构建与文档 | locked 依赖、受影响 Rust 测试、wasm 调用方、fmt、check_docs、diff 与必要的依赖边界检查 |

真实中文 IME、系统辅助桥或精确截图无法获取时，单独记录未验范围，不用构造事件或源码推断冒充实跑。

## 实施结果

2026-10-24 完成核心、声明式/作者验证、正式 Showcase、独立审查及下述验证。
[TextInput 使用合同](../../eui/docs/text-input.md)提供 API、XML/CSS 与密码/赋值兼容说明。
源码保留唯一编辑状态、统一 Input、真实 retained 显隐 Button 和同一字体几何服务。
普通输入不创建隐藏的完整 Button；显隐首次需要时创建，关闭后保留身份与取消路径；Clone 不共享显示状态。

独立审查发现并修正：旧 Clear 按压不得作用到宿主新值或穿越只读转场；
硬上限与重复删除按最终拼接字素边界处理；装饰测量/绘制使用相同字重；
密码 composition 使用真实遮罩几何和来源资格。冗余展示缓存已删除。
Showcase 动态装饰按钮使用正式 Preserve 策略，删除事后重聚焦；canonical Down/Up 回归证明
preedit、选区、clipboard revision、焦点 generation 保持，后续正常 commit 仅产生一次 Change。
没有修改全局 Input/Scene/Focus 协议或引入作品写入旁路。

TextInput 的 `size` 仅以控件枚举进入作者入口，其他标签及 width/height 布局旁路仍拒绝。
纯作者验证与运行构建共用解析；同值绑定不重置编辑，宿主超限正文不截断。
调用方构建暴露原基线 `ui_editor` 测试缺少 `WidgetFactoryRegistry` import，修复仅一行测试导入，
生产父模块和既有断言均保持；失败日志与基线原文单独保留。

## 最终验证

| 轨道 | 实际结果 |
| --- | --- |
| 完整 EUI（最终核心 r6） | 37 suites，1090 通过、9 忽略、0 失败 |
| 受影响调用方（同一核心） | cell_ui_eui 2、eui_components 318、ui_editor 93 通过 |
| 最终 Showcase（演示保焦修复 r7） | 60 通过、1 忽略、0 失败 |
| wasm | eui/eui_components/cell_ui_eui/ui_editor/ui_showcase 五包 locked release 检查通过 |
| 最终构建 | r7 Native Release 与 Trunk Web Release 均成功；源码/实际二进制绑定分列 |
| 独立源码审查 | 最终 29 文件散列一致；已审范围无未处理 P0/P1/P2 |
| 静态 | fmt、882 份 Markdown、依赖边界和 diff 检查通过；没有升级依赖 |

r7 仅修改三个 Showcase 文件，核心及其他调用方源码完全不变；不将沿用的 r6 测试描述成 r7 重跑。

Native 最终新包实际完成中文输入与镜像同步、Enter/Clear 独立计数、动态装饰保选区后直接替换、
clear 单次激活及拖出取消、password Tab/Space/Enter/Shift+Tab、readonly 拒绝写入、硬上限截取，
以及三尺寸/四变体/错误警告/禁用的深浅主题观察。Underlined 聚焦仅底线变化。
新 bundle `dev.cell.textinput.finalr7.20261024`，PID62360 正常退出。

Web 最终新包实际完成动态装饰保选择、mirror、Enter/Clear 计数、显隐与主题；
未变化的核心完整 Web 矩阵另有 r6 实跑，包含 readonly、软硬上限、clear 拖出、密码键盘链。
额外使用公开 viewport 能力在 1180×820 核验 62 字符长文本、Home/End、水平滚动、前后缀/图标/clear
裁切，以及宿主 23/12 超限值的计数槽分离。恢复为 1710×952 后正常关闭标签和服务器。
此处是桌面最小宽度与正式内容滚动，不宣称手机响应式或任意更窄单控件验收。

## 保留限制与证据

真实系统中文 IME 未操作；中文粘贴不是 IME 验收，canonical composition 回归单列。
🔥 字形在原基线和候选均未显示；AX 值、UTF-16/字素计数和编辑逻辑正确，不扩称彩色 Emoji 绘制支持。
精确 hover 像素未量测。深浅主题、常规聚焦和变体是实际视觉观察，不是所有 token 的像素等同证明。
颜色保持 Cell 主题令牌；密码显隐显式启用，不自动改变既有 password 字段的焦点顺序。

r6 Native 曾出现来源未确认的 UI 变化及 CUA user changed 保护拒绝，未归因为产品或其他对话，
未把该批动作计入通过；精确重读后正常关闭，最终 r7 新包稳定完成验收。
精确 app/tab 截图保留在工具记录；工具未返回 PNG 路径，没有以整窗截图或剪贴板转存伪造证据。
所有自有验收应用、浏览器标签及服务器均已关闭。

源码、原始日志、构建与运行来源的散列入口见[本轮回执](evidence/text-input-refactor-2026-10-24.json)。
本轮变更位于独立 `codex/text-input-refactor`，没有推送或合并到 main。
