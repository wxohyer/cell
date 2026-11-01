# S2 r13 限定 Native GUI 验收

- 同源包 `apps-final/Cell Editor.app`：主程序 SHA256 `0c25ec76e41ce8bf1904feee1d1fe54c9f32e6b61090b6d08bb7fc3402b61a54`，helper `aebe50b4e86d9ab85a038e8fb571c3280be16872256488db8aef547f16080f98`。只操作独立 `qa-private/sdk.cell`。1094 文件冻结 seed 在复制前、复制后及验收后 SHA 账本一致。
- 首次 PID 72239 在锁屏时启动，Computer Use 报 Mac locked；后续该 PID 不存、原进程 session 不可用，退出码未知。解锁后工具自动启动的空白窗口已退出；正式验收新 PID 82482 打开专用项目。所有操作用官方 Computer Use `@oai/sky`；CLI 只读观察，不写作者。
- 选中 G3 scheduler fixed SDK 节点，gain 原值 1。GUI 输入临时 3，Escape 后界面恢复 1；重新输入 3、Return 后界面 3，再输入后继草稿 4、Return 后界面 4。只读状态 cursor 37、recovery 37。后继草稿在第一次回执后输入，不证明 GUI ACK 与新 Draft 重叠；单独的自动真实 SDK Inline/Reference 回归证据不在本报告重复代称 GUI。
- GUI 明确保存，`saved-status.json` 显示 author/recovery/saved cursor 37、revision 27、fully_published=true。PID 82482 Cmd-Q exit 0。新 PID 83101 冷开，author/saved 37 revision 27，GUI gain=4；保存与冷开语义 snapshot 规范 JSON 均 231993 字节，SHA256 `928b228da8e482081bf47779b6a852b7b40a8fa3bfe99094d043694ab9e240ec`；startup context 不同。
- 冷开后普通 Format Text 输入 `S2 draft {0}`，Escape 回到 `SDK affine={0}`，`string-cancel-status.json` 仍 cursor/saved37。取消后试跑按钮暂时 disabled，切换节点后恢复；未定位原因，不把它当修复结论。
- GUI 首次 Run 显示需授权；按函数包弹窗允许本次执行，再从 GUI 试跑。`cold-run-observe.json` 为只读兼容 runtime CLI 观察（CLI 自身非本包同源），Run `bprun:01a19924-a91a-7f92-87d4-5e6a5d4ed95a`，ConfirmedAuthor37/revision27，screen 与 console 均 `SDK affine=8`，diagnostics/faulted/dropped 均 0。被修改 gain=4 的 G3 节点未连接执行流，输出 8 不证明其参数参与计算。GUI 停止，PID 83101 Cmd-Q exit 0。
- 未观察真正系统 IME preedit，未测通过；未在 GUI 新建 concat 或证明 Reference ACK 与后继草稿重叠。Web 实际 GUI 未测；未测性能。4000 字节字符串边界、ResourceLockBusy 联合 P 门等其他工作不由此关闭。任务 caffeinate PID 70806 已停止。

## 已连接 SDK gain 的作者态与冷开运行补验

- 新 PID 83693 打开同一私有项目，画布和 `connected-baseline.png` 显示第一 SDK QA affine mix 接收 BeginPlay，result 连至 Format Text；属性 left=2、right=10、weight=0.25、gain=2。实际 SDK 公式 `(left + (right - left) * weight) * gain`。GUI 改 gain=3 后观察到自动发布 cursor/saved38 revision28；首次 status 查询 Busy，后续只读成功，不能把本次称未保存。
- 本会话先 GUI 授权函数包，再 GUI 改该连线节点 gain=4 并立即试跑。`connected-author-run.json` 证明 ConfirmedAuthor cursor39、published revision28，screen/console 各 `SDK affine=16`，diagnostics/faulted/dropped 均0；`connected-after-run-status.json` 同时观察 cursor39/recovery39、saved38、fully_published=false。与公式 `(2+(10-2)*0.25)*4=16` 一致，实际执行已修改节点的未保存作者态。
- GUI 停止后保存按钮已 disabled，发送 Cmd-S 后查询 `connected-saved-status.json` 为 cursor/saved39、revision29、fully_published=true。自动保存与 Cmd-S 的实际写入归因未单独取得，不能把 Cmd-S 视为产生了某次新写入回执。PID83693 Cmd-Q exit0。
- 新 PID84435 同项目冷开，`connected-cold-status.json` 为 cursor/saved39 rev29，GUI已连 gain4；保存/冷开完整语义 snapshot 均 231993 字节、规范 JSON SHA256 `48edaa38e54577ecde884504938fcbc140a407e536d125e4057afd3e4668c282`。GUI授权后 Run `bprun:01a19929-991b-76f2-9ecf-52a72b725be1`，ConfirmedAuthor39/rev29、screen/console各16、diagnostics/faulted/dropped均0；`connected-cold-run.json` 保存只读结果。GUI停止后 Cmd-Q exit0。
- 字符串取消后 Run disabled 二次复现：PID83693/instance `19224831-0a82-4686-8072-ac137867b67c`，选中 Format Text 的『试跑当前图』，文本改字 Escape 后恢复原值但 Run disabled；`string-escape-recheck.png`、`string-escape-recheck-ax.txt`、`string-escape-project-info.json` 的 pending=false，等待10秒 `string-escape-after-wait-ax.txt` 仍 disabled，选择第一有线 SDK 节点后 enabled。该 PID此前没有 Run；未断言根因。
- 额外新 PID84734 焦点对照：选 Format Text 未编辑、仅 focus、Tab blur、focus 后未改字 Escape，Run 均 enabled，逐态 `focus-{selected,only,tab,escape}-ax.txt`；结束 status 仍 cursor/saved39 rev29，未提交作者操作；Cmd-Q exit0。两次任务 caffeinate PID83691、84732 均已停止。
