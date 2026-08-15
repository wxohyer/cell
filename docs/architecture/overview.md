# 系统架构概览

Cell 将统一基础服务、数学与领域语义、交互与渲染、编辑器状态和最终应用分层组织。
`cell_core` 是所有项目共享的依赖根；应用是组合根，正式 crate 不依赖应用或实验目录。

```mermaid
flowchart TD
    Apps["app/* 组合根"]
    Arena["arena/* 实验与验证"]
    Animation["animation"]
    Render["render"]
    Editor["editor"]
    Input["input"]
    EUI["eui"]
    Blueprint["blueprint"]
    Document["db"]
    Math["math"]
    Core["cell_core<br/>ECS + Runtime Control"]

    Apps --> Editor
    Apps --> Blueprint
    Apps --> Animation
    Apps --> Render
    Apps --> Input
    Apps --> EUI
    Apps --> Core
    Arena --> Render
    Arena --> EUI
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
    Blueprint --> Core
    Document --> Core
    Math --> Core
```

箭头表示主要的编译期依赖方向，省略了第三方依赖和部分可选 feature。`db` 当前是
独立领域 crate，尚未接入应用组合根。完整的当前
依赖事实见[依赖规则](dependencies.md)。

## 主要分层

1. **统一基础层**：`cell_core`，不依赖其它 Cell crate。
2. **数学基础层**：`math`，依赖 `cell_core`。
3. **领域层**：`blueprint`、`db`。
4. **框架层**：`input`、`eui`、`render`、`animation`。
5. **编辑层**：`editor`。
6. **组合层**：`app/*`。
7. **实验层**：`arena/*`。

分层描述用于解释职责，不代表所有同层 crate 可以任意互相依赖。允许的边由 Cargo
manifest 和依赖策略共同决定。

## 已接受的目标演进

文档与资源管理系统以及独立权限模块已经完成架构决策，但尚未反映在 Cargo workspace
和公共 API 中：

```mermaid
flowchart TD
    Permission["cell_permission<br/>通用权限基础"]
    Core["cell_core<br/>ECS + Runtime Control"]
    DB["db<br/>文档与资源管理"]
    Domain["Blueprint / Scene / Presentation"]
    Apps["app/*"]

    Core --> Permission
    DB --> Permission
    Domain --> Permission
    Domain --> DB
    Apps --> Core
    Apps --> DB
    Apps --> Domain
```

- `cell_permission` 统一身份上下文、能力、作用域、策略和判定器；
- `db` 统一资源身份、对象存储、事务、撤销、版本、依赖和按需加载；
- 领域模块提供资源编解码和业务操作，`db` 不反向依赖领域实现；
- 应用组合根负责认证、存储后端、领域适配器和 UI 的装配。

详见[统一权限系统](permission-system.md)、
[文档与资源管理系统](document-resource-system.md)、
[ADR-0005](../adr/0005-shared-permission-foundation.md)和
[ADR-0006](../adr/0006-document-resource-storage.md)。
