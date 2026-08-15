# cell_storage

`cell_storage` 是 Cell 的平台无关字节存储层。它定义 `project://`、`user://`、
`cache://`、`temp://`、`package://` 虚拟路径，以及整体/范围读取、原子替换、列举、
复制、移动、受控删除、刷新、取消和字节预算契约。

当前后端：

- `MemoryStorage`：确定性测试、故障注入和 WASM 可用的临时存储；
- `DesktopFsStorage`：桌面目录映射、同目录临时文件 + rename 原子替换、持久化刷新；
- `PackageStorage`：由包解析器填充的只读随机访问后端。

IndexedDB/OPFS `WebStorage` 尚未实现；`wasm32` 当前验证的是公共契约和内存/包后端，
不能当作浏览器持久化已完成。

```rust
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};

let storage = MemoryStorage::default();
let path: VirtualPath = "project://assets/scene.bin".parse()?;
storage.write_atomic(&path, b"scene", &OperationContext::default())?;
assert_eq!(storage.read(&path, &OperationContext::default())?, b"scene");
# Ok::<(), cell_storage::StorageError>(())
```

本 crate 不理解 Asset、版本、权限、Blueprint 或领域格式。详细边界见
[跨平台存储系统](../docs/architecture/storage-system.md)。

## 验证

```bash
cargo test -p cell_storage
cargo clippy -p cell_storage --all-targets -- -D warnings
cargo check -p cell_storage --target wasm32-unknown-unknown
```
