# 场景加载与属性稳定性

## 状态边界

场景作者描述先形成完整授权快照，模型与纹理随后按资源驻留批次读取。
资源驻留不是作者修改：批次进度只更新 BottomBar 和视口输入，不重绑属性区、
不清除焦点、不将工具栏在可用/不可用之间反复切换。首次作者快照及终态仍正常刷新。
导入等尚不支持抢占的操作，在整段资源加载期间保持稳定的不可用状态。

`has_pending_operation` 保留原来的物理任务安全门禁。Scene 的呈现使用
`has_pending_author_operation` 与 `scene_edit_ready`，不把 payload busy 当作作者 busy。
资源读取中的场景编辑只允许一个明确确认的请求等待：记录原 Project/Scene/generation、
项目与作者 revision、选择以及类型化参数，取消只读任务并消费回执后，再走原来的
`execute_scene_edit` / prepare / apply。选择、版本或权限失效会拒绝；没有静默重定向、
写 future 取消、无限队列或未知结果重试。缓存可写状态仅用于呈现，不代替 Session 授权。

## 资源会话竞争与加载终态

场景描述和资源批次使用 `project_controller/scene_read_retry.rs` 的窄读取包装器。
它委托原 `ProjectSceneReadPort`，每个异步作者、目录、版本和载荷读取阶段仅对 `Busy`
沿用运行输入的有界退避：最多 9 次尝试、累计 752 ms 等待，保持相同项目、版本、
资源角色、字节预算及取消令牌。已完成阶段不因后续竞争而重读；每次仍经正式授权。
原生等待由已有 ProjectTaskHost 的后台任务承担，Web 等待由浏览器 timer 承担，
任务完成后使用宿主唤醒并消费回执，不依赖窗口持续重绘。

取消、权限拒绝、版本冲突等非 Busy 错误立即结束。作者读取后的游标查询若暂忙，
保留 Busy 错误码，不把查询失败当成已证明的作者版本变化。持续 Busy、缓存准备错误
或其它失败返回加载终态，释放 pending 并保留最后成功画面；用户可通过“刷新”重新读取。
不再采用“丢弃计划 → 重读描述 → 重置重试次数”的循环，也不保留等待重绘的重试期限。
这里的 752 ms 是单阶段退避时间，不含资源读取与解码耗时。

## 属性显示交接

显示优先级：当前 Draft → 已提交待确认的 Transform → 最后授权快照。
正常提交不能短暂回到旧值或默认的 0/1；输入保持焦点，提交期间暂时只读。
Inspector 复用 Gizmo 的临时视觉覆盖，视口先显示候选变换，不能把该覆盖当作作者事实。
写入与随后快照重读都完成后才交接；明确失败只清除临时显示，绝不发补偿式作者写入。

Scene 属性页复用共享 Inspector。位置、旋转、缩放各用一行紧凑 XYZ，数字控件按轴独立订阅，收起后卸载三行，
移动时只更新视口，展开后读取当前变换。展开状态下，Gizmo 与数字输入使用同一投影，
单轴修改只触达对应数字控件。可在桌面启动时设置 `CELL_INSPECTOR_TRACE=1`，观察每次变换投影的
字段读取、实际控件写入和行的挂载变化。

目标身份与版本校验分开：项目、场景、实体决定 owner；revision 仍用于取消过期 Draft
和阻止旧请求写入新版本，但不通过 disable/enable 重置控件。`InputNumber::cancel_edit`
只取消编辑缓冲与手势，不提交、不改变 enabled、不清除焦点。
无变化的 Transform 不进入事务；其它修改仍保留原来的单次 Command/Undo 语义。

本修复缩短的是可见反馈等待，未宣称消除 Session 持久化或完整描述图重读的成本。
进一步性能工作应分别测量 prepare、apply、descriptor refresh 和 GPU 呈现耗时。

## 回归与人工测试

自动测试位于 `src/ui/scene_stability_tests.rs`：跨批次焦点/按钮稳定、等待 IO 时数值与
视口不回退、普通提交逐阶段交接、等待期间切换选择、拒绝第二个写请求、无变化与非法变换。
InputNumber 的独立测试验证取消手势不改变焦点与可用性。

```sh
cargo test --locked -p cell_editor --lib scene_stability
cargo test --locked -p cell_editor --lib ui::scene_tests
cargo test --locked -p eui --lib owner_reset_tests
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

人工在 Desktop 与 Web 各测试一次：打开需要多批次读取的场景，确认只有底部进度变化；
连续观察创建实体/放置 Prefab 与属性区。将位置从 1 改成 25 并确认，检查数值和模型
不先跳回旧值或零。再测试撤销、保存重开、等待期间切换场景以及只读会话。
自动状态测试不能替代真实窗口和大工程的视觉验收。

资源竞争回归位于 `src/project_controller/tests/scene_read_retry_tests.rs`：后段 Busy
恢复时前段载荷仅读取一次，无窗口帧也可结束；持续 Busy、取消与权限拒绝均保留作者
版本和历史。`tests/mod.rs` 另验证失败释放 pending、保留画面，以及手动刷新恢复。

## Web 临时借用与权限显示

WebResourceCell 在作者读写期间可能使 access_mode 暂时返回 Busy。这不等于权限撤销：
仅在本控制器持有运行中任务且错误为 Busy 时，显示层沿用派发前的可写状态；
明确只读、PermissionDenied、故障及空闲时的 Busy 均不使用该回退。
Inspector 与 Gizmo 使用同一呈现规则，作品提交仍经过 Session 的实时权限校验。
相关纯状态回归位于 `project_controller::scene_edit_queue::access_tests`。

材质 Inspector 的共享测试夹具仍断言迁移到旧 Effects v4，而应用已经注册 Gaussian v5
适配器。本分支将夹具的精确版本断言更新为 `SCENE_GAUSSIAN_SCHEMA_VERSION`，
保留其余迁移、权限、输入归属、撤销和保存重开断言，不跳过材质交互测试。
