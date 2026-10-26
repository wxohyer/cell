# 配方文档光追模式

`RenderRecipeDocument` 默认光栅；启用 `asset_preview/pathtrace` 后，工具栏提供光栅/光追、
暂停/恢复/取消。这些操作仅改变视图会话，不创建作者 Command、Draft、dirty 或历史。
源码：[文档与 RecipeTraceView](../src/render_recipe_document.rs)；批次实现见[生产者](trace-recipe-preview.md)。

## 资格与生命周期

`PreviewProjectPort` 提供完整授权输入。`TraceRecipePreviewData` 必须通过与光栅相同的作者基线、
项目/资产身份、候选代际与视图租约校验；缓存 baseline 只用于比较。

| 状态或操作 | 处理 |
| --- | --- |
| Ready | 安装当前 DTO，遵守用户暂停状态 |
| PendingBusy | 保留有界 desired/current/front/retiring owner，暂停采样、撤调度意图并清外部图 |
| Unavailable、错误、基线变化 | 撤销生产者资格，旧已提交工作沿回执路径退休 |
| 隐藏或切光栅 | 撤光追意图，Host 继续回收隐藏任务并计入 CPU 预算 |
| Cancel | 清 desired/Host 请求，保持取消；再次选择光追才重启 |

清除请求携带资产 ID，非活动文档不能取消其它活动文档的 lane。
暂停保留已有样本；OIDN 当前明确 Unsupported，不能把 raw 图标成降噪成功。

## Host 统一 CPU 预算

所有受管上界经 checked arithmetic 共用 512 MiB 上限，本视图不另建内存池。
自身上界包括：去重 DTO 的 `retained_owned_cpu_upper_bytes`、实际 CPU 图容量和 Arc 头、
两个有界 job-control 预留（含未来/退役任务及每份 64 KiB 元数据）、
最大下一回读图，以及 16 MiB 帧打包预留。配置更大的帧预留时拒绝新任务。
DTO 自身不重复计入借用的旧输入 O；保守上界不是进程 RSS。

Host 必须合计所有保留文档，包括隐藏文档：

- 将各 `trace_external_cpu_upper_bytes()` 合计一次交给 Controller。
- sync/退休/encode 前，用 `set_trace_other_document_cpu_upper_bytes` 提供其它文档总和；
  此值不进入自身 getter，避免递归重复累计。
- 在 CPU 图数组分配前准入，在冻结 Arc 前复核实际容量；溢出/超预算明确拒绝。

## GPU 调度与唤醒

Host 提供 waker，文档复用共享 `GpuWorkScheduler` 的 Interactive 客户端。
新工作同时需要 CPU 准入与真实 permit；隐藏、未授权、暂停或绘制挂起时撤队列意图。
每批像素临时限制为配方请求与客户端 quantum 的较小值（当前 Interactive 为 262144），
编码后恢复原请求，不修改作者 SPP、seed 或 batch 设置。

真实批次进入共享 encoder 后，permit 随提交完成回调释放；未提交 encoder 丢弃时释放，
没有批次的帧立即释放。本包不创建 device/queue、不提交、不阻塞 poll/readback。
Host 正常 poll 后，对全部保留文档调用 `retire_trace_after_host_poll`，该方法自身不 poll 或等待。
部分 tile 的真实回执可产生一次继续工作信号；重复读取 `needs_encode` 不算进展。
稳定 Complete/Paused/Cancelled 不持续反馈重绘；隐藏退休只保留必要的 polling ticket。

## 显示与验证

配方尺寸决定采样；视口/DPR 只影响保持比例的显示目标。曝光/profile 可重新 resolve 既有样本。
工作 epoch/SPP 与已显示 raw front 的来源、epoch 分开报告，不把旧图标成当前候选的新采样。
完成必须有 Core 已完成样本及最终准入 CPU 图，encode 本身不是显示完成证明。

```bash
cargo test --locked -p asset_preview --features pathtrace --lib trace_recipe
```

检查真实工具栏动作、Busy/Ready、撤权、完整键、预算/溢出、permit 和回执消费。
显式共享帧 GPU 测试另验 quantum 拆分、提交/放弃、输出像素和稳定空闲；
Host 安装、Project 授权、Native/Web 窗口仍需独立验收。
