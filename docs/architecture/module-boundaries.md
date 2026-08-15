# 模块边界

## 正式模块

| 模块 | 负责 | 不负责 |
| --- | --- | --- |
| `math` | 数学类型、几何、算法、网格数据与格式转换 | 窗口、GPU 生命周期、编辑器状态 |
| `cell_core` | ECS、运行时变量、注册命令、权限、请求/响应与控制事件 | UI、渲染、网络、文件持久化或领域命令 |
| `blueprint` | 运行时图、节点语义、执行、调试接口 | 画布交互和节点绘制 |
| `db` | 工程模型、事务、历史与持久化 | Blueprint 执行或渲染 |
| `input` | 输入采集、Context、Action、Trigger 和帧快照 | 业务命令和窗口布局 |
| `eui` | Widget、布局、事件传播、样式和 UI 绘制描述 | 应用业务状态和 Blueprint 执行 |
| `eui_winit` | EUI 桌面窗口、InputFrame、帧调度、IME 和 GPU 提交装配 | Widget 语义和应用业务状态 |
| `render` | GPU 上下文、场景、资源和绘制流程 | 工程持久化和编辑器业务规则 |
| `editor` | 可视图状态、选择、连接校验和运行时图编译 | 平台事件循环和 GPU surface |
| `animation` | UI/渲染无关的曲线、补间、序列、目标绑定和按帧调度 | Widget、窗口和应用主循环所有权 |
| `cell_perf` | 性能样本、统计摘要和报告格式 | UI、GPU、场景与应用生命周期 |

## 已接受的目标模块

以下模块或职责迁移尚未反映在当前 Cargo workspace 中，不能作为现有 API 使用：

| 模块 | 目标职责 | 不负责 |
| --- | --- | --- |
| `cell_permission` | 身份上下文值类型、能力、作用域、策略、角色关系、权限判定与审计格式 | 登录、网络、持久化、加密和领域语义 |
| `db` | 统一资源目录、内容对象、事务、历史、版本、依赖、恢复和存储后端契约 | 领域执行、渲染、认证和 UI |

- `cell_permission` 是新的独立基础节点，不依赖其它 Cell crate；
- `cell_core::control` 在迁移后依赖 `cell_permission`，不再拥有通用权限算法；
- `db` 持久化权限策略，但把判定委托给 `cell_permission`；
- Blueprint、场景等模块声明自己的能力和资源适配，基础模块不硬编码领域词汇。

详细设计见[统一权限系统](permission-system.md)和
[文档与资源管理系统](document-resource-system.md)。

## 组合与实验

- `app/*` 可以依赖正式模块，负责窗口、平台生命周期和模块装配。
- 桌面 EUI 应用优先复用 `eui_winit`；应用输入接口只接收 `InputFrame`，不暴露
  `WindowEvent`。
- `arena/*` 用于探索和回归验证；正式模块不得反向依赖它。
- 实验成熟后应先迁移实现和测试，再由正式模块对外暴露稳定 API。

## Core 边界

- 所有工作区项目直接依赖 `cell_core`，依赖方向只能从其它 crate 指向它。
- `cell_core` 不使用 `math`、`eui`、`render`、`blueprint`、Winit、wgpu 或网络类型。
- 通用控制机制位于 `cell_core::control`；`render.*`、`blueprint.*` 等具体注册内容由
  对应领域 crate 定义，并由应用组合根完成注册。
- Console 是控制系统的一种前端。终端、EUI、远程和自动化测试共享同一个结构化 API。
- 系统命令只调用已注册处理器，不提供任意操作系统 Shell。

## 编辑器边界

```mermaid
flowchart LR
    UI["UI 交互"] --> Editor["Editor graph"]
    Editor --> Compiler["compile_runtime_graph"]
    Compiler --> Runtime["Blueprint runtime graph"]
    Editor --> Shape["Shape 只读表现"]
    Runtime --> Result["日志、消息与调试状态"]
    Result --> UI
```

- `editor` 是可视图状态的权威来源。
- Shape 根据状态绘制，不保存另一份业务真相。
- Runtime 只执行编译后的图，不直接读取 UI 控件状态。
- 平台事件循环负责推进输入、时间和重绘，但不拥有领域语义。
