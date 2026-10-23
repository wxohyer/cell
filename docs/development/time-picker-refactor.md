# TimePicker 重构与验收

## 范围和证据来源

本轮按用户要求参考 [Ant Design TimePicker](https://ant.design/components/time-picker-cn/)
重构单值 TimePicker。基线为 `0c84ed21c2a7d497ce19e244f365b1e031213141`，
工作分支为 `codex/time-picker-refactor`，工作区为 `bb2b/Cell`。
实现与独立源码审查使用 Sol 6.1 High，官方参考实跑、测试与应用验收使用 Sol 6.1 Low。
生成物目录为 `/Volumes/App/codex/cell-time-picker-refactor-2026-10-24/`。

本文分别记录 Cell 源码事实、Cell 实跑观察、Ant 官方参考事实和本轮实施决策。
生成目录的 `source-audit.md`、`reference/reference.md` 保留各自的原始审计。
官方页面本次显示 6.6.7；官方默认面板、确认、取消、合法/非法输入、滚动、12h、
步长、清除、尺寸、变体及视口底部翻转均经正常浏览器操作。
页面悬停预览会改变显示文字，不能据此判定已提交值。

## 对照与实施决策

| 维度 | Ant Design 参考事实 | Cell 基线事实 | 本轮实施决策与验收 |
| --- | --- | --- | --- |
| 输入 | 官方输入可编辑；合法 Enter 确认，非法文本不覆盖旧值 | 源码手绘字段；旧 Native 中 Cmd+A、粘贴、Enter 不改变值 | 组合唯一真实 TextInput，复用光标、选区、剪贴板和 composition；验证真实输入与取消 |
| 状态 | 默认面板选列后确认；Escape/外部点击恢复原值 | 默认免确认；显式确认模式本已有取消草稿逻辑 | 默认确认；committed、draft 与输入错误分离，确认边界一次 typed Time 动作 |
| 免确认 | 显式 false 的选列、失焦和重开保留新值 | 单列点击即提交并关闭 | 合法选列提交但保持面板；有效文本失焦提交，Escape 取消未提交编辑 |
| 列与滚动 | 完整候选，每列独立滚动；默认滚动只浏览 | 当前值附近七行，无独立滚动；旧 Native 分钟点击后立即关闭 | 完整步长候选、独立滚动；change-on-scroll 明确 opt-in，并遵守确认模式 |
| 空值与清除 | 清空后仍聚焦原输入；拖出取消不打开面板，清除后面板关闭；未量测完整事件回调顺序 | 空值与午夜已有值类型区分，字段非真实输入 | 完整按下/释放一次清空；拖出取消保持面板前态；pointer/辅助技术复用同一 helper，独立计数 |
| 格式和值 | 格式影响显示和列，12h 示例有中文多时段 locale | 宽松解析接受部分非法串；显示格式回写可能丢失隐藏秒 | 严格有界格式解析；绑定 canonical HH:mm:ss 与显示分离；保留合法旧格式读入 |
| 此刻 | 官方提供 Now 操作 | Unix 秒对一天取余，实际是 UTC 日内时间 | 使用已有 chrono Local；Native/Web 分别与平台本地时间核对 |
| 禁用 | API 提供 disabledTime、隐藏禁用和输入只读 | 无完整候选依赖规则 | 有界禁用列表与 Rust 稀疏依赖规则；只读输入仍可面板/清除；禁用阻止用户修改 |
| 外观 | 24/32/40 高度，四变体，error/warning；列宽 56、行高 28 | 单一字段外观，旧列内容有限 | 复用 TextInput 主题和装饰布局，正式 clock IconRef，完整列、分割线和底栏 |
| 浮层 | 实测视口底部自动向上翻转 | 已有统一 OverlayManager，trigger 与 outside 路由存在组合风险 | 保留现有管理器；精确可见 trigger 区域豁免，裁剪与真实子输入焦点一起验证 |
| 作者与绑定 | React 表单机制不直接移植 | 正式注册、纯验证、Inspector 与绑定入口已有；descriptor 虚报 min/max | 共享核心 parser，移除虚报并拒绝 min/max；同值 echo 保留草稿，非法作者候选原子拒绝 |

官方实测默认面板 168×271，列内部高度 216；文档 token 的列高度为 224。
本轮采用约八行候选的密度，颜色继续使用 Cell 主题；不把不同容器的两个高度称为相同尺寸。
官方参考未穷举所有 disabledTime 依赖、辅助技术或四方位组合，这些属于 Cell 自身验收范围。

## 实现边界和兼容变化

当前公开 API、XML/CSS 和事件合同见 [TimePicker 使用合同](../../eui/docs/time-picker.md)。
默认 `need-confirm=true`；宿主需要即时更新时明确使用 false。
Text 绑定输出改为规范 `HH:mm:ss`，空值为空串，显示值仍由 `format` 决定。
依赖旧显示字符串的宿主应使用 `formatted_value()`；没有新增项目 codec、schema 或 UiValue 类型。
输入保留合法旧规范串、12h 串以及当前合法自定义格式读入，拒绝非法非空赋值，
同值受控回声不清除正在编辑的内容。隐藏单位保留原时间值，步长不量化宿主或键入值。

控件内部只有一个 TextInput 正文和编辑状态。指针、键盘、clipboard 和语义动作沿用统一 Input/Scene；
清除通过同一控件 helper。TextInput 的内部组合配置允许 TimePicker 在只读输入时清除，
普通 TextInput 的只读语义和装饰默认值不变。Scene 只对显式声明 trigger 的组合控件增加窄路由，
精确交集尊重祖先 hit clip，不把触发器和面板之间的空白当作可点击区域。

旧聚合 `update_interaction` 保留指针/面板兼容并标记 deprecated，不另建文本或焦点状态机。
移除旧手绘输入、局部七行选择和未消费 min/max 元数据。正式时钟资源进入已有图标包；
资源缺失使用 Renderer 原有通用 fallback，没有另绘一套专用时钟。

控件草稿不能成为项目作者权威。作者属性仍通过现有 Project Command/Session，
遵守 [Input、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)。
运行构建、UiTree 纯验证、作者 discovery 和 Inspector 复用核心解析，不创建平行保存路径。

本轮不扩展 RangePicker、毫秒、任意 React 节点插槽或完整 Dayjs locale。
12h 使用稳定 AM/PM 字符串与 0–23 时权威值；中文面板标签不等于完整“凌晨/中午”等 locale 解析。
success/validating 属于上层 Form 反馈，本轮仅 None/Error/Warning。
官方默认悬停会预览字段文字；Cell 本轮仅突出悬停候选，输入文字在实际选择或编辑时更新。
不实现 `previewValue` 的悬停文本预览，避免把这项有意保留的差异描述成完整交互等价。

## 验收轨道

| 轨道 | 范围 |
| --- | --- |
| 核心自动化 | 严格格式往返、隐藏秒、draft/commit/cancel、Clear 手势与语义动作、只读/禁用、完整候选与步长、滚动策略、本地 Now 注入、主题颜色 |
| 共享回归 | 完整 EUI，尤其 TextInput、overlay trigger、裁剪、固定浮层、Scene 辅助技术；图标 builtin 与生成器 |
| 调用方 | eui_components、cell_ui_eui、ui_editor、ui_editor_frontend、ui_showcase；正式绑定不写入子 Text 草稿 |
| 作者保存 | memory-first-authoring 独立 feature 门，真实 ApplySemanticAction → Session 接受 → SaveAll → storage 冷开；非法候选保留前态 |
| 构建 | Native Release 与 wasm 检查、Trunk Web Release；锁文件与依赖保持 |
| 实际运行 | 新包默认确认、取消、键入、错误、清除、12h、隐藏秒、只读、步长、禁用、滚动、此刻、边缘定位与计数 |
| 视觉 | 深浅主题、三尺寸/四变体、状态、clock 与清除布局、完整列和面板边缘；精确 app/tab 截图 |

默认包测试会跳过带 memory-first-authoring 的 Session 测试，必须显式执行该 feature，
并确认 `time_picker_project_command_save_and_cold_reopen_preserve_author_properties` 实际运行。
这证明正式 Session/storage 的保存冷开，不自动等同完整 Editor GUI 或独立进程磁盘冷开。
真实 OS IME、辅助技术桥与像素量测分别记录，不能用粘贴、构造事件或编译替代。

## 独立审查与验证记录

独立审查首轮发现关闭面板时 Escape 未取消脏输入、变长相邻数字格式无法可靠读回、
辅助技术 Clear 未通知父控件以及 muted-color 未进入实际装饰绘制。
集中修复加入回归，并核对只读输入仍可清除、旧 pointer 入口和普通 TextInput 默认行为。
原始失败编译日志保留在生成目录；测试未执行的构建失败不计通过。

完整调用方测试另发现正式注册表遗漏 TimePicker 的 Slot 声明，导致合法作者候选在解析前被拒绝。
修复将已有真实 Slot 实现接入登记，不放宽 UiTree 检查；回归同时验证 descriptor、
真实 tight/loose 测量及指定矩形 arrange。绘制颜色测试的首轮失败来自仅检查 vertices，
而文字由 UiMesh.glyphs 保存；修复分别强断言图形与字形颜色，未修改生产渲染或削弱断言。

真实手势验收进一步发现 r3 清除按下会打开面板，旧回归先拖出再点击，已打开的状态遮蔽了问题。
官方 6.6.7 Three Sizes 演示经正常拖动/点击确认：关闭时拖出取消保持原值与关闭，完整清除后
空值、关闭且保焦；已打开时清除也关闭。工具不能单独观察 Down 中间态，参考记录仅声称完整手势前后态。
r4 集中修复仅涉及核心指针事件与统一清除 helper：真实清除热区跳过 capture/bubble 的打开，
清除完成按前态关闭一次；没有增加第二清除控件或编辑缓冲。新增 fresh closed、open、AX、
空 Enter 和迟到 Host 更新回归，严格检查事件与状态。其余 r3 运行矩阵保留来源，r4 新包单独补验该差异。

## 自动化与构建结果

| 轨道 | 实际结果与版本 |
| --- | --- |
| 完整 EUI r4 | 37 suites，1129 通过、9 忽略、0 失败；包含六项新增清除回归与既有 TextInput/Overlay/Scene 集成门 |
| Showcase r4 | 63 通过、1 忽略、0 失败；main 与 doc-tests 通过 |
| cell_ui_eui r4 | 4 通过、0 失败；含正式 Slot、旧格式及严格属性正反例 |
| 三包合门 r4 | 42 suites，1196 通过、10 忽略、0 失败 |
| 其他调用方 r3 | eui_components 337、ui_editor 128 通过；r4 仅 TimePicker 清除事件路径变化，未改这些作者/组合实现 |
| 作者 Session feature 门 r3 | 3 通过；实际执行正式 Command 接受、SaveAll 与 storage 冷开测试 |
| 图标 | builtin + test-fixtures 44 通过；此后资源与生成代码字节不变，生成器 check 通过 |
| frontend 作者图标补齐 r3d | 185 通过、3 既存失败、1 忽略；TimePicker 作者 CLOCK 测试通过；隔离基线对照见下文 |
| wasm r4 | eui/eui_components/cell_ui_eui/ui_editor/ui_editor_frontend/ui_showcase 六包 Release check 通过 |
| 静态 | fmt、884 份 Markdown、依赖边界、图标生成器与 diff 检查通过；Cargo.lock、工具链和第三方版本未修改 |

## 最终运行与视觉

r4 Native Release 与 Trunk Web Release 均构建成功，最终新包分别为
`verification/TimePicker Final R4.app` 与 `verification/web-r4`。
Native bundle 为 `dev.cell.timepicker.finalr4.20261024`，签名后二进制 SHA-256 为
`44ee1cf873469d69faee3151a2ef91013524ded314b30d47a4553c2389bb1a80`。
构建与运行前后 38 个冻结文件全部匹配；前后清单及包内文件散列由最终回执绑定。

Native 与 Web 均实际完成 r4 差异验收：关闭状态清除拖出不改变值、不打开面板；
关闭状态完整 pointer 清除只发一次 Change/Clear；打开后清除只发一次 Closed；
全选删除后 Enter 清空并只关闭一次；只读与免确认字段均可清除并关闭，输入焦点保持。
普通输入 `14:23:45` 后 Enter 正常确认，编辑 `15:24:46` 后外部点击取消、恢复原值。
Native 另用 AX 索引定位清除按钮，单独记录，未替代屏幕坐标 pointer 验收。

r3 未改变的广矩阵另行保留版本：两平台实际检查默认草稿/确定、非法输入、取消、隐藏秒 56、
默认滚轮独立浏览与显式滚轮提交、步长不量化键入、禁用与隐藏禁用、只读输入、本地此刻、
12h AM/PM 列、三尺寸、四形态、错误/警告、装饰与深浅主题。
时钟实际可见圆圈和指针，未把通用矩形 fallback 写成资源成功。
四方位面板跨卡片边界完整显示；Web 1180×820 视口实测底缘向上翻转，随后恢复正常视口。
12h 独立展示框没有 canonical mirror，实跑只声称显示与 AM/PM 切换；00/12 数值映射由自动化证明。
r3 的清除面板缺陷不沿用为通过，以 r4 新包结果取代。

所有 GUI 操作与精确 app/tab 截图使用 CUA。r4 首轮定位曾两次读取超时，
该批排除；只读线程采样显示主线程等待 AppKit/CFRunLoop，未见 Cell 锁或 GPU 阻塞证据。
重新读取后同一进程恢复，从零计数起点完成验收，没有据此修改源码或强杀进程。
最初 r3 未受控状态变化和 Web 旧坐标批次同样单独排除，未猜测操作者。

最终 Native PID 4817 经 Cmd+Q 退出，精确包路径检查无进程；Web 自有标签关闭，
8775 本地服务器正常退出。临时视口已恢复，没有关闭其他用户资源。

## 保留边界与交付

真实系统中文 IME、系统辅助功能桥/VoiceOver 未操作；Web AX 仅暴露 canvas image。
不能用粘贴、canonical composition 测试或 AX 索引定位替代上述系统流程。
精确 hover 像素未量测；Cell 继续使用自身主题，没有承诺所有 Ant token 像素等同。
完整 Cell Editor GUI 作者编辑与独立磁盘进程冷开未在本组件阶段重跑，
作者证据限定为正式 Command/Session/storage 测试。

截图保存在工具记录中，工具未返回本地 PNG 路径，未伪造文件或用剪贴板转存图片。
主要生成物、日志、包和专用构建缓存位于约定任务目录；早期 Cargo 继承系统 TMPDIR，
其临时文件未逐项追踪，回执如实记录；r4 命令已显式使用任务临时目录。

完整测试、构建、运行、清理与源码/生成物散列入口见
[本轮验收回执](evidence/time-picker-refactor-2026-10-24.json)。
本轮按独立 `codex/time-picker-refactor` 提交交付。

## frontend 基线问题对照

完整调用方门揭示三个既存失败：ColorPicker 作者图标退化为通用 node、Inspector 内联调色板
宽度小于测试要求的 280，以及 Runtime 1MiB 值预算与字体 64KiB 呈现预算冲突时未向输入调用方返回错误。
三者的生产路径与失败断言均未在本轮修改。
隔离的基线源码由精确 `0c84ed21` Git archive 产生，957 份 LFS 资源按基线 OID 校验后实体化，
LFS 使用 `copyfile` 而非保留旧时间戳的复制；源码树、资源与 archive 的散列见生成目录
`verification/baseline-source-receipt.json`。

首轮基线执行同一命令得到 183 通过、3 失败、1 忽略；但该轮误用候选的 Cargo target，
随后候选补测读到了不含 CLOCK 的旧图标 metadata，出现源码已存在常量却编译报缺失的缓存事故。
这不是修复常量路径的理由。原始失败、metadata 散列及源码散列均保留。
该轮不能作为最终隔离对照证据；最终基线改用全新 `verification/baseline-target`，
候选清理 67 个 workspace 包的 Release 生成物后在当前 checkout 重建，第三方缓存保留。
两个源码树后续使用各自目标目录，最终结果单独追加。
原始 `baseline-frontend-lib.log` 与 `final-r3b-callers.log` 均保留，不将整个 frontend 包写成通过。
三个既存问题不降低断言或用 ignore 隐藏。

最终隔离基线实际执行结果为 **183 通过、3 失败、1 忽略**，全新 target 启动前不存在；
执行前后全部 12,101 个非 LFS 文件及 957 份 LFS 资源字节一致。
候选清理重建后为 **185 通过、同名 3 失败、1 忽略**，新增 TimePicker 图标回归实际通过，
CLOCK metadata 亦核对存在；frontend wasm 单独复验通过。
最终采信 `clean-baseline-frontend-lib.log`、`clean-baseline-frontend-receipt.json` 和
`final-r3d-frontend-lib.log`，缓存事故前后的失败证据保留追溯。

审计同时发现本次新增作者 TimePicker 缺少图标映射，已在 `author_view.rs` 窄补为正式 CLOCK，
增加独立回归检查正式 author tags 与精确图标，避免被原 ColorPicker 首个失败遮蔽。
该 frontend 文件不在 ui_showcase 依赖树中；控件核心、Native/Web Showcase 字节与已通过门禁不受此补齐影响。
