# M3D App 与实际作者闭环验收

2026-10-14，分支 `codex/blueprint-function-library`，基线 `ac8a5abd`。
M3D 完成正式 App buffer Task bridge，以及 Native/Web 实际导入、作者连线、运行、保存重开。
[收据](receipt.json)绑定 [11 个源文件摘要](source-sha256.json)与精选证据；完整生成物位于
`/Volumes/App/codex/cell/blueprint-function-library/m3d/`，以下称 Q。
M4 复合类型和 M5 发布/产品验收仍未完成。精选文本日志仅规范末尾空行，完整原始日志保留在 Q。

## 正式接入与安全点

复用原 FunctionTaskHost、编译器、RunSession、scope/grant、挂起票据和完成 FIFO。
begin 只排有界意图；drain 等真实 suspended ticket 后取得原 Runtime 私有 permit、输入 pin、
guest/module/control/copy/output 完整信用，才调用已冻结的 Native/Web backend。
普通 Paused 不启动待执行工作，已经启动的任务可以结算；VM/active clock 继续暂停。

Native 结果等待真实 Store/job 退出，以借用输出直接写 Runtime staging；Web 等待生产
runner 终止 Worker、源 buffers detach，复制前独立预约。完整输出候选只 seal 一次，
FIFO 满保留同一候选重试，算法不重跑。输出正文和终态控制信用持到完整 seal/disposal。
停止、Owner 退休和取消不提前退实际仍保活的信用；运行中 revoke 保留 Permission 归因。
无法接纳 typed failure 时终止原 Run，只有明确的 FIFO 满可重试。

独立源码审查的三个问题已修复：运行中 revoke 被 Cancelled 覆盖、Web 终态控制信用
早退，以及 payload Budget 被误作 FIFO 满无限重试。报告原文见 [源码审查](source-audit.txt)。
Core/Native 五份及 Web 四份指纹独立核对；其后 root 仅格式化新增 Editor 测试、审查登记
Web poll 第二处有界 DTO 解析，最终指纹由收据另行记录。

## 实际函数包导入修复

Native GUI 实际导入发现 Editor 仍有旧 scalar-only profile predicate，原包无法导入。
删除这一冗余条件后继续执行共享 ModuleSection 完整验证，没有放宽 digest、entry、chunk、
路径、预算或未知 profile。新回归实际打包并重开全部 Adapter blobs，反例拒绝伪 scalar Bytes、
未知 profile 和 buffer.v2。保留 [修前失败](import-before-fix.txt)、
[修后 Native](import-native.txt)与明确 headless Chrome 的 [五项通过](import-chrome.txt)。

同一真实 Rust guest 包的 module digest 为
`sha256:6dd7e13906238328ae4243ec1b040350e7aeb886616f5c900823e7dcb97da9d2`，
package digest 为
`sha256:2ebba84761efa4a00fdcd2d0a65a99860a7c8c68e20b19bdd48fb1cb7210c9e0`。
gzip/gunzip 位于 guest 内，非 Host 替代算法。

## Native GUI、保存与新进程

真实创建 Q/NativeBufferQA.cell，文件选择器导入 Q/Inputs/buffer.cellfn，核对五函数与摘要，
允许本会话执行。节点库创建四个外部 Task 与 Print String，Inspector 确认文本并验证
Undo/Redo。手动连接五条执行线与四条数据线，真实运行并停止：

BeginPlay → 文本转字节 → gzip → gunzip → 字节转文本 → Print String。

输出为 `Cell Bytes：你好，世界！1234567890`，见 [实际作者输出](native-author-output.png)。
保存后的 [完整查询](native-author-before.json)无分页截断、dirty=false、Project/document
Revision 17；项目 `project:01a13967-d95f-7f02-95c8-ebff2d36711d`，资产
`asset:01a13980-06cd-70a1-b9c5-ebcfec5f5ab0`。

通过应用菜单正常 Quit，确认 PID 26502 消失，再从相同 bundle 新 PID 29971 重开；
[正常退出证明](native-normal-exit-proof.json)、[重开完整查询](native-author-after.json)及
[完整结果相等](native-cold-proof.json)均保留。执行许可未跨会话保存，重新授权后
[复跑输出](native-cold-output.png)相同。完整查询相等取在用户接续操作前；随后用户进行了
手动布局/新增再移除节点操作，保留其最终修改，后续复跑不能冒充原完整快照再次相等。

## Web GUI 与新页面重开

当前源码 Trunk 产物通过 localhost:18089 提供，
[HTTP 逐文件摘要](web-http-proof.json)与磁盘 11 份静态资源完全相同。
创建 WebBufferQA，正式文件选择器导入同一包至项目根，核对摘要并授权；通过节点库、
Inspector、Undo/Redo、移动和九条连线创建同一逻辑。实际 App RunSession/生产 Worker
完成压缩解压，见 [第一轮输出](web-author-output.png)。

旧 tab 1849944367 明确关闭，新 tab 1849944371 加载独立 App。
[原项目身份](web-project-before-close.png)与新页面 [项目选择器](web-cold-project-picker.png)
显示同一 `project:01a139a5-dac9-7852-964f-0dc9a6b661e3`。
[执行授权未持久化](web-cold-grant.png)；重新授权后打开原 Blueprint，
[已保存参数与六节点九连线](web-cold-author.png)保留，资产短 ID `b5d6b6535ed6` 相同。
不同 Run 的 [重开输出](web-cold-output.png)再次相同，
[重开收据](web-cold-proof.json)明确仅按可见 GUI 验证。
没有重启整个 Chrome 进程，没有将可见恢复写成完整 Web JSON 权威比对。

![Web 重开后实际压缩解压与输出](web-cold-output.png)

## 自动验证与限制

| 验证 | 实际结果 |
| --- | --- |
| Native App compiler/RunSession/真实 guest | 18 通过、0 忽略，旧 scalar 9 + buffer 9；[日志](native-tests.txt) |
| App JS bridge Node 生命周期 | 18 通过，旧 scalar 11 + buffer 7；[日志](node-bridge-tests.txt) |
| App-linked 真实 Chrome adapter | 2 通过、0 忽略；[日志](app-linked-chrome.txt) |
| 共享 Editor import 真实 Chrome | 5 通过、0 忽略；[日志](import-chrome.txt) |
| 额外相关 Native 回归 | 去重 35 通过；[Editor/frontend](editor-frontend-tests.txt)、[作者 Command](author-command-tests.txt)、[正式 feature 包作者](package-author-tests.txt) |
| Native 验收包、App wasm32 检查与实际 Web 构建 | 通过；Q/native-package-import-fix.log、web/app-wasm-check-final.log、web-build.log |
| fmt、依赖、格式登记/负例、文档及 diff | 通过；[检查收据](checks-receipt.json)及本目录日志 |

默认 function_package_author 因 feature 未启实际 0 项，不计通过；已显式使用与 App 相同的
memory-first-authoring 完成正式作者路径。测试组有重复执行，不将数目相加充作独立总数。
App-linked wasm-bindgen 初次超时来自测试框架 Worker 包装，QA 恢复同 Realm 原生构造器
后通过；只改测试环境，不改生产期限/profile。真实 GUI 使用生产 Worker，无该测试替换。

本阶段不声明 8 MiB 压缩性能已验证；算法向量与 1 MiB 上限观测归属
[M3C 验收](../blueprint-function-library-m3c-2026-10-14/README.md)。
Runtime/SDK/backend 预算保留各自边界，不声称所有 SDK 最大输入/输出组合在 App 都可启动，
也不将 owned allocation 信用写成浏览器或进程 RSS 上限。
