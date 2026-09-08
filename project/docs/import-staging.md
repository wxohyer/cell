# 有界资源导入暂存

`ProjectResourceSession` 拥有显式的 `begin_import` / `stage_import_blob` / `seal_import` /
`cancel_import`。它们暂存数据，不改 Catalog、Project Revision、Content 或 Undo。
领域转换器只应获得这些高层能力；不应获得存储写入或原生路径。

## 当前合同

- `ImportRun` 由创建它的 Session 实例绑定，同项目的另一个 Session/Provider 也不能使用；
  每次调用重新核对当前权限和 principal。Run/Seal 不能由请求 JSON 构造。
- 开始时绑定完整 Head；Revision 或 Head 变化后，暂存/封存失败，取消仍可执行。
- 每块最大 4 MiB，每任务最多 4096 次提交，默认累计 512 MiB；同 Session 最多 8 个活跃任务。
  `&mut Session` 将块写入串行化；累计预算按每次尝试计费，缓存命中和失败重试不返还预算。
  完整 Head 已过期的任务释放活跃名额，旧句柄继续无效。
- 只有验证过 SHA-256 的 CAS 对象才返回 `StagedBlob`。封存重新逐块核对长度和摘要，
  `SealedImport` 仅持有引用和统计，不持有几何/纹理字节；封存后不能继续追加或重复封存。
- `seal_import` 借用 Run，失败后仍可重试或取消，成功后也保留取消凭据。
- `.cell/imports` manifest 保留项目、principal、Head、统计与对象引用，是保守 retention 根。
  重开不恢复可写 Run；未发布的 manifest/CAS 可供诊断，不会成为作者状态或阻止打开。
  当前无删除 GC，取消只使令牌失效并记录状态，不删除可能被其它资源引用的对象。

存储按块验证后复制；IndexedDB 在浏览器中仍需取得整个单值。预算不包含已有后端存储的
驻留内存，也不代表上游解码器已经具备 worker、流式来源解析或 GPU 上传预算。

## 接续边界

本增量提供暂存/封存内核。候选资源图 preparation 必须消费 Seal，验证 Session/用户/
Head/phase 与对象可达性；不得仅信任 `SealedImport::contains` 的成员查询。
候选身份分配、领域描述校验、多 Blob Revision、依赖闭包以及一次 Head 发布在下一增量接通。
编辑器端口随完整提交路径接入；Remote 在没有可信上传协议前返回 Unsupported。

Prepared command 的准备仍不写持久状态；显式暂存与发布日志的写入是单独阶段。
大块数据不得再进入 `ProjectWorkingCopy` 或每份 `ProjectChangeSet` 的 Vec。
