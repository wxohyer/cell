# S2 ResourceMutex 生产包 Native GUI 限定验收

- 正式包主程序 SHA256 `4235e37362acff0a1e5dd0ee3db301601c1986f0aab533ea714aa234030f058e`、helper `a06ce698d3733ea1b5f6743944f5c357afb7c716d1852bd84dd5f53ce5056412`。从已正常关闭的 G4 当前格式项目复制 `qa/G4 QA.cell`；源前、复制、源后及验后账本均631文件逐项相同。没有修改源码或用 CLI 写作者。
- 基线 cursor/saved18 rev19，SDK value2。GUI输入草稿3，字段显示3；`draft-status.json` 与基线 cursor18，`draft-query.json` 全 snapshot 与基线相等；Escape 显示2，`cancel-status.json` 仍18，`cancel-query.json` 全 snapshot 与基线相等。GUI 再输入3并确认一次，`confirmed-status.json` author/recovery19、saved18、unpublished，恰推进一次作者 cursor。
- 普通 Format Text 字段从 `Value: {0}` 草稿改 `cancel {0}`，Escape 恢复；`string-cancel-status.json` cursor19，确认态与取消态 attachment相等。期间自动保存使 saved18→19、revision推进，故两个完整 snapshot 的版本元数据不相等；不将此误报为草稿作者修改。
- GUI授权精确函数包，运行 `bprun:01a19aaa-a275-72b2-95cb-1e19327f709c`，`run.json` ConfirmedAuthor19/rev20，screen/console均 `Value: 3`、diagnostics/faulted/dropped均0。自动保存 `saved-status.json` cursor/saved19 rev20 fully_published，GUI停止并 Cmd-Q，PID52121 exit0。
- 新 PID54574 同包冷开，`cold-status.json` cursor/saved19 rev20 fully_published；`saved-query.json` 和 `cold-query.json` 完整 snapshot 规范JSON均175658字节、SHA256 `1f0ae7ebc611c05b6a216ddf60c55a6bb927120639f6c072d78c895ab84e5a91`。GUI再授权运行 `bprun:01a19ab0-f8ad-7442-b33f-9c00ec6307b0`，screen/console均 `Value: 3`、diagnostics/faulted/dropped均0，source fingerprint同首运行。
- GUI停止后将节点标题改为 `Resource busy cold`；`continuation-status.json` author/recovery20、saved19 rev20、unpublished；GUI保存后 `continuation-saved-status.json` cursor/saved20 rev21 fully_published。PID54574 Cmd-Q exit0。
- 本包不含测试持锁 seam，GUI未制造真实 ResourceMutex Busy；真实持锁框架测试另证。未观察系统IME composing、P07 Writing或Web GUI，不声称通过；旧兼容CLI只作 live 只读 observer，非同源CLI。caffeinate PID89128依主任务要求保留。
