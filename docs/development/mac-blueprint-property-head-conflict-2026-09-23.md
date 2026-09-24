# macOS 蓝图属性回弹：Head 基线误报

2026-09-23。用户在 macOS 蓝图编辑器拖动节点后看到位置回弹，属性输入确认后也恢复旧值。
本次在原工程的独立 Copy-on-Write 副本上用正式 `DesktopProjectSession` 复现并验证，未修改原工程。

## 原因

项目磁盘上的 `.cell/HEAD.json` 是有效的、带缩进的 JSON。会话打开时读取并验证解析后的
Head，再把它重新序列化为紧凑 JSON 求摘要，作为文件观察器的启动基线。
观察器计算的是磁盘**原始字节**摘要，两种合法格式的摘要不同。打开后第一次
`poll_external_changes()` 就返回 `Conflict { paths: [".cell/HEAD.json"] }`；
`prepare_command` 因此返回 `ExternalConflict`，正式蓝图位置/属性命令没有进入执行。
界面的未确认显示最终恢复到旧作者值。

Web 不使用 Desktop 文件观察器，因此同一蓝图在 Web 可编辑。
这与触控板输入或节点移动的局部 Diff 无关；优先修正式命令的基线，而不补偿式改画布。

## 修复

Project Publisher 在原有状态读取中一起返回精确的 Head 存储字节。
Session 保留规范化 Head 摘要给授权资源读取，并在瞬态发布回执里另外记录原始字节摘要。
Desktop 观察器初始化时只用后者绑定磁盘文件；正常发布的 Head 仍使用已发布的精确新图像。
该改动不迁移项目格式，不跳过授权、Head/关系验证或后续外改检查，也没有为 Web 命令增加
一次 IndexedDB 读取。

## 验证

- 原工程副本在修复前：`poll_external_changes = Conflict(.cell/HEAD.json)`；
  `prepare_command = ExternalConflict`。该副本不含新增的 `Content/.DS_Store`。
- 修复后：同一副本 `poll_external_changes = Unchanged`，正式蓝图节点移动连续两次
  `prepare = Ok`、`result = Applied`，重开后再次可编辑。
- 新回归用格式化 Head 创建真实 Desktop 项目，检查打开时 `Unchanged`、编辑 `Applied`，
  并确认打开后再改动 Head 原始字节仍被报告为外部变化。
- macOS 测试窗口打开同一副本，节点拖动后位置保持，文本属性修改、保存及关闭重开后值保持；
  Web 本地 `127.0.0.1:8080` 打开独立测试项目，布尔节点属性从 true 切为 false，画布与
  Inspector 同步更新。原工程未修改。自动测试和构建结果见本次交付说明。

随后对大工程属性提交的分段分析及交互优化见
[Blueprint 属性提交响应](../../app/cell_editor/docs/blueprint-property-latency.md)。
