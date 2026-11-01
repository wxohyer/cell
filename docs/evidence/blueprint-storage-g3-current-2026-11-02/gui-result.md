# G3 scheduler-fixed 有界 GUI 续验

- GUI 主程序 SHA256 `587b01d960ee6512656ed0a73697c23c9feb23705f11453150d65c6c8f1abe7d`，helper `eec86bd3793e8ed34222680e85e31fa93fc2ad0dbc5e6d596f7e368c60664dce`。G2 runtime CLI `d453de3d07b56901fc35ca0112132a0465d3e72b9c35587e8c4a3b933cd2af4e` 为兼容只读观察客户端，不称 G3 同源。GUI 运行进程启用 `RUST_BACKTRACE=full`。
- 独立复现副本从已关闭原项目复制，源前/副本/源后 1016 文件 SHA 一致。PID56127 冷开 cursor32、host pending=false，菜单 Undo enabled、点击一次未崩；cursor33，attachment 与 cursor32 一致、docrev24不变，符合已审计的 Save selection 撤销；Cmd-Q 退出0。
- 新 PID57180 冷开 cursor33、host pending=false，作者附件与 title30 相等；菜单 Undo 一次至 cursor34，attachment 与 move29 逐字相等；Redo 一次至 cursor35，attachment 与 title30 逐字相等。GUI 授权 Run `bprun:01a1988c-64f3-77a1-905e-216ff326929a`，screen/console 各 `SDK affine=8`、diagnostics/faulted/dropped 0。
- GUI 明确 Save，cursor/saved35 rev25 fully published；PID57180 Cmd-Q 退出0。PID57444 新进程冷开，`cold-final-query.json` 完整 semantic snapshot 与 `saved-query.json` 逐字相等，cursor/saved35 rev25。GUI 再授权 Run `bprun:01a1988f-a867-7e40-a43b-ed1055948291`，ConfirmedAuthor35/rev25，screen/console 各8，diagnostics/faulted/dropped 0；停止运行后 Cmd-Q 退出0。
- 此有限续验不关闭此前 PID54549 GUI 菜单触发的 `muda` ZeroWidth panic/exit101，原日志仍保存在 `../scheduler-fixed/gui-first.log`，仅一次独立复现未重现，不证明根因。此前 scheduler-fixed 无输入 `pending=false` 与旧底栏文案滞留的状态传播缺陷亦分别保留。caffeinate PID57164 已停止。
