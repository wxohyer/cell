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
不含体积效果、UI、VM、声音和窗口呈现，不能作为课件 FPS。默认动画组已运行；显式
Cycle_720 组因旧探针找到两个可匹配的 `(Animator, ResourceVersion)` 候选而拒绝，
不擅自任选候选；这不代表存在两个 Animator。可选 GPU 时间戳自检
返回零或退行计数，保留空值与原因，不能以完成等待伪造 GPU 耗时。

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

## 后续验收

优先处理已定位的体积效果零贡献计算、完成记录预算重复扫描和菜单显示资格查询，
各自保留语义/像素等价回归、性能前后对照及独立提交。继续解决初始作者输入冻结的 Busy
失败，并补齐正确项目首次模型显示、前台播放、旋转缩放和恢复/停止的实机复测。
最终补齐 Editor Debug、Editor Release、独立 Cell 与真实 VS Code 插件的对照；
控制浏览器的帧率不能替代实际 VS Code Webview 的数据。
保留分辨率、几何、材质、纹理、灯光与采样，不通过降低画质掩盖性能问题。
