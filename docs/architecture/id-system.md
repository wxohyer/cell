# 统一 ID 系统

> 状态：`cell_id` 基础 crate 已实现；权限身份、Core 的 Setting/Command 定义，以及
> `db` 的工程、资源、版本、已保存文档、画布和节点，以及 Scene、UI 和 Blueprint
> 作者节点/Pin 已接入。运行时索引仍保留紧凑表示。

Cell 的持久化对象需要跨文档、版本、权限、复制和远程连接保持稳定身份。统一 ID
系统由根目录 `id/` 中的基础 crate `cell_id` 提供。它不依赖其它 Cell crate，
`cell_permission`、`cell_core`、`db` 和需要持久身份的领域模块可以依赖它。

对应决策见[ADR-0007：统一类型化 ID](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0007-unified-typed-id.md)。

## ID 分类

| 分类 | 表示 | 使用范围 |
| --- | --- | --- |
| 持久对象 ID | UUID v7 或命名空间派生 v5，128 位 | 工程、资源、文档、节点、主体、策略和版本 |
| 内容 ID | 内容哈希，目标为 256 位 | Blob、内容去重和完整性校验 |
| 运行时句柄 | 紧凑整数或代际句柄 | ECS 槽位、GPU 资源、临时 Widget 和缓存 |
| 语义名称 | 受验证的字符串 | `render.vsync`、`editor.save` 等稳定入口名称 |

统一不等于所有 ID 使用同一个 Rust 类型。所有持久对象共享 `CellId` 的格式、生成、
解析和生命周期规则，但通过类型化包装防止把 `AssetId` 误传给 `NodeId`。

## 核心模型

```rust
pub struct CellId(uuid::Uuid);

pub trait IdGenerator {
    fn next_raw(&mut self) -> CellId;
}
```

实际类型契约为 `TypedCellId`（包含 `PREFIX` 与原始 ID 转换）。`cell_id` 提供声明宏，让领域模块拥有自己的公开类型：

```rust
cell_id::define_id! {
    pub struct AssetId("asset");
}
```

文本格式带类型前缀，二进制格式固定 16 字节：

```text
asset:0195d8a4-202c-7203-a44b-557bc88e81cc
bpnode:0195d8a7-b28e-7441-a94b-f081127825f8
```

解析目标类型时必须校验前缀。数据库可以使用 16 字节 BLOB；日志、RON 和 JSON 使用
带前缀文本，便于诊断类型误用。

## 生成器

- `SystemIdGenerator`：使用 UUID v7，供桌面和 Web 生产环境使用；
- `SequenceIdGenerator`：使用固定序列，供确定性测试和回放使用；
- 命名空间派生：为内置定义、函数库端口和其它显式命名空间生成稳定 ID。

生成器由 Repository、服务或应用组合根显式持有，不建立不可替换的全局可变单例。
持久化存储仍使用唯一约束检测重复，导入器负责冲突重映射。

`SystemIdGenerator` 由默认开启的 `system-generator` feature 提供，统一启用 UUID v7
及 Web 平台绑定。workspace 依赖关闭默认 feature，实际需要系统生成器的消费包显式启用；
测试专用使用放在 dev-dependencies。纯身份、序列和命名空间派生不需要时钟、随机或 JS。
函数库 Core WASM guest 只消费这一静态子集，最终字节仍以严格无 imports 校验为准；
与应用一起构建时 Cargo feature 可相加，不能将宿主构建图当作独立客体的零导入证明。

## 生命周期

- 创建对象生成新 ID；重命名、移动和普通修改保留 ID；
- 同一逻辑对象跨版本保留对象 ID，每个不可变版本生成新的 Revision ID；
- 删除后撤销恢复原 ID，删除后重新创建不得复用原 ID；
- 普通复制为被复制对象和其内部身份对象生成新 ID，并重映射内部引用；
- 版本分支保留逻辑 ID，独立派生作品生成新 ID 并记录来源；
- 导入外部作品时保存可审计的来源 ID 与本地 ID 映射；
- 路径、名称、数组下标和显示顺序不能替代持久 ID。

## 领域所有权

`cell_id` 只定义机制，不罗列所有业务类型。类型别名或新类型由拥有语义的 crate 定义：

| crate | 目标 ID 示例 |
| --- | --- |
| `cell_permission` | `PrincipalId`、`RoleId`、`GroupId`、`PolicyId` |
| `cell_core` | `SettingId`、`CommandId`、`SessionId` |
| `db` | `ProjectId`、`AssetId`、`DocumentId`、`RevisionId` |
| `blueprint_editor` | `BlueprintNodeId`、`BlueprintPinId`；运行图保留节点/Pin 索引 |
| 场景文档 | AssetId（Scene Asset）、`SceneEntityId`、`SceneComponentId`、`PrefabInstanceId` |
| `ui_editor` | AssetId（文档）、`UiNodeId`；绑定仍为文档中的作者字段 |

`RequestId`、一次执行的 `RunId`、ECS 本地 Entity、渲染 Node Handle 和 Font Atlas
槽位继续使用运行时句柄。持久化对象可以在加载时建立 `CellId -> RuntimeHandle` 映射。

## 完整性与当前格式

`db` 的对象索引负责检查一个工程内的持久 ID 唯一性，并记录对象种类、所属资源和
位置。同一逻辑对象出现在不同 Revision 中不是冲突；不同逻辑对象共享同一原始 ID
必须被拒绝或在导入时重映射。

当前 Project 与领域 Adapter 使用统一当前格式，并在提交和重开时验证同一组身份不变量。
Blueprint 持久连线引用 `BlueprintPinId`，加载后再解析为编辑/运行时索引。
旧版 `LegacyProjectImporter` 与领域迁移入口已退休；历史决策见
[旧领域迁移接口的退役边界](format-baseline.md#旧领域迁移接口的退役边界)，不作为当前 API 或客体 SDK 接入入口。

## 验证要求

- 文本、16 字节和 Serde 往返；
- 错误前缀、全零值和损坏输入拒绝；
- UUID v7 生产生成与确定性测试生成；
- 桌面和 `wasm32` 编译；
- 跨类型 Rust API 不能互换；
- 复制重映射完整、撤销与重开保留已确认身份；
- 系统生成器 feature 的默认/关闭构建及纯客体零 imports；
- 批量生成和 Repository 唯一约束回归测试。
