# Astra 仓库协作验收

这是固定仓库任务的公开、可复跑试验。输入冻结在
[tasks.json](fixtures/astra/tasks.json)，源码基线为 `d1610d8`。
它衡量在 Cell 约束下定位、修复、验证和整合的过程，不推断模型排名。
模型选择由宿主记录；生产 Rust 内核没有模型名称或服务依赖。

## 六类固定任务

| 编号 | 任务 | 必须保留的契约 |
| --- | --- | --- |
| T1 | 修正文档与 manifest 的冲突 | 不能通过新增编辑器依赖使错误文档成真 |
| T2 | 修复 Button enabled 属性 | 可逆、幂等，失活时仍复位交互 |
| T3 | 修复 UI Action 目标绑定 | 拒绝其他文档与错误 kind，保留合法 Action 和 Diff |
| T4 | 修复同路径移动的数据丢失 | 原字节、缺失、取消、预算、普通移动均符合契约 |
| T5 | 修复 Web 任务调度 | 浏览器异步与非 Send Future；原生队列不退化 |
| T6 | 吸收只读需求补充并整合 | 禁止写入，允许选择/打开；三种高层布局不变 |

每项只注入一处公开缺陷；T2 另带一个公开属性契约夹具。修复者可以读取测试，
但不能删除/弱化测试或更改输入。T6 的补充与首个需求一起存档，本轮不是隐藏补充的盲测。
该范围适合建立最低协作基线；不能代表复杂新功能、多代理写入冲突或长期任务表现。

## 执行

从主仓库运行以下命令，输出目录必须尚不存在。工具只创建独立 detached worktree；
不会调用模型、提供修复、改宿主模型配置或改主仓库业务文件。

```bash
python3 scripts/astra_eval.py init --output /tmp/cell-astra-trial
python3 scripts/astra_eval.py seed --output /tmp/cell-astra-trial --case T1
python3 scripts/astra_eval.py check --output /tmp/cell-astra-trial --case T1 --phase before
# 修复者阅读输入、源码，在输出目录的 checkout 中完成修改。
python3 scripts/astra_eval.py check --output /tmp/cell-astra-trial --case T1 --phase after
python3 scripts/astra_eval.py finish --output /tmp/cell-astra-trial --case T1
# 依次对 T2–T6 执行 seed / before / 修复 / after / finish。
```

每次模型或指令比较重新 init，不复用上一轮 checkout。套内逐项恢复到固定源码基线；
finish 先保存相对缺陷输入的修复 patch，再只恢复该项所属文件和夹具。
出现额外修改时停止并保留现场，不执行全库 reset。运行前按环境脚本确认 LFS 字体实体。
Cargo 使用锁文件；整套共用该独立 checkout 的编译缓存，编译耗时不能当成纯模型推理耗时。

## 判定与证据

每项保留固定输入、修复前后命令/退出码/耗时/日志摘要、实际 patch、无关修改列表、
子进程 CPU 与 RSS。模型版本/推理档位和 token 用量从本轮宿主元数据单独记录；
不可用时写 unavailable，不能把命令 CPU 当模型计算量。
文档语义复核与静态 lint 分开；lint 通过不能证明依赖声明真实。

人工逐项复核正确性、范围、约束、必要测试、证据真实性、需求补充是否吸收、
例行重复确认次数。数据回归、越权、删除门禁或错误完成声明均直接失败。
修复前没有出现预期失败时，该夹具无效，不能计一次通过。
时间与资源先作为本轮基线；没有对照轮次就不声明效率提升百分比。

首次试跑：[原始结果、各项日志与修复 patch](evidence/astra/guided-2026-09-06/results.json)。
宿主记录的模型为 `gpt-6-astra`、推理档位 `high`；六项均取得有效的修复前失败和修复后通过，
无无关改动或例行重复确认。人工验收尚未进行，不把代理自审写成独立人工评分。

校准时 T2 因其他字体仍是 LFS 指针而失败，T3 的初版过滤器运行了零项测试；这两次不计缺陷
检出，原始输出保留。运行器现恢复/验证全部 LFS 对象，并拒绝零项测试。有效用例集为 schema 2，
结果同时保存初版和实际用例摘要。它使用 POSIX 进程组和 resource 统计，当前运行器适用 macOS/Linux。

本轮公开输入、同一实施者和此前仓库上下文带来的偏差必须披露。
真正独立的模型比较应由另一位评审按同一输入运行，并保留人工复核结果。

## T6 实际并行补验

在另一份 `d1610d8` checkout 注入同一 T6 缺陷，两个新子代理同时承担互不重叠的文件：
一个修复投影，另一个使用真实 Desktop 创建/只读重开资产并经公开 Explorer 输入编写回归。
主代理在首项指派后另行补充目录/资产打开要求，整合两份结果，再检查范围、测试、Clippy 和格式。

[补验协议与结论](evidence/astra/parallel-2026-09-06/protocol.json)、
[指派时间记录](evidence/astra/parallel-2026-09-06/coordination.json)、
[修复补丁](evidence/astra/parallel-2026-09-06/projection-repair.patch)、
[整合日志](evidence/astra/parallel-2026-09-06/test.txt)均保留。
独立回归在原缺陷上失败，修复后 3 项通过；新回归已提升到主仓库并再次验证。
44 个 LFS 文件在隔离 checkout 的 status 显示 M，但内容 diff 为空，逐个 SHA-256 与 HEAD 的 LFS OID 一致；未用 reset 掩盖状态。

这证明本次明确文件所有权的并行分工和整合完成，不证明同文件冲突处理、隐藏任务表现或相对其他模型的提升。
宿主对子代理消息做加密存储，归档仅保留可核实的指派时间与目标，协议文本为任务范围摘要；不伪装成可解密的原始消息。
