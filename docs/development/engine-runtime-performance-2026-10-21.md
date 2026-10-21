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
第二版原生包已构建；正确项目 52 的端到端首次模型显示、交互与新性能对照仍待完成。
该阶段代码按用户要求独立提交，不宣称完整实机或四端验收通过。

## 后续验收

继续第二阶段来源查询与加载校验、第三阶段渲染准备和隐藏面板投影的独立提交及验证。
最终补齐 Editor Debug、Editor Release、独立 Cell 与真实 VS Code 插件的对照；
控制浏览器的帧率不能替代实际 VS Code Webview 的数据。
保留分辨率、几何、材质、纹理、灯光与采样，不通过降低画质掩盖性能问题。
