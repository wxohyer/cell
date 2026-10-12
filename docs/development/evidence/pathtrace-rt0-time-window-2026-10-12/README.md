# RT0 收尾 V02：同采样窗口的线性捕获

2026-10-12，基线`f9756be4`。本版补齐RT0“同耗时图”所需的Host采样窗口机制，
不关闭完整RT0矩阵、旧原件恢复、全部分段或全生命周期预算。

## 行为

Native headless新增`--comparison-seconds 0.001..3600`，仅作诊断，要求
`--capture-npy`、`--performance-report`以及原冻结Denoise Off。
时间窗口从采样pump开始（不包含来源/adapter/管线setup），使用真实Host Instant。
到期在下一次真实完整sweep退休后、下一次encode之前暂停，并沿原snapshot排空读取。
目标SPP、相机、种子、采样、算法、ABI和来源保持，不抢占已经提交的GPU批次。

报告`complete`指合格报告和诊断产物完成，`actual_output.target_complete`才表示冻结目标完成。
采样窗口、完整轮次停止及排空耗时分别记录；暂停图不是目标完成图。既有capture本就明确
保存actual_spp/requested_target_spp。到原目标先完成时沿原final readback，不为凑预算空等。
普通路径仍按目标SPP完成，timeout仍cancel并失败，不把其失败产物变成成功比较图。

## 测试和实际运行

[源码/构建/测试证明](source-and-validation.json)：Arena lib162passed／0failed／15ignored，
包括5个pure时间/边界测试；headless6passed；Nativebuild和独立wasmcheck均通过。

Apple M4／Metal，原Cornell256²/16SPP/seed7/6bounces/transparent/Off：

- 默认模式与V01 PNG、beauty、albedo、normal、samples **五类全部字节一致**；[证明](normal-byte-proof.json)。
- 0.05秒窗口捕获完整1SPP，原target仍16、target_complete=false；[报告](timed-performance.json)。
- 10秒窗口中原16SPP先完成，target_complete=true且没有比较snapshot；五类payload仍与默认相同。
  [端点报告](target-first-performance.json)。
- 五次独立重复均1SPP、beauty相同SHA；采样+排空约0.0598–0.0737秒。
  [重复证明](five-repeat-proof.json)。GPU不抢占/完整轮次解释超出，不能宣称硬实时或精确GPU耗时。
- 原材质球seed11和Rover seed13/原GLB/HDR/light-box串行机制捕获分别2SPP/1SPP，
  原target16/来源保持、invalid0。[材质球](materials-performance.json)、[Rover](rover-performance.json)。
  两个较早并行试跑仅留Q，不纳入本版稳定时长或比较结论。
- 非有限预算在加载/发布前拒绝，[原错误](invalid-option-proof.json)保留。

![Cornell真实1SPP诊断图](cornell-timed.png)

已目视检查；它是固定采样窗口的噪声基线，不能代替独立画质门。
这些Metal运行沿旧Validation scope；不新增“所有GPU故障类型已强制实测”声明。

## 计量和生成物

新增Host已管理CPU ledger used/peak/limit，包含报告阶段。它不覆盖外部loader/allocator/driver
或整进程RSS，不关闭11项Missing。默认stage clock与combined读回口径保持；比较模式另记录
sampling_to_comparison_and_final_readback，不把它说成target完成。

完整运行日志、NPY、snapshot和binary在
`/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v02`。
下一版继续RT0-02：默认关闭的来源/prepare/BVH/upload/first-frame/readback观测，
然后恢复旧归档并运行原完整source/seed/冷暖矩阵。原门不降低，旧参考不更新。
