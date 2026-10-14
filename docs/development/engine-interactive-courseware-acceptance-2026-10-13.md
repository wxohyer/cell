# 内燃机交互课件阶段交付与验收

本文记录 2026-10-13 的实际实现、项目发布与验收边界。设计依据是
[已批准实施方案](engine-interactive-courseware-plan-2026-10-13.md)。编译、命令回归、
无窗口运行、GPU 画面和真实窗口交互分别记录，不相互代替。
收尾继续推进至 2026-10-14；为保留引用，原任务生成物目录与文件日期不改名。

## 正式作品与作者边界

正式作品位于 `/Volumes/App/Cell Projects/EngineLesson.cell`，作者工具及独立 Git 仓库位于
`/Volumes/App/Cell Projects/EngineLesson.source`。运行作品不需要 Unity、作者工具或 FFmpeg。
模型来源是 `Petrol_Engine_512_Repeat_Animated.glb`，气体依据用户选择的 Unity
`EngineGasLabVisual1/Assets/EngineGasVisual.unity` 体积版。

项目 main 为 `Main.eui`。其 `ui.mount` 蓝图加载 `Main.scene`，保存 Scene Owner handle，
调用 Reset 后启用控件并开始私有 RefreshTick。Scene 的六个公开接口为
Reset、Play、Pause、Locate、SetSpeed、GetPhase；Animator 和音源句柄留在 Scene。
运行时合成底层 3D 与透明 HUD，当前不是 UI 布局容器中的独立 SceneView 子控件。

教学文字、四冲程时序、模型锚点、燃烧配方、灯组、相机和音频控制均属于项目。
Cell 核心只提供通用 Scene、Effect、AudioSource、蓝图、授权读取、Command 和渲染。
旧机械参考已退出 `cell_3d` 生产 API，仅保留在明确的验收模块。

单个 Scene Animator 驱动机械和 Effect clock，Prefab 没有第二个 Animator。周期为 8 秒、
720°；阶段定位为 0 / 2 / 4 / 6 秒并暂停。单步按 1/60 秒步长移动，不把连续暂停的
分数时刻吸附到帧栅格。0.5 / 1 / 2 倍速由项目蓝图控制。

## 独立阶段提交

Cell 核心分支为 `codex/engine-interactive-courseware`；下表均为本地独立提交，没有推送。

| 阶段 | 提交 | 完整行为边界 |
| --- | --- | --- |
| V0 | `63955868` | 完整 ImportRecord 的缩进空白超限时使用紧凑编码，保留原内容与预算 |
| V1 | `f275d588` | 课件专属机构数据退出生产内核，保留 QA 参考 |
| V1b | `0cdf019b` | 动画菜单按通用名称与完整稳定身份排序 |
| V2 | `4e463f71` | 通用剖切、有限气体体积与全部渲染调用方 |
| V3 | `26e29e95` | Effect / 剖切 Inspector、Draft、一次确认与保存重开 |
| V4 | `7be37ede` | 严格验证 Published pin 与冻结 Author 投影之间的来源证明 |
| V3b | `43a175cb` | 配方临时交互进入自动保存静默门禁，恢复日志继续同步 |
| V5 | `1587f1a9` | Scene 描述与载荷阶段保留进度，暂时 Busy 等待后继续原请求 |
| V5b | `c738b24d` | 测试 fixture 显式发布初始化并等待恢复日志；保留原交互、版本与保存重开断言 |
| V5c | `b5312360` | Recipe 测试准备走完整 GUI 帧，等待请求文档的活动 Grid 与原语义模式按钮 |
| V5d | `c82779ca` | Gizmo 测试用现有 writer 屏障固定待写阶段，恢复后验证真实作者交接 |
| V6 | `b2085cf9` | 增量内嵌蓝图后明确延后 UI 投影，Layout 正规恢复，UiSave 使用同资源当前作者租约 |
| V6b | `5f7412b0` | 资源组合表单测试在最后一帧后检查完整来源、读取和发布就绪 |
| V6c | `334bb1c8` | 缩略图测试先正式发布导入资源并完成恢复，再捕获冷热缓存身份 |
| V6d | `d6db9db2` | 材质范围失败测试局部发布初始化、完整 GUI 帧及完整 Draft Begin 来源就绪 |

V5 精确源码 tree 为 `1f41002179af62035eb5567e5966cd4d0efd2260`。每阶段使用独立
index tree 导出验证；不能以仍含后续改动的工作树测试代替中间提交的编译。
V5b 精确 tree 为 `bb3cc66e3ee3726ce8c84c4097d8ef471a929973`，只修改三个
`cfg(test)` 文件；V5c 也只修改 `cfg(test)` 准备 helper，保留原 15 秒 deadline 和真实
语义激活路径。V6 回验开始前的旧正式 Native 应用对应 V5；最终 Native 正式应用与
Web 都已更新并实际验收 V6。V6b、V6c、V6d 仅修正测试准备，不改变 V6 生产包行为。

课件作者工程另有独立分支 `codex/engine-lesson-authoring`：

| 阶段 | 提交 | 内容 |
| --- | --- | --- |
| 课件 V1 | `43d1e8e` | UI 入口、公开 Scene 控制蓝图及项目资源 |
| 课件 V2 | `8c2570f` | AudioSource 组件、循环运转音效与蓝图联动 |
| 课件 V3 | `8d84c5e` | 默认透视 / Orbit 相机及工作室面光源 |
| 课件 V4 | `537a04f` | 记录正式音频和相机阶段的发布、重开与保留范围 |
| 课件 V5 | `0494011` | 操作说明同步最终 Web 点击、相机验收及 GUI 保存重开边界 |
| 课件 V6 | `507091a` | 记录 Effect、UI 文案的新窗口重开，以及当时蓝图保存的待验收边界 |
| 课件 V7 | `5a7afed` | 记录新 V6 Web 蓝图保存重开与旧 Native 完整运行基线 |
| 课件 V8 | `65a9ec1` | 记录新 Native 标题正常保存与再次锁屏前的明确检查点 |
| 课件 V9 | `7931b1b` | 同步材质测试局部准备验证与最新完整门禁边界 |
| 课件 V10 | `d6bdfba` | 记录 d6db 精确代码完整 1196 / 0 / 33 门禁通过 |
| 课件 V11 | `60c9ce3` | 记录 Native 蓝图正常保存和布局刷新回验，以及 Effect 输入前的锁屏检查点 |
| 课件 V12 | `0e2ff79` | 记录 Native 标题、蓝图参数、Effect 的整应用正常退出重开验收 |
| 课件 V13 | `ba4fb6c` | 记录重开后新Run、正式原应用V6更新与1188文件保全交付 |

`.cell` 作品使用自身 ProjectRevision 和发布历史，没有把整个二进制作品放入核心 Git。
PR32–34 的用户设置历史保留：图标改为 simulation，main 先改 Scene 再改回 UI。

## 音频与观察配置

运转声音使用 Joseph SARDIN 的 [Small gasoline engine 0966](https://bigsoundbank.com/small-gasoline-engine-s0966.html)，
其来源页标注 CC0；[许可页](https://bigsoundbank.com/licenses.html)允许加工与再分发。
项目保存的成品为 8 秒、48 kHz、单声道 PCM16 WAV，摘要为
`85a92545a531b181090e78c1aaf1fd1e7a8a8bdb13ec43e2071decb26d11e316`。
稳定运转段经过滤波、循环交叉渐变及电平处理；没有检测到削波样本。

普通 AudioSource 挂在发动机宿主实体，2D、循环、关闭自动播放、单声部、音量 0.35。
Play 恢复并启动声音，Pause 暂停，Reset / Locate 停止声音。SetSpeed 在两项副作用前
检查 0.125–8 范围，有效值同送机械速度与音高，越界不调用任何 Host 命令。
没有 AudioSeek，定位后下次播放从音频循环起点开始；不宣称单次点火的采样级声学同步。

默认相机是 Perspective 40°，near / far 为 0.01 / 3 米；eye 为
`[0.085, 0.18, 0.60]`，target 为 `[0.03, 0.15, 0]`。
Orbit 距离 0.25–1.8 米，无惯性：视口空白处左拖旋转、Shift + 右拖平移、滚轮缩放。
相机导航只改变临时观察状态；修改默认 Camera / Orbit 字段需确认 Command 并保存。
工作室采用三个普通 Area Light：暖色主柔光、冷色补光与暖色轮廓光。

## 项目发布与当前证据

正式音频阶段从 PR34 保存到 PR37，新增一个音频资产。85 条作者命令完成后只读重开，
UI 字节、六个接口、原节点与组件、非 Scene 资产版本保持；原 573 个发布对象和历史文件
未变。重开后的真实 SetSpeed 图以十个输入编译并执行，三档、边界及越界检查均通过。

正式相机灯光阶段从 PR37 保存到 PR38，接受 11 条 Scene Command 并只读重开。
重复应用为 PR38 → PR38、零 Command、零保存。主 Camera、Orbit、AudioSource、
Animator、Effect、UI、蓝图及原资源 pin 身份按阶段约定保持。

其后的正式工程出现新的模型导入并推进到 PR39，原课件 UI、Scene、Effect 和 WAV 正文
未变；新增资源保留，没有用 PR38 覆盖。独立 Native 作者副本也出现新的导入和 Scene
编辑，推进到 PR40，来源未确认，保留原始记录并停止该窗口的验收写入。
后续只读复核该 Native 副本已经推进到 PR43，正式工程仍为 PR39；旧副本保留，其应用已正常退出，
新的 Native 验收从已核实的 PR38 冻结来源另建副本。

| 证据范围 | 已确认内容 | 边界 |
| --- | --- | --- |
| 领域与 Command | 导入预算、剖切语义 / Diff、撤销、保存重开、参数 Draft 与严格 pin | 不等于窗口点击 |
| 分阶段 GPU | 体积、线性深度、剖切与阴影回归使用实际 Metal | 单帧完成耗时不是持续 FPS |
| 正式 PR34 只读采样 | Animator 与 Effect 同时刻，活塞 / 两阀后代 draw 矩阵误差 0 | 0 与 4.05 秒本来均接近上止点 |
| Native PR34 | 四类 Owner Ready，诊断空，Run Stop 完成且无作者历史变化 | 电脑操作超时、输入门禁阻止后续点击，不计通过 |
| 最终 Native / 当时正式 PR38 | Focus → 重观察 → Activate 做功 360°，原图显示上止点与橙色燃烧；压缩 180° 输入和状态成功 | 180°没有新图，其他控制、声音播放、相机手势与作者 GUI 重开未验证 |
| Native 独立 PR38 / 旧生产 0d | 四阶段、Reset、反向 540° → 0° 清旧燃烧、±1/60 秒步进、三档 SetSpeed / Play / Pause；实际像素鼠标 Pause 使角 199° 与音频游标 2.14275 秒保持；实际 Orbit 与双向 Wheel 成功 | 1084 个作者文件全部未变；不当作 V6 作者保存修复回验。Pan 接口不支持 Shift＋右键组合，未实测；公开音频接口无 Voice 数量或 Pitch，声音游标推进不是耳听证明 |
| Native V6 作者 / 独立 PR38 → PR39 | 实际 Label Inspector 修改标题为“四冲程汽油机 · Native V6 验收”，单次普通“保存界面”后 Dirty → Clean，原图显示“保存 UI”，磁盘发布到 PR39 | 新包 PID69826，签名摘要与 V6 包一致；蓝图只完成原 Click 事件导航，正确速度常量仍为 0.5。尚未修改 Effect、重启或更新正式 App，不计作者完整重开通过 |
| Native V6 蓝图作者 / 独立 PR39 → PR40 | 从原 Click 进入正确处理器，Inspector 高级字段核对 X1730 / Y5720 后确认速度 0.5 → 0.75；单次普通 UiSave 后 Clean、原图“保存 UI”。切回 Layout 显示 UI Revision40 / 已保存，没有读取遮罩 | 磁盘独立确认 Project PR40、速度 0.75、相位阈值仍 0.5、154 节点 / 150 连接。UiSave 与 Layout 修复已实际回验，应用退出重开尚待完成 |
| Native V6 Effect 作者 / 独立 PR40 → PR41 | 消光 180 → 160 候选后取消恢复 180，原作者摘要和 PR40 不变；再次 Enter 确认候选，实际像素鼠标 Apply 后 Dirty，正常自动保存发布 PR41 / 消光160，Effect Clean | 普通 CmdS 回执 NoChanges 只表示已经保存；此前 AX Apply 未生效和 NoChanges 原始记录保留，不计成功 |
| Native V6 正常退出重开 | PID69826 正常退出后同 App / 同 QA 工程重开为 PID78939；实际 Inspector 重新读到验收标题、正确速度0.75 / X1730 / Y5720、消光160，图仍154 / 150 | GUI 三项保存重开通过。副本后来新增未知来源的 bool 节点 presentation 位置变化并发布 PR42，语义 bool / 原值与连接未变，保留不擦回；新 Run 另验 |
| Native V6 重开后新 Run | 实际鼠标做功360°，原图 / 公开角度对应，四个 Owner Ready、零诊断；保存0.75的按钮、Play / Pause经公开 UI Focus / 重新观察 / Activate completed，音源播放且游标推进后暂停；正常Stop及退出QA | 公开 UI 补验与实际鼠标原图分别记录；音频游标不是耳听或实际Pitch测量 |
| 正式原 App V6 升级与运行 | 官方受管理更新同Bundle ID / 图标 / 正式Startup，新PID81677，原标题实际鼠标做功360°，Scene / Prefab / UI / Application全Ready，零诊断、source_stale=false、author_history_changed=false；正常Stop后留Main.eui Clean编辑窗口 | 正式PR39及1188既有文件全部字节一致，仅新增正常session.lock与心跳；QA不回写正式。首次冷加载HUD和Busy原始记录保留，未重启原挂载 |
| Web 既有构建 / PR31 副本 | 四阶段实际点击、正反定位、播放暂停、参数 Draft 取消与 Apply | 19 张图保留；新接管独立重开及最终新项目另验 |
| 最终 Web / PR38 只读来源 | 实际点击四阶段，文字、角度、机构姿态与气体颜色对应；播放推进、暂停 537° 的两图相隔 41.578 秒字节相同；视口拖拽旋转及滚动缩放成功；新重开后 ±1 帧前后定位成功；反向进度定位最终为 90° / 进气 / 蓝色混合气，旧橙色点火清除 | 进度定位保留 UI RefreshTick 过渡帧，不宣称每帧零延迟同步；蓝图参数的 GUI 修改重开另验 |
| 最终 Web Effect 作者 | 真实保存值 180；160 Draft 取消恢复 180，再明确 160 并 Apply；关闭旧标签页、从同 origin / ProjectId 新标签页重开后作者字段仍为 160，新的 Main.eui Run 做功橙色燃烧可见 | 修改的是消光系数。手动 Save 回执 NoChanges，表示此前已保存，不把该点击计为新的发布；没有猜测浏览器 ProjectRevision |
| 最终 Web UI 作者 | Inspector 主标题加“ · 验收”，Enter 确认，“保存 UI”回执成功；关闭标签页、从同项目新标签页重开后作者画布保留文案，新 Run 也显示验收后缀 | 显示的 UI Revision41 / 已保存只按 UI 范围记录，不推断为 ProjectRevision；蓝图参数继续验收 |
| 课件音频与相机副本 | Command、保存重开、真实图 VM、Perspective / Studio Metal 两帧 | 设备可听声音和鼠标导航另验 |

最终 Core 的默认七包严格 clippy 通过。完整 App / pathtrace 的首次运行是
1166 通过、23 失败、33 ignored，原始报告保留。SceneDrop / SceneMaterial 初始化未发布、
Blueprint 测试更换读取提供方前恢复日志未完成的问题以测试前提修正处理，没有修改生产
逻辑；V5b 精确 tree 的 Blueprint 10 项、SceneDrop 10 项及 SceneMaterial 3 项全部通过。
其它原失败已各自定向串行验证，最终完整 1222 项以同一隔离 tree、两线程复跑得到
1188 通过、1 失败、33 ignored，耗时 1326.68 秒。唯一未关闭项是 RecipeTrace 工作台
测试的 `mounted trace mode button`，完整运行与独立串行结果存在差异，继续定位实际
按钮准备阶段；不能以定向通过替代完整 suite 的失败，也不能宣称完整门禁已通过。
随后原例精确单独运行也复现失败；只读源码证明 helper 丢弃了 `UiFrame`，没有经过
正式 `process_frame` / 文档 reflow，也没有验证所请求的可见文档。V5c 修正测试准备后，
精确 tree 的 Recipe UI 4 项、自动保存静默 3 项、文档生命周期 15 项通过。最终完整
1222 项同树两线程复跑为 1188 通过、1 失败、33 ignored，耗时 1138.73 秒；RecipeTrace
已在该完整运行通过，唯一剩余失败改为
`released_gizmo_pose_survives_busy_and_old_snapshots_until_author_handoff` 的
`released pose remains visible`，继续定向检查实际 Draft / 作者 handoff 状态。两个完整
结果属于不同源码，分别保留，不能互相覆盖或将定向通过合并成完整绿色。
V5d 的实际诊断显示三次完整 GUI 帧后，作者 revision 已由 4 到 5，真实位置为
`[1.4220334605186231, 0, 0]`，所有在途状态均为空：合法交接已经完成，临时姿态应当
清除，原测试却仍假定 writer 待完成。使用现有 test writer 屏障后，精确
`59495003133895ce0af138ec5a4ad6ba6df2f408` tree 的 Gizmo 14、released pose 2、
submitted pose 1、transform lifecycle 7 项全部通过；同树最后完整 1222 项为
**1189 通过、0 失败、33 ignored**，794.81 秒。现有核心完整门禁在 c827 上关闭；
后续真实 GUI 暴露的 UI 投影 / 保存修复为新的独立阶段，不套用这一绿色结论。

V5 时的 Web 已完成上述运行与相机交互；Native 随后完成表中独立 PR38 运行基线。Web 播放手势后
观察到 WebAudio 回调时间推进且无运行错误，Native 音频设备与组件已绑定，但这些不是
耳听录音、暂停静音或三个速度音高的证明。当时 GUI 作者验收仍有蓝图参数待完成：
电脑操作工具曾报告 Mac 已锁定，中断的字段输入未重放。
用户随后选择立即解锁；Chrome 正常连接恢复时旧验收标签页已不存在，使用同一 origin
中的既有 IndexedDB 项目重新打开，先读取保存状态，不重导入或重放未知输入。
其后完成以上 Effect 编辑、取消与新窗口重开；观察到逐字输入只到 1 时没有 Apply，
改用正常粘贴一次完整 160 后再确认，并保留原始输入记录，不把该现象直接归因为生产缺陷。

蓝图作者通过 Layout 选择 0.5× 按钮的原 Click 事件导航到对应速度常量，确认原 0.5 后
正常 Inspector 改为 0.75。唯一 Save 请求后 Logic 的 dirty 标记消失，但 Layout 持续
“正在读取 UI…”，没有明确完成回执；695 秒观察记录保留，未重 Save / close / reload。
当前生产代码的增量 Accepted 路径会延后完整 UI host 投影，先 invalidate 再清
`refresh_requested`；Layout 导航没有恢复读取。已批准以独立通用 UI 投影阶段处理，
保留每个 scalar 不重读整 UI 的边界，在 Layout 需求时正规恢复一次读取，并验证保存
和跨表面晚到完成继续消费。尚未以此源码线索替代实际持久保存或修改重开证明。
进一步确认实际 UI Logic 的 TitleBar Save 仍是 `PrimaryAction::UiSave`，会因旧 UI
投影 error 在 `current_ui_snapshot` 返回 RevisionConflict，可能没有进入保存 lane；
保存修复因此必须覆盖真实 UiSave 入口，不能以另一个 BlueprintSave 调用代替。
独立观察标签页因 writer lease 被产品拒绝，且 GUI 无只读选项，立即停止并只关闭失败的
观察页；原 4222 和 0.75 保留，不抢 lease 或重导入。

V6 两条受控失败回归分别证明真实 UiSave 的保存派发计数为 0，以及 Layout 没有恢复
读取；修复后精确 `62eb4c0fbd4793ebeb1d22a13a1a68cfbd2f63dc` tree 的 75 项去重相关
测试通过，包含旧 Session、同 Session 旧 generation、旧 cursor、晚到 Accepted 和
终止读取错误不自动重试。环境、文档、fmt、pathtrace all-targets、默认严格 Clippy 与
wasm 检查通过。新版本完整 1229 项得到 1195 通过、1 失败、33 ignored，917.55 秒；
新增七项回归均通过，唯一失败为 UI 资源插入表单的
`real_resource_form_stages_slot_name_and_inserts_one_instance_through_project_command`，
状态为“表单来源已退休，请刷新”；c827 的完整绿色保持独立。

V6b 的准备 helper 在最后一帧后重新核对完整来源身份、验证结果和读取 / 发布状态，
保留原 30 秒期限、作者事务、历史、Undo / Redo 与保存重开断言。精确 tree 的 20 项
相关测试通过。V6b 完整 1229 项为 **1195 通过、1 失败、33 ignored**，1070.68 秒；
资源组合表单和 V6 新增七项回归都通过，唯一失败为缩略图的第一阶段
`cold thumbnail lookup timed out`。同一固定二进制的精确单线程原例随后通过；原始
完整失败回执未记录具体 Busy 或 PR 变化，因此没有断言其触发原因已复现。

独立诊断观察到导入后的 `latest_edit_seq=2`，而 `recovery_synced_seq=0`、
`saved_through_seq=0`，证明测试准备未发布且恢复后台未完成。缓存测试只发一次读取，
之后仅轮询，没有 App 的 idle 重新接纳过程。V6c 仅修改 `cfg(test)`，在捕获缓存身份前
执行正式 SaveAll、完成恢复与后台任务，并由 Core 验证 fullyPublished。原 10 秒预算、
冷热缓存顺序、ready、GPU 与生成空闲断言保留。精确 tree 的缩略图及调用方 16 项、
分域保存 7 项通过，环境 / 文档 / fmt / all-targets / 严格 Clippy / diff 通过。
V6c 精确 tree 的完整 1229 项随后为 **1195 通过、1 失败、33 ignored**，685.26 秒。
此前缩略图失败在本轮通过；唯一失败改为
`material_overlay_gpu_range_failure_keeps_author_and_cancel_restores_qualified_source`，
其来源状态为 Unavailable、eligible 为 false，但原因未包含预期的 `f32`。
同一固定二进制的原例精确单线程为 1 通过、0 失败，8.28 秒；具体失败原因继续取证。
该完整结果仍是失败，不用单例成功代替，也不认定未经证明的生产故障。
原 334bb 固定二进制的 MaterialOverlay 控制组 5 项通过，最小诊断原例也通过，未捕获
完整运行中不匹配的具体原因。V6d 仅在该范围测试局部执行正规 SaveAll、真实恢复与
后台完成、Core fullyPublished，然后以原 10 秒预算推进 `update → process_frame`，
证明完整 AuthorInput 和 FullDraftBasis 可以捕获。原 1e100 / f32、作者数据与历史不变、
取消后恢复合格来源的断言全部保留；另外四例、通用 fixture / frames 和生产逻辑不变。
精确 `e19ff95a3289ca2484f06bcab4b93e71b8d88164` tree 的 MaterialOverlay 5 项、
MaterialDraft 8 项、ScopedSave 7 项通过，环境 / 文档 / fmt / all-targets / 严格 Clippy /
diff 通过。该定向阶段结束时未再跑完整 1229 项，当时完整结果归属 334bb 的 1195 / 1 / 33。
用户随后解锁继续最终验收，以 d6db 精确 tree 和固定测试二进制再跑同一全套两线程，
最终为 **1196 通过、0 失败、33 ignored，共 1229 项**，710.09 秒，exit 0。
二进制运行前后 SHA256 均为
`d2bdbee5a843e5f7d387524d58e6e3fe80fb5844ca7470975ee84e22614a1ed1`。
材质范围、缩略图、资源表单、RecipeTrace、Gizmo 与 V6 新增七项均在本轮完整运行通过；
此前 b208 / 5f / 334bb 的原始失败日志独立保留。完整绿色只归属 d6db 精确代码树，
不将后续文档 HEAD 误记为该测试代码；所需代码门禁完成，停止扩大和重复测试。

V6 Native 已按 b208 的干净源码重建，源可执行文件 SHA256 为
`24133c686c8d1a360bf34a551519367f80285591f6c3ead9bd1955522242e272`；新 QA 包签名后为
`70bb9987a91ab7dc105db2f6dda8f757801da67aa39bbbb8b60a27b711a05eaf`。
V6 Web WASM 为 `460043b4b4fa77000e21f8bf7489f86e5a3c24c5ea905f81f8e933a3ce731808`，
旧 `19c4edb…` 与旧 dist 全部保留。旧页一次正常“保存项目”返回 NoChanges，无 Unknown /
RecoveryRequired；没有重发 Const 或原 UiSave。随后受控关闭旧 writer、切换同 origin 的
新静态构建并打开既有项目，V6 的实际参数读取、保存、Layout 与重开继续验收。
随后 V6 Web 实际完成：现有存储的 0.75、标题验收后缀和 Effect 160 均保留；正常
Inspector 将同一常量 0.75 改为 0.8，单次 Logic UiSave 从保存中变为“保存 UI”，dirty
消失。Layout 显示已保存且不再有读取遮罩；关闭旧标签页、同项目新标签页重开后，
同一常量仍为 0.8。新 Run 显示验收标题、0° 与 360° 正常燃烧，修改按钮后 Play 推进；
Stop 后公开 Output 两条 OK、零诊断 / 丢弃。旧页及新页均已安全关闭，未重新导入，
所有修改仅在浏览器 QA。Native V6 作者保存重开正在独立验收。
Native 交接时 Mac 再次锁定，第一条请求即被工具拒绝，未退出旧 QA 或启动新包。
用户随后明确选择立即解锁继续，新包 GUI 修改、正常保存、退出重开和 Run 的验收已恢复；
正式任务应用升级继续按正常保存 / 退出、工程完整摘要、官方受管理更新和重开复核执行。
恢复后旧 QA 的 PID59909 正常退出且无保存提示，新 V6 包以 PID69826 正常启动。
标题修改和保存按表中结果完成，实际提交为
`projectcommit:01a136d8-0dee-79b2-a25a-fadf97b2c0aa`。随后在准备蓝图 Fit / 15% Zoom
的第一条输入时，工具再次报告 Mac locked，本批未执行任何动作；正确速度常量仍是 0.5，
没有 Unknown 写或保存。应用与已保存 PR39 保留，再次解锁选项已呈现。正式 App 升级尚未执行。
用户再次解锁后完成以上 Native 蓝图保存与 Layout 回验。输入 / 观测批曾超时，随后只读
AX 证实正确 Float 为 0.75 且 Main.eui Dirty；没有重放编辑，才单次执行 UiSave。
真实提交为 `projectcommit:01a1377b-4b12-7483-9133-11e99e31c190`。05 原图复核了
已保存布局与无读取遮罩。进入 Effect 消光系数编辑时，第一条 setValue 就被锁屏工具
拒绝，因此消光仍为 180，没有候选、Apply / Cancel 或 Unknown 写保存。
工具观测 RPC 曾耗时 124 / 89 / 54 秒；已核实 macOS `caffeinate` 临时电源断言的本机
手册，再次给出手动解锁后临时保持唤醒继续的选项。尚未启动断言或绕过当前锁屏，正式升级未执行。
用户选择解锁并临时保持唤醒后，Root 启动限时 `caffeinate -d -i -u -t3600`，系统确认
UserIsActive 和防显示 / 系统闲置睡眠断言生效；正常结束验收时停止，不修改锁屏偏好。
工具实际核实解锁，随后完成表中 Effect 和 GUI 重开验收。Effect 候选取消文件摘要仍为
原 `6c4bac…`，应用时 AX 索引点击数次回到 180，未计为成功；Enter 后实际原始截图
像素鼠标 Apply 产生 Dirty，自动保存到 PR41，随后 CmdS NoChanges。13 / 14 / 15
重开 AX 和截图分别证明消光160、标题以及正确 Float0.75，不以磁盘读取代替 GUI。
重开副本由 PR41 到 PR42 的差异只有“已就绪”bool 节点的 presentation 位置由
`(1730,780)` 到 `(1820.615,821.966)`，来源未确认，语义、154节点和150连接保持。
原正式应用 PID36400 在后续只读进程清单中已不存在，原因未知；正式恢复、发布头、
作者正文和历史仍须核验后再更新正式应用包，QA 不覆盖正式项目。
随后新 QA Run 的实际鼠标360°、公开角度及四个 Owner Ready 通过，保存0.75的按钮和
Play / Pause使用既有公开 UI 输入路径完成；AudioSource从playing=true且cursor推进
转为playing=false。此前 UserChanged / AXError 批次按原始失败保留，没有猜测成功。
正常Stop后Main.eui Clean，PID78939正常退出。

正式工程升级前核验无活动进程 / 租约 / 待恢复记录，保留历史stale-leases journal。
1188文件完整备份逐字节一致；官方 `publish_bundle(update=True)` 更新原
`native/Cell Editor.app`，同授权ID、图标与正式作品Startup。源为b208 / SHA24133…，
签名后完整SHA为 `d843a00380987973d680dbccf5a956dbb8ac76e8b3b8ebf1e7a8f0009c4c0d8a`。
正常打开PID81677，无恢复或未保存提示。第一次Run只显示HUD，一次observe Busy；
原请求继续后所有Owner Ready、等待0，再实际鼠标点击做功360°取得正式原图 / 公开角度。
正常Stop完成，留原Main.eui Clean编辑窗口；正式HEAD39 / 原commit保持，所有1188
既有文件最终仍字节一致，唯一新增正常session.lock和当前心跳。
Root限时保持唤醒进程先正常结束原3600秒断言，再为剩余收尾续一次1800秒；正式验收
完成后正常结束后者，两个进程均确认退出，未修改锁屏偏好。

最终已完成项目 / 蓝图制作、组件音频、默认透视 / 工作室灯光、Native / Web实际交互、
三类作者修改保存重开和正式应用部署。剩余观测边界为实际耳听声音、实际Pitch / Voice
数量及Native Shift+右键Pan物理手势，工具未验证这些内容。UI RefreshTick过渡帧已保留，
机械 / Effect同Clock，不宣称文案每帧零延迟；Unity效果和CFD边界保持原说明。
Unity Bloom、体积投影、整体透明排序、CFD、温度或缸压测量没有宣称等同；灰烬 / 火星是
原方案可选项，本课件未制作该教学增强。

## 证据位置与复查

所有本机运行生成物位于 `/Volumes/App/codex/Cell-engine-courseware-20261013`：

- `stage-checks/core-stage-closeout.json`：精确阶段 tree、提交与原始验证日志。
- `stage-checks/v5b/commit.json`：测试前提修正的精确 tree 与 23 项定向验证。
- `evidence/final-core-app-lib-full-isolated.json`：最终完整 App / pathtrace 复跑。
- `evidence/final-core-app-lib-b5312360-full.json`：完整 GUI 帧准备修正后的最终 App 复跑。
- `evidence/final-core-app-lib-c82779ca-full.json`：已通过的完整 1189 / 0 / 33 门禁。
- `evidence/ui-blueprint-save-deferred-audit/`：真实 UiSave 与 Deferred 投影的独立源码审计。
- `evidence/final-core-v6-projection-save-stage.json`：V6 精确源码、受控失败与 75 项相关门禁。
- `evidence/final-core-app-lib-b2085cf9-full.json`、`final-core-app-lib-5f7412b0-full.json`：两轮完整 1229 项的独立原始结果。
- `stage-checks/v6b/commit.json`、`v6c/commit.json`：两个纯测试准备阶段的精确提交与门禁。
- `stage-checks/v6d/commit.json`：材质范围测试局部准备修正的精确提交与 20 项相关验证。
- `evidence/final-core-app-lib-d6db9db2-full.json`：最终完整 1196 / 0 / 33 门禁与固定二进制身份。
- `evidence/final-core-v6c-thumbnail-test-stage.json`：缩略图准备缺口、原始失败与 23 项相关验证。
- `evidence/v6-native-build.json`、`native-v6-save-reopen-preparation.json`：V6 新可执行文件和签名身份。
- `evidence/native-runtime-save-reopen-pr38/runtime-acceptance-summary.json`：旧生产 Native 完整运行基线。
- `evidence/native-v6-author-save-reopen/`：新包标题正常保存原图 / AX，以及再次锁屏前的明确检查点。
- `evidence/native-v6-author-save-reopen/acceptance-summary.json`：三项GUI正常重开、重开后新Run及工具观测限制。
- `evidence/formal-v6-runtime/acceptance-summary.json`：正式应用升级、实际360°原图、正常Stop与1188文件保全。
- `evidence/formal-v6-bundle.json`、`formal-pre-v6-backup.json`：官方受管理包身份及正式作品完整备份。
- `evidence/final-core-native-build.json`、`final-core-native-bundle.json`：最终应用身份。
- `evidence/audio-stage/formal/`：正式 PR34 → PR37 音频回执与历史保留。
- `evidence/camera-studio/formal/`：正式 PR37 → PR38 相机与灯光回执。
- `evidence/native-gui-audit/`：Native 原图、公开 Run 状态及原始工具错误。
- `evidence/native-final-pr38/verified-native-partial-results.json`：最终 Native 的已核实部分。
- `evidence/native-isolated-final-pr38/isolated-qa-stop-evidence.json`：外部变更与停止边界。
- `web/current-tree-qa/`：构建身份、19 张既有 Web 图及移交边界。
- `web/final-core-qa/`：最终 Core Web 构建与新项目验收。
  其中 `verification.json` 记录 11 张原图摘要与未验证项，
  `evidence/pause-comparison.json` 记录暂停画面的 41.578 秒一致性。
- `web/v6-qa/`：新 V6 Web 构建、旧 writer 检查点与新窗口回验。

参数作者合同见 [Effect 作者编辑](../../frontend/asset_preview/docs/effect-authoring.md)、
[剖切平面](../../three_d/docs/scene-section-plane.md)、
[体积格式与预算](../../three_d/docs/procedural-gas-volume.md)；项目写入与临时交互遵循
[输入 / Command / 作品权威契约](../architecture/editor-interaction-command-contract.md)。

## 2026-10-14 指定录音替换与点火同步修正

用户指定 YouTube `E08JX0jZrtw`，授权系统录音，并确认目标是发动机运转音效、
播放中的点火与爆破同步。普通Chrome播放录音成功，ScreenCaptureKit按应用过滤，
关闭麦克风、不保存屏幕帧；其它已检查YouTube/X media均暂停，没有实际暂停其它播放。
原CC0录音和先前历史资源保持，新素材没有声明CC0。

本轮独立实施与提交：

| 范围 | 已提交 | 作者与验证结果 |
| --- | --- | --- |
| 通用音频定位 | Core `4e668957` | AudioSeek与AudioGetPosition；229项去重定向测试、默认App严格Clippy、Native/WASM构建通过 |
| 项目四冲程同步 | Source `e0d6741` | 正式PR39→48，461条accepted、7检查点与最终Save；只读重开及4808保存图VM探针通过 |
| 点火瞬态校准 | Source `3b1b91f` | 正式PR48→50，Import49＋单次组件接受seq1＋Save50；仅clip改变，整份Blueprint raw JSON291547字节保持 |

8秒循环、四阶段、定位、暂停和速度规则仍在项目蓝图中。首次Play读取实际Animator秒数，
按8秒环AudioSeek后恢复声音和机械；Locate保留声音声部并定位，Reset Stop后Seek0。
合法SetSpeed同时改变机械速度与音频pitch。私有AudioSyncTick默认50ms活动时间间隔，
仅valid且playing检查环差；阈值60ms乘合法倍速，纠偏后活动时间冷却200ms。
这些是项目的可编辑参数，没有写入Cell通用音频或渲染模块。

旧分段音轨主5ms RMS能量峰中心为4.2425秒，不能以其做功段元数据起点4秒宣称同步。
用户指出错位后，明确视觉名义点火为360°／4秒、Effect start_tick480／120Hz，
与机械使用同一Animator且偏移0。PointLight最后零点3.966667秒→4秒峰值的插值
最多提前33.333ms亮起，不是另一时钟。新 `EngineIgnitionAligned.wav` 提取同源主爆破，
30ms前沿、70ms指数尾声，背景增益0.14，实测主5ms RMS峰在第192007帧／4.000146秒。
格式8秒、48kHz、mono PCM16；SHA256为
`54cd99a00b8c26b48d88ea71e85465dba900de4fbcf565d381a664b9a24e92e2`。
0.146ms是PCM素材标定差，不是设备与画面运行同步误差。

正式PR50提交为 `projectcommit:01a138e1-741e-7ff3-b1bb-6c80c71f9bb3`。
新clip固定版本 `revision:01a138e1-673d-7882-ba34-ac256f983492`；原AudioSource组件
`scenecomponent:01a134d1-117f-7221-867b-2375cc210d23`保持。
完整Blueprint SHA保持 `887f4260d3bfa4e9aa98d4665ba5d0a12806f688d83715aeb6bf203ab6a871f1`，
Scene其它字段、Main.eui、非Scene完整目录及458个原不可变历史对象均保持；保存只读重开通过。
幂等副本零命令、旧PR请求提前拒绝。正式工程没有用QA文件复制覆盖。

本轮正式Native包使用官方publish_bundle更新，同授权ID与正式工程Startup；源二进制
SHA `fe8002536d218a4abe24d1853389d56bd8e9f5bc6d7796fdfe059d04de493567`，
签名SHA `313fa7d82520e81ff48cdf162df9a5622d5b652641695c7be8d80d89b15e4c9c`。
PR50已真实正常重开，三音频资源Clean，GUI运行后Scene/UI/Prefab/Application均Ready，
公开语义focus/activate做功读到360°、零诊断；本轮实体鼠标输入没有得到可靠成功响应。

旧PR48 Web独立origin18484完成完整1243文件目录导入、四阶段实际点击及机械/体积画面、
Play后角度变化。Native副本PID隔离录音12.8秒匹配旧新运转clip；Web旧版Chrome录音12.62秒
有PCM，但低相关与间隙没有诊断定因，不能当成新瞬态或整体同步通过。该Web页后续关闭，
原因未经核实；未冒称PR50已在Web实测。

新Native运行接口矩阵保留失败：0.5×第一例Pause后的8秒环差约3.28秒，另一例约0.011秒；
UI刷新与请求耗时出现停顿，不能挑一次低误差宣称通过。实时验收发现RuntimeBridge逐asset
读取metadata，每项前后重复authoritative_receipt、解析完整Catalog。采样仅2个计数，
确认主线程application_run_install_source等待ResourceSession mutex，同时验证worker正在
Catalog反序列化；不能单凭该采样推定28秒持续锁持有时间。正在按通用权威批量读取修复，
不以缓存授权替代当前Head、publication settled、权限和身份检查；该阶段尚待提交与重验。
128个运行操作回执未及时ack造成预算耗尽，原始Completed全部落盘；后续ack时回执已超过
10分钟TTL，明确expired/unknown，不重放UI动作。正式Run已正常Stop，SaveAll验证NoChanges，
正常CmdQ退出、无租约，PR50作品保持。

本轮新增证据根为任务 `audio-replacement-20261014/`：`recording/`与`output/`是录音、
处理配方和前后RMS图；`formal-authoring-evidence/`记录39→48；
`newwork/formal-ignition-evidence/`记录48→50；`native-final-pr50/`含正常重开、锁采样、
Stop与无变化保存；`newwork/native-phase-device-acceptance/`保留真实设备失败矩阵。
后续通用性能修复和当前实际同步结果应追加，不重写上述已发生的边界。

### 通用批量授权候选的实际回验

候选index tree为`f1932d42c6f347d87022faf9912b5aa26163608f`，HEAD基线仍4e668957。
本补丁9个拥有路径新增有界metadata batch：4096精确资源无截断，权限／项目／PR／恢复保持，
一次Catalog＋Session权威验证后复用末尾settled与原Head镜像；没有缓存授权代替当前Head。
17项Project与8项App回归、严格Clippy、WASM、LFS／环境／依赖／文档／fmt通过。
Native源二进制c62fa841699ac3cdd3405640079f5ae064df93d916f75b417eb940a2fe2042c2，
签名69f0368e750705eeb1f00c0a9461677130a59743f8b4e810ed5a698ec68ef749。
重新运行后完整query＋ack约0.170／0.267秒，已确认性能改善；Cua窗口观察仍可能20余秒，
不把工具等待等同于应用Mutex持锁或帧停顿。新Completed完整落盘后立即ack，没有再耗尽预算。

真实Native接口四阶段0／180／540／360均静态准确、重复稳定；1×Play→Pause媒体环差
0.0436667秒，0.5×0.0136736秒，2×0.1149375秒。2×按当轮临时0.1秒媒体门限判失败并停止，
保留原结果；它等于约57.47ms实际时间，处在原项目60ms乘speed策略内，不改写原失败为通过。
Pause／Resume明确零时长Tween，40ms配置仅首次Play淡入与Stop／替换退场使用；
未证实57ms偏差组成，不按假想40msPause淡出调整组件，也不为临时门限无限修改课件。

本轮随后实际Cua原始截图像素鼠标1×、做功360°、Reset、Play已被公开UI焦点与数值复核；
以窗口逻辑点缩小坐标的试验没命中目标，不计成功。实际Mouse Play的PID18003隔离
ScreenCaptureKit录音41.6秒，三个主爆破位于23.6825／31.6725／39.6725秒，
间隔7.99／8.00秒，峰值0.248169，与1×8秒循环和当前0.35音量的新校准clip一致。
录音初段静音来自启动/操作等待；声学周期验证不能冒称逐帧音画零误差。

后续Cua提示应用被用户更改，Root重新观测后尝试Pause；再次查询时实例已退出，
退出原因未经核实，未盲重放旧Run动作。正式HEAD仍50且无租约，已提交二进制hash保持。
新Web candidate在独立origin18485构建与HTTP检查通过，PR50完整非lease文件副本
逐字节核验，浏览器PR50同步与重开继续单独验收，不使用旧PR48画面替代。
证据位于`newwork/native-batch-acceptance/`、`recording/native-ignition-pr50-analysis.json`
及`web-batch/build-result.json`。

### PR50 新音轨的 Web 与正式 Native 重开回验

通用批量授权阶段已提交为 `9b869baf`。Native 与 Web 构建使用上述候选树；
已逐项核对该阶段9个文件与提交后的生产源码相同，不能把构建时的4e基线元数据
改称当时已经从9b提交构建。此后新增文档不改变已测试的生产代码。

新Web origin18485经macOS目录选择器导入PR50副本的完整1257个文件，包含隐藏`.cell`，
只排除运行租约。实际Chrome窗口的鼠标做功点击读到360°，机械与橙色体积气体可见；
Play后角度与机械、进排气画面持续变化，Pause／Resume和0.5×／2×控件响应。
Browser截图未完整反映WebGPU合成，部分CDP坐标试验未改变实际控件；改用实际窗口
原始像素鼠标和系统窗口截图，不把工具观测差异推定为WASM死锁。

Chrome按应用过滤的系统录音31.16秒（48kHz stereo PCM16）记录三次主5ms RMS爆破峰
14.5175／22.5125／30.5425秒，间隔7.995／8.030秒。已检查的其它YouTube／X media均暂停。
40ms爆破模板与输出的相关系数约0.51～0.61，未达到完整波形等同证明，不隐去该边界。
声学周期、按钮响应与静态360°画面是分立证据，未完成硬件DAC输出与连续点火画面的
逐帧同时采样，不能宣称0.146ms实际音画误差或所有设备绝对同时。

第一张Pause后截图仍属命令收敛过程，后续画面为713°；不把较早679°截图当成稳定终态。
正式菜单Stop后Save Project返回`no changes to save`。刷新WASM，打开Web项目列表中的
同一EngineLesson ProjectId，确认后再次Run Main.eui、鼠标做功得到360°与橙色体积气体。
此项是新PR50保存来源的浏览器持久重开，不是复用旧PR48页面，也没有修改正式默认参数。
新的截图、录音、分析与原始边界保存在`web-batch/acceptance/`。

正式Native重开读取到PR50、Scene dirty=false与三音轨Clean；SaveAll为Validated、
Diff空、PR50→50。首次重开后的实际0°机械画面恢复；接下来工具报告应用更改，
进程退出且没有对应系统崩溃报告，该次鼠标尝试不计成功。随后用同一正式包与相同Startup
参数启动，记录stdout／stderr和RUST_BACKTRACE，重新启动公开Run。
实际鼠标做功的公开UI观察确认焦点与Slider360，四个Owner全部Ready、source_stale=false、
零诊断；系统窗口截图确认橙色体积燃烧。证据为
`newwork/native-reopened-final/logged-lifecycle/reopened-power-360.png`与02／03运行回执。
该进程之后退出码0、日志为空、租约正常释放，退出发起者未确认，不把它写作已证实崩溃。
末尾HEAD仍50、无存活租约；作者作品与新clip保存状态保持。

## 2026-10-14 恢复默认导入模型外观

用户指出模型被裁剪、不美观，并要求使用默认导入的GLB。独立只读审计确认原GLB、
保留来源与导入记录摘要一致（SHA256 `93cc35a7f485e5de20283e5635bc3da0c1cff05ea2b2806f4f445d4fcd90544e`），
没有另换加工模型。PR50的发动机宿主实体在Main.scene保存局部Z=0、negative、enabled=true
的section_plane，生成器为露出内部燃烧而主动开启。它作用于完整Prefab网格子树，
Shader半空间discard不生成封盖；HUD不创建该3D剖切平面，面板像素覆盖是另一个布局问题。

Source移除自动section调用，新增本课件专用`--restore-imported-model`正式Command入口。
精确PR与无Dirty已发布基线、宿主身份／无父实体／既有参数是编辑前范围门；不同作者设置
拒绝覆盖。prepare不改变作者游标，接受一次SetSectionPlane(None)，保存后只读重开。
正式PR50→51，提交 `projectcommit:01a13980-1dd2-75d1-a4e5-efa4836e2beb`，仅一个实体平面字段改变；
所有非Scene资源记录、UI字节与460个旧不可变历史对象保持，Scene其余字段完整比较相同。
因此Model／Prefab／材质、Animator／Blueprint／AudioSource与Effect锚点以及相机灯光保持。
QA重复应用为零Command、零保存，旧PR提前拒绝，1262个非租约文件字节保持。

Source构建、6项既有测试、fmt与diff检查通过。严格Clippy未通过：7条诊断位于未修改的
audio_sync、repair、volume source文件，与阶段前HEAD逐字节一致，新模块无诊断。
没有为本次模型显示修改清理无关lint，也不把该门禁记为通过。

旧离屏工具缺AudioGetPosition枚举而拒绝读取，保留失败和全部字节未变证明；按当前SDK
重建后，独立PR51 QA在Metal的0秒／4秒场景渲染通过，199个draw的sectioned_draws均0，
1262个文件全部字节保持。这是无HUD的离屏场景，不冒充窗口UI构图验收。
正式Native启动PR51，四个Owner Ready、零诊断、source_stale=false；随后观察到整个Run
paused，按钮动作列表为空，未绕过运行暂停契约。Cua窗口截图超时，UI遮挡复核未通过。
原GLB的几何开口／正常遮挡与已取消的额外剖切分别解释，不以模型名字推定封闭几何。

本轮新增证据为任务`model-display-20261014/`：`formal-restore-evidence/`、
`qa-idempotent-stale.json`、`native-evidence/`、`visual-current-pr51/`及独立构建／lint日志。
