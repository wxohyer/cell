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

当前交换 schema 为 1（`cell-baseline-1`）；`NodeUpdated` 保留元数据与属性描述。
兼容边界与验证原则见 [ADR-0021](../docs/adr/0021-complete-semantic-diffs.md)。

完整架构见 [Cell 语义系统](../docs/architecture/semantic-system.md)和
[ADR-0015](../docs/adr/0015-cell-semantic-system.md)。

## 验证

```bash
cargo test -p cell_semantics
cargo check -p cell_semantics --target wasm32-unknown-unknown
```
