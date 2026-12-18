# 跨平台存储系统

> 状态：`cell_storage` v1 同步/异步契约、内存、桌面、只读包、IndexedDB 与 OPFS 混合 Web 后端
> 已实现；`db::ResourceRepository` 已建立在异步契约之上。变更观察和跨操作总配额
> 仍待实现；旧 `db::ProjectRepository` 兼容 API 仍使用快照式 History，但其 RON 持久化已改为
> `cell_storage` 虚拟路径、内容寻址文档和最后切换 Manifest，不再直接操作 `std::fs`。

根目录 `storage/` 中的 `cell_storage` 提供平台无关的字节存储、虚拟路径和原子文件
操作。它不理解 Asset、Blueprint、版本、权限或 UI；`db` 在它之上实现文档与资源
语义。

对应决策见[ADR-0008：存储与资源语义分层](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0008-storage-resource-separation.md)。

所有存储相关工作还必须遵守[存储与具体类型解耦契约](architecture-contract.md)。
约束覆盖 Adapter、增量、预算、历史、恢复、缓存索引与回收，不仅是本字节存储层；
符合既有扩展协议的新节点不得要求修改这些机制，节点语义校验仍归所属领域。

[项目内存权威、异步持久化与可靠恢复契约](architecture-contract.md)进一步
约束运行链路：界面读取已接受内存状态，后台消费冻结版本；正常成功写入不默认完整
回读。必须以后端可靠写入和原子发布保证替代相应检查，并验证故障行为；提交元数据、
未知结果恢复与不可信对象读取按明确目的保留。回读不等于断电耐久保证。

## 虚拟命名空间

```text
project://   当前工程的权威和派生数据
user://      当前用户的设置与本地状态
cache://     可以清除并重建的缓存
temp://      当前进程或操作的临时内容
package://   已挂载的只读发布包
```

虚拟路径必须规范化，禁止 `..` 越界、绝对路径注入、未授权符号链接逃逸和不同平台的
分隔符歧义。路径是存储定位，不是业务对象身份。

## 公共能力

当前 v1 已实现：

- 整体读取和范围读取；
- 创建、写入和原子替换；
- 列举、元数据查询、移动、复制和受控删除；
- 字节操作的取消、优先级提示、单次字节预算和持久化刷新；
- 只读挂载和能力查询；
- 稳定错误分类；

后续能力包括跨操作/并发总配额，以及不向领域层泄漏平台事件类型的可选变更观察。

后端至少包括：

| 后端 | 用途 |
| --- | --- |
| `MemoryStorage` | 单元测试、故障注入、确定性回放和同一锁内的原子批量变更 |
| `DesktopFsStorage` | 桌面目录、单文件原子 rename 和范围读取；跨文件事务由上层 journal 协调 |
| `WebStorage` | IndexedDB；多目标批量变更使用单个 read-write transaction |
| `WebHybridStorage` | IndexedDB 是事务权威；OPFS 镜像 `project://Content/**`，stamp 失配时回退权威副本，范围读取使用 Blob slice |
| `PackageStorage` | `.cellpack` 只读随机访问 |

公开接口不把 `std::fs::File`、浏览器对象或平台路径暴露给 `db` 和领域模块。跨平台
调用方使用对象安全的 `AsyncStorage`；桌面、内存和包后端还提供同步 `Storage`。平台
实现通过 target 配置隔离。

单次读取在分配返回字节缓冲之前检查预算。Desktop 根据已打开句柄的长度固定分配，
并拒绝读取期间的增长/缩短。Web 文件 metadata 只查询目标 key，目录发现只查询 keys；
纯 IndexedDB 仍由浏览器加载完整单值，但只将预算内的指定范围复制到 WASM。
大资源需由上层分块，不能用单次预算声称任意大 IndexedDB 单值的浏览器堆有界。
项目会话的混合后端只在
IndexedDB 权威 stamp 与 OPFS stamp 一致时从 OPFS 做真实范围读取；多文件原子发布仍完全由
一个 IndexedDB transaction 决定，OPFS 不成为第二个 Catalog 或事务权威。

## 与其它模块的关系

作品 I/O 必须遵守[Editor 权威契约](architecture-contract.md)。编辑器经
ProjectStoreProvider / ProjectSessionPort 调用；Project/db 再使用 Storage / AsyncStorage。
Host 可读取用户选择的外部导入源并提供有界 bytes / source handle，但不能因此直接改项目文件。
个人偏好和可重建缓存走各自端口，禁止藏入作者正文、独立 Undo 或另一套恢复权威。


- `cell_core` 不依赖 `cell_storage`；
- 用户设置持久化由应用适配器写入 `user://`；
- 项目设置、权限策略和资源内容由 `db` 写入 `project://`；
- `db` 负责事务、版本、对象索引和内容寻址，`cell_storage` 只保证单次存储操作契约；
- 网络同步、云存储和账户配额属于上层适配器；
- 权限判定发生在业务入口，不能把文件系统权限当作唯一产品权限。

## 安全与可靠性

- 新内容完全写入并刷新后才能原子切换权威引用；
- 覆盖或删除前解析并验证精确目标；
- 写入失败不能破坏最后一个有效文件；
- 临时文件具有明确所有者和清理策略；
- 只读挂载拒绝所有写操作；
- 路径、单文件大小、总写入量和并发请求具有上限；
- 损坏、空间不足、权限不足、目标不存在和取消分别报告。

## 验证要求

- 内存和桌面后端共享契约测试；
- 原子替换故障注入和旧内容恢复测试；
- 路径遍历、符号链接和只读写入拒绝测试；
- 范围读取、取消和并发读取测试；
- 桌面与 `wasm32` 编译；
- Web 后端在真实 Chrome IndexedDB 环境中验证，不能只报告编译成功。
