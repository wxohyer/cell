# cell_id

`cell_id` 是 Cell 工作区最低层的持久 ID 基础 crate。它统一 128 位 ID 的生成、解析、
序列化和类型安全，不拥有任何领域对象目录或运行时资源池。

## 能力

- `CellId`：接受非空 UUID，生产生成器使用 UUID v7；
- `define_id!`：声明带文本前缀的领域 ID 新类型；
- `SystemIdGenerator`：生产环境生成器；
- `SequenceIdGenerator`：确定性测试生成器；
- `NamespacedIdGenerator`：按命名空间和名称确定性派生 ID；
- 人类可读文本和固定 16 字节二进制 Serde 表示。

```rust
use cell_id::{IdGeneratorExt, SequenceIdGenerator, define_id};

define_id!(pub struct AssetId("asset"));

let mut generator = SequenceIdGenerator::new(1);
let id = generator.generate::<AssetId>();
assert!(id.to_string().starts_with("asset:"));
```

具体 `AssetId`、`NodeId` 或 `PrincipalId` 由拥有语义的 crate 声明。内容寻址 Blob 和
运行时紧凑 Handle 不使用本 crate 的随机持久 ID 代替。

架构与生命周期规则见[统一 ID 系统](../docs/architecture/id-system.md)。

## 验证

```bash
cargo test -p cell_id
cargo check -p cell_id --target wasm32-unknown-unknown
```
