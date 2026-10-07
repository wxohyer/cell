# Native 交互时延入口审计与最小诊断提案

日期：2026-10-07。工作树：`/Volumes/App/worktrees/ca75/Cell`。
开始读取时 HEAD 为 `1e733e54`，含主代理 M43 在制修改；交付复核 HEAD 为 `53228bf0`，工作树干净。下文对应交付时源码。
本段只读源码与本机 wgpu 30.0.1 API 注释；只创建本报告，没有改源码、编译、测试、GPU 或 GUI 操作。所有方案均为提案，尚无 GUI 输入 p95 实测。

## 结论

1. 最小 Native Host 诊断可从 `navigate(ViewportIntent)` 开始，不读取平台键鼠事件。现有 `PresentedView` 足以识别首张与请求一致的 GPU 已完成完整帧；Host 能计量的是**观察到发布的墙钟时延**，不是精确 GPU 完成时刻。
2. `encode_gpu_frame` 中真实 ExternalImageRegistry 目标变化能证明注册；它发生在 UI encoder 提交前，不能证明 resolve 已执行。可在成功注册对应目标后，对同一个 `frame.encoder` 追加有界 completion guard，测到**含该 resolve 的 UI command buffer 完成回调时延**。
3. 上述三项均不能称为屏幕显示时间。Queue 完成、`queue.present(output)` 返回、CPU Registry 更换都没有显示器扫描输出或系统合成完成证据。
4. 当前 250ms 是最新交互输入之后的墙钟窗口，没有等待低清首次完整发布的约束。旧批次阻塞到窗口结束时，低清候选可能尚未应用就被正式质量请求覆盖。此为源码可达路径；目前没有证据证明它就是用户观察到延迟的根因。

## 1. 当前真实调用链

| 阶段 | 源码位置（仓库相对路径、起始行） | 当前事实 |
| --- | --- | --- |
| 语义入口 | `arena/raytrace/src/app.rs:1809`、`:1606` | `process_frame` 将 ImageViewportAction 转为 `ViewportIntent`，交给 `navigate`；Orbit/Pan/Zoom 更新临时相机，随后记录 last_navigation 并 reset。其它 intent 直接返回。 |
| 请求重置 | `arena/raytrace/src/app.rs:1050` | `reset_job` 取消派生降噪/导出状态，调用 `j.reset(camera, self.settings)`；本步没有立即 resize 或创建新 GPU epoch。 |
| 低清/恢复决策 | `arena/raytrace/src/app.rs:874`、`:889`、`:937` | 每次 pump 先按 last_navigation 距今是否小于 250ms 选择最长边 `min(resolution,128)`，并将三种反弹上限 clamp 至 3；先 `j.set_view`，后 `j.advance`。 |
| Core 合并请求 | `render/src/pathtrace/job.rs:160`、`:182` | set_view 覆盖 desired_size、camera、settings；reset 仅置 reset_pending。此处最新请求合并，没有按导航逐条排队。 |
| 完成与应用重置 | `render/src/pathtrace/job.rs:233`、`:265`、`:297` | 先 poll_publication；在途 batch 未 ready 则返回；读回未退役也返回。只有可退役时才按最新 desired_size resize/reset。 |
| 完整帧编码 | `render/src/pathtrace/job.rs:390` | 完整 sweep 的末 tile 才 encode_publish；放大超过当前已发布尺寸时 first_publication_spp=4，否则 1；实际目标小于 4 时以目标为准。 |
| GPU 完整发布 | `render/src/pathtrace/tracer.rs:928`、`:895` | copy accumulation→back 与采样共用队列序；completion guard 成功后，poll_publication 核对 epoch/尺寸/取消状态再交换 front/back。旧 front 保留供展示。 |
| Host 观察 | `arena/raytrace/src/job.rs:113`；`arena/raytrace/src/app.rs:945` | advance 先非阻塞 poll，再退役 Core 回执。泵入口有 service_host_work、update、encode_gpu_frame，多次调用同一请求不得重复计数。 |
| resolve 与注册 | `arena/raytrace/src/app/raster_controls.rs:177`、`:200` | 将已发布 HDR front resolve 到未注册为当前 front 的候选纹理，再 register；这是 CPU 注册，resolve 此时只有命令编码。 |
| 注册变化检测 | `arena/raytrace/src/app.rs:1897` | encode_previews 前后取 Registry 中真实 Arc，只有指针更换才接受 ABI 展示状态。可复用该观测位置，但指针变化本身没有完整视图身份。 |
| UI 提交与 present | `eui_winit/src/lib.rs:2515`、`:2614`、`:2660` | App 回调先执行；Host 后续追加 UI pass，再 submit_tracked，成功后 queue.present。中途还可能因资源/提交错误返回。 |

`TraceCamera::output_extent`（`render/src/pathtrace/input.rs:50`）保留相机纵横比，所以“128px 低清”指最长边而非固定 128×128。GPU resolve 目标是 Widget 物理尺寸，可能远大于光追采样尺寸，二者必须分别记录。

Interactive Host quantum 当前为 262144（`render/src/core/gpu_work.rs:23`），App 默认请求 frame_budget 同为 262144（`app.rs:1747`）；128 最长边通常可由一个采样 tile 完成，但还可能先有上传/材质补丁/读回/共享队列等待。M43 headless 的 Background quantum=131072 不能直接当作 GUI 批次策略。

## 2. 三个时间端点及命名

建议只有启用诊断时记录以下时间，全部使用同一进程单调时钟。

| 指标 | 起点 | 终点 | 能证明什么 | 不能证明什么 |
| --- | --- | --- | --- | --- |
| intent_to_publication_observed | 有效语义 intent 进入 navigate 的时刻 t0 | advance 后首次看到身份匹配的 PresentedView，t_pub_observed | 对应配置的完整 GPU front 已完成且被 Host 接受 | 精确 copy 完成瞬间、已进入 Widget、已显示 |
| intent_to_external_registration | 同一 t0 | 匹配 front 的 resolve 编码成功，Registry 确实换成对应 candidate 后的 t_registered | UI 将使用的新外部图像已注册，候选内容编码完毕 | encoder 已成功提交、GPU resolve 已执行 |
| intent_to_resolve_callback | 同一 t0 | 同一 UI encoder 的 on_submitted_work_done 回调内取 t_callback | 包含该 resolve 的实际 GPU command buffer 已完成 | 单独 resolve 的耗时、无 poll 延迟的 GPU 时刻、屏幕显示 |
| resolve_callback_to_observed（辅助） | t_callback | Host 排空对应完成 token 的 t_observed | 分离完成回调与诊断消费延迟 | 合成器/扫描输出时间 |

第一个指标可完全利用现有公开 `PresentedView`，无需让 Core 持有 Instant。若未来要求精确区分 copy 完成回调与 Host front 交换，需要独立的窄发布回执 API 或回调；当前字段不含完成时间，不应补造一个精确值。

第三个指标可在 `encode_gpu_frame` 成功注册的分支对 `frame.encoder.on_submitted_work_done` 注册 guard，回调只携带 CPU 诊断 owner、槽位代数和冻结身份。不应在 App 回调里使用 `queue.on_submitted_work_done`：那时 UI encoder 尚未提交，可能只等待了旧工作。

wgpu 30.0.1 本机 API 注释 `src/api/command_buffer_actions.rs:121` 明确：回调在 command buffer GPU 工作完成后，由后续 submit/poll 的线程执行，Native poll 会等待回调结束。因此 t_callback 包含回调派发等待，并且整个 UI command buffer 还包括后续 UI pass；不能把它写成 GPU resolve duration。

成功回调必须与 abandoned 分开。沿用 `UploadGuard` 的有界状态机思想：encoder/command buffer 未提交便丢弃时 guard Drop 标记 abandoned；只有真正回调设 completed。Registry 已更换但后续提交失败的记录保留 registered=true、resolve=abandoned/failed，不能记成功或补零延迟。device lost、超时、窗口关闭分别记录，不做盲重试。

## 3. 稳定身份：不能只用 epoch 或 Arc 指针

现有 `PresentationMetadata/PresentedView`（`tracer.rs:569`、`:582`）已冻结：采样尺寸、epoch、camera、TraceSettings、host_view_tag。host_view_tag 当前承载材质/来源标记，被 Split comparison_source 使用，不能为了诊断改写成 input seq。

最小可选诊断记录需要以下身份层级：

- `diagnostic_session`：本次诊断运行；单调计数溢出时终止该会话，不能饱和后复用 ID。
- `intent_seq`：每次被接受且改变临时状态的语义请求；记录种类 Orbit/Pan/Zoom。忽略/无变化请求另计 no_op/ignored，不能混进响应分位数。
- `applied_scene_generation`：**已成功应用**的场景/Prepared owner 代数。现有 `app.generation` 在 queue_source 时增加（`:527`），包括失败加载，不能独自证明旧 job 渲染的实际来源。可以记录 request_generation 作为诊断维度，但建议新建仅诊断用的 applied_scene_seq，在成功替换 Prepared 时推进。
- `job_generation` 与 `device_generation`：每次 HostJob 创建/替换、设备替换推进；同一场景切 ABI 也可能创建新 job，Core epoch 可从头计数。不能把 Core epoch 当全局身份，也不要把内存地址持久化为身份。
- `material_tag`：实际发布帧的 host_view_tag；冻结被接受的材质临时状态代数。
- `view_attempt_seq`：同一 intent 的 preview/refinement 两次实际配置尝试。冻结完整 camera、**实际低清 clamp 后**的 settings、实际采样 extent、phase、ABI，以及应用后 Core epoch；正式质量不能复用 preview 标签。
- `registration_seq`：本次成功 register/register_pair 的唯一代数，携带 ExternalImageId、目标尺寸/format、曝光/display profile、render mode。同一 epoch 多次 resolve 不能重复算首响应，反复复用同两块 target 也不能认成同一次注册。

完整匹配条件为 session + applied scene + job/device + Core epoch + material tag + camera + effective settings + sample extent + phase。浮点身份用验证后的原值/位表示或规范摘要，不能只比较近似 camera position；camera 的 projection/aspect/near/far 也必须包含。摘要应在接受请求时计算一次，不在每次 pump 重新编码整个配方。

App 能在 advance 前后观察 `tracer.epoch()`、job 实际宽高与配置，建立实际应用的 view_attempt；仅请求了低清但从未应用的尝试必须留有 requested_not_applied 状态。注意 reset_pending 期间 job.camera/settings 已被改成新值，tracer 内仍可能是旧采样配置，不能把新 job 字段直接贴到旧 front。

`poll_publication` 在 Core 应用 reset 前执行（`job.rs:265` → `:297`）。因此已完成旧 front 可能先被接受，再重置成下一 epoch；Host 计量必须读 front 自带身份，不能看到 changed=true 就归到最新 intent。

若以后覆盖材质/反弹/环境等调参，应在各自语义接受点建立相同诊断请求；navigate 版本先仅统计相机导航。曝光只重新 resolve，适合单独的 display-only 指标，不能伪装成重新采样响应。

### 3.1 现有公开元数据的足够与不足

现有 PresentedView 的完整 camera/settings/size/epoch/host_view_tag 是必需基础，但还没有 publication serial、Raw/OIDN 类型、该 front 的实际 SPP、完成回调时间，Core 的 reset_pending/desired_size 也是私有的。job.width/camera/settings 混合了已分配尺寸和已请求配置，不能作为“重置已经实际应用”的无歧义快照。

可选测量第一版若保持 Host-only：在每次请求时保存该 job 当前 epoch，要求匹配的新请求发布具有**该请求之后实际推进并归属该请求的 epoch**；绝不能只按“相机又相等了”认领当前旧 front。A→B→A 即使 B 被合并，新 A 仍必须等待新 reset 生效，原 A 旧 front 不能算新 A 响应。Host 可观察 advance 前后 epoch 变化并绑定最新被合并请求；无法证明身份的记录应为 unmatched/unknown，不能猜测成功。低清与正式配置尺寸/设置完全相同时（例如原本 resolution≤128 且反弹≤3），不能凭尺寸猜 phase，应声明 equivalent_configuration，避免虚构两个不同 GPU 发布。

为把这些观察收敛成更可靠的正式诊断接口，建议后续评审以下最小、只读、平台无关元数据，而非让 Core 持有 Host 计时器：

- `AppliedViewSnapshot`（提议名）：实际 applied epoch、camera/settings/size、host_view_tag，以及 reset 是否仍 pending 或等价的 applied/requested 区分；在应用 reset/配置后更新，不从 job 请求字段拼装。
- `PublicationSnapshot`（提议名）：现有 PresentedView 加单调 publication serial、Raw/derived kind、可选完整 SPP。serial 区分同 epoch 的多次完整发布，尤其 OIDN 替换；若第一版只测首次原始导航响应，可明确限定范围后暂缓这些字段。
- scene/job/device/intent 仍由 Host 生成；不能把 source/material tag 重用成 input seq，不能增加作者 Revision 或修改配方。
- 精确的 copy callback 墙钟不属于这些公共元数据的必要条件；若只报告 publication_observed，现有观察式端点足够。要报告 callback，则另行设计无 GPU handle 的有界 completion token，不能把“观察时刻”改名伪装成“实际 GPU 时刻”。

这些补充应单独审查所有权与退役边界。当前报告没有建议为计量改变 250ms、分辨率、tile、采样策略或发布门槛。

## 4. 连续输入与过期结果

当前合并策略不承诺每个 Update 都出一帧。计量应保留这种语义：

1. 一次 Update 接受新状态即有 intent_seq；新 Update 到达时，旧请求尚未完成的阶段标记 superseded，而不是将最新 t0 覆盖到旧记录。旧 completion 仍排空，仅作 stale completion 计数。
2. 每阶段只记该请求第一次成功。每帧 resolve 同一 front、曝光变化、纯 UI redraw 都不能重复制造输入响应样本。
3. 输出至少包含总 accepted、no_op、各阶段 achieved、superseded_before_stage、cancelled/failed/abandoned、pending、容量丢弃数，以及成功样本 p50/p95/p99。只报成功样本 p95 会隐藏“连续交互无帧”的情况；必须同时给成功率和阶段缺失率。
4. 推荐两个分开口径：
   - **最新状态首响应**：只纳入对应阶段完成/观察前仍为最新的请求；明确这是有成功条件的时延。
   - **停止操作后首响应**：以最后一次有效 intent 为 t0，允许匹配最终相机的 preview 或 refinement 各自记一次；报告哪种先到、低清是否从未发生。不能以 250ms 截止时刻作新起点掩盖前面的等待。
5. 可按 burst 额外记录“第一次输入→第一张此 burst 的新帧”和“最后输入→最终状态首帧”；若采用 250ms 无输入作为 burst 边界，要明确这只是计量分组规则。不要为了统计触发隐藏输入、延长导航窗口或强制发布。
6. superseded-before-publication 的请求不能写成 0ms，也不能把超时阈值当真实延迟。若大量请求未达到端点，应报告样本不足/右删失，不能宣称整体 GUI p95 已达标。
7. callback 与新 intent 接受可能并发。冻结 token，并在同一有界 CPU owner 的同步边界记录时间/状态；保留每阶段时间顺序，避免回调已完成但稍后消费时被简单“当前 seq 不同”误判为从未完成。t_pub_observed 则天然采用 Host 观察时刻，不声称拥有更早的 GPU 回调时间。

建议固定容量，例如 256 个 in-flight/近期记录与固定直方图，由既有 Host CPU 账本按真实结构大小准入；回调只更新现有槽位，以 slot_generation 防止环回误写。容量满时跳过新诊断并计 dropped，不阻塞输入/采样、不无界增长。启用时记录配置，默认关闭；回调不持有 Scene、GPU target、Domain 或 App。导出先快照再写，不能在回调中做文件 I/O。

## 5. Registry 与 Split 的独立门槛

- Trace 模式：已有 presentation 才尝试 resolve；无有效 Widget bounds、目标预算失败、resolve 失败、register 失败都保留旧图（`raster_controls.rs:200`）。
- Split 模式：必须有 presentation、匹配 host_view_tag 的 comparison_source、可用 raster 来源及上传/帧额度，才能 resolve trace 并 register_pair（`:249`、`:328`）。Trace 已完成发布不保证 Registry 有变化。
- `ExternalImageRegistry::register/register_pair`（`render/src/ui/external_image.rs:368`、`:388`）执行设备/尺寸/额度验证并更新 CPU 映射；没有等待 GPU 完成。
- `encode_gpu_frame` 的 Arc 变化检测能排除“encode_previews 返回但仍是旧 target”，却不能排除“重 resolve 旧 camera 的 target 发生更换”。因此 stage 2 必须附带本次编码所用的 PresentedView 冻结身份，不能只读取调用后的最新 intent。
- Raster-only 模式无 trace 注册端点，应记 not_applicable；窗口最小化/无 surface/trace pane 不可见也单列，不让它们混入正常可见 Trace/Split p95。

## 6. 250ms 窗口：可达而未实测的时序

### A. 低清从未应用/编码

1. 旧正式质量 batch 已提交，Core ready=false。
2. t0 收到相机 intent，reset_pending=true；t0 后一次 pump 选择低清，覆盖 desired_size=preview。
3. 在旧 batch/读回可退役前，后续 pump 仍不能应用 reset。
4. 最后输入后 >=250ms 的 pump **先**把 desired_size/settings 改回正式质量，随后才 advance。
5. 旧工作此时才被观察完成；Core 只应用最后的正式配置，低清候选从未创建 epoch、从未采样、从未发布。

这是 `app.rs:889–953` 和 `job.rs:160–186,265–319` 的组合结果。它要求的是旧工作的 **Host 可退役等待** 跨过窗口，可能包括 GPU、队列、poll/事件循环派发或读回，不等于“某个 GPU kernel 必定超过 250ms”。如果第一次后续 pump 就迟于 250ms，甚至可能从未向 Core 请求低清。

### B. 低清已开始但未完成 sweep

若用户把 tile 请求调得很小，或准备/资源等待占满窗口，低清可能开始后在完整 sweep 之前被正式 reset 合并掉。当前默认低清通常单 tile，但不能将其推广到所有 frame_budget。统计要区分 applied、sampling_started、whole_frame_published。

### C. 不能断言所有迟到低清都被丢弃

若完整低清 sweep 与 copy 已编码，回执恰好在恢复 pump 时可用，Core **先 poll_publication 再 reset**，旧低清 epoch 当时仍匹配，可能先交换 front，再开始正式质量。这时 low-res publication 可成功，甚至有机会注册到窗口。因此“超过 250ms 就必然丢低清”不符合当前源码。

### D. 已完整发布但从未注册

Trace 低清 front 已完成；Split 的 raster source/材质快照仍未就绪，或候选 target/帧额度不可用；正式质量随后取代低清。此时 stage 1 成功而 stage 2/3 无低清样本，不能归因于采样慢。

当前代码没有“等低清已发布再恢复质量”的状态条件。是否要增加这类策略是后续产品/调度决策，本次不建议直接改动，先采到阶段证据。

## 7. 后续可验证用例（本段未运行）

| 用例 | 操作与冻结条件 | 预期可检查证据 |
| --- | --- | --- |
| 单次空闲导航 | 已稳定完整图后调用真实 navigate(Orbit/Pan/Zoom)，固定 scene/seed/尺寸/质量 | accepted=1；preview identity 完整；三端点单次记录，t0≤pub_observed≤registered≤callback；注意这条序只针对匹配的同一次 resolve。 |
| 在途旧批次跨窗 | 真实提交旧批次并记录 ready=false，发语义导航；受控推迟下一次 Host 退役到窗口外 | 记录实际 callback/retire 时序；preview requested_not_applied，正式配置应用。控制派发可验证合并机制，但不是生产 GPU 性能证据。 |
| 真实复杂场景跨窗 | Native 真正拖动固定轨迹，M43 同时记录旧 batch 提交/完成/观察时间 | 判断跨窗来自 GPU/队列/观察哪一段；不能靠人为 sleep 的结果宣称自然场景根因。 |
| 低清 copy 在恢复前编码、恢复时完成 | 真实低清整轮编码后，控制完成观察时序 | 验证先 poll_publication 后 reset；允许低清发布，并正确关联旧 attempt，不被错记正式帧。 |
| 小 tile 与连续更新 | 请求小 tile；语义 Updates 频率高于完成速度；停止后保留最终相机 | coalesced/superseded 有计数；不重复赋给最新请求；最后请求 refinement 可以成功而 preview 缺失。 |
| 回到同一相机 | A→B→A，途中更换 job/ABI 或材质 | 新 intent/job/material 代数不能复用旧 A 帧；旧 callback 排空不记新成功。 |
| Split 延迟 | Trace 发布后 raster 尚未可编码，再恢复资源 | stage 1 与 stage 2 分开；register_pair 真正发生时才认 stage 2。 |
| 注册后提交失败/encoder 放弃 | 真实注册分支后使 shared submit 返回拒绝或放弃 encoder | stage 2 存在、stage 3 abandoned/failed；不能由 Registry 变化推出显示成功。 |
| 同 epoch 重 resolve | 无新语义输入，仅 UI redraw/曝光变化 | 不增加导航成功次数；display-only 另算。 |
| 来源切换失败/设备重建 | 有 pending intent/resolve 时换源、失败保留旧源，或换 device/job | source request generation 与 applied scene 不混淆；旧 token 不匹配新 owner。 |
| 诊断开关等价 | 相同场景/语义轨迹与显式采样检查点 | camera/settings、完成样本、Raw 与 guide 一致；诊断不得更改 tile/seed/窗口策略；时序性能不可要求逐次相等。 |

统计报告应冻结场景/相机轨迹、质量/实际尺寸、请求与实际 tile、ABI、render mode、设备、窗口/viewport 条件、输入间隔、warm/cold 与成功率，并分别报告上述三个 p95。截图能辅助确认内容和可见性，但单次截图或编码时间戳不提供屏幕显示时延。

## 8. 交付基线摘要

- `arena/raytrace/src/app.rs`: `f4b6cf2271bf2333274027f2802896c42ab37a2cae28a674265799e92a2ff1a8`
- `arena/raytrace/src/app/raster_controls.rs`: `90fb275a91df320ff92623fc6563be8db1d9702ef44a27560b260f6abe9b8978`
- `render/src/pathtrace/job.rs`: `75382069f485fac12fa554fc0a01df47f3c30deca506fe61ab5304e0cf506588`
- `render/src/pathtrace/tracer.rs`: `c9d073f8a248929256936cdbc024fcbfc6150e87fa59ce117f193fd94514955c`
- `eui_winit/src/lib.rs`: `bd207590298f70ea7945f0c9748021141b5d4ba6a0dbe229b29641731191a750`

结论边界：本报告证明源码入口与可达时序，未证明自然负载下发生频率、视觉卡顿根因、GUI p95 或屏幕显示时间。
