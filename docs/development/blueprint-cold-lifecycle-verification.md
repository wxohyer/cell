# Blueprint 冷恢复生命周期验收

## 目的与已验证基线

本专项解决 `file-storage` 的正式 600／800 节点冷恢复，并保护继续编辑、历史操作、
保存与下次恢复的同一条生产路径。沿用 ProjectSession、Reference v4、正式
Blueprint Adapter 和原预算，不以清理历史、种子构建或提高 Cold/Hot 限额替代修复。

基线 `a15fff704aba3e8ea9a8f17674dd078415677fc3` 在
[运行 41727301963](https://github.com/wxohyer/cell/actions/runs/41727301963)
完成正式 Native 100／600／800、新进程冷开、续编和 Preserve 保存；119 项定向
Rust 回归、wasm 编译及预检均通过。该基线尚未运行下述完整四进程生命周期和
真实浏览器门。后续提交的结果必须读取对应 SHA 的 CI，不继承旧提交的通过状态。

扩展门首次运行于 `42087cbd25d80cafad3046db41786ff909178257`，
[运行 41773821802](https://github.com/wxohyer/cell/actions/runs/41773821802)
发现原首次冷开门未覆盖的两个容量缺口：800 在保存后重开时，canonical 正文把临时
工作上界同时用于 Resident 预留；600 在 13 Undo／13 Redo 后最终重开时，历史材料
Vec 的扩容持续消费未实际使用的保守容量。100 的四进程已经完成，600／800 的这些
失败必须在后续同提交全流程中消除，不能用之前的首次冷开通过替代。

修复保留原作业总额、临时工作上界和每笔真实消费：canonical 的留存预留由输入与
返回容量共同界定，并实际检查本次输入上界；已有不可变物化输入只借用，只有本次
首次物化才收费，返回的新 Vec 始终按容量收费。Vec 扩容仍先锁定原峰值，成功后对整个实际
新 buffer 结算，失败消费完整预留。相关边界和测试见
[Project 当前计费说明](../../project/README.md)。同轮 Chrome 的 12 项已通过，
双 owner 用例则暴露旧 oracle 临时构造未准备 Adapter；该 oracle 改用本次正式创建
已经按 Project budget 准备的 Adapter，仍从完整原字节打开独立 root，每次 provider
重开继续创建新 Adapter。所有正文、投影和历史断言保留，后续必须重新实际运行。

后续 Release 归因在 `c4f7d757cbef8125bee8f833932bd3f977860194` 的
[运行 41783029584](https://github.com/wxohyer/cell/actions/runs/41783029584) 中确认：
600 最终恢复与 800 保存后恢复分别累计消费 266,683,922／267,458,777 字节 Resident，
与各自剩余额度相加恰好为原 256 MiB。辅助验证的正文上界单项分别收费
55,164,384／73,440,672 字节，各调用四次；这是逻辑收费，不能解释为实际 RSS。
该函数在空辅助块下也先消费 `32 × document.len() + 65536`。后续修复为明确无分配
且返回 None 的空验证提供独立合同，保留真实 callback、完整峰值、环境准备和错误
收费。另移动同一次 acted proof 已生成的 canonical 输出，保留独立 frozen 比较。
这些修复是否使 600／800 完整闭环通过，仍以对应候选的完整 CI 为准。

`dc72863640e026e5348cdbdf45de4dec81bb1f67` 的
[运行 41787805389](https://github.com/wxohyer/cell/actions/runs/41787805389) 中，100／600
已完成全部四阶段；800 完成前三阶段及 13 次 Undo／13 次 Redo，最终冷开仍在 WAL
第 834 条因 Resident 不足失败，申请 1,803,558 字节时剩余 1,615,195 字节。
同提交的 171 项回归、wasm 和真实浏览器 13 项均通过；格式检查存在四处已取得固定
formatter 输出的差异。失败进程的通用 Future Box 计费点累计 17,047 次、22,260,192
字节，其中还含其他 state／Save 子任务，不能全算成逐叶开销。后续迭代遍历修正
实际移除每条历史叶子的独立盒子，同时对每根 walker 和 33 帧栈预付真实存储费用，
保留原读取与结构校验。最终 800 全闭环及新增回归仍须由该候选的完整 CI 证明。

迭代遍历候选 `7fca8ae564f274a3194d99022a62288d34d4df70` 的正式 Native 门
首次完成 100／600／800 全部四阶段。随后仅修复测试导入与格式的
`9af46fabd38f395b2686a5211a001c6f5a966925`，在
[运行 41794748530](https://github.com/wxohyer/cell/actions/runs/41794748530) 中完成
175 项回归、wasm、Web 13 项和全部预检，但 800 的最终恢复仍失败：最后一次 Redo
对应的 WAL 841，从 cursor 837 恢复至 838，申请 1,803,558 字节 Resident 时剩余
1,778,335 字节，缺口 25,223 字节。600 的全部四阶段通过；800 已完成前三阶段和
13 次 Undo／13 次 Redo，没有超时。两轮 17 份冻结正文的长度相同，实际构建和保存
收据却显示失败轮多生成了 62 个 IndexNode；成功轮按原策略未保留 CAS 正文，因此
不能将全部收费差异精确归因于索引形状，也不能把前一轮的绿色继承为最终结论。

下一处修正针对当前领域身份比较的真实重复分配：Adapter 可以借用与当前
`domain()` 相同的名称，默认不提供该能力。已实现借用的 Adapter 在每次比较时
重新返回当前名称，Core 继续比较完整 codec 身份并执行原 profile、权限和材料鲜读
检查。原 Work／Stage 预付保留，少收的 Resident 仅对应本次不再构造的身份 String；
默认 Adapter 仍走原 owning 返回值及完整收费路径。成功冷开也输出当前作业剩余
额度，以便同时核验完整生命周期和余量；最终结果仍须读取对应提交的实际 CI。

## Native 的四个冷进程

父进程通过正式创建命令形成样本，并保留原 12 个操作及第六个操作后的 Saved。
每个操作的效果由原 oracle 验证，完整作者快照在当时独立冻结为新文件；不能由
重开后的结果反过来覆盖 expected。正常构建历史一直保留。

| 阶段 | 实际操作 | 必须验证 |
| --- | --- | --- |
| initial | 新进程恢复 Saved N 与未保存作者 M，继续 Title，flush，Preserve | 两份完整正文、原作者 revision、精确 cursor、公开历史、保存后 clean |
| history | 第二新进程读取续编保存，再执行续编加原动作的全部 Undo | 每一步恢复原 snapshot 字节与作者 revision；cursor 前进一次；Saved 保持原值；每一步真实 flush |
| redo | 第三新进程读取 Undo 后未保存作者及非空 Redo 栈，逐步 Redo，再 Preserve | 作者与 Saved 的分离、完整历史计数、每步正向 snapshot、最终完整作者与保存正文 |
| final | 第四新进程读取最终项目 | 完整 Author/Saved、精确作者 revision/cursor、公开 Undo/Redo、dirty=false |

默认原编辑为 12 次，因此 Undo 和 Redo 各 13 次。作者 revision 随历史恢复到原值，
EditCursor 则每接受一个历史命令前进一步；两者不能混为一个单调计数器。
history 阶段之后不保存，确保 redo 阶段确实恢复未保存作者和非空 Redo 分支。

每个 child 保留原 120 秒限制；父级样本和构建各为 1200 秒。正常自动 maintenance
和 coverage checkpoint 保持工作，Save 的真实 `Applied`／`Validated` 状态单列。
不能只按“执行了 26 次历史命令”推断下次打开一定重放了 26 条未覆盖 WAL，也不能
禁用正式 maintenance 来制造该结论。物理 WAL 覆盖范围须另查实际项目记录。

完整字节及身份比较由 Rust harness 执行；Python launcher 额外核对四个真实 child
PID、按序 open/check/exit、每条历史步骤、跨进程的 cursor/revision/history 连续性，
以及 roundtrip、Save 和 final 的先后关系。任一原操作失败、缺少阶段、零业务执行、
非零退出或不完整收据都不能得到 `cold PASS`。

由于相同生产算法已经出现过一轮通过、另一轮触及预算的实际差异，当前 workflow
在首次 100／600／800 完整门成功后，再在独立目录通过原 launcher 构建新的
600／800 项目并重复四阶段。重复样本不复用首轮项目或缓存作者状态，配方、预算和
子进程超时均相同；两组原始收据分别保留，第二组失败也使门禁失败。

## Native 复跑

在干净 checkout 中使用仓库指定 Rust 和 Cargo.lock，先拉全 LFS 及依赖，准备
Python 3.11 或以上。以下目录由脚本独占创建，不能复用已有 run：

```bash
cell_cold_run_root="$(mktemp -d /tmp/cell-cold-verify.XXXXXX)"
python3 scripts/run_blueprint_cold_gate.py \
  --work-root "$cell_cold_run_root/work" \
  --output-root "$cell_cold_run_root/evidence" \
  --nodes 100,600,800 --edits 12 \
  --case-timeout-seconds 1200 --build-timeout-seconds 1200 \
  --archive-failed-max-mib 128
```

入口：[Rust S0](../../editor/blueprint/tests/blueprint_storage_s0.rs)、
[launcher](../../scripts/run_blueprint_cold_gate.py)、
[收据拒绝回归](../../scripts/test_blueprint_cold_gate.py)、
[只读报告器](../../scripts/blueprint_storage_s0_report.py)。

## 真实 Web 后端门

[同一 workflow](../../.github/workflows/cold-open-convergence.yml) 的 `web-backends`
任务使用真实 Chrome、匹配 ChromeDriver，以及由 Cargo.lock 决定的
wasm-bindgen-test-runner。它独立执行以下 13 项现有测试，逐名核对列表、实际调用、
通过结果和最终计数，不能把仅编译或零测试成功计为运行通过。

| 目标 | 范围 | 项数 |
| --- | --- | ---: |
| cell_storage / web_storage | IndexedDB 与 OPFS 的持久、目录、取消、预算、批次和有界读取 | 7 |
| reference_project_loop | 双 owner 正式编辑、未保存恢复、Undo/Redo、scoped Preserve 和重新连接 | 1 |
| reference_idb_fault_recovery | abort、intent Unknown、final Unknown 的真实恢复 | 3 |
| reference_sdk_creation | 真实外部 SDK 导入、保存、重新连接和继续编辑 | 1 |
| pin_shape_sdk_command | 真实 SDK 模式变化及正式历史／预算路径 | 1 |

IDB 故障文件中需要同 origin/profile 的两阶段 producer/新浏览器 consumer 不属于
这个自包含门，不能无筛选运行后声称浏览器进程冷重启通过。Native S0 当前不是
wasm 用例；这里的小图 Web 后端测试不代表 600／800 节点 Web 或 GUI 输入／绘制验收。

## 证据与生产接入

每个结果绑定源码 HEAD、干净 tracked 状态、Cargo.lock、工具链和实际构建／执行
收据；Native 还记录测试可执行文件摘要。失败时保留原始错误和受限失败项目归档。
冷开预算诊断应保留具体阶段、操作、作者位置、请求额度和剩余量，不将逻辑
Resident 账本当成 OS RSS。

Native Release 门可通过 `CELL_REFERENCE_BUDGET_TRACE=1` 启用同一套有界费用诊断；
默认关闭，其他值不启用。当前 workflow 只在正式 Native 样本步骤启用，并由四个
新进程继承。诊断仅保留静态调用点、类型名、固定 Role 与数字，每张计数表最多
128 项，失败时输出有界摘要，不保留作者或请求正文。这是每线程累计的逻辑收费
观测，可能覆盖多个 Budget；不能将其解释成单作业独占值或实际堆内存采样。
同一开关还使成功的冷开输出 `COLD_OPEN_BUDGET_OK` 和该作业当时五轴剩余额度；
这条成功收据直接读取返回前的 Budget，不用线程累计计数反推可用余量。

正式 Editor 默认启用 `memory-first-authoring`；GUI、HeadlessHost 与 CLI 通过
`session_api::configure_product_provider` 装配同一生产 Adapter。Native 与 Web
Provider 均进入共享 ProjectResourceSession，平台差异由字节后端与租约适配承担。
源码接线正确不代替实际 GUI 运行；此专项分别报告 Native 生命周期、定向回归、
wasm 编译和真实 Web 后端测试。

相关契约：[输入与 Command](../architecture/editor-interaction-command-contract.md)、
[存储类型解耦](../architecture/storage-type-independence-contract.md)、
[内存权威与可靠恢复](../architecture/project-memory-persistence-contract.md)。
