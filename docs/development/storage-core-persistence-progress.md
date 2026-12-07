# 存储核心框架：不可变对象写入确认收敛

2026-11-01，基线 `87c0a615` / `file-storage`。按用户“收敛到主要核心框架，
业务细节后置”的要求，先推进已批准 S3-P 的 P1/P2 窄片。复用现有会话、冻结批次、
发布任务和存储端口，不新增格式、队列、业务节点分支或旧格式兼容。

## 实际读取与处理

| 路径 | 原有职责 | 本片处理 |
| --- | --- | --- |
| 缺失 CAS | Publisher 确认缺失后原子写入，ObjectBatch 再完整读回 | 成功后依赖后端明确的完整字节完成回执；去掉外层正文回读 |
| 已有 CAS | Publisher 核 metadata／长度及完整字节，外层再读一次 | 保留 Publisher 校验，去掉第二次正文读取；损坏内容不覆盖 |
| source／intent／final HEAD、bootstrap、writer fence | 确认来源、控制发布和 Unknown | 全部保留，不与正文读取混同 |
| 未知写结果 | 原任务查询、核实、续接 | 保留原 CID／批次；错误可能发生在安装成功后，不假设未写入 |
| 冷恢复／外部不可信内容 | 核真实对象、摘要、版本、角色、语义 | 保留，不用内存指针或摘要命中代替磁盘来源 |

`ObjectBatch::persist` 仍经 `ProjectPublisher::store_resource_object_bounded`，核对返回
digest，整个批次成功后才安装 index／history 确认缓存。`fund_persist` 与该执行入口
同步按两遍字节预付；这是保守 work／logical-IO 上界，不是实际后端读取次数或物理 I/O。

共享 `Storage::write_atomic`／`AsyncStorage::write_atomic_async` 明确：成功表示指定
完整字节达到后端声明的完成边界；失败、取消或回执丢失可能已经生效。Unix 后端保留
文件同步、rename 和支持的目录同步；Web 等待整个 IndexedDB transaction complete，
而非 request success。Web 仍为 `durable_flush=false`，不宣称 strict／断电耐久等同
Native；Windows 目录刷新限制也保持原说明。

## 验证范围

新增六个同源用例在 Native 使用真实 `DesktopFsStorage`、在 wasm 使用真实 IndexedDB：
新对象正文 `read_async` 为零、已有正确对象一次读取且不重写、同长篡改／截断／目录
占位拒绝覆盖、真实写成功后丢回执仍沿原批次完成且失败不安装确认缓存。
Web 的 metadata 仍可能读取已有 JS 单值，故不把上述计数称作 IndexedDB get 次数。

本次 Native 新六项、原发布故障五项、真实 Save N／Author M／精确 Saved 冷开门、
正式 SDK 父／新子进程，以及真实 IDB abort／intent Unknown／final Unknown 三门已通过。
新增六项浏览器门、原 Native reader 九项也已实际通过。当前正式GUI将gain从1确认到2，
只产生一次作者变更并运行输出8；保存正常退出后，新PID冷开完整记录一致，再运行8并
正常退出。见[阶段验收与原始收据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/storage-core-persistence-2026-11-01/README.md)。
生成物位于 `/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-framework-20261101`。

原 `saved_document_root_reader` 测试使用 Native `pollster` harness，九个测试体不变，
模块仅在 Native libtest 编译；原来没有 wasm-bindgen-test 导出，不新增 wasm 依赖。
无 feature 的 libtest 条件编译缺口及旧 publication-state fixture 初始化错误保留原始
日志，正式应用的 `memory-first-authoring` 配置及有效 N/M 门单独验收，不扩展本片修复。

## 核心后续与边界

本片只关闭重复 CAS 正文回读，不等于整个 S3-P 完成。连续输入、背压与关闭联合门
继续接 S2/P3/P4；持久页、600／700 长历史冷开和回收分别由 S3-D、S4 接续。

创建骨干需要“领域修改与精确依赖在同一事务提交”的通用接缝，再让 Blueprint 创建
计划接入。单条 Domain delta 缺少 Catalog 前后态；不会只加操作名单或预置依赖冒充
创建完成。下节记录了复用既有ResourceTopology完成该接缝的结果，没有顺带改版。

## 通用领域／依赖事务骨干收口

后续源码审查确认，既有 v4 `ResourceTopology` 已能完整承载 before/after Catalog、
owners、Full images、原CID/source与正反Diff，不需要另增持久表达。已完成显式结构
动作 producer，普通 typed 保留原路径；新 pin 闭包、权限双向重校验、after因果与
ImageId复算共用原会话／预算／历史／保存恢复。没有引入Blueprint业务类型分支。

中立A/B正式Native/Web测试、三项安全门、N/M及两种Unknown、新PID Writable接租、
多角色辅助块物理损坏拒绝，以及原SDK普通编辑回归已通过。见
[设计](../architecture/domain-resource-transactions-design.md)与
[验收收据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/domain-resource-transactions-2026-11-01/README.md)。
后续Blueprint G2只接领域创建计划／当前来源根，不重新建立依赖事务、持久格式或历史。
