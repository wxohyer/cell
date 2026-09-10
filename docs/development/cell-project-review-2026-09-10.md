# Cell 架构、安全边界与可靠性审查 — 2026-09-10

> 状态：固定基线审查；问题与建议不等于已修复。本文及同批变更仅更新文档，不修改运行时代码、CI 配置或锁文件。

## 1. 基线、方法与结论

审查仓库为 `wxohyer/cell`，默认分支为 `main`。本次分支查询未发现 `wx`，不把历史分支名称当作当前状态。
代码固定在 [1cceb1697ded9c6017799b1225a211bb0390c376](https://github.com/wxohyer/cell/commit/1cceb1697ded9c6017799b1225a211bb0390c376)，
提交时间为 2026-09-09 14:22:13 UTC。后续修改需要重新核对，本文不滚动宣称 HEAD 已通过验收。

总体判断：**核心分层方向值得保留，近期应从扩展功能转为证明可靠性与打通可交付闭环。**
ProjectSession 的单一持久化入口、领域 Adapter、作者状态与运行时状态分离，以及实际 EUI 几何驱动预览，
已形成有价值的基础。当前主要障碍不是缺少更多框架，而是跨平台验收被阻断、部分公共契约仍靠应用层补丁兜底，
以及外部输入进入系统之前的资源与身份边界尚有缺口。

证据分为四类：

| 标记 | 含义 | 不能替代的证据 |
| --- | --- | --- |
| CI | 已读取固定提交对应的 Actions 状态和指定 job 日志 | 不是本次在审查环境重新执行 |
| SRC | 在固定提交源码中核对了路径、函数及条件 | 不自动等于已构造端到端利用 |
| PROBE | 本次执行的离线 Node WHATWG URL 小实验 | 不是 Rust、Cell 或浏览器回归测试 |
| PLAN | 建议的边界、整改或验收条件 | 不是已有实现或已通过的测试 |

本次覆盖仓库结构、跨模块职责、项目打开/发布/授权入口、HTTP 客户端、蓝图执行、统一编辑器运行宿主、
UI schema 3 与保留式预览、文档与 CI 一致性。重点源码包括
[工程容器](../../db/src/project_layout.rs)、[Desktop 会话](../../project/src/open.rs)、
[HTTP 客户端](../../project/src/remote_http.rs)、[共享执行器](../../blueprint/src/execution.rs)、
[正式蓝图宿主](../../app/cell_editor/src/blueprint_runtime.rs)和[真实 UI 预览](../../app/cell_editor/src/ui_author_preview.rs)。
这是跨模块、风险导向的深读，不是全库逐行覆盖或完整渗透测试；3D 来源解码器、GPU 驱动行为、移动端与生产 Gateway 服务端未完成专项验证。

审查环境没有 Cargo/rustc，也没有完整源码 checkout。本次未运行 Rust 编译、全工作区测试、
`check_docs.py`、GUI、真实浏览器或 GPU 测试。文档局部 Git 校验与 URL 小实验单独记录，不能冒充上述验证。

## 2. 当前架构中应保留的成果

### 2.1 项目是事务权威，编辑器是调用者

[Project README](../../project/README.md)定义统一 Query/Command/Adapter/External 边界，
包含权限、expected revision、审阅后应用、单写者租约、唯一 Head 发布和失败恢复。
[Desktop 会话源码](../../project/src/open.rs)中作者读取、Blob 读取与领域查询实际传入当前 principal，
并区分 Busy、Unsupported、只读及外改状态。这些不是单纯的概念图。

继续保持一个项目会话、一套全局历史、一条发布路径。不要给 UI、Blueprint、Scene 或 Agent 各建一套保存和 Undo。
同样，不应把受信任宿主使用的 Catalog/Explorer 快照接口直接解释为外部 Agent 已授权的数据接口；
两种读者的信任边界在[架构概览](../architecture/overview.md)已有区分。

### 2.2 UI 布局不再需要重做一套几何系统

[UI 作者模型](../../ui_editor/README.md)已提供 schema 3：父子边的 `StoredSlot` 是布局参数的持久权威，
包含 Anchor、Overlay、Linear、Grid、Dock、Wrap 等；schema 2→3 是显式迁移，普通保存不暗中升级。

[LayoutPreview](../../app/cell_editor/src/ui_author_preview.rs)实际从作者 IR 构建 EUI，
把 NodeId 映射到运行时 WidgetId，保留实际 bounds、祖先 clip、可见性和父内容矩形。
几何租约包含跨宿主 epoch 与 sequence；失败 rebuild 保留旧预览，批量瞬时 Slot 更新有回滚路径。
因此，后续要补的是同一路径的回归证据，不是另建“编辑器布局引擎”或持久化第二份矩形。

### 2.3 统一应用已经吸收了一部分旧风险

[Cell Editor](../../app/cell_editor/README.md)已经是正式组合根，三个 Arena Workbench 是专项试炼入口。
项目 Future 通过 ProjectTaskHost 调度，Native 不应仅因 HTTP 实现同步就被直接判定为必然阻塞 UI。

[正式蓝图宿主](../../app/cell_editor/src/blueprint_runtime.rs)绑定项目、资产、项目 revision 与文档 revision，
目标失效取消运行；编译前限制节点和连线数量；等待 Delay 时在宿主中计时，避免每帧进入共享执行器。
源码还包含 `delay_waits_without_consuming_execution_steps_each_frame` 测试。
这些缓解已经存在，但本次未执行该测试，且公共执行器契约仍有 F06 所述分歧。

## 3. 固定提交的真实验收状态

[Actions run 34363553566](https://github.com/wxohyer/cell/actions/runs/34363553566)于
2026-09-09 运行，整体结论为 failure。不能把“有测试代码”或“配置了 job”当作当前提交已通过。

| 项目 | 已读取的证据 | 判断 |
| --- | --- | --- |
| Ubuntu Native，job 102506387418 | 环境、文档、依赖边界检查通过；`cargo-fmt` 未安装；之后工作区测试与 wasm check 跳过 | 环境门禁故障；运行时验证缺失 |
| macOS Native，job 102506387380 | job/step 元数据表明格式/Clippy 步骤失败，之后测试跳过 | 尚不能宣称通过；本次未单独读取其完整日志定位根因 |
| Windows Project，job 102506387422 | `cell_project` 单元测试 89 passed、15 failed、1 ignored；统一编辑器测试步骤被跳过 | 多个失败聚集于创建 fixture；见 F02 |
| Browser，job 102506387314 | 安装 driver/Chromium 155，但实际启动 `/opt/google/chrome/chrome` 152.0.7977.64；会话创建失败 | 浏览器断言未执行，不是已证明 Web 存储损坏 |
| Dependency security，job 102506387763 | job 通过 | 仅代表该次依赖审计门禁，不证明业务逻辑安全 |

Windows 日志中的 `native_transport_bounds_body_size_and_body_read_deadline` 本次通过。
这与 2026-09-07 旧审查所述失败不同；不能继续把旧失败当作当前确定失败，也不能用一次通过证明所有时序问题已消失。
Windows 日志还显示多个发布故障注入、版本一致性与授权相关用例通过；因此不能概括为“事务系统整体不可用”。

CI 原始定位入口：
[Ubuntu](https://github.com/wxohyer/cell/actions/runs/34363553566/job/102506387418)、
[Windows](https://github.com/wxohyer/cell/actions/runs/34363553566/job/102506387422)、
[Browser](https://github.com/wxohyer/cell/actions/runs/34363553566/job/102506387314)。

## 4. 可执行的问题清单

严重度是本次整改优先级，不是 CVSS 评分。P1 表示阻碍可靠交付；P2 表示应在扩大外部输入或宿主范围前修复；
P3 表示局部兼容性问题。未发现足以确认远程代码执行、真实凭据已经泄漏或服务端越权的证据；这不构成安全认证。

### F01 — P1：CI 配置与文档要求脱节，关键测试被前置步骤遮蔽

**证据：CI + SRC。** [rust-toolchain.toml](../../rust-toolchain.toml)使用 minimal profile，
components 只有 rust-analyzer；[Rust workflow](../../.github/workflows/rust.yml)调用 fmt/Clippy，
但没有补装当前锁定工具链的对应组件。Ubuntu 日志明确报 cargo-fmt 未安装。
浏览器 job 安装了新 Chromium/driver，却没有保证 WebDriver 启动的是该 binary。

**影响：** Linux/macOS 后续测试和实际 Web 断言被阻断，新功能可能不断累积而没有可比较的正确性基线。
[构建与测试文档](build-and-test.md)其实已写对这些要求，问题在落地而不在再补一个提醒。

**建议：** 对锁定工具链显式安装 rustfmt/clippy；记录并绑定 browser/driver 的实际路径和版本；
把环境预检、静态检查、运行时测试区分为可观察的门禁。不得删测试、吞错或用 continue-on-error 伪装修复。

**关闭条件：** 干净 runner 上真正执行 fmt、Clippy、工作区测试、wasm 编译与浏览器断言；
报告逐目标执行数量。仅 workflow 语法正确、job 启动成功或编译完成都不算关闭。

### F02 — P1：Windows 工作区发布使用只读句柄同步清单

**证据：CI + SRC + 平台契约。** [project_layout.rs](../../db/src/project_layout.rs)的
`sync_workspace` 执行：

```rust
fs::File::open(layout.manifest_path())?.sync_all()?;
```

`File::open` 是只读打开，而 Windows 的
[FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)
要求句柄具有 GENERIC_WRITE。创建流程在目录发布之前调用这里。
Windows 多个租约测试在 `lease.rs:872` 的工作区 fixture 创建就以 PermissionDenied/code 5 失败；
另有 Store 测试直接报告 `publish workspace` Access denied。这是高置信度的共同根因判断，仍需修复前后 Windows 回归最终确认。

**影响：** 新项目创建可能失败，导致租约、迁移和后续编辑器测试一起失效；这不是 15 个独立锁算法漏洞。

**建议：** 在写入端保留可写文件句柄完成同步，或在需要的平台上以不截断的可写方式打开。
不要删除 sync_all、忽略错误或要求用户以管理员身份运行来掩盖句柄权限缺陷。

**关闭条件：** 真实 Windows 上新建→发布→重开通过，并覆盖目标已存在、并发创建、发布前失败清理、
发布后打开失败仍保留有效项目。确认公共 fixture 能创建之后，再分别判定残留的租约失败。

### F03 — P2：工程清单在资源预算生效前整文件读入

**证据：SRC。** [ProjectWorkspace::open_versioned](../../db/src/project_layout.rs)先检查拓扑，
然后直接 `fs::read(manifest_path)` 并 `serde_json::from_slice`；该入口没有先行的清单字节上限。
[DesktopProjectSession 打开路径](../../project/src/open.rs)首先调用 `open_for_migration`，
只读打开也不绕过该读取。因此后面的授权/Blob 预算不能补救这次已经发生的分配。

**触发条件：** 用户打开来自外部或被外部修改的 `.cell` 工程，必要目录存在，但 project.json 被放大。
**影响：** 本地进程内存和解析时间消耗；这不是已证明的远程入口或权限提升。未在本次运行内存耗尽实验。

**建议：** 明确 ManifestBudget；先做尺寸快速拒绝，再对同一打开句柄使用实际有界读取，
最多读取 limit+1 字节判定超限，不能仅依赖一次 metadata 检查；再约束 name、entrypoints 数量和字段长度。
配置的默认值应由格式需求决定，不在文档里冒充已有实现。

**关闭条件：** limit−1、limit、limit+1 输入以及超长字段都有稳定错误；只读与迁移探测同样受限；
失败不覆盖原文件、不创建部分工程。异常输入测试放在有限资源的临时目录/子进程中。

### F04 — P2：远程资源 ID 的编码保留点段，可能改变 HTTP 路由

**证据：SRC + PROBE。** [remote_http.rs](../../project/src/remote_http.rs)的 `encode_segment`
将 `.` 留作普通字符；open/delete 将编码结果放入相对路径，再通过 `base_url.join` 解析。
当 remote_id 恰好为 `.` 或 `..` 时，它不是普通的不透明身份，而会参与 URL 路径归一化。

本次离线 Node 22.16.0 WHATWG 验证结果如下，未发起网络请求：

| 输入 | 构造路径 | 以 `https://example.invalid/gateway/` 为基址的解析结果 |
| --- | --- | --- |
| 删除 ID `..` | `v1/projects/..` | `/gateway/v1/` |
| 删除 ID `.` | `v1/projects/.` | `/gateway/v1/projects/` |
| 打开 ID `..` | `v1/projects/../sessions` | `/gateway/v1/sessions` |
| 删除普通 ID | `v1/projects/normal-id` | `/gateway/v1/projects/normal-id` |
| 删除 ID `../admin` | `v1/projects/..%2Fadmin` | `/gateway/v1/projects/..%2Fadmin` |

最后一行是负对照：不能据此夸大为任意含斜线输入都能穿越。
规则依据为 [WHATWG URL Standard](https://url.spec.whatwg.org/#double-dot-url-path-segment)
和 [rust-url 的 join 契约](https://docs.rs/url/2.5.8/url/struct.Url.html#method.join)。
Node 实验仅确认相同标准下的输入变换，不替代针对 Cargo.lock 的 Rust 集成回归。

**影响：** 客户端请求方法可能被发往非预期同源路由。是否产生越权、删除或其它服务端效果取决于服务器，
本次没有验证生产 Gateway，因此不宣称存在可利用的服务端越权。

**建议：** 用经过验证的不透明 RemoteProjectId，拒绝空身份和点段，再编码并检查最终 URL 路由结构。
不能把“将点变成 %2E”当成充分修复，URL 标准也会识别编码点段。
服务器仍必须独立做路由和资源授权，不能信任客户端校验。

**关闭条件：** 非法 ID 在发送前失败；合法 ID 保持预期路径；Native/Web 使用同一契约测试。
复查其它动态路径段时区分身份、业务 key 与完整路径，避免一个通用字符串函数掩盖不同语义。

### F05 — P2：含 Bearer token 的配置自动派生 Debug

**证据：SRC；条件性泄漏风险。** [HttpRemoteProjectConfig](../../project/src/remote_http.rs)
使用 `#[derive(Clone, Debug)]`，其中 `bearer_token: Option<String>` 未脱敏；一旦调用 Debug 格式化配置，
token 会进入输出。配置还接受 URL userinfo，没有在构造时拒绝 URL 内嵌用户名/密码。

**影响：** 调试日志、错误上下文或诊断包可能包含凭据。本次没有发现或宣称真实 token 已进入仓库/日志，
也没有把用户的任何真实密钥作为测试输入。

**建议：** 自定义脱敏 Debug，并单独校验/拒绝 URL userinfo；token 留在专用秘密值中，
不要让“可 Debug 的通用配置”成为其传播载体。不要用禁用所有诊断代替精确脱敏。

**关闭条件：** 用虚构 token 对普通和 pretty Debug 都做断言，输出不含原值；
覆盖 URL 凭据和错误路径。检查调用链时保留安全的 host、超时、预算等诊断信息。

### F06 — P2：共享执行器与正式宿主的时间/预算契约分裂

**证据：SRC。** [Executor::advance_flow](../../blueprint/src/execution.rs)先校验图、扣 `budget.step()`，
再处理 delay_remaining；因此直接高频轮询共享执行器仍会在等待时消耗节点执行燃料。
但[正式宿主](../../app/cell_editor/src/blueprint_runtime.rs)已经维护 delay_remaining/scheduled_delay，
等待期间不进入执行器，并包含超过总步数的零时间 tick 回归用例。

**准确范围：** 正式统一编辑器已有缓解，不应再报告成它必然在长 Delay 下耗尽预算。
缺陷在公共库契约仍然暴露旧行为，其他宿主/直接调用者必须重新实现同样的防护。

还存在两个相关设计风险：`FlowStatus` 仅有 Delayed/Complete，普通计算片段没有显式 Yielded；
`RunBudget::retain` 单调扣减，而 cache.clear/覆盖值没有退还计费，所以它更接近累计计费额度，
不能直接解释为当前存活内存的精确上限。图验证与 Executor 构造中的纯节点分析也会反复执行。
这些是可从源码看到的机制，不是本次测得的卡顿时长或内存峰值。

**建议：** 把等待、节点燃料、每次推进的工作片段、取消检查和累计/存活内存政策写成同一公共运行契约。
等待不扣节点燃料但仍检查取消；在共享层提供可恢复的让出点；按不可变编译计划复用校验与纯节点分析。
若保留累计内存计费，应明确命名和重置策略；若承诺存活内存预算，应追踪释放/替换，不混用。

**关闭条件：** 同图、同累计时间、不同轮询划分结果一致；100001 次零时间等待不耗尽节点燃料；
长计算图可在声明的片段边界让出并取消；独立宿主与统一编辑器共用回归，不再分别补丁式计时。
具体每片预算与响应时间目标应结合测量确定，不在本次报告中伪造性能结论。

### F07 — P3：IPv6 loopback 判断比较了错误的表示

**证据：SRC + 库契约。** `HttpRemoteProjectConfig::new` 使用 `host_str()` 与 `"::1"` 比较，
而 [rust-url](https://docs.rs/url/2.5.8/url/struct.Url.html#method.host_str)对 IPv6 返回带方括号的主机字符串。
因此 `http://[::1]:port/` 会被当前规则拒绝，与允许 loopback 开发的意图不一致。

**建议：** 使用 `Url::host()` 按 Host::Ipv4/Ipv6/Domain 分类，明确政策允许的 loopback；
保持非本机 HTTP 被拒绝，不应为修复 IPv6 而放开任意 HTTP。
**关闭条件：** IPv4、localhost、IPv6 loopback 与非本机 HTTP 的正反用例同时验证。

## 5. 尚需控制的设计风险，而非已确认漏洞

**验证证据的权威性。** 已有布局阶段验收记录、各应用测试和旧审查都只能说明各自提交与范围。
当前全局 CI 红灯不自动推翻旧局部验收；旧局部验收同样不能覆盖当前全局失败。
文档应保留“实现事实、测试存在、测试实际运行、用户验收”四种状态，避免一个“完成”掩盖它们。

**查询规模不等于绘制规模。** [Cell Editor README](../../app/cell_editor/README.md)明确 Asset View 已按可见范围绘制，
但目录查询仍返回目录骨架且不是分页协议。虚拟化绘制不等于查询、排序、快照复制已随可见数量缩放。
先记录总资源量、目录量、查询时间、分配量和 UI 帧时间，再决定是否维护可重建的目录索引；不要无测量地重构存储权威。

**外部 Agent 不应获得第二条写路。** 当前有授权查询、prepare/apply 和精确 revision 机制，应该复用。
面向外部服务时只公开必要能力、限制读取范围、保留审阅与撤销；不要把 raw Catalog 或文件写权限直接交给 Agent。
Remote 显式 Unsupported 的多 Blob/作者读取等能力不能在产品文案里写成已上线。

**预览和安全边界要统一验收。** 几何 generation、项目 revision、文档 revision、只读/Busy、外改和目标切换
应在同一真实用户手势场景中交叉测试。这里提出的是组合验收，不是在否认现有单项防护。

## 6. 与 2026-09-07 审查的关系

| 旧主题 | 本次核对结果 |
| --- | --- |
| CI 环境与浏览器不匹配 | 当前 run 再次出现；F01 仍未关闭 |
| Windows 工作区创建/同步 | 当前源码与 CI 仍支持同一共同根因；F02 |
| Native HTTP 预算/截止时间测试失败 | 当前 Windows 用例通过，不沿用旧失败结论 |
| Delay 等待扣步数 | 公共库仍存在；正式 cell_editor 已缓解，准确范围见 F06 |
| Canvas 作者/运行时不一致 | 已有 schema 3、显式迁移和真实 EUI 预览；不建议重复造布局系统 |
| 旧独立画布失焦拖动 | 本次未重新完整核验，不扩散为所有编辑器的当前缺陷 |
| SVG/GPU 临时开销与多后端风险 | 本次没有新的专项实测，不当作已复现漏洞或已完成验证 |

## 7. 价值最高的三件事

以下按解除后续工作阻塞和获得产品反馈的价值排序，不是按修改代码行数排序。

### 第一件：恢复可信的跨平台交付基线

把 F01 和 F02 作为一个短闭环：修工具链/浏览器绑定，修 Windows 工作区同步，
在真实平台重新执行创建、保存、重开、故障恢复和统一编辑器测试。
**交付物**不是一篇“已整改”文档，而是同一提交的可追溯绿灯及失败前后同输入证据。
这是最高优先级，因为没有可信基线，新 UI、导入和 Agent 能力的回归无法判断。

### 第二件：收拢公共契约，补齐入口预算与身份边界

先完成 F03–F05 的小而明确的输入/秘密值防护，再把 F06 从应用层兜底下沉到共享执行契约，顺带关闭 F07。
复用已有 ProjectSession 的授权、revision、prepare/apply、历史和恢复，不再创建替代系统。
**交付物**是 Native/Web 共用的契约测试集：非法输入有界拒绝、凭据不进入诊断、等待/执行/取消语义一致、旧目标不能提交。
这样人和 Agent 才能在同一可信编辑机制上协作，而不是依赖每个入口自行记住安全规则。

### 第三件：交付一个可保存、可重开、可运行的完整交互作品

先做最小“UI 操作→Blueprint 执行→可见输出→Undo/Redo→保存→重开仍可运行”，
再把它扩成一个参数可调的 2D 教学演示，例如抛物线。后者是建议的产品切片，不是本次已验证存在的功能。
通过应用层必要桥接连接 UI 与 Blueprint，不让 EUI 反向依赖业务图，也不把 Widget 当成作者数据。

在这一个作品上验收多视口布局、取消手势、旧修订拒绝、只读运行和跨启动恢复；
Agent 的第一个功能只做“读取授权状态→准备一个可审阅修改→确认应用→可撤销”，复用现有端口。
**交付物**是一份别人能独立打开并操作的作品、一套端到端回归和一次真实用户反馈，
而不是继续扩大全能编辑器、渲染特性或新增框架。

## 8. 本批文档变更与未执行项

根 README 改为以统一 `cell_editor` 为第一入口，保留独立蓝图/Arena 的开发定位，并统一示例 `--locked`。
文档中心新增本报告入口；[验证矩阵](validation-matrix.md)新增固定基线状态与逐问题关闭条件。
原有文档内容先与 Git blob SHA 核对，避免整理时丢失既有导航或职责说明。

本批不修改 Rust、工作流、存储格式或权限行为。全部 F 项仍需实现和回归后关闭。
本次离线 URL 实验有六条断言通过；文档局部校验不替代全库 `check_docs.py`。
后续实施应在完整工作区按[构建与测试](build-and-test.md)执行，并单列 Windows、浏览器、GUI/GPU 结果。
