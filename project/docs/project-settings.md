# 项目设置与 Manifest 双向适配

仅支持当前格式的新工程；旧工程读取、升级和转换已删除。

项目设置仅包含基本信息（名称、作者、描述、作品版本、内置图标）和 `main` 入口。
名称由 Catalog 的 `project_name` 拥有，入口由 Session `entrypoints` 拥有，其他信息由
Catalog `project_metadata` 拥有。`project.json` 是可人工编辑的受控外部镜像，不另立作品权威。
`db::ProjectSettings` 是查询/命令传输值；作品版本 `version` 不等于容器 `format_version`。

## 读取与确认

`ProjectSessionQueryPort::query_project_settings(ProjectSettingsQuery)` 返回当前权威设置、
ProjectRevision、磁盘 Manifest hash、只读状态以及可选的外改候选。
即使存在 Manifest 外改，查询仍可用；旧 `manifest()` 只用于打开时的稳定身份，不能用于设置表单。

表单 Draft 不写项目；确认时提交
`UpdateProjectSettings { settings, expected_manifest }`。身份、权限、文本预算、内置图标和
main 资源类型/访问权必须全部通过，一次 ChangeSet/Revision 安装元数据及入口，并进入同一 Undo。
Manifest 未知扩展字段以不透明 JSON 往返保留；设置页不解释或修改其业务含义。
`main` 的类型策略由组合根注册；其他入口角色不因保存表单而消失。
每个作者候选重新核对全部已声明角色，当前主入口在政策收紧后不合法时，无关编辑也不能
绕过政策。明确清空或改为合法入口仍可修复。尚未声明且未变化的角色由宿主注册阶段处理，
不会为了打开、权限 bootstrap 或外改检查猜测领域类型。
合法图标为 `cube`、`book`、`simulation`、`presentation`；默认 `cube`。

Publisher 使用仅项目层可调用的受控 Manifest 参数，核对 Manifest 与候选 Catalog/Session
一致，带精确文件前像将 project.json、Catalog、Session、Head 纳入同一原子发布/恢复协议。
普通领域 mutation 仍无权写 project.json。`SetEntrypoint`、删除/恢复入口资源及 Undo/Redo
经过同一镜像发布路径。Catalog 中的 `project_manifest_hash` 记录实际接受的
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

## 格式身份

Manifest 必填新基线标识，`format_version` 固定为 1。
ProjectSettingsView 不提供升级标志，Project Command 不提供格式升级命令。
新建直接发布当前 Head/Catalog/Session；已有旧格式在任何写租约或恢复前明确拒绝。
Remote 查询和设置写命令在服务端能力未接入前明确 Unsupported。

## 验证入口

- `db` 的 `project_settings` 测试：当前 Manifest 基线拒旧、输入预算和图标白名单。
- `cell_project` 的 `settings` 测试：原子设置/main、拒绝非法入口、Undo/Redo、精确外改接收、
  保留 dirty 正文、每个发布写入边界的故障恢复。
- `project/tests/project_settings.rs`：真实 Desktop 保存、关闭、外部手改、重新打开、刷新及只读拒绝。
- `project/tests/web_project_settings.rs`：浏览器端同一命令、Manifest 镜像与关闭重开。

历史首版结果见[首版证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/project-settings-v1-2026-10-02/README.md)。
Chrome 命令测试不等于 Web 设置页的手工交互验收。
