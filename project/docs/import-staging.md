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

## 引用式发布

发布内核接收 `{BlobId: length}` 引用并复核暂存 CAS；ChangeSet 与 Undo 保留这些元数据，
不复制数据块。引用必须属于候选 Catalog 的非 `content` 角色并具有一致长度；正文描述仍走
既有 Content / 工作副本路径。该内部能力仅由 Session 编排，领域工具无存储写权限。

- 无分块/保留依赖的发布继续写 journal schema 2；含此类依赖的发布（包括 Undo/Redo）写
  schema 3，旧 schema 2 可继续恢复。
- schema 3 的不可变目标只能是 `.cell/objects/<前两位>/<完整摘要>`，不可删除或改名，
  新导入每块最多 4 MiB、每次最多 4096 个唯一引用；已存在目标必须有相同长度和摘要。
- Undo/Redo 激活已有版本时，日志保留 non-content 块的只读依赖并在恢复/发布前复核；
  不依赖暂存 CAS，不重写已有块。此类依赖最多 100,000 个；旧大块仍按原声明长度逐块验证，
  不套用新导入的 4 MiB 上限。
- Prepared 不安装目标；Applying 先逐块安装并 flush，全部校验后才发布 Content / Head。
  有原子 batch 的后端只将小描述和 Head 放进最后一个 batch；逐文件后端保留原有恢复协议。
- 最终发布前再次核对目标和 Head；安装期间发现外改则保留外改和旧 Head，要求恢复处理。
  Applying 缺块或损坏不会伪装成取消；可重试的部分安装只留下不可变块，不提前推进版本。
- 已提交请求重试及待归档日志恢复均重新验证已安装块；较旧日志不回滚后续 Content。

数据块的内存随最大块大小变化，不随总导入体积累计。校验本协议的新导入块时最多同时保留两个块
的 Rust payload（当前上限约 8 MiB；旧保留块可能更大），另有目录、日志、正文描述和存储后端开销。
既有可变正文仍按原路径聚合，此处不宣称所有项目数据都已流式化；完整发布的峰值
内存与候选图/Undo 贯通测量留待正式候选图接入。

## 接续边界

当前提供暂存/封存与引用式发布内核。候选资源图 preparation 必须消费 Seal，验证 Session/用户/
Head/phase 与对象可达性；不得仅信任 `SealedImport::contains` 的成员查询。
候选身份分配、领域描述校验、多 Blob Revision 和依赖闭包将在下一增量与一次 Head 发布接通。
编辑器端口随完整提交路径接入；Remote 在没有可信上传协议前返回 Unsupported。

Prepared command 的准备仍不写持久状态；显式暂存与发布日志的写入是单独阶段。
大块数据不得再进入 `ProjectWorkingCopy` 或每份 `ProjectChangeSet` 的 Vec。
