# Editor 32 项完整回归修复

本轮起点 `76096195`，分支 `codex/cell-editor-cli-c4c`。原完整门来自 Agent A4：
1488 passed / 32 failed / 42 ignored，原日志与逐项审计分别保存在
`/Volumes/App/codex/Cell-editor-cli/agent/a4/20261020-build/editor-accepted-tests.log` 和
`editor-failure-audit.json`。它是历史输入，不能将隔离通过或正确配置后的结果回填为原门通过。
本轮逐项对应表在 `/Volumes/App/codex/Cell-editor-regression/r32/original-32.json`。

目标是修复真实产品缺陷、失配的测试夹具或明确缺失的构建前提。保留 helper 固定摘要、
权限新鲜性、原操作回执、作者状态和执行预算；不删断言、跳过失败、伪造来源或自动重放。

| 阶段 | 原失败数量 | 范围与退出门 | 当前状态 |
| --- | ---: | --- | --- |
| R1 | 10 | Native helper 构建、签后固定、真实测试二进制布局与外部函数执行；缺失/篡改负例继续拒绝 | 专项及实际运行通过，独立提交 |
| R2 | 9 | 会话恢复 epoch 与能力激活探针分清；保持有界 Busy/Pending/错误门；项目路径错误与正式分类一致 | 待实施 |
| R3 | 2 | Saved 发布测试 Port 委托真实来源捕获/复核；冷开与精确 Saved 资源证明 | 待实施 |
| R4 | 3 | 材质与 UI 资源权限新鲜性；合法 Busy 恢复、不复用旧资格、不吞终态错误 | 待实施 |
| R5 | 8 | 剩余后台任务/缩略图/Scene 等待和同窗口同步预算；最后完整 Editor 门 | 待实施 |

每阶段独立测试、实际运行验证、文档与提交。新增失败按当前证据处理，不要求最终数量机械
等于历史 32。构建使用锁定工具链/依赖；本机生成物全部在上述 Codex 目录，源码保持仓库位置。

## R1：Native 测试构建前提

原 test binary 的依赖记录显示 `CELL_FUNCTION_HELPER_SHA256` 未赋值。当前产品只认可构建期
固定摘要及相对可执行文件的固定 helper 布局；运行时设环境变量不能补回此见证。正式路径见
[Native helper](../../app/cell_editor/docs/native-function-helper.md)。先修测试入口，再用同组原测试
验证，不更改产品的 fail-closed 规则。

R1 结果：当前未固定 helper 的真实捕获测试重现 `helper_manifest` / exit101；新入口原组
27 passed / 0 failed，包含原 4 项执行/捕获与 6 项后台完成失败。没有修改生产 Rust/helper
策略。已固定测试二进制的 missing-helper 专用负例 1/0；Player hosts 固定策略的 missing/
modified/unpinned 负例 1/0。最初缺少 hosts feature 的筛选为0项，原日志保留，不算通过。
入口编排10项单测在Python3.14和系统3.9.6通过；最终入口又由系统Python真实构建/运行原
捕获测试1/0。默认单线程的功能组耗时31.72秒，不据此宣布其它22个历史失败已解决。

本轮测试二进制 SHA `67003d24ef68d66e7559dd79bd37624c0c66676b553a0062d95fa16ac70f58ee`，
helper `9ee7b4413e32fd3c672ee7a4f0efb29104bcf03c17067a9b68f3d9b2ed79412b`。运行时清空
编译pin环境，实际VM/helper成功；日志/manifest在 `r32/r1/pinned-01/` 和
`final-system-python/`。入口HEAD/status仅为来源记录，不冒充完整源码快照。

实际产品对照 `r32/r1/native-product/` 明确复用A5已签安装artifact，不声称本轮重新编译
产品。正常包真实`C6_GUEST_OK`双channel/healthy，缺helper独立副本仍真实
Host/Unavailable/helper_manifest，diagnostics_total1，即使Run completed/fault null也检查失败。
两个原Popen58435/58500均wait0，Stop/revoke、原作者/非租约文件字节与Saved冷语义保持，
原包和策略SHA不变；2552份Rust/Cargo/toolchain输入前后无漂移，4个签名检查通过。
本阶段没有GUI/视觉/声音行为修改，不将无窗口对照称为窗口视觉验收。

## 最终门

完成各阶段后，通过正确固定 helper 的同一正式入口运行完整 `cell_editor` lib（包含可选
Headless Runtime），保留原测试线程设置与本轮受控设置、原始三流、二进制/源码身份、总结果
与 ignored 数。普通成功、负例、GUI/Headless、Saved 冷读及视觉范围分别记录。
