---
name: domain-wasm-library
trigger: model_decision
description: >-
  蓝图外部函数库（.cellfn）、SDK 过程宏、精确实现绑定、受限 Core Wasm Profile 与有状态对象扩展专项架构契约。
  仅在开发或修改 blueprint_function*、函数包导入/校验/打包、LibraryCall 编译、Player/Worker Wasm 执行器
  或跨语言节点扩展协议时读取。
---

# 专项架构契约：蓝图函数库与跨语言 Wasm 扩展

> 顶层契约：[Cell 顶层架构契约](../../docs/architecture/architecture-contract.md)（原则 5、原则 7） · 结构 Schema：[blueprint-function-library-v1.schema.json](../../docs/architecture/schemas/blueprint-function-library-v1.schema.json) · 详规与历史阶段向量：[标量与 Buffer 契约 v1](../../docs/history/blueprint-function-library-contract-v1.md) · [对象与跨语言 Wasm 提案](../../docs/history/blueprint-object-wasm-contract-proposal.md)。

## 1. 零执行静态发现与身份稳定

- **绝不运行客体探测签名**：函数包（`.cellfn`）与 Wasm 模块必须通过自定义静态段（如 `cell.blueprint.functions.v1` / `cell.node.v2` / 语义描述段）和包清单（`manifest.json`、`nodes.json`、`index.json`）完成离线零执行解析与交叉核验；任何副本不一致、重复键、未知字段或解压超限立即拒绝，**禁止在导入期实例化或调用 guest `describe()`**。
- **持久身份与摘要分离**：库身份由点分 `library.id` 与不可变 `namespace`（`CellId`）锚定；端口/字段/对象成员 ID 由命名空间与稳定 key 确定性派生（展示名称、排序、源码路径、Rust 符号名不改变身份）。
- **规范契约摘要**：语义契约摘要按 RFC 8785 JCS 规范化投影计算（含输入/参数/输出类型、约束、默认值存在位、效果、错误码、宿主上下文及可达类型闭包，排除展示文案）；`-0.0` 统一归一为 `+0.0`，`i64` 传输保持精确十进制字符串或二进制小端，严禁经 JS `Number` 有损中转。

## 2. 精确实现绑定与内置/外部双轨

- **无静默回退**：`ExactCallableRef` 同时锁定契约摘要与具体实现（`builtin` 的精确 `implementation_release` + target，或 `wasm` 的 `package_digest` + `module_digest` + `abi_version` + `profile` + `entry_key`）。找不到匹配实现时明确报错，严禁静默回退到同名函数或新版库；升级重绑须显式审阅差异并在单事务内完成。
- **导入不等于授权执行**：浏览和导入函数包属于作品资源事务（经 `ImportDocumentResources` 原子登记）；实际运行仍须在 Run 启动与每次调用/事件投递边界核验平台支持、用户授予、模块声明与 Owner 目标权限的交集。

## 3. 受限 Core Wasm 沙箱与双宿主一致性

- **白名单特性验证**：使用 `wasmparser` 从空特性集显式开启允许的 Core Wasm 子集（单一有上限非共享 `memory32`、显式导出签名、禁止 `start` 段与未授权 imports；拒绝线程、memory64、未批准提案）。绝不直接沿用 Wasmtime 或浏览器的默认宽松特性集。
- **隔离执行与硬配额**：每次调用使用独立实例/内存视图（或在受控 Runtime 快照表下按单对象串行提交），严格校验指针非零、区间不重叠与 `u32` 加法溢出；`memory.grow` 后必须刷新视图并复制到宿主有界暂存区再解码。
- **禁止阻塞 UI 主线程**：外部 Wasm 调用走异步 Task 票据挂起/恢复；Native 使用带 fuel + epoch/墙钟截止的后台隔离线程，Web 使用同源专用 Worker 并在超时后 `terminate()` 废弃旧票据。Native 与 Web 面对同一模块与黄金测试向量必须产出一致的规范值与声明错误码。
