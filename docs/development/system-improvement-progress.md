# 系统改进实施记录

用户于 2026-09-06 批准执行[完整计划](system-improvement-plan.md)，完成后统一验收。
起点：`0488391`；实施分支：`codex/system-improvement`。

## 当前状态

- I0–I6：批准范围内的生产整改已实现、逐包验证并提交；下方保留各阶段当时的记录。
- I7：全库测试、严格 Clippy、WASM、真实 Chrome、实际旧程序拒绝、9 个 SIGKILL 恢复点通过；Web 保存重开及关键操作已取证。
- A4：公开六任务引导试跑通过，另完成两个独立子代理的 T6 所有权分工、需求补充与整合回归。
- Mac 现有入口续验已完成，见[Mac 记录](mac-system-acceptance.md)；仍待 Windows 执行及用户复核。生产远程 Gateway 未部署；不宣称生产服务 E2E。
- 完整交付与原始证据统一见[验收页](system-improvement-acceptance.md)。

## 环境准备

- 开始时仅有上一轮计划和文档索引改动；保留并纳入已批准计划。
- `git lfs checkout` 已实体化本地缓存的 100 个资源；没有修改全局 Git 配置。
- 后续自动化、运行与视觉验收分别记录；尚不宣称全部平台通过。

## 第一批回归与修复

- B1/B2 基线提交 `b31bb54`：固定 Rust 1.90.0/Cargo.lock，100 个 LFS 对象摘要检查通过；
  ChromeDriver、cargo-audit 尚未安装，GPU/GUI 未由环境脚本推断为通过。完整 CI 整理仍待完成。
- S1 / C04 提交 `61ab12d`：相同路径移动回归在旧 Desktop 实现上报 NotFound；修复后
  `cargo test --locked -p cell_storage` 15 项通过，含真实临时 Desktop 文件与 Memory 契约。
- S2a：失败 Checkpoint 回归在旧实现上因 recovery_required=false 失败；共享持久入口修复后通过。
  候选校验、错误分类与可信宿主策略更新均走同一发布边界。
- S3a/S4a：复制/删除产生非法 Catalog 时拒绝发布；外部 Content 不再被元数据 reload 假接受。
  临时 Desktop 项目验证原文件、Revision 和重开仍成立；完整生命周期/接收仍待 I2。
- R1：Blueprint/editor 定向测试共 41 项通过，含数据环、200 节点深链、超大 Duration、
  不存在的 Pin、Vector/Object 恒等连接。真实应用错误展示仍待运行验收。
- 共享基础检查：storage/db/project/blueprint/editor 的 wasm32 检查通过；不等同于真实浏览器测试。

- E1/E2：完整快照公共 Diff、UI 位置移动、Scene 层级/组件校验和完整语义投影已实现；
  semantics/editor/ui_editor/scene_editor 共 45 项测试通过，相关 wasm32 检查通过。
  包含超过 4,096 个语义节点、错误文档/Owner 引用、材质替换、属性名碰撞及双向 Diff 回归。
  协议升级为 schema 2，新增 NodeUpdated，见 ADR 0021；远端协议协商仍待 A3。

- R4a：Control 对外 DTO 不再携带原始 VariableSnapshot；敏感默认值、层值、约束、错误、
  历史与事件的合成泄漏回归通过。core/console/cell_eui_console 共 44 项测试通过，
  三者 wasm32 检查通过；队列限额仍待 R4b。

- R3：Path/UiMesh 的路径入口返回可诊断错误，细分具有坐标、点数和深度限额；SVG 失败回滚
  当前图形。math 共 115 项测试通过（含 6 项文档测试），覆盖异常数值、共享预算和回滚；
  math/EUI 的 wasm32 依赖检查通过，实际异常 SVG 界面展示仍待 I7。

- R2：仅缓存传递纯计算；循环、事件、异步消费、输入更新与共享子图步数/深度/取消
  回归通过。blueprint/editor 共 45 项测试通过，wasm32 检查通过。运行预算采取保守的
  累计数据记账，不声称精准峰值内存计量；真实应用运行仍待 I7。

- R5：Skeleton 通过 try_new 校验并按独立拓扑顺序求值，保留蒙皮索引；glTF 层级
  迭代校验并传播领域错误。animation/gltf 的 13 项测试及 wasm32 feature 检查通过，
  包含真实 glTF JSON 导入、父关节后置和循环拒绝；渲染窗口验证仍待 I7。

- R4b：Control 队列限制请求数、累计排队字节和单请求大小；try_send 过载返回、排队取消、
  分帧条数/时间预算与预留字节释放回归通过。core/console/cell_eui_console 共 46 项测试
  通过，wasm32 检查通过。已开始的同步处理器不被抢占，宿主需保持其及时返回。

- A1/A2/P3：更新根 AGENTS 与当前架构导航，清除 input 旧 eui feature/apply 和强制 core 规则；
  math/blueprint 移除无用途 core，input 的 core 依赖由 ecs 控制。独立 JSON 政策覆盖 normal/dev/build、
  optional、target 与带理由测试例外；3 组负例测试通过，重新生成依赖图不能批准违规边。
  math/blueprint/input 共 190 项测试通过；input 无默认与显式 ecs 各 52 项通过，相关 wasm32 检查通过。
- B2 依赖安全：移除 render 只为颜色类型引入的 GLDF 网络依赖链，锁文件包数 571→547；
  RustSec 重跑漏洞项为 0，保留的维护/测试 oracle 提示及实际可达性见 dependency-security.md。
  浏览器 runner 已在独立临时工具目录安装 0.2.128，系统原有 0.2.104 不被覆盖。

- B2 严格门禁：清理实际全库 Clippy 报告中的借用、测试初始化、默认构造和字体查询参数问题；
  `cargo clippy --locked --workspace --all-targets --no-deps -- -D warnings` 通过。
  该基线 `cargo test --locked --workspace --all-targets` 完成，1,129 项测试通过，含实际离屏 GPU 测试；
  这不是 GUI/Windows 验收。R6 后续新增回归单独记录，不并入此计数。

- R6：Native 真实 loopback 请求验证正文大小和正文超时，1 项通过；Chrome 流式响应、
  正文超时/超限与 Future 丢弃后 AbortController 生效，2 项通过。默认上限请求 2 MiB/响应 8 MiB。
- V1 部分：真实 Chrome 的 storage 4 项、project session/user-state 2 项通过；不是 GUI 验收，
  I2 改格式后需重新执行。Chrome 152.0.7977.76，Driver 152.0.7977.82，runner 0.2.128。
- B2 CI：保留 Linux/Windows/Chrome 门禁并增加 macOS，全库严格 Clippy、本地锁文件、
  可选 feature 和 RustSec 检查进入 workflow。远端 CI 尚未运行，不将配置文件等同于平台通过。

## I2 发布内核（尚未切换生产会话）

- 新增 `project::publication`：唯一 Head、内容寻址 Catalog/Session、父 Head 摘要链、
  Prepared/ Applying 分离、重复恢复与只读恢复门禁。领域目标仅允许 Content 与对象目录，
  不允许操作元数据或其祖先。尚未替换现行 ProjectResourceSession 存储路径。
- 7 项原生回归通过：逐个持久化边界故障后重开一致、Prepared 被竞争提交替代、
  历史 Applying 不倒写、同代次多条意图在写前拒绝、外部内容与对象损坏、只读恢复门禁、
  保留目录和非法路径拒绝。故障模拟覆盖单文件发布路径；不等同真实进程强杀。
- 真实 Desktop 发布后以只读挂载重开 1 项通过；真实 Chrome IndexedDB 发布、断开、重开
  1 项通过。命令：`cargo test --locked -p cell_project --lib publication::tests`、
  `cargo test --locked -p cell_project --test publication` 及相同测试的 wasm32 浏览器运行。
- cell_project 严格 Clippy 通过；发布内核持有写租约为调用方前提，尚不声称完整会话迁移闭合。

## I2 受管格式与生命周期接入

- `ProjectResourceSession` 的命令、保存、Checkpoint、策略更新和 Undo/Redo 统一发布 Head；
  Session 与 Catalog 不再重复嵌套。Catalog schema 2 增加退休身份，tombstone 改为 ID，
  删除/恢复迁移身份及依赖，Undo/Redo 保留已发布 Revision。已保存普通副本有自己的 Revision
  并从不可变基线发布 Content；dirty 和领域 ID 重映射的复制仍在后续工作包。
- Desktop 先租约/恢复迁移，再严格加载 Catalog；受管只读会话读取真实 generation 与草稿，
  不恢复写入。db 的全部旧写入口在写对象前拒绝受管项目，旧 ProjectStaging 写入口也拒绝。
  `project.json` 升为 v2，旧 Catalog/Session 固定文件为 schema 0 屏障。
- v1 先在 MemoryStorage 隔离副本中验证/恢复日志，检查连续代次及每个目标的前后摘要，
  再保存原输入、写入可恢复安装记录、设置屏障并发布。歧义和外改保留原文件并返回诊断；
  当前迁移预算 256 MiB、100,000 文件/目录，超限不强行迁移。版本屏障的旧源码二进制补验
  仍在 I7，不把新代码的拒绝测试等同于已运行旧程序。
- 原生 db/project 共 115 项测试通过，包括每个迁移写入边界故障重试、旧 Applying 重排/
  分叉拒绝、旧 tombstone 与 Checkpoint 身份、真实 Desktop v1 打开及只读重开、缓存的旧
  Repository 写入拒绝、保存副本/删除/Undo/Redo/重开/Restore。Chrome 中真实项目生命周期
  与 v1 迁移后只读重开 2 项通过。
- `cargo test --locked --workspace --all-targets` 完整退出成功，1,145 项测试通过，含离屏
  GPU 测试和 benchmark smoke；`cargo clippy --locked --workspace --all-targets --no-deps
  -- -D warnings` 通过。文档检查 173 个 Markdown 通过。真实窗口交互、Windows 执行仍待 I7。

## I2 复制基线、草稿与 Scene 身份

- 复制准备改为异步，按需校验/读取不可变基线；command_id 命名空间派生 Asset/Revision/
  ChangeSet ID，同请求 preview 与 apply 不会各分配一套身份。批量复制重新映射依赖，
  包括指向被复制集合历史版本的固定引用；外部资源引用保持原目标。
- 普通资源与 Scene 支持 clean/dirty/未保存副本，保存基线、dirty 草稿分别保留，源不被
  隐式保存。Scene 实体/组件/Prefab 实例按目标资产命名空间映射；两份镜像共用映射，
  Text 字段不会被字符串替换。UI/Blueprint 的复制仍等待 E3 身份格式，未支持时安全拒绝。
- 新增回归包含 dirty Scene 的 baseline Content/草稿差异、共享根和组件 ID、preview/apply
  ID、Checkpoint→Undo→Redo→重开、未保存副本不伪造 Revision、内部/外部/字面字符串引用。
  这些测试也发现 Checkpoint 时间戳阻止资源 Undo，已移除其并发令牌作用，历史发布刷新时间。
- `cargo test --locked -p cell_project -p scene_editor` 96 项通过；两包严格 Clippy、wasm32
  检查通过。此批没有重复宣称整库或浏览器运行已验证新复制入口；相关综合验证归 I7。

## I2 资产授权（S5）

- Q01 已通过公开 ProjectResourceSession 入口复现：项目 rename Allow 加资产 rename Deny，
  修复前仍 Applied。ChangeSet 现携带作用域要求，prepare/execute/Undo/Redo 按当前策略检查；
  复制在读取源正文前检查 asset.view，Checkpoint 检查全部已保存资产可见性。
- 项目布局操作与资产权限均检查；领域编辑/保存允许仅获得特定资产授权的主体工作。
  撤销创建按 delete，重做退休身份按 restore；拒绝路径不改变 Head、内存状态或历史游标。
- 新增 5 项公开入口回归覆盖项目 Allow/资产 Deny、批量预览与执行、策略变更后的历史操作、
  复制读取和资产级编辑/保存与 Checkpoint。对外查询权限仍在 A3，未将可信宿主快照标为公共授权 API。
- project/UI/Blueprint/Scene 共 134 项测试通过，四包严格 Clippy 与 wasm32 检查通过。

## I2 外改确认范围（S4b 第一部分）

- 发布返回精确的路径/内容摘要回执，Desktop 成功提交仅推进这些路径的 watcher baseline；
  不再刷新整个目录，保留提交期间其他文件的外改，以及目标被再次改回旧内容的变化。
- watcher 改为流式 SHA-256，能发现等长且修改时间未变的正文；遍历限制 100,000 项和
  256 层，拒绝 Content 符号链接。3 项 watcher 回归及项目测试通过，严格 Clippy 通过。
- 外改接收计划和 dirty 冲突选择仍在继续实现，本次未关闭 C03。

## I2 外改计划与接收（S4b）

- ResourceSession 提供绑定 Head/generation/Principal/路径摘要的 ExternalChangePlan；更新保留
  AssetId 并创建 Revision，新增走导入，删除复用 tombstone/依赖检查，相同摘要仅提示疑似移动。
  dirty 的接收外部、保留本地并保存、保留本地副本后接收均为单次可逆 ChangeSet。
- Desktop 与 ProjectSessionExternalPort 接入计划；现有重载入口只自动接收有效 clean 更新。
  打开时依据已发布基线观察 Content，关闭期间的已知外改和未登记文件也保持可见。
  元数据重载仅确认已读到的发布镜像；未知元数据修改不清除告警。
- 普通资源提交也检查 Content 保存基线；捕获之前的摘要冲突返回 Conflict，允许重新准备。
  每个目标安装前以及全部安装后/Head 发布前检查摘要；中途被外部修改则保留外部内容并进入恢复门禁。
  同时修复无 WorkingCopy 时误用空文档的问题，按摘要读取保存基线；导入草稿经 Adapter 校验后转入领域。
- project/UI/Blueprint/Scene 143 项测试通过；5 项接收入口测试覆盖 Undo/Redo/重开、dirty 三种
  选择、未知/删除、无效正文、过期计划和无缓存编辑。原生文件测试验证关闭期间外改→打开→
  重载→rename→重开及未知文件/元数据篡改。故障钩子验证目标安装后再次外改不发布 Head。
- 四包严格 Clippy 通过；project/三个领域/cell_editor wasm32 检查通过。Chrome 中 IndexedDB
  外改计划、v1 迁移和普通项目会话 3 项通过；没有将 IndexedDB 测试等同于浏览器本机目录监听。
- 并发边界见 project-external-changes.md：对不遵守 Cell 租约的外部程序不提供 OS 文件 CAS。
  本阶段没有新增冲突面板，API 选择与已有重载路径已接通，实际 GUI 验收仍归 I7。

## I3 准备与应用协议（E3 第一部分）

- 普通执行内部统一为 prepare_command/apply_prepared。PreparedProjectCommand 持有私有请求、
  候选操作、预分配 ID、Head/状态摘要和 Adapter 注册数量；应用消费原候选，不再运行领域 Action。
  跨会话/过期计划拒绝，当前权限与可写状态重查。底层调用方仍必须持有项目写租约。
- Scene 公开入口验证准备无状态/历史变化，修改原请求不能替换审阅内容，实际 Diff 与审阅 Diff
  完全一致，跨会话与过期计划不改变目标状态。四包 144 项测试通过；project/Scene 严格 Clippy、
  wasm32 检查通过。高层远程令牌与发现接口留在 A3，UI/Blueprint 身份格式继续推进。

## I3 作者身份与格式迁移（E3）

- UI NodeId 与 Blueprint 节点/Pin 改为类型化 UUID。作者 schema 2 保存持久连线端点，
  编译保持密集索引；FormatText 新增参数保留既有输出 Pin 身份和连线。
- 复制在保存基线与 dirty 草稿之间共享映射；删除后新建、Undo 分支新建与重开不复用身份。
  UI/Blueprint 的 schema 1 明确转换，不允许普通数字写引用落到新对象。
- 项目迁移准备绑定状态、Head、权限和转换结果；先备份原字节/映射/当前 Undo，再发布
  Head 3 屏障，随后转换 Content/草稿和 Revision。逐个写入/flush 故障后重开恢复测试通过；
  普通 Undo 开启新段，旧记录只读保留，重复迁移不再次清空历史。
- project/db/UI/Blueprint/Scene 与两个 Workbench 定向测试通过，包括 dirty 复制和 UI
  实际 Adapter 迁移；全库严格 Clippy 通过。Chrome 四项真实测试通过，新增 IndexedDB
  草稿迁移、无副作用预览、重复迁移和只读重开。
- 格式/ID 文档同步更新。旧版本二进制拒绝、实际窗口选择/编辑/保存及 Windows 验证尚归 I7，
  不将合成故障或 Chrome 无窗口测试作为这些门禁的替代证据。

- S3 迁移补验：旧副本的活动/退休 current_revision 与 Checkpoint 统一按 (AssetId, RevisionId)
  派生归属版本，保留源历史，重复转换稳定；6 项迁移回归及项目严格 Clippy 通过。

## I4 领域发现与审阅命令（A3）

- UI/Blueprint/Scene 暴露领域 schema、完整目标种类和真实 affordance，Blueprint 节点枚举
  来自 Registry。查询读取当前草稿、保存 Blob 或无副作用初始投影；验证读取权限和版本游标。
- 页面 1..=4096 节点、正文 64 MiB、投影 100,000 节点、响应 2 MiB；Unknown operation、
  InvalidTarget、Conflict、Denied 和预算错误明确区分。可信宿主全量快照仍不作为外部授权 API。
- Desktop/Web 高层端口支持不可改写准备对象，应用消费原 Diff/身份；Remote 增加查询与
  准备令牌协议，检查请求/预览摘要和 Handle 归属。没有部署生产远端服务。
- 三领域合成客户端通过 query→preview→apply→diff→undo→reopen；UI 覆盖分页/过滤游标、
  权限、只读和无副作用查询，桌面验证过期计划与审阅 Diff。Chrome 六项通过，包含取消写入恢复、实际准备
  端口与异步 Busy。Web 会话移交操作所有权，跨 await 无 RefCell 借用，取消写入要求恢复。

- A3 验证收尾：四包 159 项测试、全 workspace 严格 Clippy 与 project/三领域/cell_editor
  wasm32 检查通过；查询保存正文不物化草稿，超预算请求在准备阶段拒绝。

## I1 Prefab 路由止损（E5a）

- Prefab 先路由到明确标注只读的 Inspector，不再声称 Scene Adapter 能编辑 Definition。
  路由回归同时检查实际 Adapter 拒绝 Prefab 类型。独立 Definition 能力在 E5b 接入后再开放。

## I6 单根 Prefab Definition（E5b）

- 独立 PrefabDocument/PrefabProjectAdapter 具有格式标识、固定单根和独立语义路径；
  共享 Scene 文档操作内核，禁止嵌套/variant。cell_editor 注册并路由独立 Definition。
- 层级/组件编辑、保存、复制、Undo/Redo/重开，Scene/Prefab 格式错配与根删除拒绝通过回归；
  现有 Scene 实例保持 Definition AssetId/root 引用，不虚称完整树展开、传播或 Unpack。
- E1/S3/S5 补齐类型化外部引用：准备、应用、查询和历史恢复检查读取权限与活动资产类型；
  派生 Catalog 依赖与正文一起提交。删除还检查旧 Catalog 缺少索引时的当前作者引用，
  有 256 MiB 扫描预算。实际应用窗口验收仍归 I7。

- E5b 验证：project/scene_editor/cell_editor 共 161 项测试通过，另补旧依赖索引缺失删除
  回归后 Scene 项目集成 9 项通过；三包严格 Clippy 和 wasm32 检查通过。

## I5 草稿引用、日志归档与保留诊断（P1）

- 保存了独立 Desktop 进程、1 KiB/256 KiB 草稿、1/100/1000 次编辑的原始基线；旧实现两组
  1000 次都触及 120 秒预算，只完成 235/232 次。数据包含写入/读取、磁盘、RSS 和重开时间。
- Head 4/Session 3 使用不可变原始草稿引用，活动与退休草稿均校验摘要及长度。旧受管格式
  在租约内先备份/验证、发布旧程序拒绝屏障、再发布引用；每个写入/flush 故障均可重开恢复。
- 完成日志经 copy/flush/remove/flush 归档，普通提交不再扫描全部历史。归档与所有历史
  对象仍保留，失败不把尚未发布的正文当成完成。
- 只读 retention_report 包含当前状态、内存 Undo/Redo、历史、待发布日志和全部迁移备份；
  输出保守可达性与缺失引用，无任何删除 API。预算和未知格式限制写入状态格式文档。
- project/db 测试、严格 Clippy、wasm32 检查与 Chrome 6 项项目会话回归通过。正式性能
  复测与旧二进制实际拒绝证据继续归 I5/I7，不以单元测试替代。

## I5 共享项目适配（P2）

- 新增正式 eui_project 适配层：四个入口共用项目树投影，三个 Arena 共用会话打开、Explorer
  命令、外改刷新与视图状态编解码。只读投影禁用写操作，失效目标不会退回项目根目录。
- 平台用户目录只由正式 Store Provider 定义；视图状态写失败在状态栏可见。领域演示与三个
  高层布局保持独立，正式 cell_editor 继续使用异步 Controller，不使用同步验证宿主。
- ProjectTaskHost 连同后台工作线程、Busy/错误处理及测试提升到 cell_project；正式应用引用
  同一实现。领域注册按名称补齐，修复部分注册重试失败和受管只读查询未注册的问题。
- 六包测试与严格 Clippy、wasm32 检查通过；含共享宿主失效目标/只读回归、部分注册/只读
  注册以及原 UI/Blueprint/Scene 自动首帧测试。真实窗口交互继续归 I7。
- P1 正式实测见 persistence-performance.md：两组完整 1000 次通过；大草稿 100 次编辑写入
  减少约 74.6%，但 RSS 高水位增加，已明确记录而非宣称内存改善。

## I7 综合交付与 A4 协作证据

- 最终生产修正 `d598259`：Web 异步操作完成后立即应用 Inspector 绑定；修复正式创建入口的旧作者格式迁移夹具。
- 全 workspace 97 组测试：1,187 通过、0 失败、1 个原有 release-only 实验忽略；严格 Clippy 与九包 WASM 检查通过。
- Chrome storage/session/user-state/HTTP 共 13 项通过。旧源码程序正向控制与格式拒绝、9 个实际 SIGKILL 断点见进程恢复验收。
- Web 实际创建/路由/重命名、确认删除、Undo/Redo、保存至 Revision 9、刷新重开通过；关键截图和绑定缺陷前后日志归档。
- Astra 六项公开任务保留有效失败/修复/通过；T6 另用两个新子代理分别修复投影、独立增加真实资产只读浏览回归。
  主代理核对所有权、补充需求和 LFS 内容，再整合测试/Clippy/fmt。该回归在注入缺陷时确实失败，随后提升至主仓库；主仓库 eui_project 3 项通过。
- 原生窗口被锁屏环境阻塞：Metal Occluded，独立 SDF 对照也空白，系统锁屏标志 true；诊断代码已移除。
  Windows 本机不可执行。上述项目明确保留为平台门禁，不以编译、离屏 GPU 或代理自评替代。

## I7 Mac 续验

- `85dd4cb`：共享显式只读启动入口，原生双实例浏览/禁写及第二写者拒绝通过。
- `747f4ce`：修复三个 Arena Undo/Redo 摘要与绑定，并读取 saved-only 正文；回归先失败后通过。
- `f8dbc55`：Dirty 窗口恢复补一帧；真实隐藏/恢复日志证实解除遮挡后提交成功。
- 正式编辑器资源操作和原生创建/重开对话框、Scene 外改保护、三个领域工具栏历史及保存/重开已实测。
- 本轮全库 1,202 项通过；随后最终绑定和宿主修复分别 13 项回归通过；Chrome 项目会话 6 项通过。
  时间顺序、源码/构建、截图与限制见 [Mac 系统验收](mac-system-acceptance.md)，不将历史全量测试冒称最后源码全量。
