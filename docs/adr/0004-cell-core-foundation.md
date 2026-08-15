# ADR-0004：cell_core 作为统一基础层

- 状态：Accepted
- 日期：2026-08-15

> 后续决策：权限、ID 和存储基础机制分别由 [ADR-0005](0005-shared-permission-foundation.md)、
> [ADR-0007](0007-unified-typed-id.md) 和 [ADR-0008](0008-storage-resource-separation.md)
> 拆分为独立基础 crate。因此下文“所有项目直接依赖 Core”和“Core 不依赖其它 Cell
> crate”已被这些后续决策收窄，其余控制系统决策保持有效。

## 背景

Cell 的 ECS 基础能力原位于 Cargo 包 `core`。工作区还需要一套被渲染、Blueprint、
编辑器和应用共同使用的运行时变量与注册命令系统。若每个产品维护自己的 Console，
变量来源、权限、解析、历史和远程安全策略会逐渐分叉。

Cargo 包名 `core` 还会与 Rust 标准库 `core` 混淆；现有调用方已经需要依赖别名。

## 决策

- 目录保持为 `core/`，Cargo 包名和 Rust crate 名改为 `cell_core`。
- `cell_core` 是工作区统一基础层，所有工作区项目直接依赖它；它不依赖其它 Cell crate。
- 现有 ECS 移入 `cell_core::ecs`，并保留顶层类型 re-export。
- 运行时控制机制位于 `cell_core::control`，提供类型化变量、命令、权限、来源层、
  结构化请求/响应、事件、历史和安全点请求队列。
- `ControlService` 按应用运行实例持有，不建立隐藏的全局单例。
- EUI、终端、网络、持久化和领域命令都是上层适配器；Core 不提供任意系统 Shell。

## 后果

- 基础 API 有更大的兼容性责任，新增能力必须保持平台无关并避免高层类型泄漏。
- 所有领域可以共享一套控制协议，同时仍拥有自己的命令语义和状态应用时机。
- 远程线程只提交结构化请求；应用在更新安全点执行，避免跨线程直接修改运行时状态。
- `arena/console` 降为终端适配器，不再维护平行的命令注册表。

## 替代方案

- 新增独立 `cell_console` crate：职责清晰，但不符合统一基础能力集中到 Core 的方向。
- 继续扩展 `arena/console`：会让正式 crate 依赖实验层，违反工作区边界。
- 使用全局静态注册表：调用方便，但不适合多应用实例、测试隔离和显式生命周期。
