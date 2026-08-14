# 系统架构概览

Cell 将基础类型、领域语义、交互与渲染、编辑器状态和最终应用分层组织。应用是组合
根，正式 crate 不依赖应用或实验目录。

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
    Core["core"]

    Apps --> Editor
    Apps --> Blueprint
    Apps --> Animation
    Apps --> Render
    Apps --> Input
    Apps --> EUI
    Arena --> Render
    Arena --> EUI

    Editor --> Blueprint
    Editor --> Math
    Animation --> Math
    Render --> Input
    Render --> EUI
    Render --> Math
    Input --> Math
    EUI --> Animation
    EUI --> Math
```

箭头表示主要的编译期依赖方向，省略了第三方依赖和部分可选 feature。`doc` 当前是
独立领域 crate，尚未接入应用组合根。完整的当前
依赖事实见[依赖规则](dependencies.md)。

## 主要分层

1. **基础层**：`math`、`core`。
2. **领域层**：`blueprint`、`doc`。
3. **框架层**：`input`、`eui`、`render`、`animation`。
4. **编辑层**：`editor`。
5. **组合层**：`app/*`。
6. **实验层**：`arena/*`。

分层描述用于解释职责，不代表所有同层 crate 可以任意互相依赖。允许的边由 Cargo
manifest 和依赖策略共同决定。
