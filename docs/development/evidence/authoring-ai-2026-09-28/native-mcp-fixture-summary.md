# Native MCP 登录界面样本

日期：2026-09-28。工作区 HEAD：`eba299af`，含当时未提交的 AI 接入与预览改动。
[结构化证据](native-mcp-fixture.json)包含运行实例、原始基线、命令 ID、版本推进、Diff 审查摘要、
完整来源层级和几何结果；不包含 attach grant、凭据或测试输入正文。

## 实际执行范围

- 指定原生实例 `25414857-d698-4a83-beac-3cfed62557e2`。
- 仅操作临时项目 `/private/tmp/cell-ai-qa-stage1.cell`，未访问或修改 `wcr.cell`。
- 原 project revision `13`、document revision `5`，起点为 OverlayPanel 与已有密码 TextInput。
- 真实 stdio MCP 客户端连接运行中 Host；每次修改经 query → 原版本 prepare → 审查完整 review
  的 affected asset 和目标 document → 原 opaque apply → 确定回执。
- 使用正式 create、reparent、批量属性和 typed Slot；未直接写作品 JSON 文件，未增加 E5 业务绑定。

## 保存后的界面

11 个来源节点：根 OverlayPanel、居中 VBox 卡片、标题、副标题、账号标签、账号输入、密码标签、
原密码输入、登录 Button、HBox 页脚、帮助 Label。卡片 420×440 logical px；viewport 为 824×531。
原密码节点身份保留，已有 password/placeholder/18px/600 配置保留。

正式 SaveAll 成功；保存后 project revision `25`、document revision `16`、dirty=false。
预览中 11 个 source 与作者节点一一对应，完整父子关系一致，全部可见，正尺寸 bounds 均在 clip 内。
用户名/密码只是基础运行控件；登录按钮不执行认证或 Blueprint 事件。

## 运行输入验证

- Label 显示正确文字、正式语义角色 Text，ScrollIntoView 可调用。
- 普通 TextInput：Focus、SetValue、UTF-8 字节索引 selection。
- 密码 TextInput：SetValue，观察结果无 value/selection，随机测试正文未导出或记录。
- 登录 Button：Activate。
- 敏感输入变化后旧 lease 以 stale_observation 拒绝。
- 上述动作后 project/document revision 均不变，dirty=false。

动作确认后下一个渲染帧可能继续发布几何/焦点，曾使上一动作返回的 lease 失效。
后续每步先重新 observe，再基于新 lease 操作通过；没有降低租约检查或重放作者命令。

## 待主代理完成的验收

本次没有操作 GUI，也没有进行截图或视觉验收。未重启原生应用以免影响正在进行的编译修正。
样本已保留在 Preview；最新开发包重开保存值、AX 与 Native/Web 视觉核验由主代理分别记录。
脚本与诊断过程位于 `/tmp/cell-ai-native-login-{fixture,runtime}.py` 和对应 `.log`。
