# 普通蓝图连线编辑第二版

起始基线：`f1e730bd1bb99bf647cc6a48876ed6afe4747237`，2026-10-29。
本版接续[节点编辑第一版](blueprint-node-editing-v1.md)，决策见
[ADR-0046](../adr/0046-blueprint-wire-topology-edits.md)。

## 范围

普通独立 Inline Blueprint 的执行流／数据连接、主动断开和连接替换，进入原
Project Command、Undo/Redo、SaveAll 和冷恢复。数据输入替换原来源，Flow 输出
替换原去向，替换作为一次原子作者修改；撤销恢复原边、顺序与相关展示。
重复相同连接和断开空 Pin 在完整校验后不新增作者历史。

连线增量在 V1 的目标图前后像上冻结完整 source/target Pin Ref，按指定连接／断开
操作重新计算唯一合法后像。只允许连线数组和退役连接对应的路由引用变化，节点、
事件和其它展示保持当前结果。保持单次 4 MiB Delta、8 MiB 正反 Diff 及原图预算。
旧 V1 节点增量省略新可选字段，原序列化与冷重规划保持兼容。
重复连接保留原边顺序；空操作采用不可持久化的 `wire_noop` proof，接受前完整
重新准备并精确比较证明，不仅凭空 Diff 判断。作者计划不再用旧边数提前拒绝可能
不增加净边数的连接，最终候选预算仍由正式领域校验。

界面沿用引脚拖拽与 Option/Alt／Control 断开意图，实际手势以 Native 验收为准。
取消、不兼容落点或旧上下文不提交作者修改。节点属性配置、片段、函数库、Shared、
UI/Scene 内嵌行为及更多 owner／跨资产依赖不在本版范围。

## 验证状态

独立自动测试使用 GPT-6.1 Sol 轻度，Native ComputerUse 使用 Terra 高。生成物统一位于
`/Volumes/App/codex/blueprint-wire-v2-2026-10-29`，不进入源码提交。

### 已通过的正式 Host 验证

默认生产配置 `cargo test --locked -p cell_editor --lib reference_wire_v2 -- --test-threads=1`：
6/6 通过，日志 `host-wire-v2-default.log`。实际创建新 Reference 项目与独立蓝图，
验证执行流和数据连线、两类替换的单次 cursor／history、断开及精确图结果。
SaveAll 后新 Session 冷开，逐步 Undo/Redo 保存选择和连线，核对 Node/Pin 身份、
原边及位置；继续编辑保存后第二次冷开。无窗口替换与 Host 的作者图及正式 Adapter
完整语义 Diff 一致；另分别核对旧 RelationRemoved 和新 RelationAdded 的完整 Pin Ref。

覆盖不合法方向、类型、同节点、失效 Node/Pin、旧上下文、只读 Host 与无窗口拒绝。
异步拒绝以正式终态核对，无变化连接／断开保持 cursor、文档 revision、历史、dirty
和作者图不变，pending 正常退休；旧 revision 的无变化请求仍被拒绝。

### 其余验收状态

默认第一版节点回归 5/5 通过（`node-v1-regression.log`）。领域完整库
`cargo test --locked -p blueprint_editor --lib -- --skip retained_function_preparation_failure_returns_original_run_without_accepting_author_state`
为 116 通过、0 失败、1 个显式跳过（`blueprint-lib.log`）。其中连线五项与作者规划
一项涵盖实际连接替换、广播／合并断开、路由正反恢复、完整 Diff 对照、重复准备、
no-op、篡改、规划职责及实际超过 Delta 预算时的原子拒绝。

跳过的函数包 retained 测试是第一版已在原基线 exact 确认的导入接入旧失败，
本版没有改变该测试或生产导入能力。

前端完整库 `cargo test --locked -p blueprint_editor_frontend --lib -- --skip ui_color_modal_channels_have_visible_bounds_and_accept_routed_pointer_focus`
最终为 296 通过、0 失败、2 忽略、1 个显式跳过（`frontend-lib.log`）。连线拖拽、替换、
断开、取消、失焦、捕获和反馈等现有回归均完成。被跳过的颜色弹窗测试同样是
第一版 exact 确认的旧失败，未降低其断言。Native 实际结果见下节。
Web 浏览器交互尚未执行。

`cargo check --locked -p cell_editor -p blueprint_editor_frontend --target wasm32-unknown-unknown`
已通过（`wasm-check.log`）。环境预检的 locked metadata 和 LFS 实体检查通过。
下述 Native 输入修复后，受影响调用方亦已复验通过。

### Native 验收包

官方脚本构建独立 `apps/Cell Editor.app`，Bundle ID
`dev.cell.blueprint.wirev2.20261029`，代码签名严格检查通过。首候选主可执行 SHA-256 为
`ce076460eea824ed8166991a40783f93c3530bbc954bcd08db9ea89c4c5f4fe4`，源为本版冻结
候选加基线 `f1e730bd`，生成物不入库。首包实际 GUI 创建 `WireV2QA.cell` 和普通
蓝图，5 节点上完成执行流／数据连接、数据来源替换及 Undo/Redo、执行流输出替换及
Undo，始终为正确的 2 线。空白释放和不兼容落点不新增线；保存正常退出后冷开为
Clean、5 节点/2 线，继续替换数据来源并保存。另打开 V1 真实验收项目的隔离副本，
旧拓扑历史冷载成功，3 节点及保存位置可见。截图 `flow-replace.png`、`flow-undo.png`、
`cold-open.png`、`cold-continued-replace.png`、`compat-v1.png` 保留首包身份，不能作为
下述输入修复包的断开通过证据。

### Native 发现与输入修复

首包 Option/Control 点击没有断开，不能标为通过。生产只接受配置动作，原测试
却有直接读取 pointer modifier 的回退；仅收到 `ModifiersChanged` 而没有物理
Alt/Control 键事件时，动作不激活。同帧内按住、点击、松开又会使帧末 active=false。

Input 新增聚合 modifier 原语和配置绑定，不合成左右键；默认断开迁移到纯 Alt／
Control modifier 配置。Host 传配置 mask 给窄适配器，按指针事件自身快照匹配。
受管配置无有效 mask 时拒绝，不回退帧末 active；失焦清零，测试与生产同路径。
旧自定义 Keyboard-only 断开绑定需按 [Input 配置说明](../../input/README.md)迁移。
输入完整库、真实时序/配置拒绝测试、调用方、wasm 与最终新包 Native 已完成验证。

输入修复包已用官方脚本更新同一 managed bundle 并通过签名检查，主可执行 SHA-256
为 `e622c6de836dc543f3d5030493f230306270de2938df80dd4e078ffcbb73585a`；首候选已
正常退出。新包实际普通点击保持 2 线，Option 点击同一引脚使 2→1，Undo 1→2、
Redo 2→1；`final-option-disconnect.png` 为修复后证据。保存 1 线状态、正常退出后
冷开仍为 Clean、5 节点/1 线（`final-cold-disconnected.png`）；Control 点击条件输入
使 1→0，Undo 恢复 1 线（`final-control-disconnect.png`）。空 Pin 的 Option 点击
保持数量且 Redo 仍可用。冷开后重连，并再次完成数据来源和执行流去向的替换，
保持 2 线（`final-data-replace.png`、`final-flow-replace.png`）。最终包再次打开 V1
项目隔离副本，3 节点/0 线、Clean 与布局正常（`final-compat-v1.png`）。
验收结束 Cmd+Q 正常退出，按该 bundle 路径检查进程不存在。
界面证据证明可见图与保存状态，Node/Pin 身份字节一致性由自动化冷开与历史回归证明。

修复后独立 `input --lib` 完整库 62/62 通过（`input-lib-final.log`），含聚合快照、
同帧边沿、失焦清零、原子 OR 切换、真实物理侧键／Chord 不被聚合事件伪造、配置
拒绝与序列化回归。Command 三项真实 Window 事件测试 3/3 通过
（`command-disconnect-final.log`）：完整 Down/Up 的 press→click→release 生效，
release→click、click→press 不误触发，且 inactive/duplicate/higher-consumer 配置
使 mask 不可用时即使 active=true 也不能旁路受管拒绝。前端窄适配器两项也已通过。

修复后默认 Host 连线 6 项、V1 节点 5 项再次通过；前端最终 296 项通过（2 个既有
ignored、显式跳过旧颜色失败 1），最终 wasm check 通过。新增真实夹具显式配
modifier mask，不再依赖测试独有回退。最终格式、文档、依赖边界和差异检查均通过。

第一版已经 exact 基线确认的广包旧失败保留其边界，不重复执行十分钟全 App 扫描，
也不将本版范围通过表述为全工作区全量测试通过。所有显式跳过的既知失败已在上文列出。

## 后续格式登记审计（2026-10-29）

P4–P6准备阶段的current-format门发现V1/V2既有TopologyDelta未同步登记。已按源码
独立审阅，仅补non_envelope_version_types中的内部TopologyDelta说明、transition的精确
from_value调用数3→4，以及validate_persisted的1次边界登记。没有修改Rust、codec、
预算、检查器或匹配规则，也没有新增格式family。

该载荷在Project历史/恢复中受4MiB、schema1、AssetId、完整GraphRef、图结构与操作
前后像检查；完整类型/当前前像由apply_topology及owning Program codec重验。
冷结构检查不单独证明完整类型兼容或上游JSON分配安全。原三项格式首红、源码hash、
精确登记前后与本轮静态回执保存在
`/Volumes/App/codex/cell-p4-p6-prep-20261029/contracts/r4d-format-audit/`及
同根`qa/format-audit-r1/`，本片不重新宣称V2全部产品验收。
