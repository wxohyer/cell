# RT4j 批次诊断整合：独立只读复核

## 基线与结论

- 基线 `1e733e54` 加本轮 Core/Arena/headless diagnostics WIP；已有修改及测试文件未触碰。
- 复核源码：`render/src/pathtrace/job.rs`、`arena/raytrace/src/{job.rs,batch_diagnostics.rs,bin/headless.rs,lib.rs}`。
- **未发现确定的阻断性接线问题。** 默认路径不采新增诊断时钟；真实tile、提交/完成顺序、观察竞态、owner与报告拒绝条件相符。
- 本轮未修改代码或运行测试/GPU/CUA。GPU3、CPU121、wasm通过是主代理提供的运行证据；48-run矩阵仍在进行，不能提前宣称全部通过或批次收益。

## 1. Core元数据及默认路径

Core `EncodedJobBatch::sampling_tile`是inline Option<TraceTile> Copy值。只有tracer.encode_batch返回true才赋Some，冻结最终count/start；上传/patch准备、publication、derived upload、readback或预算不足的无trace编码返回None。该getter不声称完成，未修改commit/readback/ready/drop逻辑。

Arena constructors将diagnostics初始化None。advance中的新增Instant调用均在Some分支或Option::map closure内；默认None不取collector mutex、不分配CPU collector、不产生callback时钟。它仍有固定metadata读取与Option分支，所以“不计时”不表示零指令变化。

permit/slot检查、requested tile临时clamp、restore、submission、完成后permit释放与原sleep规则保持；没有为了计量额外提交/等待GPU或调整priority量子。lib将collector与Host时钟Native cfg gate，Core元数据保持portable。

## 2. 提交、callback及观察

`arena/job.rs:169–215` 先finish command，调用原submit_tracked；Err仍submission_failed并返回，不登记成功batch。成功才on_submitted_at，随后只注册原来的Queue callback。

callback先on_completed(sequence,Instant::now)，再原Core complete()/ready/wake，最后drop permit。计量stamp因此先于新的Host采样工作可被接受，不提前释放GPU work admission。

advance在device.poll之后、CPU readback decode/freeze之前调用observe_now；它取得collector mutex后才取Instant。显式observe的时间若早于已记录callback，不消费、不记异常。新提交看到尚未observe的completed mailbox时先fallback消费，再登记新sequence；fallback计数独立。

`batch_diagnostics()` getter再observe_now并snapshot，提供headless退出后final drain。头尾完整性仍以collector counts/单pending判断，不用SPP changed或readback mapping假冒Queue callback。

## 3. 五项实际计时边界

| JSON duration field | 实际边界 | 可解释范围 |
| --- | --- | --- |
| encode_and_finish | permit之后、create encoder/pins/budget之前 → finish之后 | setup/Core encode/admission/对象创建/finish及小量metadata bookkeeping；不含poll/permit等待/submit |
| submit_call | submit_tracked之前 → 返回后 | allocation gate、Queue/driver提交和正式receipt设置的Host墙钟 |
| submit_to_callback | submit开始 → callback进入时传入stamp | 含submit、先前queue工作、回调注册间隙及派发/poll延迟；不是GPU execution |
| callback_to_observed | callback stamp →锁内Host取得完成记录 | Host观察延迟；fallback另计，非exact GUI输入延迟 |
| submit_to_observed | submit开始 →上述Host观察 | 总可见完成墙钟，和submit_to_callback等是重叠范围，不可相加当总耗时 |

encode_start在constructor之后，pipeline cache冷创建不由此字段承担；后端若延迟工作到encode/submit，该成本仍可能进入相应墙钟。sampling和non_sampling均可能混合不同GPU/Host操作，不应据class名制造纯kernel或纯upload时间。

直方图p50/p95/p99是256bin、log2纳秒指数内四分格的inclusive upper ceiling，不是排序后的exact percentile。最后bucket兼容极端Duration，overflow_samples与upper标记保留。所有输出为Host墙钟；没有GPU timestamp或GUI p95。

**交付口径建议（非代码阻断）：**当前performance JSON的stage_scope主要解释总体阶段，五字段边界、non_sampling范围及hist定义仅靠字段名/源码注释，limitations只部分说明submit_to_callback。建议增加固定 `host_batch_scope`/hist profile描述，使独立导出JSON能自解释以上范围，无需改变采样矩阵或重新跑GPU来取得这些元数据。

## 4. 请求policy与实际tile

headless仅--performance-report开启collector，priority仍Background。报告分别给requested_tile_pixels、priority_pixel_quantum=131072、effective_tile_pixel_limit，并说明尾tile受剩余像素限制。

采样class sample_pixels/max_tile来自Core frozen sampling_tile，不从advance恢复后的requested job.tile_pixels推算。default262144/其它大请求实际cap131072；小图/尾部更小。None明确为non_sampling，未标成必然upload-only。

headless最终检查sample_pixels==job.width*job.height*target_spp；现有最大尺寸/SPP下u64乘法有界。material setup发生enable之前，初始reset/上传不错误计入sampling pixels。

## 5. CPU owner与完整报告

Collector在enable先reserve `size_of<CpuOwned<Mutex<State>>>+ARC_HEADER`，再own/Arc；固定两class×五hist与单pending，没有随batch数增长的Vec。Job与callback clones保留同一owner/charge；callback只带collector、sequence及既有guard/permit，不新增Job/domain/scene循环。

snapshot返回固定owned Serialize摘要，不保留owner或GPU句柄。异常/覆盖/重复/迟到、逆序、overflow/poison均不会panic到正常渲染协议；统计invalid不会伪装为valid。单纯observe尚未完成/空mailbox是正常noop。

headless在退出采样loop后先final drain，ensure valid与像素总量，再检查GPU validation和invalid samples，随后才PNG/完整JSON写入。invalid统计在报告对象创建/新文件publication之前返回Err，不发布complete=true。`valid`证明诊断协议完整，GPU/image成功仍由后面的独立检查保证。

原argv/path/output字节上限及admitted报告阶段保留，report_limits新增collector managed bytes。已纠正constructor scope：allocation/cache acquire在new，初始scene copy在advance。初始upload、final readback、pending1ms睡眠仍保留在总体sampling窗口，不由新增batch sums替换。

## 未独立验证

没有重跑主代理测试、检查48-run全部生成物或测量启用时钟/锁的扰动。Native/Web callback派发差异、真实GPU/driver时间、完整矩阵收益和GUI响应p95不在本轮证据内。此结论仅支持当前计量整合与输出拒绝路径的源码一致性。
