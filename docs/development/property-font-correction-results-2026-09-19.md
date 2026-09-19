# Label 字号切片：纠正实现与匹配测量

## 结论

本轮先纠正关系校验、实验 Journal 和统计方法，再贯通 Label 字号的正式 Command、
局部领域修改与保留式预览。1000 个 Label 的字号事务 P50 两轮分别由 355.957/358.962 ms
降至 82.240/81.867 ms，约快 4.3–4.4 倍。**完整操作尚未达到亚毫秒，三编辑器整体优化未完成。**

单控件的正式事务在两轮均变慢，主要差异位于 Apply 阶段；不能宣布所有规模都提速。
Blueprint、Scene 和 Slot 没有本轮专门优化，不把其小幅变化作为收益。

实现范围及安全边界见[纠正记录](property-refactor-correction.md)。

## 代码与比较条件

- 安全纠正：`038bfcc2`。恢复完整关系校验；关闭不安全的 Journal Session 入口；修正历史预算及隔离回放。
- 测量纠正：`01c7ff67`、`0f54d32f`。恢复原始证据、严格样本校验及幂等生成。
- Label 切片：`879676e3`。有效派生缓存、局部正反 Diff、真实版本回执、两条预览消费路径、主题与 Undo 回归。
- 执行证据：`5de63bf4`。记录二进制摘要、退出码、stdout/stderr 摘要及功能检查。

新比较是 **038bfcc2 → 879676e3**，两边均已恢复完整校验、关闭实验 Journal。
它用于隔离本轮 Label 改动的收益，不是直接把旧 Luna 测量与新结果拼接。
旧测量仅保存在[历史证据](evidence/property-correction/README.md)中，并明确其不对称限制。

同一台 Apple M4、16 GiB、macOS 26.6.2，Rust/Cargo 1.90.0，原 workspace Release 配置及锁文件。
两个独立 detached worktree 使用同一组生成器、同一组最终 fixture。生成一次后校验输出摘要。
共享 Cargo 依赖构建目录；各包同名 example 编译完成后立即复制为独立命名二进制，再串行测量。
测量期间没有并行构建、测试或本轮 GUI。第一轮 before→after，第二轮 after→before。

每个操作组预热 2 次，正常样本 12 次，另 2 个 detailed 样本严格排除。Adapter PURE
另有 10 个样本且**每次新建 Adapter**，因此它衡量冷缓存，不能冒充正式 Session 的热修改。
分位数使用 nearest-rank；事务先逐样本相加 prepare+apply，再取分位数。两轮分别报告，
不合并成正式 P99；12 个样本的 P95/P99 接近最大值，只作为诊断。

## Label 字号：正式事务

单位 ms；第一轮与第二轮均为真实 DesktopProjectSession，保留权限、CAS、完整关系校验、
历史、文件和父目录同步、Undo/Redo 与保存重开。

|Label 数|首轮基线 P50|首轮候选 P50|复测基线 P50|复测候选 P50|
|---|---:|---:|---:|---:|
|1|75.222|87.510|82.837|90.336|
|100|100.284|79.014|108.161|79.421|
|1000|355.957|82.240|358.962|81.867|

1000 Label 的事务 P95：首轮 368.752→87.553 ms；复测 404.131→85.183 ms。

|1000 Label 指标（P50 ms）|首轮基线|首轮候选|复测基线|复测候选|
|---|---:|---:|---:|---:|
|Prepare|278.243|3.248|279.253|3.197|
|Apply|75.741|78.778|78.835|78.654|
|事务 prepare+apply|355.957|82.240|358.962|81.867|
|含作者回读、解码、完整展示构建的总计|429.204|128.972|432.265|128.383|

各阶段的独立 P50 不能相加当成总 P50。回读总计是原夹具主动进行的完整解码/展示构建，
**没有测量 cell_editor 局部回执安装、窗口排队、GPU 或上屏时间**。

首轮冷 Adapter P50 为 250.460→28.489 ms。首轮详细样本中，Adapter 热调用为
248.219→0.895 ms，两份全量语义快照变为零；这些详细值仅用于定位，不能作亚毫秒验收。
新 `Root::encode` 仍访问所有节点并生成完整 JSON，旧 `encode_layout` 探针没有覆盖它，
不能从旧探针计数零推导“没有全量编码”。详细样本仍执行 9 次原子文件写及其同步。

单控件 Prepare 首轮 2.180→1.407 ms、复测 2.578→1.239 ms，CPU 准备有下降；但 Apply
分别为 73.255→85.804 ms、80.292→88.948 ms。两轮不足以把这一上升完全归为噪声，
也没有证据认定缓存是原因。本轮明确保留小文档事务变慢的结果，后续应单独定位存储同步尾延迟。

## 未优化路径的对照

首轮 1000 对象，事务 P50 ms：

|操作|基线|候选|
|---|---:|---:|
|Blueprint 改值|114.445|117.010|
|UI Slot 宽度|371.319|381.225|
|Scene 直接 TRS|141.906|143.966|
|Scene Helper TRS|149.767|150.738|

这些路径没有得到可确认的改善；完整数值、独立复测和全部规模见各 summary。

## 验证与证据

- 正确性：关系集成 15 项、资源事务 13 项、历史预算 7 项、Journal 相关 5 项通过。
- UI：领域差分与缓存、保存/重开/Undo/Redo、回执身份和基线拒绝测试通过；声明式 builder 63 项通过。
- 实际 Workbench 自动回归：字号后预览身份与选择保持；Undo 后改文字正确显示，旧回执不再误投。
  EUI 测试确认真实焦点 generation、输入文字及清除字号后不同主题的字号/颜色保持正确。
- 预览几何：9 项通过；既有单独 Release 性能用例按原标记 ignored，未当作通过。
- 编译：workspace/all-targets、cell_editor wasm、原生桌面构建通过；仍有既有 dead_code 警告。
- 运行/视觉：本轮构建的原生空项目窗口正常显示工作区并退出。未进行大型 UI 的手工视觉验收，
  也没有浏览器实际交互或 GPU 延迟验收；窗口启动不替代上述状态流测试。
- 四次串行运行均三个进程 exit=0；每次 17 组、204 个正常事务样本、34 个详细样本、170 个 PURE 样本，
  每次 10 组 Undo/Redo/保存重开检查通过。stderr 均为空。

原始数据与完整运行身份：

- [首轮基线](evidence/property-correction/matched-before/summary.json) / [执行记录](evidence/property-correction/matched-before/execution.json)
- [首轮候选](evidence/property-correction/matched-after/summary.json) / [执行记录](evidence/property-correction/matched-after/execution.json)
- [复测候选](evidence/property-correction/matched-after-repeat/summary.json) / [执行记录](evidence/property-correction/matched-after-repeat/execution.json)
- [复测基线](evidence/property-correction/matched-before-repeat/summary.json) / [执行记录](evidence/property-correction/matched-before-repeat/execution.json)
- [机器与顺序](evidence/property-correction/matched-environment.json)

每个目录保存原始 stdout/stderr；首轮目录另含 build.log、host-preflight.json 和
worktree-post-build-check.json。host-preflight 是主工作区环境检查，不能充当被测源码身份；
源码身份以 generation manifest 为准，两个隔离工作树的 LFS/环境在构建后另行核对通过。
生成时编排器 SHA 不同是因后来新增 run 能力；实际四个生成器、三个最终夹具一致，执行器 SHA 一致。
当前构建与产物对应由顺序命令、build.log 和命名二进制摘要留证，并非自动构建签名链；
生成后的非探针源码完整指纹检查、自动 build manifest 是后续正式性能门禁的补强项。

## 剩余工作

继续压缩 Project 状态、作者回读、完整编码和存储发布成本，再扩展 Slot、Scene 与 Blueprint。
亚毫秒目标需要独立测正式内存编辑、局部界面安装以及耐久提交，保留其边界；不能靠跳过关系校验、
权限、fsync 或先显示成功来达标。实验 Journal/WAL 仍待完整协议，不随本轮启用。
