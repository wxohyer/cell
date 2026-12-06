# Cell

Cell 是一个以 Rust 构建的图形化编程语言与编辑器工作区，目标是在桌面端与 Web
端提供统一的节点编辑、执行、调试、输入和渲染体验。

桌面、Web 与 CLI 创建的可编辑工程采用 `cell-document-project` v2。选择项目后按文档读取，
每个打开的文档独立保留最多 100 步 Undo/Redo，关闭最后一个视图时释放历史。
课件通过正式命令从空工程重建。旧程序和旧工程封存用于对照。
见[文档存储设计](docs/architecture/document-scoped-project-storage.md)、[首编基线](docs/evidence/document-storage-baseline/README.md)和[课件重建与空间验收](docs/evidence/document-storage-baseline/course-compaction.md)。

本地 UI 行为、图构造、Plot 与样式的通用作者命令接入初始 1.0 格式，
复用 GUI／CLI／Agent 的 Project Command 和项目会话。二次函数课件已从空项目通过
命令重建，保存、独立冷重开及 53 项交互已验收。实现边界见
[UI 统一局部作者合同](docs/architecture/ui-local-authoring-contract.md)，课件与代码
验证见[实际验证记录](docs/development/parabola-command-rebuild-validation.md)。
原计划的 600／700 控件和 1000 次 Undo／Redo 压力验收已取消。

2026-11-05 已用既有 600／700 节点、各追加 1000 次编辑的项目完成同候选
四进程冷恢复、1000 次撤销／重做及最终保存重开。原项目保护校验和 74 项定向回归通过，
实现边界与补充测试限制见[长历史冷恢复记录](docs/development/blueprint-cold-open-resident-accounting.md)。

## 600／800 节点冷恢复专项

修复分支 `fix/cold-open-600-800-20261103` 的 `5f48b02` 已通过正式 Native
100／600／800 节点的完整四进程生命周期，以及独立重建 600／800 项目后的第二轮
完整验收：恢复、续编保存、13 次 Undo／13 次 Redo、最终保存后冷开均完成。
同提交的 180 项定向回归、真实 Chrome 后端 13 项、wasm 检查与预检也通过，见
[基线 CI](https://github.com/wxohyer/cell/actions/runs/41800291261)。较早 `a15fff7`
的首次冷开范围及中间失败记录保留在
[冷恢复生命周期验收](docs/development/blueprint-cold-lifecycle-verification.md)。

效率分支 `perf/cold-open-600-800-20261104` 的 `8790c6a` 已完成同提交的完整冷开门、
228 项 Native 回归、16 项真实 Chrome 测试与 wasm 检查，见
[性能基线 CI](https://github.com/wxohyer/cell/actions/runs/41825254361)。同输入四次中位数
对照中，600／800 最终冷开耗时分别下降 23.4%／25.2%，CPU 时间下降约 25%；
峰值 RSS 没有普遍下降。实现、复跑命令和测量范围见
[冷恢复性能审查](docs/development/blueprint-cold-open-performance.md)。

`refactor/cold-open-memory-20261104` 以 `8790c6a` 为固定基线，整理读取和账本的重复
实现，将 StateRoot 验证独立成模块，并缩短冷恢复临时数据的存活范围。改动边界及
峰值内存验收见[冷恢复代码整理与内存优化](docs/development/blueprint-cold-open-refactor.md)。
该分支的正确性和内存收益由其自身提交的 CI 证明，不能继承基线的通过结论。
下面的阶段记录保留各自当时的范围。

当前分支的正式Provider默认使用reference项目格式，正常项目能力正在按
[P3-R4矩阵](docs/development/large-document-p3-r4-capability-matrix.md)分阶段接入。
下列较早CLI/GUI交付记录保留其当时范围，不能替代当前默认格式的能力判断；
Core/CLI/Agent以实际producer和当前权限的有效能力为准。普通独立Blueprint的基础
节点、连线与第三版界面闭环已单独完成限定Native验收，见
[蓝图界面交付记录](docs/development/blueprint-ui-workflow-v3.md)；常量和节点参数的
统一属性编辑及本轮验证见[节点属性第四版](docs/development/blueprint-node-properties-v4.md)。
普通 UI、场景、预设件和渲染配方的创建、基础编辑、历史与保存恢复按同一 Project
Command 接入，范围及实际验证见[资源创建闭环](docs/development/resource-creation-basic-editing.md)。
其它领域GUI及尚未接入的写能力继续按矩阵推进，Preview优化继续暂停。
DomainFull D1 与现有 typed 作者能力的集成范围、分层验证和已知容量问题见
[集成记录](docs/development/domain-full-d1-main-integration.md)。
文件存储后续以当前新格式 600～700 节点蓝图为首个交付目标，具体
[设计](docs/architecture/blueprint-storage-700-design.md)与
[实施计划](docs/development/blueprint-storage-700-implementation-plan.md)已整理；
2026-10-30 用户已授权按阶段实施，Native基线已采集，局部节点创建已跨过原124节点
拒绝；2026-10-31 S1b局部连接/断开的限定实现子门完成，含正式小图/100节点保存重开、
600/700 wire warm子门及实际小图GUI闭环，具体见
[实施记录](docs/development/blueprint-storage-700-progress.md)。该阶段600/700完整冷恢复仍失败，
整体编辑、持久页、回收和最终性能尚未交付，不做旧文档格式兼容。
2026-11-01另完成Float.title费用限定片：原600节点高连接度反例在不提高预算下通过，
100/700费用对照、正式小图新进程保存恢复及实际GUI标题编辑/历史/冷开已验；这是
局部预算证明，600/700长历史冷恢复、Enabled/删除/Pin及后续阶段仍按实施记录推进。
Enabled现采用明确状态增量与严格Diff2，跨域消费者、100/600/700费用及正式100/12
保存冷开与冻结候选真实GUI已验；锁屏限制解除后补证，不称整个S1完成，继续Pin身份及后续局部化。

2026-11-01按两条强制契约修订规划：S1先完成通用费用/公共字段与真实SDK节点闭环，
再推进通用创建、Pin变化和删除；S2按稳定作者接口接续。S3拆为可提前审查的持久化
执行协议（P）和后续持久页/精确Saved/冷恢复（D），其后安全回收和同候选联合验收。
当前仍处于S1实施，新的依赖安排不代表后续生产实现或600/700长cold已通过。

2026-11-01 S1-G1限定阶段已完成：实际记录／目录／签名费用通用化、公共字段同源增量、
Reference v4通用资源导入及真实外部SDK的编辑、运行、保存、新进程冷重开已验。
GUI还验证了Author34／Saved33时新运行输出8，冷开历史与最终保存回执一致。
见[G1证据](docs/evidence/blueprint-storage-g1-2026-11-01/README.md)及阶段记录；
后续G2–G4、S2、S3-P/D与S4继续按原计划，不将本小图门等同600/700完整交付。

同日按用户收敛要求继续完成两段共享核心：不可变CAS去重复正文回读，以及既有owner
正文／精确依赖同一资源事务。后者复用现Reference v4和原Session/历史/恢复，不加新
格式或业务节点特判；Native/Web中立事务、权限/篡改、N/M/Unknown和新PID已验。
实现与范围见[核心持久化记录](docs/development/storage-core-persistence-progress.md)。

2026-11-02 G2限定阶段完成：外部SDK正式创建复用同源领域计划，完整来源已保留时
使用局部NodeInsert2，新增import／callable经通用资源事务原子安装。两套真实SDK的
Native保存／新PID冷开、100/700同闭包、真实Chrome，以及GUI节点库创建、未保存
运行、保存与新PID续编已验；GUI自身CAS/history路径另经只读核对。
见[G2证据](docs/evidence/blueprint-storage-g2-2026-11-02/README.md)。当前容器仍为
Reference4，无旧格式兼容；G3/G4、S2、持久页／长历史恢复与安全回收继续推进，
不将本小图闭环等同600/700完整交付。

同日G3当前根子阶段补齐稳定NodeId顺序、当前comments/groupPins/events/handlers及
精确反向定位，保存／运行物化共用原Working。Native/真实Chrome及Main双SDK新PID
已验；实际GUI发现并修复能力重试timer阻塞已接受Reference回执的循环，新包完成
标题Undo/Redo、Run8、保存及新PID冷开。见
[G3当前根证据](docs/evidence/blueprint-storage-g3-current-2026-11-02/README.md)。
PinShape与局部删除继续实施；底栏成功状态传播及未归因菜单崩溃单列，不能据本片
声明S2、长历史恢复、GC或S5已完成。

同日 S2 输入限定片完成：属性值／结构／上下文分级投影，原请求与代次关联的 ACK，
草稿及 EUI composition 保护、Reference 成功状态传播已验。真实 GUI 复现并修复改字
Esc 后 Run 门禁残留；最终新包完成接线 SDK 参数运行20、保存及新PID快照相等／运行20。
见[S2输入证据](docs/evidence/blueprint-storage-s2-input-2026-11-02/README.md)。真实系统
IME、Web GUI、慢盘／Save Writing 联合门仍未关闭；原声明操作超当前profile的失败单列，
不将本片称为全部S2或600/700存储交付。

同日完成 PinShape 限定阶段：目标签名、原 wire 内核与附属 Pin 变化共用通用局部记录，
当前 descriptor7／PinShape1 替换旧 PropertyTopology，不保留旧 reader。实际外部
portable SDK 文件导入、模式变化／UndoRedo、运行 Value2、保存和新PID快照／复跑已验，
Native／Chrome与完整格式门分报，见[PinShape证据](docs/evidence/blueprint-storage-pin-shape-2026-11-02/README.md)。
局部删除、P/D生产联接、600/700长历史及回收仍继续，未据本片称S1或S5整体完成。

同日 G4 局部删除限定阶段完成：单删／批删使用同一 LocalNodeDelete1，保稳定顺序、
原身份及实际附属闭包，descriptor7→8，不保留旧 standalone delete reader。Main 的
Native／真实 Chrome／600及700局部规模、外部 SDK 新包 GUI 删除／UndoRedo／Run2／
保存／新PID冷开与继续编辑已验，见[G4证据](docs/evidence/blueprint-storage-g4-2026-11-02/README.md)。
Main仍为Reference4；正式长历史、生产Records／Saved／恢复与GC继续联合，不将本片
等同600/700完整交付。

同日补齐 S2 真实资源锁 Busy 的限定闭环：在已接受结果的展示缺口中保留原 Widget／
Draft，确认仍须原真实基线，失效照常清退。真实 Desktop 锁红／绿、Main四项及新生产
包 SDK 草稿取消／一次确认／Run3／Saved／新PID续编已验，见
[资源锁证据](docs/evidence/blueprint-storage-s2-resource-mutex-2026-11-02/README.md)。
它不替代P07 Writing、系统IME及最终600/700联合门。

## 快速开始

运行 Cell Editor：

```bash
cargo run --locked -p cell_editor
```

独立命令行入口已完成 C1 只读连接；C2 已完成共享 Session 的严格作者命令接入。
C3 已完成独立只读项目与 author/saved 来源，本轮 macOS 验收与限制见
[C3 记录](docs/development/cell-editor-cli-c3-evidence.md)。命令和阶段限制见
[Cell Editor CLI](app/cell_editor_cli/README.md)，实际测试与运行结果见
[CLI 实施记录](docs/development/cell-editor-cli-progress.md)。C4a 长寿命可写会话已完成本轮 macOS 验收，
验收门禁见 [C4a 记录](docs/development/cell-editor-cli-c4a-evidence.md)；完整关闭/恢复与 batch/三域等价分别在 C4b/C4c 验收。
C4b 关闭、恢复与失败结果已完成本轮 macOS 验收，当前结果见 [C4b 记录](docs/development/cell-editor-cli-c4b-evidence.md)。
C4c 已完成本轮macOS batch/Blueprint/UI/Scene作者等价、五视图Inspector重开与新受控GUI
正常退出，证据及UI Canvas/空Scene/旧exit未知限制见 [C4c记录](docs/development/cell-editor-cli-c4c-evidence.md)。
本轮不声称RuntimeUI文字、mesh或声音渲染通过，代码与记录按同一C4c独立提交交付。
C4c实际提交为 `f75fe4baf4734e23ed059bc7c8683f1b26e5ac1b`。
C5a已完成本轮macOS Saved-main校验、GUI空闲发布/连接Checked/LocalSaved同字节交付与
受控正常退出，证据见 [C5a记录](docs/development/cell-editor-cli-c5a-evidence.md)。Canvas文字、
Web浏览器与听觉未计通过；私有snapshot非验收提交，代码与记录按同C5a独立提交交付。
C5a实际提交为 `e3556a20f8b435a62961a9ff79493e2da8188ff2`。
C5b本轮macOS项目生命周期、Settings与资源交换验收已完成：九组Native、全版本1065检查/
14 canaries、三类GUI导入保存冷开，以及Busy修后Author/Saved各一次完整交付、原GUI
正常退出与82项目文件/正式冷开后态补证均已核。旧FailedBusy与未取得live-after状态的限制
保留，见[C5b记录](docs/development/cell-editor-cli-c5b-evidence.md)；代码与本轮验收记录纳入同一个独立提交。
C5b实际提交为 `f45a2ad9a709f039796dfc470c0fb77eda9075ac`。
C5c自身CLI Recipe接入的测试、运行与效果门已完成，见
[C5c记录](docs/development/cell-editor-cli-c5c-evidence.md)。旧候选完成双ABI Metal PNG/EXR矩阵；
最新2507/82/f9d父修候选完成inspect、Compact4 PNG与不覆盖复验。gui=false/未执行GUI，
本新增范围未改GUI作者、输入或renderer，不追加GUI renderer门；OIDN SDK与完整RSS未验。
代码与本轮验收记录按同一C5c独立阶段提交交付。
C5c实际提交为 `858c093d2ea9c25ac9e6691657e805bd7b60f04a`。
C6本轮macOS原运行控制、无窗口四profile/Trial/UI/Debug及有界诊断范围验收已完成，见
[C6记录](docs/development/cell-editor-cli-c6-evidence.md)。最终7d3诊断候选已构建并经真实VM
exact回归与新GUI同Run物理click、Pause/Resume/Stop、作者/文件纯度及正常退出验证。
旧候选四profile矩阵独立保留；Native CancelStart未观察sequence、未发送，实际取消kill、
GPU呈现/听觉与私有debug不扩称通过。代码与记录按同一C6独立阶段提交交付。
C6实际提交为 `7aafe089412b1ecc9e1c8042e733afc2cfce2d51`。
C7本轮macOS限定交付范围已验收：最终安装包、受影响Native/helper三typed负例与成功、
final payload managed update及installed GUI attach/同Run交互闭环均已核，见
[发行合同](docs/development/cell-editor-cli-distribution.md)、[C7记录](docs/development/cell-editor-cli-c7-evidence.md)
和[矩阵](docs/development/cell-editor-cli-c7-acceptance.md)。旧OS14/Recipe与最终2244包分窗保留；
Linux/Windows、Developer ID公证、实际OIDN SDK、Native Pending Cancel和完整RSS未验。
代码与本轮验收文档按同一C7独立阶段提交交付，不宣称全平台通过。

运行 EUI 验证程序：

```bash
cargo run --locked -p ui_showcase
```

运行工作区测试：

```bash
cargo test --locked --workspace --all-targets
```

桌面与 Web 目标的当前入口和验证方式见
[开发指南](docs/development/desktop-and-web.md)。

应用默认使用光栅。Editor 默认构建包含 `pathtrace`，“系统设置”提供默认关闭的
“模型预览光追”。开启后可光追静态网格和暂停的节点动画，播放时使用光栅。
见[模型预览器](docs/development/model-previewer.md#模型预览光追)。
`pathtrace` 同时提供 RenderRecipe 光追预览与 Native 单配方出图。
当前入口和材质限制见[可选光追基础版支持表](docs/development/path-tracing-closeout-plan-2026-10-12.md)，
本版交付与Native/Web实际验收见[收尾记录](docs/development/path-tracing-closeout-status-2026-10-12.md)，
使用方式见[配方作者编辑](app/cell_editor/README.md#渲染配方作者编辑)与[无窗口配方命令](app/cell_editor/docs/render-recipe-cli.md)。

## 工作区

| 区域 | 职责 |
| --- | --- |
| `id/` | 全工作区共享的类型化持久 ID、生成器与序列化 |
| `semantics/` | 跨领域语义快照、类型化 Action、Diff 与 Provider 协议 |
| `permission/` | 全工作区共享的能力、作用域、策略与权限判定 |
| `storage/` | 虚拟路径、跨平台字节存储、原子替换与范围读取 |
| `project/` | UI 无关的项目会话契约、MetadataOnly 打开、单写者租约与 Explorer 投影 |
| `core/` | 全工作区共享的 ECS、运行时变量、命令与控制事件 |
| `console/` | 平台无关的 Console 会话、脱敏历史、输出与补全展示模型 |
| `audio/` | 有界音频解码、Native/Web 设备、混音、空间衰减与 Owner 播放生命周期 |
| `math/` | 数学、几何和通用算法 |
| `graphics/` | CPU 二维绘制协议、UI Mesh 与 SVG |
| `icons/` | 图标源包、分类、稳定引用、注册与 SVG/PNG CPU 光栅化 |
| `blueprint/` | 运行时图、类型化 Host 协议、多入口执行与调试 |
| `runtime/` | 应用运行会话、Owner/行为实例、事件 FIFO、任务和资源句柄预算；不拥有作者状态 |
| `player/` | 共享应用生命周期与运行 Host；当前分阶段迁移中 |
| `ui/` | 中立 UI 身份、节点、Slot、资源组合与运行 DTO codec |
| `ui_eui/` | 中立 UI 数据到 EUI 的唯一运行转换与语义验证 |
| `resources/` | 精确只读资源源、受预算 CPU 缓存与准备数据 |
| `release/` | `.cellapp` 发布容器、索引与有界分块读取 |
| `publish/` | 保存基线冻结、依赖闭包、运行编译与发布构建；保留原资源交换入口 |
| `blueprint_codec/` | 蓝图执行程序与实例绑定计划的显式发行 codec |
| `blueprint_definition/` | 纯作者定义、稳定图/节点/Pin 身份与结构预算；不包含编辑器或运行状态 |
| `blueprint_function/` | Rust 函数库 SDK：标量类型适配、精确注册、受控调用与契约摘要 |
| `blueprint_function_macros/` | 函数标签与显式库导出的编译期宏 |
| [`blueprint_function_wasm/`](blueprint_function_wasm/README.md) | 标量 WASM 静态包、打包器与 Native/Web 有界执行探针 |
| `db/` | 统一资源目录、内容寻址版本、项目布局、设置与可逆操作历史 |
| `input/` | 平台事件到语义 Action 的转换 |
| `eui/` | 保留式 UI、布局、控件和事件传播 |
| `eui_components/` | 基于 EUI 的应用级组合控件、展示模型和工作区结构 |
| `eui_project/` | ProjectSession 到 EUI 的共享投影与 Explorer 集成适配 |
| `eui_control/` | Control 命令到 EUI 宿主策略的可复用适配器 |
| `eui_winit/` | EUI 桌面窗口、输入和 GPU 提交的共享平台集成 |
| `render/` | wgpu 渲染上下文、UI 绘制、静态三维基础颜色预览和帧调度 |
| [`fire/`](fire/README.md) | 包 `cell_fire`，提供烟火场景、稀疏体素求解和 GPU 体积渲染 |
| `editor/blueprint/` | 包 `blueprint_editor`：平台无关的蓝图作者状态与项目接入 |
| `editor/blueprint_compiler/` | 包 `blueprint_compiler`：纯作者定义到运行程序的唯一编译实现 |
| `editor/ui/` | 包 `ui_editor`：平台无关的 UI 文档、层级、绑定与项目适配 |
| `three_d/` | 三维作者文档、稳定 ID 与纯校验；Scene/Prefab 与静态 Model/Material/Texture 格式 |
| `three_d_tools/` | 有预算的三维来源转换、身份 sidecar 与逐块输出 |
| `editor/scene/` | 包 `scene_editor`：Scene/Prefab 项目 Adapter、语义编辑与三维来源导入接入 |
| `editor/resources/` | 包 `editor_resources`：共享授权资源读取与 CPU 缓存 |
| `frontend/` | Blueprint、UI、Scene、资源浏览与预览的展示模块；职责和当前迁移状态见各模块 README |
| `app/cell_editor/` | Blueprint、UI、Scene 的统一项目 Workbench 组合根 |
| [`app/cell_editor_cli/`](app/cell_editor_cli/README.md) | 独立 CLI；C1/C2 连接查询/严格作者接入已完成，C3 独立只读验收单列 |
| [`app/cell/`](app/cell/README.md) | 已发布项目的独立 Native 运行器；当前实施与验收进度见[实施记录](docs/development/cell-player-implementation-progress.md) |
| `animation/` | 动画曲线、序列和运行时调度 |
| `perf/` | 与应用无关的性能样本、统计和报告格式 |
| `app/` | 可执行应用与组合根 |
| `arena/` | 实验、原型和回归验证程序 |

`db/` 提供资源与存储基础，`cell_project` 拥有项目发布、作者状态与恢复权威。
各格式的身份、明确版本与完整字段由所属 codec 严格校验。当前所有文档格式以完整现行结构
作为初始 1.0，wire 使用整数 `1`；当前事实见[格式登记](docs/architecture/format-baseline.md)。
Reference 仍统一 Bootstrap／Manifest 投影／Head／ObjectRef／Envelope，并保留通用导入证明、
精确依赖与多角色 Saved。旧格式兼容、迁移、能力协商和升级回退 API 与实现已移除。
G1 当时的 Reference v4 设计与验收、此前 Reference v3 和 P1 升级只保留历史记录，分别见
[阶段记录](docs/development/blueprint-storage-700-progress.md)、
[集成记录](docs/development/domain-full-d1-main-integration.md)与
[P1 记录](docs/development/large-document-p1-progress.md)，不作为当前入口或重置候选收据。
项目级文档位于 `docs/`。

## 文档导航

- [当前格式基线与机器登记](docs/architecture/format-baseline.md)
- [文档中心](docs/README.md)
- [产品愿景](docs/product/vision.md)
- [视觉设计工作区](design/README.md)
- [UI 产品规范](docs/product/ui/README.md)
- [系统架构](docs/architecture/overview.md)
- [模块边界](docs/architecture/module-boundaries.md)
- [Editor 输入、Command 与作品权威（强制契约）](docs/architecture/editor-interaction-command-contract.md)
- [依赖规则](docs/architecture/dependencies.md)
- [图标资源与接入](icons/README.md)
- [Cell 3D 资源与现代渲染设计（提案）](docs/architecture/three-d-asset-system.md)
- [运行时控制系统](docs/architecture/runtime-control.md)
- [统一 ID 系统](docs/architecture/id-system.md)
- [统一权限系统](docs/architecture/permission-system.md)
- [跨平台存储系统](docs/architecture/storage-system.md)
- [存储与具体类型解耦（强制契约）](docs/architecture/storage-type-independence-contract.md)
- [项目内存权威、异步持久化与可靠恢复（强制契约）](docs/architecture/project-memory-persistence-contract.md)
- [文档与资源管理系统](docs/architecture/document-resource-system.md)
- [项目会话、单一 Explorer 与统一事务系统](docs/architecture/project-session-explorer.md)
- [远程项目 Gateway 与会话协议](docs/architecture/remote-project-gateway.md)
- [Cell Console 系统](docs/architecture/console-system.md)
- [构建与测试](docs/development/build-and-test.md)
- [性能基准测试](docs/development/performance-benchmarking.md)
- [架构决策记录](docs/adr/README.md)
- [Arena 演练场](arena/README.md)

## 支持范围

工作区以 Rust、wgpu 和 winit 为主要技术基础，多数 crate 使用 Rust 2024 edition。
桌面端是日常开发和
调试入口；部分应用同时支持 `wasm32-unknown-unknown`。具体支持范围以各应用
README 和[平台模型](docs/architecture/platform-model.md)为准。

尚未完成的功能应记录在 Issue 或里程碑中；README 只描述当前可以验证的能力。
