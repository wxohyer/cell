# ADR-0015：统一语义协议与领域语义适配

- 状态：Accepted
- 日期：2026-08-27

## 背景

Cell 已分别拥有 Blueprint 运行图、Editor 可视图、EUI retained tree、统一 UI Action、
声明式 Widget Descriptor、Control 命令描述和类型化持久 ID。这些机制已经包含部分语义，
但节点定义、显示说明、属性规则、操作能力和机器调用契约仍分散在各领域中。未来程序语言
还需要 lossless syntax tree、AST、名称解析、类型分析和源码映射。

如果直接让大模型操作内部字段、源码字节范围或屏幕坐标，调用会依赖视觉布局和实现细节，
难以验证、授权、撤销和回放。如果反过来把 Blueprint、Widget tree 和 AST 合并成一棵通用
树，又会丢失各领域的权威结构及其专用约束。

## 决策

Cell 采用“一套公共语义协议、多个领域权威模型、统一查询与 Action 入口”的架构：

- 公共协议只定义稳定引用、命名空间名称、类型化值、语义节点、关系、来源、诊断、
  Affordance、Action 请求、验证结果和语义 Diff；
- Blueprint、EUI 和未来的程序语言分别拥有自己的语义定义和适配器；
- Blueprint 可视图、EUI 视觉树和源代码 CST 都不是公共协议的替代品；
- Blueprint 和程序语言可以降低到共同的 Program IR，但不承诺任意图与任意源码无损双向转换；
- 修改操作使用稳定目标和类型化参数，必须支持验证；持久文档修改还需要 Revision、权限、
  事务、撤销和审计；
- 大模型先查询当前语义快照与 Affordance，再执行 Action。像素坐标只作为无法获得结构语义时
  的兼容回退；
- `cell_core::control` 继续管理系统变量与注册命令，不拥有 Blueprint 节点、UI 文档或源码的
  细粒度编辑语义。

公共协议放在独立的 `cell_semantics` crate，只依赖 `cell_id` 和序列化基础。领域 crate 可以
依赖它并提供适配器；它不得反向依赖 `blueprint`、`blueprint_editor`、`eui`、`db` 或应用。权限过滤、
文档事务和不同 Provider 的装配由更高层服务或应用组合根完成。

## 身份与版本

- 持久对象使用类型化 Cell ID；
- 临时 Widget 等运行时对象使用带 Session 的运行时引用；
- 迁移期间允许使用“文档 ID + 受验证路径”引用旧字符串或整数对象；
- Action 请求携带 `expected_revision`，避免大模型覆盖用户并发修改；
- 显示名称、翻译、数组下标、画布坐标和源码偏移不能替代稳定身份。

## 后果

- 节点库、Inspector、编译器、文档和 Agent schema 可以逐步从同一领域定义生成；
- EUI 无障碍语义与机器操作语义会共享同一 retained state，但仍保持不同用途；
- 程序语言必须区分 CST、AST、HIR 和 Program IR，并保存 SourceMap；
- 语义快照需要确定性排序、分页或子树查询和增量 Diff，不能在每帧无条件序列化全树；
- 现有 Blueprint 字符串 ID、Editor `u64` 和 EUI UUID 需要按统一 ID 计划分阶段迁移；
- 公共协议不会替领域执行操作，避免形成新的全能内核。

## 替代方案

- 让 Agent 直接调用 GUI 坐标：实现快，但不可稳定定位、验证、授权或回放；
- 让 Agent 直接改 Rust 结构：绕过领域不变量、事务和并发保护；
- 用 Blueprint Graph 代替所有 AST：无法保留源码格式、注释、作用域和语言结构；
- 用 AST 代替 Blueprint：无法表达画布、Pin、交互式调试和面向普通用户的视觉意图；
- 把领域编辑加入 Control 命令注册表：会混淆系统控制与文档事务语义。
