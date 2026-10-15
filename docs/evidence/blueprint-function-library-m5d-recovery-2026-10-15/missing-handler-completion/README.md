# Missing QA：补齐正式零参数 Handler 的新保存基线

本目录是独立补充阶段。原 `../28-baseline-query.json`、旧receipt/manifest及Root已归档的原始证据全部保留，不覆盖。旧基线虽然3nodes/3wires且sourceNone，但 `definition.handlers=[]`；Root GUI试跑先拒绝“请选择零参数事件入口”。这属于缺少正式Handler，**不计为缺包来源拒绝**，原GUI原件由Root保留。

## 实际正式命令

只在同一Native实例 `f1681dc0-2688-45cb-b291-84b06a1a2b42`、PID83462、session generation2 的当前QA资产操作，使用原Query提供的公开schema、prepare/完整review/apply。没有源码、Cargo、UI、Run、重开或直接作者文件操作。

1. 先尝试公开 `behavior.event_handler_bind` 指向旧bare Begin和旧未关联ready Event。provenance门正确拒绝，`invalid_request: retained event/entry/host provenance does not match`，只有failed prepare，没有apply；原件在 [拒绝receipt](02-prepare-bind-existing-wait1.reply.json)。没有弱化来源或制造Source。
2. `behavior.event_handler_ensure` 指定真实host_event `blueprint.ready`。完整 [ensure review](05-ensure-review.json) 明确只影响当前QA资产，创建新的零参Event、Handler和entry；保原库、Task/Print、typed overrides及原3wire。应用时暂时4nodes。
3. 完整 [delete review](09-delete-old-bare-begin.review.json) 确认新Handler/库/Task/Print完全不变，正式删除未绑定的旧bare Begin，仅删除其一条执行wire；剩3nodes/2wires。
4. 完整 [connect review](12-connect-formal-entry.review.json) 正式将新entry.then连至原Task.exec，恢复3nodes/3wires。Task.completed→Print.exec、Task.caption→Print.value两条原连线全保留。

三条实际作者动作均terminal `accepted_in_session`，edit seq10→11→12→13。不是整正文替换；每步review都检查实际Handler关联及原payload未变，再apply。完整command/request/reply/wait/ack/check-review原件均在本目录，详见 [receipt](receipt.json)。

## 新终态身份

- Project：`project:01a13dbf-0661-7513-9dc9-6cecc9746d69`；Asset：`asset:01a13dc0-2052-7d80-aca0-551e609cb816`。
- **project revision7、document revision12、dirty=false**，仍只有该Blueprint资产。
- saved revision：`revision:01a13dda-9193-76a1-a2bf-2218e7473d14`。
- Handler：`bphandler:01a13dd8-1302-7fc0-8d1e-e620ed7372b9`。
- Event：`bpevent:01a13dd8-1302-7fc0-8d1e-e61d057b0391`，`parameters=[]`、`host_event=blueprint.ready`。
- 新entry：`bpnode:01a13dd8-1302-7fc0-8d1e-e637bcf99bb3`，标题 **blueprint.ready**，作者位置 **(0,430)**。
- Handler.event、Event.entry、Handler.entry、Handler.graph逐项完整匹配实际Query；新entry在原main graph中，source/target未伪造。
- 原Task、Print NodeId/PinId、库导入/ExactCallableRef、完整typed input/parameter overrides保持不变，`package_source=None`。
- 旧orphan ready Event未被无关清理；新正式Handler使用ensure生成的带entry/provenance的新Event。

[新完整clean Query](16-clean-baseline-query.json)、[Handler/零参Event/三条实际Pin关系证明](16-clean-handler-proof.json)、[正式保存catalog](18-saved-catalog-selected.json)、[新final state](19-final-state.reply.json)。Query15仍dirty；准备Save前的fresh Query16已clean，因此没有重复发Save。保存由实际Native autosave完成。

新Query SHA256：`bf1c4ebfb9ec03d6a1252e0c13fed162202f493f424e78bfb002edc4d48aa184`。
原28 Query SHA256仍为：`f73382c84c9e07c90bacc7993ce556cce576ff7db06699b4747de29e2608a8f0`。

## 交接边界

Native操作权已交回Root，本agent不再Bridge调用。Root应选择**新entry blueprint.ready(0,430)**做真实试跑；旧bare Begin已经正式删除，旧无Handler提示不能当缺包提示。真正缺包拒绝、GUI restore_exact af96、执行、cold reopen和保存重开仍须后续实际验收。本阶段只补齐正式零参事件入口和保存基线，不声称这些运行/GUI门已通过。
