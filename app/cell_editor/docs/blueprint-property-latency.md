# Blueprint 属性提交响应

## 实现边界

属性依旧经过 `BlueprintEditAction → ProjectSession.prepare_command → apply_prepared`，
由 Project 持有正文、Revision 和 Undo。GUI 不直接改作者图，也不静默更新旧请求的版本。

- 输入派发使用已展示的授权快照作为基线；不在 Native 输入线程重复查询整棵 Explorer。
  权限与基线的最终检查仍在后台的正式 prepare/apply 中执行。
- 成功命令的后台任务继续读取同一提交版本的作者快照并构建 Browser 投影，一次回执
  交给 UI。普通完成不再同步重建项目树，然后另启动一个蓝图读取任务。
- 节点位置变更在正式 Applied 后优先核验完整 Project Diff、作者前后版本和每个节点的旧位置，
  再从回执构造展示投影；正常移动不重复执行作者回读和 Browser 全投影。不能理解或版本不连续的
  回执仍使用上述完整交付。领域 Adapter 对位置变化直接生成正反属性 Diff，仍完整编码文档并
  走 Project Session 的授权、关系、历史与发布。Web 存储列目录限定到同一目录前缀。
- 若交付读取失败、用户切换目标或 Browser 投影变化，仍消费 Applied；回到已有刷新路径，
  不重发写命令。旧结果不得覆盖新文档。
- Inspector 保留实际 TextInput 和焦点，提交中暂时只读；待确认值只覆盖呈现，
  快照确认后恢复编辑。值/文本节点的画布标签同步显示候选值，保留原节点遮挡顺序。
  无变化的数值（例如 `1` 改成 `1.0`）不生成 Command；Enter 重复和失焦不重复提交。
- 未确认草稿、已提交反馈、作者快照分别管理；权限/目标变化及明确失败撤销反馈，
  不发补偿式反向写入。底部状态栏继续显示提交状态。

## Desktop 外改检测

prepare 和 apply 原先各完整读取 `Content` 计算哈希，使一个数字修改也读取大型资源。
Watcher 现在区分“已接受 baseline”和“最近观察哈希缓存”。Unix 平台只在设备、inode、
长度、mtime、ctime（含非零亚秒）全部相同时复用观察哈希；修改时间被还原但 ctime
变化的同长度文件仍重新哈希。读取前后校验身份，变化则拒绝；每次仍遍历路径，检测
新增、删除和符号链接；观察缓存有条目上限，失败扫描也不能无限累积。事务回执只推进自身发布路径的 baseline，不盲信后续磁盘图像。

不提供可用高精度变更标记的平台/文件系统仍完整哈希（当前 Windows 为保守回退），
不以仅比较 mtime+长度降低原有外改检测要求。缓存不是针对特权进程伪造内核元数据的防护。
这是对重复 IO 的优化，不是放宽外改接收策略，也不修改持久化格式。

## 验证入口

```sh
cargo test --locked -p cell_editor --lib blueprint_surface::field_feedback
cargo test --locked -p cell_editor --lib blueprint_author::edit_tests
cargo test --locked -p cell_editor --lib blueprint_surface
cargo test --locked -p cell_editor --lib ui::blueprint_tests
cargo test --locked -p cell_project --lib external
cargo test --locked -p cell_project --test desktop_open
cargo test --locked -p cell_project --test domain_relations prepared
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

新增测试验证：前台项目查询为零；属性写入一次 worker 交付；交付读取失败不重试写入；
焦点和待确认数值跨 busy/快照交接保留；无变化零命令；权限/选择变化；暖扫描不重读
16 MiB 未变资源，以及同 mtime/长度的修改仍被发现。时间输出仅表示测试机数据。

Native 可以用 `RUST_LOG=cell_editor::blueprint_latency=debug` 观察 prepare/apply 分段耗时。
真实 macOS/Web 窗口、大工程与连续输入仍应单独人工验收；编译和状态测试不能代替视觉结论。

Web 仍由 spawn_local 驱动异步任务，并未新增 Web Worker；全量文档编码和 Project 发布也仍在
正式路径上。本轮代码减少正常移动的回读和全量语义投影，是否满足实际连续拖动体验以浏览器
项目实测为准；wasm 编译检查不代表浏览器 CPU 峰值已实测。
