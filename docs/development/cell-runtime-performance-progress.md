# Cell 运行资源与启动性能实施记录

状态：2026-10-19用户批准实施，A/B并行开发。基线：`cell_app / c1e72f13`。
范围、所有权和退出标准见[性能方案v2](cell-runtime-performance-plan.md)。

## 阶段与提交

| 阶段 | 当前状态 | 交付与证据 |
| --- | --- | --- |
| A 交互可靠性 | 完成，提交 `92681369` | A2最终前台10/后台10首击及生命周期、Editor/真实原生多窗调用方通过；A1回归与修复证据保留 |
| B 字体工作集 | 实现与验收完成 | 最终同源包60秒932.0 MB，较A2下降约54%；原生提示实机可见，成功状态页后还原标题栏 |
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
| 独立平台默认字体footprint | 1,462,257,224 B、20 faces、887 ms | B Release目录2,933,240 B、20 faces／parsed=0、53 ms；不是实际文本工作集 |
| 空通用Cell footprint | 1,598,523,528 B | B本轮5/15秒377,259,304／377,193,768 B；正常退出，视觉待验 |
| EngineLesson GUI稳态footprint | 历史约1,918 MB；本轮A2同口径60秒2,036.7 MB | 旧B同口径60秒917.3 MB；最终同源B 932.0 MB，较A2下降约54%，高于900 MB争取目标 |
| EngineLesson headless footprint | 1,605,961,600 B | B约501,171,304 B，同12000ticks正常退出；与GUI口径分列 |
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


## B 已整合范围与待验证边界

以A提交 `92681369` 为基线，按冻结base/candidate摘要进行三方重定位，保留A2的共享启动配置。
整合字体核心7文件、Host接线11文件、全局依赖/导出4文件及真实Session回归1文件。未更新第三方版本：
workspace集中声明现已锁定的ttf-parser 0.20，关闭默认feature，EUI继承；A诊断导出保留。
源码整合收据在 `B/rebase-receipt.json`、`B/integration-receipt.json` 和
`B/session-test-integration-receipt.json`。目前是待验证实现，不宣称性能目标达成。

目录只登记轻量元数据与覆盖，实际使用face才解析；稳定FontId与本次布局dense index显式映射。
共享parsed cache保持短租约、单flight与软工作集，不按face复制TTC，不新增全局字形bitmap副本。
总ready face数在miss完成后向4的软目标收敛，只淘汰无活跃租约项；显式trim可清全部空闲轮廓。
活跃引用可超目标，第三方完整outline另计，不是硬字节预算。
图集保留像素默认16MiB，先metrics/placement/容量准入再栅格化，失败帧不继续无效准备。

字体错误整候选拒绝，不发布部分mesh或新的命中/AX/IME/clipboard资格。Cell停止失败Run后只允许
一次完整无输入状态页恢复；Editor保持故障门，继续原项目服务、保存与关闭保护。
真实会话回归分别检查编辑AcceptedInSession和正式保存Head/不可变正文，不把内存接受当耐久发布；
已有barrier只暂停作者tasks，不冒称它同时阻断session_saves底层存储提交。实际窗口/菜单另验。

测试agent按冻结树执行Native/Wasm、相关调用方、显式硬件GPU和真实Editor故障/EngineLesson。
原empty/new/platform字体探针将重新链接到本次Release；目录构造内存与实际文本工作集分列，
不能用无文本的目录收益替代EngineLesson运行结果。未进行无意义的每阶段20次重复矩阵。


### B 首轮自动门及字体目录实测

EUI普通测试685通过、1项ignored不计执行；Input57、Host61、Cell38、Player hosts输入相关9项通过。
显式字体容量GPU回归在Apple M4／Metal实际执行通过，不把ignored当通过。
真实Session单例最终通过：手动Save默认Checkpoint会新增UndoSave，测试在会话编辑严格+1之外，
另核保存仅+1检查点；正式只读Undo准备核精确Scene版本／dirty变化，丢弃不apply，再核重复service
不增长Head/history/cursor。该断言修正不改变生产保存语义。

B正式EngineLesson包总62,313,170字节，签后主程序SHA256为
`3b9ef5949f540454b4f16caab4b3261661ce196995b964eaf608ad72da013560`，严格签名及inspect/verify通过。
新探针已绑定本次Release EUI rlib，旧rlib误选的编译错误单列，不纳入实测。
empty/new/platform三个独立进程footprint分别1,966,560／1,982,944／2,933,240字节，目录face数0／5／20，
parsed ready/parses均0；构造耗时按整毫秒分别小于1／小于1／53 ms。
原件在 `B/font-probe-results/results.json`；该无文本目录口径不能替代EngineLesson运行占用。

独立审查发现F-B2-02：真实焦点仍true时，低层PointerCancel不足以退休App作者Draft。
修复已按14文件清单整合，覆盖可证明未提交的Scene/UI/Blueprint、Material、Recipe、UIResource、
Effect、Toolbar、Hierarchy和成员表单。复用正式取消body，刷新既有hint/gate，不重放普通内容帧。
F-B2-03另以实际App Draft身份保护preview，blocked本身不导致清已确认提交。
修后真实Input的未确认Scene、确认barrier/lateSave、Material/Recipe四项针对性回归均通过；
Toolbar1、Blueprint Inspector46及成员submitted保护1、Effect Inspector5和Scene提交保持1均通过。
受影响调用方平台检查与实际窗口仍须完成，不能把CPU回归当真实故障窗口验收。

保护例外是现行边界：Settings保留dirty/writing/confirmation及原关闭保护；旧Behavior/Slot缺少
精确逐操作提交标记的模型、staged source和来源保留，只退休输入组合态。不能用pending=false
推断Unknown已解决，也不新增作者结果状态机。实际gate可能仍为DraftActive或Pending，不强制Ready。
运行器Cell依赖闭包未受这些Editor私有修复影响，已签包保持不变。


同一B Release进程经公开run_headless入口连续运行同课件两轮各120ticks，首次总parses从0到2，
第二次仍为2，ready均2、hits从40到70、累计parse_us=181045不再增加。首轮896 ms、第二轮639 ms
为该窄headless工作负载耗时，不冒充GUI启动时间。原件 `B/logs/font-repeat/` 证明该文本字体复用，
不证明所有资源无重复或长期无泄漏。

实际GUI遇到Mac再次锁屏（工具明确locked、前台loginwindow），未注入输入；该轮正常退出。
其5/15/60秒518,882,744／518,423,992／518,522,296字节仅为锁屏背景观察，不能作为同条件前台
性能或900 MB目标达成。手动解锁请求已发出；需新进程完成前台内存、真实首击与Editor故障窗口。


B的Editor修后调用方门已通过：新增字体故障4项、Toolbar1、Blueprint Inspector46／成员保护1、
Effect Inspector5、Scene submitted保持1、UIResource9、EffectBinding取消1，以及正确模块过滤的
MaterialDefinition19／Recipe19。受影响Editor与三个frontend的Native all-targets、同四包Wasm lib均通过。
误用文件名／别名造成的零过滤与一次错误可执行猜测均保留为harness记录，不计通过或产品失败。
原件分别在 `B/logs/draft-fix3/`、`B/logs/frontend-independent/`、`B/logs/editor-callers/`、
`B/logs/material-recipe-final/`。

文档／源码差异另记：输入与作品契约第26–30行的历史迁移条件句未完整反映当前Editor默认
memory-first配置；本次按实际AcceptedInSession与正式保存Head分开验证，未修改作者协议或
把会话接受重命名为耐久Applied。具体Source对照和影响见任务的Session回归HANDOFF。


### B 解锁后的前台实测与故障提示缺口

手动解锁后新进程46040运行正式B包，默认诊断关闭，无并发构建；同原生窗口1280×832、
backing 2560×1664（含标题栏）、同课件与画质。首次真实物理点击从0°到360°／做功，
中文、换行、按钮和课件画面已按实际截图复核。5／15／60秒footprint分别为919,733,760、
931,694,104、917,292,568字节，均为真实前台观察；60秒即917.29 MB／874.80 MiB。
对照A2同口径60秒2,036,713,752字节，下降约55%；未达到争取的十进制900 MB目标。
历史P5约1.918 GB与本轮P5 60秒1,929,283,840字节另保留，不混用为同一快照。
原件为 `B/gui/resumed-foreground-01/performance.json` 和对应footprint／vmmap／前台记录。

60秒互不重叠的OS分类如下；它们是进程物理归属分类，并非逐资源缓存账单：

| 分类 | A2 60秒 | B 60秒 |
| --- | ---: | ---: |
| Malloc Small/Large/Metadata/Tiny合计 | 1,646,428,160 B | 543,309,824 B |
| Graphics owned／IOAccelerator／IOSurface合计 | 346,161,152 B | 346,193,920 B |
| 其余 | 44,124,440 B | 27,788,824 B |
| 总footprint | 2,036,713,752 B | 917,292,568 B |

本轮主要收益来自CPU分配，图形分类基本未变。资源缓存已经包含在这些分类中，不再与总数
相加；RSS、wired、虚拟地址也不能再次相加。单轮峰值945,079,808字节，对照A2峰值
2,056,833,304字节；没有据单轮稳定观察宣称长期无泄漏。按glyph后端与逐资源内账仍待独立评估。

同一B进程实际播放角度推进、暂停保持、恢复推进；原生菜单停止后回空壳，再经原生打开面板
选择同包内Project.cellapp，从0°再次首击至360°，正常退出0。另一个后台新进程47189保持
Finder前台，正常激活后一次首次物理点击生效并正常退出0。CUA恢复操作曾触发状态变化保护，
后续只读状态与实体Pause／Play已证实恢复；该次投递时序仍不确定，不归因为用户操作或产品重置。
收据 `B/gui/resumed-foreground-01/lifecycle.json`。未新增本阶段人工听声结论，音频实现未改，
此前用户对同课件的声音／冲程验收单独保留；AX调用的等待时间不作为启动或输入产品延迟。

Editor使用独立QA副本，经正式Project Command创建Label A／4097逻辑像素，保存Applied rev11
后激活Design，真实触发AtlasCapacity。故障期间Bridge新建目录AcceptedInSession后正式保存
Applied rev12；另一目录Accepted后，实际原生“保存项目”先发布rev13。随后Bridge Save返回
validated且rev13/history不增长，证明不是后一次Bridge补救。原生关闭正常退出0；新进程重开
确认rev13、document rev2、dirty=false及原文字／字号完整，同名目录查询证明菜单保存内容存在。
原件为 `B/gui/resumed-editor-fault/acceptance.json` 与 `B/gui/resumed-editor-reopen/`。
这验证故障后服务与保存，不把它冒充精确的底层存储barrier时序或实际IME负面测试。

实机同时暴露一个必须修复的可见性缺口：错误虽写入CGWindow标题和日志，Editor Overlay隐藏
原生标题，截图仍像停住。窄macOS Adapter已整合：在原同一NSWindow首次故障保存titleVisibility
及透明属性，显示可读原生错误标题；不新建窗口、不激活、不依赖失败的字体图集。
只在既有完整恢复候选实际呈现成功后恢复原chrome，无恢复则保持提示，关闭不晚访问AppKit。
独立审查及纯CPU状态回归不代替肉眼截图；最终同源Cell／Editor新包与可见提示仍待专职tester复验。
普通Overlay和系统标题栏是本轮目标，全屏自动隐藏标题栏的行为尚未实测。


标题窄修的targetfmt、新macOS Chrome备份状态1项及原UiFontPreparation3项通过；Cell／Host／Editor
Native all-targets和Cell／Host／Player hosts／Editor Wasm lib检查均通过，未重复无变化大套。
原件 `B/logs/fault-title/gates.json`；格式后源指纹 `B/logs/fault-title/formatted-source.json`。
最终新包另存 `B/final-app-bundles/EngineLesson.app`，签后主程序
`56620c2cedd1843c76a803b21e7ace82f1453598013d8dada65cb955e12d9196`，总62,313,262字节；
严格签名／inspect／verify均通过。Editor最终QA Debug＋Bridge包主程序
`8e052641c78426052f750611f4bc0a88beccd518a436d348f5d1b7e160b923e8`，严格签名通过，
仅作故障验收，不拿这个QA配方体积与历史正式Editor包比较。
`B/final-artifacts.json`保存精确文件尺寸／摘要；原包与其917MB测量对应关系继续保留。

最终Editor PID48564实际截图已验证：正常Overlay仍为原自绘栏；激活已保存的相同4097字号Label后，
原生标题栏显示不透明浅灰背景，错误文字完整可读。总控静态打开截图复核同一结果，未用AX或标题
metadata替代视觉门。原件 `B/gui/final-editor-fault/normal-overlay.png` 与 `visible-font-fault.png`。
该最终包的后续保存／关闭／重开、最终Engine前台运行及Cell状态页恢复的实测结果见下节。


最终Cell主程序56620c2c…的新进程49444，默认关闭诊断、同1280×832／2×前台条件，固定360°（课件内暂停，与A2对照状态一致），
5／15／60秒footprint为918,865,408／929,908,224／931,956,224字节。
**最终同源包的60秒932.0 MB作为本阶段交付值**，对照A2同口径2,036,713,752字节下降约54.2%。
此前3b9ef594…包的917.3 MB快照另列，不择低点代表最终包，也不将两轮约15 MB差值归因为
未执行的字体故障分支或宣称严格等价的性能因果。十进制900 MB争取目标仍未达成。

同轮正式Mach-O GUI启动日志由外部单调时间逐行收取，首次CELL_LOADED在0.891482秒，
表示CPU／Host安装完成；首次观察到真实原生窗口约1.060秒。该方式与Finder／LaunchServices
启动不同，两个时间均不是首次扫描输出、可交互或P95，AX调用等待也不计产品延迟。
实体首次点击0°到360°已确认，随后播放后角度393°。最终分类、后续生命周期及同窗合法故障包
恢复收据待专职tester归档后补齐，未据启动单轮值宣称2秒P95门达成。


### B 最终故障恢复与交付边界

最终Cell显式参数加载通过正式Native发布器生成的独立QA FontFault.cellapp（2,312字节），
inspect／verify均通过。来源为QA项目SetEntrypoint、正式保存PR16与原生发布／保存面板，
未修改原EngineLesson、未改容器字节、未绕校验。最初保存面板需额外一次空白输入才出现，
该普通UI晚交接缺口已独立记录，窄修留在E候选，不混入B字体实现。

新进程50120、同正式56620c2c…主程序，首次观察窗口时（约0.606秒）原生标题为字体准备失败；
随后**同一Window2924**显示完整“无法运行发布项目／字体准备失败／可从文件→打开重新选择”
中文状态页，标题回到Cell，白色原生chrome与traffic lights恢复。
`B/gui/final-cell-fault-recovery/recovered-shell.png`经测试agent及总控静态像素复核，
stderr字体容量错误仅一条。此项验证了实际恢复分支，未拿清空诊断或CPU资格测试替代完整呈现。

最终Engine实体Pause两次截图保持574°，恢复后为253°／压缩；全树AX读取再次超时但没有重投输入。
工具回合间曾变为ChatGPT前台，菜单执行器因真实几何／前台不符拒绝动作；未选择文件，
不归因用户操作或产品冻结。最终Engine运行与Cell恢复各自完成，补充同窗再打开的结果按实际收据分列，
不为工具干扰无限重跑已通过的60秒或首击。全屏标题栏、实际IME／粘贴负面交互、启动／输入P95及
长期泄漏证明未新增结论；Native／Wasm编译、CPU／真实GPU回归与实际窗口分别报告。


最终Editor在同一可见故障PID48564中，新目录经Bridge接受后保存Applied rev14；另一目录接受后，
实际原生保存先发布rev15，后续Bridge Save仅validated rev15、历史不增。正常关闭退出0。
新进程48994重开后正常Overlay及保存的UI值已确认，再在独立QA上完成上述PR16发布，正常退出0。
这组最终包回归与旧68e92…包的rev13／docrev2记录分列，没有将旧源验收冒充新包重跑。


B最终60秒互斥分类以正式包为准：

| 分类 | A2对照 | 最终B |
| --- | ---: | ---: |
| Malloc四类 | 1,646,428,160 B | 541,671,424 B |
| 图形三类 | 346,161,152 B | 346,161,152 B |
| 其余 | 44,124,440 B | 44,123,648 B |
| 总footprint | 2,036,713,752 B | 931,956,224 B |

各组来自同一footprint表的互斥Dirty分类，和为总值；两次60秒均固定360°／课件内暂停、
同内容／前台窗口／backing。A2为LaunchServices启动，最终B为带外部stdout计时的直接正式
Mach-O GUI启动后正常激活，启动方式不同，属于单轮工程对照，不称严格控制实验或P95。
主要变化集中在CPU malloc；图形分类相同，且没有换出，未以降画质或停止运行语义换取降幅。
少用1,104,757,528字节，约54.24%；脚本计费与OS计费仍不混加。

最终证据索引 `B/final-matrix.json`、`B/acceptance.json`、`B/performance.json`、
`B/editor-acceptance.json` 与 `B/cell-fault-recovery-acceptance.json`；所有本任务App／probe
正常退出，最终签包所有文件、P5／A2／旧B包和A的52文件QA摘要保持。
原作者EngineLesson工程未打开或写入，不声称重新扫描了全部源工程。
临时caffeinate断言仅为当前已授权验收保持显示点亮，按PID45895跟踪跨后续阶段保留，结束后清理，
未修改锁屏或安全设置。清理事实见 `B/cleanup.json`。

最终错误窗口恢复后补充打开Engine的动作受工具菜单／前台状态限制，未观测到菜单popup，
仅一次有界尝试后正常退出0；**此最终包的故障后同窗重入未验证**。旧B包的Stop/Open、
最终包独立Engine运行和最终包同窗错误页／chrome恢复分别有原件，不相互冒充。
后续C正式生命周期继续验证Open/Stop和重入，不重复B已完成的整套窗口循环。
本阶段达成内存下降至少50%的第一轮目标，900 MB、输入/启动P95、完整CPU/GPU缓存内账与
长期泄漏证明继续列为未达或尚未测项。字体后端未替换，必要大face展开仍可能占用较多内存。
