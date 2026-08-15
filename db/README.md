# db

`db` 是 Cell 工程数据的持久化 crate。注意：项目级 Markdown 文档位于仓库根目录的
`docs/`，本目录名称表示领域中的 Document，不是通用文档目录。

## 职责

- 定义 `Project`、`Document`、`Canvas` 和持久化节点模型；
- 加载和保存工程数据；
- 通过 `ProjectRepository` 和事务控制写入；
- 提供快照式撤销/重做历史。

## 非职责

- 不执行 Blueprint 图；
- 不处理画布命中测试或节点绘制；
- 不拥有 winit、wgpu 或 UI 生命周期；
- 不作为其他 crate 文档的存放目录。

## 公共入口

- `ProjectLoader` / `ProjectSaver`
- `ProjectRepository` / `ProjectTransaction`
- `History`
- `Project` / `Document` / `Canvas`

## 验证

```bash
cargo test -p db
```

当前实现、格式和错误契约以源码与测试为准；版本控制和实时协作属于未来能力，不能
视为现有 API。

已接受的资源、版本、加载和权限演进方案见
[文档与资源管理系统](../docs/architecture/document-resource-system.md)。该文档描述目标架构，
在相应 API 和测试落地前不代表当前实现。
