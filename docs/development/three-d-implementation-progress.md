# 三维与课件特效实施记录

日期：2026-09-08。分支：`codex/three-d-foundation`，起点：`1c6ef68`。
用户已批准[实施步骤](three-d-implementation-plan.md)；决策见
[ADR-0027](../adr/0027-three-d-domain-and-effects.md)。

## 状态

| 批次 | 状态 | 证据 |
| --- | --- | --- |
| D0a 退役旧实验 | 完成：`0b2b6ef` | 旧实验闭环/运行入口删除；正式 UI、GPU 与 Mac/Web smoke 通过 |
| D0b 三维文档内核 | 完成：`1915bf9` | cell_3d::document；固定 v1 字节/ID、纯错误和项目会话回归通过 |
| D1a 多 Blob 读取 | 完成：`25dfc54` | 按角色读取、预算/摘要与权限归属；尚未提供多 Blob 发布 |
| D1b 有界暂存 | 完成：`e3b2afb` | 累计预算、封存/取消、故障回归、256 MiB 内存与浏览器验证 |
| D1c 引用式发布 | 完成：`4e39541` | 逐块安装、持久保留依赖、History/重开、96 项原生与 Chrome 通过 |
| D1d 候选资源图 | 完成：`4f81a17` | 通用图/身份/依赖、正式端口；162 项原生、2 项 Chrome 与 256 MiB 全流程测量通过 |
| D1e 规范资源格式 | 完成：`931c18f` | 静态资源 v1、领域 Adapter、SourceMap/Report；162 项原生与 19 项 Chrome 通过 |
| D2a 静态来源转换与项目接入 | 完成：`1c1f205` | 255 项原生唯一用例、50 项 Chrome；项目闭环、来源 baseline、授权读取通过 |
| D2b 授权场景快照 | 完成：`f7f86ae` | 117 项原生、17 项 Chrome；固定版本授权读取与静态展开 |
| D2c 生成 Prefab | 完成：`7d94c62` | 90 项原生、53 项 Chrome；身份升级、原子发布与保存重开 |
| D2d GPU 图像合成 | 完成：`10d855e` | 556 项原生、4 项 Chrome；真实像素、图文顺序、延迟绑定与设备隔离 |
| D2e 静态三维基础颜色预览 | 完成：`7c2bdc7` | 112 项原生、12 项 Chrome；正式入口、预算解码、GPU 共享与多视图 |
| D2f 原生 Scene Workbench | `b7bd2e1`，实现与自动化通过，完整 GUI 待验 | 原生窗口已见模型、拖入与平移；共享控件的正式应用验收见 D2g |
| D2g 正式 Cell Editor Scene 接入 | `b3be155`，实现与自动化通过，Web 页面门禁待验 | 121 项原生、17 项 Chrome；正式 Mac 视口/坐标/Undo/只读重开已运行 |
| D2h 正式 Browser 指针拖入 | `c534e69`，实现、自动化与 Mac 拖入/干净重开通过 | 281 项原生、native/wasm 编译；真实拖入、Undo/Redo、保存重开与原生 GLB 对话框已复验 |
| D2i-1 通用项目关系校验 | 实现与自动化通过，三维新格式尚未启用 | 有界描述协议、完整候选与读取检查、发布/恢复守护；见本批证据 |
| D2i-2 稳定绑定格式与迁移 | `2ccfaf9`，实现与自动化通过 | Scene/Prefab v2、完整关系与复制、项目 epoch 5 与显式迁移 |
| D2i-3 材质快照、Action 与属性区 | `9411012`，实现与自动化通过 | 241 项原生、7 项 Chrome；实际操作与后续修复见 D2i-4 |
| D2i-4 材质交互与 GPU 验收 | 原生完整流程及 Metal/Chrome GPU 通过，Web 页面门禁待验 | `9e83d0e` 最终布局、重开后精确 pin 与只读窗口已复验；Web 页面策略仍阻断 |
| D2 后续 / D3–D9 / F0–F5 | 未开始 | 阶段/依赖以实施计划为准，不预填通过 |

## 开工检查

- 起点仅含本任务上一轮设计文档修改；无其他源码修改，均保留并纳入批准方案。
- `python3 scripts/check_environment.py`：通过；Rust/Cargo 1.90.0，native/wasm目标存在，
  locked metadata成功；全部受跟踪LFS大小/摘要检查通过，含`simsun.ttf`。
- GPU/浏览器尚未在本轮运行；环境脚本不证明GUI可用。

## D0 验证记录

本批检查在 D0a + D0b 候选工作区执行；提交分离旧实验删除与新文档内核，不夹带新 renderer。
固定 v1 Scene/Prefab 格式、ID 派生和项目事务行为保留；旧实验不提供兼容层。

- 源码：移除 114 个受跟踪实验文件及相应 workspace、feature、打包、CI、VS Code 调试入口。
  独立只读复核确认共享 UI/图集/7 个 shader 保留，Scene 内核与旧实现逐文本一致。
- 依赖：锁文件未增加或升级第三方版本；减少 49 个包版本，新加本地 cell_3d。
- 自动测试：math 75、animation 8、cell_eui_console 15 项通过，原始合并命令后续因沙箱
  无 Metal adapter 在共享图集处失败，见[原始日志](evidence/three-d-d0-2026-09-08/initial-sandbox.txt)。
- 正常本机权限下，render/input/animation_showcase/cell_editor/三个 Workbench 共 145 项通过，
  0 failed、0 ignored，含显式 GPU 渐变、缩放缓存、共享图集和矢量合成回读；
  见[完整日志](evidence/three-d-d0-2026-09-08/native.txt)。
- cell_3d + scene_editor 共 18 项通过，含固定 v1 字节/派生 ID、纯错误分类、项目引用、
  复制、权限、Diff、Undo/Redo、保存/重开；见[领域日志](evidence/three-d-d0-2026-09-08/documents.txt)。
- 输入示例从旧实验改为 cell_blueprint 的有效配置；最终单项复验通过，
  见[配置回归](evidence/three-d-d0-2026-09-08/input-fixture.txt)。
- Web：cell_3d、scene_editor、cell_editor、三个 Workbench、animation_showcase 的
  wasm32 检查通过，见[编译日志](evidence/three-d-d0-2026-09-08/wasm.txt)。
- Mac：本次构建的 Scene Workbench 在临时工程创建实体、移动 +1m、保存并重开；
  位移仍为 [1,0,0]，继续编辑/撤销/重做后恢复到一实体已保存状态。文字、图标、面板截图已检查。
- Web 实际运行：Chrome 显示 BROWSERWEBGPU 首帧，启动层正常退出，Scene → UI 切换重绘成功。
  本机原 wasm-bindgen 0.2.104 不匹配锁文件，Trunk 已取得所需 0.2.128；未改项目依赖。
- 运行路径、二进制摘要及已保存 Scene 见[运行记录](evidence/three-d-d0-2026-09-08/runtime.json)。
- docs、依赖政策/生成图、fmt、diff 检查通过。Windows 和完整浏览器项目编辑未在本批运行；
  D0 的 UI smoke 不代表新三维模型渲染、完整 Viewport 或特效已实现。

下一批 D1 复用现有 AssetRevision.blobs 与 ProjectPublisher，增加有预算的暂存、引用式资源图
和一个 Head 的原子发布；不创建第二套资产仓库，也不将大块几何塞入工作副本/Undo。

cell_3d_tools 将随第一个可用的资源转换入口建立；D0 不提交无消费者的空工具包。
D0a 暂存范围经额外核对，114 个删除路径全部属于已批准退役清单，正式 UiMeshRenderer、
图集、7 个共享 shader 和正式应用保留。

## D1a 验证记录

- `ResourceRepository::load_revision_blob` 按角色读取并校验预算、长度、摘要和取消；
  授权入口先核对资产权限及版本归属，旧 `content` 读取保持缺角色错误兼容。
- 复核修正 Web metadata 原先全库复制问题；Desktop 固定分配，Web 在复制到 WASM 前
  校验预算，OPFS 在 arrayBuffer 前校验。IndexedDB 浏览器侧仍取得完整单值，后续需分块。
- 正常本机权限下 `cargo test --locked -p cell_storage -p db -p cell_project`：
  167 项通过、0 failed/ignored，见[原生日志](evidence/three-d-d1a-2026-09-08/native.txt)。
  最后补充目录错误兼容回归后，Storage 17 项复验通过，
  见[最终 Storage 日志](evidence/three-d-d1a-2026-09-08/storage.txt)。
- db / cell_project 的 wasm32 检查通过，见[Web 编译](evidence/three-d-d1a-2026-09-08/wasm.txt)。
- 实际 Chrome 中 5 项 IndexedDB/OPFS 测试通过，含预算拒绝、目录 metadata、范围读取、
  持久化及重开，见[浏览器日志](evidence/three-d-d1a-2026-09-08/browser.txt)。
  使用锁定版本 wasm-bindgen-test-runner 0.2.128 临时副本；Chrome/Driver 主版本 152 匹配。
- 初次项目 HTTP 测试因沙箱禁止回环端口绑定而失败；正常权限重跑已通过，
  保留[原始错误](evidence/three-d-d1a-2026-09-08/initial-sandbox.txt)。
- 独立源码复核、fmt、docs、diff 检查通过；Windows 未实际运行。
  本批无新 UI/3D 画面，不将存储测试记为三维视觉验收；多 Blob 发布在后续增量完成。

## D1b 验证记录

[暂存合同](../../project/docs/import-staging.md)明确 Session/Provider/principal/Head 绑定、
单块/累计/活跃任务预算、封存、取消与保留根；不提供直接写作者状态的旁路。
准备命令继续无持久化写入，正式资源图发布/端口待 D1c/D1d 接通。

- [6 项暂存回归](evidence/three-d-d1b-2026-09-08/staging.txt)通过：缺块/损坏、重复与预算、
  跨会话/用户、取消、Head 过期、CAS/manifest 故障、封存重试及重开后旧句柄失效。
- [77 项项目内核测试](evidence/three-d-d1b-2026-09-08/kernel.txt)通过；
  [发布/可靠性日志](evidence/three-d-d1b-2026-09-08/publication-reliability.txt)中另有 1 项
  发布与 4 项可靠性测试通过（其中先前 5 项暂存回归被最终 6 项结果替代）。
- [实际 Chrome](evidence/three-d-d1b-2026-09-08/browser.txt)编译及运行通过：
  暂存/封存/取消/重开 1 项，存储 5 项。CAS 缺失时用前缀下界 + 单 key 查询判断目录，
  不再为 miss 收集全部 keys；只增加既有 web-sys 的 IdbKeyRange feature，无依赖版本变化。
- 原生探针：`cargo build --locked -p cell_project --example import_staging_profile`，
  再分别用 `/usr/bin/time -l target/debug/examples/import_staging_profile 1` / `64`。
  [4 MiB 基线](evidence/three-d-d1b-2026-09-08/profile-4-mib.txt)峰值 RSS 17,432,576 bytes，
  [256 MiB / 64 块](evidence/three-d-d1b-2026-09-08/profile-256-mib.txt)峰值 RSS
  17,039,360 bytes，暂存+封存 18.312 秒，最大块 4 MiB，Project Revision 0、0 assets/working copies。
  这是当前 Mac debug 构建的暂存工作集，不是发布、Undo、来源解码器或 GPU 工作集门禁。
- 首次探针功能运行成功，统计工具的 sysctl 被沙箱拒绝；正常权限完成上述内存测量，
  见[初次日志](evidence/three-d-d1b-2026-09-08/profile-initial-sandbox.txt)。
- 独立源码复核、fmt、docs、diff 通过。取消不做 GC；重开不恢复授权 Run；
  Windows、native/Web worker、完整候选图与大资源原子发布仍未验收。

## D1 独立 FBX 后端小样评估

[固定版本评估与复现](evidence/three-d-d1-ufbx-2026-09-08/README.md)使用官方 ufbx v0.23.0，
MIT/Unlicense 双许可，不将第三方源码、fixture、SDK 或新依赖加入工程。

- Mac arm64 严格 C99 编译 + ASan/UBSan 实际运行通过；官方静态立方体、嵌套 mesh、
  sausage 三动画与 Maya 关键值/pivot 样例通过；完整父链包括非 mesh 祖先。
- bake/direct 的 25 个时间点对照设置显式门限：位置 1e-6 米、scale 1e-6、
  quaternion 的 1-abs(dot) 1e-8。全部通过；未验证最终蒙皮顶点或渲染画面。
- Web 实际构建受本机 Apple clang 无 wasm target 限制；不能据上游 CI 宣称浏览器可用。
  固定版本 UFBX_NO_MALLOC 的 void 宏配置错误另在原生复现，默认原生构建不受影响。
- 结论：保留为 D5 原生 FBX 工具侧首选候选；正式集成仍需 FFI、Windows/Web、
  复杂变换/动画、预算/取消、材质/贴图、稳定来源身份与视觉对照门禁。

## D1c 验证记录

- 引用式发布把大块的摘要/长度保存在 ChangeSet；Prepared 后逐块安装、flush，再发布
  Content/Head。schema 2 保持可读；schema 3 校验 canonical 对象目标，禁止删除/换绑。
- 审计修复最终 batch 前的外改复核，并将 Undo/Redo 激活旧版本所需的 non-content 依赖
  持久写入日志；Applying 恢复也校验，完好的 canonical 对象不要求保留 staging CAS。
- [原生测试](evidence/three-d-d1c-2026-09-08/native.txt)：85 项项目内核 + 6 项暂存 +
  1 项真实桌面发布/只读重开 + 4 项可靠性，共 96 项通过、0 failed/ignored。
  新回归覆盖两类后端每个持久化边界、缺块/损坏/外改、旧日志、响应重试、历史块恢复、
  import → Undo/Redo → 所有 Blob 角色重开；损坏时保持已成功 Revision。
- 工作集结构：8 个 1 MiB 块逐块读取（每次读取都有预算），最终原子 batch 小于 32 KiB；
  4 MiB 辅助块的 ChangeSet/备份记录各小于 64 KiB。此为复制/引用结构断言，
  完整候选图的实际峰值 RSS 留待 D1d 贯通测量；旧正文/保留大块不冒称受新 4 MiB 上限约束。
- [wasm32 检查](evidence/three-d-d1c-2026-09-08/wasm.txt)通过。
  [实际 Chrome](evidence/three-d-d1c-2026-09-08/browser.txt)完成 3 MiB 分块发布、
  幂等重试、重开及删除暂存副本后的保留块发布；此测试已加入 CI。
- 初次原生全组在集成测试加载阶段发生 SIGBUS；[加载器诊断](evidence/three-d-d1c-2026-09-08/loader-diagnostic.json)
  显示 dyld 读取失效文件映射、内核记录 backing vnode force unmounted，尚未进入测试；
  [原始日志](evidence/three-d-d1c-2026-09-08/initial-loader-failure.txt)保留，最终复验通过。
  一次补充内核测试因沙箱禁止 HTTP 回环监听失败，见
  [原始权限错误](evidence/three-d-d1c-2026-09-08/initial-sandbox.txt)，正常权限最终全组通过。
- 独立只读审计、fmt、docs、diff 检查通过；无第三方依赖变动。Windows、完整导入候选图
  与新三维画面尚未验收；下一批 D1d 接入身份分配、领域校验、依赖及正式 Session 端口。

## D1d 验证记录

- `ImportCandidateGraph` 提供局部 key、相对路径、类型、小描述、分块引用与具名绑定。
  领域 Adapter 生成规范正文并校验块布局；Session 一次分配持久身份、验证直接引用、权限与
  新候选依赖环。Prepared 保持零持久写，应用前重验 Seal 的会话、主体、Head、phase 与全部块。
  所有候选资源、目录、Revision 与依赖共用一笔 ChangeSet/Head/Undo。
- Desktop/Web 正式端口保留只读、租约、外改及独占会话操作边界；Web 暂存 Future 中断
  可继续正常写入，应用沿用既有恢复和 generation 广播。Remote 明确 Unsupported。
- 审计修复两个完整性缺口：新引用的历史 pinned 版本全部 Blob 写入只读 Journal 依赖；
  普通保存、外改接收/保留本地与迁移遇到多 Blob 版本时拒绝单正文降级，保留已保存数据与草稿。
  新生效浮动引用也检查确切版本；普通被引用正文资源保存仍通过正向回归。
- [项目原生回归](evidence/three-d-d1d-2026-09-08/native.txt) 148 项、
  [Scene Adapter](evidence/three-d-d1d-2026-09-08/scene.txt) 13 项，及
  [最后的引用展开预算回归](evidence/three-d-d1d-2026-09-08/reference-budget.txt) 1 项通过。
  其中候选图覆盖共享 4 MiB 块、精确预览、prepare 零写、单次 Head、Undo/Redo/重开、
  缺块/同长损坏、身份/权限/过期、坏图/预算和 Head 中断恢复；4 MiB 图的 History 与最终
  batch 均小于 64 KiB。原生批量运行在完成所有实际项目测试后停止等待仅含零项原生用例的
  Web 测试程序，范围见[说明](evidence/three-d-d1d-2026-09-08/native-scope.txt)。
- [Chrome 真实运行](evidence/three-d-d1d-2026-09-08/browser.txt) 2 项通过：3 MiB 四节点图
  发布/Undo/Redo/重开、prepare 后取消、只读拒绝和暂存 Future 中断。已接 CI；
  [wasm32 共享代码与 cell_editor 检查](evidence/three-d-d1d-2026-09-08/wasm.txt)通过。
- 原生完整流程测量包含暂存、封存、prepare、发布、Undo/Redo、重开：
  [4 MiB](evidence/three-d-d1d-2026-09-08/profile-4-mib.txt)峰值 RSS 16,793,600 字节，
  [约 256 MiB / 256 个资源](evidence/three-d-d1d-2026-09-08/profile-256-mib.txt)为
  21,757,952 字节；审阅数据分别 4,090 / 254,038 字节。
  这是 synthetic 领域的工作集测量；[平台与测量范围](evidence/three-d-d1d-2026-09-08/profile-context.json)
  记录调试构建和并行构建干扰，耗时不作为 release 性能门禁。默认忽略的大资源用例已单独运行两档。
- 初次内核测试有一次沙箱拒绝本地 HTTP 监听，
  [原始错误](evidence/three-d-d1d-2026-09-08/initial-sandbox.txt)保留；正常权限回归通过。
  fmt、docs、diff 通过；没有第三方版本变更。Windows、来源解码 worker、GPU 上传与新画面
  尚未验收。下一批 D1e 固定 Model/Material/Texture/SourceMap 和导入报告，再接 D2 来源闭环。

## D1e 验证记录

- [静态资源 v1](../../three_d/docs/asset-format-v1.md)冻结 schema/扩展名、确定编码、稳定局部身份、
  右手 Y-up 米制、little-endian typed spans、PBR/Unlit/MatCap 及 RGBA8 mip 语义。
  解析先限描述字节，布局检查溢出/越界，实际块检查摘要、所有位置/索引/方向与 bounds。
  SourceMap/ImportReport 记录 namespace、来源身份、baseline、工具版本及明确损失；
  来源实际摘要与最终生成图对照在 D2 接入，当前不登记假 importer。
- `ThreeDResourceAdapter` 接入真实候选图、具名绑定和 typed/pinned 引用。审计发现并修复
  普通文件导入绕过块要求、文件类型与正文错配，以及缺 Adapter 时静默接受新规范扩展三处入口。
  新 `validate_content_only_commit(kind, bytes)` 同时保护普通导入、外改与正文保存。
  复制保留外部 pinned 引用；缺少目标 Revision 映射时拒绝同时复制 pinned 目标。
- [领域原生测试](evidence/three-d-d1e-2026-09-08/native.txt)48 项通过：cell_3d 24 项、
  Scene Adapter 既有 13 项、新资源集成 11 项。真实 Model→Material→Texture 图覆盖
  准备、发布、Undo/Redo、重开、删除保护；坏索引、缺角色、未知 slot、类型伪装、缺 Adapter
  在发布前拒绝。普通 Material 导入仍记录 typed pinned 纹理依赖并保护目标。
- [实际 Chrome](evidence/three-d-d1e-2026-09-08/browser.txt)19 项通过，复用同一固定资源
  字节/二进制及来源记录回归；未根据 wasm 编译推断浏览器运行。
- 本批只新增现有锁定 wasm-bindgen-test 的目标测试依赖，不新增或升级第三方版本。
  来源解码/worker、跨资源 UV/子引用/世界矩阵编译、HDR/压缩纹理、GPU 上传与新三维画面尚未验收；
  Windows 未运行。Model 逻辑扫描量与项目物理读取预算分开，不声明来源解码器或总 CPU 门禁。

- [受影响项目回归](evidence/three-d-d1e-2026-09-08/project.txt)114 项通过：85 项内核、
  5 项外改、8 项候选图、6 项多块保存守卫、10 项资源事务；与领域测试合计 162 项。
  初次 HTTP 测试因沙箱拒绝回环端口而失败，保留[原始错误](evidence/three-d-d1e-2026-09-08/initial-sandbox.txt)，
  正常本机权限最终复验通过。[共享代码及 cell_editor 的 wasm32 编译](evidence/three-d-d1e-2026-09-08/wasm.txt)
  通过；fmt、依赖政策、docs、diff 通过。未将这些结果称为新三维 GUI 验收。

## D2a 静态来源与项目闭环

提交：`1c1f205`。

`cell_3d_tools` 提供异步 bytes/resolver/Sink glTF/GLB 静态档案，保留节点、共享网格、
三角形、UV/颜色、PBR/Unlit、PNG/JPEG、采样器和纹理变换；skin/morph/动画明确拒绝。
原始来源与生成 sidecar 分块留存；完整 source snapshot 才能重用身份，来源变化返回冲突。
`ImportRecord` 固定真实 AssetId/Revision baseline，来源记录不形成反向循环依赖。

`scene_editor::StaticGltfImport` 通过 Project 正式暂存/准备/应用形成单次 ChangeSet；
Project 新增授权精确 revision/role 读取，Desktop/Web 读取均不创建工作副本或历史。
PreservedOnly 允许仅留来源而没有转换目标；来源与记录的身份关系仍严格验证。

- [完整证据与命令](evidence/three-d-d2a-2026-09-08/README.md)：四包原生 253 项，
  最后受影响目标 42 项复验，包含 2 项新增回归，共 255 个唯一用例通过；无失败/忽略。
- 实际 Chrome 47 项转换/来源记录与 3 项 Session 资源读取，共 50 项通过。
- 原生 cell_editor / Scene Workbench 与 Web cell_editor 调用方编译通过；环境 LFS、
  文档、依赖政策及测试、fmt、diff 均通过。依赖只新增本地 tools，未升级第三方。
- 图发布、整组撤销/重做、只读重开、源文件和具名块可达、固定 baseline、长路径、
  预算、取消、中途 future drop 清理、第三方验证前危险输入均有回归。
- Host 必须保留 job 直至 apply 成功或 cancel；没有 Drop 自动取消。未完成 manifest/CAS
  仍保守留存，不宣称磁盘 GC。decoder 工作集只做准入/累计预算，不是第三方内部硬分配上限。
- 本批没有三维 GUI/视觉验收；Prefab 生成与展开、场景实例和正式视口继续 D2 后续增量。
  非空旧材质列表尚无稳定槽映射，不能按数组位置偷偷绑定。Windows 未实际运行。

## D2b 授权场景快照与静态展开

提交：`f7f86ae`。

完整作者读取经 Desktop/Web QueryPort 复用草稿、保存、初始正文及权限、Head、预算、取消边界；
不创建 WorkingCopy。SceneResourceSnapshot 固定项目版本，重新授权每份资源正文，
显式 pin 与浮动 current 独立解析，复用验证后的规范块。

f64 仿射组合保留剪切及大坐标精度；静态 Prefab 使用稳定派生身份，作者子树不因展开而复制进文档。
模型节点、缓存、inactive 实例、draw、深度和名称均受预算限制；不支持的旧材质列表、overrides、
skin 明确拒绝。Scene/Prefab v1 持久协议未变；本批只新增 cell_3d 到纯 math 的依赖并同步理由/政策。

- [验证证据](evidence/three-d-d2b-2026-09-08/README.md)：117 项原生、17 项真实 Chrome 通过；
  1000 个模型实例共享 1 Primitive，连续变换不重新读几何且保持相同 Arc，保存与只读重开投影一致。
- 旧 pin 与当前浮动 Material/Texture 同时加载、缓存篡改、授权失败与恢复、固定版本竞争均有回归。
- 原生 Cell Editor / Scene Workbench、Web Cell Editor 调用方编译、LFS、fmt、文档和依赖政策通过。
- Prefab 生成、材质覆盖与正式 Viewport 继续 D2 后续批次；本批无 GPU/GUI 视觉验收，Windows 未运行。

## D2c 生成 Prefab 与身份 sidecar 升级

静态转换现在输出独立 Prefab 草稿，经正式 Adapter 用真实 Model candidate binding 构建
规范单根 Prefab，稳定根/Transform 规则沿用 v1，MeshRenderer 身份按资产命名空间派生。
Model 层级不复制到 Prefab，空材质列表使用稳定模型槽默认绑定。

来源 identity sidecar 升为 v2；精确匹配的 v1 只新增所有源 Scene 的独立 Prefab 身份，
保留全部旧 ID 与首次分配顺序。v2 recipe 验证 Model/Prefab 的独立根映射和真实 pinned baseline；
旧来源记录继续可读，Scene/Prefab v1 未迁移。两个应用组合根注册三维资源/来源记录 Adapter。

- [验证证据](evidence/three-d-d2c-2026-09-08/README.md)：90 项原生、53 项真实 Chrome 通过；
  一次发布四种资产，双 Prefab 实例共享几何，撤销/重做和只读重开一致；留存 sidecar 与 recipe 相符。
- 格式、绑定、碰撞、v1/v2 坏身份、预算和缺 Adapter 都有回归。Prefab v1 本身不存 Model pin，
  ImportRecord 分别固定 Prefab 与 Model，不能把 Prefab 引用描述为传递性历史固定。
- 原生与 Web 调用方编译、LFS、fmt、docs、依赖门禁通过；本批无第三方依赖或锁文件变化。
- 文件选择、场景放置、稳定材质覆盖和正式 Viewport 尚待后续 D2 增量；本批无 GPU/GUI 视觉验收。


## D2d 外部图像与同帧合成

EUI `ExternalImage` / `PaintImage::External` 只传进程内身份，render 持有经过尺寸/预算
检查的目标和绑定。每次 draw 解析当前 ID，支持无网格上传的首次注册、resize、替换与注销，
并沿原 painter order 保留裁剪和图文叠放。

`EuiApplication::encode_gpu_frame` 在成功取得 surface 后向同一个 encoder 编码离屏生产，
Host 随后编码 UI、提交并呈现。Web 合法零 draw 帧不再被误报成启动失败。

- [验证证据](evidence/three-d-d2d-2026-09-08/README.md)：556 项原生唯一用例和 4 项 Chrome
  WebGPU 用例通过，含实际像素、文字遮挡、透明度与纹理替换；native/wasm 调用方编译通过。
- Metal 回归抓到跨 Instance Device Eq 碰撞，已改为宿主共享 Arc 所有权身份，并复验旧画面保留。
- 默认预算只覆盖注册图像；调用方留存的旧目标与 resize 峰值另计。sRGB 输出经过像素验收，
  非 sRGB 输出沿用旧策略，不能外推线性混色正确性；Windows/WebGL2 未运行。
- 本批无实际三维 GUI；正式 `render::three_d`、文件选择、场景放置/编辑和可见闭环继续 D2。

## D2e 验证记录

[静态基础颜色预览合同](../../render/docs/static-scene-preview.md)和
[完整证据](evidence/three-d-d2e-2026-09-08/README.md)对应本批正式入口。

- `cell_3d` 增加 Model primitive/Texture mip 安全解码；输出预算在读取/分配前检查，
  校验长度、摘要及既有属性/索引/边界不变量，保持多块顺序与小端布局。
- `render::three_d` 消费宿主冻结的授权资源快照；不读取 ProjectSession 或来源文件。
  几何按固定 Model revision/primitive、纹理按固定 Texture revision 共享；浮动纹理升级
  即使 Material revision 不变也重建绑定，缓存命中仍检查当前快照包含该资源。
- 基础预览支持线性色因子/顶点色/sRGB 基础纹理、UV0–3/变换/采样器/mip、
  Opaque/Mask/Blend、深度与镜像绕序。PBR 返回基础颜色预览诊断；MatCap 明确拒绝。
- 多视图各持有相机、实例 buffer 和深度；每次编码按 encoder 顺序复制相机/实例，
  同一 view 在一次提交中的两次编码也互不覆盖。大世界透明排序先相对化平移再加局部中心。
- 原生 112 项唯一测试通过：cell_3d 66 + render 46；其中 5 项新增三维真实 GPU 像素，
  既有外部图像/图集/矢量回归通过。2 项既有 lib 内 ignored GPU 测试未计为执行通过。
- Chrome 12 项通过：与 Mac 同体的 5 项真实 BrowserWebGPU 像素 + 7 项纯 CPU 解码。
  Mac 记录 Apple M4/Metal；浏览器未披露硬件名称，不外推具体 GPU 型号。
- 固定 1000 实例共享 1 份 geometry/texture，提交 1 个 opaque draw；改变 Transform
  不读取 Blob、不上传几何/纹理。每次 view 编码仍上传 64,000 字节实例矩阵和 64 字节相机，
  不宣称空闲实例零上传或帧率达标。
- 缺资源、错误 pin、缺 UV、三类资源预算、非法 camera/f32 溢出、跨设备与 view
  预算失败保留旧完整资源或旧 view；真实像素验证了浮动贴图刷新、透明排序、深度、
  sRGB 编解码、UV 变换、镜像及大原点局部深度。
- cell_editor / Scene Workbench 的 native 与 wasm 检查通过；环境、fmt、docs、依赖政策、
  生成图及 diff 检查通过。初次 wgpu 29 depth 字段类型错误保留在证据中，修复后通过。

本批尚未接入实际编辑器三维视口；不将离屏 GPU 回读或应用编译计为 GUI 交互验收。
下一批继续 Scene Workbench 的导入/明确目标放置、Transform/材质绑定、保存重开和真实
视口，再由 CellEditor 组合。D2 完整退出条件仍未完成；D3 光照、完整峰值预算、设备恢复、
Windows 实机以及其它 D/F 阶段保持待实现状态。

## D2f 原生工作台接入

[完整证据](evidence/three-d-d2f-2026-09-08/README.md)记录本批编译、自动化、实际窗口与未完成门禁。

- 独立工作台连接现有授权 Scene 快照、`render::three_d` 与 EUI 外部图像；
  新 `ImageViewport` 只输出拖动/缩放/激活意图，`OrbitCamera` 单独维护临时观察状态。
- GLB 导入和 Explorer 使用同一 ProjectSession。重复同名导入产生独立资源目录与来源身份；
  导入只选择本次唯一 Prefab，按钮或单资源拖入才实例化，默认世界原点。
- 自动打开仅针对项目唯一 Scene；多 Scene、已删除 Scene、失效实体和失效拖入目标都不会
  回退到另一个身份。选中实体的 X/Y/Z 写入完整 TRS，保留旋转/缩放并使用项目历史。
- 层级与属性来自当前授权快照；刷新失败保留旧画面并停用旧属性。GPU 编码中发现的新错误
  会安排下一帧更新状态，避免静止窗口隐藏错误。
- 共享 ProjectExplorer 增加有预算的外部放置目标，内部文件夹移动优先；共享 EUI 修正
  次键捕获归属与取消。最小窗口中工具栏换行，保存按钮保持在编辑区域内。
- 原生窗口实际显示双色立方体；选择读取正确作者坐标，Prefab 拖入创建第三实例，Y 拖动
  可见该实例上移。实际发现 Cmd+A 和 Undo 后失焦覆盖问题，已在 InputNumber 增加选区、
  剪贴板及权威回显处理，并补空选区退格和跨帧连续拖动回归。

原生最终 Workbench 12 项、InputNumber 选区 10 项通过；共享组件/项目/宿主 198 项、
指针路由 40 项、相机 3 项、其它输入集成 20 项与数值控件既有 5 项通过；正式 CellEditor
调用方 41 项通过，共 329 项唯一用例。原生构建、两个应用 wasm 检查及格式/文档/依赖门禁通过。
本批不重复计入 D2e 的 GPU 回读；此前两个输入缺陷由实际窗口发现，最新修复由自动化验证。

Mac 在保存验收期间锁屏，工具无法解锁；最新二进制的数值替换/Undo、导入对话框、相机、
最小窗口和交互后保存重开尚待继续，不能标记完整 GUI 已通过。Web 写会话与三维首帧、
正式 CellEditor 三维视口、精确鼠标落点和材质绑定仍为 D2 后续；D2 整体尚未完成。

## D2g 正式编辑器场景接入

[完整证据](evidence/three-d-d2g-2026-09-08/README.md)分别记录自动化、编译、窗口与限制。

- `scene_editor` 提供共享自包含 GLB 导入和显式 Project/Scene/Revision 编辑准备，原生工作台
  复用导入流程；正式编辑器由同一 Session/TaskHost 执行读取、创建/删除、Prefab 实例化、坐标和保存。
- 异步结果绑定项目、Scene 和请求代次；已发布修改即使随后切换场景，也必须消费 Diff 和历史。
  坐标输入绑定用户所见实体和快照，XYZ 同次手势形成一次 Undo，切换/取消不会重定向旧输入。
- 层级、属性、基础颜色视口及观察相机进入正式工作台，平台文件选择只负责有界字节读取。
  GPU 失败保留旧图并停用场景编辑，清除草稿；当前有效场景实际绘制成功才恢复。
- Web 只读写入口与 Mac 统一为 ReadOnly，真实授权拒绝仍是 PermissionDenied；新回归证明失败后
  作者全文、目录、历史和投影不变。可选 demo 只通过正式 Provider 创建独立已保存工程。
- 原生 Scene 52、正式应用 57、独立工作台 12，共 121 唯一项；真实 Chrome 17 项通过。
  native/wasm 构建和环境、格式、文档、依赖政策门禁通过；无第三方版本升级。
- Mac 正式窗口呈现两个双色模型，验证全选替换、Undo 后失焦不回写、Redo、Y 位移、保存、
  相机旋转和缩放；另一个只读窗口重开后保留左实例 `[-3,1.25,0]` 且写入控件禁用。
  可写窗口有后续手动草稿，予以保留；只读重开不等同于关闭全部写会话后的干净重开。

Web 本机服务已构建，浏览器工具因无法核验管理员安全策略拒绝页面导航；本批不能记为 Web
Canvas 首帧或页面交互通过。原生文件对话框、右键平移、最小窗口、完整干净重开，以及稳定
材质绑定和正式 Browser 指针拖入继续后续增量；Windows 未运行，D2 整体尚未退出。

## D2h 正式 Browser 指针拖入

[完整证据](evidence/three-d-d2h-2026-09-08/README.md)区分代码、输入回归与实际窗口状态。

- Tiles/List/全文件 Tree 复用共享拖动生命周期，外部目标保持完整来源身份和有界完成队列；
  内部目录移动继续使用原项目操作。正式场景以世界原点创建单个 Prefab，一次操作可完整撤销。
- 释放时重验 Scene/项目/版本和实际可见视口；模型导航后重新注册目标，布局变化取消旧手势。
  Tree 父控件接管拖动后清除未完成点击，取消到松开期间不产生残留选择。
- 原生 281 项唯一测试通过：组件 192、正式编辑器 65、独立工作台 12、EUI Tree 12；
  覆盖实际 UiRuntime 指针、授权与过期拒绝、Undo/Redo、保存重开和路径保留。
  native/wasm 编译通过，无第三方依赖或锁文件变化。
- Mac 初版实际窗口复现了切目录后目标授权丢失；已补失败前回归并修复。
  首次重开遇锁屏；用户继续后，修复后的实际拖入、一次 Undo/Redo、坐标编辑、保存及完全关闭
  写会话后的重开均通过。原生项目/GLB 对话框和缩小窗口后的工具栏换行也已实际检查。

本批不将输入路由测试代替真实窗口验收；Web 页面安全策略阻塞仍未解除，Windows 未运行。
稳定材质槽覆盖和其正式数据迁移继续下一增量，D2 整体尚未退出。

## D2i-1 通用项目关系校验

[实施方案](three-d-material-bindings-plan.md)已明确版本迁移、完整目标身份、复制映射、
通用项目校验、旧客户端写入屏障和四个提交批次。初始源码审计确认 Adapter 缺少跨资源
正文校验入口；本批已补充[正式协议](../../project/docs/domain-relations.md)，实现基线为 `1d09510`。

- Adapter 显式启用后，Project 统一校验权限、完整资源/revision 身份、描述长度与摘要；
  领域解释成员归属，多轮读取有累计字节、描述数、要求数和深度预算。
- 候选操作重验全部启用领域的保存 baseline 和不同作者正文，覆盖未修改引用方及旧索引缺失；
  依赖只读保存版本或精确 pin，联合导入可读尚未发布的新对象。
- prepare/apply、Undo/Redo、Checkpoint、导入、外部修改、迁移及作者读取接入同一规则。
  发布与恢复持续保护已读取的描述对象；故障不能推进内存状态或历史。
- 含关系证据的迁移意图使用 schema 2，旧恢复器拒绝接管；此保护不代替 D2i-2 的项目
  写入 epoch。未启用领域保留原流程，MetadataOnly 打开不冒充全领域验收。
- [完整证据](evidence/three-d-d2i-1-2026-09-08/README.md)记录原生受影响包、wasm 编译与
  两项真实 Chrome/IndexedDB 断开重连回归；小型测试领域不依赖三维格式。

本批未修改三维格式、启用三维关系 Adapter 或迁移实际项目数据，没有新增 GUI 验收声明。
该批之后由 D2i-2 实现 Scene/Prefab v2、成员关系校验与项目版本屏障，再进入材质编辑；
Model/Material/Texture 继续使用现有 v1 描述。

## D2i-2 领域格式、关系与迁移

[v2 格式](../../three_d/docs/material-bindings-v2.md)与[完整证据](evidence/three-d-d2i-2-2026-09-08/README.md)
记录正式规则及各层验证，实现基线为 `8a293d7`。

- Scene/Prefab v2 采用完整 Model/slot 与 Definition/entity/component 身份；无记录、Material
  引用、显式空值分别表达继承、指定材质、无材质。默认 v1 与空新字段的既有编码保持。
- 三维 Adapter 启用通用关系校验，检查保存 Definition 和 Model 的完整成员链与精确材质 pin。
  纯校验、引用枚举、Diff、删除保护和复制同步；独立复制 Model 不改变外部 Definition 的目标。
- 显式迁移同时保留并转换 baseline/draft，拒绝猜测非空旧覆盖映射，项目推进 epoch 5。
  intent schema 3 固定目标版本，首条屏障 Journal 即为 5；恢复及祖先链禁止版本降低。
  普通新项目仍为 epoch 4，未迁移实际用户项目。
- 已补版本迁移故障扫描、错误/失效目标、保存与草稿分离、pin 归属、联合复制、Undo/Redo、
  保存重开及真实 Desktop/DB 打开链回归；Chrome/IndexedDB 真实断开重连验证两份正文。
  大量共享绑定的重复描述要求与独立 raw content 版本漏检均保留失败前/修复后证据。
- 本批所有非空新绑定在静态投影中明确 Unsupported。格式/存储回归不代表材质效果验收，
  旧客户端部分为冻结接受规则回归，没有运行旧客户端二进制。
- 12 个受影响包及调用方的原生 all-targets 共 547 项通过、0 失败，1 项既有导入内存测量
  显式忽略；真实 Chrome 格式/投影 24 项、IndexedDB 3 项通过。全 workspace all-targets
  编译、同组 wasm 编译及格式/文档/依赖/环境门禁通过，没有锁文件或第三方版本变更。

D2i-3 已接入快照解析、正式 Action 与沿用现有风格的属性区，见下节；
D2i-4 继续原生/Web 实际交互、视觉与共享资源计量验收。Web 编辑器页面阻塞未记为解除，Windows 未运行，
D2 整体尚未退出。


## D2i-3 快照继承、正式 Action 与属性区

已实现三层材质解析与实例隔离，保留精确 pin 与显式空值；快照加载覆盖资源且复用共享
几何块。正式 Scene/Prefab Action 与 UI 使用同一 Project 事务，保存、历史、重开与删除
保护保持完整目标身份。Inspector 沿现有暗色布局，提供槽位、三态、固定版本和来源；
v1 明确启用，旧菜单与旧帧、只读/忙碌/失败预览不能重定向写入。

241 项原生测试（含 5 项 Metal 像素回归）、7 项真实 Chrome 投影测试、共享 Web 编译及
当前原生构建通过。示例应用正常权限下启动并创建保存的双实例项目；GUI 控制连接超时，
没有本批实际鼠标材质切换或运行截图。开发前 PNG 仅为设计参考。
详见[本批证据](evidence/three-d-d2i-3-2026-09-09/README.md)。

D2i-4 仍需实际 Desktop/Web 材质切换、视觉验收、槽重排与共享几何上传计量；
UI 队列测试、原生进程启动和既有 GPU 测试不替代这些专项门禁。

## D2i-4 材质交互与 GPU 验收

本批从 `9411012` 开始，修复实际运行发现的 Select 方向键不导航、失效鼠标手势结束后键盘
仍被阻断、固定版本标签相同和材质表单裁切。原生实际完成三态切换、固定版本、Undo/Redo、
单实例外观隔离与保存重开。Metal 与 Chrome WebGPU 各 7 项像素测试通过；材质变更不读取
几何块或上传共享几何，新 Model revision 的槽重排保持身份与像素，同时正确计入几何重传。

完整状态和原始证据见 [D2i-4 验收记录](evidence/three-d-d2i-4-2026-09-09/README.md)。
最后的表单布局、重开后 pin 字段和只读窗口已在 `9e83d0e` 最终二进制复验通过，
只读操作前后 Scene 摘要保持一致。实际 Web 页面续验仍因管理策略校验不可用而阻断，
不标记 D2i-4 完整退出。扩大 EUI 测试还发现与基线源码相同的
Breadcrumb 左右键交错契约失败，独立记录，不纳入材质修改。
