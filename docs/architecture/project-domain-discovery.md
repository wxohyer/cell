# 领域查询与准备命令

`ProjectSessionQueryPort::query_domain(ProjectDomainQuery)` 是带会话身份的领域发现入口。
底层 `ProjectResourceSession::query_domain` 显式接收 PrincipalContext；当前 Catalog、Explorer
全量快照和低层 SemanticProvider 是可信宿主视图，不可直接包装成未授权的外部接口。

## 查询

ProjectDomainView 包含 ProjectId、AssetId、项目/文档 revision、dirty、read_only、操作 schema
及 SemanticSnapshot。读取顺序为当前 WorkingCopy、保存版本的校验 Blob、无副作用初始文档。
查询不会创建草稿或推进历史。权限拒绝不返回资产名称、路径或文档内容；Scene 的类型化外部
资产引用也检查读取权限，检查活动身份、槽位类型；存在不可见引用时拒绝整个投影，不泄露部分关联元数据。

UI、Blueprint、Scene 与独立 Prefab Definition 各维护操作 schema 和实际 affordance。schema 列出目标引用种类、参数
类型/必需性/枚举、约束说明和可逆性。Blueprint 节点类型来自实际 Registry；未实现的
node_explain 不作为项目写操作公开。状态相关约束仍由准备阶段验证；affordance 不是授权凭证。
read_only 同时反映资源编辑权限、会话模式，以及宿主已观察到的租约/外改写入阻塞。

协议使用 semantic schema 2。limit 为 1..=4096，默认 256。游标绑定项目、资产、主体、版本、
正文摘要、访问模式和查询过滤条件；变更后返回 RevisionConflict，调用方重新查询。
查询正文上限 64 MiB、完整投影 100,000 节点、单响应 2 MiB；大节点无法分页时返回 BudgetExceeded。
内部完整 Diff 不经过公开分页。InvalidTarget、Unsupported、Denied、Conflict、RecoveryRequired
和 BudgetExceeded 有独立错误代码（公共枚举使用 PermissionDenied/RevisionConflict 名称）。

## 完整作者输入

`ProjectSessionQueryPort::read_author_document` 提供 Desktop/Web 共用的只读完整正文入口。
请求必须绑定 ProjectId、AssetId 和 expected_project_revision；返回 ProjectWorkingCopy 与独立
saved_revision。草稿优先，否则读取保存正文或 Adapter 的初始文档，不创建 WorkingCopy。
它复用同一授权、引用校验和 64 MiB 上限，并支持更小的请求/OperationContext 字节预算、取消、
磁盘长度/摘要和前后 Head 校验。Web future 取消或被丢弃后归还会话读取所有权。
调用者若要生成跨资源快照，必须固定每个资源读取的项目版本并在结束时重查 Head。
Remote 当前明确 Unsupported；这不是新的公网全文传输协议。

## 审阅后应用

本地可信编辑器可使用 `DesktopProjectSession::read_domain_document`（资源会话层显式传入
PrincipalContext）获取同一读取路径的作者正文。该入口保留权限、恢复门禁、权威状态摘要、
文档与外部引用校验及 64 MiB 预算，返回独立的 `ProjectWorkingCopy` 值，不创建工作副本或历史。
已保存且无工作副本、以及初始文档的 revision 为 0，与首次语义修改的版本前提一致；现有草稿
使用其 revision/dirty。此入口用于本地 typed Adapter，不扩展 Remote 协议或绕过外部查询分页。

`ProjectSessionCommandPort::prepare_command(command, label, expected_revision)` 返回不可改写的
ProjectPreparedCommand，其 `preview()` 可序列化查看 command_id、版本、影响资产和完整变化。
`apply_prepared(plan)` 消费计划，重查当前权限、租约、Head/状态和 Adapter 注册；不重新执行领域
Action 或重新分配对象身份。修改原始 command 不改变已准备计划。冲突后需要重新查询和准备。
普通 Undo/Redo 经同一会话执行；Checkpoint、格式迁移等专门操作有各自准备契约，不伪装成普通计划。

桌面操作保持写租约，并同步 watcher 的精确发布回执。Web 操作取走会话资源的所有权，
await 期间其它操作返回 Busy；不持有 RefCell 借用。中途丢弃写操作 Future 后标记恢复门禁。

## Remote 扩展契约

REST v1 会话增加以下端点，正文中的领域协议版本为 2：

- `POST v1/sessions/{session}/domain-query`：ProjectDomainQuery → ProjectDomainView。
- `POST v1/sessions/{session}/prepared-commands`：RemotePrepareCommandRequest →
  RemotePrepareCommandResponse（单次令牌、预览、binding）。
- `POST v1/sessions/{session}/prepared-commands/apply`：RemoteApplyPreparedRequest →
  原 RemoteCommandResponse。

binding 是按顺序序列化 `[prepare_request, preview]` 的 SHA-256；它用于核对审阅内容，不是授权签名。
服务端必须将令牌绑定认证主体、会话、完整冻结候选和 Head，设置容量/失效期限，消费一次并在应用时
重新授权。客户端也将计划绑定当前连接 Handle，拒绝跨 Handle 应用；不能只凭 binding 执行任意请求。

客户端传输具有既有请求/响应/时间预算，返回身份/协议/预览不符时拒绝。失败或超时不自动重试写入，
应查询服务端结果。项目未包含生产远端服务，当前证据是可注入协议测试；未部署扩展的 Gateway
明确返回 Unsupported 或端点不存在，不降级为未经审阅的普通命令。
