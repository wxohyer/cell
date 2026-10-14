# M2A 函数包作者与运行验收

2026-10-14，分支 `codex/blueprint-function-library`，基线 `8bf7e4d9`。
Native 和 Web 的最终构建均已完成实际运行与冷重开验收。
[验收收据](receipt.json)分别记录自动化、构建、运行和视觉证据；源码清单绑定本阶段最终修改。
完整日志、截图、QA 项目和验收应用在
`/Volumes/App/codex/cell/blueprint-function-library/m2a/`，下文称 Q。

## 实现边界

外部 `.cellfn` 经不可变 `FunctionPackageProjectAdapter` 和 sealed import 导入为
`.cellfunclib`。Project 提供领域无关的聚合 blob 校验；Editor 只消费静态验证，
Native/Web 执行器由应用组合。节点保存完整来源与精确实现，运行冻结 archive/module
闭包，不按库名寻找最新版。缺失来源的恢复和兼容升级使用正式作者 Command。

GUI 与 Native CLI 共用原 Session 的授权核验 proof 和应用安全点。授权仅属于应用会话、
项目和精确摘要，不写作品或 Undo。完成目录投影和 proof 弱绑定原 Session，关闭后不保留
写租约；原对象、generation、作者游标和权限仍须在安全点校验。
活跃读取按有界协作取消退出，不回放未知作者写入。

应用 Task 桥保留有界请求/完成额度，暂停完成进入 FIFO，暂停时不消费 VM 或 active clock；
恢复只接纳一次。撤销、停止和 Owner 退休拒绝尚未接纳的旧结果。
使用方式和预算见[项目函数库](../../../app/cell_editor/docs/function-libraries.md)。

## Web 实际创作、执行与冷重开

在默认 `1200 × 852` 视口中通过正式菜单打开 IndexedDB 项目 `FunctionLibraryWebM2A`，
从文件选择器导入同一真实 Rust guest 包，保存位置为
`Assets/function-library-probe.cellfunclib`。目录显示探针名称、1.0.0、精确摘要及 7 个函数。
本次执行授权从“允许本次执行”变为“撤销执行授权”。

文件菜单最初将新增导入项放在末尾，默认高度下不可见，滚动也未显示。已将这个新增项
移到项目导入之后；实际页面确认入口可见，Windows/Web 窗口菜单回归通过。

在 `Blueprints` 由菜单创建 `New Blueprint.bp`。节点库同时显示内置 Function 和外部 Task；
创建外部插值 Task 后 Undo 移除、Redo 恢复。Inspector 通过正常粘贴与 Enter 确认
`a=10, b=20, t=0.25`，再创建 Print String，手工排布并连接：

- BeginPlay → Task.exec；
- Task.completed → Print.exec；
- Task.result → Print.In String。

真实执行完成，输出为 `12.5`。停止后原三节点、三连接和参数保持不变。自动保存完成后
显示 clean；随后在 clean 状态下点击保存，没有据此宣称新的持久发布。

原页面 `1849944244` 关闭后，新页面 `1849944250` 和新 WASM 实例从项目列表重开原项目。
节点、连接、相对布局和三个参数恢复；显示的资产短 ID 在两次运行中均为 `183d096cebf0`。
新页面的未授权试跑明确拒绝；重新授权后再次完成并输出 `12.5`，随后停止。
详见[Web 冷重开证明](web-cold-reopen-proof.json)。

本项比较的是 GUI 可见字段、连接、来源与运行结果，没有声称完整 Web 作者 JSON 逐值比较；
共享作者身份与保存回归另在 Chrome headless WASM 中通过 9 项。
Web 冷重开指新页面和新 WASM 实例，没有重启整个 Chrome 进程。

![Web 冷重开后的参数、三根连接和真实输出](web-final.png)

![新会话缺少执行授权时明确拒绝](web-no-grant.png)

## Native 实际运行与正式 CLI

较早 M2A 候选已实际通过文件导入、目录授权、外部 Task 创建 Undo/Redo、三个参数、
三根手工连接及 `12.5` 输出。关闭旧进程后用新进程重开，完整 `document.query` 结果
与关闭前逐值相等，包括身份、连接、来源、布局、Revision 和 clean 状态。
无授权试跑被拒绝，正式 CLI 重新授权后 GUI 再次输出 `12.5`。
见[Native 冷重开证明](native-cold-reopen-proof.json)。

正式 CLI 的 prepare/cancel 确认 staging 清理成功；prepare 不隐含执行授权。
prepare/apply 返回 `AcceptedInSession`，游标只推进一次，只创建一个资源。
正式 Undo 移除同一资源，完整原蓝图查询与导入前一致，目录恢复原包集合。
这些回执没有被记成新的持久发布，见[CLI 核验摘要](native-cli-verified-summary.json)。

![较早 Native 候选冷重开后的实际输出](native-earlier.png)

最终 Native 构建 `cell_editor 0.1.0:346294784:1791944955687235365` 在 PID `79907`
通过正式恢复命令恢复原日志，恢复核对完成后试跑按钮可用。首次未授权试跑明确拒绝，
通过 GUI 为原精确包授予本次执行权限后，实际 guest 输出 `12.5`，停止后原图恢复。
恢复后的自动保存将 ProjectRevision 从 29 推到 30，蓝图 document revision 仍为 10；
完整作者查询只有 ProjectRevision 不同，其余字段与最初 GUI 作者状态逐值相等。

随后通过应用菜单正常退出 PID `79907`，确认退出后用相同最终构建的新 PID `80374`
冷重开同一项目。没有待恢复窗口，完整 `document.query` 与退出前 PR30 的结果逐值相等，
包括所有身份、来源、覆盖值、Pin、连线、布局及 clean 状态。新会话再次拒绝未授权执行，
GUI 重新授权后输出 `12.5`，Run 短 ID `a1c37102b3f8`，停止后仍为原三节点三连接。
见[最新 Native 证明](native-latest-proof.json)。

![最终 Native 正常冷重开、参数及实际输出](native-latest.png)

验收中发现函数包 Adapter 缺少正式语义查询：修复前 Native `document.query` 对真实包
返回 `Unsupported / domain does not implement current project-scoped discovery`。
现已提供严格校验后的单个只读摘要节点，使用实际 Project/Asset 身份与原 document revision，
无写操作、不读 blob、不执行 guest；最新 Native 正式查询成功。
同时复现并修复 Restore Applied 后恢复窗口隐藏、核对失败重试入口不可达的问题。
未核对完成时保留原 fence 和可见重试入口，Later/Escape 不隐藏；只有原 Session、项目、
generation 的授权核对 ACK 才退役 fence，不跳过领域查询或重复 Restore。

早期窗口工具锁屏、独立应用首次打开等待 macOS 可移动卷权限的问题已由用户解锁并授权。
验收包由正式 open/recovery 读取，没有删除或改写租约。恢复 fence 阻挡正常退出的旧进程
仅在正式作者查询确认完整正文一致且 clean 后结束，原恢复日志保留；最终 PID79907 则正常退出。
锁屏、权限、旧候选和原失败日志仍保留在 Q，不当作最终产品通过证据。

最终 Web 构建又由新页面 `1849944289` 重开同一个完整 ProjectId 的 IndexedDB 项目。
默认视口为 `1710 × 951`；未修改视口以容纳内容。原三节点、三连接、参数 10/20/0.25
和精确来源恢复，新会话无授权试跑拒绝，GUI 授权后实际输出 `12.5`。
显示资产短 ID 仍为 `183d096cebf0`，Run 短 ID 为 `e980dd101cbc`，停止后保留原作者图。
见[最终 Web 复验](web-latest-proof.json)；仍不宣称完整 Web 作者 JSON 比较或 Chrome 进程重启。

![最终 Web 原图、参数及实际输出](web-latest.png)

## 自动化、构建和静态检查

全部 Cargo 构建/测试使用锁定工具链、`--locked --offline` 和任务专用缓存。

| 验证 | 结果和原始记录 |
| --- | --- |
| Editor 全量首轮 | 1120 通过、10 失败、26 个既有跳过；Q/`app-all-tests.log` |
| 原 10 项失败定向复验 | 全部通过；Q/`app-lifecycle-retest.json` 和各项日志 |
| 函数相关测试 | 完整 function 过滤 46 通过，Q/`function-lifecycle-tests-final.log`；查询/恢复修复后 function_ 过滤 43 通过，Q/`function-recovery-tests-final.log` |
| 恢复授权核对 | 4 通过；Q/`recovery-integration-tests-final.log` |
| 最新 UI 资源作者复验 | 1 通过；Q/`ui-resource-author-retest-final.log` |
| 共享函数包作者与只读查询回归 | Chrome headless WASM 最终 11 通过；Q/`web-package-recovery-query-tests-final.log` |
| 函数包只读查询、保存重开 | Native 8 通过；Q/`package-query-tests.log` |
| 恢复窗口 Applied 与核对重试 | 修复前同一输入失败；修复后 25 通过，Q/`recovery-retry-before-fix.log` 与 `recovery-retry-after-fix.log` |
| Web Task bridge | Node 11 通过；Q/`web-bridge-tests-final.log` |
| 最新 Web 构建与菜单 | 最终 Trunk 通过；Q/`web-recovery-fix-build.log`；菜单 1 项通过，Q/`menu-position-test.log` |
| 最新 Native 应用打包 | 最终通过；Q/`package-native-recovery-fix.log`；实际 GUI、正式恢复和正常冷重开均通过 |
| 文档、格式、依赖、fmt、diff | 当前门禁结果保留在 Q 的对应日志；正式阶段收尾时核对最终版本 |

全量失败中的四项为新增 Domain/浮层入口后的旧集合断言，五项为目录视图持有旧 Session
导致只读重开冲突，另一项为 UI 资源作者测试的共享 Session Busy。
修复后的定向结果单列，没有重新运行完整全量并宣称全量通过。新增真实回归覆盖
完成目录/proof 不保留关闭后的来源、同路径只读重开、旧 proof 拒绝及空项目投影不启动后台读。

## 后续阶段

M2A 的实际双端门禁已完成；本记录随本阶段代码和文档提交。
Bytes、复合类型和干净环境发行分别仍属 M3、M4、M5；本记录不提前宣称完成。
