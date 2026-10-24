# SegmentedControl 参考重构与验收

后续状态：用户手动解锁后，最终 R8 的 Native 交互／视觉／正常退出已补齐，见
[Native 补充验收](segmented-control-native-r8-acceptance.md)。以下保留实现提交当时的阶段与限制。

用户要求参考 [Ant Design Segmented](https://ant.design/components/segmented-cn/) 重构。
起点 `0cbe265e79ea09d773e1df6e26c6d795c7cf9da4`，工作区 bb2b/Cell，
分支 `codex/segmented-control-refactor`，开始时干净。Rust 1.99.0 与 Cargo.lock 保持。

本轮合同与差异矩阵见 [基础控件文档](../../eui/docs/segmented-control.md)。
基础实现、自动门、Chrome Web 广矩阵与最终顶栏差量验收已完成；
Native 实际交互／视觉仍待用户手动解锁。本轮没有改动 main 或推送远端。

## 范围依据

基线已有 Number 下标绑定、StableId 选择动作、共享动画、顶栏主题与 InspectorHeader 调用方。
缺口是布局忽略 max、没有 routed keyboard、Move 可改 pressed 项、禁用隐藏选择及没有单项语义。
当前 registry 是 LegacyIntrinsic + KeyedMultiple/Data，UiTree 作者、Player 和 Blueprint
并未支持它；这次补 Slot 仅为控件布局，并不打开数据项作者协议。

本轮实现三尺寸、横纵、block、round、文字图标、稳定 ID、四键循环、统一按压与语义选择、
受约束省略和现有声明式入口；保留 Number 值、StableId 载荷、Host 静默更新、旧 Inspector
聚合输入与自定义样式。用户未要求新的作者数据格式，故明确维持正式 Data topology 拒绝边界。

官方 6.6.7 的受控／动态追加、禁用、键盘与拖动已实际验证；官方未提供删除选中项的 live 入口。
EUI 沿用原删除后邻近下标策略，未将上游 master 源码说明冒称站点已实测。

## 已确认的调用方修正

- 顶栏声明宽 88px，旧布局实际会溢出；新增明确的紧凑分段留白和 block 等分，自动断言
  Dark/Light 完整、两项等宽并实际填满内部轨道。
- Inspector 自定义 42×26、宿主最大高 28px 保留，项留白明确收紧以保中文完整。
- 键盘选择需保留 Bubble 供旧 Inspector 同步；普通虚拟语义选择通过已有 descendant hook
  精确同步过滤器 owner 和真实行，而非新增通用事件或另一份过滤权威。
- 同项稳定 Move 不再强制 Paint；狭窄槽分配夹紧浮点累计光标，避免末项反向 Rect。

## 证据与门禁

所有可控运行生成物位于 `/Volumes/App/codex/cell-segmented-refactor-2026-10-24/`。
reference 保存官方报告／原始矩阵／真实 JPEG，audit 保存源码管线与独立核心审查，
core/integration/showcase 保存实现摘要与冻结，verification 保存原命令、日志、发布包和运行。

环境预检 exit 0，957 个 LFS 实体大小与 SHA 全通过，Native/wasm 目标齐全。
Cargo 使用 --locked --offline --release、JOBS 2 与本任务 TMPDIR；仅复用同一 bb2b 的专用 target。

自动门覆盖核心输入／取消／动态身份、布局／省略／字体、动画／mesh、XML/CSS／数字绑定、
主题／显式样式、实际 Inspector owner/body 同步、正式 UiTree 继续拒绝，以及真实 Showcase
顶栏和受控／动态场景。编译后按受影响调用方运行完整包与 wasm；Native/Web 运行、视觉另记。
旧 Switch 的锁屏记录仅是历史环境事实，不充作本轮 Native 结果；实际入口若受限会保留原始错误。

## 已执行自动门与原始失败

首轮 R1 `eui --lib` 实际为 974 通过、0 失败、7 忽略，20 个代码冻结路径前后匹配。
随后增加一项真实字体测试，覆盖三尺寸、横纵方向与 DPR 1/2 的每行 raster ink 垂直居中。
R2 完整门在编译新增外部测试时发现其使用了 pub(crate) 主题方法，0 项测试执行。
测试改用现有公开 prepare_theme_update / apply_theme_update，原顺序与断言保留，未扩生产权限。

R3 完整六包实际结果：

| 包 | 通过 | 失败 | 忽略 |
| --- | ---: | ---: | ---: |
| eui，含集成 | 1194 | 0 | 9 |
| eui_components | 337 | 0 | 0 |
| cell_ui_eui | 6 | 0 | 0 |
| ui_editor_frontend | 187 | 3 既存失败 | 1 |
| ui_showcase | 68 | 3 新增命中保护失败 | 1 |
| widgets | 8 | 0 | 0 |

Segmented 核心 21 项、6 项新增声明式集成和 UiTree Data 拒绝边界均实际通过。
frontend 保留与 main 基线同名的 ColorPicker 图标、全局 palette 宽度与 Runtime capacity 三失败，
未改这些断言，来源见 [Switch 验收回执](evidence/switch-refactor-2026-10-24.json)。

Showcase 三项失败保留真实 hit guard。R4 仅加诊断、保全部原断言，重现 2 通过／3 失败；
数据确认目标已正确滚入视口，而实际接收者是更下方离屏的 ContextMenu。
NavigationNative 原示例构建时主动 set_visible(true)，作为真实 BlockAll Popup 会优先接收
所有外部点击；这不是分段坐标转换问题，也不能将共享 Popup 改成透传来规避。

R5 只修 Showcase 示例：菜单默认关闭，正常 Button Activated 经原 Host action 流打开；
保留原两卡／三菜单项，选择经 Host 接收真实 SelectionChanged 后关闭，外部与 Escape
沿共享 Popup 关闭；动作依原顺序处理，并回归可重开。
小型 app-only Preview 用 Scene source-space viewport 安排 Popup，菜单不占页面 flow，
不改变共享 Overlay 或分段内核。原五项测试从备份完整恢复，另加真实触发／BlockAll／关闭回归。
只重跑受影响 Showcase，再构建两平台；其余 R3 未变源码闭包门禁保留，原错误日志不覆盖。

R5 的分段五项均通过，新增菜单生命周期回归捕获 Host 未处理选择关闭；R6 补齐该 Host
动作处理，不改变原断言或共享菜单行为。当前冻结为 `core/source-freeze-r6.json` 的 24 路径，
R3→R6 只有 Showcase 相关变更。

R6 Showcase 完整包已实际为 **72 通过、0 失败、1 忽略**；新增菜单触发、BlockAll、
选择关闭、外部关闭、Escape 和重开均通过，原五项分段测试的 hit guard 全部保留并通过。
因此最终有效自动结果为 EUI 1194、components 337、shared UI 6、Widgets 8、Showcase 72
通过，frontend 187 通过及三项既存同名失败。六包命令的 R3 原始 exit 101 不改写。

六包 wasm release check 已退出 0，包含 widgets 的实际目标，没有跳过；24 个冻结路径与锁
在命令前后均匹配。Native 与 Trunk Release 构建均已退出 0，发布 Web 三文件摘要已保存。
本轮独立包为 `verification/Segmented QA R6.app`，bundle ID
`dev.cell.segmented.qa.20261024`，ad-hoc 签名与 strict verify 均通过；签名后可执行文件 SHA 为
`3cef966a8fc43f9e7d876d89e8391a84c9f813ca04defa22b0c877822298c62b`。

## 实际运行状态

本轮通过 CUA 按准确 R6 包路径正常尝试 Native 一次，工具明确返回 Mac 已锁屏、无法自动解锁，
要求用户手动解锁。没有取得应用状态或截图，没有本轮包进程，未计启动／交互／视觉／正常退出
通过，也没有重试或绕过。原始证据为 verification/native-attempt-r6.json。

已向用户请求手动解锁；尚未收到解锁确认，因此不重试。发布构建与签名不能代替 Native
交互，也不能以本轮 Web 烟测补写旧 Switch 的 Native 验收。

R6 Chrome 广矩阵已实际完成：`?backend=webgpu`，1710×952 CSS px、DPR 2，canvas
backing 3420×1904。使用正常 click／drag／Tab.pressKey；仅只读 DOM 环境尺寸，不读
私有 Widget 状态或注入事件。Canvas 没有逐项 DOM 辅助功能节点，不据此声称系统读屏通过。

- Navigation 首次正常分段点击直接成功，无须先关闭离屏菜单。
- 受控两组共享数字值；禁用项与同值点击不增计数，跨项及拖出取消；Space 释放、四方向
  循环跳禁用均实际验证，Enter/Home/End 不改值，Tab 进入下一镜像组后可继续同步选择。
- Host 设值／重置与禁用／恢复保持静默；普通用户选择才增加 Change。动态追加保持幸存
  选择，宿主选择末项及逐次删除至空均不伪造用户 Change；恢复后用户选择计数为 1。
- 三尺寸、320／180px block、纵向、round、正式图标加文字／纯图标、整组／单项／全部
  禁用和空列表已实际操作；Light／Dark 切换保留受控值与计数，长文省略在单元内。
- 菜单真实触发后禁用项保持打开；Escape、正常条目选择和外部点击关闭，再打开正常。
  外部点击仅消除 BlockAll Popup，第二次正常点击才选择底层项，未发生点击透传。
- 邻近 Switch 短回归为 true/0→指针 false/1→Space true/2；TextInput 普通五键、镜像、
  Enter 与 Clear 均正常。此为本轮邻近烟测，未扩称这两个控件的完整新验收。

R6 自有 Chrome tab 已经正常 close 并在 inventory 中消失；18790 自有服务 Ctrl+C exit 0。
原始 JPEG、输入观察和资源关闭保留在 verification；没有修改系统设置或使用常驻保活。
实际视觉另发现顶栏 Dark/Light 自然项挤在左侧、88px 轨道右端留白；安排 R7 仅将该固定宽度
调用方改为 block 等分并强化原主题往返断言，不改已经验收的分段内核或业务模型。

R7 冻结为 `core/source-freeze-r7.json` 的 24 路径；相对 R6 仅 CSS 和原有 Showcase 测试
两文件变化，其余 22 路径逐字节相同。原五项测试与菜单生命周期强断言完整保留。
Showcase 全包再次实际为 **72 通过、0 失败、1 忽略**，cargo fmt --all -- --check 退出 0；
构建、Web 顶栏差量与最终产物另记，不重复已经由未变源码闭包覆盖的六包广门。

R7 Native Release 构建及新 `verification/Segmented QA R7.app` 的 ad-hoc 签名／strict verify
均退出 0，原 R6 包与锁屏证据完整保留。新包仍为 `dev.cell.segmented.qa.20261024`，签名后
可执行文件 SHA `80e4df6f1d08955b1d81417ace9acd7c0e5155507e86a2972045825f07e009c7`。
R7 没有取得用户手动解锁确认，故未再尝试 Native 入口。

R7 Trunk Release 构建也退出 0，但 Chrome 真正首屏暴露新布局 blocker：HBox 给 block
分段较大的可用宽度，CSS `width: 88` 对此 Widget 是最小尺寸而不是精确外部 Slot，导致
Dark 选中面扩张并将 Light／密度／比例／目标控件推出视口。未进行任何交互，不计 R7
视觉通过；`verification/web-runtime-r7-blocker.json` 保留首图、24 源／发布三文件零漂移及
正常关闭 tab／18791 服务的证据。自动等分断言没有检查整个控件外框，是本轮覆盖缺口。

R8 使用已有 SizeBox `width="88" height="32" padding="0"` 包住顶栏分段，使 block 获得
明确 88×32 槽；补原有测试的整体 bounds 断言，保留等分、完整标签、身份与状态全部强断言。
不改共享 block 填满可用宽度合同。

R8 冻结 `core/source-freeze-r8.json` 共 24 路径，相对 R7 仅 XML 与原测试两文件变化；
相对 R6 仅顶栏 CSS／XML 和该测试三文件变化。Showcase 全包 **72 通过、0 失败、1 忽略**，
新增整体外框 88×32、密度下拉不重叠断言通过；cargo fmt --all -- --check 退出 0。
测试前后冻结与 Cargo.lock 都零差异。R3→R8 的非 Showcase 路径全部相同，故其余包的
完整测试结果及 R6 六包 wasm 门不重复扩大。

R8 Native Release 构建、新 `verification/Segmented QA R8.app` 签名及 strict verify 均退出 0，
最终签名后可执行文件 SHA 为
`d766bbf6256b3f6c43cc60716c97209b45de823700f40f497dba6d0589d3fb30`。
该包等待手动解锁后的真实交互、视觉及正常 Quit；保留 R6/R7 包用于追溯，不把签名当作运行。

R8 Trunk Release 构建退出 0。Chrome 最终差量首屏确认 Dark/Light 等分填满 88px 轨道、
文字间距正常，Compact／比例／目标下拉均可见且不重叠。Navigation 中用户选择 Monthly
后，真实点击 Light/Dark，再以 Right／Left／Down／Up 得到 Light／Dark／Light／Dark；
全程保留受控 Monthly／下标 2／Change 1 和动态下标 0／Change 0。七张原始 JPEG 保存；
主代理亲自复核两主题图，最终视觉通过，没有将 R7 失败图覆盖或改写为通过。

R8 自有 Chrome tab 正常关闭并从 inventory 消失，18792 自有服务 Ctrl+C exit 0；关闭后
24 个源文件、发布三文件与 Cargo.lock 全部零漂移，warn/error 为空。
最终接受的 Web 证据是 **R6 广矩阵 + R8 三文件差量**；不是重做或冒称 R8 完整广矩阵。
Native 保持未验收，未对 R7/R8 包重试锁屏入口。当前可交付实现、自动门和 Web 验收，
后续里程碑是手动解锁后使用准确 R8 包完成 Native 真实交互、视觉和正常 Quit。

正式可追溯摘要见 [机器可读回执](evidence/segmented-control-refactor-2026-10-24.json)：
保存 24 个冻结路径、最终构建／签名、逐门原命令／退出码／日志摘要、实际 Web 后态及原始
证据文件 SHA。Native 待验收边界与正式 Data topology 未支持边界均在回执中明确保留。
