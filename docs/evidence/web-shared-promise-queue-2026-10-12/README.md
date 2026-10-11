# 同Promise共享与单项FIFO：真实Browser集成验收

2026-10-12，`raytrace`／ca75，基线 `5bac9113`。
本轮接续[三材质GUI生命周期](../../development/evidence/web-material-lifecycle-2026-10-12/README.md)，
不改写其“same-Promise join／live FIFO没有直接观测”的原批次结论。
完整test wasm、raw、浏览器profiles、build与console日志在
`/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01`；本目录只收小证据，
不包含raw数组／base64／大build jsonl。

## 范围：renderer Browser集成，不是GUI双wanted

当前正式App仍只让global active Recipe qualified Trace。分屏可以让两个文档可见，
但不使它们同时wanted。本轮没有改变GUI作者／qualification架构，也没有注入隐藏文档
请求；**两个case是实际BrowserWebGpu中的同一正式DeviceResources／renderer集成测试**。
另有正常production Trunk与single-active GUI通过证据，不将两层混为GUI并发功能通过。

原171文件由真实Project Core、领域ProjectAdapters、readonly Storage／查询adapter读取，
沿公开freeze_recipe_input与原factory取得完整原PR27 Scene／Recipe／来源。
[fixture证明](fixture-proof.json)、[manifest](fixture-manifest.json)保留原字节身份。
原128×128／64SPP／seed0／Sobol4／D-G-RR32／4096请求／曝光0／Off／模型／HDR／相机保持，
没有第二renderer、synthetic cube或新作者解析权威。

输入、Ready owner及Job保有真实owned holds，managed CPU准入512MiB；实际输入upper
73,687,354字节、readback peak720,992字节。这是受管输入／回读范围，不宣称browser／
compiler／driver总RSS或physical pipeline free。公开GUI仍Compact4，本轮不授Web双ABI。

## 正常microtask进入真实未settle窗口

A正式准备先启动生产worker；仅await**一个已resolved Promise**让正常spawn_local worker
开始真正native调用，随后同步请求B／C。测试检查此时原native Promise仍未settle，
没有timer／人工compiler延迟、native callback制造请求、descriptor修改或fake Promise。
观察器调用原API、记录原P，返回**同一个原Promise**，不是`.then`派生P。

Native事件的start／settle 1、2、3、4是**顺序号，不是毫秒**；state／interest／resource数字
是该wasm实例局部身份，不是持久作者ID，两个fresh profiles里的device1也不是同一设备。
正常Job阶段的RAF／retire与上述准备入场触发点分开。

## 两个fresh-profile实际测试结果

[原test输出](browser-test-outputs.json)确认每个case单独fresh profile运行，均为
**1passed／0failed／0ignored／1filtered**：

| case | 名称 | 实际时长 |
| --- | --- | --- |
| Shared | `original_pr27_two_sources_share_the_same_actual_native_promise` |12.47秒|
| Queued | `original_pr27_distinct_sss_ticket_waits_for_original_native_promise` |18.38秒|

filter是另一个case未在该profile执行，不是ignored通过；两次合计实际2项通过。

### Case1：live同state／同原P共享

[实际shared结果](shared-browser-result.json)：

- A为Creation：cache21883352／domain1／index10／state21310424／interest21914976。
- NativeCallBegin之后，B为WaitingJoin：同cache／domain／index／state，interest19870056不同。
- 真正trace native call仅1次、original Promise保持，active_max1、queue_depth0。
- A/B随后ReadyLease实际resource20637328相同，两个interest分别保留。
- 原Aniso／Cloth正式Jobs各128²64完成，invalid0、formal diagnostics有效、all components finite；
  Validation／OOM／Internal三个实际scope均null。

这是真正未settle producer共享，不是旧GUI切换的第二compile或warm Resident命中。

### Case2：depth1的实际入队／Take／执行

[实际queued结果](queued-browser-result.json)：

1. A index10 Creation state21310432，真实NativeCallBegin；B WaitingJoin同state、不同interest。
2. C index8 Creation state21913216实际QueuePush=Queued：active_before1，len0→1。
3. A真实Return Ok后，QueueFinish=Take精确next_state=21913216／next_index8，len1→0，
   head0→1、active_after1。
4. 随后才NativeCallBegin C，真实Return Ok、ReadyLease C resource21910624。
   A/B共享另一resource19832632。
5. 同device1真正native calls2：A start1／settle2，C start3／settle4；active_max1、queue_depth1。
   三个原source正式Jobs均64／invalid0／finite，三类实际scope均null。

只授予**one active＋one queued的depth1**实际state入队、取出和执行，不泛化成>2竞争项
FIFO、公平吞吐、GUI并发编辑或多个qualified Recipe能力。

## 数值是linear RGBA32le，原门保持

五份正式回读与前轮first decode **linear RGBA32f little-endian全字节一致**：
[shared对照](shared-linear-byte-comparison.json)、[queued对照](queued-linear-byte-comparison.json)。

| 输出 | 原linear SHA前缀 | 相同 |
| --- | --- | --- |
| shared Aniso／queued Aniso |1e673b5c…|各true|
| shared Cloth／queued Cloth |c095edbf…|各true|
| queued SSS |d90713c9…|true|

**本轮没有声称完整Pixel80的guide／count字节也比较或历史Pixel80门重跑。** 64完成、invalid
与diagnostics由正式Job另查。Aniso／Cloth canonical没有独立图像误差门，不把SSS门套给它们，
已有controlled数值门与Native／901保持旧阶段来源。

[queued SSS原checker](queued-sss-quality.json)仍固定7,676ROI、Cycles4096独立参考与原图：
MSE ratio **0.03413342895093129≤.25**，linear mean maxabs
**0.00016594648170964454≤.015**，通过。source／scene／门／SPP不改，无能量补偿常量。
raw／诊断PNG不是应用新增正式浏览器图像导出。

## 正常production启动与single-active GUI复核

[正常runtime证明](normal-runtime-proof.json)：正式
`trunk build --locked --offline --features pathtrace` exit0，24.70秒；原171文件通过GUI导入，
SSS按原128²64／曝光0／Off完成64/64。ready=true、BrowserWebGpu、test report不存在、
`__cellWebQA` undefined，default pipeline DEBUG输出不存在。test-only autostart guard没有
阻止正常正式入口或把test runner替代Editor。

![正常无test／observer的single-active SSS64](normal-runtime-sss64.png)

[正常console](normal-runtime-console.log)0error、2条原warning：preload integrity与WGSL
unreachable，没有新DEBUG日志。**不宣称warning-free**。
测试runner另有favicon404、deprecated runner init和WGSL warning，属于测试页面console，
保留Q原日志，不删掉后再称0console，也不把它们误记为GPU fault。

## 代码、依赖与测试层次

新增默认关闭的wasm Render DEBUG身份日志，输出在锁外，不改变shader／作者／ABI／门；
App新增仅wasm test模块及test-only start guard。result里的`source_unchanged=true`表示
fixture／Recipe未改，不等于本轮所有Rust源码全字节未改。

[依赖证明](dependency-version-proof.json)仅增加已有版本wasm-bindgen-test的App dev edge，
所有versions／sources／checksums保持，无工具链或依赖升级。
[最终源码与门记录](final-source-and-gates.json)保留5个本轮源码／manifest／lock实际SHA、
Native Render lib **440passed／0failed／32ignored**、两个真实wasm case各1／0／1filtered、
fmt和dependency通过。锁定wasm lib test构建首次1m08s、增量10.32s；大build日志留Q。
**没有full native App901本轮重跑声明**，其原阶段结果不改写。

## 复现入口

从仓库根目录构建锁定wasm lib test，不运行Native替代测试：

```bash
TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/tmp \
CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/cache \
  cargo test --locked -p cell_editor --features pathtrace --lib \
  --target wasm32-unknown-unknown --no-run --message-format=json-render-diagnostics \
  web_pipeline_lifecycle_tests
```

从Cargo JSON的`cell_editor` lib-test artifact取得本次实际`.wasm`，不要按mtime选择旧产物；
本轮确切产物见[wasm artifact](wasm-test-artifact.json)。使用与锁定wasm-bindgen **0.2.128**
匹配的`wasm-bindgen-test-runner`，其安装路径由本机工具配置决定。

原171文件fixture与默认manifest URL保持：
`http://127.0.0.1:18110/fixture-manifest-01.json`。独立终端启动Q的现成服务器：

```bash
python3 /Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/serve-fixture-01.py
```

它只监听127.0.0.1:18110，CORS仅接受http的localhost／127.0.0.1 Origin并回送该精确Origin，
设置Vary，不返回通配Origin。fixture目录、manifest和所有字节用上述proof核对，不导入
变体参数。每个case使用独立fresh browser profile（外置启动配置／pwcli在Q），分别运行：

```bash
TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/tmp \
NO_HEADLESS=1 WASM_BINDGEN_TEST_ADDRESS=127.0.0.1:18111 \
  wasm-bindgen-test-runner /本次CargoJSON中的实际cell_editor.wasm \
  web_pipeline_lifecycle_tests::original_pr27_two_sources_share_the_same_actual_native_promise --exact
```

```bash
TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/tmp \
NO_HEADLESS=1 WASM_BINDGEN_TEST_ADDRESS=127.0.0.1:18112 \
  wasm-bindgen-test-runner /本次CargoJSON中的实际cell_editor.wasm \
  web_pipeline_lifecycle_tests::original_pr27_distinct_sss_ticket_waits_for_original_native_promise --exact
```

访问对应localhost runner页。`NO_HEADLESS`使runner进程保持server，进程仍在运行不等于
测试没结束或成功；pass判定来自页面真实`#output`的1passed／0failed／1filtered及实际JSON
report／原数值门，不从server exit或“页面已打开”推断。结束后关闭runner；本轮18111／
18112 runner和fixture18110已关闭，正常runtime18113保留供检查。

不要插timer／sleep／修改原Promise来扩大准备窗口；同一个已resolved Promise的正常
microtask触发已在测试内，后面的同步B/C请求、正式创建／Ready／dispatch路径无需另造。

## 未授予的范围

本轮两个renderer Browser集成case及正常runtime复核完成。GUI仍single-active；depth1不
证明更深竞争FIFO。fresh profiles不证明OS／driver缓存清空或性能时限，完整可见GPU成功
也不证明physical pipeline/compiler存储同步free，backend Drop仍no-op。

没有人工延迟／callback造请求／原Promise替换、作者参数修改、新图片门或GUI并发架构。
不扩Web Extended8、额外实际Internal故障／OOM等未测范围。原5bac／d93历史保持，
提交身份以包含本证据的Git记录为准。
