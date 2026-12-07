# 蓝图函数库实施里程碑

> 2026-10-15 历史快照：M0–M5 已完成实现与分阶段验收；用户已批准继续 M6 五类全部能力及[实施方案](blueprint-function-library-m6-plan.md)，当时 M6A 实施中。当前逐版结果见[阶段进展](blueprint-function-library-progress.md)，历史待办不表示当前功能缺失。
> 2026-10-18 当前：M6五类批准的受限方案实现与验证已完成；E5a作用域修补/双端实际已提交`5693864b`，E5b新Native/Chrome同包App成本与回退决定本次独立交付，见[范围矩阵](blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵)。Fresh保持默认，五样本不称Release或稳定全产品收益，原失败与未测范围保留。
> 基线：`5730aef29c9054435b6ccadc5e83f4f9f35aa2e6`。
> 唯一设计入口：[蓝图函数库统一设计](../architecture/blueprint-function-library-design.md)。

目标是让内置 Rust 函数与项目导入的 WASM 函数通过相同契约出现在蓝图中，完成创作、执行、
保存重开和分发。每一阶段形成独立可回退的边界，源码、文档、测试、实际运行分别留证。
阶段交付使用中文提交说明，不顺带升级工具链和依赖。用户在全部完成后统一检查，
阶段门禁通过后继续实施，不为例行推进反复等待确认。

## 1 阶段与交付物

| 阶段 | 依赖 | 可 review 的交付物 | 通过条件 |
| --- | --- | --- | --- |
| M0 契约冻结 | 设计评审 | SDK 语法、CallableSpec/引用 Schema、类型映射、源码接入清单、格式影响、依赖图、平台探针配置 | 正反例无歧义；Function/Task 与效果正交；每个新增类型明确归属 |
| M1 内置标量机制 | M0 | 宏/SDK、显式库注册、统一目录、编译运行协议、受控错误、内置示例 | Rust 和 ProgramInvocation/Runtime 调用同一函数；Pure、Query、Impure Function 与多输出行为正确 |
| M1A 内置作者闭环 | M1 | 正式 Command、Palette/Inspector、格式版本、片段/复制/Undo/重开 | Native/Web 内置标量实际 GUI 与无窗口路径通过；参数与 pin 身份重开一致 |
| M2 外部标量探针 | M0，可与 M1 独立实现 | 同一 guest WASM、Native/Web 最小宿主、静态打包器、profile 校验、故障向量 | 同 digest 的真实算法两端执行；越界、死循环、取消和错误受控 |
| M2A 外部项目闭环 | M1A + M2 | 库 Adapter、sealed import、冻结依赖、Task bridge、授权、缺失占位 | 新包无需改 Cell 业务代码；导入到 Task 运行、停止、保存冷重开通过 |
| M3 Bytes 和批量算法 | M2A | Bytes 正式值与 store、预算、staging 接纳、窄整数/f32、gzip/gunzip | 数据跨节点传递、解压上限、取消回收和峰值预算双端通过 |
| M4 复合类型扩展 | M3 | LibraryType 来源、derive/声明、Record/List/tag Enum、复合值校验 | 类型身份不伪造；同形不同来源拒绝；大小深度与复制一致 |
| M5 发布与产品验收 | M2A；交付范围含 Bytes/复合类型时再依赖 M3/M4 | 精确闭包发布、离线发行、故障恢复、性能与 UI 报告 | 干净 Native/Web 环境、无全局缓存、缺包/升级/回退验收 |
| M6 后续能力 | 用户已确认五类全做；方案已批准并逐版实施 | 同步 WASM Function、可捕获错误、额外 Host、进程隔离、实例优化 | 批准受限范围实现与逐版验证已完成；E5a已独立提交，E5b同包App成本/回退判定本次交付，准确证据与未测限制见[收口矩阵](blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵) |

最早可交付的产品范围为 M1A + M2A + 对应 M5：标量函数库，内置 Function 与外部 Task。
带真实字节压缩的版本再完成 M3 与相应 M5；M4 不作为首个标量版本的强制前置。
首版的“完整”以批准的类型范围为准，不能把未实现的类型列在可用菜单里。

M3 按可回退边界细分：M3A 窄整数/f32；M3B Runtime Bytes 所有权、预算与原子接纳；
M3C 双端 buffer Host 与真实 gzip/gunzip；M3D 作者流程与实际双端保存重开。
M3A 的[数值验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3a-2026-10-14/README.md)已经通过，
不代表 Bytes 或整个 M3 已完成；后续各子阶段仍遵循测试、实际运行、文档与提交门禁。

M3B 的[Runtime Bytes 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3b-2026-10-14/README.md)
完成不透明值、RunSession 唯一 store、分账和原子完成；真实 Chrome 执行相同生产 API 回归。
SDK buffer/WASM 算法及 Bytes 作者窗口/视觉闭环继续在 M3C/M3D，不能由 Runtime 回归替代。

M3C 的[scoped buffer/真实算法验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3c-2026-10-14/README.md)
完成独立 profile、有限 Context、真实 gzip/gunzip/UTF-8 五函数同模块 Native/Web 25 个向量。
Web 总 transport 与容量伪装审查问题已有正式修复和真实 Chrome 回归，App/作者闭环继续 M3D。

M3D 的[App 与作者验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3d-2026-10-14/README.md)
完成原安全点 buffer Task bridge、正式包导入、真实双端六节点九连线的压缩解压与保存重开。
Native 正常退出后新进程的完整作者查询相等；Web 为旧标签明确关闭后的新页面重开及复跑，
未将其写成浏览器进程重启或完整 Web JSON 比对。后续进入 M4 与 M5。

## 2 M0 必须固定的设计材料

1. 标签解析与 compile-fail 案例：遗漏 purity/call、重复端口 ID、错误 Context、未支持类型和不合法默认值；类型别名、SDK 重命名和 cfg 变化后的真实静态 section 一致性。
2. 库、函数、契约、实现、端口和作者 PinId 的身份映射；内置发布与外部 digest 精确锁规则。
3. CallableCatalog 与 LibraryCall 的唯一签名/效果解析入口，替换依赖固定模板判断的使用方清单。
4. Value/TypeTable 和作者覆盖值的映射；标量范围、字节序、浮点/JSON 规范向量。
5. LibraryFunction/LibraryTask、Host 窄入口、ticket bridge、CallError 与源定位方案。
6. Program/Library/UI/Scene/Prefab/fragment/恢复投影的版本映射和旧版本拒绝范围。
7. Native 引擎候选锁定、实际 Cargo feature 与目标平台；Web 浏览器/CSP/Worker 分发形态。
8. profile 指令允许集、内存/表/导入导出和禁用 start 的验证规则。
9. 客体、编译、Host、队列和 staging 的测试额度与观测方式；产品配额在 M5 冻结。
10. 新增 crate/模块依赖图及政策变更理由，区分客体 SDK、描述 DTO 与主机执行器。

M0 不要求先实现整个插件系统；编译/运行实验也使用隔离探针，不能为探针绕过正式生产边界。

## 3 文件所有权与可并行工作

| 工作包 | 主要归属 | 协作边界 |
| --- | --- | --- |
| 纯契约与类型 | blueprint_definition、blueprint 的协议/值 | 先冻结字段，统一维护；避免多 Agent 同改枚举 |
| SDK/宏/打包 | 拟议 SDK、宏与工具模块 | 消费冻结契约；不自行定义另一套签名或状态语义 |
| Native/Web 后端 | 平台执行适配 | 同一 fixture 和 profile；后端不改调度器 |
| 编译与 Runtime | editor/blueprint 编译、blueprint VM、runtime | 配对核对 ticket、错误和 Bytes 接纳，避免只改一端 |
| 作者与项目 | editor/blueprint reducer/Adapter、相关 UI/Scene Adapter | 所有内嵌信封和复制链一起验收；Project 保持领域无关 |
| GUI 与应用 | frontend/blueprint、app/cell_editor | 消费正式目录/Command；不建立业务写旁路 |
| 验证 | 各包测试与专用 QA 项目 | 主代理核对基线、证据与未验证部分 |

协议冻结后 SDK、Native、Web 探针可并行。M1 和 M2 可共享契约独立推进；不得同时各自修改
CallableSpec 字段。生产集成由主代理统一核对，子任务必须返回路径、基线、结果和未验证内容。

## 4 有意义的回归与验收矩阵

| ID | 场景 | 必须证明 | 阶段 |
| --- | --- | --- | --- |
| F01 | 宏与显式库列表 | 原函数可直接测试；描述和 wrapper 同源；重名 ID 编译拒绝 | M1 |
| F02 | 纯计算与 Query | compute Function 未声明 deterministic 则拒绝；Query 缺完整 epoch 则拒绝；Query 被 Pure Function 包装或跨 CPU Yield 时不复用旧状态 | M1 |
| F03 | 多输出与副作用 | 一个 flow visit 执行一次，第二输出不重放；循环下一次正常执行 | M1 |
| F04 | Function/Task | Pure 图拒绝写效果；任何 Function 拒绝等待 Task；CPU Yield 不误判为异步 | M1/M2A |
| F05 | 默认值与属性 | 连线优先、覆盖保留、错误不回退默认值、范围校验来自同一描述 | M1A |
| F06 | 双端 guest | 同一 digest，无代理算法 Host；边界整数/中文/空值/浮点一致；与内置适配器对照负零、有限数边界和整数精度 | M2 |
| F07 | 异常模块 | 越界/重叠/错误 UTF-8/内存增长/未知 imports/start/无限循环受控失败 | M2 |
| F08 | 业务错误 | 保留 code/字段/节点来源，终止本 invocation，无默认成功输出或伪造失败 Pin | M1/M2A |
| F09 | 取消竞争 | 排队/运行/staged 竞争只接纳一次；队列满后交付不重跑；重复/迟到 ticket 被拒且资源释放 | M2A |
| F10 | Owner/Run 退休 | 关场景/换项目/停止后不恢复旧图、不写新项目 | M2A |
| F11 | GUI 与无窗口 | 同基线同请求语义结果/Diff/权限/Undo 等价，身份按映射比较 | M1A/M2A |
| F12 | Draft | 多次更新不改正文/dirty/history；确认一次；取消和无变化为零 | M1A |
| F13 | 导入与升级原子性 | 坏包/锁冲突/失败导入零部分发布；升级连线变化显式，Undo 完整恢复 | M2A |
| F14 | 冷重开 | 新进程、无全局缓存，端口身份、默认值、锁和执行实现一致 | M1A/M2A |
| F15 | 缺库 | 节点/参数/PinId/连线/布局无损；不可执行；补回正确 digest 可恢复 | M2A |
| F16 | Bytes 生命周期 | 生产任务结束后可消费；拒绝跨 Owner/token 伪造；取消后 guest 未退出时输入不悬空，确认退出后释放额度 | M3 |
| F17 | Bytes 预算 | staging/复制/并发均计费；gzip/gunzip 真实执行；解压炸弹受限 | M3 |
| F18 | 复合类型 | 不同来源同形拒绝；库来源不冒充 Definition；深度/字段/元素预算正确 | M4 |
| F19 | 冻结与应用 | 运行期间更新包不换代码；计算旧快照合法；陈旧应用被明确拒绝 | M2A/M3 |
| F20 | 发布 | 完整闭包/许可；无授权/秘密/缓存；干净 Native 与明确形态 Web 离线 | M5 |
| F21 | 调试 | 调用前/后定位真实节点；暂停完成仅 staging，可取消；不暂停已启动 guest 截止；恢复不重复接纳 | M2A |
| F22 | 高频调用与大任务 | 分解冷/热、实例化、JSON、复制、算法成本；记录内存，不仅测相加 | M5 |

各项分别列 Native、Web、无窗口与 GUI 状态；某平台未测必须标未测。
测试真实生产入口，不能用 mock 成功回执代替 Task 恢复或用生成文件代替编辑器保存重开。

## 5 验证命令与证据

从仓库根目录运行，遵守锁定工具链。具体包名新增后以 Cargo manifest 为准。
EUI 构建/启动前运行环境检查，确认字体等 LFS 资源实体化。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/check_format_baseline.py --check
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p blueprint_definition -p blueprint -p blueprint_editor -p cell_runtime
cargo check --locked --target wasm32-unknown-unknown -p blueprint_definition -p blueprint -p blueprint_editor -p cell_runtime
git diff --check
```

SDK 新增包运行自身正/负编译与互操作测试；frontend/app 与内嵌 Adapter 的调用方测试按阶段追加。
跨 crate 发布阶段按风险执行 workspace/all-targets 门禁；检查通过后不无故重复扩大。
实际 GUI、浏览器 Worker、离线发行和崩溃/取消验收单独执行，cargo check 不代替它们。

本机日志、截图、WASM 探针、QA 项目、验收应用、下载物和专用构建缓存统一放在
`/Volumes/App/codex/cell/blueprint-function-library/` 的阶段子目录。
需要版本控制的精选证据放仓库约定路径，并标明源 HEAD、工具链、实际依赖锁、平台、
WASM digest、配置、命令、结果与未解决问题。本文不预建未执行的证据文件。

## 6 风险与回退

- 外部同步 Function：首版拒绝；Worker 等待不能偷偷突破现有 Function 合同。
- Web 内置 Task：没有 guest/Worker 产物就不宣称支持；不在 UI 线程同步执行长算法。
- TypeRef 膨胀：先固定标量，后做 Bytes/名义类型；不临时塞进 Any 或 JSON。
- 格式变化：实施前确认受影响信封和重建范围；失败保留原文件，不补平行 decoder。
- 后端体积/编译成本：保留同一协议探针评估替代后端；不改项目为主机专用机器码。
- 库升级：活动运行继续精确旧绑定；新作品依赖变更可 Undo，不做运行时热替换。
- 引擎或 Host 隔离不足：限制产品开放范围；需要强保障时先完成独立进程里程碑。
- 性能优化：模块缓存可先做；实例复用须证明所有可变状态重置，失败可退回每调用新实例。

## 7 当前交付状态

实施记录见[阶段进展](blueprint-function-library-progress.md)。本页的验证矩阵描述验收要求，
实际通过状态以记录中的命令与证据为准。每版完成实现、相关测试、真实运行检查与文档同步，
再提交可解释的边界。用户已在 M0–M5 验收后明确将 M6 五类全部纳入继续工作范围；
其[分阶段方案](blueprint-function-library-m6-plan.md)单列，M6 未完成前不关闭整份路线图。

| 范围 | 当前结果与证据 |
| --- | --- |
| M0–M3 | 契约、内置/外部标量、Bytes 所有权与真实压缩算法、双端作者运行及保存重开均完成各阶段门，详见进展中的原始阶段记录。 |
| M4 | 复合类型、来源与 SDK/guest、参数编译及正式作者 Command 已完成；[D4D](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4d-gui-2026-10-15/README.md) 证明 Native/Web 函数 GUI 链，[D4E](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4e-constructor-query-2026-10-15/README.md) 证明共享构造合同 Native/Chrome 回归，[D4F](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4f-constructor-gui-2026-10-15/README.md) 证明 Native UI 构造表单、历史与完整保存冷重开。 |
| M5 发布 | [M5B](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5b-2026-10-15/README.md) publisher 7/7、Controller 3/3，实际精确保存闭包及许可核验；[M5C](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5c-gui-release-2026-10-15/README.md) 证明实际双目标导出、Native 导入/隔离冷缓存新进程复跑、Web 导入编辑/重载/下载及完整本地静态分发。 |
| M5 恢复与回退 | [M5D](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5d-recovery-2026-10-15/README.md) 证明兼容发行重绑定及 Undo/Redo、缺来源实际拒绝与新进程完整作者比较、GUI exact restore、未授权拒绝及批准后的真实运行。许可修订保持同模块与合同，不称算法升级。 |
| M5 性能 | [F22](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5-f22-2026-10-15/README.md) 记录真实 release SDK 分解与 Native/Chrome buffer 任务阶梯/热调用/预算边界；不推称 App/VM 高频吞吐。 |
| M0–M5 最终构建与测试 | 完整 App 1159 passed / 0 failed / 50 ignored，367.14s、exit0；其后 wasm all-targets exit0、12.73s。历史失败、仅测试准备修正和警告保留；50 ignored 不计为执行通过。 |
| M6A 显式业务错误捕获 | [M6A](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m6a-2026-10-15/README.md) 记录正式模式 Command、稳定错误端口、分支检查、同模式零效果、Native/Web 真实 guest、GUI 与保存冷重开。最终 App 1172/0/52、Host 50/0/5，wasm 全目标与双端产品构建通过；忽略项不计执行通过。 |

当前覆盖限制：Web UI constructor 全套产品表单未做窗口复跑，已有共享 Chrome 回归；
Web 保存重开没有完整作者 JSON 比较，Native 则有完整查询及保存字节比较。运行公开属性
脱敏，不宣称构造值的逐值 runtime readback。发行是 `.cellpack` 配合现有 Native 应用，
以及 Web 完整同源 HTTP 静态目录；不包含独立安装器、PWA、`file://` 或禁用 loopback 后重载。
Native 冷缓存不等于 OS 断网。最新静态库存为 11 文件、65 项检查和 11 文件 HTTP 重放通过，
旧库存与全面 offline 阻断 Worker 的失败原件保留。
