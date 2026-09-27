# Cell Editor 重构成果审查

审查日期：2026-09-27。源码基线：`main@6ab76f18`，审查开始时工作区干净。
对照[已批准实施计划](cell-editor-modularization-implementation-plan-2026-09-26.md)、
[输入、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)
及当前生产入口。此次只审查和验证，不修改产品实现。

## 结论

**重构有实质成果，但还不能按原目标验收。** 三个领域核心/前端、真实声明式
Inspector、共享动态行和预览策略都已落地；`cell_editor` 尚不是纯装配 Host，
默认产品尚未使用内存优先编辑，也没有“保存期间继续编辑”的能力。

审查发现一处近期引入的 Effect 表单回归，以及一条仍在生产路径上的 UI
重复重建问题。应先修这些实际行为，再推进保存并发和 Web Worker；不能用
模板数量、文件搬迁或编译通过替代响应性能验收。

## 优先问题

### F1：UI 文档同步存在两个所有者，会重复构建预览（P1，现存缺陷）

证据链：

- [文档管理器](../../app/cell_editor/src/editor_documents.rs#L441) 按每文档 Revision
  `clone LayoutDocument → Arc::new → set_document`。
- [界面刷新](../../app/cell_editor/src/ui.rs#L1133) 调用上述同步，再于
  [1180](../../app/cell_editor/src/ui.rs#L1180) 取得同一共享视图，随后调用
  [refresh_author_ui](../../app/cell_editor/src/ui.rs#L1258)。
- [第二个同步入口](../../app/cell_editor/src/ui.rs#L840) 依据全局 `author_view_key`
  再创建新 Arc、再次调用 `set_document`。
- [前端去重](../../frontend/ui/src/author_view.rs#L762) 要求 Revision 相同且
  `Arc::ptr_eq`，新 Arc 无法命中；继而清空预览并重新 build/arrange，见
  [772](../../frontend/ui/src/author_view.rs#L772)。

普通 UI 作者 Revision 更新可走两次构建；A→B→A 时，全局 key 改变还会重建
已经驻留且正文未变的 A。除了开销，它也清掉作品预览焦点、指针和完成队列。
这直接违背“切 Tab 保留文档视图、局部改值不重建整份作品预览”的退出条件。
本次已核对调用顺序，尚未通过窗口构建计数复现，未确定首次引入提交。

修正方向：每文档视图成为唯一正文同步者；全局侧栏只重绑投影。补“单次改值
构建次数”和“A→B→A 保留 preview 身份/焦点”的回归，而不是仅比较最终画面。

### F2：Effect 时间源切换后显示值与实际草稿可能不同（P2，93250ddb 回归）

场景中有 Animator A、B，两者复用同一个 Clip C。在特效绑定中选择 A，填写
C 的 ticks，再切到 B：

- [select_clock](../../frontend/scene/src/effect_binding_dialog.rs#L565) 清空 Clip
  映射及 Start/End 草稿值。
- [Clip 行 key](../../frontend/scene/src/effect_binding_dialog.rs#L966) 只含实体与
  Clip AssetId，没有 Animator 完整目标；A/B 共用 C 时 key 不变。
- [行同步](../../frontend/scene/src/effect_binding_dialog.rs#L986) 只在新增控件时
  设置值；[KeyedFieldRows](../../frontend/shared/src/field_rows.rs#L114) 对相同
  行集合直接返回，因此旧 ticks 继续显示。
- [确认路径](../../frontend/scene/src/effect_binding_dialog.rs#L624) 从草稿读取，
  空值跳过：只有共享 C 时确认会被校验拒绝；B 若另有已填写的合法片段，确认
  可成功而遗漏界面上仍显示完整数值的 C。

这是代码路径确认，未做真实窗口 Animator 复现。现有
[保留行测试](../../app/cell_editor/src/ui/effect_binding_tests.rs#L498) 仅测试
场景自由时间 `0→0`，不能覆盖该问题。

修正方向：Clip 行身份包含 Animator 完整目标，并结束旧目标编辑租约；或在
明确重置草稿时同步保留行。回归须覆盖 A/B 共用 Clip、不同 Clip，以及最终
提交的映射与显示一致。

### F3：内存优先还没有进入正式使用路径（P1，已批准但未完成）

[应用 feature](../../app/cell_editor/Cargo.toml#L11) 仍为 `memory-authoring-test`；
Blueprint/UI/Scene 的启用方法仅在 `cfg(all(feature, test))` 下存在。
正式程序即使带该 feature，也不会自动使用这些测试开关。默认 Blueprint
属性提交仍等待准备及持久 apply 后回显。

[Native Save](../../project/src/open.rs#L376) 与
[Web Save](../../project/src/web_session.rs#L287) 仍持有 Session 写访问直到
整个 `save_all_in_session` 完成。[候选抽取](../../project/src/session_save.rs#L70)
和显式 `frozen_seq` 是准备工作，没有缩短持锁范围，也没有 S+1 后缀重基、
恢复换基或生产恢复选择界面。不能因此开放默认内存模式。

实验内存路径还存在整个 Blueprint 的 decode/encode 和回显再次 decode，
见 [Adapter](../../editor/blueprint/src/project_adapter.rs#L320) 与
[作者映像回显](../../app/cell_editor/src/project_controller/blueprint_author.rs#L664)。
去掉 I/O 不等于局部修改成本已与全文规模脱钩。

### F4：Web CPU 后台隔离仍未实现（P1，已批准但未完成）

[ProjectTaskHost](../../project/src/task_host.rs#L234) 使用 `spawn_local`；图片、
高斯解码和恢复补丁编码仍在浏览器同一主线程中执行。异步读取可以让出等待
时间，不能让同步解码离开主线程。Web 已能启动不等于大资源和连续编辑没有
长任务。P7a 与 P8b 的 Worker、消息身份、预算、故障和租约验收仍需完成。

### F5：资源复用仍被全局变化和可见范围过度失效（P2，存量问题未关闭）

- [图片刷新](../../app/cell_editor/src/project_controller/images.rs#L257) 在全局
  ProjectRevision 改变后直接清掉所有像素。无关蓝图/场景修改也会造成未变
  图片重新读源与解码；后面的 `retain_versions` 已没有旧值可保留。
- [缩略图授权保留](../../frontend/asset_preview/src/thumbnail_policy.rs#L79)
  以仅含 visible 项的 resources 过滤整个缓存。图片滚出可见范围便丢掉内存
  缓存，即使预算尚未满；返回时至少重读磁盘，写入未完成或失败时会重新生成。
  “生成兴趣”与“缓存授权集合”尚未分开。

策略下沉本身正确，但上述行为被原样保留，不能将 P6/P8 的缓存复用目标标为完成。

### F6：完整功能模块与声明式界面仍只完成部分（P2，实施缺口）

[模块注册](../../frontend/shared/src/lib.rs#L157) 能贡献描述、匹配规则和静态
模板，但还没有完整文档生命周期/Inspector provider。简短类型化路由可以
保留；当前问题是 Scene 工具、播放、相机与 Draft 行为仍由 app 多处解释，
而不只是转发领域意图。

Blueprint/UI 的 palette XML 仍各是一个自定义叶；搜索框、滚动区和折叠分组
实际在 [Blueprint](../../frontend/blueprint/src/blueprint_palette.rs#L199) 与
[UI](../../frontend/ui/src/ui_widget_palette.rs#L26) Rust 中创建。Scene 两条
工具 strip 的普通按钮也仍硬编码。专用画布、Gizmo 和虚拟列表作为叶节点是
合理的；普通搜索、分组和按钮尚未达到计划要求的模板可读性。

Inspector 增强尚缺 Blueprint 数字 step/format 与逐字段诊断、UI 四边 Margin
联动、Scene 行重置/缩放比例锁。中立资源图读取还依赖 `scene_editor` 的
Loader；磁盘缩略图仍是原始 RGBA 与按路径逐出，没有访问 LRU。

### R1：高斯共享缓存预算存在误拒绝风险（P2，代码推导，待运行复现）

[资源缓存](../../editor/resources/src/resource_cache.rs#L402) 对所有 PLY/KSPLAT
按最大 500,000 点的双容量预留，而非先按有界头信息估计实际点数。
[reserve](../../editor/resources/src/resource_cache.rs#L704) 会按这个上界拒绝
任务：默认 decoded 上限 768 MiB、约 600 MiB 已被活动消费者持有时，一个
很小的 PLY 也可能在解码前被约 225 MiB 的预留阻挡。建议用受验证的来源头
建立预算，输出仍按实际容量复核；本次未运行压力复现，不能当作已复现错误。

## 已核实的成果与阶段判断

| 目标 | 当前判断 |
| --- | --- |
| 三域核心与 frontend 分离 | 有效；Blueprint/UI 语义请求规划真实下沉，无新增第二套作品权威 |
| 文档三层结构与主工具栏模板 | 生产入口真实挂载，非示例；完整生命周期仍有双所有者 |
| 声明式 Inspector 与公共小控件 | 主要字段已经落地，KeyedFieldRows 有多个真实消费者；Effect 需修回归 |
| Browser/Preview 模块 | 模型、材质、图片、缩略图策略已有实质抽离；中立读取未归位 |
| CPU/GPU 资源复用 | 已有共享缓存与消费引用；失效粒度和压力预算仍有问题 |
| 内存优先、保存期间继续编辑 | 仍为测试模式和准备边界，未达产品退出条件 |
| Native/Web 响应性能不退步 | 证据不足，未完成规定的多组同条件 P50/P95/P99 对比 |

`app/cell_editor/src` 在计划基线 `2d039d76` 为 72 个 Rust 文件/50,057 行，
当前为 73 个/51,081 行，均**包含测试**。新增回归会增加行数，因此不能据此
判定重构变差；但也不能宣称 Host 已明显收缩。当前 `project_controller.rs`
7,756 行、`ui.rs` 4,630 行、`editor_documents.rs` 1,826 行，仍能定位到上述
领域行为和重复同步，而非只有平台装配。

## 本次验证及范围

- 环境/LFS 实体、锁定工具链、依赖边、文档链接、格式及 diff 检查通过。
- `asset_preview` 图片策略 3 项、缩略图协调 3 项通过。
- `cell_editor` Effect 绑定 6 项通过/1 项 GPU 捕获显式忽略。
- `cell_project --features memory-first-authoring --test session_edit` 2 项通过。
- `cell_editor` wasm 检查通过；保留原有 `WebProjectSession.database` 未使用警告。
- 默认 Native dev Blueprint 小夹具的单属性探针本次一例：前台提交约
  **1.52 ms**，至 Controller 完成约 **71.83 ms**，零前台项目查询、一次
  worker delivery。它不是 P99、不是真实窗口最终呈现延迟，也不是同条件
  重构前后对比，不能据此宣称已经达到亚毫秒目标。

本次没有重跑 workspace 全目标、Native/Web 窗口交互、IME、动画特效实际
映射或多资源压力；既有截图和历史 279 项整包结果没有冒充此次复验。

## 建议收尾顺序

1. 修 F1/F2，并增加能统计实际重建次数、确认最终映射的回归。
2. 收敛文档同步所有权、剩余普通控件模板与 Scene 领域交互归属。
3. 完成 P8b 保存并发、恢复及三域完整接入，再切生产默认内存路径。
4. 完成 Web CPU Worker、缓存再授权与压力预算。
5. 用同一真实工程、同一显示质量和构建模式完成 Native/Web 交互与至少五组
   性能对照，再交用户手工验收。当前不建议再做一轮无明确退出条件的文件拆分。
