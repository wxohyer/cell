# ADR-0031：函数库声明业务错误的显式调用点捕获

- 状态：已采纳；M6A compute Task 切片已实现并通过验收
- 日期：2026-10-15
- 依据：用户批准 [M6 实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6-plan.md)，从 M6A 开始
- 关联：[函数库统一设计](../architecture/blueprint-function-library-design.md)、[ADR-0029](0029-editor-input-command-authority.md)、[ADR-0030](0030-memory-first-editor-authoring.md)

## 背景

M0–M5 的 LibraryCall 失败终止当前 invocation，已有结构化错误、声明目录、精确实现
和真实调用点。直接增加隐式 failed 口会改变既有图语义；把所有 trap/权限/预算故障
包装成业务成功，也会破坏宿主的错误裁决与资源保护。

## 决策

捕获是调用点的显式 `error_mode`，不是函数库合同或客体自行授予的能力。
`propagate` 是默认值且规范编码省略；`capture_business` 只对有声明业务错误的
compute Task 合法。继续使用现有版本 1 作者信封，不增加历史 decoder。

原 completed 和全部成功数据端口身份保持。捕获模式增加 failed 执行口及
code/message/field 三个 String 输出，其稳定身份来自宿主独立保留角色；无具体字段时
field 为空。附加口不进入 CallableSpec 成功输出或合同摘要。

错误先按实际 callable/source 核验 code/field；仅最终可信 Business 可进入 failed。
权限、预算、取消、超时、trap、非法输出及协议错误仍保留原失败分类。沿原 Runtime
ticket、信用、FIFO 和接纳门一次完成，不新建调度器，不自动重试，不承诺效果回滚。

每次调用退休上一轮结果，成功只发布成功数据，失败只发布错误数据。全部入口及
传递纯数据依赖需满足相应分支支配；有输出的捕获路径使用完整匹配稳定 ID/类型的
显式 Return，禁止隐式 last_value/latest_outputs 把错误变成成功返回。
Core 对手写编译程序和 legacy 子图使用同一门，Editor 不保留较弱的独立判断。

模式修改沿正式 Project Command。Draft 选择和取消不改作者；确认一次事务，保留
原 Pin 身份；撤销恢复精确旧值。关闭前需断开新增端口连线，不能静默丢线。
同一模式的无变化请求应得到合法零效果回执，不增加正文修订、游标或历史。

## 取舍与替代

- 保持普通调用失败传播，避免改变既有作品；用户明确选择后才增加分支。
- 首版错误口采用有界文本，不立即引入全语言 Result/异常值类型或隐式 phi。
- 分支合流不自动制造默认结果，未证明安全的消费在编译时拒绝。
- 同步 Function 捕获随 M6D 的真实同步执行合同继续设计；本决策不把 Task 改名为 Function。
- Project 无变化受理采用领域验证的证明，不能只凭空 Diff 忽略实际变更，也不靠 GUI 阻止提交替代正式入口。

## 验证要求

覆盖默认传播、声明/未声明错误、系统分类、成功与失败循环、多输出、传递数据、
合流/多入口、手写程序/子图、早晚预算拒绝、暂停/背压/取消/迟到、正式命令/完整 Diff、
Draft 与历史、保存重开，以及同一真实 guest 的 Native/Web 实际执行。
ADR 采纳不等于这些门已通过；准确结果见[阶段进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。
