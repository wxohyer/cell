# Recipe 预览读取与前景基线查询

Recipe 的作者正文与资源读取共用原 ProjectSession。预览 worker 正在读取时，
文档逐帧基线查询不能继续触及 Session 的 metadata 权限或 cursor 短锁：严格异步 reader
可能在下一次读入时得到 Busy。同步 UI 查询属于前景动作，不会出现在另一个后台 lane 的
任务计数中。

`render_recipe_preview::recipe_preview_baseline_state` 在 Root task、外部操作或自己的
Recipe worker pending 时返回 `PendingBusy`。这不会授予 cached baseline 权限，也不会
把比较用的旧 baseline 当作当前图像资格。Frontend 文档暂停显示资格并保留 desired
candidate stamp；真正 Permission/版本失效仍为 `Unavailable` 并退休旧候选。

worker 回执完成后，Host 按原完整 baseline、Session/cache、视图租约、候选代次和依赖
权限核实，再返回 `Ready`。安装仍使用第一次成功 live key，不在同一安装中再查一次
可能 Busy 的 key；不会增加重试上限来掩盖争抢，也不会引入新的 Session、作者正文或历史。

## 回归

`render_recipe_preview_busy_tests::recipe_worker_pending_baseline32_queries_zero_then_fresh_ready_actual_input`
通过委托真实 Session 的 transport 控制实际 FrozenRecipeInput worker 的作者读取时点。
32 次前景查询均为 PendingBusy、保持同一 Draft generation，前景线程查询计数为零；
释放后实际 factory 读取真实项目并安装同代 Draft，随后真实权限/cursor 查询恢复。
transport 只延迟读取，不构造作者正文或权限成功结果。

Root 实窗 db358 包曾记录 freeze-result Busy，而日志记录发生在任务完成/slot消费后，
因此 tracked flags 全 false 不证明不存在前景 getter 竞争。这是该风险的源代码与受控
验证；旧同字节白屏在后一次日志运行中未复现，不能将其归因本修复已解决。
