# 系统架构概览

Cell 将统一基础服务、数学与领域语义、交互与渲染、编辑器状态和最终应用分层组织。
`cell_core` 是运行时与领域项目共享的基础层；`cell_id`、`cell_permission` 和
`cell_storage` 是更低或并列的独立基础节点。应用是组合根，正式 crate 不依赖应用或
实验目录。

```mermaid
flowchart TD
    Apps["app/* 组合根"]
    Arena["arena/* 实验与验证"]
    Animation["animation"]
    Render["render"]
    Editor["editor"]
    Input["input"]
    EUI["eui"]
    EUIComponents["eui_components"]
    Blueprint["blueprint"]
    Document["db"]
    Project["cell_project"]
    Semantics["cell_semantics"]
    Math["math"]
    Id["cell_id"]
    Permission["cell_permission"]
    Storage["cell_storage"]
    Core["cell_core<br/>ECS + Runtime Control"]

    Apps --> Editor
    Apps --> Blueprint
    Apps --> Animation
    Apps --> Render
    Apps --> Input
    Apps --> EUI
    Apps --> EUIComponents
    Apps --> Core
    Apps --> Project
    Apps --> Semantics
    Arena --> Render
    Arena --> EUI
    Arena --> EUIComponents
    Arena --> Core

    Editor --> Blueprint
    Editor --> Math
    Editor --> Core
    Animation --> Math
    Animation --> Core
    Render --> Input
    Render --> EUI
    Render --> Math
    Render --> Core
    Input --> Math
    Input --> Core
    EUI --> Animation
    EUI --> Math
    EUI --> Core
    EUIComponents --> EUI
    EUIComponents --> Math
    Blueprint --> Core
    Document --> Core
    Project --> Id
    Project --> Permission
    Project --> Storage
    Project --> Document
    Project --> Semantics
    Semantics --> Id
    Math --> Core
    Permission --> Id
    Core --> Id
    Core --> Permission
```

箭头表示主要的编译期依赖方向，省略了第三方依赖和部分可选 feature。`db` 当前是
独立领域 crate，尚未接入应用组合根。完整的当前
依赖事实见[依赖规则](dependencies.md)。

## 主要分层

1. **身份基础层**：`cell_id`。
2. **权限基础层**：`cell_permission`，只依赖 `cell_id`。
3. **存储基础层**：`cell_storage`，不依赖其它 Cell crate。
4. **统一基础层**：`cell_core`，依赖 ID 与权限基础层。
5. **数学基础层**：`math`，依赖 `cell_core`。
6. **领域层**：`blueprint`、`db`。
7. **项目会话编排层**：`cell_project`；M1 当前只提供协议和内存状态机。
8. **框架层**：`input`、`eui`、`render`、`animation`。
9. **UI 组合层**：`eui_components`。
10. **编辑层**：`editor`。
11. **组合层**：`app/*`。
12. **实验层**：`arena/*`。

分层描述用于解释职责，不代表所有同层 crate 可以任意互相依赖。允许的边由 Cargo
manifest 和依赖策略共同决定。

## 已接受的目标演进

ID、权限以及 Storage 的桌面/内存/包/IndexedDB 基础层已经实现；Core 设置/命令已经
具有稳定 ID、受控来源层和版本化快照交接。`db` 已落地资源目录、内容版本、迁移、操作
历史和受控资源门面，正式 `cell_console` 会话模型也已建立；领域资源适配、EUI Console
和远程控制仍属于已接受的目标演进：

```mermaid
flowchart TD
    Id["cell_id<br/>统一类型化 ID"]
    Permission["cell_permission<br/>通用权限基础"]
    Storage["cell_storage<br/>跨平台字节存储"]
    Core["cell_core<br/>ECS + Runtime Control"]
    DB["db<br/>文档与资源管理"]
    Domain["Blueprint / Scene / Presentation"]
    Console["cell_console / remote"]
    Apps["app/*"]

    Permission --> Id
    Core --> Id
    Core --> Permission
    DB --> Id
    DB --> Permission
    DB --> Storage
    Domain --> Permission
    Domain --> DB
    Console --> Core
    Apps --> Core
    Apps --> DB
    Apps --> Domain
    Apps --> Console
```

- `cell_id` 统一持久身份格式、生成和类型安全；
- `cell_permission` 统一身份上下文、能力、作用域、策略和判定器；
- `cell_storage` 统一虚拟路径和平台字节存储，`db` 在其上实现资源语义；
- `db` 统一资源身份、对象存储、事务、撤销、版本、依赖和按需加载；
- 领域模块提供资源编解码和业务操作，`db` 不反向依赖领域实现；
- `cell_console` 和远程适配器只消费 Control 结构化 API；
- 应用组合根负责认证、存储后端、领域适配器和 UI 的装配。

详见[统一 ID 系统](id-system.md)、[统一权限系统](permission-system.md)、
[跨平台存储系统](storage-system.md)、[文档与资源管理系统](document-resource-system.md)、
[Cell Console 系统](console-system.md)、[Cell 语义系统](semantic-system.md)、
[ADR-0005](../adr/0005-shared-permission-foundation.md)和
[ADR-0006](../adr/0006-document-resource-storage.md)。

## 已接受的项目会话演进

Blueprint、UI 与 Scene 当前仍以独立应用开发。关于后续统一为一个项目工作台、每项目只保留
一个 ProjectSession、一个 Explorer 和一套项目级事务/撤销历史的详细提案，见
[项目会话、单一 Explorer 与统一事务系统](project-session-explorer.md)。该架构已经批准，但
`cell_project` 的 M1 契约和 M2 Desktop MetadataOnly 打开、进程内唯一 Session、单写者租约、
Explorer 投影已经建立；资源写事务、Web 跨 Tab 租约、统一 Explorer 和统一应用仍未实现，当前
状态以源码和 Cargo 为准。
