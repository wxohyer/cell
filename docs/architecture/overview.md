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
    Document["doc"]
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

箭头表示主要的编译期依赖方向，省略了第三方依赖和部分可选 feature。`doc` 当前是
独立领域 crate，尚未接入应用组合根。完整的当前
依赖事实见[依赖规则](dependencies.md)。

## 主要分层

1. **统一基础层**：`cell_core`，不依赖其它 Cell crate。
2. **数学基础层**：`math`，依赖 `cell_core`。
3. **领域层**：`blueprint`、`doc`。
4. **框架层**：`input`、`eui`、`render`、`animation`。
5. **编辑层**：`editor`。
6. **组合层**：`app/*`。
7. **实验层**：`arena/*`。

分层描述用于解释职责，不代表所有同层 crate 可以任意互相依赖。允许的边由 Cargo
manifest 和依赖策略共同决定。
