# 通用 Plot 与蓝图教案实施记录

用户于2026-10-21批准 [五阶段设计](../architecture/blueprint-plot-design.md)。
工作分支 `codex/eui-plot`，实施基线main `4c30430e`。测试与Computer Use使用GPT-6.1 sol / low。
每阶段完成测试、实际运行、文档同步后单独提交；不以Showcase代替正式作品/发布验收。

| 阶段 | 当前状态 | 交付/剩余门禁 |
| --- | --- | --- |
| P1 独立Plot与采样 | R2验收完成，阶段提交 | 独立Native与Chrome Showcase实际通过；测试、精确构建、签名及文档已留证 |
| P2 蓝图数学与有界求值 | 后续阶段 | 数学库、资格、NumericBatch与Native/Web运行验证 |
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
