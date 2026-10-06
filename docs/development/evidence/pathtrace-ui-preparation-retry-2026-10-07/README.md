# UI准备失败后的空闲恢复

2026-10-07，基线`7de19409`，Apple M4 / Metal。范围是共享EUI Host的显示恢复，不修改作品、
输入语义、UI正文或渲染积分算法。完整运行输出在`/Volumes/App/codex/Cell-raytrace-qa/rt3n/`。

## 确定性真实GPU复现

实际UI先上传蓝色矩形，再生成最新红色CPU mesh。真实producer命令及公开FramePins提交占用
在途帧预算，新mesh的production `prepare_frame`明确返回“submitted frame count exceeded”。
测试在producer encode阶段控制已确认GPU完成的回执退休，随后旧蓝色UI通过production
`submit_tracked`成功提交；共享UploadScheduler完成代数没有变化，Dirty调度返回Wait。
GPU读回证明旧蓝色完整保留，但没有新的输入触发最新红色上传。

[修复前日志](preparation-gap-before.txt)记录上述交错。人为控制的是真实回执的Host退休时刻，
没有伪造prepare错误；没有创建Native窗口，也不证明该交错在用户窗口中的发生频率。
不能把它当作M26停滞截图的已确认根因。

## 修复

Host独立保留UI preparation恢复需求。准备失败前已有在途帧，且错误属于可以由其退役解除的
槽预算拒绝／Busy时，登记需求；旧帧成功提交不会清除它。
活动窗口等待既有帧全部退休后请求一次重绘；下一次prepare仍传入最新mesh，即使CPU dirty
已消费。prepare成功清除需求，遮挡保持需求、恢复后继续，设备失效清除。

没有既有在途帧的失败，以及尺寸／pin上限、身份冲突、overflow等固定错误，不自动反复重绘。
该保守策略不承诺恢复所有预算配置错误；新输入或其它真实状态更新仍可重试。
Native沿用现有device poll；Web在本次旧UI提交之后为该独立需求注册completion wake，
避免回调早于自己提交的退休边界。编译已验证，浏览器运行另验。

字节／资源数预算不足没有被当作必然可由在途帧解除；当前恢复等待整个device domain空闲，
不承诺在另一个持续提交的共享consumer下的公平性。该限制留给RT4调度验收。

## 验证

- Host普通CPU37项通过，新增4项覆盖一次wake、遮挡恢复、成功/失效清理和永久错误无循环。
- 显式真实GPU1项通过：同一复现输入、旧蓝色成功后仍保留需求、无新输入产生一次恢复wake，
  最新红色mesh重新准备并读回红色，成功后回到Dirty Wait，见[修复后日志](preparation-gap-fixed.txt)。
- Host wasm编译通过；共享调用方Arena CPU与Native构建结果另存本目录。
- 没有新Native故障注入、Cell WebGPU运行、Windows/Linux或物理device-loss验证。

既有输入、clipboard、AccessKit、标题栏和资源公平调度回归保持；AX仍在GPU提交前发布，
不能将无障碍树更新等同像素已呈现。后续进入RT4成本分段与有界几何优化。
