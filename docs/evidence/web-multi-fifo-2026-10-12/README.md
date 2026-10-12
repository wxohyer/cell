# 多等待项FIFO：真实Browser集成验收

2026-10-12，`raytrace`／ca75，基线 `3bdeae45b8f59866faf6348c592217a637afa2ec`。
本轮在同一正式BrowserWebGpu DeviceResources／renderer domain中，验证四个原Compact4
key、一个真实active producer与三个真实waiting producers的两种FIFO顺序，并回归原共享／
depth1用例。五个case各在独立新浏览器profile实际通过；本次范围完成，提交身份以包含本证据
的Git记录为准。[摘要](summary.json)、[来源收据](receipt.json)记录精确范围。

完整wasm、raw、profiles、fixture和运行日志留在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/web-multi-fifo-closure-01`（下称Q）；本目录只存小证据。
GUI仍只qualified global active Recipe。本轮是renderer Browser集成，未新增GUI并发资格，
也未重跑Native／完整App／作者编辑保存重开；其来源见[历史共享与正常GUI验收](../web-shared-promise-queue-2026-10-12/README.md)
和[Native材料质量／历史像素验收](../../development/evidence/material-quality-closure-2026-10-11/README.md)。

## 原作品、输入与预算

[原输入审计](original-input-proof-01.json)确认三个已保存项目原件与fixture副本全部字节相同，
[fixture证明](fixture-proof-01.json)保留读取与清单来源。
经真实Project Core／领域Adapters的只读查询、公开freeze与原factory读取完整Recipe及依赖，
不改作者、模型、环境、相机、sampling、seed、深度、曝光或Denoise。

| 原项目 | 文件数／PR | 正式输出 | Compact4 key |
| --- | --- | --- | --- |
| AdvancedMaterialsEnabled |171／27|Aniso／Cloth：各128×128、64SPP；SSS：128×128、64SPP|10／10／8|
| ThinNativeQA |110／19|ThinTransmission：256×256、16SPP|1|
| PbrCoat |53／7|Clearcoat：256×256、64SPP|2|

全部seed0，保留各自完整原配方；Advanced仍Sobol4、D/G/RR32。key2来自正式PbrCoat原件，
不能将旧名称CoatNativeQA下的Thin作品作为coat证明。

本次只改wasm测试文件。[最终源码审计03](frozen-review-03.md)记录test helper的跨Reader
预准入：先将已持有输入保守上界传入原TraceRecipeBudget的additional_old_trace_bytes，再
构造下一组；checked sum与原512MiB门保持。最终三轮managed held-input保守上界都是
**297,548,377字节＜536,870,912字节**，可能重复覆盖暂存／旧owner，不能作精确驻留量、
browser/compiler/driver总RSS或physical pipeline退款证明；backend Drop仍no-op。

## 五个独立profile的实际结果

[真实页面#output收据](browser-receipts-final-01.json)保留完整名称、source SHA、profile与端口。
每个case都是**1passed／0failed／0ignored／4filtered**；filter是其它用例未在该profile执行。

| case | 实际时长 | native calls／最高waiting |
| --- | --- | --- |
| serial control |50.21秒|4／0|
| ascending FIFO |47.93秒|4／3|
| descending FIFO |47.30秒|4／3|
| original shared回归 |11.08秒|1／0|
| original queued回归 |18.55秒|2／1|

![ascending实际测试输出](ascending-output-final-01.png)

![descending实际测试输出](descending-output-final-01.png)

最终五轮均使用test source SHA `f860724307a6c0b70aeef4ce4a149ce2e60c982952150414fa9b1e58de5d8362`。
[源码与构建证明](source-and-build-proof-final-01.json)记录locked wasm build03成功16.43秒与
实际artifact SHA；production render、App启动、Cargo manifest及lock保持基线原字节。
原输入审计与冻结审计形成时曾引用initial serial 47.65秒／旧d678源码，它们只授予来源／
静态结论；**最终serial是f860源码的50.21秒**，以本目录final收据为准。

反序最初18116端口被既有Python进程占用，runner启动失败发生在浏览器打开／Native调用前；
随后换空闲18120才执行本表descending。Q保留原启动日志，不计作Browser GPU运行失败或成功。

## 实际入队、Take与Native执行

测试创建A owner后，仅await一个已resolved Promise的正常microtask，让生产worker自然进入
真实native调用，然后同步提出其它请求；观察到原native Promise尚未settle。没有timer／人工compiler延迟、callback造请求、
Promise替换、descriptor或recipe修改；spy返回同一个原P。

[顺序证明](fifo-order-proof-final-01.json)与[ascending实际事件](ascending-browser-result-final-01.json)、
[descending实际事件](descending-browser-result-final-01.json)精确关联cache/domain/state/index：

| case | Start＋真实Queued push顺序 | len after push | 实际Take顺序 | 随后真实Native执行顺序 |
| --- | --- | --- | --- | --- |
| ascending |10→1→2→8|0→1→2→3|1→2→8|10→1→2→8|
| descending |10→8→2→1|0→1→2→3|8→2→1|10→8→2→1|

首项Start时active_before0、len0；后三项Queued时active_before1。每个前项真实Return后，
QueueFinish=Take精确取出下一ticket的state/key，len3→2→1→0、head0→1→2→3；随后才
对应NativeCallBegin。最后Return→Idle。每轮四次真实native调用同device1、active_max1，
返回原P且实际transport constants与四key一致。start/settle序号1..8是**顺序号，不是毫秒**。
不同profile的device1不是同一个设备，数字state/interest是局部身份。

每轮还实际检查active key10与queued key8的两个same-key WaitingJoin：同state、不同interest，
Ready后同真实resource，均不增加producer／queue项／native compile。ReadyLease的poll顺序
不代表执行顺序，FIFO结论由真实push／Take／Native Begin-Return共同成立。
[串行对照](serial-browser-result-final-01.json)只证明相同四key的独立正式执行，queue_depth0；
不把串行执行本身称为多等待FIFO。[shared](shared-browser-result-final-01.json)与
[depth1 queued](queued-browser-result-final-01.json)保留原两用例本轮回归细节。

## 数值、原质量门与诊断

三轮共生成**15份实际linear RGBA32f little-endian**回读。独立FIFO对serial比较是两轮各5份、
**合计10对全部字节相同**；serial5份对自身为JSON中的control记录，不算独立比较。
三轮Aniso／Cloth／SSS共9份又与前轮accepted raw全字节相同，见[完整对照](original-byte-comparison-final-01.json)。
旧shared2份／queued3份回归也与前轮全字节相同，见[回归对照](regression-byte-comparison-final-01.json)。
每个正式Job完成原目标SPP、invalid0、components finite与formal diagnostics有效，实际
Validation／OOM／Internal scopes均null。

这次比较对象是linear RGBA32le，不宣称full Pixel80 guide/count或历史1ULP门本轮重跑；
原受控数值／Native／full App901门保持其历史阶段来源。Aniso／Cloth／Thin／Coat canonical
没有新增独立图片误差阈值，不把SSS门套给它们。

[serial](serial-sss-quality-final-01.json)、[ascending](ascending-sss-quality-final-01.json)、
[descending](descending-sss-quality-final-01.json)的SSS原checker全部通过，固定7,676 ROI、
Cycles4096独立参考和原64SPP图：**MSE ratio 0.03413342895093129≤0.25**；linear mean maxabs
**0.00016594648170964454≤0.015**。source／SPP／原门未变；raw不是新正式浏览器导出功能。

[原console诊断摘录](console-diagnostics-final-01.json)仅去除巨大的raw报告单行：各case均有
1条favicon404 error、deprecated runner init与WGSL unreachable两条warning，无GPU失败。
不声称0console或warning-free。配置chromiumSandbox=true／initScript=[]；本轮未在测试后
采集实际argv，不把配置当运行参数实测。新profile不证明OS／driver cache清空或性能时限。

## 简短复现入口

所有生成物仍放Q。从仓库根目录构建锁定wasm lib test：

```bash
TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-multi-fifo-closure-01/tmp \
CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-multi-fifo-closure-01/cache \
  cargo test --locked -p cell_editor --features pathtrace --lib \
  --target wasm32-unknown-unknown --no-run --message-format=json-render-diagnostics \
  web_pipeline_lifecycle_tests
```

从Cargo JSON选本次lib-test wasm，匹配wasm-bindgen-test-runner **0.2.128**。Q的
`serve-fixture-01.py`只服务127.0.0.1:18110，CORS仅允许http localhost／127.0.0.1精确Origin，
默认原清单为`fixture-manifest-01.json`，其它为`thin-manifest-01.json`／`coat-manifest-01.json`；
对应原171／110／53文件，按输入proof核对。服务器已关闭，复现时在独立终端重新运行它。

现成Q驱动`run-browser-cases-final-01.py`执行serial／ascending，随后
`resume-browser-cases-final-01.py`记录避开18116后的descending／shared／queued；它们使用
Q的`pwcli`与`browser-config.json`，每case独立fresh profile。重放需新的Q子目录／profile、
匹配本次Cargo artifact与空闲端口，不覆盖已冻结收据。完整单case过滤名为：

- `web_pipeline_lifecycle_tests::original_recipes_serial_control_before_multi_fifo`
- `web_pipeline_lifecycle_tests::original_recipes_three_waiters_fifo_ascending`
- `web_pipeline_lifecycle_tests::original_recipes_three_waiters_fifo_descending`
- `web_pipeline_lifecycle_tests::original_pr27_two_sources_share_the_same_actual_native_promise`
- `web_pipeline_lifecycle_tests::original_pr27_distinct_sss_ticket_waits_for_original_native_promise`

每case以`NO_HEADLESS=1 WASM_BINDGEN_TEST_ADDRESS=127.0.0.1:空闲端口`运行匹配runner，参数为
`本次CargoJSON中的实际.wasm 完整过滤名 --exact`，再访问其页面。runner进程保持server；
pass取页面真实`#output`及实际report／原数值门，不能从server存活或exit推断。当前五个
测试浏览器、runner与fixture server均已关闭；不加入任何人工时序延迟。

本轮授予四个原key／最多三个waiting／两种实际顺序及原两用例回归，未扩GUI并发、Web
Extended8、实际强制OOM／Internal故障、硬件缓存清空或更大队列公平吞吐范围。旧历史结论保持。
