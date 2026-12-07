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
文件增长/缩短时报错；预算与取消在分配前和返回前校验。Web 后端按 key 查询文件元数据，按前缀检查目录是否存在。WebStorage 把大于 64 KiB 的新值存成浏览器 Blob。元数据查询只取长度，范围读取对 Blob
切片后再复制申请的区间到 WASM。小值及已有 Uint8Array 单值仍按浏览器内联表示读取。OPFS 命中时同样先核对长度与预算，再读取请求的区间。
Web 目录列举使用当前目录的 IndexedDB 键范围，避免发布日志查询枚举整库；直接文件的长度
仍通过读取对应单值确定，故目录内文件数量仍影响列举耗时。

桌面 `project://` 挂载在支持的本地文件系统上持有项目根目录 inode 的共享锁。只读与可写
挂载语义相同，后台读取持有原存储时锁继续有效。独占维护只能在没有共享持有者时取得同一个
目录锁。冲突在打开挂载时返回 `MountBusy`，锁在关闭最后一个持有句柄或进程退出时由 OS
释放。加锁不创建协调文件，既有路径的别名使用相同的目录身份。
后台任务可保留独立的根目录身份句柄，在等待期间不持锁并防止 inode 被重用。后续独占
挂载必须匹配这个目录身份，目录的副本即使具有相同内容和路径也不能接续原任务。

独占挂载提供只读检查和按目录 FD 删除普通文件的接口。删除前后核验锁定根目录仍对应原
路径，拒绝符号链接及跨设备子目录。每批按实际父目录身份分别刷新一次，部分删除失败也
刷新已经触及的目录。已经不存在的文件可重复处理。并发保护覆盖使用相同挂载协议的读写者，
不协调操作系统文件管理器及旧版本的文件访问。

macOS 本地 APFS、HFS 及 Linux 的 ext、XFS、Btrfs、tmpfs 进入该协议。Web、Windows、
网络盘及未识别的文件系统仍可使用各自的正常读写。未支持独占的后端不授予删除维护权限。

在支持上述本地锁的文件系统上，Desktop 还能对指定普通记录持有共享或排他锁。
采用读代的项目可据此保护仍在使用旧不可变记录的读者。上层证明记录已退役后，
可对绑定原根目录的普通文件执行有界批次删除，并同步受影响的父目录。
读代归属、存活根与删除名单由上层协议管理。目录盘点使用 `list_bounded`，
超过条目上限时返回预算错误。

需要先核对已知长度的调用方可使用 `read_if_length_matches` / 对应 async 方法。
默认实现保留 metadata → read；目录或已观测长度不符返回 `None`，读取失败仍返回原错误。
它不缓存字节、不授予内容身份，也不让默认的两次操作自动成为原子快照；调用方仍须核验
返回正文的实际长度及所需身份。Desktop 在一次原路径／符号链接检查中保留终端 metadata，
只对匹配的普通文件打开 FD；再核同一 FD 的类型与长度，沿原有界读完整正文并检查 EOF。
因此合并的是重复路径检查、metadata 调用与载体分配，原取消、文件大小／字节预算和
增长／截断拒绝继续生效。默认兼容及真实文件变化、分配对照分别见
[默认读取测试](src/conditional_read_tests.rs)与[Desktop 读取测试](src/desktop_conditional_read_tests.rs)。

Web 的条件读取沿原只读事务取得一次浏览器端值，等待原 request 与 transaction
完成后核长度、大小与取消／字节预算，再复制到 WASM；省去原 metadata 与 read 各取一次
同一值的重复事务。Hybrid 的非 Content 路径透明转发该方法；Content 路径保持原 IDB
metadata、stamp／OPFS 和 fresh IDB fallback 顺序，不跨 await 借用旧 metadata 的值。
三项新增真实浏览器验收独立于原后端门，见[条件读取 Web 测试](tests/web_conditional_read.rs)。

读取内部共用少量私有步骤：Desktop 的普通／条件整读共用打开错误与同一 FD 的 metadata
取得，调用点各自保留原目录／长度判定及取消、预算顺序；Web 的 metadata、目录准入和
条件读取共用文件／目录／缺失判定，只有 metadata API 构造 `StorageMetadata`。
OPFS 父目录直接遍历路径切分器，避免为组件集合分配并跨 await 保留 Vec。
默认 metadata → read 与 Hybrid 的鲜读回退仍是正式路径；这些整理不改变字节身份或
预算合同。Desktop 的正文继续只分配一个固定长度缓冲，整体峰值 RSS 需由同输入测量确认。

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

桌面验收时设置 `CELL_TRACE_PROJECT_READS=1`，会在 stderr 记录每次通过准入、
开始读取的 Project 文件区间。记录包含虚拟路径、偏移和请求长度，整读从偏移 0 开始。
后续 I/O 失败也保留这次请求。该计量针对应用从文件请求的内容区间，OS 页缓存和
设备预读另行计量。[首编量具](../scripts/measure_document_first_edit.py)的
`--trace-project-reads` 会把区间按选择、首帧、交接、Accepted 与 RecoverySynced 分窗。

## 验证

```bash
cargo test --locked -p cell_storage
cargo clippy --locked -p cell_storage --all-targets -- -D warnings
cargo check --locked -p cell_storage --target wasm32-unknown-unknown
# 实际浏览器：Chrome 与 driver 主版本匹配，runner 匹配锁定的 wasm-bindgen。
CHROMEDRIVER=/path/to/chromedriver \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test --locked -p cell_storage --target wasm32-unknown-unknown --test web_storage --test web_conditional_read
```
