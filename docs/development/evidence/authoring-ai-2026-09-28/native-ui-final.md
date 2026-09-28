# Native 最终运行核对

日期：2026-09-28。源码 `e564b5df`，另有本轮检查点测试与格式收尾。
独立包 `dev.cell.cell-editor.qa.a1`，工程 `/private/tmp/cell-ai-qa-stage1.cell`。
所有操作均经桌面工具或正式运行中端点；没有直接改作者 JSON。

## 启动与资源 / 菜单

- 正常 Cmd+Q 关闭旧进程后确认进程已退出，原子更新开发包并冷启动。
- 工具首次按 `.app` 路径启动仍返回 timeoutReached（6.49 秒）；程序实际已运行。
  按 Bundle ID 连接耗时 0.16 秒，立即得到完整 AX 树和真实 AssetView 条目。
  同步初树缓存已通过组件回归；这个外部工具冷启动时序限制仍保留，未冒充首次工具启动成功。
- AssetView 的 New UI.eui 真实条目双击成功打开作品，11 节点层级完整恢复。
- 资源右键出现导入、导出、重命名、删除的 MenuItem；点击重命名进入草稿，Esc 取消，作品名称未改。

## 组件过滤与 AXFrame

父容器固定 loginRoot，依次搜索 TextInput → Label → Button → 清空搜索。
每次获取新鲜 AX 状态后点击实际按钮，各新增恰好一个节点，没有 elementHasNoFrame。
每项随后通过 TitleBar 正式 Undo 还原，最终仍为原 11 节点登录样本。
这条操作与旧包同序列 fresh AX 点击的失败证据对应。

## 预览与保护

- 预览画布可按 AX 观察欢迎标题、说明、账号 / 密码标签、TextInput、登录 Button 和帮助文字。
- 账号框第一次 AX SetValue 立即生效；密码框显示 secure text field，AX 未返回正文。
- 原生密码粘贴使用纯合成测试数据。工具报告等待应用读取剪贴板超时，
  后续真实截图却已显示完整六个遮罩点及光标，AX 仍未导出内容；以实际控件结果记录成功，
  同时保留工具的剪贴板读取确认限制。
- 登录 Button 的语义激活成功并获得焦点；没有扩展 E5 认证 / 注册业务。
- 只读正式作者查询核对：ProjectRevision 33（此前四次创建 / Undo 共八次项目变更），
  document revision 16、dirty=false、11 个节点；账号与密码的作者 text 都仍为空。
  运行输入没有进入作者历史或持久正文。

## 证据边界

桌面截图及 AX 树由本轮工具结果显示；正式查询原始 JSON 在 `/tmp/cell-ai-final-native-query.json`。
MCP 11 节点创建、保存及基础操作见[结构化记录](native-mcp-fixture.json)。
真实 IME 组合、系统密码管理器和移动平台没有据此宣布通过。
