# Scene Animator 对象函数

组合根的可信内置库 `org.cell.scene_animator` 使用 namespace
`01a8f594-5302-448d-add9-91eff0badcdc`、版本 `1.0.0`、实现发行
`cell-scene-animator-1`。`read_seconds` 是 HostEpoch Query Function，能力为
`animator.get_phase`；`seek_seconds` 是无 Query epoch 的 Write Function，能力为
`animator.seek`。二者均声明 Animator 上下文，使用 Number 表示当前 Clip 的局部秒数。
读写沿 Runtime 已验证的对象 proof 到实际 Scene 驱动，不通过节点参数传入运行时 handle。

本版只授权 Scene Owner 和 Scene endpoint。Prefab endpoint、错误对象类型、错误来源与旧对象
均拒绝。读取返回当前真实采样秒数，定位只接受有限且处于 `[0, duration]` 的值；定位不改变
另一个 Animator。既有类型化 Animator Host 节点保留并共用同一驱动。

## 作者与运行边界

Scene Logic 中先通过 `behavior.binding_create` 创建 LocalTarget，再通过
`behavior.local_bind` 将其绑定到完整 Animator ComponentRef。LibraryCall 的“对象绑定”与
输入值分别保存，确认沿原 Project Command；临时选择和参数 Draft 不拥有作者正文。
Inspector 元数据来自相同 Project、Scene、项目修订和作者修订的只读快照，经过
`BlueprintInspectorMetadata::new(...).with_library_bindings(...)` 校验；迟到快照不会标记为就绪。
定义与对象类别从同一次完整所属作者读取派生，随 Blueprint 作者快照交付，不从独立异步的
渲染 Scene 快照拼接。标量回执只在完整 Diff 证明当前图内标量变化、且实体/组件、slot targets、
绑定种类、requirements 与 imports 身份均未改变时保留该类别投影；其他变化重新读取并派生。
Bridge 的 `editor.ui.observe` / `editor.ui.select_node` 开放已载入的 Scene Logic，保留原来源、
图、表面与观察代次 guard，切出 Logic 后旧观察失效。

运行冻结精确库合同、绑定 plan、来源和可执行实现。App 按明确的 UiWidget/Animator 上下文类型
分发，各自重新校验确切可信发行。对象授权仅共用当前 Run 身份；UI 与 Animator 分别拥有代次，
Animator 的读取和定位开关独立，原 `run.ui_value.revoke` 的身份和读写一起撤销语义保持。
暂停不推进 Scene 或普通 VM；显式调试继续使用原 Runtime debug scope。

真实普通帧的 `Scene.advance` 返回 `Ok(true)` 后，App 在下一 VM slice 前调用全局
`notify_library_query_changed`。采样或 epoch 更新失败终止 Run。Runtime 自身负责对象 Write、
原类型化 Animator mutation 的 checked epoch 预检及 callback 后失效。

## 撤权与自动化

输出面板的“撤销动画读取权限”和“撤销动画定位权限”复用已有授权按钮视图，并调用与 Bridge
相同的当前 Run helper。`run.observe` 返回 `scene_animator_access`，包含 `run`、
`grant_generation`、`read_enabled`、`seek_enabled`。撤销一项后代次递增，另一项需使用新代次。
旧 Run、旧代次、已撤项和零代次不能产生新授权。撤权使 pending Query 下次 slice 重新授权，
保留已接纳输出；checked epoch 失败终止原 Run。Stop 和新 Run 不继承旧授权。

Bridge 请求示例：

```json
{"run":"bprun:从当前观察取得","expected_grant_generation":1,"access":"read"}
```

工具名为 `run.scene_animator.revoke`，`access` 只允许 `read` 或 `seek`；必须使用当前观察中的
真实类型化 Run ID。CLI 与 MCP 共用严格解码和 schema，不公开任意 Host RPC。

## 正式来源回归与 QA 项目导出

`ui::library_scene_animator_tests` 经正式 Project 创建、`scene_import_glb` 导入
`fixtures/four-stroke-engine.glb`、Scene Command 创建两个具备 MeshRenderer/Animator 的对象，
再经正式 Binding/LibraryCall/连线 Command、保存和 `start_application_run` 运行。
测试要求冻结来源 `provenance.is_some()`、实际 Model/Clip，并检查读取、定位隔离、pending 撤权、
真实帧跨 slice 缓存更新、完整 Scene 作者 bytes/History/Cursor、新 Run、第二 instance 拒绝及新 Session 重开。
这组无窗口测试不代替 Native/Web 窗口和视觉验收。

中心集成 SDK、Runtime、Editor、真实 SceneHost 和 App 提交后，串行运行：

```bash
cargo test --locked -p cell_editor --lib ui::library_scene_animator_tests -- --test-threads=1
```

仅运行正式项目导出测试时，可设置 `CELL_SCENE_ANIMATOR_QA_EXPORT`；默认不导出，也不覆盖已有路径：

```bash
CELL_SCENE_ANIMATOR_QA_EXPORT=/Volumes/App/codex/cell/blueprint-function-library/m6/b2b/NativeSceneAnimatorQA.cell \
cargo test --locked -p cell_editor --lib \
  ui::library_scene_animator_tests::export_saved_scene_animator_qa_project_from_formal_commands \
  -- --exact --nocapture --test-threads=1
```

中心须将临时目录和构建缓存同样置于 `/Volumes/App/codex`。导出测试先正式保存，排空 publication
和 recovery，关闭原 Session 并等待 writer lease 释放，再复制完整项目字节；不改作者 JSON、ID、参数，
不复制进程 lease。相邻 `.receipt.json` 记录原来源目录、项目与文档修订、Cursor、History、
两 Animator、graph/Binding/library 身份、正式作者操作配方、逐文件及总体 SHA-256。
Native 通过正式 Open 打开导出目录，Web 通过正式目录选择器 Import 同一目录；Run 初始打印
`0.25` 和 `0`，后续普通帧使两个真实动画驱动推进。保存冷重开、控件确认/取消/同选、
视觉位置和双端撤权仍须分别保留实际应用证据。

本版已由中心完成分层回归、Native/Web v3 实际运行、绑定确认/同选/取消、撤权与保存冷重开。
结果、历史失败与覆盖限制见[本版验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-scene-animator-2026-10-16/README.md)，
这些结果不代表后续公开属性、外部 Host、进程隔离或同步 Function 已验收。
