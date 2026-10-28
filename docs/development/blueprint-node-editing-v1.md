# 普通蓝图节点编辑第一版

起始基线：`1d45dd8680919e7a7fc7565bac08e89299335e0b`，2026-10-29。
本版按用户要求先实现节点编辑，测试通过后独立提交。
决策见 [ADR-0045](../adr/0045-blueprint-node-topology-edits.md)。

## 交付范围

默认 Reference 项目中的普通独立 Inline Blueprint，复用节点库的点击、键盘和拖放
创建意图，以及画布移动、删除意图。作品修改统一经过 Project Command。
添加、移动、删除的正反记录进入原项目历史与保存；新节点必须可继续编辑。
删除同时清理关联边及事件/展示引用，不开放独立的连线新增命令。

新增 `node_create`、`node_delete`、`nodes_delete` 结构增量，并登记已有单节点移动
`node_move`；多节点移动保留原路径。结构增量为目标图、事件与 Handler 的前后像，
受 4 MiB Delta、8 MiB 正反 Diff 及现有正文/图/项目预算共同约束，超限明确拒绝。
应用前核对完整目标与当前前像，重建前物化已有覆盖；重建后新节点进入正式驻留索引。
旧增量格式继续读取，Library 和内嵌作者路径明确拒绝本版独立图增量。

冷开回归首轮发现原创建 reducer 每次分配随机 NodeId，导致冷恢复重规划与原持久
Delta 的 wire-exact 校验不一致。现将正式语义创建身份稳定绑定到原请求、完整图目标
及预期 revision，保持原严格校验；Pin 沿用 NodeId 派生。回归核对同一请求反复准备的
Delta、候选字节及正反 Diff 完全相等，并检查冷开后的撤销重做仍恢复原身份。

## 验证状态

本次生成物统一位于 `/Volumes/App/codex/blueprint-node-v1-2026-10-29`，不进入源码提交。
测试由独立 GPT-6.1 Sol 轻度执行，Native ComputerUse 由 Terra 高执行。

### 已通过的自动验证

- `cargo test --locked -p blueprint_editor --lib topology::tests`：4/4 通过。遍历全部
  54 模板，与正式 reducer 比较准入；每个接受模板核对重复准备、候选正文、正反
  Diff、Undo/Redo 的一致性。另覆盖事件/关联边删除、图外覆盖保留及篡改/身份拒绝。
- `cargo test --locked -p cell_editor --lib reference_node_v1 -- --test-threads=1`：5/5
  通过；同一最终全 App 测试二进制中的增强断言也通过。覆盖创建/移动/删除、全方向
  历史、SaveAll、两次新 Session 冷开、冷开后继续编辑、原节点/Pin 身份、ready
  Handler 清理、只读和旧上下文拒绝，以及 Host 与无窗口接受结果对照。
- 独立检查 `cargo check --locked -p blueprint_editor` 通过。独立 Native 包经正式
  打包脚本构建并通过 strict codesign，主可执行 SHA256 为
  `5638d663eedbbe0e00079627fa6ba10693c5d27a3811cead2154efb9232725e5`。
- Project 正式冷历史顺序专项
  `reference_history_cold_receipt_order_tests`：1/1 通过，验证结果索引与接受历史顺序。
- `cargo fmt --all -- --check`、`python3 scripts/check_docs.py` 和 `git diff --check`
  通过；交付收尾时再核对最终文档。

### Native 实际验收

独立包为上述目录的 `apps/Cell Editor.app`，Bundle ID
`dev.cell.blueprint.nodev1.20261029`，测试项目为 `NodeV1QA.cell`。
已在 GUI 创建项目和蓝图，通过节点库添加分支、Print String，与原 BeginPlay 共
3 节点；移动 Print String，删除使节点数 3→2，Undo 恢复节点及移动位置，Redo
再次删除，再 Undo、保存至 Clean，Cmd+Q 正常退出。截图为 `01-added.png` 至
`06-saved.png`。
冷启动重开已通过：`07-cold-reopen.png` 显示三个节点、保存前的相对位置及 Clean；
随后再次重开，移动分支节点使资源变为 Dirty，再保存恢复 Clean，见
`08-continued-saved.png`。最后通过 Cmd+Q 正常退出，并确认该独立 bundle 进程不存在。
界面证据不显示持久 ID，身份字节一致性由上述自动化冷开/Undo/Redo 回归证明。

### 扩大回归与基线限制

`blueprint_editor --lib` 为 110 通过、1 失败。唯一失败是既有
`retained_function_preparation_failure_returns_original_run_without_accepting_author_state`，
实际 Internal、预期 RecoveryRequired。隔离原始提交 `1d45dd86`，只补独立编译
所需的三个 collections 导入后，同一 exact 测试复现同红；该路径在进入注入故障
前调用尚未接入 Reference 的旧 import staging，不涉及节点命令。本版不修改导入
生产能力或降低测试断言。原始日志为 `baseline-retained.log`。

前端 `blueprint_editor_frontend --lib` 为 295 通过、1 失败、2 忽略；唯一失败为
`ui_color_modal_channels_have_visible_bounds_and_accept_routed_pointer_focus` 在
`inspector_color_tests.rs:142` 的空值解包，颜色弹窗不在本版节点结构编辑范围。
隔离原始提交的同一 exact 测试也在相同位置复现空值解包失败，见
`baseline-frontend-color.log`，本版未改变颜色弹窗逻辑。

`cargo check --locked -p cell_editor -p blueprint_editor_frontend --target wasm32-unknown-unknown`
通过（`wasm-check.log`）。本版未执行 Web 浏览器交互验收，Native 界面证据不替代该项。

全 `cell_editor --lib` 扩大回归仍有大量失败，并非全量绿。代表性三项
`author_create_move_property_delete_and_shared_undo_redo`、
`bridge_entrypoint_query_and_prepared_write_use_registered_policy_and_original_revision`、
`a_real_author_cursor_change_rejects_the_candidate_without_replaying_its_command`，在隔离
原始提交也分别以 `Unsupported`／无持久 producer 复现；有效能力测试的
`current_readonly_host_grant_consistently_narrows_real_writable_session` 同样复现
`create_folder.implemented` 的旧预期失败，实际只读权限断言通过。基线复核仅加前述
编译修复，使用 Cargo 报告的精确测试可执行及 `--list` 核实原 1759 项测试，不含
新增节点测试。记录为 `baseline-app-*.log` 和 `baseline-app-list.log`。
全 App 广包运行在 10 分钟总时限到达后停止，没有完成全部 1764 项；日志中的嵌套
子进程回执不当作最终正式总计。新增五项、全局蓝图 Undo 和显式保存相关测试均已
执行通过。其它广包失败未逐项完成归因，不能将本版专用测试通过表述为整个工作区
全量测试通过。原始输出保存在 `cell-editor-all.log`。

### 随本版保留的编译修复

收录此前已验证的注释图标完整路径及方法节点图标借用生命周期修复，保证正式
Cell Editor 可构建。独立领域构建还暴露三个 Project 模块依赖上层隐式导入的问题，
已补本模块使用的 `BTreeMap/BTreeSet` 显式导入，不改变资源生命周期规则。

## 明确保留的边界

连线新增、主动断线、属性编辑及空白处右键搜索属于后续版本。
函数库、Shared、UI/Scene 内嵌行为与更多 owner/跨资产依赖不因本版扩开。
结构操作允许有界冷重建；不据此声称大图结构编辑性能或完整正常项目能力已通过。
含跨来源 LibraryType 的作者图仍受既有完整领域 reducer 的兼容性限制，本版不扩展
该类型路径；新的冷增量校验只查结构，完整类型语义仍由 owning 文档重放校验。
