# 原会话 prepared command 结果核实

`7a5955c4` 提供不可序列化的 preparation 票据和只读结果查询。
[契约](../../../../project/docs/prepared-outcomes.md)；票据绑定 Session、Project、Principal
与具体准备，裸 CommandId 仅供关联显示。实际 apply 也检查原 owner。

Core 保留最多32条、64KiB元数据，不保正文或完整 Diff；实际终态先登记再交 Host。
回执缺失、过期、另一 Session 或证据不足均保持 Unknown，不能根据正文相等猜测或重放。
未知发布只由显式原 writer recovery，用结构化 commit、完整 before/after Head、
终结 journal 和实际 Head 链升级；普通 reload 不代替核实。

恢复中所有可失败或可 Pending 的读取在安装前完成，最后 state、history、receipt
和 outcome 一次同步安装。真正 Pending 的归档读取处丢弃 future，回归确认原内存状态、
Revision、此前已确认历史、Unknown 与恢复标记仍保留；随后显式恢复只安装一次。
Desktop fallible external guard 在写前取得，Web 广播失败不反转确定 Applied。

## 验证与边界

- Native 完整 `cell_project`：281通过，1项既有显式性能测量忽略。
- `memory-first-authoring` 完整 lib：179通过。专项13包含在这些配置内，不重复累计。
- 最终 wasm 在真实 Chrome 中运行2项：真实关闭 BroadcastChannel 后保留 Applied，
  重复只读核实不写入；未 apply 的取消不改变历史。2通过、0失败、0忽略，0.23秒。
- 文档、格式59/69、scoped fmt 与 Diff 检查通过；19份冻结源码／文档 SHA 逐项复核。

生成物在 `/Volumes/App/codex/Cell-raytrace-qa/rt5/prepared-outcome/`。
最终 wasm SHA：`48343e77aeeb7bb4b775dad6b17c0aa1b073721f61061f9eec141656bc3a9a7a`，
`browser-result-03.txt/.png`、`handoff.json` 与只读审查均保留。
重复浏览器运行不重复计数，测试标签与本地服务器已清理。

这证明 Core 和真实 Web Session 回执合同；App Recipe／Material 的菜单、未知结果反馈、
真实存储故障窗口与用户作品验收须分别接入，不能从本记录推断已完成。
