# ADR-0037：工程创建按原 plan 正式恢复

- 状态：Accepted，用户于2026-10-27明确要求继续R3-B，收口creation正式恢复与原plan续接；实现与验收分阶段登记。
- 日期：2026-10-27
- 范围：单一新格式下的Create原结果恢复；不承担旧格式转换、creation重发、结果expiry、界面刷新或Preview优化。

## 决策与身份

恢复是独立的`ProjectLifecycleCommand::RecoverCreation`，沿原Host授权、Provider、writer guard和ProjectSession；GUI、CLI和Agent不另建创建/持久化路径。能力为`project.lifecycle.recover_creation`。请求中的context是可传输但不可信的定位提示，不是writer capability或Applied证明。

旧Create的Lifecycle command_id仅作Host correlation，Kernel initialization publication另有原CID。Recover envelope绑定context内的原publication CID；实际plan内容、项目、operation、source/intent/final摘要及generation必须逐项与实际存储核对，不能假定旧两个CID相同。恢复不调用Create、template factory或populate，不重新分配原Project/Asset/Revision/Image/Entry及plan身份；既有Session装配的临时nonce不作为新作品身份。

## 原plan验证与续接

只在原publication plan和全部不可变对象存在、身份/hash/length/codec及领域/闭包验证通过后，按Source(None)、Intent、Final原字节续接或确认。缺plan不能根据hint重建；foreign或advanced/later HEAD不得倒写、回退或据缓存ProjectId声称恢复成功。

Source无HEAD时，私有只读HEAD overlay仅用于验证原候选，其他对象仍真实读取；它不证明HEAD已经发布。单次显式Recover拥有有限总预算，验证和原plan确认共用余额；不复活跨进程已丢失的旧作业额度。确认后消费已验证Loaded与剩余额度，复核同guard和exact Final再装配原Session，不重复普通open去完成foreign Intent。

## Native位置与租约

新的原Create在staging内、initialization publication之前写并同步有界provider位置记录：`.cell/creation-location.json`。closed DTO为`format=cell-native-creation-location`、`version=1`、`project`、规范原`target`与`retained_origin`，上限16KiB。它只约束原Provider目的地，不替代publication/领域证明或Host权限；上下文不能借同父目录改投另一个.cell。

位置记录与实际bootstrap、原plan、完整资源及路径必须一致；缺记录保留现场并拒绝，不为旧失败context补猜记录或重发Create。原目录和目标同时存在、foreign目标占用或身份不清时，不覆盖也不删除。初始尚无候选的AlreadyExists与已有完整候选后late目标占用分开：后者保留staging并带原恢复context。

恢复需真实租约。跨no-overwrite rename暂停并join原heartbeat，但不移除原owner记录；同lease ID随目录移动，按实际source/target及完整owner身份重绑路径并恢复heartbeat。rename不确定、parent sync失败和重启失败均保材料；不能先释放租约再rename，也不能用root.exists或unpublished目录存在代替恢复权限。

## Web通知与索引

数据库仅接受原project的规范映射，按真实Web lease和同一Core原plan验证。通知API成功仅证明浏览器接受派发，不等于其它Tab已处理的持久ACK；index需全局索引锁内复核、实际transaction completion与readback。

index是导航投影；初Create与Catalog的created_at可不同，恢复保留已有导航时间，缺记录才取已验证Catalog时间。project、canonical database和原plan/实际名称仍严格校验，不能覆盖foreign导入映射。

有live Session时保Busy及原context，不开第二writer、不独立重ACK或替换已接受状态。幂等恢复以正常释放成功Session后同context再请求验证；后续HEAD已推进则保冲突和材料，不回滚当前作品。

## 阶段与退出

明确区分HeadPublication、WorkspaceStagingSync、WorkspaceRename、WorkspaceParentSync、BrowserNotification、BrowserIndex及Open。Unknown保原context；已确认发布但未打开保持CreatedNeedsOpen，下一步打开原记录或恢复原阶段，绝不重新Create。

先共享合同与Provider接口，再Native/Web独立接线及Host薄消费者。测试分Native真实文件、真实Chrome IDB、Host/CLI及必要实际界面；重复恢复、字段/路径篡改、foreign/双目录/缺块、权限与lease必须保原资料。源码、测试、运行和视觉各自登记，不以SourceReady/编译代验收。

实际进展见[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)和[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
