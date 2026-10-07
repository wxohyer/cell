# RT4g：显式 Extended8 与同算法四／八槽验证

日期2026-10-07。基线`428c2484`，默认仍Compact4；没有恢复已拒绝的HC01冷热布局。

## 正式接线

PathTracer／RenderJob新增显式new_with_abi，旧new默认Compact4。要求实际Device8个
compute storage槽，不足8时构造前明确拒绝；不隐式重创Device或改变材质能力。
canonical PreparedScene保持AoS288T、typed＋packed记录和texels；两ABI借同一所有者
的slice，不增永久CPU payload。

| binding | Compact4 | Extended8 |
| --- | --- | --- |
| 0 | uniform256B | 同一uniform256B |
| 1 | 三角形AoS | 同一三角形AoS |
| 2 | packed nodes／instances／materials／lights | typed nodes |
| 3 | texels含纹理／HDR／固定BSDF表 | typed instances |
| 4 | Pixel80B | typed materials |
| 5 | — | typed lights（空时descriptor80B） |
| 6 | — | texture／HDR slice |
| 7 | — | 同一固定BSDF coefficient尾段 |
| 8 | — | 同一Pixel80B |

source shader按types／ABI bindings／共同trace/sampling/BSDF组合，共享积分、求交、滤波与
NEE/MIS；4读取packed、8直接typed，BSDF表4用canonicaloffset／8用slice内0。
只改ABI取数，不按布局提供不同物理模型。上传预算、FramePins、receipt、camera／resize复用
保持；材质patch4在records buffer＋offset，8在materials buffer3＋material*320+32。
逻辑有效载荷两布局sum相等；空数组minimum及多四资源另计。原512MiB CPU／GPU consumer、
128MiB每binding／Host2GiB限额不升；buffer_descriptor_bytes是请求的logicalbuffer尺寸，
不代表driver工作集或真实RSS。

CLI新增`--buffer-abi compact4|extended8`；SnapshotCapture默认freeze4、可freeze_with_abi。
严格已知renderer profile精确锁ABI和对应shader SHA，canonical prepared profile/digest相同。
回放不能通过flag覆盖，也不能依设备能力换布局。performance report记录requested/resolved、
请求来源、actualDevice槽数、3/7 scene与4/8 storage以及逐binding有效payload／descriptor bytes。

## 实际验证

- [CPU1](cpu.log)：typed与packed对应、LUT恰好一次、slice指针确实借owner、payload总字节一致。
- [EXACT4／EXACT8 GPU3](gpu.log)：Apple M4 / Metal，4设备拒8且默认4出图；8设备两布局
  两sampling profiles的beauty／alpha／guides／receiver／samples逐bit一致；
  Opaque／Mask／Blend、UV0–3、mappednormal/emission、HDR、解析灯／发光面；
  patch／tag73、camera不重新scene上传、40×24resize、恢复原view后同seed一致。
- [默认路径](compact-regression.log)：Job17／shader1通过；[Arena](arena.log)112＋headless5通过。
- [Core wasm](core-wasm.log)、[Arena wasm](arena-wasm.log)、[feature-off](feature-off.log)、
  [Native headless](native-build.log)编译通过。真实WebGPU未运行。
- 30次同一冻结程序配对：三场景各5对，256²64SPP seed81、Raw、新进程、相同已有来源缓存。
  全部PNG／4NPY跨布局与重复逐字节一致；全部frozenparameters／source receipts、
  prepared profile／digest／resolveSHA同；trace／renderer profile按ABI不同。
  [完整计划](plan.json)与[分析](analysis.json)记录identity／payload／资源和范围。
- [独立审阅](abi-review.md)未发现确定新缺陷，无全payloadCPU副本、旧新／resize重叠依实际lease计账。
- [严格回放](replay-proof.json)：Rover8 PNG／recipe／4NPY逐bit一致，实际ABI8；
  [override拒绝](override-rejected.log)无PNG。另materials＋无灯的真实CLI
  [空light报告](empty-light-performance.json)确认binding5 payload0／descriptor80B。

## 性能观测与范围

每variant n=5，Host墙钟p50秒，4→8：

| 场景 | 采样至目标＋最终读回 | run入口至PNG发布 |
| --- | --- | --- |
| cornell | 3.5959→1.9958 (-44.5%) | 3.7057→2.1146 (-42.9%) |
| rover | 1.2178→0.8951 (-26.5%) | 2.1539→1.7665 (-18.0%) |
| instances | 0.5581→0.4724 (-15.4%) | 0.6890→0.6077 (-11.8%) |

有显著本机收益，仍保持默认4兼容，8由明确请求选择。不是纯traversal、GPU timestamp
或跨设备速度保证；过程含host encode／poll／准入／required readback，缓存／thermal状态
不控制。CPU retained与有效payload均相同，资源数多4；没有内存压缩、峰值RSS、输入p95、
全大室内／Windows／Linux／浏览器GPU验收。

## 失败记录与纠正

初GPU harness等待超时，保留[原日志](gpu-initial-failure.log)；真实CLI随后明确发现
Extended shader的load_visibility_material仍直接读取四槽records，见
[原解析错误](shader-initial-failure.log)。修复为ABI各自可见性读取、共享VisibilityMaterial type。
测试新增初始化poll/pop即时验证，避免parser错误到最终超时才暴露；60秒与bit门槛未放宽。
复核正式Core发现upload-only也返回Some(EncodedJobBatch)，None是无编码早返回；
因此生产Host丢None encoder并非本次确认bug，未为该误判改生产Host。最终harness依Core
Some guard提交，无冗余空提交，GPU3重新通过。

完整生成物／冻结bin／NPY／日志在`/Volumes/App/codex/Cell-raytrace-qa/rt4g/`。
当前Native工作台选择／成功ABI回滚／GUI实际快照验收另段推进；没有实现ReSTIR。
RT3剩余、RT4压缩／refit／调度与RT5–RT9继续。
