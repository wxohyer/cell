# Cell 工作约定

## 开始任务
- 确认当前目录、分支/提交和 git status，保留用户已有修改与未跟踪文件。
- 阅读根 README，再读目标模块 README 和它引用的当前设计；无需每次读取全库文档。
- Cargo manifest、源码和本次验证是当前事实；架构文档给出边界和决策理由。
- 遇到文档与代码冲突，记录具体位置与影响；不要按旧 API 新建一套平行实现。
- 历史计划只用于追溯，除非本次任务明确要求继续该计划。
- 涉及 Editor 输入、作品编辑或项目接入时，必须阅读并遵守[输入、命令与作品权威契约](docs/architecture/editor-interaction-command-contract.md)。
- 涉及任何存储、增量、预算、历史、保存恢复、缓存索引或回收工作时，必须阅读并遵守[存储与具体类型解耦契约](docs/architecture/storage-type-independence-contract.md)；不得为具体节点或函数库写存储特判，新增符合既有协议的扩展节点不得要求修改这些机制。
- 涉及作者状态、回显、持久队列、保存、关闭或恢复时，必须阅读并遵守[项目内存权威、异步持久化与可靠恢复契约](docs/architecture/project-memory-persistence-contract.md)；区分 Draft/Accepted/RecoverySynced/Saved，界面使用内存作者状态，正常写入不默认完整回读，失败不得隐式回滚已接受作品。

## 推进与范围
- 按用户已授权范围完成工作；常规可逆步骤自主推进，不为例行操作反复确认。
- 重大架构或数据格式迁移先提供范围、迁移映射、阶段与风险；已批准后按阶段执行。
- 修改前确认所有权和正式入口，先搜索已有能力及其使用方。
- 可独立的审计/验证交给子代理，写任务明确文件所有权；避免并行修改同一文件。
- 主代理负责整合和证据复核；子代理必须返回路径、基线、结论与未验证部分。
- 用户中途的补充通常是当前目标的修正；回答状态后继续未完成工作。

## 课件制作的强制契约

**硬性规定：课件用到的逻辑必须全部通过蓝图完成，禁止硬编码。** 包括事件触发、时序、条件、参数变化、交互、提示消息、音画联动与流程控制。禁止将这些逻辑藏在引擎、编辑器、播放器、资源私有字段、脚本或自动化工具中。静态资源和初始属性可以由资源编辑器配置，运行行为必须能在蓝图中定位、修改和验证。

- 严禁为某个课件修改引擎。课件必须通过正式编辑器、蓝图及其等价 Project Command 制作，遵守[课件与引擎边界](docs/architecture/editor-interaction-command-contract.md#课件与引擎边界)。
- 课件的时序、事件、插值、参数与资源绑定归作品所有。禁止专属运行逻辑、隐藏配置、旁路求值或仅能由脚本维护的数据。写入资源文件不能替代可视化编辑。
- 缺少能力时，单独评估通用能力，独立实现、验证和交付。不能把课件制作授权视为修改引擎的授权。验收必须证明作者能在编辑器中查看、修改、保存、重开和运行。

## 不可破坏的边界
- cell_id 不依赖其他 Cell crate；cell_permission/cell_semantics 只允许依赖 cell_id。
- cell_core 只依赖 ID/权限基础；math/core 不依赖 UI、渲染或应用。
- cell_storage 只负责虚拟路径与字节存储，不引入资源、权限或领域格式。
- cell_project 通过领域 Adapter 编排项目，不依赖具体编辑器、UI、渲染或应用。
- blueprint 拥有运行语义，editor 拥有可视图与编译；运行时不读取 Widget 状态。
- eui 提供基础 Widget；eui_components 提供应用组合控件和展示模型。
- app 是业务与平台组合根；正式模块不得依赖 app/arena/examples。
- Blueprint/UI/Scene 高层布局独立，复用低层文档、资源、会话、事务与历史能力。
- 平台差异留在窄 Adapter/Host 内；共享代码保留 Desktop 与 wasm32 兼容。
- 具体依赖政策由架构文档及可执行检查器共同维护，不为形式统一增加依赖。

## 状态与输入契约
- 所有人机输入经过统一 Input 逻辑边界；Editor 用例只接受设备无关意图，不读取平台事件、键鼠状态或以归一化事件冒充语义。
- 所有作品修改（包括已确认但未保存的修改）统一通过 Project Command；GUI、Agent、CLI 共享能力与执行路径，不设 GUI 独占写入。
- 连续交互只更新临时 Draft，确认后一次 Command / Transaction；取消不改作品历史，不用每帧提交再 merge_key 合并代替 Draft。
- Project/Document 是唯一作品事实来源；Editor 不另建作品正文、持久化、Undo/Redo 或 Revision。视图 generation、偏好与缓存不得变成作者权威。
- Domain Adapter 接入统一 Project Core；Editor 经 ProjectStoreProvider / ProjectSessionPort，底层经 Storage Port 隔离 Native/Web，不按具体存储实现分叉作品规则。
- 持久发布、未保存作者状态、权限、Revision、事务和恢复均由 ProjectSession 统一管理；迟到的 Applied 仍须消费，未知写结果不得盲目重试。
- 提交前与重开时校验相同不变量；失败不能丢失之前已确认成功的修改。
- SemanticRef 校验完整身份；持久 ID 不能被新对象误复用。
- 语义 Diff 应完整描述实际持久修改；查询分页不能截断权威比较。
- 外部文档与模型生成参数先验证；解析、图求值和循环有明确资源预算。
- 排查崩溃先获得日志、堆栈或最小复现，再修改可疑位置。

## 依赖与验证
- 构建前读取 rust-toolchain.toml/Cargo.lock；使用 --locked，勿顺带升级工具链或依赖。
- EUI 构建前运行环境检查确认 LFS 资源实体化；验证命令见 docs/development/build-and-test.md#验证矩阵。
- 共享第三方版本集中在 workspace.dependencies，子包继承并只补必要 feature。
- 按改动风险运行相关测试；新增跨 crate 边同时更新理由和边界检查。
- 文档：check_docs + diff --check；Rust：fmt + 受影响包测试。
- 作品能力需验证 GUI 与无窗口 Command 等价、Draft 更新不改权威、确认一次事务、取消/冲突与保存重开；依赖检查通过不等于输入或写入边界已合规。
- 跨 crate：测试受影响调用方，按风险运行 workspace/all-targets 门禁。
- 共享/Web 改动增加 wasm 检查；GUI/交互验收运行实际应用，编译不能代替。
- 修复缺陷保留有意义的回归，尤其保存/重开、故障恢复、身份、Diff 和平台一致性。
- 所需验证通过后不无故重复扩大测试；新失败或未解风险才增加检查。
- 测试受环境限制时记录命令和原始错误，完成仍可进行的验证，不伪称通过。

## 文档和交付
- 提交说明默认使用中文。
- README 负责导航；跨 crate 架构在 docs/architecture，模块细节在本地 docs。
- ADR 记录长期决策及替代关系；未完成事项进入 issue/milestone，历史不冒充当前事实。
- 使用相对链接与 kebab-case 文件名；行为/边界/平台变化同步更新相关文档。
- 最终说明结果、理由、验证和限制；分别报告编译、测试、运行、视觉与生成物。
- 不提交无关改动；一个提交对应一个可解释且可回退的边界。
