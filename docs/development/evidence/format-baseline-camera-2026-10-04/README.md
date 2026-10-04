# 文件格式与相机重构实施记录

日期：2026-10-04。批准方案基线 `501b7a09`；P1 在主分支提交 `4e21195d`，本目录随后记录完整格式新基线、相机控制器及旧兼容代码清理。当前源码与格式登记是事实来源，带日期的阶段日志保留各自当时结果。

## 实施结果

- Cell 自有文件与协议采用 `cell-baseline-1`，版本统一为 1，generation 必填。登记覆盖 58 格式族、68 header/codec 类型；自动化能力查询读取同一登记。
- 删除旧 decoder、领域迁移、epoch/格式 opt-in、旧 DB 导入、旧行为/UI/Blueprint 表示和升级菜单，以及仅为兼容旧版本的测试。新样例与测试工厂直接创建当前完整格式。
- 清除 ProjectDomainAdapter 的资产单 ID 包装、无项目上下文查询/复制接口和未使用的 DeltaJournal 接口；正式调用保留完整身份、精确资源引用与授权上下文。模板集合仅保留当前 `BASIC_ALL` / `ALL`，渲染调用直接构造当前 DisplayRequest。
- Scene/Prefab 使用 Entity + Transform + Camera，并至多挂载一个 Orbit/PlanarMove/Fly 控制器。创建、类型替换、组件删除和参数编辑共享正式 Command；替换生成新组件 ID，删除 Camera 同事务清除控制器和主引用。
- 连续属性编辑采用 Begin/Update/Confirm/Cancel；Update 只更新 Draft，确认一次事务，取消不改作者历史。相机运行移动、速度、按键、惯性与正交缩放只存在于运行副本。
- 未设置主相机时冻结最后成功呈现的完整编辑视角，包括 roll、光学参数、pivot 和 clip；普通 Camera 的存在不改变后备规则。明确失效的主引用报错，后备快照不序列化、不存储。
- 当前作品的稳定 ID、Revision、Undo/Redo、权限、事务恢复、单写者与精确资源版本继续保留。第三方文件格式和算法 profile 沿用各自规范。

## 自动与边界验证

- 最终整库使用 `cargo test --locked --workspace --all-targets --no-fail-fast` 已完整结束；[原始日志](final-workspace-tests.log)记录 4182 通过、1 失败、64 忽略，唯一失败目标为 App lib。修复后仅重跑受影响 App 的全部目标，全部通过；其余目标无失败，不重复扩大测试。首次 App 执行暴露新自动化目录的并发初始化竞态：mkdir 后 chmod 的窗口导致另一个启动者观察到非私有权限。修改为 mkdir 时直接使用 0700；已有公开目录和符号链接继续拒绝，不放宽检查。
- [修复后 App 全目标复验](final-app-all-targets-tests.log)：lib 699 通过、0 失败、25 项按原有条件忽略，另一个独立子进程测试通过；[并发目录与权限回归](final-registry-race-tests.log)6 项通过，包含 16 轮并发初始化及公开目录/符号链接拒绝。
- [内存作者 Project 回归](final-project-memory-tests.log)：281 通过、0 失败、1 项忽略；[最终相机作者生命周期](final-author-lifecycle-tests.log)5 项通过。
- [最终 App wasm 编译](final-app-wasm.log)、[完整格式登记及负例](final-formats.log)、[LFS 与环境检查](final-environment.log)、[图标生成器](final-icon-generator-tests.log)、[依赖边界](final-dependencies.log)、[Rust fmt](final-fmt.log)均通过。

- [P1 正式 App 预演](p1-app-tests.log)、[运行输入](p1-surface-tests.log)、[非 Serde 快照](camera-preview-doctest.log)覆盖后备选择、实际快照、停止清理与作者状态保持。
- [作者编辑生命周期](camera-controller-author-lifecycle-final.log)覆盖真实 Project、保留式 EUI 输入、百帧 Draft 不写作者、确认一次事务、取消/无效确认、Undo、关闭保存重开，以及运行姿态变化时作者字节/Revision/dirty/历史不变。
- [有界 Inspector 滚动](scene-inspector-bounded-scroll-tests2.log)、[当前 toolbar 入口](scene-toolbar-current-actions-final2.log)、[颜色编辑阶段](color-picker-ordered-lifecycle.log)单列验证。
- [进程恢复报告](cell-p2-process-recovery.json)与[原始日志](cell-p2-process-recovery.log)验证当前格式事务恢复；拒绝旧输入的测试属于当前安全边界，继续保留。
- [Blueprint 当前格式与级联删除](final-codecs-blueprint-current-cascade-tests.log)、[当前模板清理](current-source-cleanup-definition-editor-tests.log)、[运行绑定](current-source-cleanup-runtime-tests.log)验证当前功能。以前失败的阶段日志不是最终通过证明。

## GPU 与浏览器执行证据

[三种控制器实际 Metal 绘制](controllers-gpu-final.log)在 Apple M4 通过：初始可见像素 39123；Orbit/PlanarMove/Fly 分别改变 1157/584/683 像素，并检查作者文档不变。
[编辑快照 GPU](camera-preview-gpu-edit-final.log)和[主相机/后备 GPU](camera-preview-gpu-run.log)包含实际帧采样。
这些是无窗口 GPU 自动测试，不能代替实际编辑器窗口交互。

[真实 Chrome 的 Project 回归](baseline-web-project-tests.log)共 12 项、[Scene 回归](scene-controller-web-real-chrome-tests2.log)共 4 项通过，覆盖 IndexedDB/OPFS、当前控制器 Command、Undo、ID 保持与保存重开。
这是 WASM 浏览器自动合同测试；后续 Rust 兼容包装清理由最终整库测试和最终 App wasm 编译验证，不冒充清理后重新执行了 Chrome 回归。

[Native 阶段构建](baseline-native-package.log)与[Web 阶段构建](baseline-web-build4.log)通过，只证明对应阶段生成物成功，不能称 GUI 视觉验收已通过。

## 实际窗口验收进展

用户已授权工具访问 Cell Editor；再次调用 Native 电脑工具仍返回 `Computer Use was not approved to use Cell Editor`。没有通过其他控制通道绕过该限制。
Web 可视浏览器工具返回 `browser security check unavailable`，表示无法核实管理员浏览器策略；没有改用其他浏览器绕过。
以上为最初阶段阻断记录。继续实施后 IAB 访问已恢复，[本轮 Web 可视验收](web-visual-acceptance.md)通过实际创建、Inspector、预演、暂停与刷新重开；Native 绑定转为持续超时，仍未完成实际新窗口验收。持续键盘移动也未列为 GUI 通过。
已完成的自动测试、实际 GPU 测试、浏览器存储测试与构建结果分别记录，不将它们等同于人工窗口或视觉验收。

## Native 验收完成与 Q/E 修复

后续同一 QA 应用访问恢复，[Native 窗口验收](native-visual-acceptance.md)完成正式新建项目、
Mesh 创建、无主相机预览、Orbit 拖动、Inspector 控制器替换、PlanarMove/Fly 的 WASD/QE
持续输入、暂停恢复、实际粘贴确认以及正常退出后的冷启动重开。上述超时与授权限制保留为
阶段历史，不再是本轮 Native 验收阻断。

用户反馈 Q/E 不起作用后，`b56b9398` 同时修复 Input 的 PlanarMove Q/E 映射、导航竖直分量
与持续更新判断。Planar 沿 world_up 升降，Fly 沿局部 up 升降；回归先失败后通过。
本轮 math 95 项、Input 2 项、运行视口 10 项通过，App wasm、fmt 与文档检查通过。
Native 逐项长按验证和截图独立记录；停止后 Scene 字节不变，运行状态不写入作品。
