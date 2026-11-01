# S2 属性投影、连续草稿与原请求回执

2026-11-02，源码基线 `c54cce5d`。本页记录 S2 输入与投影子阶段；最终冻结候选为
r17，限定输入子阶段完成。r13 读取租约校验及连续草稿已验，真实取消暴露的帧门禁残留
已窄修；最终候选通过相关 Native、应用 wasm 编译及同源新包 GUI／运行／保存／新PID。
慢盘、Save Writing、真实背压和持久失败仍需与 S3-P 联合验收，不由本片替代。

## 代码边界

领域 `inspector_schema` 提供单字段读取和同 schema 的实际字段变化。Frontend 将
Inspector 更新分为 Values、Structure、Context：值变化更新受影响行；结构变化重新
核对行与选项；仅来源上下文推进时不重新生成字段、选项和控件。节点语义仍由领域定义
解释，通用存储、预算、历史与恢复没有增加节点或库名白名单。

字段提交绑定原 SemanticRequestId、项目 binding、控制器 view、局部 view 和 Draft
generation。成功或失败回执只处理相同请求；N 的回执不能删除后续 M 草稿。只有资格
完整的自身成功回执可以衔接后继编辑基线；取消、冲突、切图、撤权与旧来源仍按原入口
拒绝。IME 正在 composition 时，规范化值不能清掉 preedit。

Host 将真正的 Blueprint 准入阻塞与无关只读查询区分开。正式写入仍使用原 Command
context 与准入；显示连续性只在完整项目、owner、session、binding、view、原 snapshot、
cursor 和有效 root lease 下保留。非热更新跨原读取窗口时，唯一 accepted-presentation
槽仅记录原请求资格、弱文档引用与原 lease，没有正文、作者版本、独立任务队列或写入口。
原 Loaded 精确命中目标后才形成自身 ACK，迟到 Loaded 不得清除新槽。

Reference 读取的成功状态按原 CID 和目标 cursor 传播，保留原提交 ACK、trace 和其它
effects。它修复“已完整交付却仍显示待读取”的状态丢失，不把读取成功改称持久化成功。
G3 已提交的真实 worker 与 retry timer 区分保持原行为。

## 可复验的实际 SDK

正式 fixture 位于
[S2 SDK 样本](../../../app/cell_editor/tests/fixtures/s2-sdk/README.md)，包括实际 SDK
源码、锁文件、许可及原始归档。`concat.cellfn` 为 158918 B，SHA256
`a7bf1bfb6c659d4c2df82f7ce62e27fbff91388133ff82cafc88378936b04c5e`。
它经正式导入、精确来源保存和节点创建取得身份，没有手工制作包或预置存储分支。

| 回归 | r11 已执行结果 | 最终 r13 |
| --- | --- | --- |
| 真实 gain 参数，Inline 非热更新 | 1 passed；3882 B，接受两次，cursor36→38，最终 gain4、错误为空 | 1 passed，5.63s，exit0 |
| 真实 String 输入，Reference 非热更新 | 1 passed；N 结果19002 B，M 前 NodeData5378 B，接受两次，cursor4→6，最终2048 B、错误为空 | 1 passed，2.58s，exit0 |

r12 的 property／IME12项与 field-feedback6项通过，r13 未改变相关源码。r13 重新验证
context-none2项（含 lease-port-denied 分支）、single-page1项、multi-page1项，以及上表
两个 SDK 用例，全部 exit0；显式 MemoryFirst frontend wasm check 也 exit0。
各门81项源文件前后摘要相同，`io_errors=[]`。原命令、实际测试数和原始收据摘要见
[验证收据](verification-receipts.json)。构建耗时与测试运行时间分列，Debug 数值不作为
最终 Release 性能结果。

r13 官方 macOS 打包命令 exit0，构建窗口81项摘要保持一致。专用包
`dev.cell.s2.qa20261102` 的 App SHA256 为
`0c25ec76e41ce8bf1904feee1d1fe54c9f32e6b61090b6d08bb7fc3402b61a54`，
helper 为 `aebe50b4e86d9ab85a038e8fb571c3280be16872256488db8aef547f16080f98`；
7文件 bundle tree 为 `eae7d4bd411fae519523834bff680ebc0a7384eefcc72070ddea0e22c54cfbc3`。
见[r13 构建身份](r13-build-artifacts.json)。最终 r17 产物另见下文。

## r13 真实 GUI 与 r14 帧末门禁修复

r13 实际完成 gain 草稿取消、确认及后继编辑，Saved37/revision27 后正常退出，新 PID
完整语义快照相同。最初修改的 gain4 属于未接线节点，因此其 Run8 不证明该字段参与
计算；这次观察保留，不据此宣称改动后的运行值正确。

补验改用实际接线的 SDK 调用：`left=2`、`right=10`、`weight=0.25`、`gain=4`，
按 SDK 公式 `(left+(right-left)*weight)*gain` 应输出16。GUI 运行时实际为作者39／
恢复39、Saved38／revision28，`fully_published=false`；原运行冻结 ConfirmedAuthor39，
screen/console 都输出16，diagnostics/faulted/dropped 均0。自动保存覆盖39／revision29
后，新 PID 冷开完整语义快照231993 B、SHA256
`48edaa38e54577ecde884504938fcbc140a407e536d125e4057afd3e4668c282` 与保存前一致，
再次运行仍输出16、零错误，两个进程均正常退出0。显式 Cmd-S 前保存已完成，不能把
该次物理发布归因于 Cmd-S；自动保存沿产品原 Save 路径取得的回执有效。

记录见 [r13 GUI](r13-gui-result.md)、[未保存作者运行](r13-connected-author-run.json)
和[冷开运行](r13-connected-cold-run.json)。首次锁屏期间启动的 PID72239 退出码未知，
不算正常关闭通过；其后有效进程与原 source 分别记录。系统 IME composing、GUI 内
ACK 重叠、Web GUI 及慢盘联合门未验；EUI 自动 IME 与真实分页回归保持各自范围。

同源 GUI 两次复现普通 String 改字后 Esc，Run 禁用且 pending=false，等10秒也未恢复。
同一 Format Text 未编辑时的 focus、Tab、Esc 均保持 Run 可用，排除节点类型及 active
Run 限制。源码发现帧初冻结 DraftActive，稍后取消后，帧末按钮仍合并旧 gate；没有新
输入时不再结算。r14 保留批中执行的保守 gate，只在全部作者动作／回执处理完、最终
菜单／标题栏投影前结算，gate 变化时更新原 Run 菜单状态，不新增常驻唤醒或后台查询。
独立 [r14 窄审](r14-gate-review.md)通过。最终回归用普通 Blueprint 的 Format Text 与
普通 UI 的名称字段，覆盖同一真实 Input/Draft/gate；未把无关的嵌入逻辑创建能力纳入
本片。两轮同一 process_frame 后直接核 retained toolbar/menu，不插入额外输入；同批
raw Run 仍拒绝，正文/cursor/history 不变。r17 String Esc1项、真实 Pending writer1项、
scalar lifecycle1项均通过，应用显式 MemoryFirst wasm check 通过，95项摘要保持。

新增测试准备过程的失败保留：早先嵌入 Blueprint handler fixture 在准备阶段被拒并带
RevisionConflict，未到门禁断言；普通 UI fixture 一度使用错误 serializer，均仅收敛
测试准备及正式 codec；
没有新增业务 producer、兼容入口或忽略失败。另一个既有 declaration lifecycle 整例仍
FAIL：`behavior.variable_create` 不在当前 descriptor 登记的九项 `blueprint.*` 中，
Core 准确返回 `Full action outside registered operations`。它在释放真实 writer 后的
drain 失败，后续 Accepted／保存／重开没有通过；源码早已区分 scalar 专片与该声明
profile。本片不以扩大白名单修它，也不把该整例改记为通过。

## 最终 r17 新包与真实验收

正式包 `dev.cell.s2.r17.qa20261102`，App SHA256
`4b9f4221ccda39045cf85d910f2e67c556c03d7ce44d354151a633211c7fedc2`，
helper `4f66a5ab7f62796003716e800a703e7b4845bdbba4bad89f3dea7c9a93aa7670`，
7文件 tree `3f439af69d360d15c031ba7587257e558bfcd4c7df4c8b3fda5fc0248c17e186`。
正式脚本 exit0，见[最终构建身份](build-artifacts.json)。

从正常关闭的 Saved39/revision29 项目复制1287文件，复制前、源后及验后账本一致。
新包实际 String 改字后 Esc，首次自然读取即恢复原值并显示 Run enabled，无需再次
选择节点；与 r13 等10秒仍 disabled 的反例直接对照。接线 SDK gain4→5 后 Run20，
符合 `(2+(10-2)*0.25)*5=20`；冻结 ConfirmedAuthor40/revision29。随后只读观察时
自动保存已到40/revision30，因此 r17 不声称独立观察到作者大于 Saved。

保存回执 fully_published 后 PID92067 正常退出0，新 PID92170 冷开 gain5，完整语义
快照231993 B、SHA256
`9124db36716d215c53b5973f6af33ec3971469887cd2313214159c27b7bdc760` 与保存前相同。
GUI 再授权／运行仍输出20，screen/console 各一条，diagnostics/faulted/dropped 均0，
第二进程正常退出0。见[最终 GUI](gui-result.md)、[运行](author-run.json)、
[冷开运行](cold-run.json)、[取消后状态](escape-status.json)与[冷开状态](cold-status.json)。
最初锁屏进程89129退出未知，保留为未知而非崩溃或正常关闭。旧 runtime CLI 仅只读
观察不变协议，不称同源 CLI；作者动作均来自实际 GUI。系统 composing、GUI ACK
重叠及 Web GUI 未测，不从自动 EUI IME、真实分页或 wasm 编译外推。

gain 的 root-read Busy 只稳定原只读投影窗口，不持 writer，也不模拟慢磁盘。它依赖
正常关闭的 Saved35 seed，明确为 `#[ignore]` 专用 QA；显式运行必须提供并校验原 seed
账本。普通测试编译不依赖本机生成目录。String 用例自行正式创建项目，无外置 seed。

本机完整原始收据位于
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/`。
代码、测试、实际 GUI、浏览器及持久化各自取证；无窗口 EUI 的 Text/IME 测试不冒称
系统输入法实测，wasm check 不冒称浏览器运行。

S3-P 联合门还必须覆盖真实 ResourceLock 在途：Desktop 的 lease validator 使用
`try_lock`，锁忙会返回 Busy。当前只读 BusyPort 窗口没有持有真实 writer 锁，不能据此
证明慢盘或 Save Writing 时仍保留 Draft。后续需分别验证短激活窗口、已释放 Session 锁
的实际后台写入、真实背压与失败；不得为保草稿跳过当前权限校验。

## 冻结、格式与未关闭门

r13 共81项源文件及 fixture，摘要
`c9a70535aee3a24ed990fbc8bd299defdd36234c6d089f3aeb6aac9e234030ad`。
原 r12 摘要为 `9788ebdf28ce0f3f7dbcc518b90f02f95800034f091456660b1f430ceec2d497`。
r12 将测试归档改为仓库相对引用，并明确专用 seed 回归入口；r13 仅再改三份文件，
包括生产 validator 一行及两个回归文件，其余78项不变。
Reference4、Program1、working2、descriptor6 及持久 delta 格式均保持，不增加旧格式兼容。

当前 r17 冻结95项，摘要
`b095361703954c47c09403d533cb13de5902c6a9203e4f66146d1c401612077f`；
原 r13 的81项中仅 `ui.rs` 改变，其余80项不变，额外14项覆盖 gate／测试依赖。
[当前源清单](source-manifest.json)、[r14清单](r14-source-manifest.json)与
[r13清单](r13-source-manifest.json)分别保留。r14→r17 仅测试准备变更，生产修复字节相同。

独立审查确认 r12 的 `receipt_delivery` 显示 fallback 只检查会话打开模式及 lease 字段，
没有调用当前 `validate_author_root_lease`；Writable 模式本身不证明读取权限或 lease
生命周期仍有效。r13 补相同 validator，独立复核确认原 P2 关闭。负例先经真实 Desktop
端口校验有效原 lease，再在现有端口注入 PermissionDenied；会话仍为 Writable，核对
validator 调用、旧 Inspector 退休、零新命令与 cursor 不变。这是端口拒绝契约回归，
不是直接修改实时 catalog policy 的撤权测试，不新增权限生产 API。

保留两项真实失败边界：七函数 scalar 包的正式导入仍被原预算拒绝；4000 B 转义 String
的 N 完成 Reference 与精确 ACK，后继 M 被 Core topology fallback 以未接入普通参数
持久编辑拒绝。现有收据未暴露 delta 与配对 Diff 实际长度，尚不能判定具体触发哪一道
大小门。2048 B 用例不关闭该边界，也没有提高配额或抹去失败。

600/700 长历史冷恢复、PinShape、局部删除、S3-D 生产页与精确 Saved、S4 回收和 S5
最终性能仍按[交付清单](../../development/blueprint-storage-s5-delivery-checklist.md)推进。
