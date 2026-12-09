# ADR 0022：项目发布指针与资源生命周期

- 状态：Accepted；实现与迁移验收由[系统改进计划 I2](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/system-improvement-plan.md)跟踪。
- 日期：2026-09-06。
- 依据：系统审计 C01–C03；用户已批准实施整个改进方案。

## 决策

项目提交以 `.cell/HEAD.json` 为唯一可见发布指针。Head 包含 generation、commit_id、
父 Head 摘要、catalog_hash 和 session_hash；Catalog 与 Session 分别写入内容寻址的
不可变状态对象。Session 对象不重复保存 Catalog。读取必须验证摘要及两者的不变量。

ProjectSession 是受管项目的唯一写入口。db 的独立 ResourceRepository 保留原用途；
发现受管 Head 时可只读加载 Catalog，所有旧固定路径写 API 拒绝写入。
旧 `.cell/catalog.json` 与 `.cell/session/resource-state.json` 在受管格式中成为版本屏障，
不能继续存放可被旧程序误认为权威的状态副本。

每次发布使用新的 commit_id；Undo/Redo 产生新 Head，不能反向复用已有提交。
Prepared 只代表准备，尚未记录 Applying 意图时恢复为终止；Applying 可以在目标仍匹配
before/after 摘要的条件下前向完成。Head 已包含该提交时只完成日志，不倒写旧目标。
同代次不同提交、无法证明的链关系或摘要不匹配必须保留证据并要求恢复处理。

Desktop 在写租约内发布 Content 与元数据，最后原子替换 Head。浏览器在 IndexedDB
原子批次中发布受管状态；OPFS 是镜像。Head 的原子性不等同于外部文件树或 OPFS
跨介质瞬时原子性。任何成功声明都必须以已发布且可重开的 Head 为依据。

Catalog 新增 `retired_assets`：活动与退休 ID 互斥；历史 Revision/Checkpoint 可以引用
退休身份，当前入口与运行依赖只引用活动资源。删除和恢复在两表间转移身份，退休路径
不占用活动名称。Project tombstone 只记录身份和恢复信息，不建立第二份 AssetRecord 权威。

永久 Revision 为追加历史。Undo 保存只改变 current_revision；Undo 创建/导入保留仍被
历史引用的身份和 Revision。复制创建新 Asset/Revision，保存基线与 dirty 草稿共享一次
领域 ID 重映射；复制不隐式保存源资源。

## 迁移与恢复

旧项目首先在隔离副本中恢复旧日志并验证；不得先要求可能已损坏的 Catalog 正常打开。
迁移必须保留原始输入、声明迁移阶段、验证新状态，再设置阻止旧程序写入的格式屏障并
发布初始 Head。中断后只能依据迁移记录恢复，不从半迁移固定文件猜测状态。
无法唯一解释的旧身份或提交冲突保留原项目并给出诊断，不能通过删除历史使其通过校验。

格式屏障要由旧版本读取/写入拒绝回归验证；新格式上线前同时完成 Catalog 生命周期、
新发布路径、旧格式迁移以及 Desktop/浏览器故障恢复测试。

## 后果

增加不可变状态对象和迁移代码；获得单一发布位置、可验证提交链及独立历史身份。
Content 仍需外部变更协议：只能接受本次成功提交的目标摘要，不能用全树刷新吞掉无关外改。
无引用对象的回收必须另经可达性分析；不能按年龄删除永久历史。
