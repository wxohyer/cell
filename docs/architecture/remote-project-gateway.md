# 远程项目 Gateway 与会话协议

> 状态：客户端契约与 HTTP 实现已完成；尚未绑定生产服务、账户系统或部署地址。

远程项目通过 `RemoteProjectStoreProvider -> RemoteProjectGateway -> ProjectSessionHandle`
接入现有编辑器。应用、Explorer 和领域编辑器不会看到 URL、Bearer Token、远程数据库表、
对象存储 Key 或 HTTP 类型。

## 分层

```text
cell_editor
  -> ProjectStoreProvider
      -> RemoteProjectStoreProvider
          -> HttpRemoteProjectGateway
              -> RemoteHttpTransport
                  -> HTTPS / loopback HTTP
  -> ProjectSessionHandle
      -> ProjectSessionQueryPort
      -> ProjectSessionCommandPort
      -> ProjectSessionAdapterPort
      -> ProjectSessionExternalPort
```

`HttpRemoteProjectGateway` 在 Desktop 使用 `ureq`，在 Web 使用 Browser Fetch。测试可以注入
`RemoteHttpTransport`，不启动真实服务器即可验证请求路径、协议序列化、错误映射和 Session
缓存更新。Desktop HTTP Future 由 `ProjectTaskHost` 后台线程承载，不阻塞 EUI 事件循环。

## 安全约束

- 生产地址必须使用 HTTPS；仅 `localhost`、`127.0.0.1`、`::1` 允许 HTTP；
- Bearer Token 只保存在 `HttpRemoteProjectConfig`/Transport，不进入 ProjectCommand、日志或
  Project Snapshot；
- Native 使用涵盖正文的全局请求超时；Web 的 AbortController 生命周期覆盖 Fetch 和正文流读取，Future 丢弃时取消并清理计时器；超时映射为 Offline；
- 默认请求正文上限 2 MiB、响应 8 MiB，可通过 with_body_limits 设置；Web 逐块检查后再累积正文，Native 使用受限读取；
- Native 当前为后台线程中的阻塞调用，丢弃 Future 不能中断已经开始的阻塞读取；依靠全局超时退出。未知结果的写请求不自动重试；
- Web 服务端必须配置允许应用 Origin、`Authorization`/`Content-Type` Header 和所需方法的 CORS；
- 路径参数按 UTF-8 百分号编码，远程 ID 不能直接拼接成文件路径；
- 客户端请求携带 `schema_version`，不支持的版本必须显式返回 Unsupported；
- 创建、打开和命令请求携带客户端 Request/Command ID，服务端应以它作为幂等键。

## REST v1

当前 `REMOTE_PROJECT_API_VERSION = 1`。响应成功使用 JSON；无正文删除可以返回任意 2xx。

| 方法 | 路径 | 请求/响应 |
| --- | --- | --- |
| GET | `/v1/projects` | `RemoteProjectListResponse` |
| POST | `/v1/projects` | `RemoteCreateProjectRequest` → `RemoteOpenSessionResponse` |
| POST | `/v1/projects/{remote_id}/sessions` | `RemoteOpenSessionRequest` → `RemoteOpenSessionResponse` |
| DELETE | `/v1/projects/{remote_id}` | 删除远程项目 |
| GET | `/v1/projects/by-id/{project_id}/user-state/{key}` | `RemoteUserStateResponse` |
| PUT | `/v1/projects/by-id/{project_id}/user-state/{key}` | `RemoteUserStateRequest` |
| POST | `/v1/sessions/{session_id}/commands` | `RemoteCommandRequest` → `RemoteCommandResponse` |
| POST | `/v1/sessions/{session_id}/reload` | `RemoteEmptyRequest` → `RemoteStateResponse` |

打开响应包含 Manifest 和完整 `RemoteSessionState`。命令响应同时返回
`ProjectCommandResult` 和新的完整状态，使客户端只有在一次成功响应后才切换 Explorer、History
和 Catalog 缓存。服务端执行领域命令时应校验 `adapter_domains`，不能假定客户端注册即代表服务端
已经具备相同 Adapter。

## 错误协议

非 2xx 响应建议使用：

```json
{
  "code": "revision_conflict",
  "message": "expected revision 7, current revision 8"
}
```

稳定 Wire Code 包括：

- `invalid_request`、`not_found`、`already_exists`；
- `authentication_required`、`permission_denied`；
- `busy`、`lease_busy`、`revision_conflict`、`external_conflict`；
- `offline`、`unsupported`、`recovery_required`、`faulted_session`。

未知错误码按 Transport 处理；502–504 按 Offline 处理。UI 使用
`ProjectControllerErrorCode::{Command, Session, Store}`，不得解析本地化错误字符串决定交互。

## 服务端最低要求

生产服务接入前必须补齐：

- Request/Command ID 幂等表；
- Session 过期与显式关闭；
- 服务端 ProjectRevision、单写者或协作租约；
- Blueprint/UI/Scene Adapter 版本协商；
- 权限 Principal 与审计；
- 大文件上传协议、配额、离线重试和冲突恢复；
- 对上述 REST v1 的契约测试。

未配置服务端不影响 Desktop 与 Web 本地 Provider。当前完成的是可运行客户端和正式协议，不代表
生产远程服务已经部署或通过端到端验收。
