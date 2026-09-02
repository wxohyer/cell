# ADR-0019：拆分项目会话端口并统一远程 Gateway 边界

- 状态：Accepted
- 日期：2026-09-02

## 背景

编辑器已经通过 `ProjectSessionPort` 和 `ProjectStoreProvider` 隔离 Desktop/Web 存储，但仍有四个
问题：会话错误只剩字符串、单一 Port 职责过多、Controller 直接选择平台异步机制、远程 Provider
只有注入接口而没有正式 HTTP 协议与客户端。

## 决策

1. `ProjectSessionPort` 保留为应用持有的单一 Handle，但由四个对象安全子接口组成：
   `ProjectSessionQueryPort`、`ProjectSessionCommandPort`、`ProjectSessionAdapterPort`、
   `ProjectSessionExternalPort`。
2. Session 与 Store 错误分别携带稳定 `ProjectSessionErrorCode`、`ProjectStoreErrorCode`；
   `ProjectControllerOutcome` 通过 `ProjectControllerErrorCode` 向 UI 暴露类型化失败原因。
3. `cell_editor::ProjectTaskHost` 是项目 Future 的唯一宿主接口。Native 在命名后台线程中创建并
   执行 Future，Web 使用 `spawn_local`；两端统一通过 pending gate、完成队列和 `poll` 回到 Controller。
4. 远程项目采用 `HttpRemoteProjectGateway` 和 REST v1；生产只允许 HTTPS，loopback 开发例外。
   Desktop Transport 使用 `ureq`，Web Transport 使用 Fetch，测试使用可注入 Transport。
5. 远程打开和命令响应携带完整 Session State；客户端只在成功响应后原子替换查询缓存。
6. 远程服务未配置时保持显式未接入，不回退成本地路径或伪造成功。

## 后果

- UI 可以根据 Lease Busy、Authentication、Offline、Conflict 等稳定代码选择交互；
- 查询、命令、Adapter 和外部变化可独立演进与测试，而现有调用方仍持有一个 Handle；
- Desktop/Web 执行器不同，但 pending、完成投递和 Controller 消费语义一致，差异被限制在
  ProjectTaskHost；
- 远程服务端需要实现版本、幂等、租约、权限和 Adapter 协商；客户端完成不等于生产服务完成；
- `cell_project` 增加 `url`，Native 增加 `ureq`；Web 使用已有浏览器能力。

## 替代方案

- 把所有平台强制成同一种线程模型：会破坏 Web 单线程和当前 Native 同步存储假设；
- 在 UI 中解析错误文字：本地化和 Provider 文案变化会导致行为不稳定；
- 将远程对象存储伪装为本地文件系统：会泄漏认证、缓存和一致性差异；
- 等待服务端完成后再定义协议：会让客户端、服务端和测试缺少可评审的共同边界。

详细协议见[远程项目 Gateway 与会话协议](../architecture/remote-project-gateway.md)。
