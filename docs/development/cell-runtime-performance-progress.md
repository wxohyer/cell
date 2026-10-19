# Cell 运行资源与启动性能实施记录

状态：2026-10-19用户批准实施，A/B并行开发。基线：`cell_app / c1e72f13`。
范围、所有权和退出标准见[性能方案v2](cell-runtime-performance-plan.md)。

## 阶段与提交

| 阶段 | 当前状态 | 交付与证据 |
| --- | --- | --- |
| A 交互可靠性 | 完成，提交 `92681369` | A2最终前台10/后台10首击及生命周期、Editor/真实原生多窗调用方通过；A1回归与修复证据保留 |
| B 字体工作集 | 完成，提交 `6f3fa9b9` | 最终同源包60秒932.0 MB，较A2下降约54%；原生提示实机可见，成功状态页后还原标题栏 |
| C 准备与退休 | 完成，提交 `273451c9` | 单worker CPU准备、实际图像退休与非阻塞文件选择；真实面板退出修复、同进程十轮和Editor重开通过；完整性能预算仍未达 |
| D 无变化复用 | 完成，提交 `4197cfaa` | 两层合成缓存、Mac精确AX转换复用、调试管线按需创建；菜单展开后退出、播放/暂停/继续、Stop/Cancel/同窗重开和Editor调用方通过；未减少模拟唤醒 |
| E 整体验收 | 当前边界完成（本次提交） | 同源Release、保存面板无额外输入自然出现、取消/保存/新发布文件校验与EngineLesson实际运行通过；平台与性能未达项保留 |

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
| EngineLesson GUI稳态footprint | 历史约1,918 MB；本轮A2同口径60秒2,036.7 MB | 最终B 932.0 MB、最终D单次929.1 MB；900 MB目标未过，D额外降低内存未证 |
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


## C 已整合范围与验证起点

基于B提交`6f3fa9b9`，干净工作区逐项复核C7与其上metrics4的完整base/candidate SHA，
并集8源码严格整合。保留新原生字体故障提示、A2 builder和B真实焦点／输入／恢复门。
独立审查`C-final-title-rebase-review`与`C-metrics-review`无源码阻塞；收据
`C/integration-receipt.json`。全局只给Cell继承已锁定workspace log 0.4.33，并补Cell的lock边，
未升级任何版本或添加新的Cell跨模块依赖。

C1在原唯一LoadingController worker内续做Scene CPU准备，结果不可Clone，source/cache/admission
随候选到最终Run真实保活；main只消费完整候选，保留Widget registry、函数执行资格与原子Run安装。
共享公开wrapper沿同一算法。Raw分块只在原assemble完整性门成功之后清不再使用的parts引用，
保留typed payload；未实施C2 opaque descriptor复用，也未把UI lower或同步函数编译迁出main。

C3按实际注册事实记录旧图像退休，新图用新process-local ID，Stop／换包／生产错误都可排退休，
非呈现Host completion及encode前同一路径drain。只注销Arc，不destroy／wait，真实在途pins继续持有。
关闭诊断时保原执行路径；独立debug target仅在实际阶段记录CPU cache／预算、控制析构耗时与
逻辑注册／Device声明计数，不增加持续采样或GPU settled协议。

已知待测边界是已完成／preparing候选在原主线程路径析构，不能以搬worker宣称所有Stop长尾消失；
单个canonical decode／mesh／mip单元仍不可任意抢占。将以真实分段耗时与十轮低水位决定后续，
不提前添加回收队列或通用管理器。未记录的scratch峰值、私有pool及完整inflight物理账留为缺口。
专职tester负责格式、相关测试／显式GPU、Native／Wasm、正式包与EngineLesson运行后再给阶段结论。


### C 首轮自动门与正式包实测

Cell首轮45项中41通过，4个新CPU候选回归在正式encode_package入口因fixture启动依赖集合
不完整而拒绝。只修测试startup_set为正式publisher的eager依赖闭包后，4项定向实际通过；
未改生产完整性门或核心断言。Host62通过、7默认ignored；新增C3 GPU另显式执行，Apple M4／Metal
1通过、0ignored。Cell／Host／Player hosts／Editor Native all-targets与同四包Wasm lib检查通过。
原件 `C/automatic-matrix.json`、`C/logs/initial/`、`C/logs/host/`、`C/logs/fixture-fix/`，
源码 `C/checked-source.json`。没有把历史41+修后4伪称为同一未修改树的全套重跑。

首版C Release独立包62,346,242字节，签后main
`a2772dcc10b162a6e941df9bf70fa15fca12b5ce136bf2667b5dbe54f30fbb56`；严格签名、inspect、verify通过，
内嵌课件与原P5同字节。Editor QA Debug仅调用方验证，包427,851,800字节，不和正式发行体积混比。
`C/cell-artifact.json`／`C/editor-artifact.json`保留全文件摘要；后续面板修复将另建包，不覆盖原件。

默认关闭诊断的新进程55759，固定360°、同1280×832／2×前台，5／15／60秒footprint为
930,842,112／930,383,360／915,129,856字节；60秒Malloc四类541,212,672、图形三类346,226,688，
其余残差27,690,496字节。Wired／Swapped另列，不能再加。与B单轮约17MB差异不归为C收益，
C当前仍高于900MB。实体首击0→360、播放／暂停102°稳定／恢复推进、正常Stop后同窗口经原生
OpenPanel重入Engine完整模型均通过，正常退出。此正常Stop/Open不冒充字体故障后的精确重入。
CELL_LOADED1.186秒／首窗口观察1.385秒不是首完整GPU／可用时间，初0截图模型仍未呈现。

独立10.24秒短诊断进程56196正常退出：读包130.910ms、Scene CPU139.019ms明确在ThreadId2，
main finish1.175ms，Run start6.597ms，main入口到Run发布59.371ms。main finish不含Host／UI／start，
不能说全部main低于4ms。375次Host UI update中首次Loading177.726ms、首次课件139.324ms；
2秒后311个暖态样本max5.703／P95 5.179ms，是单诊断进程内UI阶段样本，不是无仪表完整turn、
GPU耗时或独立启动P95。Scene cache当时decoded56,240,648字节／231 entries，230 hits／231 preparations；
来源保守准入174,124,914、加载admission343,423,812字节与cache可能重叠，不能相加成RSS，
settled点scratch=0不说明历史峰值0。原件 `C/performance.json` 与 `C/short-trace-statistics.json`。

### C 原生对话框退出缺陷与测试方式调整

onlymetrics十轮的第1次原生OpenPanel尚未完成选择，harness有界等待超时后发普通AppleEvent Quit，
PID56240触发winit0.30.13 event_handler.rs135事件重入panic，再因跨ObjC边界不可展开而SIGABRT6。
系统incident `772B415E-404D-48FE-B102-0F9116925B71` 与主线程堆栈包含NSSavePanel.runModal及
NSApplication terminate，和命令时间线吻合。**该轮实际退出失败，十轮低水位0/10；当时C尚未完成，后续修复与独立验收见下节。**
原始stderr、命令、.ips、摘要与SHA保留 `C/crash-quit-modal/`，未强制结束或继续重复触发。

用户要求避免繁琐的computer use。后续启动默认沿已有项目路径参数或bundled无参数入口；原生
OpenPanel仅作一次专项验收。循环加载将通过同一NativePlayer公开open/stop与原HostWaker控制入口
驱动真实窗口，不重建Loader／VM，也不拿十个新进程冒充同进程低水位。单独驱动器的固定内存开销
与正式包绝对footprint分列。同步原生面板将改为有真实弱父窗口、运行中主线程创建的非阻塞future，
无有效父窗口时拒绝，不允许退回嵌套runModal；具体候选与实际退出回归完成后再给通过结论。


### C 非阻塞选择、退出回归与最终交付

正式修复沿共享Host新增默认空的真实弱父窗口挂接；Cell在运行中主线程创建显式父窗口的
AsyncFileDialog。父窗口或AppKit运行条件无效时明确拒绝，不回退同步模态循环。
单个future通过已有HostWaker投递service，不增加执行器、轮询线程或连续帧；先poll选择结果，
再处理加载门，取消保持原Run，Stop／换包代次拒绝迟到路径。rfd内部仍有平台窗口生命周期，
future Drop不等于系统sheet已取消。原Editor其他同步picker未在本阶段迁移。

桥接3项、Cell Fake chooser5项定向回归通过；格式、Cell／Host／Editor Native all-targets与
Cell／Host／Player hosts／Editor Wasm检查通过，既有GPU／字体大矩阵未无故重复。
最终独立包62,363,614字节，main SHA256
`2aa5f920c2f00aae4ccc3cc0e2e267d263df36065fea79578a396d0021985076`，严格签名及inspect／verify通过；
Editor QA Debug427,852,052字节，main `55cfda8be7bf7aa3e09b73e3045b40dd53967019ce519edc65b3332d02566184`。
旧C包及崩溃原件保留。**前节915,129,856字节是旧a277包的60秒采样，没有冒充最终2aa包的重测。**

最终正式包PID58016实际看到父窗sheet；Cancel后课件仍为360°、加载代次未变；一次有效选择
经原Loader完成同窗Engine全模型0°。随后保持sheet打开，以普通AppleEvent Quit正常退出0。
新PID58222再次保持sheet打开，真实Cmd+Q正常退出0，两者无对应新系统崩溃报告。
sheet期间主窗关闭按钮禁用，未强行点击或宣称独立Close通过。原件 `C/async-panel-acceptance.json`。

按用户要求，普通启动使用现有项目参数或捆绑版无参数入口，原生picker仅保留专项验收。
任务外部driver完整转发原NativePlayer／Host，不增加生产接口、Loader、VM或运行控制实现；
stdin有界命令只调用原公开open／stop及既有暂停／恢复路径。临时Cargo example链接构建后移除，
QA副本单独签名，正式包和helper字节未变。首轮driver因过早激活失败，最终退出码未采集，
不计正常退出；修正为等待真实窗口后，run-02 PID58509在约32.90秒内完成同进程10／10次
Open／Stop，以及加载取消、快速替换、坏包、字体故障后同窗口完整Engine恢复，正常退出0。
全程无文件选择框，证据 `C/lifecycle-driver/run-02/` 与 `C/lowwater.json`。

十次Stop后约1秒自然采样footprint依次为842,303,024、847,676,976、839,763,504、839,534,128、
839,910,960、784,451,120、840,222,256、840,255,024、840,238,640、797,902,384字节。
每轮外部图像注册均归0，字体解析始终2次，编码采样声明Device字节保持76,429,340。
第4–10轮Malloc四类Dirty保持542,195,712字节；第6→7轮55,771,136字节及第9→10轮
−42,336,256字节变化精确闭合于OS graphics Dirty／Reclaimable类别及少量其他行，
**不能因数值接近56,240,648字节而解释为CPU解码缓存被释放**。Reclaimable只作列间核对，
不加回footprint或称具体GPU对象字节。原始表及逐项归属见 `C/lowwater-attribution-review.md`。

本批已观测计数没有累积增长；尚未证明完整无泄漏、所有Arc最后释放、allocator归还页或驱动回收时间。
wrapper停止态绝对内存与正式课件运行态不同，其运行峰值931,677,744字节也未满足严格900MB。
记录的29次Stop含Open内部Stop及故障用例，非29轮课件；control return最大848µs、Run／Host／view
Drop最大830µs不等于完整Host turn／GPU完成。未命中大型staged候选同步Drop，不宣称该长尾已消失。

最终Editor QA普通Overlay／独立MinimalUI，PID58663完成Clean Cmd+S、正式catalog PR8观察和正常退出0；
新PID58865重开普通workbench后正常退出0。Clean Save不冒充新Applied；原52文件字节不变，
真实Session新增4个任务内运行文件单列。作者EngineLesson与P5／A2／B包保持，所有验收App退出，
caffeinate按授权保留供D／E，最后清理。总索引 `C/final-matrix.json`、`C/editor-caller-acceptance.json`、
`C/cleanup.json`。C2 descriptor复用、UI lower／函数编译迁移、完整CPU／GPU账、启动／输入P95与
长期泄漏证明继续留为缺口；不因单次采样较低而宣布启动或全部性能目标完成。


## D 已整合范围与验证起点

C提交`273451c9`后干净工作区逐项校验9文件base／candidate以及C的11项上下文摘要，
只整合`D/after-dialog-source`，收据`D/integration-receipt.json`。独立源码复核
`review/D-after-dialog-review.md`确认70项保护成立；不是编译、GPU或实际窗口通过。
C非阻塞选择器／全部Fake回归、A启动和B字体故障门继续保留。

D1仅保存最后一份区域与外壳合成，强Arc键及精确Run／Owner／资源／挂载／顺序／边界／DPR／
完整图集版本防止错误命中，保留当前turn的动作／事件／IME／剪贴板，Stop和安装时清除。
外部Scene图像仍按当前registry绘制，移除图层也能标记最终输出变化。缓存不是第二份Widget或VM。
D2平台仅在完整语义源树、原生窗口title和scale相等且不要求full时，省去Mac转换／克隆／publish；
树构建和O(n)比较仍存在。可选hint缺省保持调用方行为，Cell当前仍保守请求；不虚称全AX成本消除。
字体恢复时将原forced AX发布移到原title／chrome恢复之后，避免根caption读到临时故障标题；
恢复资格、成功present前提、输入退休和故障清树不变。实际观察若触发新的full tree须披露自愈扰动。

D3只增加三个真实Runtime时钟／Delay／ready反例回归，不改生产调度、空闲策略或60／10Hz时钟。
空行为仍可能需要active_time推进，队列空也不能判定Delay或ready逻辑可睡眠；Idle低唤醒目标未实现。
D4 Normal构造不再创建两套未使用的debug管线，实际调试请求沿原DeviceResources和预算门懒建，
映射创建uniform且不追加submit；失败走原Host错误／延期，不假装切换成功或提前释放在途资源。
计划由专职tester执行19项新增CPU与3项显式ignored实际GPU，以及受影响调用方和Native／Wasm门；
实际启动／交互／内存／上传收益在同源正式包验收后另记，不以源码审查替代性能证据。

C2独立静态审计发现重复descriptor解析，课件成功路径静态codec可258→53、Scene／Prefab另9→2，
总共可少212次／5,683,945字节codec输入；这是CPU解析工作量，不是等额内存释放。
geometry／mip已共享，未发现每root整份56MB副本；Model metadata仍有深clone，迁移受现有
Versioned投影接口限制。`C/descriptor-reuse-cost-audit.md`记录最小后续迁移与未测收益，本轮未实施C2。


### D 自动门与保留的测试失败

首轮新增composition测试在两处误用不存在的CursorIcon::Text导致编译失败；只将该测试赋值和
断言改为现有非默认Grabbing，未改生产。随后10项实际9通过／1失败：空FontManager按正式API
返回成功空布局，不会如旧fixture预期锁存字体错误。改用B已有公开路径，以16px合法A预热，
max_glyphs=1后由shell实际绘B触发AtlasCapacity；保留失败不缓存，并新增恢复limits／消费错误后
真实字形成功才缓存、再严格Arc复用的回归。独立源码复核确认只有该测试变化，未弱化断言。
失败原件`D/logs/initial/`、`D/logs/cursor-fixture-fix/`保留。

修后失败单例1与完整composition10均实际通过，另Host hint2、Mac source-cache4与Runtime时钟3
均通过，新增CPU共19项。render UI默认14通过／8ignored；新debug lazy GPU另显式3通过／0ignored，
Apple M4／Metal，Normal／Wireframe／Overlay实际像素及line feature开／关分支均执行；
原满队列构造和retained translation两项GPU另显式通过。没有把默认ignored算作运行通过。
C5 Native5、C CPU候选4、Host完整71通过／7ignored（含原桥3及Bfont／title／AX），
Cell／Host／Player hosts／Editor Native all-targets与Wasm lib检查通过。
原件 `D/logs/independent/`、`D/logs/final-cpu-callers/`，格式后同源指纹 `D/checked-source.json`。
正式包与双cfg任务driver继续独立构建；此处不提前给GUI／性能通过结论。


用户随后确认所见异常来自EngineLesson／Cell独立应用。2026-10-19 17:01只读复查的唯一相关IPS
仍为16:07:13的旧PID56240，其Mach-O UUID与旧a277包精确匹配；最终2aa、driver及Editor没有
新增匹配报告。`C/latest-exit-triage.md`保留日志、UUID与退出时间线；无新报告不能证明不存在
用户所见的另一条异常，未采集的driver首轮退出码仍记未知。D实际包将继续记录精确PID／UUID／
正常退出与新增报告，以免把旧通知误认作新包或把无报告当作没有缺陷。


### D 正式包、前台样本与退出阻塞

首版D正式包62,379,986字节，main
`1d68e0394b5185f30bb566c6f33917213f840e7341cca63a65518846a0ff8840`，Mach-O UUID
`BBDBFEDD-DD24-3336-9507-17A895FE912F`；严格签名、inspect／verify通过，内嵌课件仍为fe183…。
Editor QA Debug427,881,112字节，main `8d324b08b53b4e7d3a930bea0df7f952aaa2a9c747fc1b4455fe00afb5ce32d1`，
严格签名通过，仅作调用方包，不能与正式Editor发行体积混比。源与包原件见`D/checked-source.json`及
`D/cell-artifact.json`、`D/editor-artifact.json`。

首次正式进程61919第5秒是前台，15／60秒却为Chrome；该轮784,401,944字节只算混合／后台数据，
不进入前台收益或900MB验收。用户提供桌面时间后，新PID62289在5／15／60秒均为前台，固定360°、
1280×832／2×、诊断关闭，footprint分别917,194,240／928,843,264／913,573,376字节，峰值929,056,256。
60秒互斥Dirty分类为Malloc四类539,525,120、图形三类346,226,688、其它27,821,568字节。
比旧C a277样本少1,556,480字节，图形分类相同；单轮差异不归为D优化收益。

D三点的Swapped列为358,825,984／361,398,272／368,705,536字节，显著高于旧C；该列单独报告，
不与footprint相加或相减来推算live heap。进程压缩字节未知；系统compressor与pressure数据只属全系统，
不能推断本进程I/O或卡顿因果。严格900MB目标仍未过。有效样本见`D/foreground-performance.json`，
独立逐行复核见`D/performance-attribution-review.md`；尚无D短上传trace，不声称GPU上传减少。

65秒后的播放／暂停／恢复操作与截图保留。随后验收脚本复用旧菜单栏横坐标，按167×58外形把实际
“暂停／继续”的运行菜单误认为文件菜单，**Stop、Open和AsyncSheet均未实际投递**。
该脚本错误不能写为产品Stop/Open失败或通过。菜单截图116×116 pixels，缺少截图命令与同刻bounds，
不从不同时刻的几何差异推断窗口ID重用；源证据见`D/menu-tracking-triage.md`。

退出行为另有真实未闭合项：普通AppleEvent Quit超时，一次Escape未证明解除菜单，之后精确PID
NSRunningApplication.terminate请求返回true，10秒后仍存活。三次sample都有NSMenuTrackingSession，
但在drawable等待和正常mach_msg等待间变化，不能称永久GPU死锁。保留最后堆栈后，仅以SIGTERM
清理这个已核对路径／SHA／UUID的只读测试进程，实际退出码**−15 / forced_cleanup**，不计正常退出0。
本任务main／Helpers和caffeinate均已清理。`D/exit-matrix.json`、`D/checkpoint.json`与
`D/gui/foreground-final/forced-cleanup.json`保留完整事实；D未完成、尚未提交。

只读退出审计发现共享Host尚未在主窗Destroyed／LoopExiting提前退休所持macOS菜单，muda现有Drop
已提供取消tracking能力；两类退出的事件顺序不同，仅LoopExiting接点不充分。候选需同时保护primary／
aux窗口边界并防迟到菜单重装。此为待验证的窄修复方向，若退出事件尚未交付，接点也不会触发；
须以低频生命周期回执和真实Quit0确认，不能仅凭源码推断根因已解决。


### D 菜单退休候选与自动验证

按`D/exit-lifecycle-audit.md`和独立`review/D-menu-exit-review.md`，严格整合两文件窄修复：
单窗main／多窗primary收到真实Destroyed以及全局LoopExiting时，先关闭菜单安装资格，再take／drop
现有muda owner，复用锁定muda 0.19.3现有取消tracking。辅助窗Destroyed保留主菜单；两处Resumed和
两处AboutToWait安装／刷新经过同一退休门。关闭guard、项目确认、C5选择器、A/B/D关键函数保持，
没有新增FFI、dispatcher或第三方升级。低频`cell_host_trace`记录收到事件、取出owner和Drop返回，
仍须实际进程退出码0确认，不把日志当作退出成功。

新增退休策略3项实际通过；Host完整74通过／7ignored，Cell C5原5项与四调用方Native／Wasm检查通过。
Renderer算法未改，没有重复执行D已通过的GPU矩阵。源指纹`D/menu-exit-checked-source.json`，
命令及原始结果`D/logs/menu-exit/gates.json`，整合收据`D/menu-exit-integration-receipt.json`。

新D正式Cell包62,380,030字节，main
`cfa7b39798a18b06853913691f8cadab0e245013a25a84e485bec2c8c0baa669`，UUID
`0EBD99E1-90E3-3812-9FAB-62CD7D996C38`，严格签名及inspect／verify通过。
新Editor QA427,883,140字节，main `49d44d399c58c4d65865a48ea206b805915db0135aec7acfb2e79b1b325e0293`，
严格签名通过。旧包及失败记录保留；前节913,573,376字节仍绑定旧1d68包，不能改名为这份新包的重测。

修正后的专项harness按当轮AX精确标签／role／bounds定位，再核真实popup语义，不按菜单栏横坐标、
行号或弹窗尺寸猜身份。截图同时保存命令／ID／时间／尺寸与当刻窗口事实。只展开运行菜单、不选择
业务条目，发送一次精确PID普通退出请求，以单一monotonic deadline限制收尾总预算30秒。
脚本及正式包均准备就绪后才安排桌面时间；真实退出回归尚待完成，D仍未提交。


### D 菜单退出实测与平台对照准备

新包PID66812普通退出实际0，Destroyed／owner取出／Drop／LoopExiting回执完整；但原生标签查询
3秒超时，任何菜单点击前已停止，该轮仅证明未展开菜单的普通退出，不能计菜单专项通过。
随后PID67076根据当轮截图与2×scale确认“运行”，实际点击221,11，新popup3524清楚显示
“暂停／继续”，已正确展开且未选条目。普通NSRunningApplication退出请求返回true后，仍未退出，
也没有任何native_menu_exit回执；采样后仅清理确切自有进程，实际−15。该手工分步路径在请求后
61.13秒才清理，超出约定30秒，作为测试控制器失守保留，不能写为达标。
原件 `D/gui/menu-exit-final-01/receipt.json`、`D/gui/menu-exit-visual-01/`及`D/menu-exit-checkpoint.json`。

这组结果说明菜单退休接点尚未触发，不能推断已经观察到Drop取消失败，也不能仅据此判定Cell缺陷。
Apple官方terminate合同仅说明请求成功发送，RunLoop文档说明不同mode的source可能延期，尚未得到
针对本情境“一定即时”或“一定延期”的保证。官方依据与判读范围记录于`D/menu-tracking-platform-review.md`。
产品侧不再叠加未证实修复，先准备纯AppKit对照，分别比较普通请求、菜单取消后原请求和原生CmdQ。

任务专用纯AppKit probe不含Cell／winit／muda／显式Metal，标准NSApplication.run／NSMenu／terminate:，
delegate及tracking回调只记日志；无内置timer、cancel或退出IPC。首次Swift actor入口编译失败后，
仅改标准@main／@MainActor同步入口并用withExtendedLifetime持有weak delegate，加入-parse-as-library；
编译与签名通过，exe SHA `b8f6c3ebe5376c582a08a16c8960cf40900c0db91ae2a4ab1f41d0651d62c846`，尚未运行。

新的task-only控制器在Popen前启动独立不可重置的全程30秒watchdog，产品信号优先于日志／AX／UUID；
视觉等待、EOF和所有命令都在同一预算内。4项真实后台自测覆盖sleep child、阻塞命令、EOF、阻塞logger，
全部通过。定向CG Escape／CmdQ固定postToPid到已校验目标，避免产品退出后按键落到新的前台；
键鼠平衡短批保护与0.75秒准入保留。工具只证明事件投递，消费／菜单关闭／原生终止／进程退出分列。
源与审查见`D/exit-controls/`、`review/D-exit-controls-review.md`；最终工具exe
`f8891447f388e54c368dbc4bef640b7ddd7e5a615aa70e48682ae60333860be7`编译通过，旧global键版本归档且未运行。
当前工具、对照包与固定矩阵均已准备好，等待桌面对照；没有测试App、Helpers或保活进程残留，D仍未提交。

后续实际对照未取得产品结论：AppKit PID70402因工具把activation-policy请求返回值作为失败依据，
在GUI前退出78；现已改为核对实际policy后置状态，重新编译、签名通过，main
`468a3967590caf5be135f7f597f05bda4d105e806f6f0b4c54b27d1adb2ad8d5`。
Cell PID70530在等待第一次菜单栏视觉判断时达到控制器截止；没有任何菜单、键鼠或普通退出操作。
watchdog发出SIGTERM时原回执退出码为null，随后只读确认进程消失；不补写正常退出或菜单失败。
原始归档为`D/gui/exit-controls/three-minute-checkpoint.json`。

用户明确要求直接使用computer use验收。暂停扩展任务专用OCR方案，草案保留但未编译、测试，
不能作为ready工具或产品交付。后续由独立测试agent直接观察和操作实际菜单，命令行负责启动内嵌课件、
记录退出与崩溃证据；不再把模型读取截图的等待时间计作产品退出耗时。上述两轮无效对照不计通过，
D仍待实际退出验证及最终提交。

### D 直接computer use验证结果

独立测试agent直接使用computer use，CLI只负责启动精确应用包和收集证据，无文件选择器、OCR或旧
stdin控制器。AppKit PID71631实际CmdQ退出0，但tracking结束早于按键，不能计菜单展开时退出。
新PID71877在同一次CUA调用内读取菜单、点击“运行对照”、确认AX条目“暂停／继续”后立即CmdQ，
调用0.506秒，ShouldTerminate／WillTerminate及真实退出0均确认；该进程日志未出现tracking通知，
因此保留“AX菜单状态确认、原生tracking通知未确认”的限制。

正式Cell cfa7包PID72052的CUA调用在30.0207秒后返回`js execution timed out; kernel reset`，
没有返回AX、截图或操作回执，无法确认展开菜单或按键送达。该轮不能作为菜单专项通过，亦不能
仅凭工具超时判定Cell假死。随后1秒进程采样中681个主线程样本有542个处于nextDrawable等待，
也存在其它执行路径；不据此推断永久GPU死锁。

保留采样后，向精确自有Cell进程发送普通退出请求作收尾，确认Destroyed、菜单owner Drop、
LoopExiting以及真实退出码0。这一退出结果与未确认的CUA CmdQ操作分列。三个PID均无新增IPS，
本轮测试应用与固定Helpers无残留。原件见`D/cua-exit-receipt.json`及`D/gui/cua-*/`。
没有复现新的崩溃，但Cell菜单展开时的实际CmdQ验收尚未完成；D仍未提交。

### D 界面读取分步定位

继续使用同一正式cfa7包，将CUA连接、界面树读取、截图与输入拆为独立调用。在确认为前台的
PID72932、1280×832主窗上，`getApp`独立10.153秒成功返回完整课件AX，独立截图2.152秒成功，
显示发动机、中文说明和实际控件。旧30.0207秒是整个复合工具调用的截止，不能等价为某一AX属性
或GPU acquire连续阻塞30秒。当时考虑过多步骤累计成本，后续60秒结果见下；具体步骤须独立计时。

只读源码审计未见初树等待GPU、跨GPU等待持有AX锁或D1/D2漏发：Activation发原proxy wake后直接
clone缓存初树，首次/full请求强制绕过等值缓存，Native语义hint独立于mesh命中；AccessKit更新返回
后才raise事件。保留主线程呈现会影响查询服务的可能，但不据短sample修改渲染或另建退出协议。
原件见`D/interface-timeout-audit/source-audit.md`与`D/gui/cua-stepwise-01/`；后续实际门禁仍须单独确认。

独立`getAXState`随后10.893秒完整返回课件与菜单。将刷新、菜单操作和确认合在60秒CUA调用仍于
60.0228秒超时，未返回中间回执，故不能只归因旧30秒预算。超时后前台为ChatGPT PID1222，Cell无
可见popup，sample无NSMenuTracking；调用中究竟哪一步未完成、前台何时改变仍未知。不反复重放，
也不据此修改生产AX或渲染协议。官方/锁定源码核对还确认Cell custom Quit经muda原生key equivalent
与winit common-mode proxy进入Host，纯AppKit同步terminate:对照不覆盖这条额外路径；详见
`D/interface-timeout-audit/custom-menu-key-equivalent.md`。

### D 原生菜单展开后退出通过

使用同一正式cfa7包新进程PID73744，保持原helper的精确PID／路径／前台检查：当轮顶部截图确认
“运行”位置，原生点击后实际出现新popup3788，先保存当刻截图，再在同一本地顺序内发送定向CmdQ。
截图清楚显示“暂停／继续”，主控已独立复核。局部点击、取证和按键全过程0.736秒；不是从进程启动
计的启动或退出延迟指标。Host明确收到`native_menu command=cell.host.quit`，随后Destroyed、
owner Drop、LoopExiting完整，Popen真实退出0，无强制清理。原件见`D/gui/native-cmdq-01/`。

这个用例闭合的是实际菜单展开、原生按键消费与进程正常退出；输入来自已审的定向CGEvent helper，
不标记为CUA按键通过，也不声称所有菜单/平台/长时间运行都已覆盖。此前普通退出延迟和CUA失败
原件保留，不改写为通过。当前没有依据继续叠加生产退出补丁，后续完成同源性能与调用方收尾。

### D 同条件暖态输出与工作量复核

Cfinal2aa进程73944与Dfinalcfa7进程73970分别运行8秒，均使用同一课件、初始0°、1280×832／2×、
实际前台和相同host trace配置，无业务操作或并行构建，正常退出均0。终点PNG的SHA256完全相同
（`bf6763c3b402b034488acb2b68d8222e8b59e554bedded1a2a41b799a9125f4d`），主控复核画面完整。

取各自launch UTC后半开区间[3,7)秒，现有UI update阶段统计如下，P50/P95为nearest-rank：

| 指标 | Cfinal | Dfinal |
| --- | ---: | ---: |
| UI update样本 | 152 | 151 |
| UI阶段平均 | 4.407164 ms | 4.247417 ms |
| UI阶段P50 | 4.512 ms | 4.390 ms |
| UI阶段P95 | 5.161 ms | 5.095 ms |
| UI阶段最大 | 5.944 ms | 5.270 ms |
| 重复AX published日志 | 152 | 0 |
| UI mesh／atlas上传 | 0／0 B | 0／0 B |
| redraw／advance／成功present | 各152次 | 各152次 |

D进入暖态前已发布53节点的真实AX树，省去的是未变化的重复转换／发布；完整语义源仍构建和比较。
两版暖态UI上传都已为0，不能声称D进一步减少上传；呈现与时钟仍照常，不能声称减少唤醒。
UI均值仅观察少0.159747毫秒，单对诊断开启样本且输入非零行分布43／11不同，不作普遍性能增益
或启动／输入／全帧P95结论。原件及逐行复核见`D/trace-comparison-review.md`和两份`trace-compare-*`。

### D 最终正式包默认配置内存

新进程74090直接启动正式cfa7应用，`RUST_LOG=warn`，没有并行构建或trace；5／15／60秒均为
实际前台、1280×832／2×、固定360°。主控复核60秒截图，做功说明、模型和火焰正常。下列Dirty
分组互斥且精确闭合，Graphics3是OS图形类别，并非独立显存精确账单；Swapped单独保留：

| 时点 | Footprint | Malloc4 | Graphics3 | 其他Dirty | Swapped列 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 5秒 | 916,473,368 B | 538,935,296 B | 346,128,384 B | 31,409,688 B | 357,924,864 B |
| 15秒 | 928,253,488 B | 539,279,360 B | 346,128,384 B | 42,845,744 B | 370,343,936 B |
| 60秒 | 929,105,456 B | 539,443,200 B | 346,193,920 B | 43,468,336 B | 370,589,696 B |

已观测峰值961,218,096字节；60秒比900MB争取值高29,105,456字节，目标未过。与旧C a277单点
相比总量高13,975,600字节，主要差在非graphics Owned类别增加15,859,712字节；该OS类别无对象
归属，不能命名为D新增池、泄漏或确定回归。对Bfinal总量低2,850,768字节也不构成D省内存的因果
证据。Swapped、全系统压力及压缩状态与旧基线有差异，不与footprint相加减或推断进程I/O因果。
原件见`D/gui/final-memory/`，逐类复核见`D/final-memory-review.md`。

60秒采样后的控制前发现前台变为ChatGPT、窗口尺寸变化，守卫拒投旧坐标，未盲点。按当前新鲜
截图和实际1024×717窗口完成Play、Pause、Resume：360°开始播放、480°暂停且一秒后仍480°，
继续后540°及排气说明／模型变化。此后续交互与此前固定尺寸的默认配置采样分列。

### D 最终Editor调用方

同源Editor QA main `49d44d399c58c4d65865a48ea206b805915db0135aec7acfb2e79b1b325e0293`
进程74990实际打开独立`D/qa/MinimalUI.cell`工作台，用户态隔离在任务目录，发送标准CmdS请求后
普通退出，Popen真实0；新进程75122用同一QA项目／隔离用户态重开，工作台可见并再次退出0。
保留两次工作台截图和launch回执，见`D/gui/final-editor-caller/`及`final-editor-caller-reopen/`。
这次只作为共享Host／AX／正常渲染的调用方窗口与重开检查，不把按键注入等价为新的作者事务回执，
也不把Debug QA包计作正式Editor体积或性能。原EngineLesson作者工程未打开或写入。

### D 文件面板与同窗重开收尾

早先默认关闭诊断的文件点击／快捷键只证明了投递，未确认消费，不作为Loader失败或通过。
新短诊断进程75191明确收到`native_menu command=open`，随后`native_open_dialog created`
记录显式父窗口和代次2。Stop命令也被Host消费，画面回到空壳；实际取消按钮之后记录
`completed selected=false admitted=false controller_generation=3`，旧面板结果没有重启已停止的Run。

第二次Open以代次3创建面板。路径输入过程中出现工具丢字符，未当作加载失败；改用原生面板
标准AXValue一次设置完整路径并精确读回，正常确认后记录`selected=true admitted=true`。
同一进程stdout第二次出现同一发布内容`blob:b0f056185cdbb2cd32b06574209ed45610db7a31d13c9502778e5efdb6c5b8ef`
的`CELL_LOADED`，实际截图恢复0°、进气说明及模型。同窗Stop／旧结果废弃／有效重开闭合。
原件见`D/gui/final-lifecycle-trace/`；路径输入失败和拒投原件保留，没有把注入返回当作加载成功。

本阶段交付的是无变化投影复用、正常模式调试管线按需创建及菜单生命周期补齐。实际回归和同源
对照已完成，900MB、减少模拟／呈现唤醒、完整启动／输入P95和CUA复合读取路径仍是明确限制，
不因阶段验收而写为已达标。独立逻辑时钟、字体后端替换和未实施的descriptor复用继续按原方案
后续评估；本次不迁移格式、不降画质，也不为工具失败叠加未证实的生产补丁。

## E 发布完成后的保存窗口交接

D以`4197cfaa`提交，最终tree `1cc499da50107078744b509b060e5d8bf4a71d6b`；最终fmt、docs、
worktree/index diff检查通过，18项冻结源码全部匹配，12个暂存文件与实际验证源一致。最终实际
进程73744／74090／74990／75122／75191均真实退出0，App／Helpers无残留，限时保活已结束；
原QA52文件未变，正常session新增文件单列。原件见`D/final-index-gates.json`、
`D/final-actual-matrix.json`、`D/final-performance.json`和`D/final-cleanup.json`。

在干净D提交上严格核对E候选五文件：四个既有文件preimage精确相同、新测试文件不存在，全部
candidate SHA匹配后才复制，保留原始备份，收据`E/integration-receipt.json`。生产改动只把原两类
导出结果take→picker交接移到正常`process_frame`最后一次`poll_async`之后，沿用原优先级、busy门、
发布器、精确Runtime Project／Session检查及原文件IO回执；不增加waker、计时器、Command或状态机。
测试选择路径／取消和任务完成观察均仅cfg(test)接入，后续仍须真实保存面板和实际发布字节验证。

环境检查及受跟踪LFS实体检查通过。新增发布交接3项、原saved-run导出4项（含同ProjectId换Session）
和原picker／原子写入4项均实际通过；Native `cell_editor --all-targets`与Wasm库检查通过。
命令及原始日志见`E/automatic-gates.json`，未将编译完成或零匹配filter计作测试通过。
Wasm检查只代表静态平台兼容，不代表浏览器运行验收。

实际发布使用原EngineLesson作者工程的任务副本；复制时1265文件逐个SHA一致，原工程不直接打开，
QA和用户态均位于E目录。正式Release Editor独立打包，保留D程序包；面板自然出现的观察在一次发布
触发后只读CG窗口／像素，不用额外输入、Bridge查询或AX激活刺激下一帧，以免掩盖交接时序。

正式Release Editor构建／打包成功，程序包92,130,290字节，main
`933bc7b17ee9939b534d1b37b594a2253435b57e52787b74ea15b3155900e977`，helper仍为固定
`167e4c3df970dd5f9f8ff1f95c60879183fd588d64b1989f4bb2139acb75830d`，详见
`E/editor-artifact.json`。严格deep签名通过；这份Release包与D的Debug QA包
用途／配方不同，不能混比体积。源码输入2465项由`E/package-input-source.json`冻结并复核一致。

实际Editor进程77436在EngineLesson副本上先后两次触发正式`file.export-saved-native-run`。
每次触发后均没有追加空白点击、按键、Bridge或AX查询，保存面板自然可见。首次被动观察只按
Editor PID筛CG窗口，漏掉系统原生面板；主窗截图也不包含它。整屏截图明确显示“保存已发布项目”，
sample主线程位于NSSavePanel.runModal，两者相互印证，不把过滤漏检或30秒观察预算当作产品弹框
延迟。之后才做面板输入：第一次取消并回到工作台，第二次标准AX设置目录／文件名并精确读回后保存。
原文件IO回执显示“.cellapp 已发布项目已保存，可使用Cell运行器打开”。最终Editor真实退出0。

产物`E/published/EngineLesson.cellapp`为8,792,376字节，SHA256
`fe183b163ac39562540ec18c53fa714c63dd2bf39dda04a45c994b4517ddc0f3`，与此前已验收课件逐字节
相同，内容仍为b0f…。正式Cell cfa7的`--inspect`／`--verify`均0。E未修改播放器或下层发布／运行
格式，直接用同一正式Cell、显式指定新文件路径运行：新进程77961实际加载该文件，完整显示模型／
中文，首击定位360°，播放、476°暂停且一秒后保持、继续到530°并改变模型，正常退出0。
主控复核了保存面板、360°及继续画面；本轮未追加人工听声确认，原音频载荷与此前课件完全相同。

实际矩阵见`E/final-actual-matrix.json`，新文件与校验见`E/published-artifact.json`。
原作者工程1265文件及QA既有1265文件post-SHA均未变，QA仅新增两个正常session文件。Editor包7文件
封印及strict签名复核通过；最终App／Helpers无残留，任务保活已清理，无新增匹配崩溃报告，见
`E/final-cleanup.json`。E不新增另一套发布器或会话权威，仍沿原Project Command／Session与发布链路。

本轮完成macOS Native当前实现边界；Wasm只完成编译检查，浏览器及其他桌面实机不在本轮通过项。
900MB、低唤醒、完整启动／输入P95和CUA复合查询限制仍以D的记录为准。Editor原有同步文件面板
未整体迁移，不将本次正常取消／保存／退出扩写为所有模态退出组合都已覆盖。
