# 项目光追选项与暂停模型预览

基线 main `d0dc2bda35c468c37e15bebf6f8bded2aef4a0b2`，分支 `codex/project-model-pathtrace`。
2026-10-21开始，2026-10-22继续验收。本轮范围为项目开关和Model浏览器，包含暂停节点动画；
不将此局部能力计作Material/Scene、Compare、文件输出、批量或Bake阶段完成。

## 行为与权威边界

项目设置 → 基本信息 → 渲染 → **开启光追**。`raytracing_enabled`默认false，旧文件缺失字段
按关闭读取。勾选仅改设置Draft，保存沿原`UpdateProjectSettings`、Settings scope保存、事务、
Diff、Undo/Redo与重开链；whole-settings命令需显式提供该bool，避免旧调用静默关闭开关。
Editor默认构建包含pathtrace，裁剪构建仍可关闭该feature并保留memory-first。

保存开启后，Mesh使用当前模型相机自动Trace。暂停节点动画按所选clip与当前时间冻结；
播放时使用Raster并撤回Trace新工作，暂停后重新采样。播放中选择光追会暂停动画。
工具提供光栅/光追、采样暂停/恢复与取消/重新开始。切页停止采样，旧提交回执继续退役。
Model/Recipe共用公平GPU调度、CPU预算与producer，不另建作业或保存路径。

预览最大边512、64SPP、4096请求批次，D/G/RR均与最大深度6一致，保留作者材质。
材质交互贴图最大边256，界面明确标示。源灯与固定中性环境、背景、曝光沿当前视图参数；
展示地面和光栅灯组不进入Trace。默认中性环境较暗，曝光/环境可以调整，但视图变化需重新采样。
Gaussian、Prefab/Effect与骨骼蒙皮不冒充Mesh光追；完整限制见[模型预览器](model-previewer.md#模型预览光追)。

Host从既有Session读已确认设置；以项目/会话/Revision/作者cursor/内容hash、Model版本、
动画精确版本和视图generation资格化。clip从Host授权模型依赖解析，Raster与Trace复用节点采样。
临时输入不创建作者Scene/Recipe，不改Model/Animation/材质、作者Revision或Undo。
Pending/Busy不授予新资格；迟到结果只消费清理，不成为当前画面。

## 实际内燃机与兼容修复

来源`Petrol_Engine_512_Repeat_Animated.glb`，13,916,152字节，SHA-256
`93cc35a7f485e5de20283e5635bc3da0c1cff05ea2b2806f4f445d4fcd90544e`。
独立工程`ModelTraceAcceptance.cell`经正式CLI创建、GUI Import GLB及保存，不直接改作者文件。

| 实际发现 | 修复与边界 |
| --- | --- |
| 新设置页变长，切入口页保留旧ScrollView偏移 | 仅换页重置滚动，保留原物理picker点击回归 |
| 首次fit完成后Trace缺应用实际服务 | R3冷开对照确认仅FrameDemand不能消费sync；R4以实际fit完成的一次HostWaker与窄Model服务接力，不依赖CPU准备字节；新增App update回归 |
| 导航直达Raster相机，绕过文档同步 | Orbit/Pan/Zoom立即使当前Trace失效并请求新相机；零动作不重采样 |
| Clearcoat被临时深度默认拒绝 | D/G/RR设为6，空material overrides，材质不降级 |
| Model读取期间Trace设置/显示资格查询抢会话 | 所有这些metadata查询前检查原读取admission；512次getter零查询回归 |
| 模型总来源错误受HDR 48MiB源限制 | 仅Model常量环境聚合采用既有512MiB总预算，HDR/普通Recipe限制不变 |
| raw293,890面超过原200,000上限 | 有界扩大到400,000；288B×400k=115,200,000B，小于原128MiB单binding |
| 31张512贴图完整float链173,364,400B超单binding | Model-only明确派生≤256临时链；保留31个来源版本、材质、UV、sampler，原Recipe默认完整精度 |
| 199个primitive都有NORMAL/UV0、均无TANGENT | 缺作者切线时逐三角UV导数、法线正交化和handedness派生；作者切线优先，不复制顶点数组 |
| 退化UV、近平行法线/切线 | f64归一与相对退化判断，确定性正交fallback及诊断；缺法线、非法属性、冲突normal UV明确拒绝 |
| 稳定Trace的Host与前端共享DTO跨边界重复计费 | R3采样16/64后普通同步触发重新准备并报630,626,984B；R4补exact Weak Arc身份账本，仅existing-data准入抵扣同一DTO一次；不同owner与新工厂旧存量全额计费 |
| 退役释放后预算未自主回报 | R4将真实retained输入、图像与Job开销经窄Host服务同步，避免旧external值卡住重新准入 |
| Host已释放旧DTO仍计预算 | dispatch前释放自身旧owner，外部实际owner仍全额计；按确切Arc去重，等hash独立分配不去重 |
| 设置完整通知被同轮像素通知覆盖，或末资格Busy后停住 | 每个Host完整回执立即交付，其它exact回执留待下一轮；活动Model无intent时也按100ms退避自主重查设置 |
| Surface暂不可用后留下producer持久暂停 | R5仅撤回调度，不改用户pause policy；运行与显式暂停两种状态的恢复回归通过 |
| Native菜单轮询在Model读取时重建Explorer | 采样确认`can_set_main_entrypoint→resolve_entry_snapshot→current_explorer_snapshot`；读取/保存期间菜单资格纯false，实际Command路径不改 |

临时贴图复用现有按用途的线性mip核，颜色回sRGB、法线/数据线性编码，有8位中间量化。
显式临时normal链保留采样，但不伪造生成链的方差AA认证。scratch与旧/新拷贝均分配前准入，
CPU512MiB、单binding128MiB、8Mi texels与独立发光面200k上限不变。

## 自动验证

日志根目录为本机`/Volumes/App/codex/Cell-project-model-pathtrace-2026-10-21`。
受版本控制的选定证据与hash清单见[evidence manifest](evidence/project-model-pathtrace-2026-10-21/manifest.json)。

| 验证 | 结果 | 原始日志 |
| --- | --- | --- |
| db旧项目/默认兼容 | 2通过 | `settings/db-final.log` |
| Project命令/Diff/权限/Undo | 8通过 | `settings/project-final-default.log` |
| memory-first保存/重开/恢复 | 16通过 | `settings/project-memory-first.log` |
| GUI设置完整fixture | 14通过、1忽略 | `settings/gui-fixture-final.log` |
| Model Trace文档与Surface policy | 11通过 | `r5-model-document-tests.log` |
| 共享Recipe文档 | 9通过、1忽略 | `r4-frontend-recipe-tests.log` |
| 原Raster节点/蒙皮姿态/资源 | 4通过、2忽略 | `isolated-model-preview-pose-tests.log` |
| Model Host与实际App交接（含自动启动、菜单、Arc账本） | 9通过、1忽略 | `r4-model-trace-tests.log` |
| 入口资格/共享历史 | 4通过、1忽略 | `autostart-entrypoint-tests.log` |
| 共享Recipe Host | 15通过 | `r4-recipe-host-tests.log` |
| Recipe/Model resolver | 10通过 | `isolated-resolver-ownership-final.log` |
| CLI设置调用方 | 2通过 | `cli-settings-qualified.log` |
| Render定向回归 | 25通过 | `isolated-tangent-*`及`isolated-derived-tangent-tests.log` |
| Native菜单读取互斥回归 | 1通过 | `native-menu-read-gate-tests.log` |
| 共享wasm | R4开启与关闭pathtrace均通过 | `r4-wasm-check.log`、`r4-feature-off-wasm-check.log` |
| 保留memory-first关闭pathtrace | 通过 | `isolated-pathtrace-off.log` |

Render25项为切线5、交互贴图4、纹理核7、来源身份1、内存5、mesh准入3，不重复累加旧同名用例。
菜单回归在真实Model读取的有界latch内追加512次资格轮询，要求零metadata；释放回执后查询恢复。
忽略的GPU用例不计通过。裸`--no-default-features`同时关闭现行memory-first会在基线既有
未条件编译调用失败，保留原错误；本轮的feature-off检查显式保留memory-first。

设置整组曾在慢速执行中失败：自动保存推进用例本应控制的Revision，另一个helper借用run-install
门读取入口。仅本测试fixture使用现有publication-hold钩子并改为正式settings入口查询；
不延期、不自动刷新冲突、不放宽断言，真实恢复flush/显式保存仍保留，最终14通过/1忽略。

## 真实Engine CPU预算与姿态

最新独立诊断重跑在原deadline下通过，92.67秒，日志`independent-engine-recovery-diagnostic.log`。
同一最终测试二进制SHA-256为`277c6a26704023dd367e95c0bf84d12bfa1f7db2f59a2b3dda6bb89e5a38dc8e`。

- 首pose owned300,115,331B、含header总300,353,205B。
- raw293,890仅过滤严格零面积5,285，prepared288,605；8,164个退化UV面使用诊断fallback。
- 实际旧owner保留时，600,468,536B超过536,870,912B，正确拒绝；释放旧owner后恢复。
- 第二pose时间0.742秒，199实例中151个world变换改变，199几何、31贴图、202节点、5clips保留。

之前一次同源恢复等待超时及导入fixture超时原日志保留，不能被通过记录抹去。
一次短采样观察恢复worker正在CPU切线准备，不足以解释全部超时或作性能结论。
512MiB是受管Trace共存预算，不是整个Editor进程RSS上限。

## Native验收与构建来源

所有可控缓存、应用、截图、日志和QA工程均在上述本机任务目录。共享Cargo target曾混入另一个
工作区的EUI构建脚本；最终改用独立`build-target`，完整metadata清理67个本地/path包后重建，
没有修改EUI字体。官方包装器固定helper并签名，最终R5的48个改动源码文件hash与构建前一致。

最终应用`native-engine-final-r5/Cell Engine Trace Final R5.app`，二进制SHA-256为
`2da89d35d6487330a4cc04f923d7b138b9818d2475e68591488fea17b5c36c3d`。
独立工程为`ModelTraceAcceptance.cell`，最终保留`raytracing_enabled=true`。

| 真实操作 | R5结果与证据 |
| --- | --- |
| 冷开并只在浏览器打开Engine，不点Trace或恢复 | 自动6/64并完成64/64，`r5-auto-sampling.txt`、`r5-auto-complete64.txt` |
| Cycle_720播放 | Raster且时间0.41→4.21秒推进，`r5-playback-raster.txt` |
| 暂停在5.31/8秒 | 自动冻结当前姿态；曝光+4EV后采样32/64，取消/重启后同姿态完成64/64，`r5-cycle531-restart-complete64.txt/png` |
| GPU采样中取消/重启 | 显示已取消，重新Trace自行恢复40/64→64/64，`r5-cancelled.txt` |
| 保存关闭、正常退出、冷开 | `project.json=false`；冷开Model仍Raster、无Trace按钮，设置页off，`r5-cold-off-raster.txt`、`r5-cold-off-setting.txt` |
| 再开启保存 | `project.json=true`，返回Model自动准备；最终完成图另存 `r5-final-complete64.txt/png` |
| View-only不写作者 | 设置写入前454文件hash完全相同；关闭/开启的正式保存仅改变project.json与.cell/HEAD.json，Model/Animation/材质/纹理均未改变 |

最终完整图和本机AX在任务目录`engine-native/`，选定正式证据及hash见本目录的evidence manifest。
独立测试代理使用GPT-6.1 Sol low；其CPU和源码审查记录为`r4-independent-qa.json`、
`r5-independent-qa.json`。App回归模拟fit完成事件，实际GPU提交/退役由上述Native操作补证。

历史候选的失败记录继续保留：R1仅36/64，R2解决菜单抢Session后暴露设置通知漏交接；
R3暴露应用fit交接与共享DTO重复计费，R4恢复采样后完成两张64/64并定位Surface持久pause，
R5修复后自动完成。R4曾有首次Metal计算管线编译约4分钟，期间主线程AX请求超时，
采样确认Metal编译服务忙；不能据此报告完整性能通过。默认中性环境0.04较暗，查看细节时
使用视图曝光+4EV；这不是作者材质修改。当前浮动工具栏会遮挡模型上部，属于既有视图布局限制。

R5首次启动在读project.json时等待macOS可移动宗卷授权，系统日志AUTHREQ_PROMPTING确认；
电脑工具禁止代操作该系统对话框，用户手动允许后立即完成工程加载。授权等待不计光追准备耗时。
本轮没有Web浏览器实际运行或完整性能结论；本阶段收尾后不推进后续产品阶段。

## 合并 main

2026-10-22按用户要求整合main `8815d26b`。菜单资格冲突保留main的缓存投影查询，
并保留本轮读取/保存期间的避让；实际入口命令仍实时验证。对应回归在读取结束后也要求零metadata查询，
避免把main的菜单性能修复回退。R5运行证据对应原功能提交`d93d0d27`；合并树定向验证另行记录。

合并树验证：Model/App 9通过/1忽略，入口资格7通过/1忽略（含main新增3项缓存回归）；
环境/LFS、文档、依赖、fmt与差异检查通过。记录为`merge-main-independent-qa.json`及
`merge-main-model-trace-tests.log`、`merge-main-entrypoint-tests.log`。本次未将原R5画面冒充为合并树重新运行。
