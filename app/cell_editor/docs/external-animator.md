# Scene Animator 外部 Task（M6C3d）

> 历史设计。该独立业务 Task 已退役，文中的 Web 脚本、探针与部署步骤已失效。当前可用接口见 [WASM 函数包](../../../blueprint_function_wasm/README.md)。

独立 `cell.host.animator.task.v1` 将原 BoundObject Animator/BindingId 接到真实外部read/seek
Task。SDK/raw/cap/24字节请求与16字节typed回执的唯一规范见
[Animator Task合同](../../../blueprint_function/docs-animator-host-task.md)。真实 SDK guest 与
独立parent .25/.75 oracle分别为animator_guest/animator_vectors；没有新增target字段或
向WASM传递Runtime handle、grant/source。

Runtime在原Task allocation与ticket冻结完整Run/Owner/Instance、原program Arc、binding
地址、完整plan（预留copy信用后Clone）、BindingId、object、code/endpoint/local source。
实际原VM挂起后才签发无构造器opaque owned permit。它不是跨await保存的borrowed Context；
每次safe point重验全身份、Ready Scene Owner和Scene endpoint，重建短借用原
LibraryObjectContext，并在本次同步HostDispatcher callback中调用原SceneHost。Prefab拒绝。
同Owner其它同步段未释放时单候选背压，既不插入效果也不改变epoch。

read直接取原AnimatorPlayback.sample().seconds，seek直接用原strict checked driver，
不clamp/猜duration/改播放速度或循环状态。seek在callback前checked预留caller与全局Query
stamp，callback后即使失败也失效；已执行而失败不回滚或重放。场景帧advance继续原全局
Query失效，外部回执本身不推进动画时钟。Resume先同步实际Scene model gate再处理候选。

App沿原精确包/source/module/entry与execution grant，另按当前Run的Animator read/seek
业务grant裁决。Native原ScalarReservation两guard沿唯一Supervisor持有到actualreap/原
completion FIFO；Web原Worker单pending Promise，发布animator-task.js，同Store实例的
fuel/deadline不续。主线程安全点持opaque permit，Host callback不重入RunSession。
取消/Stop/Owner退役/debug退役/完成沿原task生命周期清理identity和信用；迟到响应不复活。
父typed失败保留至平台实际终态，之后权限变化也不能遮盖更早的系统失败。

## 中心实际门

初稿阶段仅有格式/diff/JS parser及Node25生命周期门；后续实际组件和窗口证据分别保留其
原source，不把初稿阶段的缺口或旧绿色改写为新Main执行。本轮Main按C3c提交07c5b24a+
80路径接入、9561冻结源3eb917c2…；Native2890与有效Wasm9059输入严格等价，原产品/
helper30e、目标cfg、模块正文及原组件范围保持。当前是静态继承收口，没有新Main测试、
Cargo/Trunk或新二进制。原App19、Scene2、r06export1（原1PASS3FAIL组）、Console1、
r07Actor3分别留原退出码，不合成MainApp24。实际门和继承证明见
[本版精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-animator-c3d-2026-10-17/README.md)。

原Runtime回归涵盖实际VM/注册表/plan scope、完整plan变化、对象替换、当前授权、Pause、
Prefab、一次op、checked epoch/partial failure及同Owner同步段背压；scope与原组保持。
受控标量Host/Node参考探针不能代表正式Scene窗口验收。

实际App门在 `ui::library_external_animator_tests`，4项均显式ignored，需中心构建新pinned
helper、同一真实SDK guest经正式pack封成cellfn后提供 `CELL_ANIMATOR_HOST_QA_PACKAGE`：

```sh
CELL_ANIMATOR_HOST_QA_PACKAGE=/Volumes/App/codex/cell/blueprint-function-library/m6/c3d/animator.cellfn \
cargo test --locked --offline -p cell_editor --features memory-first-authoring --lib \
  ui::library_external_animator_tests::external_animator_actual_two_targets_once_and_complete_author_authority \
  -- --ignored --exact --nocapture --test-threads=1
```

正式Project/GLB import创建两真实Model/Clip/Animator、相机、scene.ready、完整ComponentRef
绑定、外部LibraryCall与连线，Save后核对原包来源proof才授予执行。为了将seek正确性与
elapsed time分开，scene.ready先正式Host暂停两Animator，再外部read B打印基线，外部
seek A=.25，外部read A/B；期望三次Print为B基线、.25、同一B基线，同时核对完整作者
bytes/revision/dirty/cursor/history不变。没有凭函数名找到默认对象。

`external_animator_real_scene_range_rejection_is_input_and_never_clamped` 正式改seek=-1，
验证真实SceneHost typed Input及成功链不继续；`external_animator_pending_seek_revoke_and_stop_never_apply_or_retarget`
在真实helper已提交的seek intent到达父、尚未调用SceneHost时，以cfg(test)暂停该安全点，
撤销原Run seek grant后恢复，验证Permission、无成功seek打印、完整作者不变及Stop迟到清理。
此测试暂停开关不进入生产构建，也不制造SDK回执或proof。

`export_saved_external_animator_qa_project_from_formal_commands` 使用
`CELL_ANIMATOR_HOST_QA_EXPORT` 原字节导出正式保存项目及完整文件sha256回执；后段正式
恢复两Animator→Delay2秒→新的外部read Task各取一次真实推进秒数。它不会把前一次Task
输出当作重新取样，也不覆写现有QA。包grant不持久化，Native/Web冷重开仍须正式授权。
Bridge复用 `run.scene_animator.revoke` 原Run+generation+read|seek，没有GUI独占能力。

原SDK/Runtime/App/真实Native/Worker各组件门按原scope登记；实际窗口两对象、五值、
Stop/Save与冷重开另列。窗口未提供的范围拒绝、撤权、Pause/Resume专项不由自动门或
正向采样代替。Root本轮固定14资源产品first/cold已完成实际收证；下节列产品绑定与可见事实，
不扩写为未提供的专项窗口或新Main构建。


## 原Native实际身份与旧负例

原r07Native/Bridge产品10文件hash/size和4strict签名已由中心实际复核；Native2890输入
hash8d03cd9f…仅cfgtest三模块声明顺序机械正规化，模块正文/路径/macro scope等保持。
可信helper为30e0685c3f80d37b12786f0e0c8fa4a7fa98d023870308beb9b6f85c308c6713，
不重签或借后继88替代；不宣称整份Main源码与旧全局源码相同。

诊断r03 PID8137/instancebeea03ca-12d6-49b9-a04a-ea43653f8197、Run
bprun:01a147e5-0306-7b83-ba6c-10d12f0aee2c启用RUST_LOG诊断；普通cold PID9144/
instance3f929c37-5e2f-4bb3-ab5b-79212fb45d23、Run
bprun:01a147e9-3d9c-7bf0-a342-2ea5ceff4268移除RUST_LOG，两轮complete且监督进程exit0。
同产品/完整作者基线，每轮8完整Query精确、next_cursor=null；原QA/副本77文件及目录拓扑
保持，Stop/validated空Save/各会话history/cursor精确。跨session cursor UUID不同不称相同。
五Print是各轮实际采样，完整A/B ComponentRef映射来自正式QA，不按名字猜对象；不主张
精确2秒、首B必为0或跨target同时采样，也没有Bridge机器Animator秒数/Console读取证明。

原r01clean默认Blueprint的saved_revision=None触发已知打开拒绝；正式DesktopProjectStartup
新进程明确绑定副本，不通过Save/discard改作者绕过，不伪造成功open。原r02已Stop但仍缺
实际UIproof、AX/present异常未接受且原因未证。r03诊断成功和普通cold成功保留各自身份，
不能据此宣称RUST_LOG/焦点/GPU/时序是根因，或已经生产修补。

## 当前固定Web产品与实际窗口

Main有效Wasm9059输入hashed09f8cb…与已修Hostwrapper的固定14资源产品严格等价。
该物理产品原全局身份为C4+Hostfix；NativeC4位于专属Nativebin/非wasm process模块，
不进入当前Main或Wasm。cfg/目标/原buildflag及完整资产证明是复用依据，不能仅凭没有export
猜测内部代码缺席。原JS87/Rust链2保留旧scope，无新MainNode/Trunk/编译。

原02c68候选Web的first/cold/StopSave另留原身份。Root已将18135切向固定14文件产品并核对14HTTP，同ActorQA新首轮Run可见suffix79bd5a5cbd4b，
Owner3eebc6158872/1，Console0/.25/0/2.468784984201193/2.4369099866598845；
真正reload/正式Open完整project验证后cold0873d266f5dc、Owner089fff9f04f7/1，
Console0/.25/0/2.4555199975147843/2.4173549925908446。两轮均先未授权拒绝再确切7cb授权，
两个模型可见，Stop与无更改Save完成。原6图路径为4唯一图，StopSaved和拒绝图各有samebytes别名，
公开lineage，不计作6独立截图。每轮仅一runtime帧，不称时序运动；采样非作者值、非严格延时，
不要求A/B同时采样，也不把原productglobal身份重标成新Main构建。
不能以旧candidate窗口或Node参考Host探针替代。Web机器完整Query/history/cursor没有时不
借Native结果补填，日志截图也不冒称机器Animator采样。
