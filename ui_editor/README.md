# ui_editor

`ui_editor` 是 UI 无关的 EUI 作者文档模型与项目适配层。它从旧
`app/cell_ui_editor` 提升而来，拥有稳定 `NodeId`、层级、属性、布局、绑定和 XML/CSS 编码；窗口、
Workbench 布局和 GPU 预览仍属于应用层。

## 项目事务边界

- `UiProjectAdapter` 支持 widget create/delete/reparent/reorder、property set 和 binding set；
- Action 校验当前资产、引用类型和完整路径；绝对排序使用移动插入，保留其余兄弟顺序；
- 完整语义投影包含有序 children、原始属性键、文档标题和样式，Diff 使用公共比较器；
- 编码工作副本由 `ProjectResourceSession` 保存，所有操作与 Explorer 共用一个 HistoryState；
- 提交同时验证 EUI XML/CSS，并发布 Content、Blob 与 AssetRevision；
- `EditorModel` 不再拥有快照 Undo/Redo，旧方法固定返回 `false`；
- 旧 `cell_ui_editor` 的直接保存入口已禁用，只保留视觉/行为验证用途。

作者节点使用 `UiNodeId` 类型化 UUID；schema 2 编码不再保存可重用数字计数器。
旧格式通过[项目领域迁移](../docs/architecture/project-domain-migration.md)升级；
复制为保存基线和草稿中的同一节点派生相同的新身份。

运行验证：

```bash
cargo test -p ui_editor
cargo check -p ui_editor --target wasm32-unknown-unknown
```

授权查询和审阅后应用使用[项目领域发现端口](../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。
