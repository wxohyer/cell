# 通用领域正文／精确依赖事务：核心验收

2026-11-01，基线 `87a56099` 加本片。[设计和持久映射](../../architecture/domain-resource-transactions-design.md)。
Reference v4 字段与 effect union 不变，不增加旧格式兼容。

本片完成 Project 通用骨干：既有 owner 的正文与精确依赖同一次接受，重算 pin 闭包，
共用历史、Saved 与恢复。Adapter 显式选择该结构通道，普通 typed 编辑保持 Domain
effect；未在本片接入具体 Blueprint 创建计划或新 GUI 功能。

| 实际门 | 结果 |
| --- | --- |
| Native 安全三项 | 全通过：owner edit 无额外 owner view、来源与编辑撤权、错误身份／revision／kind 无半态、普通 typed 隔离 |
| valid-hash cold 篡改 | body、ImageId、revision、Catalog dependencies、pin closure 五项逐项拒绝，篡改副本只读打开零写 |
| 同一新通道 N/M／Unknown | Save N 后继续作者 M，精确 Saved 与作者不同根都正确；两种真实 HEAD 故障沿原 prepared 任务恢复且不覆盖 M |
| 正式 Native 多角色来源 | A 无引用→B@r1，B 保存 r2 后 A 保持 r1；改绑／移除／UndoRedo、物理 auxiliary 损坏拒绝与恢复均通过 |
| 新 OS 进程 | 父 11803 检查完整发布且无未决状态后释放 Core writer；子 11804 以 Writable 方式实际接租、冷开完整正文／依赖／历史通过 |
| 真实 Chrome／IndexedDB | 同一多角色中立主流程通过，1项实际执行 |
| 原权限兼容 | owner-edit、source-view denial、physical-only save 权限重校验各1项通过 |
| 现有 SDK 回归 | 父12016／子12018，原导入、普通 typed 编辑、保存新进程闭环通过 |
| 共享编译与静态 | Project／Blueprint 直接调用方 wasm、受改Rust fmt、依赖及格式普通检查通过（140族／119header） |

中立 Adapter、Native/Web fixture 和安全测试使用当前正式 guarded Provider。关闭证据
是 **Core 的受保护释放合同和新进程可写接管**；没有调用或声称 Host `CloseProject`
命令成功。Undo 已恢复 Saved 根时，单独断言 clean save 为 Validated，完整 Saved／
author 内容和状态不变；普通 dirty save 仍严格要求 Applied。

原活动 writer 的 lease heartbeat 会正常变化，测试只在原项目 baseline 比较中排除
这一具体路径；五个篡改副本仍比较完整目录树。Archive 同 revision 碰撞分支已有窄
源审并修正 active-owner after 复用边界，本轮没有再构造完整生命周期碰撞场景。

[结构化收据](receipt.json)保存实际测试结果、执行标记、关键源码摘要和范围限制。
完整源码窗口、原始输出和环境中断日志位于
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-domain-transaction-20261101/qa`。
掉盘／收据未能写出的窗口保留中断事实，不算通过；完成的测试窗口独立核验源码摘要。

本片没有为具体库／节点设特例，没有新 Session、历史、队列、作者权威或存储旁路。
具体业务 Adapter 后续通过这四个 hook 接入。持久页、600／700长历史 cold、GC 和
完整 S2/P3/P4 联合门仍按原计划推进。
