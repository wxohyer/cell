# UI 快照安装的读取租约

ProjectSession 是唯一作者权威。`UiAuthorSnapshot` 是已授权读取的派生投影；候选、选择、
generation 和等待状态不拥有作者正文、Revision、Undo/Redo 或保存事实。

## 已完成读取与安装资格

`UiTaskEvent::Loaded` 保留原 Session、项目、资源与 UI generation。成功读取、解码并不
代表候选可以安装；消费结果时还要核实当前 Published 基线和原作者游标。同 ProjectId 的
另一个 Session 不可替代原来源，退役 generation 的回执也不能清除新读取的 pending。

最后一次只读资格检查遇到 Busy 时，保留同一个 `Arc<UiAuthorSnapshot>`、来源、binding
generation 和原读取 key，沿既有 UI 刷新入口有界等待。此时仍是作者投影 pending，不能
把旧画面或未资格化候选当作可编辑的新基线。恢复任务或其它实际来源 I/O 在途时先等待；
不通过重复检查消耗同一候选的预算，也不在每帧重置预算。

每个候选最多进行 8 次实际资格检查，包含首次检查；第 8 次仍 Busy 时报告原错误。
等待来源 I/O、原任务、保存任务或退避时间不计入该次数。

重新获得资格只检查当前资产视图权限、来源元数据和原游标，不重新读取或解码正文，不执行、重放 Project
Command 或 Save。成功后仅完成一次原有安装尾部，包括选择、字体与保存交接状态。

## 退休与失败

Session、binding、文档 generation 变化时退休旧候选。作者游标或 Published 基线变化沿
原失效流程处理，不把旧候选重新标记为最新作者状态。非 Busy 错误立即报告；有界重试耗尽
保留明确失败，不能持续显示等待或把失败当成功。显式刷新拥有新的读取请求与预算。

已接受编辑和已完成保存仍由原 Command/Save 回执证明。投影资格失败不能撤销、重复或
代替这些事实，也不能丢失已经确认成功的作者修改。

实现位于 `src/project_controller/ui_author.rs`。确定性末次资格化回归位于
`src/project_controller/ui_snapshot_qualification_tests.rs`；完整门和实际应用证据见
[Editor 回归记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-regression-r32.md)。
