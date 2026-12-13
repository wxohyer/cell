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
配方预览支持 Stage `None` / `Parts`、Source/None/Lights 照明与 Denoise Off。配方的 OIDN 降噪由 Native CLI 导出链路执行，桌面模型浏览器另有独立的完成帧开关。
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

## 采样、显示与零延迟调节

完整身份、基线、租约、Model/环境及 prepared/configured Arc 决定可复用输入。
相机、seed、深度、环境采样和配方尺寸重置采样；曝光/profile/SPP/batch 复用准备阶段，
曝光 EV 与显示曲线（`RecipeDisplayProfile`）仅执行零延迟 GPU Resolve，保留采样 epoch 与已完成样本。
相同 key 却不同完整定义（含 origin 有符号零）拒绝并清理。

配方尺寸决定采样图，视口/DPR 只决定 ≤2048/device 上限的等比例 letterbox Resolve 目标。
working、pending 和 front 各保留真实源 DTO；旧 front 可在热切相机时继续显示，
状态分别说明来源与 SPP，不用当前 desired/工作样本数给旧图改标签。
配方预览在最终样本及已准入 CPU 图完成后进入 Complete。稳定空闲不制造回读票据或永久重绘。

模型浏览器复用该生产者，Host 按长边不超过 1024 的逻辑尺寸准备场景输入。GPU 帧提供实际视口与设备比例，决定[模型采样和显示尺寸](../README.md)。相机运动时临时降低采样尺寸，显示目标保持不变。切换尺寸沿用已上传场景，在新视角首轮整图采样完成前保留上一张完整图。模型视口以 GPU 发布为采样完成条件，只有启用完成帧降噪时才请求额外快照。相同整图轮次且显示参数不变时，复用已确认的显示结果，避免每个分块都执行全图降噪。

### 模型视口的路径终止

单独修改最大反弹次数时，[模型文档](../src/model_document_trace.rs)复用已提交的场景请求。
如果场景仍在准备，首次采样使用面板最新值。如果场景已经上传，生产者只重启采样，
保留上一张完整画面，丢弃旧采样和降噪的迟到结果。重复设置相同值保留当前进度。
这样无需为同一模型再申请一份场景内存，托管内存上限不变。

[模型页签](../src/trace_recipe_preview.rs)在创建和重置 GPU 作业时应用临时策略。
反弹上限为 1～3 时保持原样。上限更高时保留前三次命中，从第三次散射后开始对后续路径做概率取舍，
优先保留对画面贡献大的路径。采样目标、最大反弹次数、分辨率和降噪档位不变。
这能缩短多次反射的采样时间，同样的采样数下暗部噪声可能略有增加。
配方预览沿用作者配置的终止时机，模型视口不会把临时策略写回授权输入。

### 自适应背景采样

模型视口用整图轮次显示进度，目标 SPP 表示每像素样本上限。前 32 轮全部采样，
只对始终未命中几何、没有随机透明层、覆盖率未变且线性 RGB 各通道相对均值波动不超过
0.5% 的背景降频。均值按通道设置 0.01 的下限。第 32 轮写入前，64 个线程按前 31 轮的
记录共同判断，组内有不稳定像素就保留全组正常采样。通过检查的背景每八轮复查一次，
遇到变化的像素从此恢复正常频率。相机或场景重置同时清空判断结果。

跳过的轮次不改变实际样本数、均值或随机序号。回读、实时滤波及完成帧均使用真实逐像素
计数。诊断视图、配置接影的任务、配方预览和离线导出继续使用固定采样。

## 模型视口采样调整

仅切换渲染比例或目标 SPP 时，模型视口复用已有场景输入，首次请求尚未完成时也保持同一请求。实际采样尺寸由视口、设备像素比、比例和运动状态决定。提高目标时继续累积，目标低于已完成的采样数时重新采样。调整目标会取消旧完成帧降噪。配方文档仍使用配方指定的尺寸和样本数。

## 模型完成帧降噪

桌面 Host 在打开工程前为 [模型降噪](../src/model_oidn.rs) 指定可信 OIDN 2 库。只有启用了实时降噪、相机已静止且当前视角完整渲染达到目标轮次时，生产者才会申请一次快照。每个任务的回读序号、视图标记、采样 epoch、实际采样尺寸与私有结果通道共同隔离不同画面。运动、隐藏、重置、切换模型、修改目标样本数或关闭选项会取消旧处理。曝光与显示曲线直接复用线性结果。

macOS 模型视口的[后台预热](../src/model_oidn/metal.rs)等首张实时画面提交完成，再为静止分辨率准备一个独立工作线程和一个 OIDN 过滤器。线程在编辑器已有的 Metal 队列上用私有缓冲预跑一次，不读取当前模型的未完成采样。预热按后台优先级排队，完成帧按交互优先级申请执行。同步执行期间占用离屏调度许可，给 Host 的上传与呈现留出两个提交名额。预热可请求取消，已进入 SDK 的工作需要等同步调用返回才能退还资源。

拖动时取消未完成的预热，已就绪的静止尺寸过滤器可在松手后复用。关闭完成帧降噪、暂停或更换静止尺寸时退役旧过滤器。设备内存准入见[渲染侧约定](../../../render/docs/path-tracing.md)。预热未就绪、GPU 忙、预算不足或 Metal 插件不可用时，工作线程直接使用 CPU。Metal 过滤或结果验证失败时，对同一份未修改快照重试一次 CPU。已取消的结果不再发布。界面仅在成功回传后显示实际使用的 Metal 或 CPU。

Host 按实际像素尺寸将一张独占快照计入多文档共享的 512 MiB CPU 预算。取消后仍计入在途预算，关闭标签页后继续计费直到工作线程释放缓冲。SDK 内部分配不含在 Rust 布局上界中。快照按块回读，RT 过滤保留透明度、样本和阴影信息。工作线程完成后唤醒 Host，结果逐批上传，在最后一批 GPU 回执到达后更新显示。缺库、CPU 也失败或快照预算不足时保留实时预览。Web 和配方预览沿用原有流程。

## 验证入口

```bash
cargo test --locked -p asset_preview --features pathtrace --lib trace_recipe
```

CPU 生命周期检查完整键、两槽压力、取消/过期 Ready、未知失败和一次进展信号；
显式 GPU/浏览器检查真实编译、共享帧、完成/放弃、回读与空闲唤醒。
在 macOS 上设置 `CELL_OIDN_LIBRARY` 为带 CPU 和 Metal 插件的可信动态库绝对路径，运行 `cargo test --locked -p asset_preview --features pathtrace-denoise-oidn --lib model_final_oidn -- --ignored --test-threads=1` 复核真实 Metal 回读、预热复用、取消和 GPU 忙时的 CPU 回退。
文档层集成见[光追模式](trace-recipe-document.md)。
