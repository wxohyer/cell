# cell_storage

存储实现及调用方遵守[存储与具体类型解耦契约](../docs/architecture/storage-type-independence-contract.md)
和[项目内存权威、异步持久化与可靠恢复契约](../docs/architecture/project-memory-persistence-contract.md)。
后端须明确可靠写入、原子性及失败保证，正常新对象写入不以完整回读为默认确认；
取消现有回读须先核对其职责和替代保证，并完成对应故障验收。

`cell_storage` 是 Cell 的平台无关字节存储层。它定义 `project://`、`user://`、
`cache://`、`temp://`、`package://` 虚拟路径，以及整体/范围读取、原子替换、原子批量变更、列举、
复制、移动、受控删除、刷新、取消和字节预算契约。

当前后端：

- `MemoryStorage`：确定性测试、故障注入和 WASM 可用的临时存储；批量变更在同一锁内全有或全无；
- `DesktopFsStorage`：桌面目录映射、同目录临时文件 + rename 原子替换、持久化刷新；
- `PackageStorage`：由包解析器填充的只读随机访问后端。
- `WebStorage`：WASM 下的 IndexedDB 持久化后端，单值替换和多目标批量变更分别在一个
  read-write transaction 中提交。
- `WebHybridStorage`：IndexedDB 继续作为事务权威；`project://Content/**` 同步镜像到 OPFS，
  通过原子提交的内容 stamp 校验镜像新鲜度，OPFS 缺失或失配时安全回退 IndexedDB。OPFS 可用时
  内容范围读取直接使用 Blob slice。

跨平台调用方使用对象安全的 `AsyncStorage`；桌面、内存和包后端通过 blanket adapter
同时实现该异步契约，仍保留同步 `Storage` 便捷 API。Desktop 整体读取固定分配打开文件的声明长度，
文件增长/缩短时报错；预算与取消在分配前和返回前校验。Web 文件 metadata 只查询该 key，
目录存在性只查询前缀后的第一个 key；不再为了单文件 metadata 或 CAS 缺失加载全库 keys/值。IndexedDB 在浏览器侧仍取完整单值，
但整体/范围读取在复制到 WASM 前检查预算，范围读取只复制指定区间。
项目会话使用 `WebHybridStorage`，在 OPFS 镜像通过 stamp 校验时执行真正的 Blob slice 范围读取；
OPFS 整体读取在 `arrayBuffer` 前检查长度与预算。大资源仍须由上层拆成有界 Blob，
这些接口不承诺对已有任意大 IndexedDB 单值进行流式读取。
Web 目录列举使用当前目录的 IndexedDB 键范围，避免发布日志查询枚举整库；直接文件的长度
仍通过读取对应单值确定，故目录内文件数量仍影响列举耗时。

Desktop 临时文件使用进程随机 nonce 和全局序号，`create_new` 碰撞有限重试，多 Storage 实例
不会共享临时文件。文件内容在替换前刷盘；Unix 在替换后沿文件父目录逐级刷新到挂载根，
只遍历该路径祖先、不递归扫描目录树；已存在目录也复核，避免前次创建后刷新失败的重试遗漏。
这使新建多层目录的入口先于成功回执耐久，也增加与路径深度相关的目录刷新工作。
Windows 不声称具有同等目录刷盘
保证，因为标准库未提供可移植的目录 flush。
删除普通文件也在 unlink 成功后刷新该文件的实际父目录；刷新失败向调用方返回错误，
此时删除结果可能已发生。深层目录项的删除耐久性不能由挂载根目录的通用 `flush` 替代。
`Storage::flush_parent` / `AsyncStorage::flush_parent_async` 单独确认指定路径所在目录项的
后端完成边界，目标文件可以不存在；它不创建、删除或替换该目标。Desktop 刷新真实父目录
及其至挂载根的祖先，保留路径/符号链接校验。Memory 使用同一权威锁完成边界，Web 使用
IndexedDB 权威 store 的事务屏障，Hybrid 转发 IndexedDB；二者不冒充 Native 文件系统目录。
未知后端默认 Unsupported，不能以普通 scheme-root `flush` 假装已确认深层删除。

对同一 VirtualPath 执行移动会保留文件；仍检查源存在性、可写性、取消和读取预算。
原生路径别名不等同于 VirtualPath 相等，平台别名行为需要独立验证。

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
# 需要与本机 Chrome 主版本匹配的 CHROMEDRIVER
cargo test -p cell_storage --target wasm32-unknown-unknown --test web_storage
```
