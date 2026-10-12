# M44 Native 导航诊断只读审查

日期：2026-10-07。基线：`53228bf0` 上的 WIP。只读生产主体；collector owner 正在增加的测试未作为已通过证据。未修改源码、未运行 Cargo、GPU、窗口或测试。审查期间主代理修复了下述配置身份问题，本报告已复读该修复。

## 结论

当前 Native 接线未发现新的确定阻断。默认关闭路径、导航身份、旧 front 排除、外部图注册与 Queue callback 的阶段区分基本成立。配置中的目标 SPP / tile 校验遗漏已经补上。Collector 仍有三个独立边界需明确，其中显式 `_at` 时钟逆序可直接由公开 API 构造；它不等于当前 Native `_now` 链路必然出错。

## 审查期间确认并修复的问题

### P2：请求记录的 SPP / tile 未参与后续身份校验（现已修复）

`NavigationRequest` 保存 `requested_tile` 和 `target_spp`，原 `validate` 只比较相机、TraceSettings、尺寸和 owner。导航后改 SPP 或批次预算，旧请求仍可能接收新配置结果并计为成功，报告却保留旧值。

当前 [navigation_diagnostics_controls.rs:351](../../../../arena/raytrace/src/app/navigation_diagnostics_controls.rs) 已增加 `app.frame_budget != request.requested_tile` 与 `app.target_spp != request.target_spp`，不一致时以 `configuration_changed` 取消。SPP 和批次预算 UI 入口分别位于 [app.rs:1433](../../../../arena/raytrace/src/app.rs)、[app.rs:1497](../../../../arena/raytrace/src/app.rs)。这里只确认源码修复，没有运行新增回归。

## Collector 待明确边界

1. **显式时间 API 可输出逆序但仍 valid 的关闭报告。** `snapshot_at` / `close_snapshot_at` 没有检查传入时间是否早于 origin 或已记录的 `latest_event`。先记录 t10 完成，再传 t5 关闭，可使关闭时间早于完成，同时 `valid` / `complete` 仍取决于事件计数而不是这个矛盾。`seconds()` 的饱和差不会暴露错误。建议显式时间入口拒绝或标记 inconsistent。Native `_now` 在持锁后取时，不走这个逆序路径。
2. **Preview completion 的统计可能受 Full callback 到达顺序影响。** `finish` 把非 Pending 状态一律视为 late；若 Full 先将记录设为 Completed，随后正常到达的 Preview callback 也会被排除出 reached/pXX，即使没有 supersede、cancel 或 close。应补 Full-before-Preview 合同回归，或明确证明并约束该事件顺序。未将它写成已观测 Native 失败。
3. **两种 NoOp API 的分母不同。** `no_op_now()` 只计 attempted/no_op_count；`mark_no_op_now(token)` 保留的记录仍进入 visible_retained 和 phase eligible。当前 Native 调用前者，因此不是当前 App 的确定缺陷；若后者继续作为公开 collector API，需统一或明确两者语义。

上述定位均在 [navigation_diagnostics.rs](/Volumes/App/worktrees/ca75/Cell/arena/raytrace/src/navigation_diagnostics.rs) 的 `State::finish`、`State::snapshot`、`phase_summary`、`snapshot_at`、`close_snapshot_at` 与两个 NoOp 方法。WIP 正在变化，主体哈希见末尾；后续修改应复核，不能沿用本报告的源码通过判断。

## 核对结果

| 关注点 | 只读证据与判断 |
| --- | --- |
| 默认关闭 | App 字段初始化为 None，只有 `RAYTRACE_NAVIGATION_REPORT` 显式设置才创建 owner。各 hook 在 None 时早退；`navigation_started` 在读取时钟前先检查 None；不预留 collector、创建 callback 或输出文件。 |
| 250ms 与调度 | 新 hook 未改导航后的原 `last_navigation` 设置、250ms 判断、128px/3-bounce 预览规则、`advance` / queue / pause / tile 策略。开启诊断会有必要的 CPU 观察开销，不能称零开销。 |
| 语义输入 | 只在 Orbit/Pan/Zoom 的设备无关 `ViewportIntent` 上记录；未新增键鼠/平台事件解释或 Project 写入。 |
| Request/scene/job/device | session+sequence+slot generation token；Prepared/Device 通过 Weak owner 身份递增；Job replacement 独立递增并取消 active。初始创建、ABI 重建、来源与设备更换都有相应 hook。Weak 不保留 Scene/Device 的强 owner。 |
| 材质和完整 Trace 配置 | material generation、ABI、render mode、相机全字段位模式、TraceSettings 穷举字段、preview/full 尺寸，以及修复后的 tile/SPP 一起校验。未来新增 TraceSettings 字段会触发穷举解构编译检查。显示 EV/profile 在实际 registration 时另行记录，不能将其误读为请求开始时的值。 |
| A→B→A / 旧 front | 要求 `front.epoch > epoch_fence`，同时匹配材质 tag 与全 view；旧 A front 即使参数相同也不能用新 A 的起点计时。Preview / Full 相同配置进入 Equivalent，不虚构两个阶段。 |
| 发布与注册 | `observe` 只记录 Host 观察到的 GPU-completed tracer front；frame 冻结 token/phase/epoch/view。`encode_previews` 前后实际注册的 ExternalImageTarget Arc 变化才进入 registration，随后再次验证身份。无尺寸、失败、Split 等待、旧图保留都不会仅因 tracer 有 front 而算注册。 |
| 注册与 GPU completion | registration 只记录 registry 改变；成功端点来自该次 `frame.encoder.on_submitted_work_done`。没有用 `Queue::on_submitted_work_done` 在事后追认别的 encoder，也没有把 registry 变化直接计作完成。 |
| Callback owner / 弃置 | Guard 仅保留 CPU collector owner、token、phase、registration ID 和 finished 标志；不捕获 App、Scene、Domain、GPU Buffer 或 Texture。未提交 encoder 的 closure 被丢弃时，Guard Drop 记 abandoned；没有为等待诊断新增 GPU 资源生命周期。 |
| Supersede/cancel/close | `_now` 在同一 mutex 临界区取时并改变状态。后到 completion 不会把 superseded/cancelled 恢复为 Completed；后到结果保留 late 证据。关闭导出冻结一次，pending guard 会令 complete=false；晚到 callback 只更改内存 owner，不重写文件。 |
| 容量与分母 | 固定 256 槽，不覆盖旧记录；超额计 dropped_capacity，truncated=true、complete=false。visible dropped 保留在 all-visible-attempts 成功下界分母中，不伪造其结果。 |
| pXX | nearest-rank p50/p95/p99 的最多 256 个 retained 样本计算正确。各阶段 reached 分位数与最终成功条件分位数分开；失败、缺失、截断另报。不能将成功条件 pXX 解读为所有输入的响应分布。 |
| Native cfg | App 与 collector 均受 `not(target_arch = "wasm32")` 门控；本轮没有验证 Web 编译，也没有声称 Web 集成。 |

## 完成阶段必须保留的解释

| 端点 | 可以说明 | 不能说明 |
| --- | --- | --- |
| publication observed | Host 已观察到符合请求身份的 tracer 完整 front | 外部图已注册、UI encoder 已完成或屏幕显示 |
| registered | 符合身份的 front 已被编码到并登记为对应外部图候选 | encoder 一定提交或执行成功 |
| UI encoder done | 对应该 encoder 的 Queue completion callback 已到达 | GPU timestamp、OS compositor / scanout、用户看到的帧或真实输入到屏幕延迟 |
| report complete | 会话已关闭、没有 pending 可见请求/guard、截断或 inconsistent；终止失败可仍存在 | 所有渲染成功或所有画面已显示 |

`valid` 是事件一致性标志，`complete` 是诊断收束标志，二者均不等价于屏幕验收。默认关闭输出等价、真实 encoder 弃置、callback/关闭并发与 A→B→A 仍需主代理执行对应测试或窗口验收；本报告未代跑。

## 生产主体指纹

以下 SHA-256 仅覆盖各文件首个 `#[cfg(test)]` 之前的 UTF-8 文本，避免将并行添加测试误当成已审主体。

| 文件 | SHA-256 |
| --- | --- |
| `arena/raytrace/src/navigation_diagnostics.rs` | `e01520ebaae41bf1be2e52f85741a101fc1c84d5dd2265babe386d2b8732b60d` |
| `arena/raytrace/src/app/navigation_diagnostics_controls.rs` | `fb1c9e6c6b2f2c1d43ff661aa18cb930a25220cad990b251913fd2aebdfcb7ec` |
| `arena/raytrace/src/app.rs` | `41d756414fdcf602ceabcaa4060800b870ac4355d14f9df1421ba64c1d3df706` |
| `arena/raytrace/src/app/buffer_abi_controls.rs` | `8b8888fc6f63b9f926383f970afd0a2ec86bd726cd3a93364a588421d5c5d2d8` |
| `arena/raytrace/src/lib.rs` | `203becf29de42bbbc2dc1f5eac752540bd3f5169ac64a2a264a83cddc6e85fdf` |
