# Web 蓝图局部移动首版验证

2026-09-23，代码基线 `main@980c8369`，工作分支 `codex/web-blueprint-local-edit`。
方案边界见[Web 蓝图局部编辑](../architecture/web-blueprint-incremental-editing.md)。

首版改动：

- 节点移动仍经正式 Project Command；Blueprint Adapter 直接生成位置正反 Diff，省去两份全图
  语义快照及逐 Pin/连接投影。完整文档编码、Project 校验与发布仍保留。
- 对 Applied 结果核验全部 Project/Semantic 变化、项目与作者前后版本、节点完整身份和旧位置；
  然后构造展示投影，更新节点、资源 dirty/Undo 状态。正常成功不执行作者全文回读及 Browser
  全投影。其他变化、回执不完整或不匹配时继续完整读取。
- WebStorage 列目录改为限定目录前缀的 IndexedDB 键范围；已提交命令的跨 Tab 通知失败
  留作诊断，不再把 Applied 伪装为写入失败。
- Web 控制台记录 prepare、apply、任务到交付耗时以及是否命中局部回执，方便用户在实际
  项目中确认长耗时落在哪个阶段。

验证：`cargo fmt --all`、`cargo check --locked --workspace --all-targets`、
`cargo check --locked -p cell_editor --target wasm32-unknown-unknown`、
`cargo test --locked -p blueprint_editor --tests`、`cargo test --locked -p cell_editor --lib ui::blueprint_tests`
和 `cargo test --locked -p cell_editor --lib blueprint_surface` 均通过。
WebStorage 的 wasm 浏览器测试已编译；本机缺少匹配的自动浏览器 test runner，未宣称自动执行。
新回归确认：连续两次位置修改不触发完整作者交付，回执展示与授权回读一致；批量移动
保持完整 Diff、一次 Undo、保存重开和拒绝非法坐标/身份。

本机 `trunk serve --release` 在 `127.0.0.1:8080` 生成并提供 Web 版，Chrome 窗口启动正常。
在独立浏览器项目 `Blueprint latency acceptance` 新建一个 Event BeginPlay 后拖动，画布和
Inspector 回显新位置、项目 Revision 增加、资源显示未保存。此小样本的控制台记录：

|操作|Prepare|Apply|任务到交付|局部回执|
|---|---:|---:|---:|---|
|新建节点|14 ms|8 ms|23 ms|否|
|移动节点|2 ms|8 ms|10 ms|是|

这些是一次本机 Chrome、小蓝图、Release 构建的诊断数值。用户报告的 2–3 秒大工程尚未在
相同数据和部署环境复测；不能据此推断那一工程已达到 10 ms。任务到交付不包含所有输入、
GPU 完成及显示器上屏时间。实际项目测试应观察同一日志项，并分别记录节点数、其他草稿数
和项目历史增长情况。

仍未完成的系统工作：Web Worker 隔离、Project 类型化作者根/局部候选、全量状态编码与
未改 working copy 检查、真正保留局部绘制/命中缓存。本机浏览器启动期间还观察到
`submitted frame count exceeded` GPU 日志，画布仍可见并完成上述拖动；该渲染问题需按
独立帧预算与 GPU 回收证据排查，不以本次事务耗时推断原因。
