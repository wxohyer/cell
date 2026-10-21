# 内燃机运行性能分阶段修正

本轮源码基线为 `4c30430e`。用户于 2026-10-22 要求先按阶段提交并同步 main，
然后继续尚未完成的实机与四端性能验收。提交代码不等同于完整性能验收通过。
原始日志、CPU 探针、验收包和项目副本在
`/Volumes/App/codex/cell-engine-perf-fix-2026-10-21/`，不纳入源码仓库。

## 测试项目纠正与声音、切面

用户在实机中明确定位的正确项目为 `/Volumes/App/Cell Projects/EngineLesson.cell`
（目录名含空格），正式 Saved 查询与 Run 冻结输入均确认发布版本 52。
复制时的 1,270 个文件摘要与 HEAD 前后相同，记录在
`correct-source-20261022/provenance.json`。

该项目实体 `section_plane=null`；唯一 AudioSource 已绑定 `EngineIgnitionAligned.wav`。
Play 已有机械时间查询、8 秒端点复位、音频 seek、恢复/播放声音与恢复机械动画的链路；
Locate、Reset、倍速也有相位或音高处理。2026-10-22 用户实际播放、旋转缩放并停止后
确认“已完成，声音正常”。无需再给正确项目添加旧课件的音频或切面修正。

前期无空格 `/Volumes/App/CellProjects/EngineLesson.cell` 的 QA39 是不同内容。
其 CPU 诊断仍保留为算法对照，不能冒充正确版本 52 的课件验收或加载结果。
旧 QA 的独立声音/切面修订仅在任务目录内保存，已正式 Stop/Close，无修改正确项目。
完整正式查询记录见 `acceptance/correct-project-audio-plane-audit.json`。

## 第一阶段：投影与导航

`PreparedRuntimeProjection` 私有持有准确不可变 Scene、资源与预算，一次检查作者元数据，
按需缓存成功使用的 Model 层级。动态 Active、TRS、展开预算和世界矩阵仍逐次校验。
资源更新在原事务中重建准备；失败不发布候选缓存或状态。
运行激活检查与特效采样共用基础投影，相机操作删除重复的首次采样，保留最终原子提交。
Host 的空导航和零时间服务跳过不会被发布的 Scene 克隆。

### 已完成的 CPU 对照

普通 Debug bin、QA39 相同不可变来源、199 个 draw；各操作 120 次，实际改变相机且作者字节不变。
计时覆盖状态事务、验证、投影和采样，不含 IO、Host 外层工作、GPU 或窗口 FPS。

| 操作 | 基线中位数 ms | 第一阶段中位数 ms |
| --- | ---: | ---: |
| 时间推进 1/60 秒 | 5.983125 | 0.955959 |
| 旋转意图 | 5.962584 | 0.511834 |
| 缩放意图 | 5.964208 | 0.511833 |

原件为 `phase1/before-metrics/results.json`、`phase1/after-metrics/results.json`。
不得将 CPU 单次耗时取倒数作为 GUI FPS；正确项目 52 的 CPU 对照仍需补测。

### 实机证据与待完成项

QA39 验收包曾完整显示模型和 HUD，并实际执行暂停、继续、停止及正常退出。
其动画被用户确认正常，后来音频/切面反馈最终定位为测试项目使用错误。

正确项目 52 在基线原生 Debug 包实测，用户播放并手动旋转缩放后停止。
最后 10 秒 75 次 present，7.536 FPS，间隔 P50 76.5 ms、P95 253 ms、最长 1,015 ms；
64 帧有输入，75 帧均保留非零动态 Scene 工作。末尾有一帧失焦，0 遮挡。
原件为 `phase1/acceptance-20261022/before/metrics.json`；该数值是 present 节奏，
不是输入延迟或显示器光子计时，手动轨迹不可视作严格相同的合成负载。

仅含第一阶段优化的原生包已用同一路径和版本 52 打开。
优化后真实交互对照尚未完成；用户本次要求先提交并同步 main 后继续，故不标为完整验收通过。

### 已完成的自动验证

- 不可变投影准备回归 7 项通过；相关 3D 集成 43 项通过。
- Player hosts 98 项通过、26 项忽略；固定摘要 helper 在正式发行布局运行。
  初次普通 libtest 的 helper 布局失败保留，修正布局后全套通过。
- 实际 Apple M4 Metal 相机像素回归 1 项通过，Orbit/Planar/Fly 均改变像素。
- scene_view 68 项通过、2 项忽略；第一阶段 Editor 与 Cell wasm32 检查通过。
- 新增 Host 静态 Prefab 首帧、零时间服务、暂停/恢复、receipt 后推进及 Stop 退休回归通过。

## 第二阶段：来源查询与加载校验

来源资格检查通过正式项目 revision 窄查询，避免生成完整 Explorer 快照。
不可变元数据、Model 角色索引和精确资源证明跨加载批次复用；每次仍检查当前权限、
版本、摘要和长度，保留类型化 payload 角色验证、Busy 重试、取消及来源变化处理。
正式 `RetryingSceneReadPort` 显式转发精确资源检查；回归覆盖 wrapper，避免直接 reader
测试通过但生产入口退回完整 header 读取。

QA39 同一冻结来源三组交替顺序普通 bin，冻结、4 次加载和 360 次相机调用合计自身
进程 CPU 中位数 31.034746 秒降至 14.478538 秒（减少 53.35%）。逻辑授权描述处理量
337,853,728 降至 56,551,798 字节，保留 449 次资源检查、1,652 次类型化角色验证和
199 draw；热加载新增 payload hash 为零，复用 53,248,240 字节。
剩余描述处理来自根作者来源检查；这些数值不是磁盘 IO、RSS 或单次点击等待时间。
原件 `phase2/wrapper-fix/performance-summary.json`；后台竞争下 wall time 不作为公平加载对照。

正式 retry wrapper、frozen scene/resource 共 31 项 Native 定向回归通过。
第二版原生包已在正确项目 52 完成用户实际播放、旋转缩放与停止。最后 10 秒
92 次 present，9.238 FPS，间隔 P50 90 ms、P95 185 ms、最长 413 ms；
66 帧有输入，92 帧均有非零动态 Scene 工作，0 失焦、0 遮挡。
与上述基线相比平均呈现节奏约提高 22.6%，但手动轨迹不同，不能将收益全部归给第二阶段，
也不能称已达到流畅或 60 FPS。此轮用户回复“已运行”，不扩称为优化后声音的独立确认。
原件为 `phase2/acceptance-20261022/metrics.json` 与
`correct-source-20261022/interaction-comparison.json`。首次模型显示的精确等待对照仍待完成。
该阶段代码按用户要求独立提交，不宣称完整实机或四端验收通过。

## 第三阶段：渲染准备与隐藏面板

材质和纹理的元数据、指纹及完整签名，仅在准确的强不可变所有者与当前版本一致时复用。
当前资源存在性、动态 UV、蒙皮、section、世界矩阵与预算继续检查；借用来源保持原路径。
缓存随当前、待提交与候选资源退休，不作为作者权威。
4 项 Metal 回归通过，包括同版本新 Arc、无效替换保留旧帧、缺失资源、纹理变化及退休。

隐藏 Output 仍有界收集日志和处理权限、运行状态，但不投影动态文本到隐藏 Widget。
可见性使用 Workbench 当前激活页与独占/最大化状态；重新显示同帧投影最新进度和记录。
面板 15 项、进度 7 项与既有 Stop/切换项目及声明页显示检查已通过。
新增集成测试首轮因状态文案断言过窄、次轮因异步 fixture 未就绪失败；测试已分别对齐
正式状态并改为真实完成唤醒、有界等待，不降低生产行为断言。合并到 main 后的
26 项定向复测已全部通过，原件为 `phase3/main-20261022/ui26-tests-attempt2/result.json`。
其中面板 15、进度 7、可见性 2、隐藏声明页 1、Stop/切换项目/第二次独占运行 1。
首次该轮构建磁盘不足未运行测试；只清理任务私有可再生增量缓存后，以保留断言、
仅去测试符号和增量文件的 profile 重建通过，不改变产品 App 或图像质量。
原始失败与修订保留 `phase3/hidden-output-tests/attempt-1`、`attempt-2` 及最新 source manifest。

同一 pass 上层绑定 API 去重未测出收益，且 wgpu-core 已过滤同类重复绑定；本轮不提交该补丁。
其4组像素等价仅作为排除方案的证据，不宣称该优化已纳入产品或减少底层绑定成本。
本阶段按用户本次指令提交已有改动并继续验证，不宣称实机或四端性能验收完成。

三个阶段分别提交为 `e7d37a29`、`f05814d1`、`caafa1a1`；合并与推送 main 为
`123ae8b4`。后续补修继续按独立边界提交。

## 60 FPS 瓶颈定位：2026-10-22 补充

用户要求保持画质，查明内燃机无法达到 60 FPS 的原因。目标整帧预算为 16.67 ms，
不以单次 CPU 微基准的倒数冒充窗口帧率。

本轮原生 Debug App 为 `phase3/main-20261022/apps/Cell Editor.app`，
可执行文件 SHA-256 为 `3564d10188e6a295a612e98e648abbf76d32b9dc0178550680dec5555e736307`。
已核实其中嵌入的体积 WGSL 与记录时 `123ae8b4` 源码完全相同，使用版本 52 的同一冻结来源。

### 已定位的 GPU 工作

`phase3/main-20261022/profiles/playing/metal-playing.trace` 经 CPU/GPU encoder-id
精确关联，744 个 CPU 编码器中匹配 737 个，另外 7 个在记录边界；没有无法映射的应用 GPU
编码器。下表对同一编码器的嵌套、Vertex/Fragment 重叠区间取并集，不能重复相加。

| 通道 | 完整编码器数 | GPU 活动区间并集 P50 ms | P95 ms |
| --- | ---: | ---: | ---: |
| `effects.volume.hdr-overlay` | 92 | 131.593 | 161.806 |
| `graph.opaque` | 92 | 16.454 | 23.876 |
| `render.ui.pass` | 92 | 6.060 | 9.910 |
| `graph.display` | 92 | 1.824 | 4.708 |

体积效果是该记录最重的 GPU 通道，活动区间中位数约为 60 FPS 整帧预算的 7.9 倍。
`nextDrawable` 的 CPU 等待 P50 为 135.930 ms，主要通道编码结束至首次 GPU 执行的
延迟中位数约 128–133 ms，存在明显排队；这些等待没有被计成 GPU 执行时间。
UI 的编码器跨度 P50 162.605 ms 中有其它 GPU 工作与间隙，其自身活动区间并集约 6 ms，
不能把整段跨度归因于 UI 着色。

此记录失焦且同时存在 WindowServer、Codex Service 的 GPU 工作，不能作为无竞争的前台
持续播放 FPS 或最终验收。活动区间并集不是硬件利用率计数器，shader-profiler 表为空，
目前可定位到通道，尚不能据此给出指令、occupancy 或寄存器级根因。
精确每编码器记录与限制在 `profiles/playing/analysis/gpu-encoder-verified.json` 和
`findings.md`，不得用本表代替后续前台复测。

### 已定位的 CPU 工作

同窗 4,044 条 Running CPU 样本中主线程权重 3,153 ms。互斥分类中，后端命令完成
865 ms，占主线程 27.43%；其中 `objc2::verify_method_signature` 的包含权重为
625 ms，这是 Debug 后端的 CPU 校验开销。应用运行推进 660 ms（20.93%），其中
`RunSession::live_bytes` 225 ms，反复扫描有界完成记录；这不构成无界内存泄漏证据。
渲染更新开始 348 ms（11.04%），上传完成处理 277 ms（8.79%），菜单资格查询
225 ms（7.14%）。包含关系不可再次加总，CPU 样本也不是 GPU 时间或锁等待墙钟时间。

另一个启动前菜单采样窗口中，菜单主入口资格查询触发完整 Explorer 构建，包含权重
412 ms，占主线程样本 67.10%。该窗口早于已安装 Run，不能冒充持续播放负载。
补修只让显示资格使用现有类型化投影，真正执行命令仍重新查询正式 Session 并校验版本。
生产补修与回归测试正在验证，尚未计作运行收益。

### 正确项目的渲染准备微基准

普通 Debug bin、199 draw、原资源与画质，交替顺序各 60 个有效样本：旧借用适配路径
P50 8.159 ms，强所有者缓存路径 P50 7.966 ms，约减少 2.4%。热路径的材质/纹理元数据、
签名与指纹重复计数确实消除，但不能据此宣称显著 FPS 收益；本次存在后台竞争，需单列。
原件为 `phase3/measurements/main-correct52-preparation/debug/1792611365952310000-10853/`。

固定 2880×1730、199 draw、14 材质、31 纹理、48 个展开区域光样本的离屏探针已输出
首末完整 PNG，并人工确认模型可见、无额外 section plane。该探针刻意隔离模型渲染，
不含体积效果、UI、VM、声音和窗口呈现，不能作为课件 FPS。默认动画组与正确绑定的
Cycle_720 组均已运行。旧探针曾将同一 Animator 的浮动/历史 pinned 版本同时当成候选而拒绝；
后续探针按正式 `RuntimeSceneHost` 的 declared/current 规则和确切作者 binding 选择，
并断言其它 Animator 不变，没有将两个版本误说成两个 Animator。首末完整 PNG 已人工查看，
模型可见且活塞、曲轴、气门姿态变化。可选 GPU 时间戳自检返回零或退行计数，
保留空值与原因，不能以完成等待伪造 GPU 耗时。

### 模型本体的独立 Metal 采样

普通离屏探针 PID 27250 正常执行了 12 次预热与 120 次测量；`--all-processes` Metal
trace 只覆盖前 71 次实际模型绘制。通过精确 `(command-buffer-id, encoder-id)` 关联与
真实 command-buffer completion 校验，429 个目标编码器全部完成；Vertex/Fragment/
嵌套 GPU 区间取并集。按串行循环顺序剔除前 12 次预热，实际捕获到 59 个测量 opaque pass：
GPU 活跃区间并集 P50 **16.430 ms**，P95 **26.697 ms**；包括抢占间隙的跨度 P50
18.664 ms。未将 trace 结束后的另外 61 次测量冒充已采样。保持同源 FP、2880×1730、
199 draw、48 个 Area Light 采样、HDR16F/Depth32F，未缩放或移除原模型材质。

模型主体已接近 16.67 ms 整帧预算，且 P95 超预算；体积效果之外仍需继续压缩模型通道开销。
该实验不含 VFX/UI/VM/声音/present，Mac 锁屏且有录制和并发编译，不能用通道倒数声称
稳定 60 FPS。原件 `phase3/model-only-metal-all/analysis/report.json` 与
`gpu-completion-verified.json`。第一次 `--launch` 录制没有目标执行样本，SIGKILL/退出
54 的失败独立保留，未混入成功数据；不猜测未提供的错误码定义。

系统工具导出忽略 TMPDIR，一度将解包缓存写入系统盘并耗尽临时空间。仅将精确属于本任务
失败 export PID 的六个缓存目录迁移约 14.65 GB 至任务目录并保留原路径软链接，恢复约
13 GiB 系统可用空间；其它会话缓存、swap 未动。随后按单任务串行、4 GiB 空间守卫导出
四张必需表成功，成功进程自行清理缓存。此为采样工具限制，不归因于 Cell 的内存泄漏。

## 补修一：完成历史预算记账

`RunSession::live_bytes` 原来在每次预算查询时遍历整个完成结果 FIFO 并重新计算 Value
费用。默认 4096 项上限没有泄漏，但 VM slice 前后和内存压力驱逐会反复扫描该历史。
私有 `CompletedTaskQueue` 现在复用已验证的单项费用，正常查询读取精确累计值；
FIFO、数量上限、内存压力、Owner 退休、take、Stop 与饱和计费行为保持原样。
缓存每项增加一个 `usize`，默认 64 位平台最多约 32 KiB，不复制 Value。

原生测试 277 项通过，显式诊断测试另外运行；Runtime 与 Render 的 wasm 检查通过。
新增回归包括 4096 项历史、多次查询、原值遍历 oracle、FIFO、多 Owner、预算拒绝、
take/Stop 与饱和删除恢复。原始首轮测试因 PortId 类型推导失败，补显式类型后通过，
错误日志保留。原件 `completed-accounting-fix/attempt3/`。

同一批 4096 个含字符串的不可变完成结果，5 组交替顺序、每组各 200 次查询，
旧遍历每次查询中位数 8.729104 ms，累计值查询中位数 12.705 ns，逐次返回值完全一致。
定时区不做 JSON 或堆分配，无脆弱快慢断言；这是完成历史记账分支的 CPU 对照，
不能换算成整个 tick 或 GUI FPS。全部组的原值在 `attempt3/cpu-comparison.json`。

原生 Debug 课件候选已构建；实际窗口交互与前台帧率仍因 Mac 锁屏待验。
本补修的独立源码提交是已完成定向验证的检查点，不表示整课件已达到 60 FPS。

## 补修二：初始作者闭包冻结的重复元数据校验

正确版本 52 含 63 个确切版本 key、57 个 AssetId。原 ConfirmedAuthor 路径重复执行
单项 metadata 读取及完整 Catalog 权威校验，单就 metadata 与入口分支合计 132 次权威校验；
这个数不包括其它作者正文、Blob 与租约工作，不能当作整个冻结的 I/O 次数。
补修按真实 BFS frontier 使用原 Provider 的有界 batch，元数据按 AssetId 去重；
确切 pinned/current key、正文授权、摘要、闭包预算、当前 Revision 与最终 author cursor
继续逐项核验。只在 Unsupported 时回退原 single；已派发的权限、版本、预算、取消错误
继续终止。大项或大策略在派发前选择原 single，没有收到预算拒绝后绕过 Provider 限额。
两处只需 Revision 的护栏复用既有窄查询，避免构建整个 Explorer。

同机普通 Debug bin、相同版本 52、交替顺序的三对独立进程实测：

| 阶段 | 修前中位 ms | 修后中位 ms | 变化 |
| --- | ---: | ---: | ---: |
| 初始作者输入冻结 | 2950.606 | 592.525 | -79.92% |
| 后续 Scene 准备 | 1208.243 | 1201.674 | 基本不变 |

六次都得到相同完整 key/path/kind 清单、63 key、57 AssetId、199 draw。修后三次
fingerprint 均为 `blob:1565a090391eea3a2f3f0df0dd40c477049f8e66e6574a5fa5fef7e810eae2bf`，
与此前正确课件的实机 ConfirmedAuthor 来源一致。旧 before 二进制没有输出 fingerprint，
不声称它已提供同样的摘要证据。三对原件在 `freeze-frontier-fix/paired-correct52/`。
上述 Scene 时间是每个独立进程使用显式空资源缓存的准备时间，不能当作 GUI 热缓存命中率
或正常重跑不可避免的成本；编辑器/运行共用的全局解码缓存没有作者/冻结 Realm 分裂。

原生 `run_input` 20 项、冻结 Scene reader 18 项通过；独立验证者另行实际重跑 38 项通过，
补修源码 SHA 不变，并再次核对 QA 的 1270 个 provenance 文件无差异。新增回归覆盖
错身份/错集合、权限、Revision、取消、预算、Unsupported 与大 frontier/名称/策略分组。
`cell_publish` 与 `cell_editor` wasm 检查通过。证据在 `freeze-frontier-fix/tests/` 与
`independent-validation/`。锁竞争仍可能返回 Busy，本补修减少工作量，没有证明消除竞争，
没有提高盲重试次数。窗口点击至模型首屏与前台实机交互仍待解锁后验收。

四端构建中发现旧 CLI 发行的 UI DTO 缺少 `plot_curves`，新 Cell 严格校验拒绝加载；
改用当前源码正式 CLI 从同一 SavedPublished 来源重新发布后，正式 `Cell --verify`
及独立 Cell Debug 打包通过。Saved fingerprint 保持 `blob:51d6e25b4d5af69b08656594177a970f1d377b7c6c81751a03fe589c0f2d3307`。
保留旧包和失败日志，没有绕过 DTO 校验或修改发行包。这是发行完整性证据，不是播放/音频/FPS 验收。

## 补修三：菜单显示资格避免重建 Explorer

原生菜单的“设为主入口”显示资格原来调用正式选择解析，导致每次菜单刷新读取 Session
并重建完整 Explorer。现在显示判断复用现有 Ready 类型化投影，校验单选、项目来源、
合法 AssetId、确切 key 和领域允许类型；缺项、非 Ready、跨来源或只读继续关闭。
投影只是可失效的显示提示，执行仍走原 Session 身份/Revision 校验及 Project Command。

原生定向测试 5 项通过，1 项需要外部原生作者夹具的既有测试保持忽略。
回归实际连续查询 100 次，Session Explorer、Catalog、metadata 读取计数均为零；
另覆盖类型/状态/权限负例，并在显示投影仍显示旧项时真实删除作者目标，验证命令拒绝
旧身份且不新增历史。测试修正遵守既有 `Session(InvalidTarget)` 返回合同，没有为测试
改变生产错误语义。原件 `freeze-frontier-fix/tests/result.json` 的 entrypoints 组。
这证明该显示查询消除重复 Session 读取，不代表全 UI 已无重建或前台交互已验收。

## 体积特效候选：只跳过无贡献计算

候选保留原分辨率、72 步用例/128 步循环上限、原 mask/深度采样、光照/噪声/光学参数和
所有截止条件。在原 `.004` free-space 截止后终止无法恢复的遮挡乘法；chamber 为零时
跳过云噪声；tube 为零时跳过无用 wisps，但 smoke/soot 开启时保留远场 billow/soot；
flow 有密度且 heat 需要 detail 时仍计算 detail。密度剪枝沿用原 `>.0003` 条件。
精确零 extinction/density/tint alpha 才提前返回透明，**不对 intensity=0 提前返回**，
以保留黑烟对非零背景的吸收。pipeline 的生产参数仍为 None，参考 shader override 仅用于测试。

冻结参考来自 `123ae8b4` 原文件，SHA 为 `5034595f…007eee`，与 Git 原字节核对一致。
Apple M4/Metal 显式执行 1 项 GPU 回归：19 用例 × 4 相位 × 2 背景，共 152 次
RGBA16Float 原字节完全相同，92 帧实际改变背景；特别防止零 intensity、远场 soot 两张空图
误判通过。独立代码/证据复核未发现新贡献丢失。原件
`phase3/volume-audit-20261022/tests/result.json` 和 `independent-review.md`。
这是 32×32、72 步矩阵证据，不外推为所有 f64 合法作者参数的普遍位等价：既有极小 feather
转 f32 后可使 smoothstep 边界重合，此既有数值边界未在性能补修中扩大处理。

为做同质量性能对照，任务目录的普通 bin 现在通过真实 `RuntimeSceneState.freeze_effect_frame`
取得当前 VolumeDraw、mask 和锚点，用正式预算准备、统一上传 pump、真实模型深度 snapshot
及 `encode_with_depth` 绘制，不再用空 overlay。版本 52 实际为 1 个体积、10 MiB 原 mask、
2 个各 43 点的径向 occluder；暖帧不重新上传静态源。480 次测量与 12 次预热、原 `1/60`
模拟步长连续覆盖 (0.2, 8.2] 秒，保存 1/3/5/7 秒四冲程中心的完整 PNG。候选功能运行
已完成，人工确认模型姿态、燃烧和排烟可见；它没有执行 UI/VM/音频/present。

参考版本来自任务目录内 COW 源/私有构建缓存镜像，除体积 WGSL 外所有产品源码逐文件
SHA 相同，原仓库及 manifest 原样保持。参考和候选使用同一个 full-FX 探针、helper 与
正确冻结来源；两对 ABBA、每次 480 帧已运行完成并经独立复核，顺序 before/after/after/before，
不并发编译。每个 run 分别计算再取同 variant 中位数：

| 已计时阶段合计 | 修前 ms | 修后 ms | 降幅 |
| --- | ---: | ---: | ---: |
| P50 的中位数 | 114.974604 | 79.438322 | 30.91% |
| 均值的中位数 | 127.354523 | 84.018487 | 34.03% |
| P95 的中位数 | 189.942062 | 137.107375 | 27.82% |

两对 P50 降幅分别 29.57% 和 32.35%。该合计包括 CPU 侧已计时准备、编码、提交、模拟及
阻塞 GPU 完成等待，不是 GPU 时间或 GUI FPS，也没有包含计时区间外的诊断字符串、
readback/PNG、统计等工作。四组逐帧 EffectInputs、tick、视图统计与动态灯数一致，
相机计划/最终姿态、Animator 起末一致；未导出 480 份独立 camera uniform。
Area 采样始终 48，每组 146 帧另有一个点火光源，总灯数 49，其余 334 帧总数 48，
没有将动态点火光源省略。原件 `phase3/full-fx-paired/results.json` 与
`independent-validation.json`。

实际解码核对 24 张 PNG，各 variant 两次 run 的对应 6 张图完全一致。跨 variant 的首末与
5 秒燃烧中心图完全相同；1/3/7 秒各仅 1/3/1 像素的一个通道相差 1/255，每张图
4,982,400 像素，alpha 全同。不是全部 480 帧或所有 HDR 输入的普遍位等价证明。
另用公开 `StaticSceneView::linear_color()` 正式 COPY_SRC 读取固定 3 秒姿态的完整
RGBA16Float：首末各有 15 个像素的单通道相差 1 binary16 ULP，最大绝对差 0.000244140625，
无非有限值、alpha 无差。这份固定态一次 advance(3)、后续 dt=0，与 v2 累计浮点时刻独立，
只比较自己的前后版本，不能冒称 v2 第 180 帧。原件 `phase3/fixed-hdr-v3/hdr-comparison.json`。
控制流改变造成编译浮点收缩/重排是可行解释，尚未做指令级归因；实际微小差异如实保留，
没有用“数学等价”替代测量。

同一固定 3 秒姿态、原分辨率/模型/材质/灯光/72 步，普通启动后 attach Metal System Trace：

| 体积通道完整 encoder | 原 shader | 候选 shader |
| --- | ---: | ---: |
| 捕获内完成核验数量 | 323 | 390 |
| GPU Active 区间并集 P50 ms | 21.759458 | 10.408354 |
| GPU Active 区间并集 P95 ms | 24.421083 | 11.583624 |
| 包含间隙的跨度 P50 ms | 27.820542 | 17.507417 |

该固定态单对记录中，体积 Active P50 观测减少 52.17%，P95 减少 52.57%。CPU encoder/GPU 区间精确关联，
并通过 command-buffer completion 校验；末尾不完整通道不计。两 probe 各运行 480 帧且
正常结束，两 recorder 同样成功。该记录未并发编译，但 Mac 仍锁屏、存在系统 GPU 工作，
且目前只 before→after 一对。两次非目标 GPU 负载不等：Codex Service 活动区间并集约
1249.57→15.91 ms，NotificationCenter 在 before 约 248.09 ms；不同进程可重叠，不能
将其相加当作利用率或从目标耗时直接相减。因此不可无条件将全部观测降幅归因于 shader。
opaque 通道本次 6.563→7.576 ms，未同比变快；不能将体积
收益外推其它通道、所有相位或整窗口 FPS，也不能把之前不同负载的 131.593 ms 与此
10.408 ms 连成同质量前后对比。原件 `phase3/fixed-gpu-v3/gpu-analysis.json` 及各
`analysis/gpu-completion-verified.json`。完整前台性能与交互验收仍待解锁。

## 当前回归与四端准备

当前 Runtime/menu/freezer 候选的原生 UI/输出面板 26 项已重新执行全过，包含隐藏投影、
显现、Run 切换、Stop/项目切换/第二次运行。实际新测试二进制 SHA 为 `bd282f…40eab`，
helper 为 `06530671…df731`；原件 `phase3/final-candidate-ui26/result.json`。这组自动回归
不替代物理窗口视觉、输入或音频验收。

| 对照端 | 当前构建 | 实机/帧率状态 |
| --- | --- | --- |
| Editor Debug | final-debug-20261022，`cf905cfe…` | 含四项补修；前台最终验收待解锁 |
| Editor Release | zero-work-candidate/release-build，`e78b911a…` | 构建成功；尚未实机采样 |
| 独立 Cell Debug | cell-debug/attempt2，`e754721a…` | 当前正式发行包 verify/打包通过；尚未实机采样 |
| 独立 Cell Release | cell-release，`f971249d…` | 同一正式发行包 verify/打包通过；尚未实机采样 |
| 真实 VS Code 插件 | 已安装 OHZI 3.1.0 与 Cesium 2.5.1 | 实际用户预览端与帧率尚未观察，不能用浏览器控制组替代 |

准备中的候选 GLB 与正确课件两份导入 Model，199 个 primitive 的 position/normal/UV
和展开 u32 三角索引，共 809 个字段、13,166,672 字节逐项相同。此证据不证明原容器、
材质/贴图、节点变换或动画曲线全部相同，后续插件实测仍须记录实际负载差异。
安装候选 OHZI 的源码使用预滤波工作室 IBL、DPR 上限 2、默认播放全部 clips；
这是本机已安装源码事实，不代表已确认用户当时使用该插件或同分辨率运行。
原件在 `four-way/glb-geometry-equivalence.json`、`vscode-static-render-workload.json`。

已验证补修按独立检查点提交：完成历史记账 `4fbeb317`、冻结元数据 `1ebf3ce3`、菜单查询
`f0df2b2b`；同证据文档一起合并并推送 main `f924e507`。GPU 体积补修按本记录与源码独立交付，前台验收仍待解锁。
检查点提交不表示已达到 60 FPS；源码、构建、离屏运行、物理实机与最终验收分别报告。

## 后续验收

优先处理已定位的体积效果零贡献计算、完成记录预算重复扫描和菜单显示资格查询，
各自保留语义/像素等价回归、性能前后对照及独立提交。继续解决初始作者输入冻结的 Busy
失败，并补齐正确项目首次模型显示、前台播放、旋转缩放和恢复/停止的实机复测。
最终补齐 Editor Debug、Editor Release、独立 Cell 与真实 VS Code 插件的对照；
控制浏览器的帧率不能替代实际 VS Code Webview 的数据。
保留分辨率、几何、材质、纹理、灯光与采样，不通过降低画质掩盖性能问题。
