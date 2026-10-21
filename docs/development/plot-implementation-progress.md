# 通用 Plot 与蓝图教案实施记录

用户于2026-10-21批准 [五阶段设计](../architecture/blueprint-plot-design.md)。
工作分支 `codex/eui-plot`，实施基线main `4c30430e`。P1阶段提交 `84aba7a9`，P2阶段提交 `33a2acf0`，P3阶段提交 `1bac0add`，P4阶段提交 `4c776e77`。测试与Computer Use使用GPT-6.1 sol / low。
每阶段完成测试、实际运行、文档同步后单独提交；不以Showcase代替正式作品/发布验收。

| 阶段 | 当前状态 | 交付/剩余门禁 |
| --- | --- | --- |
| P1 独立Plot与采样 | R2验收完成，阶段提交 | 独立Native与Chrome Showcase实际通过；测试、精确构建、签名及文档已留证 |
| P2 蓝图数学与有界求值 | 数值验收完成，阶段提交 | Native、原始Wasm与Chrome四函数20点；预算/取消及回归通过 |
| P3 正式作者控件与绑定 | 作者闭环验收完成，阶段提交 | 正式Palette/Inspector、草稿取消、一次确认Undo/Redo、保存和进程冷开通过 |
| P4 运行联动 | Native/Web验收完成，阶段提交 | 同一正式项目双profile发布、UI→蓝图→Plot/公式、scope/取消/快照回归通过 |
| P5 教案与完整验收 | Native/Web及教师闭环验收完成 | 正式可编辑教案、两课时指南、通用gallery及Showcase；本轮限制见下文 |

## P1 实施范围

math::plot的请求/响应式FunctionSampler不持有函数、Widget或VM；消费者自行执行所请求x。
Plot直接使用EUI绘图与字体，默认自主视图，也支持外部受控；Rust函数仅在统一帧更新中采样。
独立示例plot_demo与Showcase函数绘图页覆盖sin、exp、倒数、对数、平方根、分段和点列。
公共Input pinch新增有序UI输入与EUI Zoom语义，Plot不监听DOM或平台事件。

验证生成物：`/Volumes/App/codex/cell-plot/p1/`。新测试包括采样误差/预算/间断、
有限几何、视图原子校验、轴策略/等比例、受控接受、更新阶段求值与idle、源替换代际。

### 自动化与构建（已取得）

- 既有math/components全套430项用例通过；首次doc阶段遇临时制品引用错误，随后仅复验doc，6项通过。
- 最终新Plot集成9项、采样7项通过，包含连续受控resize等待宿主接受、极端坐标与极小视口裁剪。
- Input pinch和EUI Zoom路由5项通过，包含指针目标/嵌套位移/阻塞overlay。
- Showcase原全套42通过、1忽略，新Plot用例首次fixture未走Host resize而失败；修fixture后独立重跑1项通过。
  最终覆盖43通过、0失败、1忽略，不把原失败命令改写成exit0，也不重复已通过的42项。
- wasm检查（math/input/eui/components/Showcase）、依赖图检查和文档检查通过。
- Cargo.lock仅增加本地plot_demo工作包，无三方版本升级；独立示例依赖树无Blueprint VM、Player、Project。
- Native两个最终Release包及严格签名校验通过；构建后再对当前源码做增量确认，确保包含最后边界修复。
- Web最终串行构建通过，HTTP200只证明服务可达，不代替Chrome实际显示。

原始命令、准确计数、资源指纹与构建指纹见生成物`logs/automated-results.json`及同目录日志。
本工作树全库环境检查仍报告944项无关LFS资源未实体化；本次所需9项字体/fixture已经校验，
没有将全库环境检查记为通过。

### 精确候选与待完成门

- `/Volumes/App/codex/cell-plot/p1/Cell Plot P1 Standalone.app`
- `/Volumes/App/codex/cell-plot/p1/Cell Plot P1 Showcase.app`
- Web本地服务：`http://127.0.0.1:8773/`，页面入口“函数绘图”。

Computer Use首次打开独立包时返回Mac锁屏且自动解锁失败；已请求用户手动解锁。
用户随后明确回复已解锁，GPT-6.1 sol / low继续实际操作。点列与X/Y轴锁、锁定、Fit已实际验证；
切换函数却持续停留Sampling空图，范围InputNumber也不可见，因此旧候选未通过。
已定位Scene render-only刷新清dirty后未登记新分帧任务，后续idle/动画更新不能推进采样；
修复通过纯needs_frame收集重建active registry，不在render执行函数。独立示例输入框补显式高度。
对应回归、精确P1源码重新构建与Computer Use复验均已完成，结果如下。
不以构建、HTTP200或静态源码代替实际运行证据。


### R2 验收完成

新增3项回归分别通过：render后登记新分帧工作（含其他动画仍活动）、四个范围框真实高度、
Showcase空闲后切exp/倒数由实际Host帧循环自行完成并停止。EUI lib全量693项通过、1项忽略。
R2从仅含P1的Git tree `f1185a536ffbf126eb5f948d4049a01f83695a96` 导出构建，
16项关键源码SHA及9项必需资源实体一致；Native两包、严格签名、Web、scoped fmt和docs846通过。

GPT-6.1 sol / low实际操作独立Native与Chrome R2，七种源均有正确有限几何；
有效/非法范围、Fit/复位、轴锁、等比例、拖动后重采样及键盘导航通过。
Chrome的1710×952和1180×720布局、外部父滚动与Plot内部滚轮消费分别验证。
图与AX归档 `logs/computer-use-r2.json` 和 `screenshots/r2-*`，原失败候选和日志保留。

工具未提供pinch手势；Native拖角缩窗未成功，均不记通过。
Native Showcase自动化绑定超时，仅确认进程存在，不记实操通过；本阶段Showcase实操由Chrome覆盖。
空闲停帧以自动化needs_frame证据为准，静止截图不单独证明停帧。

## P2 自动化与数值运行记录

新增通用数学库、输入确定性资格和Runtime NumericBatch；不把这部分当作Plot生产绑定，
正式UI绑定与typed Host联动仍属P3/P4。Runtime对外函数句柄只弱持有准备代码，
每批共享步数与内存预算，完成结果单独保留、按job消费，不依赖有损完成诊断窗口。

### 已取得的验证

- `cargo check --locked -p blueprint -p cell_runtime -p blueprint_compiler -p cell_player --features cell_player/functions`通过。
- Blueprint资格3项通过：精确有限参数、签名/隐式状态拒绝、递归拒绝与错误源身份。
- Runtime批次6项通过：参数快照、完成诊断窗口实际溢出后结果可靠、单次消费、累计步数、
  取消与其他job独立、短/长job公平及全局frame steps、共享tick分配窗、超大Vec capacity拒绝、
  保留外部句柄时close/stop仍释放准备代码。
- Runtime现有库测试273项通过；没有用新批次测试替代旧运行调度/生命周期回归。
- Player数学与真实作者VM6项通过：弧度/指数/取整、严格业务错误与Try有限占位/valid、
  原作者数学节点错误身份，以及非标量库函数不能取得数值资格。
- Math采样10项通过，包含既有单点请求及新增波次：平滑/间断、未提交幂等、零请求、
  单波次256上限、剩余预算和受限完成；没有要求有限预算下DFS与批处理得到相同曲线。

[独立QA例](../../player/examples/numeric_plot_probe.rs)通过真实BlueprintDefinition、
Compiler、Runtime和现有builtin dispatch计算sin、exp、安全倒数及Branch分段函数。
Native `cargo run --locked -p cell_player --features functions --example numeric_plot_probe`
已执行成功，输出4个作者图的20个有限样本；倒数零点为有限占位和valid=false，
分段函数零点正确取正分支。步数Budget与取消检查均通过，编译前后作者定义字节保持相等。
QA文本JSON只用于诊断展示，不是正式控件或Host协议。

### 限制与生成物

P2生成物位于`/Volumes/App/codex/cell-plot/p2/`，Native实际结果在`logs/native-results.json`。
早期QA fixture违反单Return作者合同，随后改为Branch加调用私有Local；又显式将比较常数设为0，
修正Float默认值1带来的错误阈值。最终预期断言未降低，Native与6项Player测试复验通过。
Wasm QA例及math/Blueprint/Runtime/Compiler/Player库的`--locked`检查均已通过。
原始零参`probe_run`、`probe_result_ptr`、`probe_result_len`导出与wasm-bindgen loader已构建；
Node v24.19.0在没有DOM shim的环境中实际运行Rust/Wasm VM成功，4个作者图的20个样本
与Native有效标记逐项相同，y最大绝对差`4.440892098500626e-16`，低于`1e-12`容限。
Wasm的Budget和取消检查同样通过；证据分别为`logs/wasm-results.json`、
`logs/native-wasm-comparison.json`及`logs/probe-artifacts.json`。
QA页由`http://127.0.0.1:8775/`提供，浏览器按钮调用同一真实Wasm导出。
用户解锁后，Computer Use已在Chrome实际点击QA按钮：4个函数20点、Budget及取消检查均通过。
原始浏览器读取与截图归档在`logs/chrome-computer-use.json`和
`screenshots/chrome-qa-complete.jpg`，主代理已复核截图。
Chrome结论只覆盖该真实Wasm数值诊断页；不冒充P4 Plot生产联动、正式作品或完整WebUI验收。
上述CPU/逻辑预算数据不等于GPU或端到端性能达标。
P1暂存源码不混入工作区P2批次采样；P3正在准备的UI schema/注册表变更不计为P2结果。


## P3 正式作者接入与验收

Plot保持custom descriptor，通过EUI纯作者属性校验和cell_ui_eui共享注册表进入正式作者路径。
新增UI-owned版本化曲线绑定，保存目标/系列/当前附件和稳定函数/端口/系数变量身份。
Inline声明校验与Shared授权来源解析复用现有路径；共享publish编译再检查真实编译闭包资格。
中立发行UI schema升到2，只携带绑定元数据，不存作者图或Runtime能力。

完整资源复制分别按UI与实际函数来源命名空间映射；有行为的局部剪贴板明确拒绝。
字号缓存保留绑定，非空绑定的Blueprint作者编辑先走完整reducer重验约束。
Inspector新增范围/轴策略与曲线源草稿，明确选择x/y/valid及系数映射后一次正式Command连接。
Shared函数签名目录由已授权Project Adapter投影，App通过正式单节点query_domain读取，
核对完整context、author cursor及单调token；确认时再次验证来源，不向前端复制函数图。
新增org.cell.plot名义标记库与11个Plot Host ABI声明；真正的Host后台实现属于P4。
编译器用同一ResolvedTypeContext解析名义Host端口，作者地址选择不授予运行权限。
四产品编译、SDK真实摘要核对、新增19项回归已通过；Core库235、Compiler4、UI9、UI Editor92、
Frontend186通过/1忽略。新增回归覆盖真实Project Command非空Diff、Undo/保存冷开、完整复制、
字号cold/warm保留、增量fallback、Inspector草稿、目录token以及typed作者→编译→发行codec。
8包wasm、依赖边、docs、fmt与diff检查通过。

实际SDK第一次核对发现手工推导摘要未计入typed ID序列化前缀，Core已采用SDK实际结果
`sha256:152d4b71347d10fa87e3ceffdee0fdf92e425cde87cea4683742e8065da6b7a4`，原断言复验通过。
首次失败以及测试fixture缺失输入、未保存Author来源被发行codec拒绝的日志均保留，没有降低门禁。

QA例最初把存储挂在.cell下，产生双.cell路径；同一错误存储的重开自洽没有证明正式Host能打开，
CUA从真实Editor启动发现HEAD missing。原失败项目保留，生成例改挂workspace根，新增正式
DesktopProjectSession ReadOnly打开与read_domain_document字节一致校验，以及HEAD路径断言。
新的`p3/qa/plot-author-r2.cell`已实际通过一次绑定事务、SaveAll、冷开和正式Desktop Host读取。
正式作者协议见[Plot绑定](../../ui/docs/plot-bindings.md)。
精确Native Debug Editor来自冻结树`ec517bb2bca593145fecc8894612e0842b719b59`，
包位于`p3/native/Cell Editor.app`，严格签名通过，签后可执行文件SHA-256为
`f0dbd23cfcb3b05855a88c655539319f78ce3c0fd8922e6b76684727de794d26`。
冻结后QA生成例补正存储路径并新增只读inspect入口，未改变已构建生产可执行输入。

GPT-6.1 sol / low实际通过Palette、真实Pure函数目录、x/y及系数映射、取消草稿不改历史、
一次确认新增绑定、一次Undo及Redo。修改X最小值-12和仅X平移后保存，文档重开保留；
退出旧PID8971后新PID9677冷开，新会话Undo/Redo禁用，仍保留2条绑定和配置。
正式DesktopProjectSession只读读取同一落盘作品，dirty=false、curves=2、x-min=-12、pan-axes=x。
原始46条CUA操作、19张截图/AX及10张关键图归档于`p3/logs/computer-use.json`和`screenshots/`，
冷开与签名日志位于`p3/logs/native-cold-reopen-*`。

Label字号GUI和Shared picker GUI未覆盖；字号cold/warm及Shared复制/目录身份已有自动化回归，
不把自动化当GUI实测。该阶段作者画布为空曲线预览，不记为P4真实VM采样通过；
8包Wasm检查通过，但未在Web作者编辑器重复P3交互。没有Release性能结论。


## P4 运行联动实施与当前证据

Player新增BlueprintCurveJob，复用原RunSession可靠NumericBatch和math采样规划，Widget不执行VM。
正式UI的Plot从冻结声明进入Controlled模式；Host维护配置、参数/视图代际、函数任务、
标记与轨迹。11项typed Host已有实际后端，多字段viewport_changed复用正式事件路由。
MathFormula运行文本setter先用既有有界parser验证，再原子更新模型与真实Widget。
完整协议与限制见[运行适配](../../player/docs/plot-runtime.md)。

第一轮GPT-6.1 sol / low真实采样6项与MathFormula原子写1项通过，hosts及ui_editor check通过。
默认12MiB累计计费和四曲线准入断言未放宽。sin完成177次求值/4波次/1770步，
retained_bytes=5335311，limited=false；倒数256次/8波次/3584步，
retained_bytes=9296896、limited=true、gap=1且没有跨极点连线。
计费数据不是RSS、GPU占用或端到端性能。日志位于`p4/logs/plot-sampling-*.log`。

Host定向6项已实测通过：真实SDK非空point+append名义标记、完整作用域与范围原子拒绝、
祖先隐藏释放任务、controlled pinch、双曲线参数代际及普通handler静止屏障。
真实SDK回归发现builtin入口仍只走scalar，已接入既有受限projection codec与SDK typed exact
适配器，并核对冻结代码自有名义来源；没有将Color/名义值降格为字符串或绕过VM接收校验。
带真实ordinary Blueprint、Slider/数字框/MathFormula及reset/nav按钮的正式QA作品
`p4/qa/plot-runtime-r4.cell`已由正式Command生成、保存并通过官方Desktop只读冷开。
原fixture签名、binding plan/slot、typed context和百分比单位错误均保留失败日志后修正，
没有放宽生产合同；早期未启用hosts的0-test命令不计通过。
### 精确发布与运行验收

生产候选tree为`1e1acbfcf10bb77540b430985bba96885d5bdfcb`，从`p4/source-final`导出构建，
31项改动输入与9项资源实体hash记录在`p4/logs/candidate-source.json`，没有混入P5多项式库。
正式CLI从`p4/qa/plot-runtime-r5.cell`的Saved main发布Native/Web，每包22928字节；
Native SHA为`88daaafd5cf89239dc2325737cc35938ff85fc0997bebf8e43c733ce621b0baf`，
Web SHA为`a79675a3088a9d93eceeac55c6e7567da34794ad2828cade15fe5162bf73e9af`。
QA bootstrap原缺project.view，正式publish正确拒绝；补权限后新生成r5，未手修原项目或HEAD。
只有QA generator、旧catalog测试计数和新增生命周期断言在supplement更新，生产候选不变，
例外hash记录于`p4/logs/qa-supplement-source.json`。

官方Native Debug包`p4/native/Cell Plot P4 Runtime.app`内嵌精确Native包，严格签名通过；
签后exe SHA为`66af9fd8df7477069168be3dfd081bdec36dd291c829cd4cd0124565d9f93c63`。
正式Cell Web runtime以web-dev构建，地址`http://127.0.0.1:8778/`加载精确Web包。
wasm-bindgen工具离线缺失曾使Trunk失败，补下载锁定0.2.128工具后成功，没有升级依赖。

GPT-6.1 sol / low实际在两端通过：系数正/负/0时公式、Slider、数字框和抛物线/水平线一致；
平移、仅X缩放、双轴、复位视图保持a=3、系数重置恢复a=1。
Chrome另通过1180×720/1600×1000布局和Stop清画布。主代理已查看负系数实际截图。
Native AX首次绑定内部耗819秒后恢复，未靠重绑或重复未知写入伪造通过。
原始图/AX与准确操作序列归档`p4/logs/computer-use.json`及`screenshots/`。
Native完整缩窗/捏合/键盘与嵌套滚动未重复覆盖，不将Chrome结论冒充Native这些用例通过。

最终四产品check、shared wasm hosts、fmt/docs/deps/diff均通过。
Player hosts全库102通过/26忽略（按原fixture固定实际helper并串行），Runtime273、UI9、
Frontend186通过/1忽略；增强close/stop后未开始任务永久terminal单项通过。
首次旧fixtures缺绑定plan/slot/名义context、旧catalog计数、原helper布局及默认并发retention冲突
的失败日志均保留，修fixture或按既有串行条件复验，没有更改生产预算或降低断言。
这些构建/回归与上述两端实际操作分别记账，没有端到端GPU/Release性能结论。


## P5 教案、通用函数示例与验收

新增独立纯数学 Polynomial2 与 org.cell.polynomial 内置库，提供三表达式转换、稳定实根、
顶点、公式和性质文本。Plot 仍不依赖多项式、Blueprint 或 Player；教案用普通蓝图组合这些能力。
正式教案生成例通过 Project Command、SaveAll 和正式 Desktop 只读冷开验证，不直接写作品正文。
学生页支持同一函数/独立探究、三表达式、严格非零/退化观察、范围与轴策略、性质隐藏、
按参数族分色的30秒顶点轨迹和两课时任务。通用页包含可调 sin/exp、ln、倒数与分段函数。
教师指南见[两课时教案](../../design/products/cell-parabola-lesson/teaching-guide.md)。

InputNumber 新增可选 roundtrip 格式，保留完整系数；修正固定 epsilon 忽略极小值和粘贴科学
计数法时删除 e/符号的问题。完整输入草稿有1024字节预算，非法和非有限值不确认。
Host 默认采样上限收紧为128次、误差1.5逻辑像素，遵守原12MiB累计预算，未通过增加内存
掩盖较大画布的预算失败；可信Rust独立Plot和显式采样job的配置保持调用方所有。

当前自动化由 GPT-6.1 sol / low 执行：math 新增7项、实际SDK多项式4项、正式r11发行包11项、
Host Plot6项、Showcase三表达式1项通过。EUI全库698通过/1忽略；四产品check、共享wasm、
fmt、docs（850文件）、依赖图和diff检查通过。正式包11项均显式执行，未将ignored默认跳过记为通过。
覆盖三式等价、系数同步、退化/取消/无实根、重根单标记、通用函数间断、范围事件、轨迹时钟、
60次快速输入和混合确认。日志保存在 `/Volumes/App/codex/cell-plot/p5/`。
环境报告命令exit0，但仍有944/953项无关LFS未实体化；所需9项已校验，不能称全库环境通过。

最终r11 Debug Native无窗口CPU参数到Ready测量50轮，P50=50.458166ms、P95=54.2275ms，
每轮123次函数求值，单次drive最大2046 VM步。设计建议P95≤50ms尚未达到；
此数据不含GPU呈现或实际屏幕响应，也不是RSS。性能测量完成不等于目标达成。
精确候选构建和本轮Native/Web、教师保存冷开已完成；实际证据与限制见下文。


### 候选、布局回归与发布

初始冻结tree `4b6eefa1a48e88aab4818ee251c1fe13da0745b3`从`p5/source-final`构建；
34项改动源码和9项LFS实体hash见`p5/logs/candidate-source.json`。
实际r9窗口发现参数栏横向溢出、固定高度HBox被默认上下padding挤压；
正式Host回归在1180×720复现范围数字框高度仅12px，原失败日志保留。
教案配方显式声明容器padding/纵向滚动，增加可见范围字段说明，重新走Command生成与双profile发布。
这些补充只改变example配方/测试/文档，所有生产二进制输入仍与冻结tree相同；
差异hash单独存于`candidate-supplement-r10.json`及`candidate-supplement-r11.json`。
没有修改原manifest冒充初始候选，也没有用手写JSON替代正式作者路径。

最终作品`p5/lesson/Parabola-r11.cell`经SaveAll、原Session冷开和正式Desktop只读字节相等验证；
正式Native/Web发行包为`p5/releases/dev-r11-{native,web}.cellapp`。
官方Native包`p5/native/Cell Plot P5 R11 Lesson.app`内嵌精确Native发行包；
`p5/native/Cell Editor.app`指向独立教师QA副本`Parabola-teacher-qa-r11.cell`，保留原始教案。
独立Native Showcase为`p5/native/Cell Plot P5 Showcase.app`。
三个Native包严格签名验证通过，最终hash见`p5/logs/final-r11-artifact-hashes.json`。
Web运行器与Showcase分别在本机8780/8781端口，HTTP可达只计服务启动，不计浏览器验收。

布局回归实际等待普通任务/事件静止，断言公式已从短表达式变成长表达式后比较边界；
两尺寸下四范围输入高至少28px、系数数字横向在栏内、字段说明可见，标题/按钮/Plot不因公式变宽。
增强断言通过后未重复扩大全库测试；r11的全部11项正式包测试与单独CPU测量均重新执行。


### 首轮实际操作与解锁前记录

以下为解锁前状态快照；后续门禁的最终结果以本节末尾“解锁后的最终验收”为准。

GPT-6.1 sol / low在Native r9/r10实际通过默认三式、性质、正负系数、1e-12科学计数、
严格a=0拒绝、观察退化、重根单标记、手动范围/平移/轴策略/复位保持系数、顶点轨迹与清除。
r9实际暴露的布局失败保留；r10截图确认三形式/系数数字/范围不再被裁或挤压。
r9 Native画廊5函数均显示，a=2/b=0.5实际改变sin与exp；ln/倒数/step没有跨定义域/间断连线。
最终r11仅比r10增加范围字段说明，仍需Native最终标签与窗口尺寸复核，不冒充已做。

Chrome实际加载最终`Parabola-r11.cellapp`后运行，三式/性质、1e-12、a=0拒绝及负系数通过；
Web数字输入采用实际识别的Meta+a与逐键输入，之前super+a/typeText及粘贴失败不计通过，
未授予非必要剪贴板权限。Web画廊sin/exp/倒数有线，调a后sin/exp更新；
ln与step两次截图仍显示采样中无曲线，尚不能判定完成，需要回到前台等待并复核。
Web Showcase六个二次预设（三式同图、两根、重根、无实根、向下、退化）和通用函数、
仅X缩放及复位已实际操作并留图。

教师Editor的精确启动配置指向独立QA-r11 writable作品，但窗口仍为空、文件菜单禁用；
正式状态pending=true/project=null，线程采样显示project worker停在ProjectWorkspace::open_current
的std::fs::read/open系统调用。正式只读inspect同一项目成功，未作GUI作者修改。
没有看到权限弹窗，不把文件系统阻塞推断写成已确认原因。
随后CUA明确返回Mac locked、automatic unlock failed，已请求用户手动解锁，停止GUI操作。

解锁前P5尚未提交，当时剩余：核对Editor系统sheet/加载、实际修改范围或默认值并保存、文档及进程冷开
再运行；最终Native Showcase与r11 Native说明；Web两条曲线终态；真实窗口尺寸和长公式滚动。
正式Host两尺寸和长公式自动化回归不替代这些GUI步骤。
原始操作、AX和截图归档`p5/logs/computer-use.json`与`p5/screenshots/computer-use/`，
阶段提交须等上述必要验收完成，不以签名、构建或自动化替代教师流程。


锁屏期间补做最终web.raster正式包的同Host无窗口五曲线回归通过：sin Ready/57次、
exp Ready/119次、ln Limited/81次、倒数 Limited/128次/3段、step Limited/115次/2段；
定义域和间断断言仍通过，日志`p5/logs/r11-web-profile-gallery-full.log`。
它证明最终Web发行数据能在共享Host完成，不代表Chrome截图中的两条曲线已经完成。
源码审阅未找到已证实的平台分支缺陷；需要解锁后前台等待并读取实际终态再决定是否修复。


### 解锁后的最终验收（2026-10-21）

用户再次解锁后，同一Editor PID28731的项目加载自行完成：pending=false、write_enabled=true，
没有更改权限或作品。此前停在系统open调用的事实保留，未据此断言已确认的权限/锁屏因果。
GPT-6.1 sol / low经正式GUI打开Main、选择函数曲线Plot，把X最小值-6确认改为-12，
AX文档先Dirty；点击正式保存后Clean。关闭文档从项目重开仍为-12；正常退出旧进程后，
精确包冷启动到新PID30384，再开Main仍Clean、Undo禁用、范围-12/6/-8/8。
点击“测试当前界面”实际运行，曲线显示-10刻度，且作者Inspector的-12属性同屏可核对。
主代理已查看该实际截图，不以只读inspect替代GUI运行。

正式Desktop只读冷开再次验证dirty=false；对原始r11，唯一正文语义变化为
`/nodes/45/content/attributes/x-min: -6 → -12`。冷开后Main.eui SHA-256为
`00ce716498bcb3bfcc44b8e5df167815431221ff9ad8e14f3d3b4303ddd22e3d`，
与GUI保存后字节完全相同；只换代session.lock/lease，作者正文和HEAD不新增变化。
证据为`teacher-r11-after-save-*`、`teacher-r11-cold-open-*`，原始r11交付作品保持未修改。

最终r11 Native实际确认范围字段说明、默认抛物线；通过窗口zoom取得两种真实窗口截图，
较小截图2560×1664、较大截图3420×2146，系数和四范围完整、图像可用。
这些是实际截图像素，不能与Host自动化的1180×720/1600×1000逻辑尺寸混同。
输入长系数后拖动公式框自己的横滚条到尾部，标题、五按钮、系数栏与Plot保持不动。
Native Showcase实际点击三式同图、两根、重根、无实根、向下和退化六个二次预设，
以及sin/exp/ln/step；三式重合、重根单点、对数定义域和分段断点均已留图。
Web Showcase六个二次预设、通用函数、仅X缩放和复位的上一轮结果保持有效。

Chrome重新加载同一r11包→开始运行→切换画廊，保持目标tab前台，明确等待25秒后，
截图显示五条曲线全部完成：sin/exp有线，ln/倒数/step显示采样受限并有线；
对数定义域外空白、倒数零点和阶跃保持断段。运行器状态为正在运行、暂停可用/继续禁用。
25秒是验收等待窗口，不是采样耗时测量；原两张空图未取得终态，未据此修改生产源码。
主代理已复核最终Web五图与Native最终截图。原始操作/AX/截图同归档computer-use.json。

本轮所需教师修改/保存/冷开/运行、正式Native/Web发行、Showcase和公式局部滚动门禁已完成。
最终代码仍采用独立Plot、外部数值提供者和同一Project Command/RunSession路径。
更广设备/输入/主题矩阵不因这次通过而自动计为通过；Native捏合等未重复项目见前阶段限制。
Editor内较小“测试当前界面”弹窗低于教案目标尺寸时，工具条与范围输入拥挤；
该弹窗用于确认作者修改后能运行，不计为完整布局验收。完整演示使用独立Player目标窗口。
性能建议P95≤50ms仍未达到，没有GPU呈现/Release端到端或RSS结论；这些限制与功能交付分别报告。


## P5后续交互质量修复

用户在实际使用中报告调系数、平移缩放闪烁或全空，新增刻度位置选择并提高曲线平滑度。
本轮基线`2d930dc8`；根因、改动与独立验收见[交互与刻度修复记录](plot-interaction-fix.md)。
