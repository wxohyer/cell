# 通用 Plot 与蓝图教案实施记录

用户于2026-10-21批准 [五阶段设计](../architecture/blueprint-plot-design.md)。
工作分支 `codex/eui-plot`，实施基线main `4c30430e`。P1阶段提交 `84aba7a9`。测试与Computer Use使用GPT-6.1 sol / low。
每阶段完成测试、实际运行、文档同步后单独提交；不以Showcase代替正式作品/发布验收。

| 阶段 | 当前状态 | 交付/剩余门禁 |
| --- | --- | --- |
| P1 独立Plot与采样 | R2验收完成，阶段提交 | 独立Native与Chrome Showcase实际通过；测试、精确构建、签名及文档已留证 |
| P2 蓝图数学与有界求值 | 数值验收完成，阶段提交 | Native、原始Wasm与Chrome四函数20点；预算/取消及回归通过 |
| P3 正式作者控件与绑定 | 后续阶段 | 正式作者registry、函数绑定、codec与编辑器操作 |
| P4 运行联动 | 待实施 | typed Host、参数快照、受控视图、统一生命周期与发布Native/Web |
| P5 教案与完整验收 | 待实施 | 二次函数教案作品、通用gallery及教师操作闭环 |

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


P2的QA example显式要求functions feature，普通UI/无函数后端的包测试不会错误编译该例。
