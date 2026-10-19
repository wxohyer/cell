# Cell 运行资源与启动性能实施记录

状态：2026-10-19用户批准实施，A/B并行开发。基线：`cell_app / c1e72f13`。
范围、所有权和退出标准见[性能方案v2](cell-runtime-performance-plan.md)。

## 阶段与提交

| 阶段 | 当前状态 | 交付与证据 |
| --- | --- | --- |
| A 交互可靠性 | 完成，中文阶段提交见Git历史 | A2最终前台10/后台10首击及生命周期、Editor/真实原生多窗调用方通过；A1回归与修复证据保留 |
| B 字体工作集 | 核心r2及Host候选已冻结并经独立审查 | 先准入再栅格化、同帧失败短路、真实焦点和错误恢复接线；尚未整合或执行测试 |
| C 准备与退休 | C1与C3候选已冻结并经独立源码审查 | CPU准备进入原worker及raw parts最小收敛；待B稳定后整合验证，不声称已减少主线程峰值 |
| D 无变化复用 | D1与D2候选已冻结并经独立源码审查 | 两层合成缓存、兼容AX提示；完整树精确比较后再减少转换，尚未整合或测试 |
| E 整体验收 | 待前序完成 | 同源Release、EngineLesson/Editor调用方、平台验证、文档收尾 |

## 调度与源码所有权

当前对话负责总控、Cargo与全局文档整合、证据复核、中文阶段提交和汇报。
独立测试agent按用户指定维持GPT-6.1 Sol、轻度推理，统一执行测试、格式化、构建、检查、
实际窗口和性能采样。开发agent编写实现与回归，但不各自运行验证或提交。

A修改共享Host/Input与实际分发诊断；B主要修改EUI字体/图集/排版路径。为保证A阶段包只包含A，
B第一段在任务目录保存候选源码，附原始及新字节摘要；A提交后再整合B进入同一checkout。
这样两阶段开发并行，测试和正式产物按阶段冻结，不把B半成品混入A的验证。
独立审查agent对冻结代码进行只读边界复核。全局manifest、锁文件、导航与本文由总控维护。

新生成物统一位于 `/Volumes/App/codex/cell-player/performance-implementation/`，按A/B等阶段分目录。
既有P5正式包与调查原件保持，源工程不写入。

## 优化前测量与对照规则

此前测量原件：`/Volumes/App/codex/cell-player/memory-startup-audit/measurement-summary.json`。
正式P5基线：`/Volumes/App/codex/cell-player/p5/app-bundles/EngineLesson.app`，主程序签后摘要
`cbf3d8d8d29280e31c095eb89ad5f965d92e8012dd8b9fa477254efd62e4c356`。
项目内容身份为 `blob:b0f056185cdbb2cd32b06574209ed45610db7a31d13c9502778e5efdb6c5b8ef`，
物理课件SHA256为 `fe183b163ac39562540ec18c53fa714c63dd2bf39dda04a45c994b4517ddc0f3`。

| 指标 | 已有基线 | 本轮阶段结果 |
| --- | ---: | --- |
| 独立平台默认字体footprint | 1,462,257,224 B、20 faces、887 ms | 待B最终源码同口径复测 |
| 空通用Cell footprint | 1,598,523,528 B | 待各阶段测量 |
| EngineLesson GUI稳态footprint | 约1,918 MB | 待各阶段同窗口/模式测量 |
| EngineLesson headless footprint | 1,605,961,600 B | 待B测量 |
| 首完整课件App CPU更新 | 276.032 ms | 待A/后序阶段测量 |
| 真实启动至可交互/输入延迟 | 上轮工具前台变化干扰，未获得可靠产品基线 | 本轮独立记录产品事件时间与工具耗时 |

性能比较固定内容、Release参数、画质、窗口尺寸、DPR、字体和目标帧率，单独记录首用shader缓存。
footprint、RSS、CPU/GPU分类、Swapped保留原口径，不叠加重复计费；资源缓存是这些分类的子集。
诊断关闭下的性能与诊断开启下的因果trace分列。无有效基线的指标不虚构“提升百分比”。

## 验证与阶段交付规则

每阶段冻结源码后，由专职测试agent验证受影响Rust包与调用方、Native/Wasm及架构/文档门，
实际运行EngineLesson，分别报告编译、自动测试、窗口/可听验收和性能对比。共享代码改动还覆盖
相关Editor调用方；编译不替代实际窗口。未测或受环境限制项保留原命令、错误与影响。
文档和最终暂存树对应后才中文提交；测试通过且无新变更时不重复扩大门禁。

A通过后先独立提交和汇报，再整合已并行完成的B。B若按B1/B2拆分，两部分都分别完成实际运行、
文档和提交，B1不冒充整个B退出。后续C/D/E遵循相同可回退阶段边界。

## A 当前实现与验证

A将macOS窗口显示延后至事件handler、AccessKit和Host waker就绪后，读取真实has_focus，
只有Input还没有真实焦点事实时才播种；已收到的事件优先，重复Resumed不抢焦点。
这是已知启动顺序风险的封闭，不冒称已经实证并修复用户现场假死的完整根因。

诊断使用默认关闭的 `cell_input_trace`，窗口待处理OS记录最多64条，同步批次最多63条及一条
截断记录；不存键盘文本、剪贴板或业务值，不新增运行授权/作者权威。真实分发点观察Input门、
命中、Widget动作、VM队列接纳和投影，提交日志区分CPU候选mesh来源与实际准备成功的来源。
准备延期后未变重试仍保留原候选批次，`input_to_visible=unproven`避免把旧画面present当新输入结果。

自动验证原件在 `A/logs/`：Input55、EUI669、Cell37及Player hosts输入相关8项通过；最终窗口
Host58项通过，包含新增第9个mesh来源延期重试回归。Native Cell/eui_winit/Editor all-targets
和Cell/eui_winit/Player hosts wasm检查均通过。各命令由专职测试agent执行，检查过程、审查修复和源码指纹
在对应日志保留。为新回归修正了临时目录：遵循TMPDIR，不将本机任务路径硬编码进该测试。

首版A1 Cell Release包位于 `A/app-bundles/EngineLesson.app`，独立Bundle ID
`dev.cell.project.enginelesson.perf-a`，总62,261,874字节；严格签名、无路径inspect/verify通过。
相对P5增加33,486字节，主要为共享启动/诊断代码和元数据；不据此宣称任何内存下降。
Editor另有开发profile QA包仅验证实际调用方主窗与内嵌测试dialog，其体积与耗时不混入Release
性能对照。Editor内嵌eui::Window不是原生辅助窗；原生多窗路径由现有
`examples/eui/workbench` 的 `eui_workbench_desktop` 分离面板场景另验，不引入正式模块依赖。

同条件优化前P5新一轮基线5秒2,022,345,008字节、15秒2,034,420,016字节、60秒1,929,283,840字节，
原始记录在 `A/baseline/`。此轮无需显式切出切回也可实际到360度，但工具耗时不能视作产品延迟。
A的第一次默认off实机轮，因userchanged guard/屏幕采集错误且实际前台变为Chrome，初始交互
条件未闭合；60秒1.798GB也不直接当内存收益，因为焦点/运行条件不同，B尚未整合。

实际人工首击已通过：诊断轮进程35879在0°时，用户未切出再切回，直接点击“③ 做功 · 360°”，
确认“立即变为360°，说明为做功”。同进程新AX快照和截图均为360°／做功；真实指针经Widget动作、
VM队列接纳到新mesh提交的日志一致。pointer_down回调至queue约99.884 ms，其中batch等待约90.780 ms；
pointer_up至queue约15.627 ms。这是单次应用回调到队列的观测，不是输入到扫描显示延迟，也不是P95。
人工确认与原件位于 `A/gui/trace-direct/`。

Editor开发包已实际打开独立MinimalUI QA项目，在“New UI.eui”启动“测试当前界面”，停止后返回，
Clean且Undo/Redo禁用，52个QA文件摘要未变并正常退出。该dialog是内嵌窗口。原生多窗另以现有
workbench正式FLOAT_ON_START预设验证：两个真实Winit/CG窗口分别接收真实焦点与MouseInput，
通过原生关闭按钮关闭辅助窗后，workbench.rs视图完整回交主窗，进程正常退出0。
原件在 `A/workbench-gui/acceptance.json`；未模拟OS睡眠/唤醒，重复Resumed的一次性语义另由单测覆盖。

此前CUA屏幕采集曾返回-3811/-3812或noWindowsAvailable，部分AX点击无可见变化；这些结果保留，
不计为产品点击成功或产品无响应。测试agent已改用本机已授权的公开CoreGraphics/AX能力，先核对
前台PID、CGWindow与真实窗口区域，再发送系统物理指针；未修改隐私权限。该路径已在workbench
证实实际Winit MouseInput。最终A2包的20次首击、生命周期及新builder调用方均通过，最终矩阵位于 `A2/a20-final-matrix.json`。


### A 首版重复验收与新发现

首版签后主程序 `b4754aeea972119f04dfda6eab8f07ff4b7aee3026ed3d5d617d2c671d2f872e`
的前台10次新进程均经一次真实物理点击从0°到360°／做功，并正常退出0。
CUA仅用于读取结果，2–17秒的工具读取不计产品响应时间；一轮读取超时后只读确认，没有重复投递。
工具选到临时代理窗口时曾正确拒绝投递，该次不计有效点击。

后台第1轮使用正式 `open -W -g -a`，1秒Finder仍前台，但2/3/5/10秒变为EngineLesson前台，
未发送激活。**后台不抢焦点门失败，后台通过数为0，不能把前台10次写成最终A通过。**
任务harness在激活前置断言失败后仍执行了后续click，已单独记录并修成前置失败即停止；
这次实际投递不计后台通过。该进程正常退出，原件及汇总在 `A/gui/a20-candidate1-progress.json`。
随后核对锁定winit的macOS初显/激活策略，最小修复与正式重建后重新验收，结果见下节。


### A2 最小修复及重验

共享单/多窗口desktop builder显式配置 `with_activate_ignoring_other_apps(false)`，不请求忽略
其他活动应用；保留正常窗口显示、AccessKit和真实Input路径，没有合入备用AppKit FFI候选。
修后Host58项、Native Cell/eui_winit/Editor all-targets及相关Wasm检查均通过；未重复未改动的EUI/Input大套。

新的正式Release位于 `A2/app-bundles/EngineLesson.app`，Bundle ID
`dev.cell.project.enginelesson.perf-a2`，主程序签后SHA256为
`00aea8736ad04e576bb68c4f864999f1260773c2f1c0b9cf63d2269c11240f69`，总62,261,876字节。
严格签名、无路径inspect/verify通过；比P5增加33,488字节。A1原件不覆盖。
A2后台探测进程38937在纯后台启动后1/2/3/5/10秒均保持Finder前台，未发激活。
这支持最小修复纠正本轮回归，但不声称已经证明系统内部激活实现的完整因果。
原件位于 `A2/gui/background-probe-01/`；最终前/后台各10次已以新包重新累计通过，A1旧结果不充数。后台每轮准备就绪时仍保持Finder前台，正常激活一次后才发首次真实点击。


A2默认诊断关闭的前台第1轮保留5/15/60秒采样，分别为2,023,672,088、2,035,206,424、
2,036,713,752字节。对照P5本轮2,022,345,008、2,034,420,016、1,929,283,840字节，
前两点基本未变，60秒单快照较高，运行/输入/资源退休时序仍按原件分列；不将单轮差值归因为A，
也不宣称A减少内存。A2仍约2.04 GB，字体工作集是B的主要待解决项。
原件在 `A2/gui/foreground-01/`。启动与输入到显示P95尚无可靠测量，AX工具读取不计产品延迟。


A2最终20个新进程（后台10、前台10）均一次首次实体CGEvent使0°变为360°／做功，
全部正常退出0。第20轮另验证播放时角度推进、暂停105°后再次观察保持105°、恢复后到237°，
原生菜单停止后旧课件HUD退休并显示Cell空壳；通过原生打开面板重开同一内嵌Project.cellapp后
从0°首次点击到360°／做功，正常退出。截图在 `A2/gui/foreground-10/`。
AX结果读取仍可能慢或超时；只读重查已经发生的360°不重放输入，不计作产品输入时延。


A2新builder调用方另行重建并最小验收：Workbench主/辅两个真实原生窗口可见，实际前台焦点确认，
正常退出0；Editor重新启动轮有真实主窗及实际前台焦点，正常退出0。Editor首轮40760遇CUA超时，
随后Chrome前台，已单列为工具/前台不确定轮，不作为首次焦点通过。此处不把A1深度作品/视图回交
过程冒充A2重跑；A1的52个QA作品文件与最终清理时全部摘要一致。所有本任务App进程已退出，
原P5主程序及内嵌课件摘要未变，原作者EngineLesson工程未写入。
精确矩阵、调用方截图、清理与性能原件分别见 `A2/a20-final-matrix.json`、`A2/editor-gui/`、
`A2/workbench-gui/`、`A2/cleanup.json`、`A2/performance-observations.json`。

A交付的结论是已验收窗口与首次真实输入可靠性，不将最初偶发症状完整归因为焦点，也不宣称
启动/输入P95或内存目标已达成。B/C/D的候选与源码审查尚未替代各自编译、测试和实际运行。
D3额外审查发现公开active_time时钟可观察：即使无行为也不能据空队列直接停tick；本轮不改变
该时钟合同或增加无消费方hint。D1/D2仍按既定边界验证复用收益，静态休眠目标单独保留未达项。
