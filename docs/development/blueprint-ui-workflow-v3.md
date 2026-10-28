# 普通蓝图界面闭环第三版

起始基线：`bd2618ae6eab97c2d4c16d78458dafd68a8c9496`，2026-10-29。
接续[节点第一版](blueprint-node-editing-v1.md)与[连线第二版](blueprint-wire-editing-v2.md)，
设计边界见 [ADR-0047](../adr/0047-blueprint-ui-availability-and-search.md)。

## 范围

补齐空白画布右键搜索添加节点、真实操作能力展示和清晰失败提示，复用前两版的
正式 Project Command、Undo/Redo 与保存冷恢复。右键点击与拖动平移区分，节点搜索
按打开处文档位置创建；键盘与文字输入只作用于浮层，取消和过期菜单零作者变更。

能力来自正式 ProjectSession 查询，按来源异步缓存；只读、权限、Busy、未加载、
来源变化和未支持操作显示明确原因。失败反馈保留此前成功编辑，不盲目重试作者命令。
本版不扩大属性、图组织、复制粘贴、函数库、Shared 或内嵌行为的持久 producer。

## 验收状态

独立自动测试为 GPT-6.1 Sol 轻度，ComputerUse 为 Terra 高。
全部运行生成物统一位于 `/Volumes/App/codex/blueprint-ui-v3-2026-10-29`，
构建缓存复用 `/Volumes/App/codex/cell-runtime/native-target`。

本轮同时将既有 checkout `target` 缓存完整迁至
`/Volumes/App/codex/cell/checkout-target`，保留原 `/Volumes/App/Cell/target` 软链接；
未删除或合并原缓存，旧配方和已有产物路径继续有效。

完整基础流程验收从正式默认 Provider 的新项目、新蓝图开始：右键搜索中英文节点、
键盘确认、按冻结位置添加；移动、Flow/数据连线、两种替换、Option/Control 断开、
Undo/Redo、保存、正常退出冷重开、继续编辑并再次保存。另覆盖只读、未知能力、
失败提示、取消、外点关闭、切图和旧来源拒绝，保留 Node/Pin 身份和精确图结果。

前两版已经 exact 确认的函数包 retained 与颜色弹窗旧失败保留明确排除记录，
不将本版范围通过称为全工作区全量通过；Native 和 Web 平台结果分别列出。

### 已通过的自动化

- 默认生产 `cell_editor --lib reference_ui_v3`：11/11 通过，日志
  `host-v3-feedback-final.log`。真实默认 Product Provider 创建 Reference 项目，核对
  有效 producer、异步能力查询不写入作者、idle HostWaker、只读/Busy、切图及同项目
  重开后的新来源资格。UI 从右键中英文搜索、键盘确认开始，冻结创建点，每次一个
  cursor，继续连线/替换/断开/历史、SaveAll 双冷开与继续编辑，核精确图和稳定身份。
- 失败回归包含真实异步 Unsupported、同步旧来源拒绝、中文分类提示、确认状态
  保留及下一次成功；普通 Project 错误和带原 origin 的 foreign-graph 迟到错误不贴
  当前蓝图，切回也不缓存错误。失败展示元数据绑定原 context、generation 和 Session
  binding，先资格化再消费原回执，不因自身失效处理丢提示，也不重试作者写入。
- 前端节点搜索窄回归 8/8 通过（`frontend-search-tests.log`）。除焦点、输入、
  取消、鼠标捕获、Tab/箭头、滚轮、几何及能力退役外，新增真实 UiScene Portal
  composition 的特征色几何验证，覆盖 Light 主题提前传入隐藏 Popup 和大写查询
  不反复重建聚焦 Button。首稿 Portal 绘制入口为空的问题已修，不能用仅输入命中
  代替实际绘制。
- 完整前端库：304 通过、0 失败、2 个既有 ignored，显式排除原基线已确认的颜色
  弹窗旧失败 1 项（`frontend-lib.log`）。没有降低旧断言。

失败 scope 最终二进制中的 V1 节点 5/5、V2 连线 6/6 再验证通过，日志分别为
`node-v1-feedback-final.log`、`wire-v2-feedback-final.log`。初候选最终 wasm check
通过（`wasm-check-final.log`），Native 实际发现的粘贴问题及修后验证见下节。

### 能力与失败呈现边界

能力结果按完整 context、cursor、binding generation、访问事实和退休 epoch 缓存。
独立只读队列有正式 wakeup、有限重试和终态错误，quiet 回执只更新操作展示；关闭、
重开、权限或作者来源变化会退役旧投影。正式 Host 在构造和重绑定立即安装未知投影，
不能以独立 View 的兼容默认状态误开第一帧操作。

画布、Palette、Inspector、组织菜单和全局基本编辑命令按对应实际操作状态投影；
项目 SaveAll/Undo/Redo 使用项目级能力，Copy/SelectAll 的只读用途保留。属性和声明
等尚未接入的写入口明确禁用，本版不为了 UI 可点扩大 producer。

中文条幅仅接受实际蓝图操作的原始失败展示元数据，当前 binding 和图 owner 必须
匹配；普通 Project、读取 Busy、其它图或已退休会话的失败不改写成当前蓝图错误。

### Native 发现的粘贴同步问题

首包实际右键搜索可见、焦点正确，但粘贴“分支”后输入框更新而候选没有立即过滤，
必须再敲一次键才更新，故未将该项计通过。原处理只在 Bubble 同步，标准 TextInput
可能消费 Clipboard 编辑，不经过 Bubble。

现统一从实际 TextInput 文字规范化 `sync_query`：正式 ValueChanged、Clipboard
祖先通知、Widget 更新以及确认前均复用此路径；同值通知不重建按钮，Activated 在
同步后按稳定按钮 ID 解析，旧列表事件不能套用新索引。单帧 Paste→Enter 不使用旧
候选。该修改不增加新的作品修改入口。

修后前端窄测试 10/10、完整库 306 通过/0 失败（2 个既有 ignored、显式跳过已确认
的旧颜色失败 1 项），日志为 `frontend-search-clipboard-tests.log`、
`frontend-lib-clipboard.log`。测试使用真实异步 Clipboard 请求/完成，核对不补按键
立即过滤；AX SetValue、IME preedit→commit 和单帧 Paste+Enter 也经正式路径。

真实 Host 完整流程的中文输入改用 Clipboard Command 后精确回归 1/1 通过，仍接
连线、历史和双冷开（`host-clipboard-e2e-final.log`）。未重跑没有变化的领域和节点
功能。修后 wasm 和 Native 包按最新源码复验，结果如下。

### Native 验收包

官方脚本构建独立 `apps/Cell Editor.app`，Bundle ID
`dev.cell.blueprint.uiv3.20261029`。首包主程序 SHA-256 为
`5500e533ba8c78e21d2797ce74ba5b1d16c74b74b0e5a81517779ae7ffc329a8`。
首包已实际验证右键搜索、键盘创建、Backspace 不删作者节点、滚轮不平移画布、
节点原菜单、Palette、移动、执行流/数据连线与替换、Option/Control 断开和 Undo；
不兼容释放仍保留原图，并显示“无法连接：请选择方向相反且类型兼容的引脚”。
首包正常退出后才执行正式更新，不把粘贴 workaround 当作通过。

粘贴修复包主程序 SHA-256 为
`1cb40b1db506034539efc2592d8e06fb6d8b0362d4197431eb0bf0dd172614ee`，包含 helper
的 strict codesign 验证通过。该包首次实际冷开为 Clean、6 节点/2 线；直接中文粘贴
立即出现相关候选，Enter 一次按右键打开处创建，Backspace 只改搜索文字。
Option 断开、Undo、保存及正常退出后，正式只读 Startup 冷开仍为 7 节点/2 线；
添加、组织、保存等禁用，屏幕显示“当前项目只读，无法修改蓝图”，尝试拖动和断开
不改变可见图。随后切回正式可写 Startup 冷开，继续右键粘贴添加并保存至 Clean，
最终项目 `BlueprintV3QA.cell` 为 8 节点、2 线，进程正常退出。

关键证据为 `final-search.png`、`readonly.png`、`final-cold.png`、
`final-continued-saved.png`。可写状态下不支持的属性、组织已禁用，实际粘贴尝试
显示“粘贴不可用：当前项目暂不支持此操作”（`final-unsupported-paste.png`）。
界面截图证明所见状态，身份字节及取消零写入由上述自动测试核对。

本轮 Native 右键拖动未能实测：当前 ComputerUse App.drag 接口无 Secondary button
参数，不绕工具合成其它事件；对应自动回归已通过。Native Busy、小窗口边缘和
旧 V1/V2 项目实开未完成，不扩称为通过；只读和可写 Unsupported 已按实际结果记录。

### 可见能力摘要收尾

Native 发现可写时的“暂不可用：属性、组织”仅在 AX Help，屏幕的属性标签只显示
“只读”，不足以解释原因。现让实际渲染与 `operation_status_text` 使用同一文本：
一般及部分能力摘要显示中性提示，真实操作失败仍优先使用错误样式。沿用现有底部
区域，不改变布局、相机或作品模型。真实 UiScene 屏幕 band 的 mesh/glyph 回归及
错误优先/清除恢复窄测试 11/11 通过，完整前端库最终 307 通过、0 失败、2 个既有
ignored，显式排除旧颜色失败 1 项（`frontend-search-summary-tests.log`、
`frontend-lib-summary.log`）。最新 wasm check 通过，6.81 秒，日志
`wasm-check-summary-final.log`。Host API、作者逻辑和领域未变，沿用上述语义证据，
不重复扩大执行范围。

最终候选主程序 SHA-256 为
`56c18b6504071549c53780eacbe7497c5814d88c837f4e938729112b3801e600`，包含 helper 的
严格签名检查通过。可写冷开 8 节点/2 线、Clean，选布尔节点时可见能力摘要与
Inspector 只读字段同时呈现（`third-visible-capabilities.png`）。右键搜索打开、Esc
关闭后仍 8 节点/2 线、Clean；Cmd+Q 正常退出，按精确包路径检查没有残留进程。

### 最终验收汇总

| 门禁 | 结果 |
| --- | --- |
| 第三版正式能力/失败/完整流程 | 11/11 通过 |
| 中文 Clipboard 增强完整 UI 双冷开 | 1/1 通过 |
| 第一版节点与第二版连线再验证 | 5/5、6/6 通过 |
| 最新前端搜索/绘制/提示窄门 | 11/11 通过 |
| 最新完整前端库 | 307 通过、2 既有 ignored、显式排除已确认颜色旧失败 1 |
| 最新 wasm 编译 | 通过；Web 浏览器实际交互未执行 |
| Native 基础编辑、粘贴即筛选、保存冷开/继续写、只读、未支持可见原因 | 通过，按不同候选的实际源码范围分列于上文 |
| Native 右拖、Busy、小窗口、旧项目实开 | 未执行；不以自动测试替代 Native 结论 |

最终格式、文档链接、依赖边界和差异检查在提交前核对；不将本版通过称为全仓库全量测试通过。
