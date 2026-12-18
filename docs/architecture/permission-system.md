# 统一权限系统

> 状态：`cell_permission` 授权内核已实现；`cell_core::control` 已通过兼容映射调用该
> 内核，`db::AuthorizedResourceRepository` 已使用同一策略、作用域、判定和审计格式。
> Blueprint 节点级权限和其它领域入口仍待接入。

Cell 需要让 Console、工程资源、Blueprint、场景、课件和未来远程服务共享同一套权限
判定规则。权限能力从 `cell_core` 中拆分为独立基础 crate：目录 `permission/`，Cargo
包名和 Rust crate 名为 `cell_permission`。它只依赖最低层的 `cell_id`，身份类 ID 使用
统一的类型化 128 位表示。

对应决策见
[ADR-0005：独立权限基础模块](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0005-shared-permission-foundation.md)。

## 设计目标

- 所有正式功能模块使用同一个授权上下文、策略格式和判定器；
- 支持项目、目录、资源、子文档、节点、实体和属性等分层作用域；
- 使用能力集合表达权限，不强制把所有业务压缩成线性等级；
- 策略可以持久化、迁移、审计，并可在桌面端与 Web 端使用；
- 权限判定不依赖 UI、网络、文件系统、数据库或具体领域类型；
- 默认拒绝未知能力，并让安全相关失败具有稳定、可测试的原因。

## 模块边界

`cell_permission` 负责：

- `PrincipalId`、`RoleId`、`GroupId` 和 `PrincipalContext` 等身份上下文值类型；
- `CapabilityId`、`ScopePath`、`PolicyRule`、`Effect` 和条件约束；
- 角色成员关系和策略继承；
- 确定性的权限判定与 `Decision`；
- 与具体存储无关的审计事件格式；
- 测试策略时使用的内存策略集合。

`cell_permission` 不负责：

- 登录、密码、OAuth、令牌验证和网络会话；
- TLS、密钥托管、文件加密和数字版权管理；
- 将策略写入工程文件或远程数据库；
- Blueprint 节点、场景实体或 Console 命令的业务语义；
- EUI 权限编辑界面。

上层适配器完成认证并创建 `PrincipalContext`；`db` 保存资源策略；各领域模块声明
自己的能力名称和作用域；应用组合根负责装配策略来源和审计接收器。

## 依赖方向

```mermaid
flowchart TD
    Id["cell_id<br/>统一类型化 ID"]
    Permission["cell_permission<br/>身份上下文 + 策略 + 判定器"]
    Core["cell_core::control"]
    DB["db"]
    Blueprint["blueprint"]
    Render["render / scene"]
    Apps["app/*"]

    Permission --> Id
    Core --> Permission
    DB --> Permission
    Blueprint --> Permission
    Render --> Permission
    Apps --> Permission
    Apps --> Core
    Apps --> DB
```

`cell_permission` 除 `cell_id` 外不依赖其它 Cell crate，因此不会因为共享权限形成循环依赖。不是每个
领域 crate 都必须直接依赖它：只需要在本模块内作出权限决策或声明领域能力的模块才
直接依赖，纯数据或算法模块可以由应用层适配。

## 核心模型

```rust
pub struct PrincipalContext {
    pub principal: PrincipalId,
    pub roles: Vec<RoleId>,
    pub groups: Vec<GroupId>,
    pub claims: ClaimSet,
}

pub struct PolicyRule {
    pub subject: SubjectSelector,
    pub capability: CapabilityId,
    pub scope: ScopePath,
    pub effect: Effect,
    pub conditions: ConditionSet,
}

pub enum Effect {
    Allow,
    Deny,
}

pub struct AuthorizationRequest<'a> {
    pub principal: &'a PrincipalContext,
    pub capability: &'a CapabilityId,
    pub scope: &'a ScopePath,
    pub environment: &'a AuthorizationEnvironment,
}
```

示例作用域：

```text
project/01
project/01/folder/courseware
project/01/asset/blueprint-42
project/01/asset/blueprint-42/graph/main
project/01/asset/blueprint-42/graph/main/node/branch-7
project/01/asset/blueprint-42/graph/main/node/branch-7/property/condition
```

`ScopePath` 是通用的不透明层级路径；`cell_permission` 不识别 `graph`、`node` 等领域
词汇。路径的构造和有效性由拥有该资源的模块负责。

## 能力而不是单一等级

当前 `Read / Operate / Admin` 适合 Console 原型，但不能表达“允许执行和修改参数、
禁止复制和查看内部实现”。目标系统使用稳定的能力标识，例如：

| 领域 | 能力示例 |
| --- | --- |
| Control | `control.variable.read`、`control.variable.write`、`control.command.execute` |
| Document | `document.view`、`document.edit`、`document.publish` |
| Asset | `asset.copy`、`asset.derive`、`asset.export_source` |
| Blueprint | `blueprint.execute`、`blueprint.inspect`、`blueprint.edit_structure` |
| Scene | `scene.entity.create`、`scene.entity.delete`、`scene.property.write` |

能力名称由领域模块集中声明，不能散落为任意字符串。角色只是能力与作用域规则的可复用
模板，不应在权限内核中硬编码“教师”“学生”等产品角色。

## 策略继承和判定

一次判定采用以下规则：

1. 收集主体本人、所属角色和用户组的候选规则；
2. 保留能力匹配且作用域为目标作用域或其祖先的规则；
3. 优先采用作用域最具体的规则；
4. 同一具体程度出现冲突时，`Deny` 优先；
5. 没有匹配规则时默认拒绝；
6. 返回决定、命中规则和稳定原因码，供 UI、日志和测试使用。

权限失败不能只返回布尔值。建议至少区分：未知主体、未知能力、显式拒绝、没有授权、
条件不满足、策略格式不受支持和策略数据损坏。

## Blueprint 节点锁定

节点锁定是领域能力在节点作用域上的预设，不在权限内核中硬编码：

| 模式 | 典型能力 |
| --- | --- |
| `Unlocked` | 查看、执行、移动、修改参数、修改结构、复制 |
| `LayoutLocked` | 查看、执行、修改参数；禁止移动和修改结构 |
| `StructureLocked` | 查看、执行、修改暴露参数；禁止增删节点和连线 |
| `Sealed` | 只允许执行；禁止查看实现、复制和编辑 |

复制蓝图、创建派生版本、导出源文件和修改节点是不同能力。复制操作必须重新判定目标
资源及其所有受保护子范围，不能通过复制父资源绕过子节点规则。

## 安全等级

权限系统需要明确三种不同保证：

1. 编辑锁：防止正常用户误改，适用于可信客户端；
2. 签名策略：检测资源或权限清单被篡改；
3. 密封执行：发布时不下发可编辑实现，或将高价值逻辑放在服务器执行。

如果完整源资源和解密材料都发送到离线客户端，软件权限不能绝对阻止提取。`Sealed`
节点要获得更强保护，应编译为不可编辑运行时模块，只公开稳定的输入、输出和参数接口。

## 与现有 Control 权限的迁移

迁移期间保留当前 API，并提供兼容映射：

| 旧权限 | 初始能力映射 |
| --- | --- |
| `Read` | 读取普通变量与查看普通命令 |
| `Operate` | `Read` 能力，加写变量和执行普通命令 |
| `Admin` | 当前 Control 领域内的全部管理能力 |

`cell_core::control` 已经把三级权限映射为角色和能力，并向 `cell_permission` 提交授权
请求；旧枚举暂时作为兼容输入保留。后续调用方完成迁移后，再决定是否删除旧枚举。
资源权限不得直接复用这三级映射。

## 验证要求

- 默认拒绝、显式拒绝优先和最具体作用域覆盖的单元测试；
- 角色、用户组和主体直接规则组合测试；
- 桌面与 `wasm32` 编译测试；
- 序列化策略的向前迁移和损坏拒绝测试；
- Console、`db` 和 Blueprint 使用同一判定器的集成测试；
- 复制、导出、撤销和版本回退不能绕过权限的回归测试。

当前 `db` 已覆盖资源创建、正文提交、读取、资源版本回退、批量导入、工程检查点和权限
策略替换；策略随资源目录序列化，重新打开后继续生效。Blueprint 节点级复制、导出和
领域撤销接入仍需在对应领域适配器落地后补充验证。

## 项目资源命令的作用域

`ProjectResourceSession` 的 ChangeSet 保存 `AuthorizationRequirement { capability, scope }`
集合；prepare 与 execute 按当前 Catalog 策略检查全部要求。项目级 Allow 会继承到资产，
但更具体的资产 Deny 仍拒绝操作。目录操作展开受影响资产，一项拒绝则整次不发布。

| 操作 | 要求 |
| --- | --- |
| 创建、导入、移动、重命名、删除、恢复 | 项目操作能力，以及实际改变的资产对应能力 |
| 领域编辑、保存 | 对应资产的 domain.edit；保存另需 domain.commit，不额外要求项目根授权 |
| 复制 | 项目 duplicate/create、每个源资产 asset.view、目标创建权限；读取正文前检查源权限 |
| Undo/Redo | 按当前资产状态和即将发生的效果重新生成要求；撤销创建需要 delete，重做退休身份需要 restore |
| 外改接收 | 项目 reconcile，读取源 asset.view，已有正文 domain.edit/commit，新增/删除/副本按实际效果追加能力 |
| Checkpoint | 项目 checkpoint，以及所有被记录的已保存资产 asset.view |
| 策略更新 | 仅可信宿主入口，必须持有健康的可写会话，同样通过 Head 发布 |

Redo 复制恢复已保存的副本状态，不重新读取源正文。读取快照的可信本地接口不接受任意外部
Principal；面向不可信调用方的查询入口必须单独做可见性过滤，不能直接转发本地全量快照。
