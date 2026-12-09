# P3.1a 共享内存历史根

本文描述 P3.1a 的内存合同与显式遗留边界，验收状态见
[P2／P3 实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
它不启用 P3.0a 的对象 writer、持久 EntryId、引用 WAL、新 capability 或迁移。

## 根、条目与借用视图

`db::OperationHistory<O>` 持有一个不可变 `Arc<HistoryState<O>>`，根内包含 Undo／Redo
序列与 limits。克隆或恢复 seed 捕获只增加根引用，不遍历历史，也不要求 `O: Clone`。
即使空历史执行 clear，也会得到不同的根身份，可拒绝旧 prepared plan 的空栈 ABA。
这个身份仅用于进程内来源校验，不是新的 Project Revision 或持久对象身份。

db 私有 AVL 序列共享不可变条目，缓存高度、数量与 u128 charge。单端更新复制
O(log H) 结构路径；退出 k 个旧条目的 trim 为 O(k log H)，不克隆未修改 operation。
最后一个根释放时仍可能析构退休节点及正文，不提供硬实时或 RSS 上限保证。

`entries_for_backup` 返回 O(1) 的 `HistoryEntries` 借用视图，保持原存储顺序。
`get/Index` 为 O(log H)，显式双端 `iter` 遍历全部条目，`to_vec` 是有意的兼容物化边界。
没有另存当前 slice、隐式 `Deref` 或通过序列化隐藏全文枚举的接口。

## 操作与计费合同

同一冻结 operation 跨 apply／revert 的预算估计必须稳定；成功 merge 形成新 operation，
允许新的稳定 charge。这是现行近似预算，不是 heap、驻留内存或完整对象闭包计费。
任意动态 post-apply estimate 的旧行为不在新合同支持范围内，也不会在 target 已改动后
新增预算失败或要求泛型 target 进行全文 Clone／回滚。

`Clone` 必须隔离影响 apply／revert／merge／charge 的 operation 语义可变状态；允许
共享不可变 Arc、COW 及不影响语义的诊断计数器。仅实现语法 Clone 不能证明安全。
当前 ProjectResourceOperation 的 `transition(&self)` 与 ProjectChangeSet 的 COW 满足
该前提；外部实现者仍须维护此合同。

失败 replay 和 `try_merge(false)` 丢弃 scratch，旧 entry／root 保持不变。这是对旧
generic 直接接口的明确强化。成功 direct Undo／Redo 保存成功后的 scratch；prepared
Undo／Redo 保持正式 Project 原语义，由 scratch 验证 target，commit 移动原不可变条目。
operation 返回错误时，target 仍须由原 ReversibleOperation 合同保持不变。

## 接受前来源与不可失败安装

Prepared execution 同时持有 source、已构建并裁剪的 next root 及接受 entry。
`matches_prepared` 在接受前 O(1) 校验确切来源；公共 split API 的使用前提是校验后
保持独占直到 commit。commit 只安装 next root，不再引入后置预算、来源或算术失败。
它不是一项允许调用者在发布后才发现 stale 的新协议。

Project durable path 在发布前核历史来源，候选安装在作品接受前复核；hot typed 路径的
prepare 到 commit 之间无 await／历史修改且持独占 Session。review 保留原
EditCursor／state_epoch／分配与权限 CAS。restore／save-tail 在局部同步 scratch 中
核来源后安装，不得用旧计划覆盖已接受 late tail。

u128 内部账覆盖当前 32／64 位平台受有效根约束的 usize 单项及数量。预算比较在宽域
完成，极端 usize 估计在 prepare 的 trim 或显式导入拒绝中解决，不在接受后窄化失败。

## 恢复、保存与仍有的全量工作

首 epoch、review 和 save-tail 的 pending seed 改为拥有历史根。`HistorySeedCapture`
的 work.items 记录捕获的一个根句柄，而非克隆的条目数量。

旧 `RecoveryHistorySeed` 的 Undo／Redo Vec、顺序与 `CELLRCB1` wire 保持原样；
`to_frame_bounded` 仍显式生成旧记录。retained author、完整 reconcile／restore 比较与
retention report 仍遍历历史，Preserve 的 publication-metadata rebase 仍为 O(H)。
因此本项消除根克隆与接受时 seed 枚举，不宣称已解决磁盘 seed 放大或整个 P3。

新增 Native 私有回归与公开 Native／Chrome 契约分别覆盖共享成本、根保留、顺序、极端
计费、成功／拒绝 merge、失败 scratch、direct／prepared 差别、旧根来源及 seed 冻结。
公开 integration 不代替私有树路径测试、实际 App 或故障重开验收。

## 已接受结果的后续交付

融合 App 回归还确认了基线中已有的结果交付缺口：紧凑回执可以已经接受，而完整变更仍
位于 Reference 分页槽。该槽未进入后台 read-work 判定时，普通 UI 没有 Blueprint key
也可能被误判为空闲，导致 Core 游标前进而视图仍停在旧游标。

实现将 Blueprint／history 和 UI 的真实待交付槽接入现有调度谓词，复用原分页与 Busy
退避；dirty 或 error 本身不是 pending。UI 的同 Session 旧视图结果继续交付必要项目
metadata，原消费者再跳过旧视图投影；不同 Session 的结果不能应用到新项目。分页失败
只沿现有派生资格失效／重读入口处理，不假定已取得当前资格。

Scene Save 继续绑定已获资格的冻结 cursor，没有在失败时填 live cursor 或重发写入。
原 scoped-save 用例的历史、Saved、dirty 与冷开断言保留；修复后两项原始失败 case
已完整执行到结尾。两项真实 Reference 生命周期专项也已在 Native 执行通过：同 Session
快切视图下的 Busy／分页／完成，以及不同 Session 的零读取退休。完整 App Wasm 的
该测试入口未执行，不以调用方编译替代这两例的浏览器执行；真实 App 的最终结果仍在
阶段记录单列。
