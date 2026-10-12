# 多等待FIFO取消／重启：真实Browser验收

2026-10-12，ca75／`raytrace`，基线 `feb261839b65558d67d85564ea967354c74cbe4f`。
本轮四个新取消／重启case及五个原case，均在独立fresh profile的正式BrowserWebGpu renderer
实际通过；[摘要](summary.json)、[收据](receipt.json)记录范围。提交身份以包含本证据的Git记录为准。
完整fixture／wasm／raw／profiles／日志留在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/web-fifo-cancel-closure-01`（下称Q）。

## 原输入、源码与测试结果

[fixture来源](fixture-proof-01.json)和[最终独立复核](fixture-proof-03.json)确认原334文件：
AdvancedMaterialsEnabled171／PR27、ThinNativeQA110／PR19、PbrCoat53／PR7，副本／manifest与
原件全字节相同。沿原只读Core／Adapters、公开freeze与factory构造五个正式输入；Compact4
keys10／1／2／8及完整作者、材质、模型、环境、相机、sampling／深度保持。Aniso／Cloth／SSS
原128×128、64SPP，Thin原256×256、16SPP，Coat原256×256、64SPP，全部seed0，不重布光或加样。

本轮仅提取wasm test helper并新增四用例；[最终源码与构建证明](source-and-build-proof-final-01.json)
记录production Render、App启动、Cargo manifest与lock精确保持基线，locked build03通过11.69秒。
最终test source SHA为 `5177a8ae9ac37d48453969b2c4c825611eb62a48affc6172078c832529a024e8`。
[冻结审计03](frozen-review-03.md)与[结构化源码证明](frozen-source-proof-03.json)是独立静态审阅，
不以其形成时“实跑尚进行”的描述替代之后的Browser收据。

[九个真实#output](browser-receipts-final-01.json)均为**1passed／0failed／0ignored／8filtered**，
filter只是其它case未在该profile执行：

| 新case | 实际秒数 | 原case回归 | 实际秒数 |
| --- | --- | --- | --- |
| middle |49.22|serial|50.13|
| all |4.55|ascending|50.05|
| pending restart |51.78|descending（新profile02）|51.05|
| idle restart |52.74|shared／queued|11.75／18.91|

## 四个实际取消／恢复路径

[取消顺序证明](cancellation-order-proof-final-01.json)关联真实ticket／interest／state、Take、
Native Begin-Return、cancel／settled标志、ReadyLease与public budget counts。每轮先创建key10
owner，仅await一次已resolved Promise的正常microtask，让原worker自然开始Native调用；
确认原Promise尚未settle后，同步将1→2→8真实入队depth3，并加入key10／8两个same-key
interests，共六old owners，再同步取消／救活。不加timer或人工compiler延迟，
不由callback制造请求、不替换原Promise。FIFO按Take／Native执行证明，Ready poll先后不是执行顺序。

| case／实际报告 | 真实取消／执行结果 | 输出 |
| --- | --- | --- |
| [middle](middle-browser-result-final-01.json) |只取消Coat2；Take仍1→2→8，旧2票skip无Native／Ready；存活Native10→1→8至Idle。随后Coat2 freshCreation／新票成功，head保持3，最终Native序10→1→8→2|五原Job|
| [all](all-browser-result-final-01.json) |六owner含joins全cancel，原Native10自然settle；原queued Take1→2→8逐项skip，无其Native／旧ReadyLease，Idle head3|无Job、raw0|
| [pending](pending-browser-result-final-01.json) |六old取消后原Promise仍pending，四新owner同步WaitingJoin**原state**恢复wanted；QueuePush仍四项，真实Native仍原10→1→2→8，无额外producer／compile，old六无Ready，新四Ready|五原Job|
| [idle](idle-browser-result-final-01.json) |先按all自然drain／Idle，再换序8→2→1→10全部freshCreation／新票；head3继续至6，真实Native共5次＝旧10一次＋新四次|五原Job|

![middle真实测试输出](middle-output-final-01.png)

![all真实测试输出](all-output-final-01.png)

![pending真实测试输出](pending-output-final-01.png)

![idle真实测试输出](idle-output-final-01.png)

同步cancel marker里六个`is_settled`均**false**，不能把撤回wanted当原Promise提前完成。
最终被取消owner均cancelled／settled且无其interest的ReadyLease；`poll=true`只表state已settled，
不能授Ready。排空前同key救活原producer，与排空后新建producer是两个实际独立case。
旧owner保留到新state身份比较后，防allocator地址复用影响断言。

## Cell资源账本与driver分开

prepare前res／physical／consumers均0；fourCreation＋twojoins后reservations10、physical4、
consumers6。middle取消一个reader后res9；全六取消后res4／physical4，因为原creation／future
仍保有票据。all drain后**res0／Cell physical_resources0，但旧consumer6仍held**；不声称
consumer释放、原Native提前取消或driver显存／physical pipeline/compiler存储同步free。

pending新四WaitingJoin恢复时res8／physical4，最终res0／physical4；middle／idle最终也
res0／physical4，consumer分别7／10（pending10）。原512MiB跨Reader分配前预算保持，三恢复
实际managed held-input保守上界297,548,377字节；这不是精确resident／browser／driver RSS。

## 原数值与质量门

middle／pending／idle各五份，**15份真实linear RGBA32f little-endian**分别与本轮serial和
上一轮已接受serial五输出全部字节相同，见[恢复对照](recovery-byte-comparison-final-01.json)。
[原serial／正反FIFO回归对照](original-byte-comparison-final-01.json)及
[shared2／queued3回归对照](regression-byte-comparison-final-01.json)保留对应结果。
所有渲染Job完成原SPP、invalid0、finite与formal diagnostics；实际Validation／OOM／Internal
scopes均null。all drain正确raw0，**该case不涉及图片质量门**。

三个恢复SSS [middle](middle-sss-quality-final-01.json)、[pending](pending-sss-quality-final-01.json)、
[idle](idle-sss-quality-final-01.json)仍用Cycles4096独立参考、原7676 ROI：
**MSE ratio .03413342895093129≤.25**、**linear mean maxabs .00016594648170964454≤.015**，全部通过。
不把SSS图像门套给canonical其它材质，不新增图片阈值；linear对照不是本轮full Pixel80或
历史1ULP门重跑，raw不是新正式浏览器导出功能。

## 保留观察超时与console边界

[首次descending观察attempt](descending-observation-timeout-01.json)的host等待60秒未拿到report；
console在24.26秒后才Invoking test。它没有Rust测试结果，不能记为Rust fail或pass。关闭该
profile后，同5177源码的新profile02将host观察窗口改为180秒，实际descending #output为
51.05秒通过。原source的prepare／Job240秒预算及原数值门未变，观察窗口不是后端人工delay，
不抹去旧attempt或宣称未定义性能门通过。

[console诊断摘录](console-diagnostics-final-01.json)只移除巨大raw报告行，各最终case都有
favicon404一条error、deprecated runner init与WGSL unreachable两条既有warning；无GPU故障，
不称0console或warning-free。[九个成功profile实际argv](actual-browser-launches-final-01.json)包含
descending02，记录危险绕过flags不存在、sandbox配置true；fresh profile不授OS／driver缓存清空
或跨浏览器硬件覆盖。

## 简短复现与范围

所有生成物放Q；从根目录以`TMPDIR=Q/tmp CARGO_TARGET_DIR=Q/cache`构建
`cargo test --locked -p cell_editor --features pathtrace --lib --target wasm32-unknown-unknown
--no-run --message-format=json-render-diagnostics web_pipeline_lifecycle_tests`，从Cargo JSON取得
本次lib-test wasm，使用匹配**0.2.128**的wasm-bindgen-test-runner。

Q的`serve-fixture-01.py`服务127.0.0.1:18110，精确http localhost／127.0.0.1 CORS；三默认清单
`fixture-manifest-01.json`／`thin-manifest-01.json`／`coat-manifest-01.json`对应334原文件，按proof核对。
现成`run-browser-cases-final-01.py`记录前六case，`resume-browser-cases-final-02.py`记录新profile
的后三case；Q保有pwcli／config。重放使用新Q子目录／profiles和空闲端口，不覆盖冻结收据。
完整九个filter名称见Browser收据；四个新增名为：

- `web_pipeline_lifecycle_tests::original_fifo_middle_cancel_then_idle_restart`
- `web_pipeline_lifecycle_tests::original_fifo_all_cancel_then_drain`
- `web_pipeline_lifecycle_tests::original_fifo_all_cancel_then_pending_restart`
- `web_pipeline_lifecycle_tests::original_fifo_all_cancel_then_idle_restart`

单case以`NO_HEADLESS=1 WASM_BINDGEN_TEST_ADDRESS=127.0.0.1:空闲端口`调用匹配runner，参数为
`本次CargoJSON中的实际.wasm 完整filter --exact`，每case独立fresh profile。pass取真实页面
`#output`、report与原门；runner存活只是server。正常microtask已在测试内，不加时序延迟。
本轮全部测试浏览器／runner与fixture18110服务器已关闭，现成serve脚本可按上述入口重开。

本轮直接验证public cancel；不是独立Drop-before-settle、device loss、Native多线程或GUI并发
验收。GUI仍single-active，[前轮FIFO与原历史来源](../web-multi-fifo-2026-10-12/README.md)保留；
Native／App901／完整Pixel80／作者GUI保存重开没有本轮重跑声明。
