# RT4i：设备域内不可变流水线复用

日期2026-10-07，基线`e8edbda7`。本段改初始化和所有权，不改WGSL、canonical scene payload、
renderer/prepared profile、积分或默认Compact4。来源buffer与每个作业的Pixel仍独立上传／分配。

## 正式入口与边界

[实施前审计](pipeline-reuse-audit.md)找到原生ABI往返／失败材质候选会在同设备再次创建相同
pipeline的实际调用路径；并不据此推导driver没有内部缓存。[候选静态复核](pipeline-review.md)
未发现确定的所有权、key、pin或Domain强循环问题；不是运行验证。

新增私有`pathtrace::pipelines`，使用已有DeviceResources typed service和SharedGpuPool。
Compact4／Extended8各缓存完整trace绑定布局与compute pipeline，显示shader／绑定布局／
pipeline布局共用一份。实际shader SHA-256＋用途＋固定descriptor布局版本限定三种key；
DeviceResources隔离实际设备。服务持DeviceBudget，不持Domain；无全局GPU对象或跨进程driver缓存。
每tracer保留acquire的resource＋consumer lease，trace/readback和resolve分别pin对应租约。
resolve render pipeline仍按每tracer最后输出format缓存，不能声称已共享所有显示pipeline。

三种warm entry计入PipelineAuxiliary资源数量，driver字节未知，bytes0不表示零成本／RSS上界。
SharedGpuPool可在资源压力下回收未引用条目；active/inflight租约按正式规则保活。
构造或上层材质配置失败后，候选consumer与私有scene／图像buffer返还；已创建的immutable
warm entry允许留下。预算Result不是异步shader validation成功证明，真实首次创建另用error scope。

## 已完成验证

- [CPU key](keys.log)1通过：source／family／ABI及布局version身份不混用。
- [真实缓存GPU](candidate-cache-gpu-03.log)3通过：同Device交替两ABI各三作业、beauty／alpha／
  guides逐bit一致，RGBA8／sRGB resolve及切回一致，trace2/display1创建与warm资源计数准确。
  旧作业先完成上传，encode_batch=true提交实际compute后未poll即退休；无验证错误，旧scene／
  image及Domain的Weak均释放，新设备首次创建1/1且0命中，实际出图相同。
  exact7资源上限令6私有buffer＋trace1后display准入失败；两次尝试均consumer／reservation／
  私有bytes归零，仅1个PipelineAuxiliary warm entry留存。
- [实际ABI回归](abi-regression.log)3通过：exact4拒8/default4出图，exact8两ABI／两sampler的
  beauty／guides／receiver精确一致，材质patch、camera和resize恢复合同保持。
- [Job／shader回归](job-regression.log)17＋1通过，包含编码丢弃、取消、迟到回执与逻辑设备失效。
- [工作台CPU](arena-regression.log)114通过／7硬件用例忽略；[原生controller硬件](native-controller-regression.log)
  2通过，缓存接入后设备不足／预算满仍保留旧作业，材质配置失败／成功切换与实际ABI冻结保持。
- [Native构建](native-build.log)、[feature-off](feature-off.log)、[共享核心wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)通过；
  不代表浏览器GPU或不同设备已运行。
- [格式／文档检查](checks.log)通过；环境检查复用M40同一工具链／锁文件／实体LFS资源，未更改依赖。
- 用本段冻结headless严格回放M40实际GUI八槽768²64SPP配方：
  [PNG](cache-extended8.png)、[配方](cache-extended8-recipe.json)、[日志](strict-replay-final.log)
  与[证明](strict-replay-proof.json)确认PNG／配方逐字节相同；actualABI见[报告](cache-performance.json)。

## 作业初始化观测

Apple M4／Metal，单三角来源、32²；每实现一个新进程、一个Device，4后8，各首次1＋重复5构造。
不上传、不dispatch、不resolve。墙钟包括CPU／backend对象创建与私有GPU buffers，非纯driver
编译、首完整图、GUI输入p95或SPP吞吐。旧[日志](baseline-pipelines.log)与候选[原测量](candidate-pipelines.log)
及[独立计数断言](candidate-counted-pipelines.log)完整保留，[分析](constructor-analysis.json)含source/log SHA。
计数断言在计时结束后执行；旧测试没有该诊断，构造调用和输入相同。

| ABI | 旧实现重复构造p50 | 候选重复构造p50（带计数验证） |
| --- | --- | --- |
| Compact4 | 181.9845ms | 0.3707ms |
| Extended8 | 139.2228ms | 0.3290ms |

热命中跳过shader/layout/pipeline创建，并不跳过来源上传。两种trace仅创建2份、display1份；
4阶段hits5/5，完成8阶段trace hits10／display hits11。全部tracer析构后consumer0、私有physical
bytes0，仅2／3个warm辅助条目留存。首次构造仍需创建，不对单次cold差值作性能结论。
样本数与来源很小、thermal／后台负载未控制；不提供通用百分比或帧率承诺。

新增准入测试[第一次3用例运行](candidate-cache-gpu-02.log)为2通过／1失败：测试错误期待字节
限额的消息，实际是`device resource count exceeded`数量限额。核对正式ResourceBudget分支后
改为精确断言该消息，consumer／reservation／private bytes／仅一个warm条目的门槛保持；
最终3项全部通过，没有为此修改生产预算或扩上限。

## 平台与待验收

本段新应用包身份见[native identity](native-identity.json)，实际路径
`/Volumes/App/codex/Cell-raytrace-qa/rt4i/Cell-Raytrace-Cache.app`。
M41提交时Computer Use报告Mac锁屏且不能自动解锁；M42已恢复并补齐下列实际窗口验收。
此前M40截图仍只证明此前版本，不当作缓存版本的窗口证据。
driver峰值内存、真实device loss、并发factory、Cell WebGPU与输入p95未验。
本段没有接时域历史／ReSTIR；RT3剩余、RT4压缩／refit／调度与RT5–RT9继续。

## M42：缓存版实际Native补验收

基线`b74271cb`，实际运行上述冻结Cache.app，同SHA身份，Apple M4／Metal。没有修改生产源码。
原生自动发现并加载NASA Rover与Aristea环境；768²／64SPP／Counter／6反弹／512纹理／高光压缩。
关闭自动探测启用的OIDN，以Raw复核，源资产只读。

- 初始4→8后[实际Trace](native-rover-extended.png)与[完整AX状态](native-rover-extended.txt)
  确认extended8、设备8槽、64/64、Raw。窗口计时14.3s仅为工作台采样墙钟。
- 原生SavePanel成功导出[PNG](rover-cache-extended8.png)与[当前实际ABI配方](rover-cache-extended8-recipe.json)。
  新缓存headless严格回放[日志](rover-cache-replay.log)，[配方](rover-cache-cli-extended8-recipe.json)、
  [报告](rover-cache-cli-performance.json)及[逐字节证明](rover-native-replay-proof.json)确认768²64SPP PNG与配方相同。
- 同镜头Split中8→4→8；[四槽分屏](native-rover-compact-split.png)及[八槽分屏](native-rover-extended-split.png)
  都完成64SPP，左右保持同来源／同镜头；对应[四槽AX](native-rover-compact-split.txt)／
  [八槽AX](native-rover-extended-split.txt)记录actual ABI和Raw。左光栅存在材质／光照近似，不要求RGB一致。
- 实际0SPP切换瞬态也捕获到[返回四槽](native-rover-compact-transition.txt)与
  [返回八槽](native-rover-extended-transition.txt)：作业ABI与仍显示的旧ABI分别标明，Split保留旧完整比较图。
  工具返回为AX diff，不能据此推导严格输入p95；完整帧截图证明完成状态。

本段补齐缓存版的真实启动、ABI往返、Split、旧图标签与SavePanel／严格回放。Raw仍有有限SPP噪声，
不是全画质／运动／driver峰值内存验收。没有Cell Web运行、物理device loss或跨平台性能保证。
