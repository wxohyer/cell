# G4 通用局部删除与完整恢复

2026-11-02，Main 基线 `1921f52b`。本限定阶段完成局部删除代码与唯一当前格式接入，
Main 自动测试、真实 Chrome、外部 SDK GUI 删除／历史／运行／保存及新 PID 冷开已验。
本页保留已验证范围，不代表 600/700 长历史、Reference5、GC 或 S5 通过。

## 实现与格式

普通 Inline Program 的单删和批删共用 LocalNodeDelete1，按稳定 NodeId 顺序及存活
锚记录删除 runs；复用原 wire 删除／恢复内核，并处理 routes、comments、groups、
groupPins、events 和 handlers。空 groupPin 行也属于完整闭包，不能因内容为空漏报。
Parameter 的真实来源仍按所属领域规则验证，不自动删除未选择的其它节点。

撤销恢复原身份、顺序、Pin、连线与附属关系；正文、作用域及完整正反 Diff 验证保持。
费用从实际节点、Pin、边、行及所属索引更新计算，存储不按节点名或外部库名分支。

standalone descriptor **7→8**，新增唯一 LocalNodeDelete1。旧 standalone topology
delete 明确拒绝；Program1、working2、Reference4 不变，不保留旧项目兼容或迁移。
现有 embedded/Library 的有效业务路径不因本片扩大能力。

## 预算修正与独立验证

初始费用将 JSON 元素／geometry 数量误作反向定位更新数量，又对同一候选重复计费。
修正分开计入输入 DTO／codec、实际 source replan 和候选 I/R/D，使用真实树高，
保留原 64 MiB stage／resident 与 256 Mi work 上限。原因及边界见
[费用形状审查](budget-shape-review.md)。

R6 的 100／600／700 各六组 seeded 样本通过，保留该候选标签。它们是局部操作费用、
分配与完整恢复的对照，不是正式逐节点构造、长历史冷开或稳定 p95/p99。

最后一项审查发现：合法 delta 漏掉大 comment 时，拒绝前可能先克隆未付费来源。
R7 在 owning replan／source serializer 前借用实际根，验证来源完整覆盖；缺项提前
拒绝，只新增实际检查 work，不重复增加候选 COW。正反向、空行与 children 的复核见
[来源覆盖审查](source-coverage-review.md)。

独立 R7 实际通过新增 1 MiB 漏付来源负例、local8 和 100 节点六组矩阵。local8 已包含
同一负例；规模门是一个测试内六行，不重复累计测试数。每条命令前后冻结源码与
Cargo.lock 相同；原命令和退出码见[验证收据](verification-receipts.json)。

Main R7 随后对新增 guard 的大图树高与 work 轴补验：
[600 节点](main-scale-600.json)和[700 节点](main-scale-700.json)各一个测试／六组，
全部 completed、failures 为空。两档 prepare／forward／reverse 最大 work upper 为
37949003／101113773／92979582，stage upper 为 7441653／19375151／16966898 B；
upper 计算分配为零。该结果是新 guard 下的 Main 局部 seeded 证明，不是正式逐
Command 构图、1000 编辑或冷恢复，未替换 R6 原收据。

## Main 与实际应用验收

Main 的 22 条 Rust 路径与独立 R7 逐字相同，S2 输入及正式 portable SDK fixture 保持
其原来源。完整格式检查与 self-test 通过，包含新增 LocalNodeDelete 严格拒绝项。
Main 实际 local8、PinShape9、property10、正式 SDK 删除／保存／Provider 重开1项通过；
共享 wasm 和真实 Chrome SDK1项通过。Provider 重开是同进程／同浏览器上下文，
不当作新进程。环境及 LFS 检查通过；证据文档一次缺失相对链接已补齐原矩阵，完整
check_docs 重验通过，原失败保留。官方 app/helper 开发包构建及两者严格签名校验通过，
fmt --all --check 通过。构建相关 4679 项前后相同，见[源身份](source-manifest.json)与
[应用身份](build-artifacts.json)。

新包 GUI 在 fresh descriptor8 项目实际导入原 portable SDK 文件，从节点库创建调用并
建立运行链。删除 SDK 节点后 4节点／4线变为3节点／1线，三条 incident 线、该节点
四个 Pin 与 presentation 删除；Undo／Redo／Undo 的完整 attachment 分别与恢复态／
删除态相同。此样本的 comments／groups／groupPins／routes 为空，非空闭包由自动门
单独证明，不以此 GUI 外推。

实际运行 screen／console 均为 `Value: 2`，diagnostics／faulted／dropped 为零；
Saved15／rev16、fully_published 后 PID41645 正常退出0。新 PID42362 冷开完整语义
snapshot175494 B、SHA256
`5b8b36b860d13a2936a855cb1f589e22a4cfb1631582566bc97fd943a26a2fc0`
相同，实际复跑仍为2。冷开后 Delete／Undo 仍完整恢复，标题续编后 Saved18／rev19，
第二进程退出0。Root 重新读取原 JSON 比较，见[快照证明](gui-comparison-proof.json)及
[GUI 记录](gui-result.md)。旧版离线 CLI 因 codec 不匹配失败保留；不加兼容，亦不把
旧工具失败当成同源新包冷开失败。在线只读观察协议不等于同源 CLI 作者验收。

额外调用旧 `property_pin_birth_lifecycle` 小图门在创建前置失败，未进入 child，也没有
冷恢复结果。只读核对发现其 Seed 使用未准备的独立 Adapter，而正式创建模板已使用
Core 传入的 Adapter；统一 panic 未打印具体 LifecycleOutcome。该失败与诊断见
[fixture 前置说明](optional-property-birth-preflight.md)，不为本片修改生产创建规则。

旧 Reference4 seeded9 项目在新 PID 的 resident 预算失败保持原失败记录；它不是
本片已关闭的恢复容量。正式 600/700 长历史由后续生产记录页与恢复联合门继续验证。
完整本机产物位于
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g4-20261102/`。
