# 历史像素分歧的同行复核

基线为生产提交`536a59eb`，Apple M4/Metal，两ABI，原四fixture、16²/2SPP/seed137。
独立GPT-6.1 Sol轻度代理实际运行事件GPU诊断；生产负责人只读复核所有raw与f64记录，
主代理复核verdict、样本事件、原门失败和应用源身份。

## 已确认

- 每ABI case0/1/2/3变化像素为5/3/2/0，两ABI总20个像素、20个分歧事件。
- 8/8组actual完整Pixel96与plain replay逐字一致，20/20组logging首256完整Pixel96
  与plain一致；包含compensation。
- 8/8组恢复旧可见性的clone完整Pixel80与frozen一致。old/current除sumRGB前12bytes
  外所有字段逐字一致；原历史门实际失败6/8组，未改reference、fixture或阈值。
- 20个旧blocker均精确等于所采样mesh primitive：light index2/3、instance3、triangle0/1。
  全部old blocked=1、new blocked=0。
- 独立f64旧线段均命中selected emitter，t范围约
  `[0.9999905778,0.9999992287]`；新段没有selected交点，也没有其它几何候选。
  这里无需Alpha或背面假设。源克隆内存和事件容量都有硬上界，溢出即失败。

由此确认这些特定历史RGB差异是旧自遮挡修正，不能归为编译重排；恢复旧错误不能作为
当前可见性修复的要求。原门继续保留真实失败，当前行为由独立物理和遮挡门验收。

## 范围

old-direction-tagged clone同时启用finite q路径，不是只改变identity的单变量实验。
结论限本次fixture与设备，不构成任意几何或跨设备的完备数值证明。
随后radiometry发现的catcher mesh非零遮挡属于另一待收敛问题，本记录不能替代其验证。

原始本机收据为任务根`qa-historical-events-gpu.json`，事件、raw、world geometry及
source clone在任务根`gpu/historical-events/`；均将由最终归档索引记录SHA。
