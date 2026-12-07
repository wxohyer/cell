# 大文档作者与存储重构实施记录

状态：P0 已提交 `ee81cc35`；P1 已完成本阶段验收，见 [P1 实施记录](large-document-p1-progress.md)。
2026-10-25 起继续已批准的 [P2／P3 实施](large-document-p2-p3-progress.md)：P3.0a 未接线
codec 子阶段与 P2.1a 已分别提交；P3.1a 已完成实际验收与 DATA_READY 独立终审，提交
`845d2c60`。P2.1b 集合／正式名称准入通过组合回归及实际验收，本次交付；GUI 可见拒绝
反馈仍在 P2.5 待验，未由 CLI 替代。整个 P2／P3 尚未完成。
以下保留 P0 的历史交付与观测范围。
日期：2026-10-23。实施基线 `e2bb9cbd`，分支 `codex/large-document-p0`。

用户已批准 [P0–P6 计划](large-document-authoring-implementation-plan.md)，先完成 P0。
主代理负责集成；编码为 GPT-6.1 sol high，关键协议审查为 Astra Ultra，自动测试与
Computer Use 为独立 GPT-6.1 sol low。各阶段独立测试、实际运行、同步文档后提交。

## 当前交付边界

P0 建立可重复观测、正式操作和消费者清单、后续接口与格式合同。它没有把普通属性改成
增量事务，没有改变项目持久格式，也没有实现分块保存、扩大正式容量或清理历史。
这些改善分别由 P1–P5 交付，P6 联合验收。不能把诊断工具交付称为卡顿或空间增长已解决。

| 工作包 | 当前产物 | 验收边界 |
| --- | --- | --- |
| P0.1 | Core/GUI 有界诊断、固定候选与隔离项目、profile、回归测试 | Native 开关等价、新进程重开及 Web 代表操作/页面重载通过 |
| P0.2 | 10 Adapter / 182 操作、77 控件 / 1088 字段登记、32 消费者边界 | 运行时精确对照与拒绝负例通过；范围见清单 |
| P0.3 | 来源、最小 typed root/effect、预算、双信封迁移、保留/Unknown/读者合同 | Astra 审查完成；属于未来实现合同，非实现验收 |
| P0.4 | owner、接口依赖、工作量重分配与退出清单 | 本阶段门禁完成；缺测指标与后续 owner 显式保留 |

操作/字段证据见 [P0 清单](large-document-p0-inventory.md)，协议见
[P0 合同](../architecture/large-document-p0-contracts.md)及
[ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)。

## 本次验证与观测结果

完整命令、源码/构建溯源、实际运行和限制见 [P0 QA 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p0/qa-summary.md)。

- Core 有界记录、跨 capture/thread、typed 作者开关等价和既有 Session 定向回归通过。
- App 三项诊断/来源身份回归默认并行通过；正式 Adapter/Registry 精确对照与清单拒绝负例通过。
- Native 正式 release 包构建/签名及 Web Trunk release 产物构建通过；不是全 workspace 测试声明。
- Native 两份副本都完成属性 `ONE → 节点移动 → TWO → Undo(ONE) → Redo(TWO)`、显式保存、正常退出和新进程重开；最终完整作者文档相等。
- Web 正式目录导入、实际属性/节点移动、Undo/Redo、保存和新 WebAssembly 页面重载通过；其最终内容对象与 Native 完全同 SHA-256、长度 2,173,823 字节。重载发生在同一 Chrome 进程，不冒充全新浏览器或磁盘冷缓存。
- 同一节点从 `[0, 1800]` 变为 `[64, 1800]`，其它节点坐标不变；持久根证明沿 Head → Catalog → current revision → content CAS 验 hash/长度，不能以拖拽手势或“正在保存”截图替代。
- 原 Parabola 的 28 文件与 r11 ZIP 最终 hash 核对均未改变。

Native 开启诊断时，三条代表操作的 dispatch → CPU UI update 样本依次为 **613.315 / 276.494 / 835.684 ms**。
采样时有外部构建负载，样本少，不能作为精确分位或后续优化倍率基准，也不是物理鼠标到屏幕呈现时间。
三条 trace 均得到 endpoint，Core 与 UI observer dropped 均为 0。Web 有一次额外的单字符输入尝试，
记录为 4 条 trace；最终作品相等，但不能将 Web 四条与 Native 三条当作等样本性能对照。

这轮五次接受（含 Undo/Redo）的恢复帧累计逻辑编码为 **124,607,327 字节**；观测到的成功
Storage 写调用累计 payload 为 **39,574,385 字节**。这些数值说明当前路径仍有明显的重复处理，
不是项目净增长或设备写放大，不能把嵌套阶段 wall 时间加成 CPU。P0 量化问题，修复仍归 P1–P5。

Native 首次冻结后有模块声明排序的纯格式变化；新增共享测试锁为 `cfg(test)`，不进入产品。
QA 保留原 manifest、最终 manifest、差异说明与实际构建时序，未用覆盖 manifest 冒充完全相同的首次冻结源码。
新增源码逻辑经两端实际运行与定向测试；原有编译警告、未采 GPU/present/分配器指标和外部负载限制详见 QA 证据。

## 诊断开启与导出

`cell_project::diagnostics` 默认关闭；`ProjectPerformanceCapture::start(capacity)` 显式启用。
容量限制为 1–4096 条，环形详情溢出有 dropped 标志，逐阶段累计计数仍保留；`drain`
只排空详情，不重置累计计数。Span 绑定创建时的 capture，旧异步任务结束不会污染新 capture。
字段为固定阶段、数值和明确身份，不保存文档正文或用户字段值。

Native 使用独立应用和用户数据，正常关闭时导出 JSONL：

```bash
CELL_AUTHORING_DIAGNOSTICS_PATH=/Volumes/App/codex/cell-large-document-p0/native-on.jsonl \
CELL_USER_DATA_PATH=/Volumes/App/codex/cell-large-document-p0/native-on-user \
  /path/to/isolated/Cell-Editor.app/Contents/MacOS/cell_editor_desktop
```

示例包路径是占位符，实际候选由 QA 证据指定。不得用这个配方覆盖日常应用或用户数据。
导出位于测量窗口外；强杀可能没有最终 JSONL，不能据此声称捕获完整。

Web 从已加载 wasm 模块显式调用：

```javascript
start_authoring_performance_capture(4096);
JSON.parse(snapshot_authoring_performance_capture());
stop_authoring_performance_capture();
```

每次 start 创建新的 capture_epoch，并立即提供空的 UI observer 摘要。stop 后仍可读取该批次；
stop 前已派发的后台工作或已建立的 span 可以在原批次迟到完成，因此 stop 不等于硬冻结。
旧工作不会进入后继批次；旧 Native 导出对象退出也不能停止新批次。Web 摘要同时包含
ui_observer 的 links、pending、endpoints 与 dropped，不能只看 Core ring 未溢出就认定完整。

这三个函数只管理诊断；作品修改仍走正常 UI/Command。Core 接受、恢复、保存、物化与
存储事件共用记录格式；GUI 另外维护有限 trace link，记录实际 Command ID、Session/cursor、
资源和图身份。没有 CID 的物化/存储统计保持全局未归因，不按相邻时间强行归给单命令。

## 指标的确切含义

| 指标 | 实际范围 | 不能推出的结论 |
| --- | --- | --- |
| span elapsed | 原路径尝试的墙钟，可含 await/失败/提前返回 | 线程 CPU 或成功处理耗时 |
| dispatch → receipt / UI update | 控制器调度起点、真实回执消费与 UI update 终点 | 物理鼠标释放 → GPU/屏幕呈现 |
| busy 观察 | dispatch → receipt consumer 开始 | 此刻业务 busy 已解除 |
| projection ready | 实际 sync_author 安装后，同 owner 与精确来源 stamp | 未装载或其它 revision 已回显 |
| materialize | 原 OnceLock 编码执行计数及已有缓冲长度 | 隐式额外编码来测量大小 |
| logical bytes | 原对象存储请求 payload，包含去重请求/失败前尝试 | 净新增对象或磁盘占用 |
| physical bytes | 成功 Storage API 写/batch payload | 文件系统分配块、fsync 耐久或所有后端 I/O |
| render span | 既有 process_frame 显式 runtime.render 路径 | 所有渲染路径或 GPU 用时 |
| HostFrameStats | 原 Host 帧墙钟；最近 128 条、全窗口 count/max/固定桶 | OS CPU、作者 revision → present、精确分位数 |

`work` 字段按 stage 解读：只有相应字节/条目观测阶段赋值；纯计时阶段的默认 0 表示
没有该项计数，不证明没有分配、编码或 I/O。不可将 Accept 等阶段的默认 work 值当成成本为零。

Host 帧桶界为 1/4/8/16/33/66/100ms 及以上；frame_interval 包含 idle，不能直接认定
为卡顿。最多给出分位所处桶区间；缺少样本的精确 p95/p99、全分配器统计、GPU/scanout
及确认到可见呈现指标明确未采。详情截断、observer overflow 与 pending traces 必须一并报告。

## 数据保护与可比性

本轮只读原件：`/Volumes/App/Cell Projects/Parabola.cell` 与
`/Volumes/App/Cell Projects/Parabola-r11.cell.zip`。新基线原项目为 28 文件、38,191,833 字节，
不能沿用先前分析中约 228 MiB 的另一状态。完整 hash 基线、候选源码指纹、构建与运行日志、
副本和截图位于 `/Volumes/App/codex/cell-large-document-p0`。

所有编辑分别进入 `native-off.cell`、`native-on.cell`、`web-source.cell` 等隔离副本。
相同命令的开关等价测试核作者内容、Catalog、Undo/Redo 与原编码/打开次数，禁止诊断为测量
而再读/序列化正文。真实采样需记录 release profile、窗口/字体/图规模、机器负载和样本数；
不能与旧 dev harness 数字作直接性能倍率比较。

## 工作量与下一阶段

P0 审查确认，旧 reader 可能直到 Undo 才解释 opaque delta。因此首次新 UI 属性 delta 在 P1
持久化前，就须启用 Manifest/Head capability 强拒绝门和迁移半态恢复；保持旧 schema 名称
不足以证明兼容。相应 3–5 工程人日从 P4.0/P4.4 前移 P1.0/P1.2，总预算不变；P3 再追加
共享历史/WAL 能力，不重复实现迁移内核。
P5.1/P5.2 倾向原区间上部 9–11 / 11–14 人日；若发现不能 fencing 的长期裸读取，
显式使用 3–6 人日风险储备，不暗中削减故障验证。

P1 从同一 Session owning root/effect/投影租约纵切面开始；领域属性 overlay 与 Core 小回执
在冻结接口后并行，前端接精确切片；共享 Core 文件由单一 owner 顺序集成。
P0 当前合法规模回归不能提前证明 5k/10k 产品支持；后者仍是 P4/P6 门禁。

2026-10-24 的 P1 实机验收另行登记两项基线问题，均不冒充本阶段已修复：

- [ ] P2 结构编辑：重复连接同一蓝图边应符合现有操作描述的幂等合同。P0 已有的
  `retain + push` 会改变连接数组顺序，后续相同正文也可能增加历史；保留真实 GUI
  Command/恢复帧证据，后续同时验字节、Diff、历史与真实换线行为。
- [ ] 字体准备后续：真实 P0 与 P1 Web 在 1920×1080、DPR 1 的同课件蓝图视图均出现
  `AtlasDimensions` 并暂停输入。定位具体尺寸/缓存分支后再修复；1280 视口通过与重载恢复
  不能替代故障根因和恢复验证。当前证据及范围见 [P1 记录](large-document-p1-progress.md)。
- [ ] 读取侧扩展验收建议：固定可见内容与查询目标，仅增加当前合法容量内的不可见内容，
  对照纯 Command 与正常可见 UI 刷新，记录分配、全文请求/物化和响应分位。参考 VS Code
  2018 年工程复盘，详见 [读取侧放大对照建议](large-document-p1-progress.md#读取侧放大对照建议)。
  当前未执行该规模/分配/P95 对照，不把现有零全文计数等同于已通过。

## 并行前置产物

P0 验收期间，独立代理完成 P1 普通属性纵切面草案及 P1/P2 差分 oracle、P3 故障矩阵。
它们位于本机生成物目录的 `p1-preparation/` 和 `future-qa-preparation/`，未修改生产代码、
未构建或操作 UI，不与 P0 QA 争用构建/验收资源。其测试矩阵是后续任务，未计为已通过。

未采指标的后续 owner：D 在 P1 定向 oracle 中补必要分配/峰值计数，C 负责来源到呈现关联；
Storage/C 在 P4 平台 I/O 验收区分 payload、后端调用与磁盘分配量。P0 不用 wall span 或
逻辑字节替代这些指标，也不以本阶段数据证明最终帧率和空间稳态。
