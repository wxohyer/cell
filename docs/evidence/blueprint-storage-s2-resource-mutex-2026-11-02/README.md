# S2 真实资源锁忙时保留 Inspector 草稿

2026-11-02，Main 基线 `3daa28c26`。本片修复已接受 Reference 结果、尚未取得新展示根
的间隙中，真实 Desktop resource mutex Busy 导致 Inspector 和 Draft 被清退的问题。
Main 自动测试、默认生产包及实际 SDK GUI／保存／新 PID 已通过限定验收。
G4 descriptor8、领域规则、存储格式及保存算法保持原实现。

## 展示与写入边界

展示按 Qualified、BusySuspended、Invalid 三态处理。BusySuspended 没有 context
载荷，仅当原 Session、binding／view、owner／graph、Accepted cursor 与显示 source
仍一致时保留已显示 Widget 和本地 Draft；不构建新 snapshot、不推进 Draft lease，
确认被拒绝且不排队。它不将 Busy 解释为权限校验成功。

实际校验恢复后继续原 ACK／successor 路径。Denied、Conflict、ReadOnly 或身份变化
正常清退，包括模态 Draft；已发送的 Command 仍由原 Session 消费，不因 UI 退休丢失。

默认关闭的 `resource-mutex-test-support` 仅在 Native 测试中持有真实 Desktop 私有
resource guard，提供 entered／release 握手；五秒或 owner Drop 释放，不暴露 Resource
写引用。正式生产包没有启用该 feature。

## 真实红与同候选绿

红变体只把 BusySuspended 恢复为原 Invalid 行为。实际原 Accepted N 从 cursor3→4，
真正 resource guard 已进入，root 读取为 Busy；Inspector 移除两行并卸载 Title
TextInput，原断言失败。它不是模拟 Busy，也不是编译失败。

绿色实现经真实 root／旧 lease／cursor Busy 与恢复、确认一次、取消零提交及失效
分类四项验证。原 Cancel 测试起初只给 Widget 原始 Escape，没有经过正式 Host 取消
适配，因此失败；测试驱动改走 UiInputCollector→UiInputFrame.cancel_requested／
overlay 门→同一 cancel_focused_draft，所有恢复 N／零 Command／history／时限断言
保持，见[驱动原因](cancel-driver-cause.json)。生产代码未为此改变。

Main 17 路径逐字匹配 R2，四项真实测试重新执行全部通过：Confirm cursor5／accepts2，
Cancel cursor4／accepts1；控件保持、guard 正常释放且未超时。失效分类探针中的端口
信号不冒称实际策略撤权；真正 Mutex Busy 来自正式 Desktop guard。共享 Frontend
wasm、环境与文档检查通过。原红、驱动失败和 R2 分别保留候选身份，见
[验证收据](verification-receipts.json)。

## 同源应用

官方默认生产包、helper／App 严格签名通过，构建 feature 是 default／MemoryFirst／
pathtrace，不含测试持锁 feature。构建身份见[应用收据](build-artifacts.json)，源身份见
[17 路径清单](source-manifest.json)。

GUI 在已关闭的 G4 descriptor8 项目副本继续操作：SDK 输入2→草稿3→Esc恢复2，
基线／草稿／取消的完整 snapshot 相同、cursor18；再次确认3恰推进到19。普通
Format Text 草稿取消恢复原文，attachment 和 cursor19 不变。期间自动保存推进了
版本元数据，故不把该次两个完整 snapshot 说成相同。

实际 Run screen／console 均 `Value: 3`、diagnostics／faulted／dropped为零；
Saved19／rev20 后 PID52121 退出0，新 PID54574 完整 snapshot175658 B、SHA256
`1f0ae7ebc611c05b6a216ddf60c55a6bb927120639f6c072d78c895ab84e5a91`
与保存前相同，复跑仍为3。冷开继续标题编辑、Saved20／rev21，第二进程退出0。
Root 亲读原 JSON 核对，见[完整比较证明](gui-comparison-proof.json)和
[实际窗口记录](gui-result.md)。原 G4 项目631文件账本验后未变。

GUI 生产包没有持锁测试 seam，未人为制造真实 Mutex；该框架门由 Main 四项真实
Desktop 测试另证。系统 IME composing、Writing/P07 和 Web GUI 未由本片替代。

本机完整证据位于
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-resourcebusy-20261102/`。
整个 S2 慢盘联合门、600/700 长历史及 S5 仍按主交付清单推进。
