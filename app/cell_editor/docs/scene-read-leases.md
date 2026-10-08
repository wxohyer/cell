# Scene 读取租约与访问模式

## 发布版本不是作者版本

内存作者编辑可以保持同一 Published revision，却拥有新的完整作者游标。
`SceneSnapshotLoaded` 不能仅凭发布版本相同就把新的 Author 快照当成旧 Head 回执。

有完整 `SceneSourceProvenance::Author.author_cursor` 的回执，在安装前查询当前绑定
Session 的 capability-neutral `author_cursor()`，比较完整游标，包括编辑会话身份。
匹配后仍经过既有请求 generation、Project、Scene 和发布版本检查，再安装快照、
更新缓存及清除刷新错误。检查不物化作者正文、不计算内容摘要、不改变事务或历史。

游标已改变时保留最后有效画面，重新请求作者读取，并暂停旧画面的作者输入租约。
查询失败保留画面、记录实际错误，不把失败当作成功安装，也不重放作者命令。
没有完整作者游标的回执不能仅凭相同 Published revision 替换已保留的会话作者视图。
读取任务自身的取消、预算和 Busy 重试继续使用既有 Scene reader 合同。

本边界不改 Scene 的运行语义，也不把 Widget 或视图 generation 变成作品 Revision。

## 只读重开不能复用可写句柄

Native Session registry 的同路径复用必须满足请求访问模式与现有会话模式一致。
Writable 与 ReadOnly 任一方向不匹配都明确拒绝，不将旧句柄伪装成另一访问模式。
拒绝不得替换现有实例、释放其租约或丢弃已确认但未发布的修改。

同模式的重开继续复用原来源；完全发布后的来源退休与租约释放仍遵守既有 Core 证明。
需要切换访问模式时，调用方必须先处理原来源的生命周期，不能隐式 SaveAll 或清空
恢复状态来绕过拒绝。设置面板仍根据实际 Session 权限禁用作者操作。

## 回归与范围

`scene_source_lease_tests` 覆盖相同发布版本的新作者回执成功安装、过期完整游标不能
覆盖有效画面，以及无作者游标回执不能覆盖保留视图。读取成功与拒绝均不改变作者历史。
registry 回归覆盖双向访问模式拒绝、同模式实例复用和未发布来源保留。

这些回归是无 GPU 的来源及会话边界验证，不是整个 App、真实窗口、Native/Web
交互或保存重开的统一验收。显示/运行格式迁移、默认内存作者接入、Agent 审阅计划
协议和 Scene scalar 完整来源回显仍是独立后续工作。
