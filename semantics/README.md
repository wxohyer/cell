# cell_semantics

`cell_semantics` 定义 Blueprint、EUI、程序语言和自动化共享的语义交换协议。它只表达
对象引用、快照、关系、Action、Diff 和 Diagnostic，不拥有任何领域业务规则，也不直接
执行操作。

## 主要类型

- `SemanticName`：受验证的稳定命名空间名称；
- `SemanticRef`：持久对象、Session 运行时对象或迁移期文档路径引用；
- `SemanticValue`：可确定性序列化的通用类型化值；
- `SemanticNode` / `SemanticSnapshot`：领域状态的机器可读投影；
- `SemanticActionDescriptor`：当前允许操作的参数和约束；
- `SemanticActionRequest` / `SemanticActionResult`：验证与应用交接；
- `SemanticDiff` / `SemanticDiagnostic`：变化和稳定原因；
- `diff_complete_snapshots`：完整投影的通用比较器，拒绝分页/局部快照与重复身份；
- `SemanticProvider`：领域适配器需要实现的查询与 Action 契约。

## 边界

- 只依赖 `cell_id` 和序列化基础；
- 不依赖 `blueprint`、`blueprint_editor`、`eui`、`db`、权限或应用；
- 不把领域对象转换为一棵权威通用树；
- 不在协议层绕过领域 API 修改状态；
- 权限、事务、Undo、审计和多个 Provider 的装配属于更高层。

当前Snapshot schema为1，Diff采用独立`cell.semantic_diff` 1.0 基线（wire schema_version 为 1）：必填身份、版本和
changes，严格拒绝旧无头格式、错误/重复/缺失/未知字段。Rust调用面仍为
`SemanticDiff { changes }`，没有并行旧reader。

`NodeUpdated`保留完整行替换语义；`NodeEnabledChanged`只改变同一完整Ref的
`state.enabled`，消费前核对原bool和外层基线，保留其余state、metadata、属性及关系。
同值不构成该变体；其它metadata变化仍使用完整行，真实属性和关系变化继续分别表达。
比较器借用比较字段，不为启用状态复制未变化的关系。所有生产/消费与计费共同切换，
具体决策见[ADR-0053](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0053-enabled-state-semantic-diff.md)，实际验收见
[700节点实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)。
兼容边界与验证原则见 [ADR-0021](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0021-complete-semantic-diffs.md)。

完整架构见 [Cell 语义系统](../docs/architecture/semantic-system.md)和
[ADR-0015](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0015-cell-semantic-system.md)。

## 验证

```bash
cargo test --locked -p cell_semantics
cargo check --locked -p cell_semantics --target wasm32-unknown-unknown
```
