# 当前界面与内嵌蓝图整体测试

日期：2026-10-02。基线：`interractive / 84df3c77`，开始时工作区干净。
依据：用户要求将UI布局与内嵌逻辑的主要测试入口统一，保护当前未保存内容。

## 当前实现与问题

图试跑将一个零参数入口变成startup，并清空handlers，因此执行一次后不响应后续控件事件。
完整ApplicationRun已能冻结指定UI、建立独立Owner和运行实例、持续派发Click/ValueChanged。
目前它独占Workbench，短暂打印在停止时清空，导致不能同时操作UI并看蓝图和持续输出。

## 本版交互

1. 布局页、内嵌逻辑页共用“测试当前界面”，不要求选择事件、不读写项目main。
2. 临时右侧测试视图显示真实运行UI；左侧保留作者布局/蓝图，页面切换不创建新Run。
3. 工具栏显示测试状态与“停止测试”，底部“输出”保留有界打印、错误和运行分隔。
4. 事件节点右键“触发此事件一次”保留原零参数单次语义，有参数入口明确反馈暂不支持。
5. 纯布局入口改名“布局预览”，明确不执行行为；事件/节点执行标记留后续阶段。

## 实施边界

沿已有resolve_asset → prepare_run → ApplicationRun/RuntimeUiHost管线，不新增VM或作者正文。
测试读取已确认未保存的作者快照；未确认Draft、待回执和模态编辑仍阻止启动。
作者后续修改只标记运行来源已变化；停止退休运行Owner、输入租约、捕获、任务和对象，不提交作品。
临时测试组只关闭自己的视图，不用旧布局快照覆盖测试期间的用户布局调整。
输出是App有界展示模型，不是作者历史；消息由一个消费入口接入，Print双通道不双列。
无窗口测试入口同样使用明确UI资产与原始ProjectRevision，不能暂改main再恢复。
本版不迁移作品schema/epoch；实现和验收只操作独立测试工程，不保存或重启用户当前工程。

## 验收矩阵

- main未设置、空UI、无事件选择、多入口均可启动完整UI；编译失败保留明确错误。
- Button连续点击输出多条文字；Slider连续不同值输出对应数值；TextInput连续输入可触发事件。
- 布局↔逻辑、运行/作者焦点切换保持RunId/Owner，旧输入和控件来源不能作用于新实例。
- 停止前后作者bytes、revision、dirty、cursor、history和main相同，输出记录仍可读取。
- 节点菜单单次触发仍只执行一次；参数事件暂不支持的反馈明确；普通节点不提供入口。
- 保留trackpad pan/pinch、属性/文字/IME编辑；启动失败、准备取消、停止和权限失效均清理运行。
- 编译、自动回归、真实原生交互、视觉和生成物分别记录；wasm编译不冒充浏览器验收。

## 验证记录

### 已执行的自动回归

- 环境预检：`python3 scripts/check_environment.py`，LFS 实体检查无失败，日志 `/tmp/cell-ui-behavior-environment.log`。
- `cargo test --locked -p cell_editor --lib ui_behavior_tests --no-run` 编译通过；同 SHA-256 的内置卷副本执行 `ui_behavior_tests --nocapture --test-threads=1`：**7 passed**，日志 `/tmp/ui-behavior-acceptance-corrected.log`。外置卷直接启动测试二进制存在启动迟滞，因此只搬运已构建二进制，工作目录仍为本 checkout。
- 7 项覆盖无 main 的空 UI、无选择多事件入口、重复 Button/Slider/TextInput 输入、Layout/Logic 保持 RunId/Owner、Stop 前后作者正文/revision/dirty/history/cursor/main 相同、单次入口、参数入口拒绝、编译失败、模态阻断及关闭后原 Run 恢复输入。
- `cargo test --locked -p blueprint_editor_frontend --lib --no-run` 后运行同 SHA-256 内置卷副本：**185 passed、1 ignored**，日志 `/tmp/ui-behavior-blueprint-all.log`，包括事件菜单与现有输入回归。

### 回归中发现并修复

- 输出 Toast 会遮挡狭窄测试视图中的 Slider。完整 UI 测试将打印保留在 Output，避免由输出自身挡住下一次操作；项目运行与单次事件保留现有浮层语义。
- 自动化原来把任意 Workbench 浮层都视为全局输入阻断。现在模态仍全局阻断，普通浮层只阻断实际覆盖的目标。
- 删除激活的临时测试组后，ViewGrid 可能留下已不存在的活动组。关闭测试视图后只在没有有效活动页时恢复存活作者页，不覆盖用户布局。
- 自动化 Focus 是 queued 操作，回归在真实 frame 消费焦点转移后重新 Observe，再输入；没有伪造焦点或跳过租约校验。

- 完整 UI 测试的 Stop 不再重新打开作者文档或恢复启动前焦点；作者侧正在编辑的 Draft 保留，只有被销毁的运行表面拥有焦点时才回到作者画布。
- App/Host 的运行失败立即进入输出记录；Runtime 诊断窗口使用累计总数消费，窗口满后相同文本的新错误仍能记录，已移出的未读诊断有明确计数提示。UI 事件路由错误接入该正式诊断窗口。

各阶段与最终结果如下；全应用 wasm 检查未完成，原生与自动回归结果不替代浏览器验收。


### 独立原生阶段记录

使用独立 Bundle ID `dev.cell.ui-behavior-qa`，工程位于 `/Users/wcr/Library/Caches/Cell/QA/ui-behavior-testing-2026-10-02.cell`。工程由正式 Project Commands 新建 Button/Slider/事件与连线并 SaveAll，main 为 null，开始版本 Project 19 / UI 14。未操作用户工程。

首轮实际指针点击 3 次、拖动滑块后输出计数由 1 增至 7；切换 Layout 后继续点击/拖动，再回 Logic，计数增至 9。正式 `run.observe` 前后确认相同 RunId 和 UI Owner、Running、无诊断且 source_stale=false。Stop 后计数 10（含开始/停止分隔），原有 111 个工程文件哈希全相同，仅新增正常会话 lease-heartbeat。证据：`/tmp/ui-behavior-native-running-before.json`、`/tmp/ui-behavior-native-running-after-switch.json`、`/tmp/ui-behavior-native-stop-hash-check.json`。

首轮视觉未通过：输出面板正文不可见。原因是 AnchorPanel 无 intrinsic size、父 Overlay 默认 Start，使面板为 0×0；修复父槽两轴 Stretch 后必须重开独立 QA 复核。用户原工程未保存、未覆盖、未重启。


修复 Output 挂载后，第二轮原生直接从 Layout 启动成功：连续 3 次 Button 点击出现 3 条“按钮验证通过”，Slider 拖动输出 `0.001075…`、`0.339784…`、`0.678494…`，切 Logic 后继续点击和反向拖动输出 `0.449999…`、`0.221505…`。中央蓝图、右侧运行 UI 与底部输出同时可见；两次正式观察仍为同 Run/Owner，停止后 11 条记录（包含开始/停止分隔）完整可读。事件节点右键单次触发新增 1 条文字打印；ValueChanged 单次入口明确提示参数事件暂不支持，错误保留到输出。证据：本轮原生 AX/截图及 `/tmp/ui-behavior-final-running-before.json`、`/tmp/ui-behavior-final-running-after.json`。

额外发现并修复：从运行组聚焦回作者 Logic 会产生 ViewGrid 导航回执，旧逻辑按资产种类 Ui 覆盖成 UI 侧栏。文档导航现在按当前作者表面选 Blueprint 层级；显式手动选择工具侧栏仍保持原语义。


第三轮原生复核确认：Layout 启动 → Logic 聚焦后左侧为 Blueprint Hierarchy，图目录/节点库正常；再次点击与拖动继续输出，停止保留记录。最终正式 `document.query` 为 ProjectRevision 19、DocumentRevision 14、dirty=false，`project.entrypoint` 为 main=null；原有 111 个文件哈希均未变化，仅正常 lease-heartbeat 更新。结果文件：`/tmp/ui-behavior-final-author-query.json`、`/tmp/ui-behavior-final-main-query.json`、`/tmp/ui-behavior-final-author-hashes.json`。独立 QA 窗口停在已停止状态，保留输出供查看。


### 编译与平台限制

- macOS dev 构建与独立 `.app` 打包通过，最终侧栏修复日志 `/tmp/ui-behavior-package-navigation.log`。独立产物为 `/Users/wcr/Library/Caches/Cell/ui-behavior-qa/Cell Editor.app`。
- `cargo check --locked -p cell_editor --lib --target wasm32-unknown-unknown` 未完成：约 5 分钟停在 `Checking blueprint_editor_frontend`，rustc 无 CPU 进展且无编译诊断。只停止本轮 cargo/rustc 后用 `-j 1` 重试，约 71 秒仍同处停滞，亦停止。未升级依赖或工具链，未修改用户工程/实例。原始日志 `/tmp/ui-behavior-wasm.log`、`/tmp/ui-behavior-wasm-retry.log`；进程/文件观察 `/tmp/ui-behavior-wasm-stall-processes.txt`、`/tmp/ui-behavior-wasm-stall-files.txt`。这是未完成的编译检查，不能报告 wasm 通过，更不代表浏览器交互通过。
- Runtime 完整测试 **66 passed**，包含诊断计数与窗口重复消息回归：`/tmp/ui-behavior-runtime-all.log`。


## 最终验证汇总

| 层级 | 本轮结果 | 证据 |
| --- | --- | --- |
| Native 编译/打包 | 通过；未升级 toolchain/lock | `ui-behavior-package-navigation.log` |
| Cell Editor 全包 | 631 passed、3 处旧结构断言失败、22 ignored；更新断言后同一生产实现定向重跑 3/3 passed | `ui-behavior-app-all.log`、`ui-behavior-final-assertion-tests.log` |
| UI 行为专项 | 9/9 passed；最终全包同时覆盖真实帧后的侧栏导航断言 | `ui-behavior-acceptance-final-nine.log`、`ui-behavior-app-all.log` |
| 输出专项 | 6/6 passed，含两种面板尺寸下正文布局/AX可见 | `ui-behavior-run-output-final.log` |
| Blueprint frontend | 185 passed、1 ignored | `ui-behavior-blueprint-all.log` |
| Runtime | 66/66 passed | `ui-behavior-runtime-all.log` |
| Runtime wasm | `cargo check --locked -p cell_runtime --lib --target wasm32-unknown-unknown` 通过 | `ui-behavior-runtime-wasm.log` |
| Cell Editor wasm | 两次停滞后取消，未完成，未获得编译结论 | `ui-behavior-wasm.log`、`ui-behavior-wasm-retry.log` |
| 原生交互/视觉 | 独立窗口连续点击、连续拖动、多值输出、双页同会话、停止不写回、持续输出、右键单次事件与参数提示通过 | 上述原生阶段记录与正式查询 |
| 文档/格式/边界 | check_docs、cargo fmt --all -- --check、workspace_dependencies --check、git diff --check 通过 | `ui-behavior-docs-final.log`、`ui-behavior-fmt-final.log`、`ui-behavior-dependencies-final.log` |

表中日志位于 `/tmp/`。完整测试由 `--locked --no-run` 构建，内部卷执行副本与 Cargo 产物逐字节 SHA-256 相同；工作目录保持本 checkout。原全包失败仅涉及新增输出页签和替换主要测试命令后的旧断言，修正后只重测受影响三项，没有把原失败日志覆盖为通过。

## 本版保留范围

事件触发/节点执行标记及参数事件的手工参数表单按需求留后续阶段。日志是本次 App 会话内的有界记录，Stop 后保留，不写入作品。独立 SceneHost 的私有诊断窗口尚未全部接入该输出面板；本轮 UI 路径的 VM、UI 事件路由、App/Host 和准备错误已接入。原生辅助功能尚不展开运行内部控件，原生验收使用真实指针，自动化语义输入使用正式运行观察租约。浏览器运行交互未执行。
