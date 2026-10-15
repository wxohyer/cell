# Native实际冷重开、Noop通过与完成唤醒缺口

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

这是后继实际产品观察，M6A仍为draft、`phase_commit:null`。此前instances为空与Mac锁定是当时的采样，不再作为当前状态；旧原件保持不变。当前主状态见 [receipt](receipt.json)，独立比较见 [verification](native-final-followup/verification.json)。本批仅整理原request/reply，不操作UI或修改源码。

## 新实例与完整作者结果

[attach原件](native-final-followup/native-final-startup-attach.json)给出新实例 `37532152-ce07-4dff-a505-c357c088ef6d`、PID11545、native-app-final实际可执行路径及产品指纹。正式[project-open请求](native-final-followup/native-final-project-open-start.request.json)以expected session0打开原NativeM6CaptureQA项目；[回执](native-final-followup/native-final-project-open-wait.json)为opened、session1。[catalog](native-final-followup/native-final-catalog-wait.json)为PR15。

独立比较[重启前完整Query](native-final-followup/native-before-final-restart-wait.json)、[冷重开Query](native-final-followup/native-final-cold-reopened-second-wait.json)、[实际Noop后Query](native-final-followup/native-final-after-same-mode-wait.json)，三份整个 `receipt.result` 全等，包括schema、snapshot、Project/document revision及dirty，不只比较snapshot。

[同模式prepare](native-final-followup/native-final-same-mode-prepare-wait.json)的review changes为空；[实际apply](native-final-followup/native-final-same-mode-apply-wait.json)为accepted_in_session，from/to同session且seq0→0、changes空、Undo/Redo长度均0，command ID与prepare一致。[Root原comparison](native-final-followup/native-final-cold-and-noop-comparison.json)与本整理独立核对一致。因此真实产品来源闭包Noop这条路径已经通过；这是正式Bridge产品验收，没有伪称已操作或目视Native Inspector。

## Run已安装但没有完成

[新grant](native-final-followup/native-final-package-grant-wait.json)成功批准原精确包，随后[run-start实际回执](native-final-followup/native-final-capture-run-wait.json)安装Run `bprun:01a13eae-8fde-7521-97ef-1e37b1820ec6`。

[首次observe](native-final-followup/native-final-capture-settled-wait.json)和[后继observe](native-final-followup/native-final-capture-observe-after-gates-wait.json)的整个Runtime result逐值全等：active_seconds0.30590713、tasks1、waiting1、state running、fault0。外层operation receipt.state=completed只表示observe请求完成，不能当作Run completed。没有自然完成、Print最终输出、后台线程物理退出或资源归零证据。

Root起初将134.78s描述为两次observe间隔，随后明确纠正：原代码是 `time.time() - native-final-capture-run-wait.json的mtime`，134.778s为距start reply落盘到Root后继工具取样的观察值；不是两次observe协议时间。两observe文件在本次FS取样的mtime差为57.648032904s，但文件mtime也不是协议时钟。原reply没有timestamp，本整理不回填旧时钟，不用两种时间混作精确请求间隔。原始时间口径、更正、FS采样及其来源边界保留在verification中。

之后新增[显式Stop请求](native-final-followup/native-final-locked-run-stop-start.request.json)/[回执](native-final-followup/native-final-locked-run-stop-wait.json)为stopped、author_history_changed=false。[Stop后完整作者Query](native-final-followup/native-final-author-after-locked-run-stop-wait.json)仍与重启前整result相等。Stop与原running观察分开登记，不能把人为Stop当作业务自然完成或修复通过。

## 诊断、权限边界与pending

Root/owner源码审计报告指出：现有service_host_work只pump项目/运行准备，不消费library completion或推进Runtime；Native backend没有完成HostWaker，依赖可见帧。它解释了当前需要补的后台完成入口，但本整理没有独立读源码诊断，也未据此断言worker当时已经物理完成。真实completion wake与零simulation-delta的原Suspended安全点窄修尚在进行，必须保留Pause、FIFO、来源及原票据边界，等待实际回归与新产品自然完成。

另一次[without-grant尝试](native-final-followup/native-final-run-without-grant-wait.json)只有即时 `runtime_rejected: runtime operation rejected; inspect editor diagnostics`，不含包权限原因，**不计精确包权限负向通过**。旧Native candidate输出与Web新session诊断中有明确原包授权拒绝，分别保留其真实范围。

Web最终候选的[有线关闭guard](gui-final-candidate/web-final-wired-mode-guard.png)和[取消后](gui-final-candidate/web-final-mode-guard-cancelled.png)已独立目视：同节点保持选中、NeedsRebind拒绝、取消后立即回capture可见状态；正文右侧截断，不冒称完整Web作者Query相等。

剩余门是Native完成唤醒/安全点修复、必要回归与新产品自然完成和最终输出，以及受影响总门、阶段源码/提交确认。既有App1166/0/52与Project205/294仍保持原测试时点，不能据其通过覆盖尚在改动的新调度源码。
