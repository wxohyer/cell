# ADR-0005：独立权限基础模块

- 状态：Accepted
- 日期：2026-08-15

## 背景

当前 Console 权限位于 `cell_core::control`，采用 `Read / Operate / Admin` 三级模型。
文档资源、Blueprint 节点、场景实体、导出、复制和发布需要非线性的能力组合。如果在
每个模块中各自实现权限，策略格式、继承规则、安全审计和拒绝行为会发生分叉。

让 `db` 或 `cell_core` 直接拥有全部领域权限也会使基础模块不断吸收 Blueprint、场景
和课件语义。

## 决策

- 新建独立基础 crate：目录 `permission/`，包名和 crate 名 `cell_permission`；
- `cell_permission` 只依赖最低层 `cell_id`，不依赖其它 Cell crate；
- 它定义身份上下文值类型、能力标识、分层作用域、策略规则、角色关系、判定结果和
  审计事件格式；
- 登录认证、网络会话、策略持久化、加密和具体领域能力由上层模块负责；
- `cell_core::control`、`db`、Blueprint、场景和应用使用同一个判定器；
- 未匹配策略默认拒绝，最具体作用域优先，同一作用域显式拒绝优先；
- 当前 `cell_core::control::Permission` 在迁移期间保留兼容映射，资源权限不复用该
  三级模型。

详细契约见[统一权限系统](../architecture/permission-system.md)。

## 后果

- `cell_id` 成为新的最低层依赖；`cell_permission` 和 `cell_core` 按需依赖它，完成权限
  迁移后 `cell_core` 还会依赖 `cell_permission`；
- 各领域可以声明自己的能力和作用域，而不复制策略判定代码；
- `db` 可以持久化通用策略，但不会成为认证或授权算法的所有者；
- 复制、导出、撤销、版本回退和发布必须经过同一授权入口；
- 需要增加桌面、Web、策略迁移和跨模块一致性测试；
- 在 crate 建立和调用方迁移完成前，文档必须明确区分目标架构与当前 API。

## 替代方案

- 保留在 `cell_core::control`：适合 Console，但会把资源和节点权限耦合到控制系统；
- 放入 `db`：便于持久化，但无法自然服务不经过文档系统的运行时功能；
- 每个领域独立实现：局部开发简单，但会产生不一致的安全语义和重复代码。

## 与既有决策的关系

本 ADR 只取代
[ADR-0004](0004-cell-core-foundation.md) 中“权限实现归 `cell_core::control` 所有”的部分。
`cell_core` 仍负责 ECS、运行时变量、命令、控制请求和安全点处理。
