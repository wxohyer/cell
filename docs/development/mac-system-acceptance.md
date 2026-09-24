# Mac 系统验收

日期：2026-09-06。起点 `9eda629`，保留用户对工具链组件的调整。
本页补充[系统改进验收](system-improvement-acceptance.md)，只记录当前可达功能，
不将事务工具栏描述成完整 UI 画布、Blueprint 节点画布或 Scene Viewport。
下文的 Arena Workbench 构建和运行记录是 2026-09-06 的历史验收；三个独立 Workbench 包现已移除。

## 环境与方法

本轮系统未再报告锁屏标志，正式编辑器和三个独立工作台均出现真实渲染画面。
GUI 操作使用 Mac 窗口与系统菜单/对话框，项目位于 `/tmp/cell-mac-acceptance-20260906/`，
用户数据也隔离在该目录；未操作用户实际项目。测试结束保留验收工程用于复验。

修复后的应用通过 `cargo build --locked --bins -p cell_editor -p cell_ui_workbench
-p cell_blueprint_workbench -p cell_scene_workbench` 构建；可执行文件摘要及原始命令日志保留。
应用画面截图原样保存，见[截图清单](evidence/mac-2026-09-06/gui/manifest.json)。

## 实际验证

| 项目 | 观察与结果 |
| --- | --- |
| 正式编辑器 | 原生首帧、UI 资源双击路由、F2 重命名与属性同步、Cmd+C/V 复制、Cmd+X/V 跨目录移动、Cmd+Z 撤销、Cmd+S 保存通过 |
| 窗口布局 | 使用 macOS 窗口 zoom 后，编辑器与 Browser 重新布局；此项不代表多显示器/DPR 切换或完整性能验收 |
| 原生对话框 | Cmd+Shift+N 创建 `MacDialog.cell`，菜单创建 UI 资源并保存；退出后新进程 Cmd+O，经准确工程目录重开，资源仍在 |
| 第二只读窗口 | 写者存在时通过 `CELL_PROJECT_ACCESS=read-only` 打开；目录标记 R，能选择/打开 UI 资源，F2 无重命名入口，保存/创建/剪切/粘贴禁用，复制仍可用 |
| 第二写者 | 同一工程第二个可写进程明确报告已被写租约持有，未取得可写会话 |
| 外改保护 | Scene 有未保存修改时注入外部 Content 变化；保存明确报冲突，Head 与外部 Content 摘要均不变 |
| UI 领域 | 添加、属性、重组层级、删除、保存；修复后 Undo/Redo 数量即时恢复，最终保存 revision 7 / 4 控件 |
| Blueprint 领域 | 添加 BeginPlay/PrintString、连接、移动、删除与保存；修复后 Undo/Redo 同步节点及连线，重开 revision 4 / 2 节点 / 1 连线；收尾补回测试删除并保存为 revision 7 / 2 节点 / 1 连线 |
| Scene 领域 | 创建实体、Transform、渲染资源引用、Prefab 引用实例及保存；重开恢复 dirty 草稿，Undo/Redo 同步中央摘要与属性，最终保存 revision 5 / 2 实体 / 4 组件 / 1 实例 |

只读浏览期间，146 个非租约持久文件摘要不变。第一次比较只排除锁文件，发现存活写者的
lease-heartbeat 更新；原始比较与修正排除项均保留，未将写者心跳误归因为只读写入。
见[只读结果](evidence/mac-2026-09-06/readonly-result.json)及
[外改保护摘要](evidence/mac-2026-09-06/external-conflict.json)。
外改测试后仅恢复本次注入的原始文件字节，保留未保存场景用于重开检查。

原生打开对话框的前两次自动化选择未进入目标工程，均因选中父目录而报告目录必须以 .cell 结尾；
这些尝试不计通过。最终在新进程的 Go To 中输入准确 `.cell` 目录，确认目录后才完成成功重开。

## 本轮发现与修复

1. 应用缺少只读启动入口。新增正式共享 `DesktopProjectStartup`，解析
   `CELL_PROJECT_ACCESS=writable|read-only`，缺省 writable；非法值明确拒绝，不静默变成可写。
   仅作用于启动时的 `CELL_PROJECT_PATH`，不改变菜单/Web 行为，不自动降级写租约冲突。
2. 三个 Arena 的 Undo/Redo 已改变文档，但中央摘要仍显示删除后的数量。第一层修复补齐
   Explorer 操作后的摘要更新；实际窗口复测又发现键盘路径没有 frame action，绑定未应用。
   最终收敛到操作完成时更新摘要并立即应用绑定，回归直接读取真实 Label 文本，覆盖 update/process_frame。
3. Arena 摘要和后续编辑只读取 working_copy，可能遗漏无草稿的已保存正文。
   新增本地可信 `read_domain_document`，复用现有授权、恢复、Blob 完整性、文档及引用校验和预算；
   读取顺序为当前工作副本、保存 Blob、初始文档，无草稿/历史写副作用。
   saved-only/初始 revision=0 与首次编辑前提保持一致，未扩展外部 Remote 协议。

4. Dirty 帧策略的窗口恢复分支只重置时钟，没有请求一帧，可能恢复后继续休眠。
   `f8dbc55` 在 Desktop 单/多窗口与 Web 恢复入口请求一次重绘，仍尊重真实遮挡和挂起。
   先失败后通过的宿主回归覆盖最后一个暂停原因解除。真实隐藏/恢复测试记录
   `Occluded(true)` → `Occluded(false)` → 请求恢复帧 → `present Ok`，见
   [UI 宿主日志](evidence/mac-2026-09-06/ui-host-trace.txt)。
   本轮早期曾出现状态已更新、画面滞后至缩放的现象；早期没有事件日志，
   不将上述源码缺陷冒称为该现象的唯一已确认原因。最终构建无需缩放即可完成 UI 删除/Undo/Redo。

## 自动化验证

- 本轮全库 `cargo test --locked --workspace --all-targets`：98 组，1,202 通过、0 失败，
  1 项原有 release-only 字体实验忽略，见[原始日志](evidence/mac-2026-09-06/workspace-final.txt)。
  该运行包含领域读取/摘要修复；随后最后一层即时绑定修复另跑三个工作台 13 项回归，
  不将 1,202 冒称为所有后续源码的全量重跑。
- 项目/三个工作台/三个领域的 188 项回归通过，严格 Clippy、WASM 检查通过；
  最终 Label 回归先失败后通过，见[失败](evidence/mac-2026-09-06/binding-before.txt)、
  [13 项复测](evidence/mac-2026-09-06/binding-after.txt)。
- 只读启动解析 4 项、正式应用 41 项、共享宿主 4+1 项通过，相关 Clippy/WASM 通过。
- 真实 Chrome 的 6 项项目会话测试通过，含 IndexedDB、迁移、取消与重开，
  见[浏览器日志](evidence/mac-2026-09-06/chrome-session.txt)。
- 宿主恢复修复后 13 项测试、严格 Clippy 和 WASM 检查通过；四个程序最终重新构建，
  见[构建日志](evidence/mac-2026-09-06/host-final-build.txt)及[二进制摘要](evidence/mac-2026-09-06/host-final-binaries.json)。
- 源码提交：`85dd4cb` 为共享只读启动入口，`747f4ce` 为领域读取和三个工作台摘要绑定修复。

## 范围限制

- 原生现有入口的场景组件/Prefab 事务通过，不宣称具备完整视口、骨骼导入 UI、异常 SVG 导入 UI。
  这些 GUI 入口当前不存在，原先笼统的导入视觉门禁应跟随相应产品功能建设；领域异常输入回归仍保留。
- 本轮没有多显示器/DPR 热切换、VoiceOver 全流程、长时间压力或帧时间性能结论。
- Windows 和生产远程 Gateway 不属于本轮 Mac 执行证据。

## 复验交接

最终正式编辑器保留打开 `Native.cell` 的 UI 资源路由画面；三个 Arena 验收进程已退出。
临时工程最终保存 UI revision 7 / 4 控件、Blueprint revision 7 / 2 节点 / 1 连线、
Scene revision 5 / 2 实体 / 4 组件 / 1 Prefab 引用实例。原生对话框测试工程为 `MacDialog.cell`。
Blueprint 收尾时确认新进程不保留上一进程内 Undo 栈，dirty 草稿仍保留；随后通过添加/连接/保存
还原可复验的两节点图。此项不宣称 Undo 历史跨进程持久化。

当前从仓库根目录通过正式 Cell Editor 重开：

```bash
CELL_PROJECT_PATH=/tmp/cell-mac-acceptance-20260906/Native.cell \
CELL_USER_DATA_PATH=/tmp/cell-mac-acceptance-20260906/User \
  cargo run --locked -p cell_editor
```

先退出当前写者再启动另一个可写入口；同时只读复验额外设置 `CELL_PROJECT_ACCESS=read-only`。
截图共 35 张，包含最初失败现象、修复复测、保存重开与最终路由。所有截图为原始图像，
清单 SHA-256 已逐一核对；早期状态滞后的图片不作为通过证据。
