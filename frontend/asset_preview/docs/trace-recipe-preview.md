# 配方光追生产者

`TraceRecipePreview` 在现有 `UiGpuFrame` 中编码有限的 Core `RenderJob` 批次，
由 `asset_preview/pathtrace` 启用。它不读项目/作者正文，不创建 device，不提交 queue，也不 poll 或等待。
源码：[生产者](../src/trace_recipe_preview.rs)、[不可变输入](../src/trace_recipe_data.rs)。

## 核心类型与来源

| 类型 | 职责 |
| --- | --- |
| `TraceRecipeHostInput` | Host 工厂交接的完整配方、已配置 Model、PreparedScene、相机及准入 owner |
| `TraceRecipePreviewData` | 不可变输入及 keepalive，维持冻结来源与预算所有权 |
| `TraceRecipeAllowance` | 当前 Host 帧给予的有界 CPU/GPU 工作额度 |
| `TraceRecipePreview` | 有界 active/retiring 任务、批次、图像发布与来源退休 |
| `TraceRecipeStatus` / `TraceRecipeState` | 状态、工作采样与已显示来源的独立反馈 |

`new_from_host` 核实完整小参数、B/P、相机映射、尺寸和结构；
不重读/重哈希几何来认证 Host，configured/prepared 一致性由授权工厂保证。
`retained_owned_cpu_upper_bytes` 扣除借用的旧输入 O，保守上界不等于 RSS或授权凭据。
当前普通输入只消费 Stage None、Source/None lighting、Denoise Off；OIDN 明确报错。
环境强度/旋转只应用一次，相机复用 Core 的 `(recipe_origin - B) - P`。

## Host 调用顺序

1. 通过统一 CPU 账本冻结并准入输入，调用 `set_data`，设置 waker 和暂停状态。
2. Host 正常 poll 后调用 `retire_with_image_admission`；分配 CPU 图前预留，冻结 Arc 后核验实际容量。
3. 取得公平额度后 `start_job`，每次 `encode_batch` 最多编码一个受限批次。
4. `encode` 接入窗口共享帧；由 Host tracked submission 提交，并在真实完成回调后生成批次回执。
5. 继续正常唤醒/退休；暂停阻止新采样，已经提交的工作和最终图仍须排空。

最多保留一个 active 和一个 retiring job；快速第三来源等待旧任务排空。
每 job 保留当前 resolve、working、pending publication、front 四种 DTO，
连同 desired 最多枚举九个引用，再按 Arc 去重，不建立无界来源映射。
`invalidate` 撤资格，`set_data(None)` 清输入；关闭/隐藏后仍按 Host 策略处理回执与图片注销。
未提交 encoder 被丢弃时报告放弃，不能伪造完成。旧 job 取消前 reset，使旧 map 排空而不分配发布图。

## Web 管线与设备退休

wasm 先请求共享 `PathTracer::prepare_pipeline(..., Compact4)` owner；相同 key 合并同一缓存任务。
Preparing 不建 job/不采样，等待真实异步完成通过 Host waker 继续，不持续 GPU 轮询。
Ready owner 在建 job 时命中原缓存；原 input、generation 和 device domain 同时匹配才消费结果。
过期或取消的 preparation 占用原两个有界槽直到真实 settlement；取消不等于 Promise 已完成或额度已释放。
浏览器编译器、驱动和 wgpu 隐式分配不属于完整 RSS 保证。

设备预算终止失效时释放生产者 active/retiring owner，真实 GPU 生命周期仍归 FramePins/device domain。
恢复需 Host 提供有效 domain，先清输入再安装当前授权来源；这不宣称能立即释放物理显存或恢复真实设备丢失。

## 采样、显示与受控计划

完整身份、基线、租约、Model/环境及 prepared/configured Arc 决定可复用输入。
相机、seed、深度、环境采样和配方尺寸重置采样；曝光/profile/SPP/batch 可复用准备阶段，
曝光/profile 保留采样 epoch。相同 key 却不同完整定义（含 origin 有符号零）拒绝并清理。

配方尺寸决定采样图，视口/DPR 只决定 ≤2048/device 上限的等比例 resolve 目标。
working、pending 和 front 各保留真实源 DTO；旧 front 可在热切相机时继续显示，
状态必须分别说明来源与 SPP，不能用当前 desired/工作样本数给旧图改标签。
只有最终样本及已准入 CPU 图完成才算 Complete。稳定空闲不制造回读票据或永久重绘。

Host 可交接与 PreparedScene Arc 精确匹配的共享 `RecipeRenderPlan`，
当前受控路径只接受 renderer 固定 normal-view R1 profile。
受限 job 不开启 Core presentation，而在 Host 帧上传已完成 CPU 图到独立 sRGB 目标；
先做转换/上传准入，真实提交完成后注册，放弃则失败退休。
固定输出尺寸仅居中适配，不为每个视口新增图像；新采样计划需重新取得资格。
NoWake map 以进程唯一 Host polling ticket 排空，绘制挂起也不能停止退休，恢复时保留一次重绘。

## 验证入口

```bash
cargo test --locked -p asset_preview --features pathtrace --lib trace_recipe
```

CPU 生命周期检查完整键、两槽压力、取消/过期 Ready、未知失败和一次进展信号；
显式 GPU/浏览器检查真实编译、共享帧、完成/放弃、回读与空闲唤醒。
本生产者不提供 OIDN 执行、文件导出或第二套调度器。文档层集成见[光追模式](trace-recipe-document.md)。
