# 编辑能力与 AI 接入验收

日期：2026-09-28。主功能已实施，源码与阶段提交完成；平台运行与限制在本文分别记录。

范围见[已批准计划](editor-authoring-ai-access-implementation-plan-2026-09-28.md)，
中文阶段提交及原始日志见[实施记录](editor-authoring-ai-access-progress-2026-09-28.md)。
E5 的业务绑定、实际认证和注册服务未纳入。

## 已验证的工作流

| 工作流 | 证据 | 当前结果 |
| --- | --- | --- |
| 多域项目 SaveAll、已关闭文档、失败隔离、保存重开 | Project 默认 / feature 测试及应用保存集成 | 通过；保存和检查点已区分。 |
| 连续确认、Busy 候选、取消、聚焦字段重置 | Inspector 回归及实际 Native Cmd+S | 通过；未自动替换原基线或重放未知结果。 |
| 类型化配置、共同多选属性、来源 / 重置 | GUI 与 headless Diff 等价、一次 Undo、保存重开 | 通过。 |
| 密码、常用视觉字段、主题与有限字重 | EUI / 前端回归、Native / Web 操作 | 通过；Native / Web 真正粘贴与遮罩已核对。 |
| 搜索 TextInput → Label → Button → 空搜索 | 正式 Canvas 回归与最新 Web 四次鼠标单击 | 通过；最新 Native / Web 新鲜目标都已激活。 |
| MCP 查询、prepare / review / apply、历史、保存 | 实际运行中 Native 端点与 stdio 客户端 | 通过；大于 8 KiB 的完整作者结果已核对。 |
| 完整预览来源、几何、保护与基础操作 | 真实 Native 11 节点项目、GUI / MCP 共享 runtime 回归 | 通过；Native AX 基础代理及 Web 剪贴板已复验。 |

### Native 与 MCP

独立工程 `/private/tmp/cell-ai-qa-stage1.cell` 使用正式项目、文档及命令入口生成。
GUI 确认属性后保持输入焦点执行 Cmd+S，并只读核对磁盘；冷重开保留值。
实际 stdio MCP 客户端协商 17 个工具，执行原版本查询、Diff 审阅、属性应用、
Undo / Redo / SaveAll，以及预览输入。

进一步使用同一运行实例创建 11 节点登录样本，保存后 ProjectRevision 25、
document revision 16、dirty=false。账号输入和选择、密码输入、Button 激活、Label 滚动
不改变作者版本或历史；敏感运行输入不进入观察结果。完整记录见
[MCP 结构化证据](evidence/authoring-ai-2026-09-28/native-mcp-fixture.json)和
[样本说明](evidence/authoring-ai-2026-09-28/native-mcp-fixture-summary.md)。

最新原生包已构建。用户解锁后完成资源打开、菜单重命名 / 取消、新鲜 AX 搜索创建、
11 节点冷重开、账号第一次 AX 输入、secure 密码遮罩与登录 Button 基础激活。
见[Native 最终运行核对](evidence/authoring-ai-2026-09-28/native-ui-final.md)。
工具冷启动时序和读取剪贴板确认超时仍单列；后续真实控件状态已核对，不隐藏工具错误。

### Web

独立 origin `http://127.0.0.1:18882/` 创建 QA 项目，经 GUI 配置尺寸、占位文字、
密码开关、字号及背景，SaveAll 后刷新重开保留同一 ProjectId 和作者内容。
最新包连续筛选四次鼠标单击各新增一个组件，保存后 Revision 15。
截图与版本记录见[Web 实际验收](evidence/editor-authoring-stage8-web-20260928/README.md)。

Web 粘贴问题通过完整 Host 输入回归复现后修复：临时 0×0 布局测量不再清除内层窗口焦点。
最新构建真正粘贴完整合成文本，显示九个遮罩，作者 text 仍为空；再修改字号为 22、保存和
冷重开保留同一工程、六节点、尺寸、密码与背景。单次 clean SaveAll 返回“无变化”，
重开仍为 Revision 17。历史一次 18 / 重开 17 的显示差异未复现，保留原始观察，未编造根因。
独立 Native 与 Chrome Web 核心回归各 1 项真正执行通过，四次空保存的回执、Kernel、Head、
History 与冷重开一致，见[空保存核对](evidence/authoring-ai-2026-09-28/no-op-web.md)。

## 用户验收入口

已构建 `target/dev-app-bundles/Cell Editor.app`，默认打开用户选择的 `wcr.cell`。
VS Code 可选“macOS: Debug Cell Editor (.app)”直接调试同入口。
隔离的 11 节点 Native 样本与独立 Web QA 保留供检查。

## 使用 AI 接入

接口和客户端配置见[本机自动化与 MCP](../../app/cell_editor/docs/automation.md)。
默认同用户只读；作者写入须显式启用，并受当前会话权限、完整影响范围和确切版本约束。
客户端选择当前运行实例，不另开可写会话；Unknown 必须先查询，不得盲目重放。

## 继续后置的范围

- E5：UI 到 Blueprint 业务绑定及真实登录 / 注册逻辑。
- 保存期间继续编辑、自动重基和内存优先生产默认。
- 跨进程重启耐久回执、确切去重、公网服务和远程协作。
- Web 外部 MCP 传输、Windows / Linux 原生辅助桥。
- 系统密码管理器、自动填充、移动软键盘和完整字体 / CJK 字重管理。
- 任意嵌套 Popup / Modal 的透明预览操作；当前明确阻止复杂浮层输入。

## 验证限制

默认与 feature、编译、自动回归、Native 操作、Web 操作和 MCP 实际客户端分别记录。
应用完整默认与 feature 回归的唯一旧测试假设已修正并分别重跑通过；
默认其余 361、feature 其余 379 项通过（各 21 ignored），新 Clipboard 七项通过。
EUI 当前全包 560 通过、1 ignored；workspace --all-targets 与受影响 wasm library 编译通过。
未修改的 `app/cell_editor/src/ui/visual_regression.rs` 仍有原有全库 fmt 差异。
本轮部分 loopback 用例受 PermissionDenied 限制，广泛 wasm --tests 还存在旧 DesktopFs / pollster
调用方错误；受影响 library 与定向 Web 测试的编译结果不冒充这些门禁通过。
