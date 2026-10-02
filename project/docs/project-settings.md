# 项目设置与 Manifest 双向适配

首版支持与验收以新建项目和当前格式为准；旧工程兼容不作承诺，不继续扩展迁移范围。

项目设置仅包含基本信息（名称、作者、描述、作品版本、内置图标）和 `main` 入口。
名称由 Catalog 的 `project_name` 拥有，入口由 Session `entrypoints` 拥有，其他信息由
Catalog `project_metadata` 拥有。`project.json` 是可人工编辑的受控外部镜像，不另立作品权威。
`db::ProjectSettings` 是查询/命令传输值；作品版本 `version` 不等于容器 `format_version`。

## 读取与确认

`ProjectSessionQueryPort::query_project_settings(ProjectSettingsQuery)` 返回当前权威设置、
ProjectRevision、磁盘 Manifest hash、只读状态、是否需要升级以及可选的外改候选。
即使存在 Manifest 外改，查询仍可用；旧 `manifest()` 只用于打开时的稳定身份，不能用于设置表单。

表单 Draft 不写项目；确认时提交
`UpdateProjectSettings { settings, expected_manifest }`。身份、权限、文本预算、内置图标和
main 资源类型/访问权必须全部通过，一次 ChangeSet/Revision 安装元数据及入口，并进入同一 Undo。
Manifest 未知扩展字段以不透明 JSON 往返保留；设置页不解释或修改其业务含义。
`main` 的类型策略继续由组合根注册；其他入口角色不因保存表单而消失。
合法图标为 `cube`、`book`、`simulation`、`presentation`；默认 `cube`。

Publisher 使用仅项目层可调用的受控 Manifest 参数，核对 Manifest 与候选 Catalog/Session
一致，带精确文件前像将 project.json、Catalog、Session、Head 纳入同一原子发布/恢复协议。
普通领域 mutation 仍无权写 project.json。`SetEntrypoint`、删除/恢复入口资源及 Undo/Redo
在已升级工程中也经过同一镜像发布路径。Catalog 中的 `project_manifest_hash` 记录实际接受的
镜像字节；不是第二份作者状态。

## 手工修改与冲突

关闭期间手改在下次打开时通过已接受 hash 识别；运行期间 watcher/查询也能发现。
`RefreshProjectSettings { expected_manifest }` 是显式接收入口，它读取并验证精确磁盘候选，
经同一 Project Command 更新设置。字段校验失败、身份变化、准备之后再次修改文件、其他入口
角色变化均拒绝接收。仅 project.json 的外改可以通过该受控接收通道，其他外改仍需原有处理流程。
刷新不替换 working copies，已有已确认但未保存的领域文档保持不变。
内存优先模式存在尚未正式发布的 EditSeq 时，继续拒绝混用耐久设置命令。

普通 Save 不自动覆盖未接受的外改；UI 必须先明确处理本地表单 Draft，再接收文件候选。
Native 的显式 `reload_external_changes` 对单个 Manifest 外改调用此通道；Web 使用相同查询和命令。
准确发布回执更新 watcher，不能把未接受的文件直接标为已同步。

## 兼容与升级

旧 project.json 缺少新增字段时仍可读取。新建项目直接初始化 Head epoch 14；已有项目不会
因打开设置或点击普通保存而隐式升级。`requires_upgrade` 为真时，需要明确执行
`UpgradeProjectSettings`：复用现有领域格式迁移的备份、Checkpoint、屏障和故障恢复，备份
原 Manifest 与历史，以当前 Session 入口规范化旧镜像，既有历史按现有迁移约定归档并清空。
该格式升级包含屏障和最终发布两个 generation，后续普通设置保存只推进一次。

迁移 intent schema 12 和 Head epoch 14 使旧写入者在恢复/写入前拒绝新项目，不能宣称旧程序
仍可安全写入。未升级项目保留原本的入口命令语义；新的完整设置/镜像协议须先升级。
Remote 查询和设置写命令在服务端协议未接入前明确 Unsupported。

## 验证入口

- `db` 的 `project_settings` 测试：旧 Manifest 默认兼容、输入预算和图标白名单。
- `cell_project` 的 `settings` 测试：原子设置/main、拒绝非法入口、Undo/Redo、精确外改接收、
  保留 dirty 正文、显式格式屏障和每个发布写入边界的故障恢复。
- `project/tests/project_settings.rs`：真实 Desktop 保存、关闭、外部手改、重新打开、刷新及只读拒绝。
- `project/tests/web_project_settings.rs`：浏览器端同一命令、Manifest 镜像与关闭重开。

本次运行结果见[首版证据](../../docs/development/evidence/project-settings-v1-2026-10-02/README.md)。
Chrome 命令测试不等于 Web 设置页的手工交互验收。
