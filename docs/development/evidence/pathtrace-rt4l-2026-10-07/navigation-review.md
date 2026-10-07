# M45 固定导航轨迹与250ms分支：独立只读复核

- 基线：`27a6249f`，分支`raytrace`；复核仅限 `arena/raytrace/src/app/navigation_diagnostics_controls.rs` 的本轮 cfg(test) 变更及指定生成物。
- **未发现确定的提交阻断，可按测试与证据边界提交。** 本轮未修改生产源码、未重新运行CPU/GPU/CUA。
- 已读 `rt4l/controller-gpu-01.log`：两项显式GPU测试实际执行，2通过、0失败；不是ignored/0-tests结果。
- 已读 `runs/fixed-trajectory-86817-1791373297985839000/summary.json`：6个fresh App/job/UI运行、每ABI3次重复、每次6个真实语义intent，共36个full检查点；真实device为Apple M4/Metal、8 storage、无Window/surface。

## 测试真实性与断言

固定轨迹经生产`navigate`、`pump`、`encode_gpu_frame`、external registry和GPU resolve提交/Queue callback，未替换Core采样器或完成guard。16px/正交旧fixture被明确重新资格为Cornell透视、256²/16SPP、seed81、六反弹；基线先完成并登记resolve目标，初始resolve创建不进入请求时钟。

新registration出现时独立断言publication存在、encoder_done尚未出现，实际提交与wait后再检查阶段顺序。每个full检查点确认全像素16SPP、无invalid、Raw/guide有限且有非零输出；相机/settings及little-endian Raw/albedo/normal/sample SHA跨重复与ABI一致。此证明确定性/路径一致性，不证明物理真值。

跨250ms两case仅将Host `last_navigation`显式回拨251ms：第一case有真实旧view在途batch，恢复后实际工作尺寸全为256且preview未到达；第二case真实完成128px低清sweep/publication copy，Host退休先发布旧低清front、同时工作视图已恢复256，之后preview/full注册与callback均到达。Core readiness、epoch、GPU receipt未被伪造。

## 必须保留的资格与未覆盖范围

- `gpu_frame` helper只编码App producer/resolve路径，没有UI mesh绘制、Window、compositor或scanout；callback不能称实际屏幕响应时间或完整GUI输入p95。
- 固定轨迹逐intent等待full16完成后才发下一个intent；不是突发连续手势、OS输入路由或用户频率下的supersede压力测试。
- 同一个warm Metal device固定compact→extended顺序，仅3对重复/每ABI18请求；nearest-rank p95/p99在n=18时均为样本最大值。不能据此宣称总体置信度、纯GPU时间或普遍Extended8收益。
- 251ms回拨是机制fixture，不是自然GPU负载耗时超过250ms的实测，也不覆盖249/250ms精确相等边界。
- 不据本测试确认真实Native闪烁、停顿根因或跨设备/平台行为。已有摘要的conditional latency、arrival率、warm/blocking-driver限制应保留。

主代理另已报告CPU133、格式/文档检查通过及生产cfg(test)前缀/compiled source hash验证；未由本次审计重复运行。无需为本结论扩大验证或修改生产逻辑。
