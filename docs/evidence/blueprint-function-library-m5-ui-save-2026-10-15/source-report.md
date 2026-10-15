# 选定源码与行为边界

状态：draft，`phase_commit: null`。SHA256 见 [source-manifest.json](source-manifest.json)。以下只清点本次 UI Save 修复的四个 owned 文件及 Root 的一个最小 hook；不纳入并行 publisher、Command 菜单、Project Saved 导出、D4B 或其它工作区改动。

| 文件 | 本次职责 | 保留的最终源码文本 |
| --- | --- | --- |
| [ui_author.rs](../../../app/cell_editor/src/project_controller/ui_author.rs) | transient handoff 记录、相关来源证明、只读刷新及明确失败投影；test-only scoped callpoint 与子模块接线 | [snapshot](source/final-ui_author.rs.txt) |
| [production_authoring.rs](../../../app/cell_editor/src/project_controller/production_authoring.rs) | checked metadata 返回真实错误，验证 image identity 与稳定 cursor；原 Option wrapper 保留 | [snapshot](source/final-production_authoring.rs.txt) |
| [ui_publication_handoff_tests.rs](../../../app/cell_editor/src/project_controller/ui_publication_handoff_tests.rs) | 透明真实 Session Probe、线程局部作用域注入、七项故障与身份回归 | [snapshot](source/final-ui_publication_handoff_tests.rs.txt) |
| [titlebar_tests.rs](../../../app/cell_editor/src/ui/titlebar_tests.rs) | Logic Save 在保留原断言前提下，证明 action queue 已排空且真实 publication lane pending | [snapshot](source/final-titlebar_tests.rs.txt) |
| [blueprint_author.rs](../../../app/cell_editor/src/project_controller/blueprint_author.rs) | Root-owned `apply_document_session_publication` 的 current Validated + empty 分支增加三行 rebase hook | [snapshot](source/final-blueprint_author.rs.txt) / [最小 diff](source/root-blueprint-author-hook.patch) |

四个 owned 文件在草稿整理时的摘要与原执行 receipt 逐一相等。Root hook 已在最终绿色测试编译与运行中使用；当时原 receipt 仅记录 hook 描述，没有单独记录第五个文件摘要，本目录补记其整理时 SHA256，不伪称这是当时自动记录的值。Repo 相对源码链接可能随 Root 后续整合变化；本目录文本快照与复制清单固定当前选定内容。

`UiPublicationRead` 只保存 Session 指针、binding generation、请求身份、原 command 与 saved-through 等临时证明，不是新作品正文、writer、history 或 Runtime 权威。直接 metadata 成功时仅对同 document revision / edit session 的投影更新 PR、dirty、cursor；读取真实新 author 时保留新的 dirty 状态。旧 UI snapshot 的 PR 可早于当前 save，但不接受来自未来 PR 的投影。

Busy / RevisionConflict / Unsupported 走既有 UI refresh 与有界 immutable reader；Permission 等其它错误明确保留成功保存后的回显失败。Loaded 回包核验同 Session 来源与 generation；终态耗尽不自动逐帧重启。清理旧 source 时也清理 transient handoff。原 Applied 不因回显失败而丢失或重放。

Root 的三行 hook 位于 current、Validated、无变更的既有分支：`if let Ok(saved) = &result { self.rebase_session_ui_publication(saved); }`。它只交接回显，不调用 `record_session_published`，不推进其它作者 saved prefix / ProjectRevision / history。最终 no-change 回归验证这一行为。

Logic Save 原有 owner、dirty=false、Logic surface、Undo/Redo 断言未弱化；新增 publication 接纳证明不能把 UI activate 的 handled bool 改写为持久保存成功合同。

真实故障因果与原始失败日志见 [证据入口](README.md)。此源码清单不是完整构建输入清单，也不是 HEAD 已验证证明。
